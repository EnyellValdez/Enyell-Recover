//! ISO Base Media File Format (ISO/IEC 14496-12): MP4, MOV, M4A, 3GP, HEIC, AVIF, CR3.
//! Walks top-level boxes; the brand in `ftyp` selects the extension.

use super::{u32be, GIB};
use crate::signature::{Category, Integrity, Measured};
use er_core::{BlockSource, Result, StreamReader};

crate::define_signature!(IsoBmff {
    id: "isobmff",
    name: "MP4 / MOV / HEIC (ISO media)",
    ext: "mp4",
    category: Video,
    max: 16 * GIB,
    magics: [(4, b"ftyp")],
    measure: measure,
});

const TOP_LEVEL: &[&[u8; 4]] = &[
    b"moov", b"mdat", b"free", b"skip", b"wide", b"uuid", b"meta", b"moof", b"mfra", b"styp",
    b"sidx", b"ssix", b"prft", b"pdin", b"emsg", b"pnot", b"junk",
];

fn brand_kind(b: &[u8]) -> (&'static str, Category) {
    match b {
        b"qt  " => ("mov", Category::Video),
        b"M4A " | b"M4B " => ("m4a", Category::Audio),
        b"heic" | b"heix" | b"mif1" | b"msf1" | b"hevc" => ("heic", Category::Image),
        b"avif" | b"avis" => ("avif", Category::Image),
        b"crx " => ("cr3", Category::Image),
        b"3gp4" | b"3gp5" | b"3gp6" | b"3g2a" => ("3gp", Category::Video),
        _ => ("mp4", Category::Video),
    }
}

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut r = StreamReader::new(src, offset, max);
    let mut pos = offset;
    let mut brand = [0u8; 4];
    let (mut first, mut moov, mut mdat) = (true, false, false);
    loop {
        r.seek(pos);
        let mut h = [0u8; 16];
        if !r.read_exact(&mut h[..8])? {
            break;
        }
        let size32 = u32be(&h, 0) as u64;
        let ty: [u8; 4] = h[4..8].try_into().unwrap();
        if first {
            if &ty != b"ftyp" || !(16..=4096).contains(&size32) || !r.read_exact(&mut brand)? {
                return Ok(None);
            }
            if !brand.iter().all(|c| c.is_ascii_graphic() || *c == b' ') {
                return Ok(None);
            }
            first = false;
        } else if !TOP_LEVEL.contains(&&ty) {
            break;
        }
        let size = match size32 {
            0 => break, // "extends to end of file": unknowable on a raw device
            1 => {
                r.seek(pos + 8);
                match r.read_u64_be()? {
                    Some(s) if s >= 16 => s,
                    _ => break,
                }
            }
            n if n < 8 => break,
            n => n,
        };
        if (pos - offset).saturating_add(size) > max {
            break;
        }
        moov |= &ty == b"moov";
        mdat |= &ty == b"mdat";
        pos += size;
    }
    if !(moov || mdat) {
        return Ok(None);
    }
    let (ext, cat) = brand_kind(&brand);
    let avail = src.len() - offset;
    let len = pos - offset;
    if len > avail {
        return Ok(Some(
            Measured::new(avail, Integrity::Truncated)
                .ext(ext)
                .cat(cat)
                .note("last box extends beyond the end of the source"),
        ));
    }
    let integrity = if moov && mdat {
        Integrity::Verified
    } else {
        Integrity::Damaged
    };
    let mut m = Measured::new(len, integrity).ext(ext).cat(cat);
    if !(moov && mdat) {
        m = m.note(if moov {
            "media data (mdat) missing"
        } else {
            "movie header (moov) missing"
        });
    }
    Ok(Some(m))
}
