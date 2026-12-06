//! NTFS engine.
//!
//! Reads the Master File Table (MFT) of a volume and lists every file record — live and
//! deleted — with its rebuilt path, timestamps and data location:
//!
//! * boot sector → `$MFT` location; record 0's `$DATA` runlist maps the (possibly fragmented)
//!   MFT; the `$MFTMirr` copy is used if record 0 is damaged;
//! * multi-sector **fixups** (update sequence array) are applied and torn records rejected;
//! * attributes: `$STANDARD_INFORMATION`, `$FILE_NAME` (all namespaces), unnamed `$DATA`
//!   (resident or non-resident runlists, sparse runs), extension records via base references;
//! * deleted records keep their runlists: the `$Bitmap` tells whether those clusters were
//!   reused since (→ [`Chance`]);
//! * paths are rebuilt through parent references with sequence-number checks; records whose
//!   parent was reused become orphans (`/$Orphans`);
//! * Recycle Bin `$I` files give the original path and deletion time of `$R` files, even after
//!   the bin was emptied;
//! * `$STANDARD_INFORMATION` vs `$FILE_NAME` creation times are compared (time-stomping hint).

use crate::model::{filetime_to_unix, Chance, Content, Extent, FsEntry, FsScan};
use er_core::{BlockSource, Control, Error, Result};
use std::collections::HashMap;

const ROOT: u64 = 5;
const FIRST_USER_RECORD: u64 = 24;

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub vcn: u64,
    /// `None` = sparse.
    pub lcn: Option<u64>,
    pub len: u64,
}

/// Decodes an NTFS mapping-pairs array.
pub fn decode_runs(b: &[u8], start_vcn: u64) -> Option<Vec<Run>> {
    let mut p = 0usize;
    let mut lcn: i64 = 0;
    let mut vcn = start_vcn;
    let mut runs = vec![];
    while p < b.len() {
        let h = b[p];
        if h == 0 {
            break;
        }
        let ls = (h & 0x0F) as usize;
        let os = (h >> 4) as usize;
        p += 1;
        if ls == 0 || ls > 8 || os > 8 || p + ls + os > b.len() {
            return None;
        }
        let mut len = 0u64;
        for i in 0..ls {
            len |= (b[p + i] as u64) << (8 * i);
        }
        p += ls;
        let l = if os == 0 {
            None
        } else {
            let mut d: i64 = 0;
            for i in 0..os {
                d |= (b[p + i] as i64) << (8 * i);
            }
            if b[p + os - 1] & 0x80 != 0 && os < 8 {
                d -= 1i64 << (8 * os); // sign extend
            }
            lcn = lcn.checked_add(d)?;
            if lcn < 0 {
                return None;
            }
            Some(lcn as u64)
        };
        p += os;
        if len == 0 {
            return None;
        }
        runs.push(Run { vcn, lcn: l, len });
        vcn += len;
    }
    Some(runs)
}

/// Applies the update-sequence fixups in place. `false` if the record is torn or malformed.
pub fn apply_fixup(rec: &mut [u8]) -> bool {
    if rec.len() < 48 {
        return false;
    }
    let off = u16le(rec, 4) as usize;
    let cnt = u16le(rec, 6) as usize;
    if cnt < 2 || off + cnt * 2 > rec.len() {
        return false;
    }
    let stride = rec.len() / (cnt - 1);
    if stride < 256 {
        return false;
    }
    let usn = [rec[off], rec[off + 1]];
    for i in 1..cnt {
        let pos = i * stride - 2;
        if rec[pos..pos + 2] != usn {
            return false;
        }
        rec[pos] = rec[off + 2 * i];
        rec[pos + 1] = rec[off + 2 * i + 1];
    }
    true
}

#[derive(Debug, Clone)]
struct FileName {
    parent: u64,
    parent_seq: u16,
    name: String,
    namespace: u8,
    created: u64,
}

#[derive(Debug, Clone, Default)]
struct Data {
    resident: Option<Vec<u8>>,
    pieces: Vec<(u64, Vec<Run>)>,
    real_size: u64,
    compressed: bool,
    encrypted: bool,
    seen: bool,
}

