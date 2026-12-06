//! FAT12 / FAT16 / FAT32 engine (Microsoft FAT specification, fatgen103).
//!
//! Walks the directory tree including **deleted entries** (`0xE5`), rebuilds long file names
//! from (deleted) LFN entries — validated by their checksum, which also recovers the lost
//! first character of the short name — and recurses into deleted folders.
//!
//! When a file is deleted, FAT clears its cluster chain. Data is therefore recovered assuming
//! the clusters were **contiguous** from the start cluster (true for most files on removable
//! media); the FAT tells whether those clusters were reused since.

use crate::model::{dos_to_unix, Chance, Content, Extent, FsEntry, FsScan};
use er_core::{BlockSource, Control, Error, Result};
use std::collections::HashSet;

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FatKind {
    Fat12,
    Fat16,
    Fat32,
}

pub struct Fat<'a> {
    vol: &'a dyn BlockSource,
    pub kind: FatKind,
    bps: u64,
    cluster: u64,
    root_dir_off: u64,
    root_dir_len: u64,
    data_off: u64,
    root_cluster: u32,
    clusters: u32,
    fat: Vec<u32>,
}

/// Short-name checksum used by LFN entries.
pub fn lfn_checksum(short: &[u8; 11]) -> u8 {
    short
        .iter()
        .fold(0u8, |s, &c| (((s & 1) << 7) | (s >> 1)).wrapping_add(c))
}

struct RawEntry {
    name: String,
    attr: u8,
    start: u32,
    size: u32,
    deleted: bool,
    /// Deleted entry without a long name: FAT overwrote the first byte of the short name.
    first_char_lost: bool,
    created: Option<i64>,
    modified: Option<i64>,
    accessed: Option<i64>,
}

impl<'a> Fat<'a> {
    pub fn open(vol: &'a dyn BlockSource) -> Result<Self> {
        let mut b = [0u8; 512];
        vol.read_exact_at(0, &mut b)?;
        let bps = u16le(&b, 11) as u64;
        let spc = b[13] as u64;
        let rsvd = u16le(&b, 14) as u64;
        let nfats = b[16] as u64;
        let root_ent = u16le(&b, 17) as u64;
        let tot = if u16le(&b, 19) != 0 {
            u16le(&b, 19) as u64
        } else {
            u32le(&b, 32) as u64
        };
        let fatsz = if u16le(&b, 22) != 0 {
            u16le(&b, 22) as u64
        } else {
            u32le(&b, 36) as u64
        };
        if !matches!(bps, 512 | 1024 | 2048 | 4096)
            || spc == 0
            || !spc.is_power_of_two()
            || rsvd == 0
            || nfats == 0
            || fatsz == 0
        {
            return Err(Error::Parse("not a valid FAT boot sector".into()));
        }
        let root_secs = (root_ent * 32).div_ceil(bps);
        let first_data = rsvd + nfats * fatsz + root_secs;
        if first_data >= tot {
            return Err(Error::Parse("invalid FAT geometry".into()));
        }
        let clusters = ((tot - first_data) / spc) as u32;
        let kind = if clusters < 4085 {
            FatKind::Fat12
        } else if clusters < 65525 {
            FatKind::Fat16
        } else {
            FatKind::Fat32
        };
        let mut me = Self {
            vol,
            kind,
            bps,
            cluster: bps * spc,
            root_dir_off: (rsvd + nfats * fatsz) * bps,
            root_dir_len: root_secs * bps,
            data_off: first_data * bps,
            root_cluster: if kind == FatKind::Fat32 {
                u32le(&b, 44)
            } else {
                0
            },
            clusters,
            fat: vec![],
        };
        // Load the first readable FAT copy.
        let fat_bytes = (fatsz * bps) as usize;
        let mut raw = vec![0u8; fat_bytes];
        let mut ok = false;
        for i in 0..nfats {
            if vol
                .read_exact_at((rsvd + i * fatsz) * bps, &mut raw)
                .is_ok()
            {
                ok = true;
                break;
            }
        }
        if !ok {
            return Err(Error::Parse("no readable FAT copy".into()));
        }
        let n = clusters as usize + 2;
        me.fat = (0..n)
            .map(|c| match kind {
                FatKind::Fat12 => {
                    let o = c + c / 2;
                    if o + 1 >= raw.len() {
                        return 0;
                    }
                    let v = u16le(&raw, o) as u32;
                    if c & 1 == 1 {
                        v >> 4
                    } else {
                        v & 0xFFF
                    }
                }
                FatKind::Fat16 => raw.get(c * 2..c * 2 + 2).map_or(0, |s| u16le(s, 0) as u32),
                FatKind::Fat32 => raw
                    .get(c * 4..c * 4 + 4)
                    .map_or(0, |s| u32le(s, 0) & 0x0FFF_FFFF),
            })
            .collect();
        Ok(me)
    }

