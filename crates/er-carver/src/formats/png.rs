//! PNG (ISO/IEC 15948). Walks chunks and verifies every chunk CRC-32 up to IEND.
//!
//! When the walk breaks (bad CRC or garbage where a chunk header should be), a **bifragment
//! repair** is attempted: the file is assumed to be split in two sector-aligned pieces with a
//! gap of other data in between (the most common fragmentation pattern on FAT/NTFS). A
//! candidate split is accepted only if the **whole** reassembled file then verifies (every
//! chunk CRC up to IEND), so a repair cannot produce a false "Verified" result.

use super::MIB;
use crate::gap::GapSource;
use crate::signature::{Fragment, Integrity, Measured};
use er_core::{BlockSource, Result, StreamReader};

crate::define_signature!(Png {
    id: "png",
    name: "PNG image",
    ext: "png",
    category: Image,
    max: 256 * MIB,
    magics: [(0, b"\x89PNG\r\n\x1a\n")],
    measure: measure,
});

/// Largest gap (other data between the two pieces) that repair searches.
pub const MAX_GAP: u64 = 8 * MIB;
/// Largest broken chunk for which split points are tried (bounds CPU cost).
const MAX_REPAIR_CHUNK: u32 = 1024 * 1024;
const SECTOR: u64 = 512;
/// Upper bound on reassembly attempts per broken file.
const MAX_ATTEMPTS: u32 = 4096;

enum Walk {
    Complete {
        end: u64,
        damaged: bool,
    },
    /// The walk stopped at `chunk_start` (`chunks` valid chunks before it).
    Broken {
        chunk_start: u64,
        chunks: u32,
        header: Option<(u32, [u8; 4])>,
    },
    NotPng,
}

fn valid_type(t: &[u8]) -> bool {
    t.iter().all(u8::is_ascii_alphabetic)
}

/// `strict`: stop at the first bad CRC (used to locate the break and to verify repairs).
fn walk(src: &dyn BlockSource, offset: u64, max: u64, strict: bool) -> Result<Walk> {
    let mut r = StreamReader::new(src, offset, max);
    let mut sig = [0u8; 8];
    if !r.read_exact(&mut sig)? || &sig != b"\x89PNG\r\n\x1a\n" {
        return Ok(Walk::NotPng);
    }
    let mut chunks = 0u32;
    let mut damaged = false;
    let mut tmp = vec![0u8; 64 * 1024];
    loop {
        let chunk_start = r.position();
        let broken = |header| Walk::Broken {
            chunk_start,
            chunks,
            header,
        };
        let Some(len) = r.read_u32_be()? else {
            return Ok(broken(None));
        };
        let mut ty = [0u8; 4];
        if !r.read_exact(&mut ty)? || len > 0x7FFF_FFFF || !valid_type(&ty) {
            return Ok(if chunks == 0 {
                Walk::NotPng
            } else {
                broken(None)
            });
        }
        if chunks == 0 && (&ty != b"IHDR" || len != 13) {
            return Ok(Walk::NotPng);
        }
        let mut crc = crc32fast::Hasher::new();
        crc.update(&ty);
        let mut left = len as usize;
        while left > 0 {
            let n = left.min(tmp.len());
            if !r.read_exact(&mut tmp[..n])? {
                return Ok(broken(Some((len, ty))));
            }
            crc.update(&tmp[..n]);
            left -= n;
        }
        let Some(stored) = r.read_u32_be()? else {
            return Ok(broken(Some((len, ty))));
        };
        if stored != crc.finalize() {
            if chunks == 0 {
                return Ok(Walk::NotPng);
            }
            if strict {
                return Ok(broken(Some((len, ty))));
            }
            damaged = true;
        }
        chunks += 1;
        if &ty == b"IEND" {
            return Ok(Walk::Complete {
                end: r.position(),
                damaged,
            });
        }
    }
}

fn read_n<const N: usize>(src: &dyn BlockSource, at: u64) -> Result<Option<[u8; N]>> {
    let mut b = [0u8; N];
    Ok(super::read_at_exact(src, at, &mut b)?.then_some(b))
}

/// Tries to find `(split, gap)` such that the PNG at `offset` verifies completely.
fn repair(
    src: &dyn BlockSource,
    offset: u64,
    max: u64,
    chunk_start: u64,
    header: Option<(u32, [u8; 4])>,
) -> Result<Option<(u64, u64, u64)>> {
    // Split points to try, all sector-aligned and after the file start.
    let (lo, hi, next_header) = match header {
        // The chunk header itself is garbage: the break is at (or before) the header.
        None => (chunk_start.saturating_sub(SECTOR - 1), chunk_start, None),
        Some((len, _)) if len <= MAX_REPAIR_CHUNK => {
            // Header was fine (break after its first 8 bytes) — the break lies in data/CRC.
            let data_end = chunk_start + 12 + len as u64;
            (chunk_start + 8, data_end, Some(data_end))
        }
        Some(_) => return Ok(None),
    };
    let first_split = lo.div_ceil(SECTOR) * SECTOR;
    if first_split <= offset {
        return Ok(None);
    }
    let mut attempts = 0u32;
    let mut gap = SECTOR;
    while gap <= MAX_GAP {
        // Cheap filter: after the gap, the next chunk header must look valid.
        let probe = match next_header {
            Some(nh) => nh + gap,
            None => chunk_start + gap,
        };
        let plausible = match read_n::<8>(src, probe)? {
            Some(h) => {
                u32::from_be_bytes([h[0], h[1], h[2], h[3]]) <= 0x7FFF_FFFF && valid_type(&h[4..])
            }
            None => false,
        };
        if plausible {
            let mut split = first_split;
            while split <= hi {
                attempts += 1;
                if attempts > MAX_ATTEMPTS {
                    return Ok(None);
                }
                let view = GapSource::new(src, split, gap);
                if let Walk::Complete {
                    end,
                    damaged: false,
                } = walk(&view, offset, max, true)?
                {
                    if end > split {
                        return Ok(Some((split, gap, end)));
                    }
                }
                split += SECTOR;
            }
        }
        gap += SECTOR;
    }
    Ok(None)
}

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    match walk(src, offset, max, true)? {
        Walk::NotPng => Ok(None),
        Walk::Complete { end, .. } => Ok(Some(Measured::new(end - offset, Integrity::Verified))),
        Walk::Broken {
            chunk_start,
            chunks,
            header,
        } => {
            if let Some((split, gap, end)) = repair(src, offset, max, chunk_start, header)? {
                let first = split - offset;
                let m = Measured::new(end - offset, Integrity::Verified)
                    .fragments(vec![
                        Fragment { offset, length: first },
                        Fragment { offset: split + gap, length: end - split },
                    ])
                    .note(format!("reassembled from 2 fragments (gap of {gap} bytes); all chunk CRCs verified"));
                return Ok(Some(m));
            }
            // No repair: fall back to a tolerant walk (damaged CRCs) or a truncated result.
            match walk(src, offset, max, false)? {
                Walk::Complete { end, damaged } => {
                    let mut m = Measured::new(
                        end - offset,
                        if damaged {
                            Integrity::Damaged
                        } else {
                            Integrity::Verified
                        },
                    );
                    if damaged {
                        m = m.note("one or more chunk CRCs do not match");
                    }
                    Ok(Some(m))
                }
                _ => Ok((chunks >= 2).then(|| {
                    Measured::new(chunk_start - offset, Integrity::Truncated)
                        .note("IEND chunk not found")
                })),
            }
        }
    }
}
