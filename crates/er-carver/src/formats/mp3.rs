//! MP3 (MPEG-1/2/2.5 Layer III). Skips an ID3v2 tag, then follows the chain of frame headers
//! (each header gives the exact length of its frame) and includes a trailing ID3v1 tag.
//! Without an ID3v2 tag, at least 16 consecutive consistent frames are required.

use super::{read_at_exact, MIB};
use crate::signature::{Integrity, Measured};
use er_core::{BlockSource, Result};

crate::define_signature!(Mp3 {
    id: "mp3",
    name: "MP3 audio",
    ext: "mp3",
    category: Audio,
    max: 512 * MIB,
    magics: [
        (0, b"ID3"),
        (0, b"\xFF\xFB"),
        (0, b"\xFF\xFA"),
        (0, b"\xFF\xF3"),
        (0, b"\xFF\xF2"),
        (0, b"\xFF\xE3"),
        (0, b"\xFF\xE2")
    ],
    measure: measure,
});

const BR_V1: [u32; 15] = [
    0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
];
const BR_V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

/// Returns (frame length, version bits, sample-rate index) for a Layer III header.
pub(crate) fn frame(h: [u8; 4]) -> Option<(u64, u8, u8)> {
    if h[0] != 0xFF || h[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = (h[1] >> 3) & 3; // 0 = 2.5, 1 = reserved, 2 = 2, 3 = 1
    let layer = (h[1] >> 1) & 3; // 1 = Layer III
    if version == 1 || layer != 1 {
        return None;
    }
    let br_idx = (h[2] >> 4) as usize;
    let sr_idx = (h[2] >> 2) & 3;
    if br_idx == 0 || br_idx == 15 || sr_idx == 3 || h[3] & 3 == 2 {
        return None; // free format, bad bitrate, reserved rate, reserved emphasis
    }
    let pad = ((h[2] >> 1) & 1) as u64;
    let base = [44100u64, 48000, 32000][sr_idx as usize];
    let (br, sr, coef) = match version {
        3 => (BR_V1[br_idx] as u64 * 1000, base, 144),
        2 => (BR_V2[br_idx] as u64 * 1000, base / 2, 72),
        _ => (BR_V2[br_idx] as u64 * 1000, base / 4, 72),
    };
    Some((coef * br / sr + pad, version, sr_idx))
}

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut pos = offset;
    let mut head = [0u8; 10];
    if !read_at_exact(src, offset, &mut head)? {
        return Ok(None);
    }
    let has_id3 = &head[..3] == b"ID3";
    if has_id3 {
        // ID3v2: version 2..4, synchsafe size.
        if !(2..=4).contains(&head[3]) || head[6..10].iter().any(|b| b & 0x80 != 0) {
            return Ok(None);
        }
        let size = head[6..10].iter().fold(0u64, |a, &b| (a << 7) | b as u64);
        let footer = if head[5] & 0x10 != 0 { 10 } else { 0 };
        pos += 10 + size + footer;
    }
    let need = if has_id3 { 4 } else { 16 };
    let limit = offset + max;
    let mut frames = 0u32;
    let mut first: Option<(u8, u8)> = None;
    let mut h = [0u8; 4];
    let mut truncated = false;
    while pos + 4 <= limit {
        if !read_at_exact(src, pos, &mut h)? {
            break;
        }
        let Some((len, ver, sr)) = frame(h) else {
            break;
        };
        match first {
            None => first = Some((ver, sr)),
            Some(f) if f != (ver, sr) => break,
            _ => {}
        }
        if pos + len > src.len() {
            truncated = true;
            pos = src.len();
            frames += 1;
            break;
        }
        pos += len;
        frames += 1;
    }
    if frames < need {
        return Ok(None);
    }
    // Optional ID3v1 tag.
    let mut tag = [0u8; 3];
    if !truncated && read_at_exact(src, pos, &mut tag)? && &tag == b"TAG" && pos + 128 <= src.len()
    {
        pos += 128;
    }
    let integrity = if truncated {
        Integrity::Truncated
    } else {
        Integrity::Structural
    };
    Ok(Some(
        Measured::new(pos - offset, integrity).note(format!("{frames} MPEG audio frames")),
    ))
}
