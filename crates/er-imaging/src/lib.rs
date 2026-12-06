//! # er-imaging
//!
//! Sector-by-sector imaging for **ENYELL RECOVER 2026**.
//!
//! * Copies a read-only [`BlockSource`] into a raw image file, block by block.
//! * When a block cannot be read, it is retried sector by sector; unreadable sectors are
//!   filled with zeros and recorded in a **bad-sector map**.
//! * Progress is checkpointed in a sidecar map (`<image>.ermap.json`); an interrupted
//!   acquisition is **resumed** from the last checkpoint.
//! * The SHA-256 of the image is computed during acquisition and can be re-verified later.
//! * An existing image is never overwritten.

use er_core::{BlockSource, Control, Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct ImagingOptions {
    /// Bytes per normal read.
    pub block_size: usize,
    /// Byte written in place of unreadable sectors.
    pub fill_byte: u8,
    /// Bytes between two checkpoints of the sidecar map.
    pub checkpoint_every: u64,
}

impl Default for ImagingOptions {
    fn default() -> Self {
        Self {
            block_size: 1 << 20,
            fill_byte: 0,
            checkpoint_every: 64 << 20,
        }
    }
}

/// Persistent acquisition state (sidecar map file).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImagingMap {
    pub format: String,
    pub source: String,
    pub source_size: u64,
    pub sector_size: u32,
    /// Everything before this offset is in the image.
    pub next_offset: u64,
    /// `(offset, length)` of unreadable areas, filled with `fill_byte`.
    pub bad_ranges: Vec<(u64, u64)>,
    pub completed: bool,
    pub sha256: Option<String>,
    pub started_unix: u64,
    pub updated_unix: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImagingProgress {
    pub done: u64,
    pub total: u64,
    pub bad_bytes: u64,
    pub bytes_per_second: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImagingReport {
    pub image: PathBuf,
    pub map: PathBuf,
    pub bytes: u64,
    pub resumed_from: u64,
    pub bad_ranges: Vec<(u64, u64)>,
    pub bad_bytes: u64,
    pub sha256: Option<String>,
    pub completed: bool,
    pub cancelled: bool,
    pub elapsed_ms: u128,
}

pub fn map_path(image: &Path) -> PathBuf {
    let mut s = image.as_os_str().to_owned();
    s.push(".ermap.json");
    PathBuf::from(s)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn save_map(path: &Path, map: &ImagingMap) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(map).map_err(|e| Error::Parse(e.to_string()))?,
    )?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn load_map(image: &Path) -> Result<Option<ImagingMap>> {
    let p = map_path(image);
    if !p.exists() {
        return Ok(None);
    }
    let data = std::fs::read(&p)?;
    serde_json::from_slice(&data)
        .map(Some)
        .map_err(|e| Error::Parse(format!("invalid imaging map: {e}")))
}

fn add_bad(ranges: &mut Vec<(u64, u64)>, off: u64, len: u64) {
    if let Some(last) = ranges.last_mut() {
        if last.0 + last.1 == off {
            last.1 += len;
            return;
        }
    }
    ranges.push((off, len));
}

/// Images `src` into `dest`, resuming if a matching incomplete map exists.
pub fn create_image(
    src: &dyn BlockSource,
    dest: &Path,
    opts: &ImagingOptions,
    control: &Control,
    mut progress: impl FnMut(&ImagingProgress),
) -> Result<ImagingReport> {
    let started = Instant::now();
    let mpath = map_path(dest);
    let total = src.len();
    let sector = src.sector_size().max(512) as u64;

    let (mut file, mut map, mut hasher) = match (dest.exists(), load_map(dest)?) {
        (true, Some(m)) => {
            if m.completed {
                return Err(Error::UnsafeDestination {
                    path: dest.into(),
                    reason: "this image is already complete; choose a new file name".into(),
                });
            }
            if m.source_size != total || m.source != src.label() {
                return Err(Error::UnsafeDestination {
                    path: dest.into(),
                    reason: "an unfinished image of a different source already exists here".into(),
                });
            }
            let mut f = OpenOptions::new().read(true).write(true).open(dest)?;
            // Re-hash what is already there so the final digest covers the whole image.
            let mut h = Sha256::new();
            let mut buf = vec![0u8; 1 << 20];
            let mut left = m.next_offset;
            f.seek(SeekFrom::Start(0))?;
            while left > 0 {
                let n = (left as usize).min(buf.len());
                f.read_exact(&mut buf[..n])?;
                h.update(&buf[..n]);
                left -= n as u64;
            }
            f.set_len(m.next_offset)?;
            f.seek(SeekFrom::Start(m.next_offset))?;
            (f, m, h)
        }
        (true, None) => {
            return Err(Error::UnsafeDestination {
                path: dest.into(),
                reason: "file already exists; images are never overwritten".into(),
            })
        }
        (false, _) => {
            let f = OpenOptions::new()
                .write(true)
                .read(true)
                .create_new(true)
                .open(dest)?;
            let m = ImagingMap {
                format: "enyell-recover-imaging-map/1".into(),
                source: src.label(),
                source_size: total,
                sector_size: sector as u32,
                next_offset: 0,
                bad_ranges: vec![],
                completed: false,
                sha256: None,
                started_unix: now(),
                updated_unix: now(),
            };
            save_map(&mpath, &m)?;
            (f, m, Sha256::new())
        }
    };

    let resumed_from = map.next_offset;
    let block = (opts.block_size as u64 / sector).max(1) * sector;
    let mut buf = vec![0u8; block as usize];
    let mut since_checkpoint = 0u64;
    let mut cancelled = false;

    while map.next_offset < total {
        if !control.checkpoint() {
            cancelled = true;
            break;
        }
        let off = map.next_offset;
        let n = (total - off).min(block) as usize;
        let chunk = &mut buf[..n];
        if src.read_exact_at(off, chunk).is_err() {
            // Retry sector by sector to save every readable sector.
            let mut p = 0usize;
            while p < n {
                let s = (n - p).min(sector as usize);
                if src
                    .read_exact_at(off + p as u64, &mut chunk[p..p + s])
                    .is_err()
                {
                    chunk[p..p + s].fill(opts.fill_byte);
                    add_bad(&mut map.bad_ranges, off + p as u64, s as u64);
                }
                p += s;
            }
        }
        file.write_all(chunk)?;
        hasher.update(&*chunk);
        map.next_offset += n as u64;
        since_checkpoint += n as u64;
        if since_checkpoint >= opts.checkpoint_every {
            file.sync_data()?;
            map.updated_unix = now();
            save_map(&mpath, &map)?;
            since_checkpoint = 0;
        }
        let secs = started.elapsed().as_secs_f64().max(1e-9);
        progress(&ImagingProgress {
            done: map.next_offset,
            total,
            bad_bytes: map.bad_ranges.iter().map(|r| r.1).sum(),
            bytes_per_second: (map.next_offset - resumed_from) as f64 / secs,
        });
    }

    file.sync_all()?;
    if !cancelled && map.next_offset >= total {
        map.completed = true;
        map.sha256 = Some(hex::encode(hasher.finalize()));
    }
    map.updated_unix = now();
    save_map(&mpath, &map)?;

    Ok(ImagingReport {
        image: dest.into(),
        map: mpath,
        bytes: map.next_offset,
        resumed_from,
        bad_bytes: map.bad_ranges.iter().map(|r| r.1).sum(),
        bad_ranges: map.bad_ranges.clone(),
        sha256: map.sha256.clone(),
        completed: map.completed,
        cancelled,
        elapsed_ms: started.elapsed().as_millis(),
    })
}

/// Re-hashes a finished image and compares it with the digest stored in its map.
pub fn verify_image(
    image: &Path,
    control: &Control,
    progress: impl FnMut(u64),
) -> Result<(bool, String)> {
    let map =
        load_map(image)?.ok_or_else(|| Error::Parse("no imaging map next to this image".into()))?;
    let expected = map
        .sha256
        .ok_or_else(|| Error::Parse("the image was not completed".into()))?;
    let src = er_core::ImageFile::open(image)?;
    let got = er_core::hash::sha256_range_controlled(&src, 0, src.len(), control, progress)?;
    Ok((got == expected, got))
}

#[cfg(test)]
mod tests {
    use super::*;
    use er_core::hash::sha256_bytes;
    use er_core::{MemorySource, SourceKind};

    /// A source with unreadable sectors.
    struct Faulty {
        inner: MemorySource,
        bad: Vec<(u64, u64)>,
    }
    impl BlockSource for Faulty {
        fn len(&self) -> u64 {
            self.inner.len()
        }
        fn kind(&self) -> SourceKind {
            SourceKind::PhysicalDevice
        }
        fn label(&self) -> String {
            "faulty-test-disk".into()
        }
        fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
            let end = offset + buf.len() as u64;
            if self.bad.iter().any(|&(o, l)| offset < o + l && o < end) {
                return Err(Error::Io(std::io::Error::other("CRC error (simulated)")));
            }
            self.inner.read_at(offset, buf)
        }
    }

    fn data(n: usize) -> Vec<u8> {
        (0..n).map(|i| (i * 7 % 253) as u8).collect()
    }

    fn opts() -> ImagingOptions {
        ImagingOptions {
            block_size: 64 * 1024,
            fill_byte: 0,
            checkpoint_every: 128 * 1024,
        }
    }

    #[test]
    fn images_with_bad_sector_map() {
        let d = data(1 << 20);
        let bad = vec![(300 * 512, 512), (301 * 512, 512), (1500 * 512, 1024)];
        let src = Faulty {
            inner: MemorySource::new(d.clone()),
            bad: bad.clone(),
        };
        let dir = tempfile::tempdir().unwrap();
        let img = dir.path().join("disk.img");
        let rep = create_image(&src, &img, &opts(), &Control::new(), |_| {}).unwrap();
        let mut expected = d.clone();
        for (o, l) in &bad {
            expected[*o as usize..(*o + *l) as usize].fill(0);
        }
        let written = std::fs::read(&img).unwrap();
        assert_eq!(written, expected);
        assert_eq!(rep.bad_ranges, vec![(300 * 512, 1024), (1500 * 512, 1024)]);
        assert_eq!(
            rep.sha256.as_deref(),
            Some(sha256_bytes(&expected).as_str())
        );
        assert!(rep.completed);
        let (ok, _) = verify_image(&img, &Control::new(), |_| {}).unwrap();
        assert!(ok);
        // Tampering is detected.
        let mut w = written;
        w[10] ^= 1;
        std::fs::write(&img, &w).unwrap();
        assert!(!verify_image(&img, &Control::new(), |_| {}).unwrap().0);
    }

    #[test]
    fn interrupted_imaging_resumes() {
        let d = data(2 << 20);
        let src = MemorySource::new(d.clone());
        let dir = tempfile::tempdir().unwrap();
        let img = dir.path().join("disk.img");
        let ctl = Control::new();
        let rep1 = create_image(&src, &img, &opts(), &ctl, |p| {
            if p.done >= 700 * 1024 {
                ctl.cancel();
            }
        })
        .unwrap();
        assert!(rep1.cancelled && !rep1.completed);
        let rep2 = create_image(&src, &img, &opts(), &Control::new(), |_| {}).unwrap();
        assert!(rep2.completed);
        assert!(rep2.resumed_from >= 700 * 1024);
        assert_eq!(std::fs::read(&img).unwrap(), d);
        assert_eq!(rep2.sha256.unwrap(), sha256_bytes(&d));
    }

    #[test]
    fn never_overwrites_existing_files() {
        let src = MemorySource::new(data(4096));
        let dir = tempfile::tempdir().unwrap();
        let img = dir.path().join("precious.img");
        std::fs::write(&img, b"do not touch").unwrap();
        assert!(create_image(&src, &img, &opts(), &Control::new(), |_| {}).is_err());
        assert_eq!(std::fs::read(&img).unwrap(), b"do not touch");
        // A completed image is not rewritten either.
        let img2 = dir.path().join("done.img");
        create_image(&src, &img2, &opts(), &Control::new(), |_| {}).unwrap();
        assert!(create_image(&src, &img2, &opts(), &Control::new(), |_| {}).is_err());
    }
}
