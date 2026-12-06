//! Sector-aligned reading.
//!
//! Raw Windows disk and volume handles only accept reads whose offset and length are
//! multiples of the sector size. [`AlignedSource`] turns any such device into a normal
//! byte-addressable [`BlockSource`].

use er_core::{BlockSource, Error, Result, SourceKind};
use std::alloc::{alloc_zeroed, dealloc, Layout};

/// Low-level device that can only read whole sectors.
pub trait SectorIo: Send + Sync {
    /// `offset` and `buf.len()` are multiples of the sector size.
    fn read_sectors(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize>;
}

/// A heap buffer with 4 KiB memory alignment (some storage drivers require it).
pub struct AlignedBuf {
    ptr: *mut u8,
    len: usize,
}

unsafe impl Send for AlignedBuf {}

impl AlignedBuf {
    pub fn new(len: usize) -> Self {
        let layout = Layout::from_size_align(len.max(4096), 4096).expect("layout");
        // SAFETY: non-zero size, valid alignment.
        let ptr = unsafe { alloc_zeroed(layout) };
        assert!(!ptr.is_null(), "out of memory");
        Self { ptr, len }
    }

    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        // SAFETY: ptr is valid for `len` bytes for the lifetime of self.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

impl Drop for AlignedBuf {
    fn drop(&mut self) {
        let layout = Layout::from_size_align(self.len.max(4096), 4096).unwrap();
        // SAFETY: allocated with the same layout.
        unsafe { dealloc(self.ptr, layout) }
    }
}

pub struct AlignedSource<D: SectorIo> {
    dev: D,
    len: u64,
    sector: u32,
    kind: SourceKind,
    label: String,
}

impl<D: SectorIo> AlignedSource<D> {
    pub fn new(dev: D, len: u64, sector: u32, kind: SourceKind, label: String) -> Self {
        assert!(sector.is_power_of_two() && sector >= 512);
        Self {
            dev,
            len,
            sector,
            kind,
            label,
        }
    }
}

/// Largest single device read (keeps the bounce buffer bounded).
const MAX_IO: u64 = 4 << 20;

impl<D: SectorIo> BlockSource for AlignedSource<D> {
    fn len(&self) -> u64 {
        self.len
    }

    fn sector_size(&self) -> u32 {
        self.sector
    }

    fn kind(&self) -> SourceKind {
        self.kind
    }

    fn label(&self) -> String {
        self.label.clone()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if offset >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let ss = self.sector as u64;
        let want = (buf.len() as u64).min(self.len - offset).min(MAX_IO);
        let a_start = offset / ss * ss;
        let a_end = (offset + want).div_ceil(ss) * ss;
        let a_end = a_end.min(self.len.div_ceil(ss) * ss);
        let a_len = (a_end - a_start) as usize;
        let mut bounce = AlignedBuf::new(a_len);
        let slice = &mut bounce.as_mut_slice()[..a_len];
        let mut got = 0usize;
        while got < a_len {
            let n = self
                .dev
                .read_sectors(a_start + got as u64, &mut slice[got..])
                .map_err(Error::Io)?;
            if n == 0 {
                break;
            }
            got += n;
        }
        let skip = (offset - a_start) as usize;
        if got <= skip {
            return Ok(0);
        }
        let n = (got - skip).min(want as usize);
        buf[..n].copy_from_slice(&slice[skip..skip + n]);
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails on any unaligned access, like a real raw disk handle.
    struct StrictDisk(Vec<u8>);
    impl SectorIo for StrictDisk {
        fn read_sectors(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
            if offset % 512 != 0 || buf.len() % 512 != 0 {
                return Err(std::io::Error::from_raw_os_error(87)); // ERROR_INVALID_PARAMETER
            }
            let o = offset as usize;
            let n = buf.len().min(self.0.len().saturating_sub(o));
            buf[..n].copy_from_slice(&self.0[o..o + n]);
            Ok(n)
        }
    }

    #[test]
    fn unaligned_reads_work_on_strict_device() {
        let data: Vec<u8> = (0..8192u32).map(|i| (i % 251) as u8).collect();
        let src = AlignedSource::new(
            StrictDisk(data.clone()),
            8192,
            512,
            SourceKind::PhysicalDevice,
            "t".into(),
        );
        for (off, len) in [
            (0usize, 1usize),
            (3, 700),
            (511, 2),
            (1000, 5000),
            (8000, 192),
            (8191, 1),
        ] {
            let mut b = vec![0u8; len];
            src.read_exact_at(off as u64, &mut b).unwrap();
            assert_eq!(b, &data[off..off + len], "off {off} len {len}");
        }
        let mut b = [0u8; 4];
        assert!(src.read_exact_at(8190, &mut b).is_err());
    }
}
