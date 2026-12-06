//! Executables: Windows PE (EXE/DLL/SYS) and ELF. The end is the furthest byte referenced by
//! the headers (sections, certificate table / section headers, segments). Data appended after
//! that (installer overlays) cannot be delimited and is not included.
//!
//! Recovered executables are **never executed** by ENYELL RECOVER.

use super::{read_at_exact, u16le, u32le, u64le, MIB};
use crate::signature::{Integrity, Measured};
use er_core::{BlockSource, Result};

crate::define_signature!(Pe {
    id: "pe",
    name: "Windows executable (PE)",
    ext: "exe",
    category: Executable,
    max: 1024 * MIB,
    magics: [(0, b"MZ")],
    measure: measure_pe,
});

crate::define_signature!(Elf {
    id: "elf",
    name: "ELF executable",
    ext: "elf",
    category: Executable,
    max: 1024 * MIB,
    magics: [(0, b"\x7FELF")],
    measure: measure_elf,
});

fn finish(src: &dyn BlockSource, offset: u64, end: u64, max: u64) -> Option<Measured> {
    if end <= offset || end - offset > max {
        return None;
    }
    Some(if end > src.len() {
        Measured::new(src.len() - offset, Integrity::Truncated)
    } else {
        Measured::new(end - offset, Integrity::Structural)
    })
}

pub fn measure_pe(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut dos = [0u8; 64];
    if !read_at_exact(src, offset, &mut dos)? {
        return Ok(None);
    }
    let lfanew = u32le(&dos, 0x3C) as u64;
    if !(64..=0x1000).contains(&lfanew) || lfanew % 4 != 0 {
        return Ok(None);
    }
    let mut h = [0u8; 24 + 240];
    if !read_at_exact(src, offset + lfanew, &mut h)? || &h[..4] != b"PE\0\0" {
        return Ok(None);
    }
    let nsec = u16le(&h, 6) as u64;
    let opt_size = u16le(&h, 20) as u64;
    let characteristics = u16le(&h, 22);
    if nsec == 0 || nsec > 96 || !(96..=240).contains(&opt_size) || characteristics & 0x0002 == 0 {
        return Ok(None); // must be an executable image
    }
    let opt = &h[24..];
    let (dirs_at, ndirs_at) = match u16le(opt, 0) {
        0x10B => (96usize, 92usize),
        0x20B => (112, 108),
        _ => return Ok(None),
    };
    let file_align = u32le(opt, 36) as u64;
    let size_of_headers = u32le(opt, 60) as u64;
    let subsystem = u16le(opt, 68);
    if !(512..=65536).contains(&file_align) || !file_align.is_power_of_two() {
        return Ok(None);
    }
    let mut end = offset + size_of_headers;
    let ndirs = u32le(opt, ndirs_at) as usize;
    // Certificate table (directory 4) uses a file offset, and is usually the last thing.
    if ndirs > 4 && dirs_at + 5 * 8 <= opt_size as usize {
        let cert_off = u32le(opt, dirs_at + 32) as u64;
        let cert_len = u32le(opt, dirs_at + 36) as u64;
        if cert_off != 0 && cert_len != 0 {
            end = end.max(offset + cert_off + cert_len);
        }
    }
    let mut table = vec![0u8; (nsec * 40) as usize];
    if !read_at_exact(src, offset + lfanew + 24 + opt_size, &mut table)? {
        return Ok(None);
    }
    for s in table.chunks_exact(40) {
        let raw_size = u32le(s, 16) as u64;
        let raw_ptr = u32le(s, 20) as u64;
        if raw_size != 0 {
            end = end.max(offset + raw_ptr + raw_size);
        }
    }
    let ext = if characteristics & 0x2000 != 0 {
        "dll"
    } else if subsystem == 1 {
        "sys"
    } else {
        "exe"
    };
    Ok(finish(src, offset, end, max).map(|m| {
        m.ext(ext)
            .note("headers parsed; appended overlay data (if any) is not included")
    }))
}

pub fn measure_elf(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut h = [0u8; 64];
    if !read_at_exact(src, offset, &mut h)? {
        return Ok(None);
    }
    let class = h[4];
    let big = match h[5] {
        1 => false,
        2 => true,
        _ => return Ok(None),
    };
    if h[6] != 1 || !matches!(class, 1 | 2) {
        return Ok(None);
    }
    let r16 = |b: &[u8], o: usize| if big { u16::from_be_bytes([b[o], b[o + 1]]) } else { u16le(b, o) } as u64;
    let r32 = |b: &[u8], o: usize| if big { u32::from_be_bytes(b[o..o + 4].try_into().unwrap()) } else { u32le(b, o) } as u64;
    let r64 = |b: &[u8], o: usize| {
        if big {
            u64::from_be_bytes(b[o..o + 8].try_into().unwrap())
        } else {
            u64le(b, o)
        }
    };
    let wide = class == 2;
    let ty = r16(&h, 16);
    if !(1..=4).contains(&ty) {
        return Ok(None);
    }
    let (phoff, shoff, phentsize, phnum, shentsize, shnum) = if wide {
        (
            r64(&h, 32),
            r64(&h, 40),
            r16(&h, 54),
            r16(&h, 56),
            r16(&h, 58),
            r16(&h, 60),
        )
    } else {
        (
            r32(&h, 28),
            r32(&h, 32),
            r16(&h, 42),
            r16(&h, 44),
            r16(&h, 46),
            r16(&h, 48),
        )
    };
    let (want_ph, want_sh) = if wide { (56, 64) } else { (32, 40) };
    if (phnum > 0 && phentsize != want_ph)
        || (shnum > 0 && shentsize != want_sh)
        || (phnum == 0 && shnum == 0)
    {
        return Ok(None);
    }
    if phoff > max || shoff > max {
        return Ok(None);
    }
    let mut end = offset + if wide { 64 } else { 52 };
    end = end
        .max(offset + phoff + phnum * phentsize)
        .max(offset + shoff + shnum * shentsize);
    if phnum > 0 {
        let mut t = vec![0u8; (phnum * phentsize) as usize];
        if read_at_exact(src, offset + phoff, &mut t)? {
            for e in t.chunks_exact(phentsize as usize) {
                let (off, filesz) = if wide {
                    (r64(e, 8), r64(e, 32))
                } else {
                    (r32(e, 4), r32(e, 16))
                };
                if off.saturating_add(filesz) <= max {
                    end = end.max(offset + off + filesz);
                }
            }
        }
    }
    if shnum > 0 {
        let mut t = vec![0u8; (shnum * shentsize) as usize];
        if read_at_exact(src, offset + shoff, &mut t)? {
            for e in t.chunks_exact(shentsize as usize) {
                let sty = r32(e, 4);
                let (off, size) = if wide {
                    (r64(e, 24), r64(e, 32))
                } else {
                    (r32(e, 16), r32(e, 20))
                };
                if sty != 8 && off.saturating_add(size) <= max {
                    end = end.max(offset + off + size);
                }
            }
        }
    }
    let ext = if ty == 1 { "o" } else { "elf" };
    Ok(finish(src, offset, end, max).map(|m| m.ext(ext)))
}
