//! v0.9 formats: MP3, FLAC, Matroska, PE, ELF, RAR 4/5, PSD, TIFF/RAW and PNG bifragment
//! reassembly. Synthetic files are built to the format specifications; real files are taken
//! from the running Windows installation when present. Every recovered file is compared by
//! SHA-256 with the original.

use er_carver::*;
use er_core::hash::sha256_bytes;
use er_core::output::SafeOutputDir;
use er_core::{Control, MemorySource};

struct XorShift(u64);
impl XorShift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| (self.next() >> 24) as u8).collect()
    }
}

/// Places files at sector-aligned offsets separated by random noise.
fn disk(rng: &mut XorShift, files: &[Vec<u8>]) -> (MemorySource, Vec<u64>) {
    let mut d = rng.bytes(8192);
    let mut offs = vec![];
    for f in files {
        let pad = (512 - d.len() % 512) % 512;
        d.extend(rng.bytes(pad));
        offs.push(d.len() as u64);
        d.extend_from_slice(f);
        let n = 4096 + (rng.next() % 4096) as usize;
        d.extend(rng.bytes(n));
    }
    let pad = (512 - d.len() % 512) % 512;
    d.extend(rng.bytes(pad));
    (MemorySource::new(d), offs)
}

fn carve(src: &MemorySource) -> Vec<CarvedFile> {
    Carver::new(
        SignatureRegistry::with_builtin(),
        CarveOptions::sector_aligned(),
    )
    .scan(src, &Control::new(), |_| {}, |_| {})
    .unwrap()
    .files
}

fn assert_recovers(name: &str, files: Vec<Vec<u8>>, ext: &str) {
    let mut rng = XorShift(0x5EED_0009 ^ name.len() as u64);
    let (src, offs) = disk(&mut rng, &files);
    let found = carve(&src);
    let dir = tempfile::tempdir().unwrap();
    let out = SafeOutputDir::prepare(dir.path()).unwrap();
    for (f, off) in files.iter().zip(offs) {
        let c = found.iter().find(|c| c.offset == off).unwrap_or_else(|| {
            panic!(
                "{name}: file at {off} not found; got {:?}",
                found
                    .iter()
                    .map(|c| (c.offset, &c.signature))
                    .collect::<Vec<_>>()
            )
        });
        assert_eq!(c.extension, ext, "{name}: extension");
        let x = extract(&src, c, &out).unwrap();
        assert_eq!(
            x.sha256,
            sha256_bytes(f),
            "{name}: content differs ({:?}, {} vs {} bytes)",
            c.integrity,
            c.length,
            f.len()
        );
    }
}

// ---------------- MP3 ----------------
fn mp3(rng: &mut XorShift, frames: usize, id3: bool) -> Vec<u8> {
    let mut v = vec![];
    if id3 {
        v.extend_from_slice(b"ID3\x03\x00\x00\x00\x00\x02\x01"); // size 257 (synchsafe)
        v.extend(rng.bytes(257));
    }
    for i in 0..frames {
        let pad = (i % 3 == 0) as u8;
        v.extend_from_slice(&[0xFF, 0xFB, 0x90 | (pad << 1), 0x44]); // MPEG1 L3 128k 44.1k
        let len = 144 * 128_000 / 44_100 + pad as usize;
        v.extend(rng.bytes(len - 4).iter().map(|b| b & 0x7F)); // no false syncs
    }
    v.extend_from_slice(b"TAG");
    v.extend(vec![b' '; 125]);
    v
}

#[test]
fn mp3_with_and_without_id3() {
    let mut rng = XorShift(11);
    assert_recovers(
        "mp3",
        vec![mp3(&mut rng, 40, true), mp3(&mut rng, 30, false)],
        "mp3",
    );
}

// ---------------- FLAC ----------------
fn crc8(b: &[u8]) -> u8 {
    let mut c = 0u8;
    for &x in b {
        c ^= x;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 7 } else { c << 1 };
        }
    }
    c
}
fn crc16(b: &[u8]) -> u16 {
    let mut c = 0u16;
    for &x in b {
        c ^= (x as u16) << 8;
        for _ in 0..8 {
            c = if c & 0x8000 != 0 {
                (c << 1) ^ 0x8005
            } else {
                c << 1
            };
        }
    }
    c
}

