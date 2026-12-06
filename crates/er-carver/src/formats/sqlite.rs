//! SQLite 3 database files. Size = page size × in-header database size (when valid).

use super::{read_at_exact, u16be, u32be, GIB};
use crate::signature::{Integrity, Measured};
use er_core::{BlockSource, Result};

crate::define_signature!(Sqlite {
    id: "sqlite",
    name: "SQLite database",
    ext: "sqlite",
    category: Database,
    max: 8 * GIB,
    magics: [(0, b"SQLite format 3\0")],
    measure: measure,
});

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut h = [0u8; 100];
    if !read_at_exact(src, offset, &mut h)? || &h[..16] != b"SQLite format 3\0" {
        return Ok(None);
    }
    let raw = u16be(&h, 16) as u64;
    let page = if raw == 1 { 65536 } else { raw };
    if !page.is_power_of_two() || !(512..=65536).contains(&page) {
        return Ok(None);
    }
    if !(1..=2).contains(&h[18])
        || !(1..=2).contains(&h[19])
        || h[21] != 64
        || h[22] != 32
        || h[23] != 32
    {
        return Ok(None);
    }
    let change_counter = u32be(&h, 24);
    let pages = u32be(&h, 28) as u64;
    let valid_for = u32be(&h, 92);
    if pages == 0 || valid_for != change_counter {
        // Legacy writers do not maintain the in-header size; the length cannot be trusted.
        return Ok(None);
    }
    let len = page * pages;
    if len > max {
        return Ok(None);
    }
    let avail = src.len() - offset;
    if len > avail {
        return Ok(Some(
            Measured::new(avail, Integrity::Truncated)
                .note("database extends beyond the end of the source"),
        ));
    }
    Ok(Some(Measured::new(len, Integrity::Structural)))
}