    pub fn cluster_size(&self) -> u64 {
        self.cluster
    }

    fn valid(&self, c: u32) -> bool {
        c >= 2 && c < self.clusters + 2
    }

    fn eoc(&self, v: u32) -> bool {
        match self.kind {
            FatKind::Fat12 => v >= 0xFF8,
            FatKind::Fat16 => v >= 0xFFF8,
            FatKind::Fat32 => v >= 0x0FFF_FFF8,
        }
    }

    fn offset(&self, c: u32) -> u64 {
        self.data_off + (c as u64 - 2) * self.cluster
    }

    fn chain(&self, start: u32) -> Vec<u32> {
        let mut out = vec![];
        let mut seen = HashSet::new();
        let mut c = start;
        while self.valid(c) && seen.insert(c) {
            out.push(c);
            let next = self.fat[c as usize];
            if self.eoc(next) || next == 0 {
                break;
            }
            c = next;
        }
        out
    }

    fn extents(&self, clusters: &[u32], size: u64) -> Vec<Extent> {
        let mut out: Vec<Extent> = vec![];
        let mut left = size;
        for &c in clusters {
            if left == 0 {
                break;
            }
            let len = self.cluster.min(left);
            let off = self.offset(c);
            match out.last_mut() {
                Some(Extent {
                    offset: Some(o),
                    length,
                }) if *o + *length == off => *length += len,
                _ => out.push(Extent {
                    offset: Some(off),
                    length: len,
                }),
            }
            left -= len;
        }
        out
    }

    fn read_clusters(&self, clusters: &[u32]) -> Vec<u8> {
        let mut out = vec![0u8; clusters.len() * self.cluster as usize];
        for (i, &c) in clusters.iter().enumerate() {
            let s = i * self.cluster as usize;
            if self
                .vol
                .read_exact_at(self.offset(c), &mut out[s..s + self.cluster as usize])
                .is_err()
            {
                out[s..s + self.cluster as usize].fill(0);
            }
        }
        out
    }