#[derive(Debug, Clone, Default)]
struct Record {
    seq: u16,
    in_use: bool,
    is_dir: bool,
    base: u64,
    names: Vec<FileName>,
    si: Option<(u64, u64, u64, u32)>,
    data: Data,
    has_attr_list: bool,
}

fn parse_record(rec: &[u8]) -> Option<Record> {
    if &rec[0..4] != b"FILE" {
        return None;
    }
    let flags = u16le(rec, 22);
    let used = (u32le(rec, 24) as usize).min(rec.len());
    let mut r = Record {
        seq: u16le(rec, 16),
        in_use: flags & 1 != 0,
        is_dir: flags & 2 != 0,
        base: u64le(rec, 32) & 0x0000_FFFF_FFFF_FFFF,
        ..Default::default()
    };
    let mut p = u16le(rec, 20) as usize;
    while p + 16 <= used {
        let ty = u32le(rec, p);
        if ty == 0xFFFF_FFFF {
            break;
        }
        let alen = u32le(rec, p + 4) as usize;
        if alen < 16 || p + alen > used {
            break;
        }
        let nonres = rec[p + 8] != 0;
        let name_len = rec[p + 9];
        let aflags = u16le(rec, p + 12);
        let resident_value = || -> Option<&[u8]> {
            if nonres || p + 22 > used {
                return None;
            }
            let vlen = u32le(rec, p + 16) as usize;
            let voff = u16le(rec, p + 20) as usize;
            rec.get(p + voff..p + voff + vlen)
                .filter(|_| voff + vlen <= alen)
        };
        match ty {
            0x10 => {
                if let Some(v) = resident_value().filter(|v| v.len() >= 36) {
                    r.si = Some((u64le(v, 0), u64le(v, 8), u64le(v, 24), u32le(v, 32)));
                }
            }
            0x20 => r.has_attr_list = true,
            0x30 => {
                if let Some(v) = resident_value().filter(|v| v.len() >= 66) {
                    let nlen = v[64] as usize;
                    if 66 + nlen * 2 <= v.len() {
                        let units: Vec<u16> = v[66..66 + nlen * 2]
                            .chunks_exact(2)
                            .map(|c| u16::from_le_bytes([c[0], c[1]]))
                            .collect();
                        let pref = u64le(v, 0);
                        r.names.push(FileName {
                            parent: pref & 0x0000_FFFF_FFFF_FFFF,
                            parent_seq: (pref >> 48) as u16,
                            name: String::from_utf16_lossy(&units),
                            namespace: v[65],
                            created: u64le(v, 8),
                        });
                    }
                }
            }
            0x80 if name_len == 0 => {
                r.data.seen = true;
                r.data.compressed |= aflags & 0x0001 != 0;
                r.data.encrypted |= aflags & 0x4000 != 0;
                if !nonres {
                    if let Some(v) = resident_value() {
                        r.data.real_size = v.len() as u64;
                        r.data.resident = Some(v.to_vec());
                    }
                } else if p + 64 <= used {
                    let start_vcn = u64le(rec, p + 16);
                    let roff = u16le(rec, p + 32) as usize;
                    if start_vcn == 0 {
                        r.data.real_size = u64le(rec, p + 48);
                    }
                    if roff < alen {
                        if let Some(runs) = decode_runs(&rec[p + roff..p + alen], start_vcn) {
                            r.data.pieces.push((start_vcn, runs));
                        }
                    }
                }
            }
            _ => {}
        }
        p += alen;
    }
    Some(r)
}

pub struct Ntfs<'a> {
    vol: &'a dyn BlockSource,
    cluster: u64,
    record_size: usize,
    mft: Vec<Extent>,
    mft_size: u64,
    total_clusters: u64,
}

