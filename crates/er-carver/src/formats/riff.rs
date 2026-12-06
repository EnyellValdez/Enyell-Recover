//! RIFF containers: WAV audio, AVI video, WebP images.

use super::{read_at_exact, u32le, GIB};
use crate::signature::{Category, Integrity, Measured};
use er_core::{BlockSource, Result};

crate::define_signature!(Riff {
    id: "riff",
    name: "RIFF media (WAV / AVI / WebP)",
    ext: "riff",
    category: Other,
    max: 4 * GIB + 8,
    magics: [(0, b"RIFF")],
    measure: measure,
});

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut h = [0u8; 16];
    if !read_at_exact(src, offset, &mut h)? {
        return Ok(None);
    }
    let size = u32le(&h, 4) as u64;
    let (ext, cat) = match &h[8..12] {
        b"WAVE" => ("wav", Category::Audio),
        b"AVI " => ("avi", Category::Video),
        b"WEBP" => ("webp", Category::Image),
        _ => return Ok(None),
    };
    if size < 12
        || !h[12..16]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b' ')
    {
        return Ok(None);
    }
    let len = 8 + size + (size & 1);
    if len > max {
        return Ok(None);
    }
    let avail = src.len() - offset;
    if len > avail {
        return Ok(Some(
            Measured::new(avail, Integrity::Truncated)
                .ext(ext)
                .cat(cat)
                .note("container extends beyond the end of the source"),
        ));
    }
    Ok(Some(
        Measured::new(len, Integrity::Structural).ext(ext).cat(cat),
    ))
}
