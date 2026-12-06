//! Safe previews: images as data URLs, text as text, everything else as a hex dump.
//! Content is only read and displayed — never opened or executed.

use crate::jobs::Recoverable;
use base64::Engine;
use er_core::{BlockSource, SliceSource};
use er_fs::Content;
use serde::Serialize;

const IMAGE_LIMIT: u64 = 16 << 20;
const TEXT_LIMIT: u64 = 64 << 10;
const HEX_LIMIT: u64 = 4 << 10;

#[derive(Serialize)]
pub struct Preview {
    /// `image`, `text` or `hex`.
    pub kind: &'static str,
    pub mime: Option<&'static str>,
    pub data: String,
    pub size: u64,
    pub shown: u64,
}

/// Reads up to `limit` bytes from the start of an item.
pub fn head(src: &dyn BlockSource, item: &Recoverable, limit: u64) -> er_core::Result<Vec<u8>> {
    let mut out = Vec::new();
    match item {
        Recoverable::Fs {
            part_offset,
            part_length,
            entry,
        } => {
            let vol = SliceSource::new(src, *part_offset, *part_length);
            let want = entry.size.min(limit);
            match &entry.content {
                Content::Resident { data } => {
                    out.extend_from_slice(&data[..(want as usize).min(data.len())])
                }
                Content::Extents { extents } => {
                    for e in extents {
                        if out.len() as u64 >= want {
                            break;
                        }
                        let n = e.length.min(want - out.len() as u64) as usize;
                        match e.offset {
                            Some(off) => {
                                let start = out.len();
                                out.resize(start + n, 0);
                                vol.read_exact_at(off, &mut out[start..])?;
                            }
                            None => out.resize(out.len() + n, 0), // sparse
                        }
                    }
                }
                Content::Empty => {}
            }
        }
        Recoverable::Carved { base, length, file } => {
            let vol = SliceSource::new(src, *base, *length);
            for (off, len) in file.ranges() {
                if out.len() as u64 >= limit {
                    break;
                }
                let n = len.min(limit - out.len() as u64) as usize;
                let start = out.len();
                out.resize(start + n, 0);
                vol.read_exact_at(off, &mut out[start..])?;
            }
        }
    }
    Ok(out)
}

fn size_of(item: &Recoverable) -> u64 {
    match item {
        Recoverable::Fs { entry, .. } => entry.size,
        Recoverable::Carved { file, .. } => file.length,
    }
}

fn ext_of(item: &Recoverable) -> String {
    match item {
        Recoverable::Fs { entry, .. } => entry
            .name
            .rsplit_once('.')
            .map(|x| x.1.to_ascii_lowercase())
            .unwrap_or_default(),
        Recoverable::Carved { file, .. } => file.extension.clone(),
    }
}

pub fn preview(src: &dyn BlockSource, item: &Recoverable) -> er_core::Result<Preview> {
    let size = size_of(item);
    let ext = ext_of(item);
    let image_mime = match ext.as_str() {
        "jpg" | "jpeg" => Some("image/jpeg"),
        "png" => Some("image/png"),
        "gif" => Some("image/gif"),
        "bmp" => Some("image/bmp"),
        "webp" => Some("image/webp"),
        _ => None,
    };
    if let Some(mime) = image_mime.filter(|_| size <= IMAGE_LIMIT) {
        let data = head(src, item, IMAGE_LIMIT)?;
        return Ok(Preview {
            kind: "image",
            mime: Some(mime),
            shown: data.len() as u64,
            data: base64::engine::general_purpose::STANDARD.encode(&data),
            size,
        });
    }
    let texty = matches!(
        ext.as_str(),
        "txt"
            | "csv"
            | "log"
            | "json"
            | "xml"
            | "html"
            | "htm"
            | "md"
            | "ini"
            | "cfg"
            | "conf"
            | "yaml"
            | "yml"
            | "js"
            | "ts"
            | "css"
            | "py"
            | "rs"
            | "c"
            | "cpp"
            | "h"
            | "java"
            | "sql"
            | "ps1"
            | "bat"
    );
    if texty {
        let data = head(src, item, TEXT_LIMIT)?;
        return Ok(Preview {
            kind: "text",
            mime: None,
            shown: data.len() as u64,
            data: String::from_utf8_lossy(&data).into_owned(),
            size,
        });
    }
    let data = head(src, item, HEX_LIMIT)?;
    Ok(Preview {
        kind: "hex",
        mime: None,
        shown: data.len() as u64,
        data: hex_dump(&data),
        size,
    })
}

pub fn hex_dump(b: &[u8]) -> String {
    let mut s = String::with_capacity(b.len() * 4);
    for (i, row) in b.chunks(16).enumerate() {
        s.push_str(&format!("{:08X}  ", i * 16));
        for j in 0..16 {
            match row.get(j) {
                Some(x) => s.push_str(&format!("{x:02X} ")),
                None => s.push_str("   "),
            }
            if j == 7 {
                s.push(' ');
            }
        }
        s.push(' ');
        s.extend(row.iter().map(|&c| {
            if (0x20..0x7F).contains(&c) {
                c as char
            } else {
                '.'
            }
        }));
        s.push('\n');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_dump_layout() {
        let d = hex_dump(b"ENYELL RECOVER 2026!");
        assert!(d.starts_with("00000000  45 4E 59 45 4C 4C 20 52  45 43"));
        assert!(d.contains("ENYELL RECOVER 2"));
        assert_eq!(d.lines().count(), 2);
    }
}
