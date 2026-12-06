//! exFAT engine (Microsoft exFAT file system specification).
//!
//! Directory entry sets are `File (0x85)` + `Stream Extension (0xC0)` + `File Name (0xC1)…`.
//! Deleting a file only clears the *in-use* bit of each entry (0x05 / 0x40 / 0x41) and the
//! allocation-bitmap bits, so names, sizes, timestamps and the first cluster survive. Deleted
//! sets are accepted only if their **set checksum** (recomputed with the in-use bits restored)
//! matches, which rejects stale garbage.

use crate::model::{dos_to_unix, Chance, Content, Extent, FsEntry, FsScan};
use er_core::{BlockSource, Control, Error, Result};
use std::collections::HashSet;

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

/// Entry-set checksum (spec §6.3.3), skipping bytes 2–3 of the first entry.
pub fn set_checksum(set: &[u8]) -> u16 {
    let mut c: u16 = 0;
    for (i, &b) in set.iter().enumerate() {
        if i == 2 || i == 3 {
            continue;
        }
        c = (c.rotate_right(1)).wrapping_add(b as u16);
    }
    c
}

pub struct ExFat<'a> {
    vol: &'a dyn BlockSource,
    cluster: u64,
    heap: u64,
    clusters: u32,
    root: u32,
    fat: Vec<u32>,
    bitmap: Vec<u8>,
}

struct SetInfo {
    name: String,
    attrs: u16,
    deleted: bool,
    first: u32,
    len: u64,
    no_chain: bool,
    created: Option<i64>,
    modified: Option<i64>,
    accessed: Option<i64>,
}

fn ts(v: u32) -> Option<i64> {
    dos_to_unix((v >> 16) as u16, (v & 0xFFFF) as u16)
}

impl<'a> ExFat<'a> {
    pub fn open(vol: &'a dyn BlockSource) -> Result<Self> {
        let mut b = [0u8; 512];
        vol.read_exact_at(0, &mut b)?;
        if &b[3..11] != b"EXFAT   " {
            return Err(Error::Parse("not an exFAT boot sector".into()));
        }
        let bps_shift = b[108] as u32;
        let spc_shift = b[109] as u32;
        if !(9..=12).contains(&bps_shift) || bps_shift + spc_shift > 25 {
            return Err(Error::Parse("invalid exFAT geometry".into()));
        }
        let bps = 1u64 << bps_shift;
        let fat_off = u32le(&b, 80) as u64 * bps;
        let heap = u32le(&b, 88) as u64 * bps;
        let clusters = u32le(&b, 92);
        let root = u32le(&b, 96);
        let mut raw = vec![0u8; (clusters as usize + 2) * 4];
        vol.read_exact_at(fat_off, &mut raw)?;
        let fat = raw.chunks_exact(4).map(|c| u32le(c, 0)).collect();
        let mut me = Self {
            vol,
            cluster: 1u64 << (bps_shift + spc_shift),
            heap,
            clusters,
            root,
            fat,
            bitmap: vec![],
        };
        // Allocation bitmap entry (0x81) lives in the root directory.
        let root_data = me.read_chain(root, None);
        for e in root_data.chunks_exact(32) {
            if e[0] == 0x81 {
                let first = u32le(e, 20);
                let len = u64le(e, 24);
                let mut bm = me.read_chain(first, Some(len));
                bm.truncate(len as usize);
                me.bitmap = bm;
                break;
            }
            if e[0] == 0 {
                break;
            }
        }
        Ok(me)
    }

    pub fn cluster_size(&self) -> u64 {
        self.cluster
    }

    fn valid(&self, c: u32) -> bool {
        c >= 2 && c < self.clusters + 2
    }

    fn offset(&self, c: u32) -> u64 {
        self.heap + (c as u64 - 2) * self.cluster
    }

    fn allocated(&self, c: u32) -> Option<bool> {
        let i = (c - 2) as usize;
        self.bitmap.get(i / 8).map(|b| b & (1 << (i % 8)) != 0)
    }

