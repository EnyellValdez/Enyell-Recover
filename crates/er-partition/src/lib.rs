//! # er-partition
//!
//! Partition-table analysis for **ENYELL RECOVER 2026**:
//!
//! * MBR (primary + extended/logical chain with loop protection)
//! * GPT (header and entry-array CRC32 validation, backup-header fallback, 512/4096 sectors)
//! * "Superfloppy" volumes without a partition table (typical of USB sticks and SD cards)
//! * File-system detection per partition: NTFS, FAT12/16/32, exFAT, ReFS, BitLocker
//! * Lost-partition scanning ([`lost`]) by searching for boot sectors
//!
//! All operations are read-only.

pub mod fs_detect;
pub mod gpt;
pub mod guid;
pub mod lost;
pub mod mbr;

pub use fs_detect::{detect as detect_filesystem, FsInfo, FsKind};

use er_core::{BlockSource, Result};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scheme {
    Mbr,
    Gpt,
    /// A single file system that starts at sector 0 (no partition table).
    Superfloppy,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct Partition {
    pub index: u32,
    pub start_lba: u64,
    pub sector_count: u64,
    /// Byte offset of the partition inside the source.
    pub offset: u64,
    /// Byte length of the partition.
    pub length: u64,
    /// `0x07` for MBR or a GUID for GPT.
    pub type_id: String,
    pub type_name: String,
    pub name: Option<String>,
    pub unique_guid: Option<String>,
    pub bootable: bool,
    pub filesystem: Option<FsInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskLayout {
    pub scheme: Scheme,
    pub sector_size: u32,
    pub source_size: u64,
    pub disk_guid: Option<String>,
    pub partitions: Vec<Partition>,
    pub warnings: Vec<String>,
}

/// Analyzes the partition layout of a whole-disk source.
pub fn analyze(src: &dyn BlockSource) -> Result<DiskLayout> {
    let mut layout = DiskLayout {
        scheme: Scheme::Unknown,
        sector_size: 512,
        source_size: src.len(),
        disk_guid: None,
        partitions: vec![],
        warnings: vec![],
    };
    if src.len() < 512 {
        layout
            .warnings
            .push("source is smaller than one sector".into());
        return Ok(layout);
    }
    let mut s0 = vec![0u8; 512];
    src.read_exact_at(0, &mut s0)?;

    // 1. A file system right at sector 0 (no partition table).
    if let Some(fs) = fs_detect::detect(&s0) {
        layout.scheme = Scheme::Superfloppy;
        layout.partitions.push(Partition {
            index: 1,
            start_lba: 0,
            sector_count: src.len() / 512,
            offset: 0,
            length: src.len(),
            type_id: "-".into(),
            type_name: format!("{} volume (no partition table)", fs.kind.name()),
            name: None,
            unique_guid: None,
            bootable: false,
            filesystem: Some(fs),
        });
        return Ok(layout);
    }

    let has_mbr_sig = s0[510] == 0x55 && s0[511] == 0xAA;
    let entries = if has_mbr_sig {
        mbr::entries(&s0)
    } else {
        vec![]
    };
    let protective = entries.iter().any(|e| e.ptype == 0xEE);

    // 2. GPT (primary header, then backup header).
    for ss in [512u32, 4096] {
        if let Some(disk) = gpt::parse(src, ss, 1)? {
            layout.scheme = Scheme::Gpt;
            layout.sector_size = ss;
            layout.disk_guid = Some(disk.disk_guid);
            layout.partitions = disk.partitions;
            layout.warnings.extend(disk.warnings);
            if !protective {
                layout
                    .warnings
                    .push("GPT found but MBR has no protective (0xEE) entry".into());
            }
            return finish(src, layout);
        }
    }
    if protective {
        for ss in [512u32, 4096] {
            let last = src.len() / ss as u64;
            if last < 2 {
                continue;
            }
            if let Some(disk) = gpt::parse(src, ss, last - 1)? {
                layout.scheme = Scheme::Gpt;
                layout.sector_size = ss;
                layout.disk_guid = Some(disk.disk_guid);
                layout.partitions = disk.partitions;
                layout.warnings.extend(disk.warnings);
                layout.warnings.push(
                    "primary GPT header is damaged; partitions read from the backup GPT".into(),
                );
                return finish(src, layout);
            }
        }
        layout
            .warnings
            .push("protective MBR present but no valid GPT header was found".into());
    }

    // 3. Classic MBR.
    if has_mbr_sig && !entries.is_empty() {
        layout.scheme = Scheme::Mbr;
        layout.partitions = mbr::parse(src, &entries, &mut layout.warnings)?;
        return finish(src, layout);
    }

    layout
        .warnings
        .push("no partition table or file system found at the start of the source".into());
    Ok(layout)
}

fn finish(src: &dyn BlockSource, mut layout: DiskLayout) -> Result<DiskLayout> {
    let size = src.len();
    for p in &mut layout.partitions {
        if p.offset.saturating_add(p.length) > size {
            layout.warnings.push(format!(
                "partition {} extends beyond the end of the source ({} > {} bytes)",
                p.index,
                p.offset + p.length,
                size
            ));
        }
        if p.offset + 512 <= size {
            let mut boot = vec![0u8; 512];
            src.read_exact_at(p.offset, &mut boot)?;
            p.filesystem = fs_detect::detect(&boot);
        }
    }
    Ok(layout)
}

#[cfg(test)]
mod tests;