fn flac(rng: &mut XorShift, frames: usize) -> Vec<u8> {
    let mut v = b"fLaC".to_vec();
    v.extend_from_slice(&[0x80, 0, 0, 34]); // last block, STREAMINFO
    let mut si = [0u8; 34];
    si[0..2].copy_from_slice(&4096u16.to_be_bytes());
    si[2..4].copy_from_slice(&4096u16.to_be_bytes());
    // sample rate 44100 (20 bits), 1 channel, 16 bits, total samples
    let total = (frames * 4096) as u64;
    let packed: u64 = (44100u64 << 44) | (15u64 << 36) /* channels-1 = 0 */ | total;
    si[10..18].copy_from_slice(&packed.to_be_bytes());
    v.extend_from_slice(&si);
    for i in 0..frames {
        let start = v.len();
        v.extend_from_slice(&[0xFF, 0xF8, 0xC9, 0x08, i as u8]);
        let c = crc8(&v[start..]);
        v.push(c);
        let n = 700 + (rng.next() % 300) as usize;
        v.extend(rng.bytes(n).iter().map(|b| b & 0x7F));
        let c = crc16(&v[start..]);
        v.extend_from_slice(&c.to_be_bytes());
    }
    v
}

#[test]
fn flac_frames_are_crc_verified() {
    let mut rng = XorShift(12);
    let f = flac(&mut rng, 12);
    let (src, offs) = disk(&mut rng, std::slice::from_ref(&f));
    let c = carve(&src)
        .into_iter()
        .find(|c| c.offset == offs[0])
        .expect("flac");
    assert_eq!(
        (c.length as usize, c.integrity),
        (f.len(), Integrity::Verified)
    );
}