impl<'a> Ntfs<'a> {
    pub fn open(vol: &'a dyn BlockSource) -> Result<Self> {
        let mut boot = [0u8; 512];
        vol.read_exact_at(0, &mut boot)?;
        if &boot[3..11] != b"NTFS    " {
            return Err(Error::Parse("not an NTFS boot sector".into()));
        }
        let bps = u16le(&boot, 11) as u64;
        let spc_raw = boot[13];
        let spc = if spc_raw <= 0x80 {
            spc_raw as u64
        } else {
            1u64 << (256 - spc_raw as u32).min(20)
        };
        let cluster = bps * spc;
        if !matches!(bps, 512 | 1024 | 2048 | 4096) || cluster == 0 || !cluster.is_power_of_two() {
            return Err(Error::Parse("invalid NTFS geometry".into()));
        }
        let cpr = boot[64] as i8;
        let record_size = if cpr > 0 {
            cpr as u64 * cluster
        } else {
            1u64 << (-(cpr as i32))
        } as usize;
        if !(256..=65536).contains(&record_size) {
            return Err(Error::Parse("invalid MFT record size".into()));
        }
        let total_clusters = u64le(&boot, 40) * bps / cluster;
        let mut me = Self {
            vol,
            cluster,
            record_size,
            mft: vec![],
            mft_size: 0,
            total_clusters,
        };
        for lcn in [u64le(&boot, 48), u64le(&boot, 56)] {
            let mut rec = vec![0u8; record_size];
            if vol.read_exact_at(lcn * cluster, &mut rec).is_err() || !apply_fixup(&mut rec) {
                continue;
            }
            if let Some(r) = parse_record(&rec) {
                if let Some(ext) = me.extents_of(&r.data) {
                    if r.data.real_size > 0 {
                        me.mft = ext;
                        me.mft_size = r.data.real_size;
                        return Ok(me);
                    }
                }
            }
        }
        Err(Error::Parse(
            "cannot read $MFT (record 0 and its mirror are damaged)".into(),
        ))
    }

    pub fn cluster_size(&self) -> u64 {
        self.cluster
    }

    fn extents_of(&self, d: &Data) -> Option<Vec<Extent>> {
        let mut pieces = d.pieces.clone();
        pieces.sort_by_key(|p| p.0);
        let mut out: Vec<Extent> = vec![];
        let mut expect_vcn = 0u64;
        for (_, runs) in pieces {
            for r in runs {
                if r.vcn != expect_vcn {
                    return None; // a gap: missing extension record
                }
                let len = r.len * self.cluster;
                let off = r.lcn.map(|l| l * self.cluster);
                match (out.last_mut(), off) {
                    (
                        Some(Extent {
                            offset: Some(o),
                            length,
                        }),
                        Some(n),
                    ) if *o + *length == n => *length += len,
                    _ => out.push(Extent {
                        offset: off,
                        length: len,
                    }),
                }
                expect_vcn += r.len;
            }
        }
        Some(out)
    }

    fn read_bitmap(&self, recs: &HashMap<u64, Record>) -> Option<Vec<u8>> {
        let r = recs.get(&6)?;
        let ext = self.extents_of(&r.data)?;
        let size = r.data.real_size.min(64 << 20) as usize;
        let mut out = vec![0u8; size];
        let mut p = 0usize;
        for x in ext {
            if p >= size {
                break;
            }
            let n = (x.length as usize).min(size - p);
            match x.offset {
                Some(o) => self.vol.read_exact_at(o, &mut out[p..p + n]).ok()?,
                None => out[p..p + n].fill(0),
            }
            p += n;
        }
        Some(out)
    }

