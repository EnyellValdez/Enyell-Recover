//! # er-fs
//!
//! File-system recovery engines of **ENYELL RECOVER 2026**: [`ntfs`], [`fat`] (FAT12/16/32)
//! and [`exfat`]. Each engine lists live and deleted entries with their original names,
//! folders, timestamps and data location, and estimates whether the data was overwritten.
//! All engines are read-only. ReFS is detected by `er-partition` but not recovered.

pub mod exfat;
pub mod fat;
pub mod model;
pub mod ntfs;

pub use model::{
    read_content, recover_entry, Chance, Content, Extent, FsEntry, FsScan, RecoveredEntry,
};

use er_core::{BlockSource, Control, Error, Result};
use er_partition::{detect_filesystem, FsKind};

/// Detects the file system of a volume (partition) and runs the matching engine.
pub fn scan_volume(
    vol: &dyn BlockSource,
    control: &Control,
    progress: impl FnMut(u64, u64),
) -> Result<FsScan> {
    let mut scan = scan_metadata(vol, control, progress)?;
    mark_erased(vol, &mut scan.entries);
    Ok(scan)
}

/// How much of a deleted file is read to tell whether its data was erased.
const ERASED_PROBE: u64 = 256 * 1024;

/// A deleted file whose clusters are free is not necessarily intact: on SSDs, TRIM makes the
/// drive return zeros for them, and wiping tools do the same on any drive. When the start of
/// such a file reads as nothing but zeros it is marked overwritten, with a note, instead of
/// being promised as recoverable.
pub fn mark_erased(vol: &dyn BlockSource, entries: &mut [FsEntry]) {
    for e in entries.iter_mut() {
        if e.is_dir
            || !e.deleted
            || e.size == 0
            || !matches!(e.chance, Chance::Good | Chance::Partial)
        {
            continue;
        }
        if reads_as_zeros(vol, e) {
            e.chance = Chance::Overwritten;
            e.notes.push(
                "its data reads as zeros: erased by TRIM (SSD) or wiped; the content cannot be recovered".into(),
            );
        }
    }
}

fn reads_as_zeros(vol: &dyn BlockSource, e: &FsEntry) -> bool {
    let Content::Extents { extents } = &e.content else {
        return false;
    };
    let mut left = e.size.min(ERASED_PROBE);
    let mut buf = vec![0u8; 64 * 1024];
    let mut read_any = false;
    for x in extents {
        let take = x.length.min(left);
        if let Some(o) = x.offset {
            let mut done = 0u64;
            while done < take {
                let n = (take - done).min(buf.len() as u64) as usize;
                if vol.read_exact_at(o + done, &mut buf[..n]).is_err()
                    || buf[..n].iter().any(|b| *b != 0)
                {
                    return false;
                }
                read_any = true;
                done += n as u64;
            }
        }
        left -= take;
        if left == 0 {
            break;
        }
    }
    read_any
}

fn scan_metadata(
    vol: &dyn BlockSource,
    control: &Control,
    progress: impl FnMut(u64, u64),
) -> Result<FsScan> {
    let mut boot = vec![0u8; 512];
    vol.read_exact_at(0, &mut boot)?;
    match detect_filesystem(&boot).map(|f| f.kind) {
        Some(FsKind::Ntfs) => ntfs::Ntfs::open(vol)?.scan(control, progress),
        Some(FsKind::Fat12 | FsKind::Fat16 | FsKind::Fat32) => {
            fat::Fat::open(vol)?.scan(control, progress)
        }
        Some(FsKind::ExFat) => exfat::ExFat::open(vol)?.scan(control, progress),
        Some(FsKind::ReFs) => Err(Error::Parse(
            "ReFS volume: analysis only, file recovery is not supported yet".into(),
        )),
        Some(FsKind::BitLocker) => Err(Error::Parse(
            "BitLocker volume: unlock it in Windows first".into(),
        )),
        None => Err(Error::Parse(
            "no supported file system found on this volume".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use er_core::MemorySource;

    fn deleted_at(offset: u64, size: u64) -> FsEntry {
        FsEntry {
            id: offset,
            name: "f.bin".into(),
            path: "/f.bin".into(),
            is_dir: false,
            deleted: true,
            size,
            created: None,
            modified: None,
            accessed: None,
            hidden: false,
            system: false,
            chance: Chance::Good,
            content: Content::Extents {
                extents: vec![Extent {
                    offset: Some(offset),
                    length: size,
                }],
            },
            original_path: None,
            deleted_at: None,
            notes: vec![],
        }
    }

    #[test]
    fn deleted_files_whose_data_reads_as_zeros_are_not_promised() {
        let mut img = vec![0u8; 64 * 1024];
        img[4096..8192].fill(0x5A); // a file whose data is still there
        let vol = MemorySource::new(img); // 16384.. stays zeroed, as TRIM leaves it
        let mut entries = vec![
            deleted_at(4096, 4096),
            deleted_at(16384, 8192),
            FsEntry {
                deleted: false,
                ..deleted_at(16384, 8192) // live files are never touched
            },
        ];
        mark_erased(&vol, &mut entries);
        assert_eq!(entries[0].chance, Chance::Good);
        assert!(entries[0].notes.is_empty());
        assert_eq!(entries[1].chance, Chance::Overwritten);
        assert!(entries[1].notes[0].contains("TRIM"));
        assert_eq!(entries[2].chance, Chance::Good);
    }
}
