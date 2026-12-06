//! 7-Zip archives. The signature header carries the location of the end header and two CRCs.

use super::{read_at_exact, u32le, u64le, GIB, MIB};
use crate::signature::{Integrity, Measured};
use er_core::{BlockSource, Result};

crate::define_signature!(SevenZip {
    id: "7z",
    name: "7-Zip archive",
    ext: "7z",
    category: Archive,
    max: 16 * GIB,
    magics: [(0, b"7z\xBC\xAF\x27\x1C")],
    measure: measure,
});

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut h = [0u8; 32];
    if !read_at_exact(src, offset, &mut h)? || h[6] != 0 {
        return Ok(None);
    }
    if crc32fast::hash(&h[12..32]) != u32le(&h, 8) {
        return Ok(None);
    }
    let next_off = u64le(&h, 12);
    let next_size = u64le(&h, 20);
    let next_crc = u32le(&h, 28);
    let Some(len) = 32u64
        .checked_add(next_off)
        .and_then(|v| v.checked_add(next_size))
    else {
        return Ok(None);
    };
    if next_size == 0 || len > max {
        return Ok(None);
    }
    let avail = src.len() - offset;
    if len > avail {
        return Ok(Some(
            Measured::new(avail, Integrity::Truncated)
                .note("end header beyond the end of the source"),
        ));
    }
    if next_size > 64 * MIB {
        return Ok(Some(Measured::new(len, Integrity::Structural)));
    }
    let mut nh = vec![0u8; next_size as usize];
    src.read_exact_at(offset + 32 + next_off, &mut nh)?;
    if crc32fast::hash(&nh) == next_crc {
        Ok(Some(Measured::new(len, Integrity::Verified)))
    } else {
        Ok(Some(
            Measured::new(len, Integrity::Damaged).note("end header CRC mismatch"),
        ))
    }
}