    /// Reads every MFT record and builds the entry list.
    pub fn scan(&self, control: &Control, mut progress: impl FnMut(u64, u64)) -> Result<FsScan> {
        let total_records = self.mft_size / self.record_size as u64;
        let mut recs: HashMap<u64, Record> = HashMap::new();
        let mut warnings = vec![];
        let mut idx = 0u64;
        let mut cancelled = false;
        let batch_records = (1 << 20) / self.record_size;
        let mut buf = vec![0u8; batch_records * self.record_size];
        let mut torn = 0u64;
        'outer: for x in &self.mft {
            let Some(base) = x.offset else {
                idx += x.length / self.record_size as u64;
                continue;
            };
            let mut done = 0u64;
            while done < x.length && idx < total_records {
                if !control.checkpoint() {
                    cancelled = true;
                    break 'outer;
                }
                let n = ((x.length - done) as usize).min(buf.len());
                let n = n - n % self.record_size;
                if n == 0 {
                    break;
                }
                if self.vol.read_exact_at(base + done, &mut buf[..n]).is_err() {
                    warnings.push(format!(
                        "unreadable MFT area at byte {} ({} records skipped)",
                        base + done,
                        n / self.record_size
                    ));
                    idx += (n / self.record_size) as u64;
                    done += n as u64;
                    continue;
                }
                for rec in buf[..n].chunks_exact_mut(self.record_size) {
                    if idx >= total_records {
                        break;
                    }
                    if &rec[0..4] == b"FILE" {
                        if apply_fixup(rec) {
                            if let Some(r) = parse_record(rec) {
                                recs.insert(idx, r);
                            }
                        } else {
                            torn += 1;
                        }
                    }
                    idx += 1;
                }
                done += n as u64;
                progress(idx, total_records);
            }
        }
        if torn > 0 {
            warnings.push(format!("{torn} MFT records failed the fixup check (torn writes or damage) and were skipped"));
        }

        // Merge extension records into their base record.
        let ext_ids: Vec<u64> = recs
            .iter()
            .filter(|(_, r)| r.base != 0)
            .map(|(k, _)| *k)
            .collect();
        for id in ext_ids {
            let r = recs.remove(&id).unwrap();
            if let Some(b) = recs.get_mut(&r.base) {
                b.data.pieces.extend(r.data.pieces);
                b.data.seen |= r.data.seen;
                if b.names.is_empty() {
                    b.names = r.names;
                }
            }
        }

        let bitmap = self.read_bitmap(&recs);
        if bitmap.is_none() {
            warnings.push("$Bitmap unreadable: overwrite estimation unavailable".into());
        }

