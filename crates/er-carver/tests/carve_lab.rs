//! Carving laboratory: builds synthetic disk images with known files at known offsets and
//! checks that the engine recovers them byte-for-byte (verified by SHA-256).

use er_carver::*;
use er_core::hash::sha256_bytes;
use er_core::output::SafeOutputDir;
use er_core::Control;
use er_core::{BlockSource, MemorySource, Result};
use std::sync::Arc;

const MIB: usize = 1 << 20;

// ---------- deterministic noise ----------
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

// ---------- file builders ----------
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
    let mut ihdr = vec![];
    ihdr.extend_from_slice(&64u32.to_be_bytes());
    ihdr.extend_from_slice(&64u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut v, b"IHDR", &ihdr);
    chunk(&mut v, b"IDAT", &rng.bytes(payload));
    chunk(&mut v, b"IEND", &[]);
    v
}

fn jpeg(rng: &mut XorShift, entropy: usize, with_eoi: bool) -> Vec<u8> {
    let mut v = vec![0xFF, 0xD8];
    v.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10]);
    v.extend_from_slice(b"JFIF\0\x01\x01\x00\x00\x01\x00\x01\x00\x00");
    v.extend_from_slice(&[0xFF, 0xDB, 0x00, 0x43, 0x00]);
    v.extend_from_slice(&[1u8; 64]);
    v.extend_from_slice(&[
        0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x40, 0x00, 0x40, 0x01, 0x01, 0x11, 0x00,
    ]);
    v.extend_from_slice(&[0xFF, 0xC4, 0x00, 0x14, 0x00, 1]);
    v.extend_from_slice(&[0u8; 15]);
    v.push(0);
    v.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00]);
    for (i, b) in rng.bytes(entropy).into_iter().enumerate() {
        v.push(b);
        if b == 0xFF {
            v.push(0x00); // byte stuffing
        }
        if i % 1000 == 999 {
            v.extend_from_slice(&[0xFF, 0xD0 + ((i / 1000) % 8) as u8]); // restart marker
        }
    }
    if with_eoi {
        v.extend_from_slice(&[0xFF, 0xD9]);
    }
    v
}

fn gif() -> Vec<u8> {
    let mut v = b"GIF89a".to_vec();
    v.extend_from_slice(&[2, 0, 2, 0, 0x80, 0, 0]);
    v.extend_from_slice(&[0, 0, 0, 255, 255, 255]);
    v.extend_from_slice(&[0x21, 0xF9, 0x04, 0, 0, 0, 0, 0]);
    v.extend_from_slice(&[0x2C, 0, 0, 0, 0, 2, 0, 2, 0, 0]);
    v.extend_from_slice(&[0x02, 0x02, 0x4C, 0x01, 0x00]);
    v.push(0x3B);
    v
}

fn bmp() -> Vec<u8> {
    let mut v = b"BM".to_vec();
    v.extend_from_slice(&70u32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&54u32.to_le_bytes());
    v.extend_from_slice(&40u32.to_le_bytes());
    v.extend_from_slice(&2i32.to_le_bytes());
    v.extend_from_slice(&2i32.to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&24u16.to_le_bytes());
    v.extend_from_slice(&[0u8; 24]);
    v.extend_from_slice(&[0x10; 16]);
    v
}

fn pdf_with_update() -> Vec<u8> {
    let mut v = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\nxref\n0 2\ntrailer\n<< /Root 1 0 R >>\nstartxref\n9\n%%EOF\n".to_vec();
    v.extend_from_slice(b"2 0 obj\n<< /Producer (ENYELL STUDIOS) >>\nendobj\nxref\n2 1\ntrailer\n<< /Prev 9 >>\nstartxref\n120\n%%EOF\n");
    v
}