// ---------------- RAR ----------------
fn rar4(rng: &mut XorShift) -> Vec<u8> {
    fn block(v: &mut Vec<u8>, mut h: Vec<u8>) {
        let size = h.len() as u16;
        h[5..7].copy_from_slice(&size.to_le_bytes());
        let crc = crc32fast::hash(&h[2..]) as u16;
        h[0..2].copy_from_slice(&crc.to_le_bytes());
        v.extend_from_slice(&h);
    }
    let mut v = b"Rar!\x1A\x07\x00".to_vec();
    block(&mut v, vec![0, 0, 0x73, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    for n in [300u32, 1200] {
        let mut h = vec![0, 0, 0x74, 0x00, 0x80, 0, 0];
        h.extend_from_slice(&n.to_le_bytes());
        h.extend(vec![0u8; 25]);
        block(&mut v, h);
        v.extend(rng.bytes(n as usize));
    }
    block(&mut v, vec![0, 0, 0x7B, 0x00, 0x40, 0, 0]);
    v
}

fn rar5(rng: &mut XorShift) -> Vec<u8> {
    fn block(v: &mut Vec<u8>, header: &[u8], data: &[u8]) {
        let mut h = vec![header.len() as u8]; // vint (< 128)
        h.extend_from_slice(header);
        v.extend_from_slice(&crc32fast::hash(&h).to_le_bytes());
        v.extend_from_slice(&h);
        v.extend_from_slice(data);
    }
    let mut v = b"Rar!\x1A\x07\x01\x00".to_vec();
    block(&mut v, &[1, 0, 0], &[]); // main header
    let data = rng.bytes(900);
    let size = data.len() as u64;
    block(
        &mut v,
        &[2, 2, (size & 0x7F) as u8 | 0x80, (size >> 7) as u8, 0, 0, 0],
        &data,
    ); // file
    block(&mut v, &[5, 0, 0], &[]); // end of archive
    v
}

#[test]
fn rar4_and_rar5_archives() {
    let mut rng = XorShift(13);
    assert_recovers("rar", vec![rar4(&mut rng), rar5(&mut rng)], "rar");
}

// ---------------- PSD ----------------
fn psd(rng: &mut XorShift, rle: bool) -> Vec<u8> {
    let (ch, h, w) = (3u16, 16u32, 40u32);
    let mut v = b"8BPS\x00\x01\0\0\0\0\0\0".to_vec();
    v.extend_from_slice(&ch.to_be_bytes());
    v.extend_from_slice(&h.to_be_bytes());
    v.extend_from_slice(&w.to_be_bytes());
    v.extend_from_slice(&8u16.to_be_bytes());
    v.extend_from_slice(&3u16.to_be_bytes());
    v.extend_from_slice(&0u32.to_be_bytes()); // color mode data
    let mut res = b"8BIM\x03\xED\0\0\0\0\0\x10".to_vec();
    res.extend(rng.bytes(16));
    v.extend_from_slice(&(res.len() as u32).to_be_bytes());
    v.extend_from_slice(&res);
    v.extend_from_slice(&0u32.to_be_bytes()); // layers
    if rle {
        v.extend_from_slice(&1u16.to_be_bytes());
        let rows = (ch as u32 * h) as usize;
        let mut data = vec![];
        for _ in 0..rows {
            // PackBits: 40 bytes literal as one run (len-1 = 39)
            let mut row = vec![39u8];
            row.extend(rng.bytes(40));
            v.extend_from_slice(&(row.len() as u16).to_be_bytes());
            data.extend(row);
        }
        v.extend(data);
    } else {
        v.extend_from_slice(&0u16.to_be_bytes());
        v.extend(rng.bytes((ch as u32 * h * w) as usize));
    }
    v
}

#[test]
fn psd_raw_and_rle() {
    let mut rng = XorShift(14);
    assert_recovers(
        "psd",
        vec![psd(&mut rng, false), psd(&mut rng, true)],
        "psd",
    );
}

// ---------------- ELF ----------------
fn elf(rng: &mut XorShift) -> Vec<u8> {
    let mut v = vec![0u8; 64];
    v[..7].copy_from_slice(b"\x7FELF\x02\x01\x01");
    v[16..18].copy_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    v[18..20].copy_from_slice(&0x3Eu16.to_le_bytes());
    v[32..40].copy_from_slice(&64u64.to_le_bytes()); // phoff
    v[40..48].copy_from_slice(&1200u64.to_le_bytes()); // shoff
    v[52..54].copy_from_slice(&64u16.to_le_bytes());
    v[54..56].copy_from_slice(&56u16.to_le_bytes());
    v[56..58].copy_from_slice(&1u16.to_le_bytes());
    v[58..60].copy_from_slice(&64u16.to_le_bytes());
    v[60..62].copy_from_slice(&2u16.to_le_bytes());
    let mut ph = vec![0u8; 56];
    ph[0..4].copy_from_slice(&1u32.to_le_bytes());
    ph[32..40].copy_from_slice(&1100u64.to_le_bytes()); // filesz
    v.extend(ph);
    v.extend(rng.bytes(1200 - v.len()));
    v.extend(vec![0u8; 64]); // SHT_NULL
    let mut sh = vec![0u8; 64];
    sh[4..8].copy_from_slice(&1u32.to_le_bytes()); // PROGBITS
    sh[24..32].copy_from_slice(&120u64.to_le_bytes());
    sh[32..40].copy_from_slice(&900u64.to_le_bytes());
    v.extend(sh);
    v
}

#[test]
fn elf_executable() {
    let mut rng = XorShift(15);
    assert_recovers("elf", vec![elf(&mut rng)], "elf");
}

// ---------------- Matroska ----------------
fn mkv(rng: &mut XorShift, doctype: &str) -> Vec<u8> {
    let mut hdr = vec![
        0x42,
        0x86,
        0x81,
        0x01,
        0x42,
        0x82,
        0x80 | doctype.len() as u8,
    ];
    hdr.extend_from_slice(doctype.as_bytes());
    let mut v = vec![0x1A, 0x45, 0xDF, 0xA3, 0x80 | hdr.len() as u8];
    v.extend(hdr);
    let body = rng.bytes(3000);
    v.extend_from_slice(&[0x18, 0x53, 0x80, 0x67, 0x10]); // 4-byte size vint marker
    let n = body.len() as u32;
    v.extend_from_slice(&[(n >> 16) as u8, (n >> 8) as u8, n as u8]);
    v.extend(body);
    v
}

#[test]
fn matroska_and_webm() {
    let mut rng = XorShift(16);
    assert_recovers("mkv", vec![mkv(&mut rng, "matroska")], "mkv");
    assert_recovers("webm", vec![mkv(&mut rng, "webm")], "webm");
}

// ---------------- TIFF ----------------
fn tiff(rng: &mut XorShift, make: &[u8]) -> Vec<u8> {
    let strip = rng.bytes(5000);
    let mut v = b"II*\0".to_vec();
    v.extend_from_slice(&8u32.to_le_bytes());
    let n = 5u16;
    let ifd_len = 2 + n as usize * 12 + 4;
    let make_off = 8 + ifd_len;
    let strip_off = make_off + make.len();
    v.extend_from_slice(&n.to_le_bytes());
    let mut e = |tag: u16, ty: u16, count: u32, val: u32| {
        v.extend_from_slice(&tag.to_le_bytes());
        v.extend_from_slice(&ty.to_le_bytes());
        v.extend_from_slice(&count.to_le_bytes());
        v.extend_from_slice(&val.to_le_bytes());
    };
    e(256, 4, 1, 100);
    e(257, 4, 1, 50);
    e(271, 2, make.len() as u32, make_off as u32);
    e(273, 4, 1, strip_off as u32);
    e(279, 4, 1, strip.len() as u32);
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(make);
    v.extend(strip);
    v
}

#[test]
fn tiff_and_raw_classification() {
    let mut rng = XorShift(17);
    assert_recovers("tif", vec![tiff(&mut rng, b"Generic\0")], "tif");
    assert_recovers("nef", vec![tiff(&mut rng, b"NIKON CORPORATION\0")], "nef");
}

// ---------------- PNG bifragment ----------------
fn png(rng: &mut XorShift, payload: usize) -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, ty: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(ty);
        out.extend_from_slice(data);
        let mut h = crc32fast::Hasher::new();
        h.update(ty);
        h.update(data);
        out.extend_from_slice(&h.finalize().to_be_bytes());
    }
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut v, b"IHDR", &[0, 0, 0, 64, 0, 0, 0, 64, 8, 2, 0, 0, 0]);
    chunk(&mut v, b"IDAT", &rng.bytes(payload));
    chunk(&mut v, b"IDAT", &rng.bytes(payload));
    chunk(&mut v, b"IEND", &[]);
    v
}