        let mut paths: HashMap<u64, String> = HashMap::new();
        let mut entries = vec![];
        let mut ids: Vec<u64> = recs
            .keys()
            .copied()
            .filter(|&i| i >= FIRST_USER_RECORD)
            .collect();
        ids.sort_unstable();
        for id in ids {
            let r = &recs[&id];
            let Some(fname) = best_name(&r.names) else {
                continue;
            };
            let parent_path = self.path_of(fname.parent, fname.parent_seq, &recs, &mut paths, 0);
            let path = format!("{}/{}", parent_path, fname.name);
            let (content, chance, mut notes) = self.content_of(r, bitmap.as_deref());
            if let Some((si_created, _, _, _)) = r.si {
                if si_created != 0 && fname.created != 0 && si_created < fname.created {
                    notes.push("$STANDARD_INFORMATION creation time is earlier than $FILE_NAME: timestamps may have been altered".into());
                }
            }
            let (created, modified, accessed, attrs) = r.si.unwrap_or((fname.created, 0, 0, 0));
            entries.push(FsEntry {
                id,
                name: fname.name.clone(),
                path,
                is_dir: r.is_dir,
                deleted: !r.in_use,
                size: if r.is_dir { 0 } else { r.data.real_size },
                created: filetime_to_unix(created),
                modified: filetime_to_unix(modified),
                accessed: filetime_to_unix(accessed),
                hidden: attrs & 2 != 0,
                system: attrs & 4 != 0,
                chance: if r.in_use { Chance::Excellent } else { chance },
                content: if r.is_dir { Content::Empty } else { content },
                original_path: None,
                deleted_at: None,
                notes,
            });
        }
        self.apply_recycle_bin(&mut entries);
        Ok(FsScan {
            filesystem: "NTFS".into(),
            cluster_size: self.cluster as u32,
            entries,
            warnings,
            cancelled,
        })
    }

    fn path_of(
        &self,
        id: u64,
        seq: u16,
        recs: &HashMap<u64, Record>,
        memo: &mut HashMap<u64, String>,
        depth: u32,
    ) -> String {
        if id == ROOT {
            return String::new();
        }
        if depth > 128 {
            return "/$Orphans".into();
        }
        let Some(p) = recs.get(&id) else {
            return "/$Orphans".into();
        };
        // A deleted directory's sequence number was incremented when it was freed.
        let same = p.seq == seq || (!p.in_use && p.seq == seq.wrapping_add(1));
        if !same || !p.is_dir {
            return "/$Orphans".into();
        }
        if let Some(s) = memo.get(&id) {
            return s.clone();
        }
        let Some(n) = best_name(&p.names) else {
            return "/$Orphans".into();
        };
        let s = format!(
            "{}/{}",
            self.path_of(n.parent, n.parent_seq, recs, memo, depth + 1),
            n.name
        );
        memo.insert(id, s.clone());
        s
    }

    fn content_of(&self, r: &Record, bitmap: Option<&[u8]>) -> (Content, Chance, Vec<String>) {
        let mut notes = vec![];
        if !r.data.seen {
            if r.has_attr_list {
                notes
                    .push("data attribute stored in an extension record that was not found".into());
                return (Content::Empty, Chance::Unknown, notes);
            }
            return (Content::Empty, Chance::Excellent, notes);
        }
        if r.data.encrypted {
            notes.push("EFS-encrypted file: recovered bytes stay encrypted".into());
        }
        if let Some(d) = &r.data.resident {
            return (
                Content::Resident { data: d.clone() },
                Chance::Excellent,
                notes,
            );
        }
        if r.data.compressed {
            notes.push("NTFS-compressed file: decompression is not supported yet; raw clusters would be recovered".into());
            return (Content::Empty, Chance::Unknown, notes);
        }
        let Some(ext) = self.extents_of(&r.data) else {
            notes.push("data runs incomplete (missing extension record)".into());
            return (Content::Empty, Chance::Unknown, notes);
        };
        let covered: u64 = ext.iter().map(|e| e.length).sum();
        if covered < r.data.real_size {
            notes.push("data runs shorter than the file size".into());
            return (Content::Extents { extents: ext }, Chance::Unknown, notes);
        }
        let chance = match bitmap {
            None => Chance::Unknown,
            Some(bm) => {
                let (mut used, mut total) = (0u64, 0u64);
                let needed = r.data.real_size.div_ceil(self.cluster);
                for e in ext.iter() {
                    let Some(o) = e.offset else { continue };
                    let first = o / self.cluster;
                    let n = (e.length / self.cluster).min(needed.saturating_sub(total));
                    for c in first..first + n {
                        if c >= self.total_clusters {
                            continue;
                        }
                        total += 1;
                        let byte = (c / 8) as usize;
                        if bm.get(byte).is_some_and(|b| b & (1 << (c % 8)) != 0) {
                            used += 1;
                        }
                    }
                }
                if total == 0 || used == 0 {
                    Chance::Good
                } else if used == total {
                    Chance::Overwritten
                } else {
                    notes.push(format!(
                        "{used} of {total} clusters are now used by other files"
                    ));
                    Chance::Partial
                }
            }
        };
        (Content::Extents { extents: ext }, chance, notes)
    }

    /// Links `$R…` items with their `$I…` metadata (original path, deletion time).
    fn apply_recycle_bin(&self, entries: &mut [FsEntry]) {
        let mut info: HashMap<(String, String), (String, Option<i64>)> = HashMap::new();
        for e in entries.iter() {
            let lp = e.path.to_ascii_lowercase();
            if !lp.contains("/$recycle.bin/")
                || !e.name.to_ascii_uppercase().starts_with("$I")
                || e.is_dir
            {
                continue;
            }
            let mut buf = vec![];
            if crate::model::read_content(self.vol, e, &mut buf, &Control::new()).is_err() {
                continue;
            }
            if let Some((orig, when)) = parse_dollar_i(&buf) {
                let dir = e.path[..e.path.len() - e.name.len()].to_ascii_lowercase();
                info.insert((dir, e.name[2..].to_ascii_lowercase()), (orig, when));
            }
        }
        if info.is_empty() {
            return;
        }
        for e in entries.iter_mut() {
            // Find a "$R<suffix>" component in the path.
            let comps: Vec<&str> = e.path.split('/').collect();
            for (i, c) in comps.iter().enumerate() {
                // `$RECYCLE.BIN` itself starts with "$R": only names inside it count.
                if c.len() > 2
                    && c[..2].eq_ignore_ascii_case("$R")
                    && !c.eq_ignore_ascii_case("$RECYCLE.BIN")
                {
                    let dir = format!("{}/", comps[..i].join("/")).to_ascii_lowercase();
                    if let Some((orig, when)) = info.get(&(dir, c[2..].to_ascii_lowercase())) {
                        let rest = comps[i + 1..].join("\\");
                        e.original_path = Some(if rest.is_empty() {
                            orig.clone()
                        } else {
                            format!("{orig}\\{rest}")
                        });
                        e.deleted_at = *when;
                        e.notes.push("found in the Recycle Bin".into());
                    }
                    break;
                }
            }
        }
    }
}