fn zip(entries: &[(&str, &[u8])], data_descriptor: bool) -> Vec<u8> {
    let mut v = vec![];
    let mut cd = vec![];
    for (name, data) in entries {
        let crc = crc32fast::hash(data);
        let off = v.len() as u32;
        let flags: u16 = if data_descriptor { 0x08 } else { 0 };
        let (c, s) = if data_descriptor {
            (0, 0)
        } else {
            (data.len() as u32, data.len() as u32)
        };
        v.extend_from_slice(b"PK\x03\x04");
        v.extend_from_slice(&20u16.to_le_bytes());
        v.extend_from_slice(&flags.to_le_bytes());
        v.extend_from_slice(&0u16.to_le_bytes()); // stored
        v.extend_from_slice(&[0u8; 4]); // time/date
        v.extend_from_slice(&(if data_descriptor { 0 } else { crc }).to_le_bytes());
        v.extend_from_slice(&c.to_le_bytes());
        v.extend_from_slice(&s.to_le_bytes());
        v.extend_from_slice(&(name.len() as u16).to_le_bytes());
        v.extend_from_slice(&0u16.to_le_bytes());
        v.extend_from_slice(name.as_bytes());
        v.extend_from_slice(data);
        if data_descriptor {
            v.extend_from_slice(b"PK\x07\x08");
            v.extend_from_slice(&crc.to_le_bytes());
            v.extend_from_slice(&(data.len() as u32).to_le_bytes());
            v.extend_from_slice(&(data.len() as u32).to_le_bytes());
        }
        cd.extend_from_slice(b"PK\x01\x02");
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&flags.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&[0u8; 4]);
        cd.extend_from_slice(&crc.to_le_bytes());
        cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
        cd.extend_from_slice(&[0u8; 12]); // extra len, comment len, disk, int attr, ext attr
        cd.extend_from_slice(&off.to_le_bytes()); // local header offset (@42)
        cd.extend_from_slice(name.as_bytes());
    }
    let cd_off = v.len() as u32;
    v.extend_from_slice(&cd);
    v.extend_from_slice(b"PK\x05\x06");
    v.extend_from_slice(&[0u8; 4]);
    v.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    v.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    v.extend_from_slice(&(cd.len() as u32).to_le_bytes());
    v.extend_from_slice(&cd_off.to_le_bytes());
    v.extend_from_slice(&0u16.to_le_bytes());
    v
}

fn wav(rng: &mut XorShift) -> Vec<u8> {
    let pcm = rng.bytes(4000);
    let mut v = b"RIFF".to_vec();
    v.extend_from_slice(&((4 + 24 + 8 + pcm.len()) as u32).to_le_bytes());
    v.extend_from_slice(b"WAVEfmt ");
    v.extend_from_slice(&16u32.to_le_bytes());
    v.extend_from_slice(&[1, 0, 1, 0, 0x44, 0xAC, 0, 0, 0x88, 0x58, 1, 0, 2, 0, 16, 0]);
    v.extend_from_slice(b"data");
    v.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    v.extend_from_slice(&pcm);
    v
}

fn mp4(rng: &mut XorShift, brand: &[u8; 4]) -> Vec<u8> {
    let mut v = vec![];
    v.extend_from_slice(&24u32.to_be_bytes());
    v.extend_from_slice(b"ftyp");
    v.extend_from_slice(brand);
    v.extend_from_slice(&0u32.to_be_bytes());
    v.extend_from_slice(b"isommp42");
    v.extend_from_slice(&16u32.to_be_bytes());
    v.extend_from_slice(b"moov");
    v.extend_from_slice(&rng.bytes(8));
    let media = rng.bytes(5000);
    v.extend_from_slice(&((8 + media.len()) as u32).to_be_bytes());
    v.extend_from_slice(b"mdat");
    v.extend_from_slice(&media);
    v
}

fn sqlite(rng: &mut XorShift) -> Vec<u8> {
    let mut v = vec![0u8; 100];
    v[..16].copy_from_slice(b"SQLite format 3\0");
    v[16..18].copy_from_slice(&1024u16.to_be_bytes());
    v[18] = 1;
    v[19] = 1;
    v[21] = 64;
    v[22] = 32;
    v[23] = 32;
    v[24..28].copy_from_slice(&7u32.to_be_bytes());
    v[28..32].copy_from_slice(&3u32.to_be_bytes());
    v[92..96].copy_from_slice(&7u32.to_be_bytes());
    v.extend_from_slice(&rng.bytes(3 * 1024 - 100));
    v
}

fn sevenz(rng: &mut XorShift) -> Vec<u8> {
    let packed = rng.bytes(3000);
    let next = rng.bytes(40);
    let mut tail = vec![];
    tail.extend_from_slice(&(packed.len() as u64).to_le_bytes());
    tail.extend_from_slice(&(next.len() as u64).to_le_bytes());
    tail.extend_from_slice(&crc32fast::hash(&next).to_le_bytes());
    let mut v = b"7z\xBC\xAF\x27\x1C\x00\x04".to_vec();
    v.extend_from_slice(&crc32fast::hash(&tail).to_le_bytes());
    v.extend_from_slice(&tail);
    v.extend_from_slice(&packed);
    v.extend_from_slice(&next);
    v
}

// ---------- helpers ----------
struct Placed {
    offset: usize,
    data: Vec<u8>,
    ext: &'static str,
}

