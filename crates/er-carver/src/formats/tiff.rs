//! TIFF and TIFF-based camera RAW (CR2, NEF, ARW, DNG, PEF). Walks every IFD (including
//! SubIFDs and the EXIF/GPS/Interop IFDs) and takes the furthest byte referenced by any tag:
//! strips, tiles, embedded JPEG previews and out-of-line values.

use super::{read_at_exact, MIB};
use crate::signature::{Integrity, Measured};
use er_core::{BlockSource, Result};

crate::define_signature!(Tiff {
    id: "tiff",
    name: "TIFF image / camera RAW",
    ext: "tif",
    category: Image,
    max: 512 * MIB,
    magics: [(0, b"II*\0"), (0, b"MM\0*")],
    measure: measure,
});

fn type_size(t: u16) -> Option<u64> {
    Some(match t {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 => 8,
        _ => return None,
    })
}

struct Ctx<'a> {
    src: &'a dyn BlockSource,
    base: u64,
    big: bool,
    max: u64,
    end: u64,
    visited: Vec<u64>,
    has_image: bool,
    make: String,
    dng: bool,
}

impl Ctx<'_> {
    fn u16(&self, b: &[u8]) -> u16 {
        if self.big {
            u16::from_be_bytes([b[0], b[1]])
        } else {
            u16::from_le_bytes([b[0], b[1]])
        }
    }
    fn u32(&self, b: &[u8]) -> u32 {
        let a = [b[0], b[1], b[2], b[3]];
        if self.big {
            u32::from_be_bytes(a)
        } else {
            u32::from_le_bytes(a)
        }
    }
    fn mark(&mut self, off: u64, len: u64) -> bool {
        if off.saturating_add(len) > self.max {
            return false;
        }
        self.end = self.end.max(off + len);
        true
    }
    /// Reads `count` values (SHORT or LONG) of a tag.
    fn values(&self, ty: u16, count: u64, field: &[u8]) -> Result<Option<Vec<u64>>> {
        let sz = match ty {
            3 => 2,
            4 | 13 => 4,
            _ => return Ok(None),
        };
        if count == 0 || count > 1 << 20 {
            return Ok(None);
        }
        let total = sz * count;
        let raw = if total <= 4 {
            field[..total as usize].to_vec()
        } else {
            let mut v = vec![0u8; total as usize];
            if !read_at_exact(self.src, self.base + self.u32(field) as u64, &mut v)? {
                return Ok(None);
            }
            v
        };
        Ok(Some(
            raw.chunks_exact(sz as usize)
                .map(|c| {
                    if sz == 2 {
                        self.u16(c) as u64
                    } else {
                        self.u32(c) as u64
                    }
                })
                .collect(),
        ))
    }

    fn ifd(&mut self, off: u64, depth: u32) -> Result<bool> {
        if off < 8
            || off >= self.max
            || depth > 8
            || self.visited.len() > 64
            || self.visited.contains(&off)
        {
            return Ok(false);
        }
        self.visited.push(off);
        let mut c = [0u8; 2];
        if !read_at_exact(self.src, self.base + off, &mut c)? {
            return Ok(false);
        }
        let n = self.u16(&c) as u64;
        if n == 0 || n > 1000 {
            return Ok(false);
        }
        let mut t = vec![0u8; (n * 12 + 4) as usize];
        if !read_at_exact(self.src, self.base + off + 2, &mut t)? {
            return Ok(false);
        }
        self.mark(off, 2 + n * 12 + 4);
        let mut strips: (Vec<u64>, Vec<u64>) = (vec![], vec![]);
        let mut tiles: (Vec<u64>, Vec<u64>) = (vec![], vec![]);
        let mut jpeg = (0u64, 0u64);
        let mut children = vec![];
        let mut valid_entries = 0;
        for e in t[..(n * 12) as usize].chunks_exact(12) {
            let tag = self.u16(&e[0..2]);
            let ty = self.u16(&e[2..4]);
            let count = self.u32(&e[4..8]) as u64;
            let field = &e[8..12];
            let Some(sz) = type_size(ty) else { continue };
            valid_entries += 1;
            let total = sz.saturating_mul(count);
            if total > 4 && !self.mark(self.u32(field) as u64, total) {
                return Ok(false);
            }
            match tag {
                256 => self.has_image = true,
                271 if ty == 2 => {
                    let mut s = vec![0u8; total.min(64) as usize];
                    let at = if total <= 4 {
                        None
                    } else {
                        Some(self.base + self.u32(field) as u64)
                    };
                    match at {
                        Some(a) if read_at_exact(self.src, a, &mut s)? => {}
                        Some(_) => {}
                        None => s.copy_from_slice(&field[..total as usize]),
                    }
                    self.make = String::from_utf8_lossy(&s).to_ascii_uppercase();
                }
                273 => strips.0 = self.values(ty, count, field)?.unwrap_or_default(),
                279 => strips.1 = self.values(ty, count, field)?.unwrap_or_default(),
                324 => tiles.0 = self.values(ty, count, field)?.unwrap_or_default(),
                325 => tiles.1 = self.values(ty, count, field)?.unwrap_or_default(),
                513 => jpeg.0 = self.u32(field) as u64,
                514 => jpeg.1 = self.u32(field) as u64,
                50706 => self.dng = true,
                330 => children.extend(self.values(ty, count, field)?.unwrap_or_default()),
                34665 | 34853 | 40965 => children.push(self.u32(field) as u64),
                _ => {}
            }
        }
        if valid_entries * 2 < n {
            return Ok(false); // mostly garbage
        }
        for (offs, lens) in [strips, tiles] {
            if offs.len() == lens.len() {
                for (o, l) in offs.iter().zip(lens.iter()) {
                    if !self.mark(*o, *l) {
                        return Ok(false);
                    }
                }
            }
        }
        if jpeg.1 > 0 && !self.mark(jpeg.0, jpeg.1) {
            return Ok(false);
        }
        for ch in children {
            self.ifd(ch, depth + 1)?;
        }
        let next = self.u32(&t[(n * 12) as usize..]) as u64;
        if next != 0 {
            self.ifd(next, depth)?;
        }
        Ok(true)
    }
}

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut h = [0u8; 16];
    if !read_at_exact(src, offset, &mut h)? {
        return Ok(None);
    }
    let big = &h[..2] == b"MM";
    let mut ctx = Ctx {
        src,
        base: offset,
        big,
        max,
        end: 8,
        visited: vec![],
        has_image: false,
        make: String::new(),
        dng: false,
    };
    let first = ctx.u32(&h[4..8]) as u64;
    if !ctx.ifd(first, 0)? || !ctx.has_image || ctx.end < 64 {
        return Ok(None);
    }
    let ext = if &h[8..10] == b"CR" {
        "cr2"
    } else if ctx.dng {
        "dng"
    } else if ctx.make.starts_with("NIKON") {
        "nef"
    } else if ctx.make.starts_with("SONY") {
        "arw"
    } else if ctx.make.starts_with("PENTAX") {
        "pef"
    } else {
        "tif"
    };
    let end = offset + ctx.end;
    let m = if end > src.len() {
        Measured::new(src.len() - offset, Integrity::Truncated)
    } else {
        Measured::new(ctx.end, Integrity::Structural)
    };
    Ok(Some(m.ext(ext)))
}