    fn chain(&self, start: u32, max: usize) -> Vec<u32> {
        let mut out = vec![];
        let mut seen = HashSet::new();
        let mut c = start;
        while self.valid(c) && out.len() < max && seen.insert(c) {
            out.push(c);
            let n = self.fat[c as usize];
            if !(2..0xFFFF_FFF7).contains(&n) {
                break;
            }
            c = n;
        }
        out
    }

    fn read_chain(&self, start: u32, len: Option<u64>) -> Vec<u8> {
        let max = len.map_or(1 << 16, |l| l.div_ceil(self.cluster) as usize);
        let cl = self.chain(start, max);
        let mut out = vec![0u8; cl.len() * self.cluster as usize];
        for (i, &c) in cl.iter().enumerate() {
            let s = i * self.cluster as usize;
            let _ = self
                .vol
                .read_exact_at(self.offset(c), &mut out[s..s + self.cluster as usize]);
        }
        out
    }

    fn read_contiguous(&self, start: u32, len: u64) -> Vec<u8> {
        let n = len.div_ceil(self.cluster).min(1 << 14);
        let mut out = vec![0u8; (n * self.cluster) as usize];
        if self.valid(start) {
            let _ = self.vol.read_exact_at(self.offset(start), &mut out);
        }
        out
    }

    fn parse_sets(&self, data: &[u8]) -> Vec<SetInfo> {
        let n = data.len() / 32;
        let ent = |i: usize| &data[i * 32..i * 32 + 32];
        let mut out = vec![];
        let mut i = 0;
        while i < n {
            let t = ent(i)[0];
            if t == 0x00 {
                break;
            }
            if t & 0x7F != 0x05 {
                i += 1;
                continue;
            }
            let deleted = t & 0x80 == 0;
            let sc = ent(i)[1] as usize;
            if !(2..=18).contains(&sc) || i + sc >= n {
                i += 1;
                continue;
            }
            // Restore in-use bits to verify the checksum of deleted sets.
            let mut set = data[i * 32..(i + 1 + sc) * 32].to_vec();
            for k in 0..=sc {
                set[k * 32] |= 0x80;
            }
            let stored = u16le(&set, 2);
            let stream = &set[32..64];
            if stream[0] != 0xC0 || set_checksum(&set) != stored {
                i += 1;
                continue;
            }
            let name_len = stream[3] as usize;
            let mut units = vec![];
            for k in 2..=sc {
                let e = &set[k * 32..k * 32 + 32];
                if e[0] != 0xC1 {
                    break;
                }
                for j in 0..15 {
                    units.push(u16le(e, 2 + j * 2));
                }
            }
            units.truncate(name_len);
            let f = ent(i);
            out.push(SetInfo {
                name: String::from_utf16_lossy(&units),
                attrs: u16le(f, 4),
                deleted,
                first: u32le(stream, 20),
                len: u64le(stream, 24),
                no_chain: stream[1] & 0x02 != 0,
                created: ts(u32le(f, 8)),
                modified: ts(u32le(f, 12)),
                accessed: ts(u32le(f, 16)),
            });
            i += 1 + sc;
        }
        out
    }

    fn clusters_of(&self, s: &SetInfo, deleted: bool, notes: &mut Vec<String>) -> Vec<u32> {
        let need = s.len.div_ceil(self.cluster) as usize;
        if s.no_chain {
            return (s.first..s.first.saturating_add(need as u32)).collect();
        }
        let ch = self.chain(s.first, need);
        if ch.len() == need {
            return ch;
        }
        if deleted {
            notes.push("FAT chain not available: contiguous clusters assumed".into());
        }
        (s.first..s.first.saturating_add(need as u32)).collect()
    }

