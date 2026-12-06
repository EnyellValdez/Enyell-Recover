//! Matroska / WebM (EBML). Parses the EBML header (DocType) and the Segment element; the end
//! is the declared Segment size or, for live-written files with unknown size, the end of the
//! last recognised top-level element.

use super::{read_at_exact, GIB};
use crate::signature::{Integrity, Measured};
use er_core::{BlockSource, Result};

crate::define_signature!(Matroska {
    id: "mkv",
    name: "Matroska / WebM video",
    ext: "mkv",
    category: Video,
    max: 16 * GIB,
    magics: [(0, b"\x1A\x45\xDF\xA3")],
    measure: measure,
});

/// Reads an EBML variable-length integer. `keep_marker` for element IDs.
/// Returns (value, length, all_ones).
fn vint(src: &dyn BlockSource, pos: u64, keep_marker: bool) -> Result<Option<(u64, u64, bool)>> {
    let mut b = [0u8; 8];
    if !read_at_exact(src, pos, &mut b[..1])? || b[0] == 0 {
        return Ok(None);
    }
    let len = b[0].leading_zeros() as usize + 1;
    if len > 8 || (keep_marker && len > 4) || !read_at_exact(src, pos, &mut b[..len])? {
        return Ok(None);
    }
    let mask = (0xFFu16 >> len) as u8;
    let mut v = if keep_marker {
        b[0] as u64
    } else {
        (b[0] & mask) as u64
    };
    let mut ones = b[0] & mask == mask;
    for &x in &b[1..len] {
        v = (v << 8) | x as u64;
        ones &= x == 0xFF;
    }
    Ok(Some((v, len as u64, ones && !keep_marker)))
}

/// Reads an element header: (id, data start, size or None if unknown).
fn element(src: &dyn BlockSource, pos: u64) -> Result<Option<(u64, u64, Option<u64>)>> {
    let Some((id, il, _)) = vint(src, pos, true)? else {
        return Ok(None);
    };
    let Some((size, sl, unknown)) = vint(src, pos + il, false)? else {
        return Ok(None);
    };
    Ok(Some((id, pos + il + sl, (!unknown).then_some(size))))
}

const SEGMENT: u64 = 0x1853_8067;
const TOP_LEVEL: [u64; 10] = [
    0x114D_9B74,
    0x1549_A966,
    0x1654_AE6B,
    0x1F43_B675,
    0x1C53_BB6B,
    0x1941_A469,
    0x1043_A770,
    0x1254_C367,
    0xEC,
    0xBF,
];

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let Some((id, data, Some(hsize))) = element(src, offset)? else {
        return Ok(None);
    };
    if id != 0x1A45_DFA3 || hsize > 4096 {
        return Ok(None);
    }
    // DocType (0x4282) inside the EBML header.
    let mut doctype = None;
    let mut p = data;
    while p < data + hsize {
        let Some((cid, cdata, Some(csize))) = element(src, p)? else {
            return Ok(None);
        };
        if cid == 0x4282 && csize <= 32 {
            let mut s = vec![0u8; csize as usize];
            if read_at_exact(src, cdata, &mut s)? {
                doctype = Some(
                    String::from_utf8_lossy(&s)
                        .trim_end_matches('\0')
                        .to_string(),
                );
            }
        }
        p = cdata + csize;
    }
    let ext = match doctype.as_deref() {
        Some("matroska") => "mkv",
        Some("webm") => "webm",
        _ => return Ok(None),
    };
    let seg_pos = data + hsize;
    let Some((sid, sdata, ssize)) = element(src, seg_pos)? else {
        return Ok(None);
    };
    if sid != SEGMENT {
        return Ok(None);
    }
    let limit = offset + max;
    let (end, note) = match ssize {
        Some(sz) => (sdata + sz, "declared Segment size"),
        None => {
            // Unknown size: follow top-level elements.
            let mut p = sdata;
            while p < limit {
                match element(src, p)? {
                    Some((cid, cdata, Some(csz))) if TOP_LEVEL.contains(&cid) => p = cdata + csz,
                    _ => break,
                }
            }
            if p == sdata {
                return Ok(None);
            }
            (p, "Segment of unknown size; end of last top-level element")
        }
    };
    if end > limit {
        return Ok(None);
    }
    let available = src.len();
    let m = if end > available {
        Measured::new(available - offset, Integrity::Truncated)
            .note("Segment extends past the end of the source")
    } else {
        Measured::new(end - offset, Integrity::Structural).note(note)
    };
    Ok(Some(m.ext(ext)))
}