fn quick_scan(src: &dyn BlockSource) -> ScanOutcome {
    Carver::new(
        SignatureRegistry::with_builtin(),
        CarveOptions::sector_aligned(),
    )
    .scan(src, &Control::new(), |_| {}, |_| {})
    .unwrap()
}

fn lab_image() -> (Vec<u8>, Vec<Placed>) {
    let mut rng = XorShift(0x0E17_E11D_2026);
    let files: Vec<(Vec<u8>, &'static str)> = vec![
        (png(&mut rng, 3000), "png"),
        (jpeg(&mut rng, 20_000, true), "jpg"),
        (gif(), "gif"),
        (bmp(), "bmp"),
        (pdf_with_update(), "pdf"),
        (
            zip(
                &[
                    ("hello.txt", b"Hola desde ENYELL RECOVER"),
                    ("src/main.rs", b"fn main() {}"),
                ],
                false,
            ),
            "zip",
        ),
        (
            zip(
                &[
                    ("[Content_Types].xml", b"<Types/>"),
                    ("word/document.xml", b"<w:document/>"),
                ],
                false,
            ),
            "docx",
        ),
        (
            zip(&[("notes.txt", b"data descriptor variant")], true),
            "zip",
        ),
        (wav(&mut rng), "wav"),
        (mp4(&mut rng, b"isom"), "mp4"),
        (mp4(&mut rng, b"qt  "), "mov"),
        (sqlite(&mut rng), "sqlite"),
        (sevenz(&mut rng), "7z"),
    ];
    let mut img = vec![0u8; 4 * MIB];
    // Noise block that must not produce results.
    let noise = rng.bytes(512 * 1024);
    img[3 * MIB..3 * MIB + noise.len()].copy_from_slice(&noise);
    let mut placed = vec![];
    let mut off = 64 * 1024;
    for (data, ext) in files {
        img[off..off + data.len()].copy_from_slice(&data);
        placed.push(Placed {
            offset: off,
            data: data.clone(),
            ext,
        });
        off += (data.len() + 4096).next_multiple_of(4096);
    }
    assert!(off < 3 * MIB);
    (img, placed)
}

// ---------- tests ----------
#[test]
fn recovers_every_builtin_format_exactly() {
    let (img, placed) = lab_image();
    let src = MemorySource::new(img);
    let out = quick_scan(&src);
    for p in &placed {
        let f = out
            .files
            .iter()
            .find(|f| f.offset == p.offset as u64)
            .unwrap_or_else(|| panic!("{} at {} not found; got {:#?}", p.ext, p.offset, out.files));
        assert_eq!(f.extension, p.ext, "wrong type at {}", p.offset);
        assert_eq!(f.length, p.data.len() as u64, "wrong length for {}", p.ext);
        assert_ne!(f.integrity, Integrity::Truncated, "{}", p.ext);
        assert_ne!(f.integrity, Integrity::Damaged, "{}", p.ext);
    }
    assert_eq!(
        out.files.len(),
        placed.len(),
        "false positives: {:#?}",
        out.files
    );
}

#[test]
fn extraction_is_byte_exact_and_detects_duplicates() {
    let mut rng = XorShift(99);
    let p = png(&mut rng, 5000);
    let mut img = vec![0u8; 2 * MIB];
    img[4096..4096 + p.len()].copy_from_slice(&p);
    img[MIB..MIB + p.len()].copy_from_slice(&p);
    let src = MemorySource::new(img);
    let outcome = quick_scan(&src);
    assert_eq!(outcome.files.len(), 2);

    let dir = tempfile::tempdir().unwrap();
    let out = SafeOutputDir::prepare(dir.path().join("recovered")).unwrap();
    let mut extracted: Vec<_> = outcome
        .files
        .iter()
        .map(|f| extract(&src, f, &out).unwrap())
        .collect();
    mark_duplicates(&mut extracted);
    for e in &extracted {
        assert_eq!(e.sha256, sha256_bytes(&p));
        assert_eq!(std::fs::read(&e.path).unwrap(), p);
        assert!(e.path.starts_with(out.root().join("images")));
    }
    assert_eq!(extracted[0].duplicate_of, None);
    assert_eq!(extracted[1].duplicate_of, Some(1));
}

