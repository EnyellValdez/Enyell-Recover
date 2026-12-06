//! Read-only byte sources.
//!
//! The [`BlockSource`] trait deliberately has **no write method**: nothing in the engine can
//! modify the device being recovered.

use crate::{Error, Result};
use serde::Serialize;
use std::fs::File;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// A disk image file (raw/dd). Safest way to work.
    ImageFile,
    /// A physical drive or volume opened directly.
    PhysicalDevice,
    /// An in-memory buffer (tests, previews).
    Memory,
    /// A window (partition) over another source.
    Slice,
}

/// A read-only, random-access byte source.
pub trait BlockSource: Send + Sync {
    /// Total size in bytes.
    fn len(&self) -> u64;

    /// Logical sector size in bytes.
    fn sector_size(&self) -> u32 {
        512
    }

    fn kind(&self) -> SourceKind;

    /// Human readable description (path, device name…).
    fn label(&self) -> String;

    /// Reads up to `buf.len()` bytes at `offset`. Returns the number of bytes read;
    /// `0` means `offset` is at or past the end.
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize>;

    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Reads exactly `buf.len()` bytes or fails with [`Error::OutOfBounds`].
    fn read_exact_at(&self, offset: u64, buf: &mut [u8]) -> Result<()> {
        let size = self.len();
        let oob = || Error::OutOfBounds {
            offset,
            len: buf.len() as u64,
            size,
        };
        let end = offset.checked_add(buf.len() as u64).ok_or_else(oob)?;
        if end > size {
            return Err(oob());
        }
        let mut done = 0usize;
        while done < buf.len() {
            let n = self.read_at(offset + done as u64, &mut buf[done..])?;
            if n == 0 {
                return Err(Error::OutOfBounds {
                    offset,
                    len: buf.len() as u64,
                    size,
                });
            }
            done += n;
        }
        Ok(())
    }
}

/// A raw disk image opened strictly for reading.
pub struct ImageFile {
    file: File,
    len: u64,
    path: PathBuf,
}

impl ImageFile {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        // Read access only. No write, no truncate, no create.
        let file = std::fs::OpenOptions::new().read(true).open(&path)?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Err(Error::Parse(format!(
                "{} is not a regular file",
                path.display()
            )));
        }
        Ok(Self {
            file,
            len: meta.len(),
            path,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl BlockSource for ImageFile {
    fn len(&self) -> u64 {
        self.len
    }

    fn kind(&self) -> SourceKind {
        SourceKind::ImageFile
    }

    fn label(&self) -> String {
        self.path.display().to_string()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if offset >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let max = (self.len - offset).min(buf.len() as u64) as usize;
        #[cfg(windows)]
        {
            use std::os::windows::fs::FileExt;
            Ok(self.file.seek_read(&mut buf[..max], offset)?)
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileExt;
            Ok(self.file.read_at(&mut buf[..max], offset)?)
        }
    }
}

/// An in-memory source, used by tests and by previews of small buffers.
pub struct MemorySource {
    data: Vec<u8>,
    label: String,
}

impl MemorySource {
    pub fn new(data: Vec<u8>) -> Self {
        Self {
            data,
            label: "memory".into(),
        }
    }

    pub fn with_label(data: Vec<u8>, label: impl Into<String>) -> Self {
        Self {
            data,
            label: label.into(),
        }
    }

    pub fn data(&self) -> &[u8] {
        &self.data
    }
}

impl BlockSource for MemorySource {
    fn len(&self) -> u64 {
        self.data.len() as u64
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Memory
    }

    fn label(&self) -> String {
        self.label.clone()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if offset >= self.data.len() as u64 {
            return Ok(0);
        }
        let start = offset as usize;
        let n = buf.len().min(self.data.len() - start);
        buf[..n].copy_from_slice(&self.data[start..start + n]);
        Ok(n)
    }
}

/// A window `[start, start+len)` over another source — typically a partition.
pub struct SliceSource<'a> {
    inner: &'a dyn BlockSource,
    start: u64,
    len: u64,
}

impl<'a> SliceSource<'a> {
    /// Creates a slice, clamped to the size of the inner source.
    pub fn new(inner: &'a dyn BlockSource, start: u64, len: u64) -> Self {
        let total = inner.len();
        let start = start.min(total);
        let len = len.min(total - start);
        Self { inner, start, len }
    }

    pub fn start(&self) -> u64 {
        self.start
    }
}

impl BlockSource for SliceSource<'_> {
    fn len(&self) -> u64 {
        self.len
    }

    fn sector_size(&self) -> u32 {
        self.inner.sector_size()
    }

    fn kind(&self) -> SourceKind {
        SourceKind::Slice
    }

    fn label(&self) -> String {
        format!("{} @ {}+{}", self.inner.label(), self.start, self.len)
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if offset >= self.len {
            return Ok(0);
        }
        let n = (self.len - offset).min(buf.len() as u64) as usize;
        self.inner.read_at(self.start + offset, &mut buf[..n])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_read_exact_bounds() {
        let src = MemorySource::new((0u8..100).collect());
        let mut buf = [0u8; 10];
        src.read_exact_at(90, &mut buf).unwrap();
        assert_eq!(buf[0], 90);
        assert!(src.read_exact_at(91, &mut buf).is_err());
        assert!(src.read_exact_at(u64::MAX - 2, &mut buf).is_err());
    }

    #[test]
    fn slice_is_clamped_and_offset() {
        let src = MemorySource::new((0u8..100).collect());
        let s = SliceSource::new(&src, 50, 1000);
        assert_eq!(s.len(), 50);
        let mut b = [0u8; 4];
        s.read_exact_at(0, &mut b).unwrap();
        assert_eq!(b, [50, 51, 52, 53]);
        assert!(s.read_exact_at(48, &mut b).is_err());
    }

    #[test]
    fn image_file_is_read_only() {
        use std::io::Write;
        let mut tmp = tempfile::NamedTempFile::new().unwrap();
        tmp.write_all(b"ENYELL").unwrap();
        tmp.flush().unwrap();
        let img = ImageFile::open(tmp.path()).unwrap();
        let mut b = [0u8; 6];
        img.read_exact_at(0, &mut b).unwrap();
        assert_eq!(&b, b"ENYELL");
        // The underlying handle has no write permission.
        let mut f = &img.file;
        assert!(f.write_all(b"x").is_err());
    }
}
