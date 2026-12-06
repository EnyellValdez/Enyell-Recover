//! GIF87a / GIF89a. Walks image descriptors, extensions and data sub-blocks to the trailer.

use super::MIB;
use crate::signature::{Integrity, Measured};
use er_core::{BlockSource, Result, StreamReader};

crate::define_signature!(Gif {
    id: "gif",
    name: "GIF image",
    ext: "gif",
    category: Image,
    max: 64 * MIB,
    magics: [(0, b"GIF87a"), (0, b"GIF89a")],
    measure: measure,
});

fn skip_sub_blocks(r: &mut StreamReader<'_>) -> Result<bool> {
    loop {
        match r.read_u8()? {
            None => return Ok(false),
            Some(0) => return Ok(true),
            Some(n) => {
                if !r.skip(n as u64) {
                    return Ok(false);
                }
            }
        }
    }
}

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut r = StreamReader::new(src, offset, max);
    let mut h = [0u8; 13];
    if !r.read_exact(&mut h)? {
        return Ok(None);
    }
    let w = u16::from_le_bytes([h[6], h[7]]);
    let ht = u16::from_le_bytes([h[8], h[9]]);
    if w == 0 || ht == 0 {
        return Ok(None);
    }
    let packed = h[10];
    if packed & 0x80 != 0 && !r.skip(3u64 << ((packed & 7) + 1)) {
        return Ok(None);
    }
    let mut images = 0u32;
    loop {
        let at = r.position();
        let cut = |images: u32| {
            (images > 0)
                .then(|| Measured::new(at - offset, Integrity::Truncated).note("trailer not found"))
        };
        match r.read_u8()? {
            Some(0x2C) => {
                let mut d = [0u8; 9];
                if !r.read_exact(&mut d)? {
                    return Ok(cut(images));
                }
                if d[8] & 0x80 != 0 && !r.skip(3u64 << ((d[8] & 7) + 1)) {
                    return Ok(cut(images));
                }
                match r.read_u8()? {
                    Some(lzw) if (1..=11).contains(&lzw) => {}
                    _ => return Ok(cut(images)),
                }
                if !skip_sub_blocks(&mut r)? {
                    return Ok(cut(images));
                }
                images += 1;
            }
            Some(0x21) => {
                if r.read_u8()?.is_none() || !skip_sub_blocks(&mut r)? {
                    return Ok(cut(images));
                }
            }
            Some(0x3B) => {
                if images == 0 {
                    return Ok(None);
                }
                return Ok(Some(Measured::new(
                    r.position() - offset,
                    Integrity::Verified,
                )));
            }
            _ => return Ok(cut(images)),
        }
    }
}
