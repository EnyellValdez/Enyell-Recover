//! JPEG / JFIF / EXIF (ITU-T T.81). Walks marker segments and entropy-coded data
//! (byte stuffing `FF 00`, restart markers) until EOI. A missing EOI after valid scan data
//! yields a *truncated* image, which is still partially viewable.

use super::MIB;
use crate::signature::{Integrity, Measured};
use er_core::{BlockSource, Result, StreamReader};

crate::define_signature!(Jpeg {
    id: "jpeg",
    name: "JPEG image",
    ext: "jpg",
    category: Image,
    max: 128 * MIB,
    magics: [(0, &[0xFF, 0xD8, 0xFF])],
    measure: measure,
});

/// A run this long of 0x00 inside entropy data means the image was cut and the rest of the
/// area is empty space.
const ZERO_RUN_LIMIT: u32 = 8192;
const MIN_TRUNCATED: u64 = 1024;

fn is_sof(m: u8) -> bool {
    matches!(m, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF)
}

fn truncated(seen_sos: bool, offset: u64, good_end: u64) -> Option<Measured> {
    let len = good_end.saturating_sub(offset);
    (seen_sos && len >= MIN_TRUNCATED)
        .then(|| Measured::new(len, Integrity::Truncated).note("end-of-image marker not found"))
}

pub fn measure(src: &dyn BlockSource, offset: u64, max: u64) -> Result<Option<Measured>> {
    let mut r = StreamReader::new(src, offset, max);
    let mut soi = [0u8; 3];
    if !r.read_exact(&mut soi)? || soi != [0xFF, 0xD8, 0xFF] {
        return Ok(None);
    }
    r.seek(offset + 2);
    let mut seen_sof = false;
    let mut seen_sos = false;
    let mut first = true;
    let mut rst: Option<u8>;
    let mut broken: Option<u64> = None;

    loop {
        let good_end = r.position();
        if r.read_u8()? != Some(0xFF) {
            return Ok(truncated(seen_sos, offset, good_end));
        }
        let mut m = 0xFF;
        while m == 0xFF {
            match r.read_u8()? {
                Some(b) => m = b,
                None => return Ok(truncated(seen_sos, offset, good_end)),
            }
        }
        if first {
            // First segment after SOI: APPn, DQT, DHT, SOFn, DRI, COM…
            if m < 0xC0 || (0xD0..=0xDA).contains(&m) {
                return Ok(None);
            }
            first = false;
        }
        match m {
            0xD9 => {
                let integrity = if seen_sof && seen_sos {
                    Integrity::Verified
                } else {
                    Integrity::Damaged
                };
                let mut m = Measured::new(r.position() - offset, integrity);
                if let Some(b) = broken {
                    m.integrity = Integrity::Damaged;
                    m = m.note(format!("restart-marker sequence broken at +{}: probable fragmentation (data from another file inside the image)", b - offset));
                }
                return Ok(Some(m));
            }
            0xD0..=0xD7 | 0x01 => continue,
            0x00 | 0xD8 => return Ok(truncated(seen_sos, offset, good_end)),
            _ => {
                let len = match r.read_u16_be()? {
                    Some(l) if l >= 2 => l as u64,
                    _ => return Ok(truncated(seen_sos, offset, good_end)),
                };
                if !r.skip(len - 2) {
                    return Ok(truncated(seen_sos, offset, good_end));
                }
                if is_sof(m) {
                    seen_sof = true;
                }
                if m == 0xDA {
                    if !seen_sof {
                        return Ok(None);
                    }
                    seen_sos = true;
                    rst = None;
                    if let Err(cut) = skip_entropy(&mut r, &mut rst, &mut broken)? {
                        return Ok(truncated(true, offset, cut));
                    }
                }
            }
        }
    }
}

/// Skips entropy-coded data. `Ok(Ok(()))`: positioned on the next marker.
/// `Ok(Err(pos))`: data ends (or becomes empty space) at `pos`.
/// `rst` tracks restart markers (RST0..RST7 must cycle in order); the first out-of-order
/// marker is recorded in `broken`: a sign that data from another file was spliced in
/// (fragmentation).
fn skip_entropy(
    r: &mut StreamReader<'_>,
    rst: &mut Option<u8>,
    broken: &mut Option<u64>,
) -> Result<std::result::Result<(), u64>> {
    let mut zero_run = 0u32;
    let mut run_start = r.position();
    loop {
        let x = match r.read_u8()? {
            Some(x) => x,
            None => return Ok(Err(r.position())),
        };
        if x == 0 {
            if zero_run == 0 {
                run_start = r.position() - 1;
            }
            zero_run += 1;
            if zero_run >= ZERO_RUN_LIMIT {
                return Ok(Err(run_start));
            }
            continue;
        }
        zero_run = 0;
        if x != 0xFF {
            continue;
        }
        let mut y = match r.read_u8()? {
            Some(y) => y,
            None => return Ok(Err(r.position())),
        };
        while y == 0xFF {
            y = match r.read_u8()? {
                Some(y) => y,
                None => return Ok(Err(r.position())),
            };
        }
        if (0xD0..=0xD7).contains(&y) {
            let n = y - 0xD0;
            if let Some(prev) = *rst {
                if n != (prev + 1) % 8 && broken.is_none() {
                    *broken = Some(r.position() - 2);
                }
            }
            *rst = Some(n);
            continue;
        }
        if y == 0x00 {
            continue;
        }
        r.seek(r.position() - 2);
        return Ok(Ok(()));
    }
}
