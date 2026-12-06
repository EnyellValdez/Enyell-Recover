//! Lost-partition analysis: scans every sector for volume boot records and groups primary
//! boot sectors with their backups (NTFS: last sector, FAT32: sector 6, exFAT: sector 12).
//!
//! Read-only: results are *reported*; the partition table is never rewritten.

use crate::fs_detect::{detect, FsInfo, FsKind};
use crate::Partition;
use er_core::Control;
use er_core::{BlockSource, Result};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Confidence {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Serialize)]
pub struct LostPartition {
    pub offset: u64,
    pub filesystem: FsInfo,
    pub confidence: Confidence,
    pub evidence: Vec<String>,
    /// The candidate coincides with a partition already present in the partition table.
    pub matches_known: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct LostScanReport {
    pub candidates: Vec<LostPartition>,
    pub unreadable_ranges: Vec<(u64, u64)>,
    pub cancelled: bool,
}

const CHUNK: usize = 4 << 20;

pub fn scan(
    src: &dyn BlockSource,
    known: &[Partition],
    control: &Control,
    mut progress: impl FnMut(u64, u64),
) -> Result<LostScanReport> {
    let total = src.len();
    let mut hits: Vec<(u64, FsInfo)> = vec![];
    let mut unreadable = vec![];
    let mut buf = vec![0u8; CHUNK];
    let mut pos = 0u64;
    let mut cancelled = false;
    while pos + 512 <= total {
        if !control.checkpoint() {
            cancelled = true;
            break;
        }
        let n = ((total - pos).min(CHUNK as u64) as usize) & !511;
        match src.read_exact_at(pos, &mut buf[..n]) {
            Ok(()) => {
                for (i, s) in buf[..n].chunks_exact(512).enumerate() {
                    if s[510] == 0x55 && s[511] == 0xAA {
                        if let Some(fs) = detect(s) {
                            hits.push((pos + (i * 512) as u64, fs));
                        }
                    }
                }
            }
            // A bad region must not abort the analysis: record it and continue.
            Err(_) => unreadable.push((pos, n as u64)),
        }
        pos += n as u64;
        progress(pos, total);
    }

    // Group by (kind, serial). Hits without a serial stay alone.
    let mut groups: BTreeMap<(String, String, u64), Vec<(u64, FsInfo)>> = BTreeMap::new();
    for (off, fs) in hits {
        let key = match &fs.serial {
            Some(s) => (fs.kind.name().to_string(), s.clone(), 0),
            None => (fs.kind.name().to_string(), String::new(), off),
        };
        groups.entry(key).or_default().push((off, fs));
    }

    let mut candidates = vec![];
    for (_, mut g) in groups {
        g.sort_by_key(|(o, _)| *o);
        let (offset, fs) = g[0].clone();
        let mut evidence = vec![format!(
            "{} boot sector at byte {} (LBA {})",
            fs.kind.name(),
            offset,
            offset / 512
        )];
        let bps = fs.bytes_per_sector.max(512) as u64;
        let expected_backup = match fs.kind {
            FsKind::Ntfs => Some(offset + fs.total_bytes),
            FsKind::Fat32 => Some(offset + 6 * bps),
            FsKind::ExFat => Some(offset + 12 * bps),
            _ => None,
        };
        let mut confidence = if offset.saturating_add(fs.total_bytes) <= total {
            Confidence::Medium
        } else {
            evidence.push("declared size exceeds the end of the source".into());
            Confidence::Low
        };
        for (o, _) in g.iter().skip(1) {
            if Some(*o) == expected_backup {
                evidence.push(format!("matching backup boot sector at byte {o}"));
                if confidence == Confidence::Medium {
                    confidence = Confidence::High;
                }
            } else {
                evidence.push(format!("same volume serial seen again at byte {o}"));
            }
        }
        if fs.kind == FsKind::BitLocker {
            // Encrypted volumes have no verifiable geometry.
            confidence = confidence.min(Confidence::Medium);
        }
        candidates.push(LostPartition {
            offset,
            matches_known: known.iter().any(|p| p.offset == offset),
            filesystem: fs,
            confidence,
            evidence,
        });
    }
    candidates.sort_by_key(|c| c.offset);
    Ok(LostScanReport {
        candidates,
        unreadable_ranges: unreadable,
        cancelled,
    })
}
