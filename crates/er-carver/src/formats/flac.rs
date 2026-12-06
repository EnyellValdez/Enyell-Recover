//! FLAC. Parses the metadata blocks (STREAMINFO first), then walks every audio frame: each
//! frame header is checked with its CRC-8 and each frame body with its CRC-16, until the
//! total sample count from STREAMINFO is reached.

use super::{read_at_exact, MIB};
use crate::signature::{Integrity, Measured};
use er_core::{BlockSource, Result};

crate::define_signature!(Flac {
    id: "flac",
    name: "FLAC audio",
    ext: "flac",
    category: Audio,
    max: 2048 * MIB,
    magics: [(0, b"fLaC")],
    measure: measure,
});

const fn crc8_table() -> [u8; 256] {
    let mut t = [0u8; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = i as u8;
        let mut j = 0;
        while j < 8 {
            c = if c & 0x80 != 0 {
                (c << 1) ^ 0x07
            } else {
                c << 1
            };
            j += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}
const fn crc16_table() -> [u16; 256] {
    let mut t = [0u16; 256];
    let mut i = 0;
    while i < 256 {
        let mut c = (i as u16) << 8;
        let mut j = 0;
        while j < 8 {
            c = if c & 0x8000 != 0 {
                (c << 1) ^ 0x8005
            } else {
                c << 1
            };
            j += 1;
        }
        t[i] = c;
        i += 1;
    }
    t
}
static CRC8: [u8; 256] = crc8_table();
static CRC16: [u16; 256] = crc16_table();

fn crc8(b: &[u8]) -> u8 {
    b.iter().fold(0u8, |c, &x| CRC8[(c ^ x) as usize])
}

/// Parses a frame header at `b[0..]`. Returns (header length, block size in samples).
fn frame_header(b: &[u8], blocking: u8) -> Option<(usize, u64)> {
    if b.len() < 16 || b[0] != 0xFF || b[1] != 0xF8 | blocking {
        return None;
    }
    let bs_code = b[2] >> 4;
    let sr_code = b[2] & 0x0F;
    let ch = b[3] >> 4;
    let ss = (b[3] >> 1) & 7;
    if bs_code == 0 || sr_code == 15 || ch > 10 || ss == 3 || b[3] & 1 != 0 {
        return None;
    }
    // UTF-8 style coded number.
    let lead = b[4];
    let extra = match lead {
        0x00..=0x7F => 0,
        0xC0..=0xDF => 1,
        0xE0..=0xEF => 2,
        0xF0..=0xF7 => 3,
        0xF8..=0xFB => 4,
        0xFC..=0xFD => 5,
        0xFE => 6,
        _ => return None,
    };
    let mut p = 5;
    for _ in 0..extra {
        if b[p] & 0xC0 != 0x80 {
            return None;
        }
        p += 1;
    }
    let block = match bs_code {
        1 => 192,
        2..=5 => 576u64 << (bs_code - 2),
        6 => {
            p += 1;
            b[p - 1] as u64 + 1
        }
        7 => {
            p += 2;
            u16::from_be_bytes([b[p - 2], b[p - 1]]) as u64 + 1
        }
        _ => 256u64 << (bs_code - 8),
    };
    p += match sr_code {
        12 => 1,
        13 | 14 => 2,
        _ => 0,
    };
    (crc8(&b[..p]) == b[p]).then_some((p + 1, block))
}

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut pos = offset + 4;
    let mut total_samples = 0u64;
    let mut max_frame = 0u64;
    let mut first = true;
    // Metadata blocks.
    loop {
        let mut h = [0u8; 4];
        if !read_at_exact(src, pos, &mut h)? {
            return Ok(None);
        }
        let last = h[0] & 0x80 != 0;
        let ty = h[0] & 0x7F;
        let len = u32::from_be_bytes([0, h[1], h[2], h[3]]) as u64;
        if first {
            if ty != 0 || len != 34 {
                return Ok(None);
            }
            let mut si = [0u8; 34];
            if !read_at_exact(src, pos + 4, &mut si)? {
                return Ok(None);
            }
            max_frame = u32::from_be_bytes([0, si[7], si[8], si[9]]) as u64;
            let sample_rate = (u32::from_be_bytes([si[10], si[11], si[12], si[13]]) >> 12) as u64;
            if sample_rate == 0 || sample_rate > 655_350 {
                return Ok(None);
            }
            total_samples = (((si[13] & 0x0F) as u64) << 32)
                | u32::from_be_bytes([si[14], si[15], si[16], si[17]]) as u64;
            first = false;
        } else if ty == 127 {
            return Ok(None);
        }
        pos += 4 + len;
        if pos > offset + max {
            return Ok(None);
        }
        if last {
            break;
        }
    }
    // Audio frames.
    let window = if max_frame == 0 {
        MIB
    } else {
        (max_frame + 64).min(16 * MIB)
    } as usize;
    let mut buf = vec![0u8; window + 18];
    let mut samples = 0u64;
    let mut frames = 0u32;
    let mut blocking = None;
    let limit = offset + max;
    loop {
        let n = src.read_at(pos, &mut buf)?;
        let b = &buf[..n];
        let bl = *blocking.get_or_insert(if b.len() > 1 { b[1] & 1 } else { 0 });
        let Some((hlen, block)) = frame_header(b, bl) else {
            break;
        };
        // Find the end: CRC-16 of the frame matches the 2 bytes that follow, and the next bytes
        // are another valid frame header (or the stream is complete).
        let mut crc = 0u16;
        for &x in &b[..hlen] {
            crc = (crc << 8) ^ CRC16[((crc >> 8) as u8 ^ x) as usize];
        }
        let mut end = None;
        let done_after = total_samples != 0 && samples + block >= total_samples;
        let mut i = hlen;
        while i + 2 <= b.len() {
            if u16::from_be_bytes([b[i], b[i + 1]]) == crc {
                let next = &b[i + 2..];
                if done_after
                    || frame_header(next, bl).is_some()
                    || (total_samples == 0 && next.len() < 16)
                {
                    end = Some(i + 2);
                    break;
                }
            }
            crc = (crc << 8) ^ CRC16[((crc >> 8) as u8 ^ b[i]) as usize];
            i += 1;
        }
        let Some(end) = end else { break };
        pos += end as u64;
        samples += block;
        frames += 1;
        if done_after || pos >= limit {
            break;
        }
    }
    if frames == 0 {
        return Ok(None);
    }
    let complete = total_samples != 0 && samples >= total_samples;
    let integrity = if complete {
        Integrity::Verified
    } else {
        Integrity::Truncated
    };
    let mut m =
        Measured::new(pos - offset, integrity).note(format!("{frames} frames, CRC-16 verified"));
    if !complete && total_samples == 0 {
        m.integrity = Integrity::Structural;
        m = m.note("stream length not declared in STREAMINFO");
    }
    Ok(Some(m))
}
