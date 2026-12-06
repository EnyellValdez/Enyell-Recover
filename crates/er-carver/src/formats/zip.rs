//! ZIP (PKWARE APPNOTE) and ZIP-based formats (DOCX, XLSX, PPTX, EPUB, JAR, APK).
//!
//! The archive end is the End Of Central Directory record whose central-directory offset and
//! size are consistent with the archive start (ZIP64 supported). Local headers are walked first
//! when their sizes are known, so the EOCD search is short.

use super::{read_at_exact, u16le, u32le, u64le, GIB, MIB};
use crate::signature::{Category, Integrity, Measured};
use er_core::{BlockSource, Result, StreamReader};

crate::define_signature!(Zip {
    id: "zip",
    name: "ZIP archive / Office document",
    ext: "zip",
    category: Archive,
    max: 8 * GIB,
    magics: [(0, b"PK\x03\x04")],
    measure: measure,
});

const FALLBACK_SEARCH: u64 = 256 * MIB;
const CD_SEARCH: u64 = 64 * MIB;

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut lh = [0u8; 30];
    if !read_at_exact(src, offset, &mut lh)? || &lh[0..4] != b"PK\x03\x04" {
        return Ok(None);
    }
    let version = u16le(&lh, 4);
    let method = u16le(&lh, 8);
    let name_len = u16le(&lh, 26);
    if version > 100
        || name_len == 0
        || name_len > 1024
        || !matches!(method, 0 | 1 | 6 | 8 | 9 | 12 | 14 | 93 | 95 | 98 | 99)
    {
        return Ok(None);
    }

    // 1. Walk local file headers while compressed sizes are known.
    let mut p = offset;
    let mut cd_start = None;
    loop {
        let mut h = [0u8; 30];
        if !read_at_exact(src, p, &mut h)? {
            break;
        }
        if &h[0..4] == b"PK\x03\x04" {
            let flags = u16le(&h, 6);
            let csize = u32le(&h, 18);
            if flags & 0x08 != 0 || csize == 0xFFFF_FFFF {
                break; // sizes in a data descriptor / ZIP64: fall back to searching
            }
            p += 30 + u16le(&h, 26) as u64 + u16le(&h, 28) as u64 + csize as u64;
            if p - offset > max {
                return Ok(None);
            }
            continue;
        }
        if &h[0..4] == b"PK\x01\x02" {
            cd_start = Some(p);
        }
        break;
    }

    // 2. Find a consistent End Of Central Directory record.
    let (from, limit) = match cd_start {
        Some(cd) => (cd, CD_SEARCH),
        None => (offset + 30, FALLBACK_SEARCH),
    };
    let mut r = StreamReader::new(src, from, limit.min(max));
    while let Some(pos) = r.find(b"PK\x05\x06")? {
        if let Some(m) = check_eocd(src, offset, pos)? {
            return Ok(Some(m));
        }
        r.skip(1);
    }
    Ok(None)
}

fn check_eocd(src: &dyn BlockSource, start: u64, pos: u64) -> Result<Option<Measured>> {
    let mut e = [0u8; 22];
    if !read_at_exact(src, pos, &mut e)? {
        return Ok(None);
    }
    let (disk, cd_disk) = (u16le(&e, 4), u16le(&e, 6));
    let (n_disk, n_total) = (u16le(&e, 8), u16le(&e, 10));
    let (mut cd_size, mut cd_off) = (u32le(&e, 12) as u64, u32le(&e, 16) as u64);
    let mut entries = n_total as u64;
    let comment = u16le(&e, 20) as u64;
    if disk != 0 || cd_disk != 0 || n_disk != n_total {
        return Ok(None);
    }
    let rel_eocd = pos - start;
    let zip64 = cd_off == 0xFFFF_FFFF || cd_size == 0xFFFF_FFFF || n_total == 0xFFFF;
    if zip64 {
        if pos < start + 20 {
            return Ok(None);
        }
        let mut loc = [0u8; 20];
        if !read_at_exact(src, pos - 20, &mut loc)? || &loc[0..4] != b"PK\x06\x07" {
            return Ok(None);
        }
        let rec_rel = u64le(&loc, 8);
        let mut rec = [0u8; 56];
        if !read_at_exact(src, start + rec_rel, &mut rec)? || &rec[0..4] != b"PK\x06\x06" {
            return Ok(None);
        }
        entries = u64le(&rec, 32);
        cd_size = u64le(&rec, 40);
        cd_off = u64le(&rec, 48);
        if cd_off.checked_add(cd_size) != Some(rec_rel) {
            return Ok(None);
        }
    } else if cd_off + cd_size != rel_eocd {
        return Ok(None);
    }
    if entries == 0 {
        return Ok(None);
    }
    let mut sig = [0u8; 4];
    if !read_at_exact(src, start + cd_off, &mut sig)? || &sig != b"PK\x01\x02" {
        return Ok(None);
    }
    let len = rel_eocd + 22 + comment;
    if start + len > src.len() {
        return Ok(Some(
            Measured::new(src.len() - start, Integrity::Truncated)
                .note("archive comment cut by end of source"),
        ));
    }
    let (ext, cat) = classify(src, start + cd_off, cd_size, entries)?;
    Ok(Some(
        Measured::new(len, Integrity::Verified).ext(ext).cat(cat),
    ))
}

/// Identifies ZIP-based container formats from central-directory names.
fn classify(
    src: &dyn BlockSource,
    cd: u64,
    cd_size: u64,
    entries: u64,
) -> Result<(&'static str, Category)> {
    let size = cd_size.min(16 * MIB) as usize;
    let mut buf = vec![0u8; size];
    if !read_at_exact(src, cd, &mut buf)? {
        return Ok(("zip", Category::Archive));
    }
    let (mut ct, mut word, mut xl, mut ppt, mut manifest, mut dex, mut android, mut container) =
        (false, false, false, false, false, false, false, false);
    let mut p = 0usize;
    for _ in 0..entries.min(20_000) {
        if p + 46 > buf.len() || &buf[p..p + 4] != b"PK\x01\x02" {
            break;
        }
        let nl = u16le(&buf, p + 28) as usize;
        let el = u16le(&buf, p + 30) as usize;
        let cl = u16le(&buf, p + 32) as usize;
        if p + 46 + nl > buf.len() {
            break;
        }
        let name = &buf[p + 46..p + 46 + nl];
        ct |= name == b"[Content_Types].xml";
        word |= name.starts_with(b"word/");
        xl |= name.starts_with(b"xl/");
        ppt |= name.starts_with(b"ppt/");
        manifest |= name == b"META-INF/MANIFEST.MF";
        dex |= name == b"classes.dex";
        android |= name == b"AndroidManifest.xml";
        container |= name == b"META-INF/container.xml";
        p += 46 + nl + el + cl;
    }
    Ok(match () {
        _ if ct && word => ("docx", Category::Document),
        _ if ct && xl => ("xlsx", Category::Document),
        _ if ct && ppt => ("pptx", Category::Document),
        _ if android && dex => ("apk", Category::Executable),
        _ if container => ("epub", Category::Document),
        _ if manifest => ("jar", Category::Executable),
        _ => ("zip", Category::Archive),
    })
}
