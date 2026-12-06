//! PDF (ISO 32000). Finds the `%%EOF` that closes the document, following incremental
//! updates (a new body/xref section right after an `%%EOF`).

use super::{read_at_exact, MIB};
use crate::signature::{Integrity, Measured};
use er_core::{BlockSource, Result, StreamReader};

crate::define_signature!(Pdf {
    id: "pdf",
    name: "PDF document",
    ext: "pdf",
    category: Document,
    max: 512 * MIB,
    magics: [(0, b"%PDF-")],
    measure: measure,
});

fn is_ws(c: u8) -> bool {
    matches!(c, b' ' | b'\r' | b'\n' | b'\t' | b'\x0c' | 0)
}

/// True if the bytes at `pos` start another revision of the document (`xref` or `N G obj`).
fn continues_with_update(src: &dyn BlockSource, pos: u64) -> Result<bool> {
    let mut b = [0u8; 64];
    let n = src.read_at(pos, &mut b)?;
    let s = &b[..n];
    let s = &s[s.iter().position(|&c| !is_ws(c)).unwrap_or(s.len())..];
    if s.starts_with(b"xref") {
        return Ok(true);
    }
    // N G obj
    let mut i = 0;
    let digits = |s: &[u8], i: &mut usize| {
        let st = *i;
        while *i < s.len() && s[*i].is_ascii_digit() {
            *i += 1;
        }
        *i > st
    };
    if !digits(s, &mut i) || i >= s.len() || s[i] != b' ' {
        return Ok(false);
    }
    i += 1;
    if !digits(s, &mut i) || i >= s.len() || s[i] != b' ' {
        return Ok(false);
    }
    i += 1;
    Ok(s[i..].starts_with(b"obj"))
}

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut h = [0u8; 8];
    if !read_at_exact(src, offset, &mut h)? {
        return Ok(None);
    }
    if &h[..5] != b"%PDF-" || !matches!(h[5], b'1' | b'2') || h[6] != b'.' || !h[7].is_ascii_digit()
    {
        return Ok(None);
    }
    let mut r = StreamReader::new(src, offset + 8, max - 8);
    loop {
        let Some(eof) = r.find(b"%%EOF")? else {
            return Ok(None);
        };
        let mut end = eof + 5;
        let mut tail = [0u8; 2];
        let n = src.read_at(end, &mut tail)?;
        if n >= 1 && tail[0] == b'\r' {
            end += 1;
            if n >= 2 && tail[1] == b'\n' {
                end += 1;
            }
        } else if n >= 1 && tail[0] == b'\n' {
            end += 1;
        }
        if continues_with_update(src, end)? {
            r.seek(end);
            continue;
        }
        // `startxref` must precede the final %%EOF in a well-formed file.
        let from = eof.saturating_sub(1024).max(offset);
        let mut window = vec![0u8; (eof - from) as usize];
        src.read_exact_at(from, &mut window)?;
        let has_xref = window.windows(9).any(|w| w == b"startxref");
        let integrity = if has_xref {
            Integrity::Verified
        } else {
            Integrity::Structural
        };
        return Ok(Some(Measured::new(end - offset, integrity)));
    }
}
