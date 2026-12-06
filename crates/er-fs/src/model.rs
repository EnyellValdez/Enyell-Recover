//! Common result model shared by all file-system engines.

use er_core::output::{sanitize_component, SafeOutputDir};
use er_core::{BlockSource, Control, Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::PathBuf;

/// A contiguous piece of file data inside the volume.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Extent {
    /// Byte offset in the volume; `None` for a sparse (all-zero) run.
    pub offset: Option<u64>,
    pub length: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Content {
    /// Data stored inside the metadata record (small NTFS files).
    Resident {
        data: Vec<u8>,
    },
    Extents {
        extents: Vec<Extent>,
    },
    Empty,
}

/// Estimated chance that the recovered content is intact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Chance {
    /// Not deleted, or data kept inside metadata.
    Excellent,
    /// All data clusters are still unallocated.
    Good,
    /// Some clusters were reused by other files.
    Partial,
    /// All clusters were reused: the content is most likely overwritten.
    Overwritten,
    /// Location unknown or unsupported encoding (compressed/encrypted).
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FsEntry {
    /// Engine-specific id (MFT record, directory-entry position…).
    pub id: u64,
    pub name: String,
    /// Full path from the volume root, `/`-separated. Orphans live under `/$Orphans`.
    pub path: String,
    pub is_dir: bool,
    pub deleted: bool,
    pub size: u64,
    /// Unix seconds.
    pub created: Option<i64>,
    pub modified: Option<i64>,
    pub accessed: Option<i64>,
    pub hidden: bool,
    pub system: bool,
    pub chance: Chance,
    pub content: Content,
    /// Original location for files found in the Recycle Bin.
    pub original_path: Option<String>,
    /// Deletion time from Recycle Bin metadata.
    pub deleted_at: Option<i64>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FsScan {
    pub filesystem: String,
    pub cluster_size: u32,
    pub entries: Vec<FsEntry>,
    pub warnings: Vec<String>,
    pub cancelled: bool,
}

impl FsScan {
    pub fn deleted_files(&self) -> impl Iterator<Item = &FsEntry> {
        self.entries.iter().filter(|e| e.deleted && !e.is_dir)
    }
}

/// Streams the content of an entry from the volume into `w`. Returns the SHA-256.
pub fn read_content(
    vol: &dyn BlockSource,
    e: &FsEntry,
    w: &mut dyn Write,
    control: &Control,
) -> Result<String> {
    let mut h = Sha256::new();
    let mut put = |b: &[u8], w: &mut dyn Write| -> Result<()> {
        h.update(b);
        w.write_all(b)?;
        Ok(())
    };
    match &e.content {
        Content::Empty => {}
        Content::Resident { data } => {
            let n = (e.size as usize).min(data.len());
            put(&data[..n], w)?;
        }
        Content::Extents { extents } => {
            let mut left = e.size;
            let mut buf = vec![0u8; 1 << 20];
            for x in extents {
                let mut done = 0u64;
                let take = x.length.min(left);
                while done < take {
                    if !control.checkpoint() {
                        return Err(Error::Cancelled);
                    }
                    let n = (take - done).min(buf.len() as u64) as usize;
                    match x.offset {
                        Some(o) => vol.read_exact_at(o + done, &mut buf[..n])?,
                        None => buf[..n].fill(0),
                    }
                    put(&buf[..n], w)?;
                    done += n as u64;
                }
                left -= take;
                if left == 0 {
                    break;
                }
            }
            if left > 0 {
                return Err(Error::Parse(format!(
                    "data runs of {} cover less than its size",
                    e.path
                )));
            }
        }
    }
    Ok(hex::encode(h.finalize()))
}

#[derive(Debug, Clone, Serialize)]
pub struct RecoveredEntry {
    pub id: u64,
    pub source_path: String,
    pub output: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

/// Recovers an entry into `out`, recreating its folder structure (sanitized). Uses the
/// Recycle Bin original path when known.
pub fn recover_entry(
    vol: &dyn BlockSource,
    e: &FsEntry,
    out: &SafeOutputDir,
    control: &Control,
) -> Result<RecoveredEntry> {
    let logical = e.original_path.as_deref().unwrap_or(&e.path);
    let mut parts: Vec<String> = logical
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && *p != "." && *p != "..")
        .map(|p| sanitize_component(p).unwrap_or_else(|_| "_".into()))
        .collect();
    // A Recycle Bin path such as "C:\Users\…" keeps "C_" as its first folder.
    let name = parts.pop().unwrap_or_else(|| format!("entry_{}", e.id));
    let sub = parts.join("/");
    let (path, file) = out.create_file_nested(&sub, &name)?;
    let mut w = std::io::BufWriter::new(file);
    let res = read_content(vol, e, &mut w, control);
    let res = res.and_then(|sha| {
        let f = w.into_inner().map_err(|e| e.into_error())?;
        f.sync_all()?;
        Ok(sha)
    });
    match res {
        Ok(sha256) => Ok(RecoveredEntry {
            id: e.id,
            source_path: e.path.clone(),
            output: path,
            bytes: e.size,
            sha256,
        }),
        Err(err) => {
            let _ = std::fs::remove_file(&path);
            Err(err)
        }
    }
}

/// Windows FILETIME (100 ns since 1601) → Unix seconds.
pub fn filetime_to_unix(ft: u64) -> Option<i64> {
    (ft != 0).then(|| (ft / 10_000_000) as i64 - 11_644_473_600)
}

/// FAT/exFAT packed date + time (local time, treated as UTC) → Unix seconds.
pub fn dos_to_unix(date: u16, time: u16) -> Option<i64> {
    let day = (date & 0x1F) as i64;
    let month = ((date >> 5) & 0x0F) as i64;
    let year = 1980 + (date >> 9) as i64;
    if day == 0 || month == 0 || month > 12 {
        return None;
    }
    let (h, m, s) = (
        (time >> 11) as i64,
        ((time >> 5) & 0x3F) as i64,
        ((time & 0x1F) * 2) as i64,
    );
    // days from civil (Howard Hinnant's algorithm)
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + m * 60 + s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_conversions() {
        // 2026-12-06 10:30:00
        let date = ((2026 - 1980) << 9) | (12 << 5) | 6;
        let time = (10 << 11) | (30 << 5);
        assert_eq!(dos_to_unix(date, time), Some(1_796_553_000));
        assert_eq!(filetime_to_unix(116_444_736_000_000_000), Some(0));
        assert_eq!(filetime_to_unix(0), None);
    }
}
