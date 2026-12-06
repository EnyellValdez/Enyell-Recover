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
