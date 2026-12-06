//! RAR 1.5–4.x and RAR 5. Walks every block, verifying header CRCs, until the end-of-archive
//! block. Archives with encrypted headers (RAR 5 `-hp`) cannot be walked and are not reported.

use super::{read_at_exact, u16le, u32le, GIB};
use crate::signature::{Integrity, Measured};
use er_core::{BlockSource, Result};

crate::define_signature!(Rar {
    id: "rar",
    name: "RAR archive",
    ext: "rar",
    category: Archive,
    max: 8 * GIB,
    magics: [(0, b"Rar!\x1A\x07")],
    measure: measure,
});

fn crc32(src: &dyn BlockSource, pos: u64, len: u64) -> Result<Option<u32>> {
    if len > 1 << 20 {
        return Ok(None);
    }
    let mut b = vec![0u8; len as usize];
    if !read_at_exact(src, pos, &mut b)? {
        return Ok(None);
    }
    Ok(Some(crc32fast::hash(&b)))
}

fn done(
    src: &dyn BlockSource,
    offset: u64,
    end: u64,
    max: u64,
    ended: bool,
    blocks: u32,
) -> Option<Measured> {
    if blocks < 2 || end - offset > max {
        return None;
    }
    Some(if end > src.len() {
        Measured::new(src.len() - offset, Integrity::Truncated)
    } else if ended {
        Measured::new(end - offset, Integrity::Verified)
            .note("all header CRCs verified; end-of-archive block found")
    } else {
        Measured::new(end - offset, Integrity::Truncated).note("end-of-archive block not found")
    })
}

fn measure_v4(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut pos = offset + 7;
    let mut blocks = 0u32;
    let limit = offset + max;
    while pos < limit {
        let mut h = [0u8; 36];
        let n = src.read_at(pos, &mut h)?;
        if n < 7 {
            break;
        }
        let head_crc = u16le(&h, 0);
        let ty = h[2];
        let flags = u16le(&h, 3);
        let size = u16le(&h, 5) as u64;
        if !(0x72..=0x7B).contains(&ty) || size < 7 {
            break;
        }
        if blocks == 0 && ty != 0x73 {
            return Ok(None);
        }
        let Some(c) = crc32(src, pos + 2, size - 2)? else {
            break;
        };
        if c as u16 != head_crc {
            break;
        }
        let mut data = 0u64;
        if flags & 0x8000 != 0 && n >= 11 {
            data = u32le(&h, 7) as u64;
            if ty == 0x74 && flags & 0x100 != 0 && n >= 36 {
                data |= (u32le(&h, 32) as u64) << 32;
            }
        }
        pos += size + data;
        blocks += 1;
        if ty == 0x7B {
            return Ok(done(src, offset, pos, max, true, blocks + 1));
        }
    }
    Ok(done(src, offset, pos, max, false, blocks))
}

fn vint(b: &[u8], p: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for i in 0..10 {
        let x = *b.get(*p)?;
        *p += 1;
        v |= ((x & 0x7F) as u64) << (7 * i);
        if x & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

fn measure_v5(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut pos = offset + 8;
    let mut blocks = 0u32;
    let limit = offset + max;
    while pos < limit {
        let mut h = [0u8; 4 + 3 + 40];
        let n = src.read_at(pos, &mut h)?;
        if n < 7 {
            break;
        }
        let stored = u32le(&h, 0);
        let mut p = 4;
        let Some(hsize) = vint(&h[..n], &mut p) else {
            break;
        };
        if hsize == 0 || hsize > 2 * 1024 * 1024 {
            break;
        }
        let hstart = p;
        let Some(c) = crc32(src, pos + 4, (hstart - 4) as u64 + hsize)? else {
            break;
        };
        if c != stored {
            break;
        }
        let Some(ty) = vint(&h[..n], &mut p) else {
            break;
        };
        let Some(flags) = vint(&h[..n], &mut p) else {
            break;
        };
        if flags & 1 != 0 && vint(&h[..n], &mut p).is_none() {
            break;
        }
        let data = if flags & 2 != 0 {
            match vint(&h[..n], &mut p) {
                Some(d) => d,
                None => break,
            }
        } else {
            0
        };
        if blocks == 0 && ty != 1 {
            return Ok(None); // first block must be the main archive header
        }
        if ty == 4 {
            return Ok(None); // encrypted headers
        }
        pos += hstart as u64 + hsize + data;
        blocks += 1;
        if ty == 5 {
            return Ok(done(src, offset, pos, max, true, blocks + 1));
        }
    }
    Ok(done(src, offset, pos, max, false, blocks))
}

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut sig = [0u8; 8];
    if !read_at_exact(src, offset, &mut sig)? {
        return Ok(None);
    }
    match &sig[6..8] {
        [0x00, _] => measure_v4(src, offset, max),
        [0x01, 0x00] => measure_v5(src, offset, max),
        _ => Ok(None),
    }
}