#[test]
fn png_split_in_two_fragments_is_reassembled() {
    let mut rng = XorShift(18);
    let f = png(&mut rng, 20_000);
    for (split_at, gap) in [
        (4096usize, 512usize),
        (12_288, 64 * 1024),
        (20_480, 3 * 512),
    ] {
        let mut d = rng.bytes(8192);
        let start = d.len();
        d.extend_from_slice(&f[..split_at]);
        d.extend(rng.bytes(gap)); // other data between the fragments
        d.extend_from_slice(&f[split_at..]);
        d.extend(rng.bytes(8192 - d.len() % 512));
        let src = MemorySource::new(d);
        let c = carve(&src)
            .into_iter()
            .find(|c| c.offset == start as u64)
            .expect("png");
        assert_eq!(
            c.integrity,
            Integrity::Verified,
            "split {split_at} gap {gap}: {:?}",
            c.note
        );
        assert_eq!(c.fragments.len(), 2);
        // As the app keeps it in its history: the fragment list must survive the round trip.
        let c: er_carver::CarvedFile =
            serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let x = extract(&src, &c, &SafeOutputDir::prepare(dir.path()).unwrap()).unwrap();
        assert_eq!(x.sha256, sha256_bytes(&f), "split {split_at} gap {gap}");
    }
}