    fn parse_dir(&self, data: &[u8]) -> Vec<RawEntry> {
        let mut out = vec![];
        let mut lfn: Vec<(u8, [u16; 13])> = vec![];
        for e in data.chunks_exact(32) {
            let first = e[0];
            if first == 0x00 {
                break;
            }
            let attr = e[11];
            if attr == 0x0F {
                let mut units = [0u16; 13];
                for (i, o) in [1, 3, 5, 7, 9, 14, 16, 18, 20, 22, 24, 28, 30]
                    .iter()
                    .enumerate()
                {
                    units[i] = u16le(e, *o);
                }
                lfn.push((e[13], units));
                continue;
            }
            let deleted = first == 0xE5;
            let mut short: [u8; 11] = e[0..11].try_into().unwrap();
            if short[0] == 0x05 {
                short[0] = 0xE5;
            }
            let pending = std::mem::take(&mut lfn);
            if attr & 0x08 != 0
                || attr & 0xC0 != 0
                || &short[..] == b".          "
                || &short[..] == b"..         "
            {
                continue;
            }
            // Long name, validated by checksum. For deleted entries the first short-name byte
            // is lost: find the byte value that makes the checksum match.
            let mut long = None;
            if !pending.is_empty() {
                let chk = pending[0].0;
                if pending.iter().all(|p| p.0 == chk) {
                    let ok = if deleted {
                        (0u8..=255)
                            .find(|&x| {
                                let mut s = short;
                                s[0] = x;
                                lfn_checksum(&s) == chk
                            })
                            .map(|x| short[0] = x)
                            .is_some()
                    } else {
                        lfn_checksum(&short) == chk
                    };
                    if ok {
                        let mut units = vec![];
                        for (_, u) in pending.iter().rev() {
                            units.extend_from_slice(u);
                        }
                        let end = units
                            .iter()
                            .position(|&u| u == 0 || u == 0xFFFF)
                            .unwrap_or(units.len());
                        long = Some(String::from_utf16_lossy(&units[..end]));
                    }
                }
            }
            let first_char_lost = deleted && long.is_none() && short[0] == 0xE5;
            let name = long.unwrap_or_else(|| {
                let mut s = short;
                if deleted && s[0] == 0xE5 {
                    s[0] = b'_';
                }
                let lower_base = e[12] & 0x08 != 0;
                let lower_ext = e[12] & 0x10 != 0;
                let conv = |b: &[u8], low: bool| {
                    let t = String::from_utf8_lossy(b).trim_end().to_string();
                    if low {
                        t.to_lowercase()
                    } else {
                        t
                    }
                };
                let base = conv(&s[0..8], lower_base);
                let ext = conv(&s[8..11], lower_ext);
                if ext.is_empty() {
                    base
                } else {
                    format!("{base}.{ext}")
                }
            });
            if name.is_empty() {
                continue;
            }
            let hi = if self.kind == FatKind::Fat32 {
                (u16le(e, 20) as u32) << 16
            } else {
                0
            };
            let mut start = hi | u16le(e, 26) as u32;
            if !self.valid(start) && self.valid(u16le(e, 26) as u32) {
                start = u16le(e, 26) as u32;
            }
            out.push(RawEntry {
                name,
                attr,
                start,
                size: u32le(e, 28),
                deleted,
                first_char_lost,
                created: dos_to_unix(u16le(e, 16), u16le(e, 14)),
                modified: dos_to_unix(u16le(e, 24), u16le(e, 22)),
                accessed: dos_to_unix(u16le(e, 18), 0),
            });
        }
        out
    }

    /// Clusters of a deleted directory: contiguous, free clusters starting at `start`
    /// whose first cluster begins with a valid "." entry.
    fn deleted_dir_clusters(&self, start: u32) -> Option<Vec<u32>> {
        if !self.valid(start) {
            return None;
        }
        let mut first = vec![0u8; 32];
        self.vol
            .read_exact_at(self.offset(start), &mut first)
            .ok()?;
        if &first[0..11] != b".          " || first[11] & 0x10 == 0 {
            return None;
        }
        let mut out = vec![start];
        let mut c = start + 1;
        while out.len() < 64 && self.valid(c) && self.fat[c as usize] == 0 {
            let mut probe = vec![0u8; 32];
            if self.vol.read_exact_at(self.offset(c), &mut probe).is_err() {
                break;
            }
            // Continue only while the cluster still looks like directory entries.
            let attr = probe[11];
            if probe[0] == 0 || !(probe[0] == 0xE5 || probe[0] >= 0x20) || attr & 0xC0 != 0 {
                break;
            }
            out.push(c);
            c += 1;
        }
        Some(out)
    }

