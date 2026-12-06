//! Windows bitmap. Length from the file header, validated against the DIB header geometry.

use super::{read_at_exact, u16le, u32le, MIB};
use crate::signature::{Integrity, Measured};
use er_core::{BlockSource, Result};

crate::define_signature!(Bmp {
    id: "bmp",
    name: "Bitmap image",
    ext: "bmp",
    category: Image,
    max: 512 * MIB,
    magics: [(0, b"BM")],
    measure: measure,
});

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut h = [0u8; 54];
    if !read_at_exact(src, offset, &mut h[..26])? {
        return Ok(None);
    }
    let size = u32le(&h, 2) as u64;
    let data_off = u32le(&h, 10) as u64;
    let dib = u32le(&h, 14) as u64;
    if &h[0..2] != b"BM" || u32le(&h, 6) != 0 || !matches!(dib, 12 | 40 | 52 | 56 | 64 | 108 | 124)
    {
        return Ok(None);
    }
    if size < 26 || size > max || data_off < 14 + dib || data_off >= size {
        return Ok(None);
    }
    let (w, hgt, planes, bpp, comp) = if dib == 12 {
        (
            u16le(&h, 18) as i64,
            u16le(&h, 20) as i64,
            u16le(&h, 22),
            u16le(&h, 24),
            0u32,
        )
    } else {
        if !read_at_exact(src, offset, &mut h)? {
            return Ok(None);
        }
        (
            u32le(&h, 18) as i32 as i64,
            (u32le(&h, 22) as i32 as i64).abs(),
            u16le(&h, 26),
            u16le(&h, 28),
            u32le(&h, 30),
        )
    };
    if planes != 1
        || !matches!(bpp, 1 | 4 | 8 | 16 | 24 | 32)
        || !(1..=50_000).contains(&w)
        || !(1..=50_000).contains(&hgt)
        || comp > 13
    {
        return Ok(None);
    }
    if comp == 0 {
        let row = (w as u64 * bpp as u64).div_ceil(32) * 4;
        if data_off + row * hgt as u64 > size {
            return Ok(None);
        }
    }
    let avail = src.len() - offset;
    if size > avail {
        return Ok(Some(
            Measured::new(avail, Integrity::Truncated)
                .note("image extends beyond the end of the source"),
        ));
    }
    Ok(Some(Measured::new(size, Integrity::Structural)))
}
