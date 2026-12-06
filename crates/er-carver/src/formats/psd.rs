//! Adobe Photoshop PSD / PSB. Walks the four length-prefixed sections and computes the size of
//! the composite image data (raw or RLE with its byte-count table).

use super::{read_at_exact, GIB};
use crate::signature::{Integrity, Measured};
use er_core::{BlockSource, Result};

crate::define_signature!(Psd {
    id: "psd",
    name: "Photoshop document",
    ext: "psd",
    category: Image,
    max: 8 * GIB,
    magics: [(0, b"8BPS")],
    measure: measure,
});

fn be(b: &[u8]) -> u64 {
    b.iter().fold(0u64, |a, &x| (a << 8) | x as u64)
}

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut h = [0u8; 26];
    if !read_at_exact(src, offset, &mut h)? {
        return Ok(None);
    }
    let version = be(&h[4..6]);
    let psb = match version {
        1 => false,
        2 => true,
        _ => return Ok(None),
    };
    let channels = be(&h[12..14]);
    let height = be(&h[14..18]);
    let width = be(&h[18..22]);
    let depth = be(&h[22..24]);
    let mode = be(&h[24..26]);
    let dim_max = if psb { 300_000 } else { 30_000 };
    if h[6..12].iter().any(|&b| b != 0)
        || !(1..=56).contains(&channels)
        || !(1..=dim_max).contains(&height)
        || !(1..=dim_max).contains(&width)
        || ![1, 8, 16, 32].contains(&depth)
        || ![0, 1, 2, 3, 4, 7, 8, 9].contains(&mode)
    {
        return Ok(None);
    }
    let limit = offset + max;
    let mut pos = offset + 26;
    let mut len = [0u8; 8];
    // Color mode data, image resources (u32), layer & mask info (u32 / u64 in PSB).
    for (i, width_bytes) in [4usize, 4, if psb { 8 } else { 4 }].into_iter().enumerate() {
        if !read_at_exact(src, pos, &mut len[..width_bytes])? {
            return Ok(None);
        }
        let l = be(&len[..width_bytes]);
        if i == 1 && l >= 4 {
            let mut tag = [0u8; 4];
            if !read_at_exact(src, pos + 4, &mut tag)? || &tag != b"8BIM" {
                return Ok(None);
            }
        }
        pos += width_bytes as u64 + l;
        if pos > limit {
            return Ok(None);
        }
    }
    let mut comp = [0u8; 2];
    if !read_at_exact(src, pos, &mut comp)? {
        return Ok(None);
    }
    pos += 2;
    let rows = channels * height;
    let row_bytes = (width * depth).div_ceil(8);
    let end = match be(&comp) {
        0 => pos + rows * row_bytes,
        1 => {
            let entry = if psb { 4 } else { 2 };
            let table_len = rows * entry;
            if table_len > 64 << 20 {
                return Ok(None);
            }
            let mut t = vec![0u8; table_len as usize];
            if !read_at_exact(src, pos, &mut t)? {
                return Ok(None);
            }
            let mut sum = 0u64;
            for c in t.chunks_exact(entry as usize) {
                let n = be(c);
                // A PackBits row is never more than ~row_bytes * 1.01 + 2 bytes.
                if n == 0 || n > row_bytes + row_bytes / 64 + 4 {
                    return Ok(None);
                }
                sum += n;
            }
            pos + table_len + sum
        }
        _ => return Ok(None), // ZIP-compressed composite: end cannot be computed
    };
    if end > limit {
        return Ok(None);
    }
    let m = if end > src.len() {
        Measured::new(src.len() - offset, Integrity::Truncated)
    } else {
        Measured::new(end - offset, Integrity::Structural)
    };
    Ok(Some(if psb { m.ext("psb") } else { m }))
}