// ---------------- real files from this Windows installation ----------------
#[test]
fn real_windows_files() {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let candidates = [
        format!("{windir}\\System32\\notepad.exe"),
        format!("{windir}\\System32\\kernel32.dll"),
        format!("{windir}\\System32\\drivers\\null.sys"),
        format!("{windir}\\SystemResources\\Windows.UI.SettingsAppThreshold\\SystemSettings\\Assets\\SDRSample.mkv"),
        format!("{windir}\\SystemResources\\Windows.UI.SettingsAppThreshold\\SystemSettings\\Assets\\HDRSample.mkv"),
    ];
    let files: Vec<(String, Vec<u8>)> = candidates
        .iter()
        .filter_map(|p| {
            std::fs::read(p)
                .ok()
                .filter(|b| b.len() < 48 << 20)
                .map(|b| (p.clone(), b))
        })
        .collect();
    if files.is_empty() {
        eprintln!("SKIPPED: no real Windows sample files available");
        return;
    }
    let mut rng = XorShift(99);
    let (src, offs) = disk(
        &mut rng,
        &files.iter().map(|f| f.1.clone()).collect::<Vec<_>>(),
    );
    let found = carve(&src);
    let mut exact = 0;
    for ((path, data), off) in files.iter().zip(offs) {
        match found.iter().find(|c| c.offset == off) {
            Some(c) => {
                let mut b = vec![0u8; c.length as usize];
                er_core::BlockSource::read_exact_at(&src, off, &mut b).unwrap();
                let ok = sha256_bytes(&b) == sha256_bytes(data);
                eprintln!(
                    "  {} {path} -> .{} {:?} ({} / {} bytes)",
                    if ok { "OK     " } else { "DIFFERS" },
                    c.extension,
                    c.integrity,
                    c.length,
                    data.len()
                );
                exact += ok as usize;
            }
            None => eprintln!("  MISSING {path}"),
        }
    }
    eprintln!("real Windows files byte-exact: {exact}/{}", files.len());
    assert_eq!(exact, files.len());
}

// ---------------- JPEG fragmentation detection ----------------
fn jpeg_with_restarts(rng: &mut XorShift, order: &[u8]) -> Vec<u8> {
    let mut v = vec![0xFF, 0xD8, 0xFF, 0xDB, 0x00, 0x43, 0x00];
    v.extend_from_slice(&[1u8; 64]);
    v.extend_from_slice(&[
        0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x40, 0x00, 0x40, 0x01, 0x01, 0x11, 0x00,
    ]);
    v.extend_from_slice(&[0xFF, 0xDD, 0x00, 0x04, 0x00, 0x08]); // DRI
    v.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00]);
    for &n in order {
        v.extend(
            rng.bytes(600)
                .iter()
                .map(|&b| if b == 0xFF { 0xFE } else { b }),
        );
        v.extend_from_slice(&[0xFF, 0xD0 + n]);
    }
    v.extend(
        rng.bytes(600)
            .iter()
            .map(|&b| if b == 0xFF { 0xFE } else { b }),
    );
    v.extend_from_slice(&[0xFF, 0xD9]);
    v
}

#[test]
fn jpeg_restart_sequence_flags_fragmentation() {
    let mut rng = XorShift(19);
    let good = jpeg_with_restarts(&mut rng, &[0, 1, 2, 3, 4, 5, 6, 7, 0, 1]);
    let bad = jpeg_with_restarts(&mut rng, &[0, 1, 2, 5, 6, 7]);
    let (src, offs) = disk(&mut rng, &[good, bad]);
    let found = carve(&src);
    let g = found.iter().find(|c| c.offset == offs[0]).unwrap();
    let b = found.iter().find(|c| c.offset == offs[1]).unwrap();
    assert_eq!(g.integrity, Integrity::Verified);
    assert_eq!(b.integrity, Integrity::Damaged);
    assert!(b.note.as_deref().unwrap_or("").contains("fragmentation"));
}