#[test]
fn deep_scan_finds_unaligned_files() {
    let mut rng = XorShift(7);
    let p = png(&mut rng, 2000);
    let mut img = vec![0u8; MIB];
    let off = 300_003;
    img[off..off + p.len()].copy_from_slice(&p);
    let src = MemorySource::new(img);
    assert!(quick_scan(&src).files.is_empty());
    let deep = Carver::new(
        SignatureRegistry::with_builtin(),
        CarveOptions::byte_level(),
    )
    .scan(&src, &Control::new(), |_| {}, |_| {})
    .unwrap();
    assert_eq!(deep.files.len(), 1);
    assert_eq!(deep.files[0].offset, off as u64);
}

#[test]
fn random_noise_produces_no_false_positives() {
    let mut rng = XorShift(0xDEADBEEF);
    let src = MemorySource::new(rng.bytes(16 * MIB));
    let deep = Carver::new(
        SignatureRegistry::with_builtin(),
        CarveOptions::byte_level(),
    )
    .scan(&src, &Control::new(), |_| {}, |_| {})
    .unwrap();
    assert!(deep.files.is_empty(), "{:#?}", deep.files);
}

#[test]
fn truncated_jpeg_is_reported_as_truncated() {
    let mut rng = XorShift(5);
    let j = jpeg(&mut rng, 6000, false);
    let mut img = vec![0u8; MIB];
    img[8192..8192 + j.len()].copy_from_slice(&j);
    let out = quick_scan(&MemorySource::new(img));
    assert_eq!(out.files.len(), 1);
    assert_eq!(out.files[0].integrity, Integrity::Truncated);
    assert_eq!(out.files[0].length, j.len() as u64);
}

#[test]
fn corrupted_png_crc_is_damaged_not_verified() {
    let mut rng = XorShift(11);
    let mut p = png(&mut rng, 1000);
    p[100] ^= 0xFF; // inside IDAT
    let mut img = vec![0u8; MIB];
    img[0..p.len()].copy_from_slice(&p);
    let out = quick_scan(&MemorySource::new(img));
    assert_eq!(out.files.len(), 1);
    assert_eq!(out.files[0].integrity, Integrity::Damaged);
}

#[test]
fn cancellation_stops_the_scan() {
    let src = MemorySource::new(vec![0u8; 32 * MIB]);
    let cancel = Control::new();
    cancel.cancel();
    let out = Carver::new(SignatureRegistry::with_builtin(), CarveOptions::default())
        .scan(&src, &cancel, |_| {}, |_| {})
        .unwrap();
    assert!(out.cancelled);
    assert_eq!(out.bytes_scanned, 0);
}

/// A third-party format registered at runtime: the plugin entry point.
struct EnyellTestFormat;
impl FileSignature for EnyellTestFormat {
    fn id(&self) -> &'static str {
        "enyl"
    }
    fn name(&self) -> &'static str {
        "ENYELL test container"
    }
    fn extension(&self) -> &'static str {
        "enyl"
    }
    fn category(&self) -> Category {
        Category::Other
    }
    fn magics(&self) -> &[Magic] {
        const M: &[Magic] = &[Magic {
            offset: 0,
            bytes: b"ENYL",
        }];
        M
    }
    fn max_size(&self) -> u64 {
        1 << 20
    }
    fn measure(&self, src: &dyn BlockSource, offset: u64) -> Result<Option<Measured>> {
        let mut h = [0u8; 8];
        src.read_exact_at(offset, &mut h)?;
        let len = u32::from_le_bytes(h[4..8].try_into().unwrap()) as u64;
        Ok(Some(Measured::new(len, Integrity::Structural)))
    }
}

#[test]
fn plugin_signatures_can_be_registered() {
    let mut img = vec![0u8; MIB];
    img[2048..2052].copy_from_slice(b"ENYL");
    img[2052..2056].copy_from_slice(&100u32.to_le_bytes());
    let mut reg = SignatureRegistry::with_builtin();
    reg.register(Arc::new(EnyellTestFormat));
    let out = Carver::new(reg, CarveOptions::default())
        .scan(&MemorySource::new(img), &Control::new(), |_| {}, |_| {})
        .unwrap();
    assert_eq!(out.files.len(), 1);
    assert_eq!(
        (out.files[0].extension.as_str(), out.files[0].length),
        ("enyl", 100)
    );
}

#[test]
fn type_filter_restricts_signatures() {
    let (img, _) = lab_image();
    let mut reg = SignatureRegistry::with_builtin();
    reg.retain_ids(&["png".into(), "pdf".into()]);
    let out = Carver::new(reg, CarveOptions::default())
        .scan(&MemorySource::new(img), &Control::new(), |_| {}, |_| {})
        .unwrap();
    let exts: Vec<_> = out.files.iter().map(|f| f.extension.as_str()).collect();
    assert_eq!(exts, vec!["png", "pdf"]);
}