fn best_name(names: &[FileName]) -> Option<&FileName> {
    names
        .iter()
        .find(|n| n.namespace == 1 || n.namespace == 3)
        .or_else(|| names.iter().find(|n| n.namespace == 0))
        .or(names.first())
}

/// Parses a Recycle Bin `$I` file (Windows Vista+ v1, Windows 10+ v2).
pub fn parse_dollar_i(b: &[u8]) -> Option<(String, Option<i64>)> {
    if b.len() < 24 {
        return None;
    }
    let version = u64le(b, 0);
    let when = filetime_to_unix(u64le(b, 16));
    let units: Vec<u16> = match version {
        1 if b.len() >= 24 + 520 => b[24..544]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect(),
        2 if b.len() >= 28 => {
            let n = u32le(b, 24) as usize;
            if 28 + n * 2 > b.len() {
                return None;
            }
            b[28..28 + n * 2]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect()
        }
        _ => return None,
    };
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    let s = String::from_utf16_lossy(&units[..end]);
    (!s.is_empty()).then_some((s, when))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_runlists_with_negative_and_sparse_runs() {
        // 0x21: len 1 byte, off 2 bytes. Run1: 0x18 clusters at LCN 0x5634.
        // 0x11: len 0x10 at relative -0x10 (0xF0) → LCN 0x5624. 0x01: sparse run of 8.
        let b = [0x21, 0x18, 0x34, 0x56, 0x11, 0x10, 0xF0, 0x01, 0x08, 0x00];
        let runs = decode_runs(&b, 0).unwrap();
        assert_eq!(
            runs,
            vec![
                Run {
                    vcn: 0,
                    lcn: Some(0x5634),
                    len: 0x18
                },
                Run {
                    vcn: 0x18,
                    lcn: Some(0x5624),
                    len: 0x10
                },
                Run {
                    vcn: 0x28,
                    lcn: None,
                    len: 8
                },
            ]
        );
        assert!(decode_runs(&[0x21, 0x18], 0).is_none());
    }

    #[test]
    fn fixups_are_applied_and_torn_records_rejected() {
        let mut rec = vec![0u8; 1024];
        rec[0..4].copy_from_slice(b"FILE");
        rec[4..6].copy_from_slice(&48u16.to_le_bytes());
        rec[6..8].copy_from_slice(&3u16.to_le_bytes());
        rec[48..50].copy_from_slice(&[0xAB, 0xCD]); // USN
        rec[50..52].copy_from_slice(&[1, 2]);
        rec[52..54].copy_from_slice(&[3, 4]);
        rec[510..512].copy_from_slice(&[0xAB, 0xCD]);
        rec[1022..1024].copy_from_slice(&[0xAB, 0xCD]);
        let mut ok = rec.clone();
        assert!(apply_fixup(&mut ok));
        assert_eq!(&ok[510..512], &[1, 2]);
        assert_eq!(&ok[1022..1024], &[3, 4]);
        rec[1022] = 0;
        assert!(!apply_fixup(&mut rec));
    }

    #[test]
    fn parses_dollar_i_v2() {
        let path = "C:\\Users\\Enyell\\foto.jpg";
        let units: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
        let mut b = vec![];
        b.extend_from_slice(&2u64.to_le_bytes());
        b.extend_from_slice(&1234u64.to_le_bytes());
        b.extend_from_slice(&116_444_736_000_000_000u64.to_le_bytes());
        b.extend_from_slice(&(units.len() as u32).to_le_bytes());
        for u in units {
            b.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(parse_dollar_i(&b), Some((path.to_string(), Some(0))));
    }
}