    pub fn scan(&self, control: &Control, mut progress: impl FnMut(u64, u64)) -> Result<FsScan> {
        let mut entries = vec![];
        let mut warnings = vec![];
        let mut visited = HashSet::new();
        let root = if self.kind == FatKind::Fat32 {
            self.read_clusters(&self.chain(self.root_cluster))
        } else {
            let mut d = vec![0u8; self.root_dir_len as usize];
            self.vol.read_exact_at(self.root_dir_off, &mut d)?;
            d
        };
        let mut stack: Vec<(String, Vec<u8>, bool, u32)> = vec![(String::new(), root, false, 0)];
        let mut cancelled = false;
        let mut next_id = 1u64;
        let mut dirs_done = 0u64;
        while let Some((path, data, parent_deleted, depth)) = stack.pop() {
            if !control.checkpoint() {
                cancelled = true;
                break;
            }
            dirs_done += 1;
            progress(dirs_done, dirs_done + stack.len() as u64);
            for r in self.parse_dir(&data) {
                let is_dir = r.attr & 0x10 != 0;
                let deleted = r.deleted || parent_deleted;
                let full = format!("{path}/{}", r.name);
                let mut notes = vec![];
                if r.first_char_lost {
                    notes.push(
                        "first letter of the name was erased by FAT on deletion and is shown as _"
                            .into(),
                    );
                }
                let (content, chance) = if is_dir {
                    let clusters = if r.deleted {
                        self.deleted_dir_clusters(r.start)
                    } else {
                        Some(self.chain(r.start))
                    };
                    match clusters {
                        Some(cl)
                            if depth < 64 && cl.first().is_some_and(|c| visited.insert(*c)) =>
                        {
                            stack.push((full.clone(), self.read_clusters(&cl), deleted, depth + 1));
                        }
                        Some(_) => {}
                        None => notes
                            .push("folder contents could not be located (clusters reused)".into()),
                    }
                    (
                        Content::Empty,
                        if deleted {
                            Chance::Unknown
                        } else {
                            Chance::Excellent
                        },
                    )
                } else if r.size == 0 {
                    (Content::Empty, Chance::Excellent)
                } else if !self.valid(r.start) {
                    notes.push("start cluster is invalid".into());
                    (Content::Empty, Chance::Unknown)
                } else if !deleted {
                    let ch = self.chain(r.start);
                    (
                        Content::Extents {
                            extents: self.extents(&ch, r.size as u64),
                        },
                        Chance::Excellent,
                    )
                } else {
                    let need = (r.size as u64).div_ceil(self.cluster) as u32;
                    let cl: Vec<u32> = (r.start..r.start.saturating_add(need))
                        .filter(|c| self.valid(*c))
                        .collect();
                    if (cl.len() as u32) < need {
                        notes.push("file extends past the end of the volume".into());
                        (Content::Empty, Chance::Unknown)
                    } else {
                        let used = cl.iter().filter(|&&c| self.fat[c as usize] != 0).count();
                        notes.push(
                            "FAT chain cleared on deletion: contiguous clusters assumed".into(),
                        );
                        let chance = if used == 0 {
                            Chance::Good
                        } else if used == cl.len() {
                            Chance::Overwritten
                        } else {
                            notes.push(format!(
                                "{used} of {} clusters are now used by other files",
                                cl.len()
                            ));
                            Chance::Partial
                        };
                        (
                            Content::Extents {
                                extents: self.extents(&cl, r.size as u64),
                            },
                            chance,
                        )
                    }
                };
                entries.push(FsEntry {
                    id: next_id,
                    name: r.name,
                    path: full,
                    is_dir,
                    deleted,
                    size: if is_dir { 0 } else { r.size as u64 },
                    created: r.created,
                    modified: r.modified,
                    accessed: r.accessed,
                    hidden: r.attr & 0x02 != 0,
                    system: r.attr & 0x04 != 0,
                    chance,
                    content,
                    original_path: None,
                    deleted_at: None,
                    notes,
                });
                next_id += 1;
            }
        }
        if self.bps == 0 {
            warnings.push("invalid sector size".into());
        }
        Ok(FsScan {
            filesystem: format!("{:?}", self.kind).to_uppercase(),
            cluster_size: self.cluster as u32,
            entries,
            warnings,
            cancelled,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_matches_spec_example() {
        // Short name "FOO     BAR"
        let s = *b"FOO     BAR";
        let mut sum = 0u8;
        for c in s {
            sum = (if sum & 1 != 0 { 0x80u8 } else { 0 })
                .wrapping_add(sum >> 1)
                .wrapping_add(c);
        }
        assert_eq!(lfn_checksum(&s), sum);
    }
}