    pub fn scan(&self, control: &Control, mut progress: impl FnMut(u64, u64)) -> Result<FsScan> {
        let mut entries = vec![];
        let mut stack = vec![(String::new(), self.read_chain(self.root, None), false, 0u32)];
        let mut visited = HashSet::new();
        let mut next_id = 1u64;
        let mut done = 0u64;
        let mut cancelled = false;
        while let Some((path, data, parent_deleted, depth)) = stack.pop() {
            if !control.checkpoint() {
                cancelled = true;
                break;
            }
            done += 1;
            progress(done, done + stack.len() as u64);
            for s in self.parse_sets(&data) {
                let is_dir = s.attrs & 0x10 != 0;
                let deleted = s.deleted || parent_deleted;
                let full = format!("{path}/{}", s.name);
                let mut notes = vec![];
                let (content, chance) = if is_dir {
                    if depth < 64 && self.valid(s.first) && visited.insert(s.first) {
                        let d = if s.no_chain || deleted {
                            self.read_contiguous(s.first, s.len)
                        } else {
                            self.read_chain(s.first, Some(s.len))
                        };
                        stack.push((full.clone(), d, deleted, depth + 1));
                    }
                    (
                        Content::Empty,
                        if deleted {
                            Chance::Unknown
                        } else {
                            Chance::Excellent
                        },
                    )
                } else if s.len == 0 {
                    (Content::Empty, Chance::Excellent)
                } else if !self.valid(s.first) {
                    notes.push("first cluster is invalid".into());
                    (Content::Empty, Chance::Unknown)
                } else {
                    let cl = self.clusters_of(&s, deleted, &mut notes);
                    if cl.iter().any(|&c| !self.valid(c)) {
                        notes.push("file extends past the end of the volume".into());
                        (Content::Empty, Chance::Unknown)
                    } else {
                        let mut ext: Vec<Extent> = vec![];
                        let mut left = s.len;
                        for &c in &cl {
                            let l = self.cluster.min(left);
                            let o = self.offset(c);
                            match ext.last_mut() {
                                Some(Extent {
                                    offset: Some(p),
                                    length,
                                }) if *p + *length == o => *length += l,
                                _ => ext.push(Extent {
                                    offset: Some(o),
                                    length: l,
                                }),
                            }
                            left -= l;
                        }
                        let chance = if !deleted {
                            Chance::Excellent
                        } else {
                            let used = cl
                                .iter()
                                .filter(|&&c| self.allocated(c) == Some(true))
                                .count();
                            if used == 0 {
                                Chance::Good
                            } else if used == cl.len() {
                                Chance::Overwritten
                            } else {
                                notes.push(format!(
                                    "{used} of {} clusters are now used by other files",
                                    cl.len()
                                ));
                                Chance::Partial
                            }
                        };
                        (Content::Extents { extents: ext }, chance)
                    }
                };
                entries.push(FsEntry {
                    id: next_id,
                    name: s.name,
                    path: full,
                    is_dir,
                    deleted,
                    size: if is_dir { 0 } else { s.len },
                    created: s.created,
                    modified: s.modified,
                    accessed: s.accessed,
                    hidden: s.attrs & 0x02 != 0,
                    system: s.attrs & 0x04 != 0,
                    chance,
                    content,
                    original_path: None,
                    deleted_at: None,
                    notes,
                });
                next_id += 1;
            }
        }
        let mut warnings = vec![];
        if self.bitmap.is_empty() {
            warnings.push("allocation bitmap not found: overwrite estimation unavailable".into());
        }
        Ok(FsScan {
            filesystem: "exFAT".into(),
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
    fn checksum_skips_its_own_field() {
        let mut set = vec![0u8; 96];
        set[0] = 0x85;
        set[1] = 2;
        set[32] = 0xC0;
        set[64] = 0xC1;
        let c = set_checksum(&set);
        set[2] = 0x12;
        set[3] = 0x34;
        assert_eq!(set_checksum(&set), c);
        set[70] = 1;
        assert_ne!(set_checksum(&set), c);
    }
}
