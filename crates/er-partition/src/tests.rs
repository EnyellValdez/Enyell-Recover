//! Partition laboratory: synthetic disks with known layouts.

use super::*;
use crate::fs_detect::testdata::*;
use crate::guid::parse_guid;
use er_core::Control;
use er_core::MemorySource;

const MIB: usize = 1 << 20;

fn put(img: &mut [u8], off: usize, data: &[u8]) {
    img[off..off + data.len()].copy_from_slice(data);
}

fn mbr_entry(
    img: &mut [u8],
    sector_off: usize,
    slot: usize,
    status: u8,
    ty: u8,
    start: u32,
    count: u32,
) {
    let o = sector_off + 446 + slot * 16;
    img[o] = status;
    img[o + 4] = ty;
    img[o + 8..o + 12].copy_from_slice(&start.to_le_bytes());
    img[o + 12..o + 16].copy_from_slice(&count.to_le_bytes());
    img[sector_off + 510] = 0x55;
    img[sector_off + 511] = 0xAA;
}

#[test]
fn mbr_with_extended_chain() {
    let mut img = vec![0u8; 8 * MIB];
    mbr_entry(&mut img, 0, 0, 0x80, 0x07, 2048, 4096);
    mbr_entry(&mut img, 0, 1, 0x00, 0x0F, 8192, 8192);
    put(&mut img, 2048 * 512, &ntfs_boot(4095, 0xAA));
    // EBR #1 at 8192: logical exFAT at +63, next EBR at ext+4000
    mbr_entry(&mut img, 8192 * 512, 0, 0, 0x07, 63, 2000);
    mbr_entry(&mut img, 8192 * 512, 1, 0, 0x05, 4000, 3000);
    put(&mut img, (8192 + 63) * 512, &exfat_boot(2000, 0xBEEF));
    // EBR #2 at 12192: logical Linux
    mbr_entry(&mut img, 12192 * 512, 0, 0, 0x83, 63, 1000);

    let layout = analyze(&MemorySource::new(img)).unwrap();
    assert_eq!(layout.scheme, Scheme::Mbr);
    assert_eq!(layout.partitions.len(), 3, "{:?}", layout.partitions);
    let p1 = &layout.partitions[0];
    assert_eq!((p1.index, p1.offset, p1.bootable), (1, 2048 * 512, true));
    assert_eq!(p1.filesystem.as_ref().unwrap().kind, FsKind::Ntfs);
    let l1 = &layout.partitions[1];
    assert_eq!((l1.index, l1.start_lba), (5, 8255));
    assert_eq!(l1.filesystem.as_ref().unwrap().kind, FsKind::ExFat);
    let l2 = &layout.partitions[2];
    assert_eq!(
        (l2.index, l2.start_lba, l2.type_name.as_str()),
        (6, 12255, "Linux")
    );
    assert!(layout.warnings.is_empty(), "{:?}", layout.warnings);
}

#[test]
fn mbr_extended_loop_is_detected() {
    let mut img = vec![0u8; 8 * MIB];
    // EBR#1 (LBA 4096) -> EBR#2 (LBA 5096) -> EBR#2 again: a hostile loop.
    mbr_entry(&mut img, 0, 0, 0, 0x05, 4096, 4096);
    mbr_entry(&mut img, 4096 * 512, 0, 0, 0x83, 63, 100);
    mbr_entry(&mut img, 4096 * 512, 1, 0, 0x05, 1000, 100);
    mbr_entry(&mut img, 5096 * 512, 0, 0, 0x83, 63, 100);
    mbr_entry(&mut img, 5096 * 512, 1, 0, 0x05, 1000, 100);
    let layout = analyze(&MemorySource::new(img)).unwrap();
    assert!(
        layout.warnings.iter().any(|w| w.contains("loops")),
        "{:?}",
        layout.warnings
    );
}

fn build_gpt(img: &mut [u8], header_lba: u64, entries_lba: u64, backup_lba: u64, entries: &[u8]) {
    let ss = 512usize;
    let total_lba = (img.len() / ss) as u64;
    put(img, entries_lba as usize * ss, entries);
    let mut h = vec![0u8; 92];
    h[0..8].copy_from_slice(b"EFI PART");
    h[8..12].copy_from_slice(&0x0001_0000u32.to_le_bytes());
    h[12..16].copy_from_slice(&92u32.to_le_bytes());
    h[24..32].copy_from_slice(&header_lba.to_le_bytes());
    h[32..40].copy_from_slice(&backup_lba.to_le_bytes());
    h[40..48].copy_from_slice(&34u64.to_le_bytes());
    h[48..56].copy_from_slice(&(total_lba - 34).to_le_bytes());
    h[56..72].copy_from_slice(&parse_guid("11111111-2222-3333-4444-555555555555").unwrap());
    h[72..80].copy_from_slice(&entries_lba.to_le_bytes());
    h[80..84].copy_from_slice(&128u32.to_le_bytes());
    h[84..88].copy_from_slice(&128u32.to_le_bytes());
    h[88..92].copy_from_slice(&crc32fast::hash(entries).to_le_bytes());
    let crc = crc32fast::hash(&h);
    h[16..20].copy_from_slice(&crc.to_le_bytes());
    put(img, header_lba as usize * ss, &h);
}

fn gpt_image() -> Vec<u8> {
    let mut img = vec![0u8; 8 * MIB];
    let total_lba = (img.len() / 512) as u32;
    mbr_entry(&mut img, 0, 0, 0, 0xEE, 1, total_lba - 1);
    let mut entries = vec![0u8; 128 * 128];
    entries[0..16].copy_from_slice(&parse_guid("EBD0A0A2-B9E5-4433-87C0-68B6B72699C7").unwrap());
    entries[16..32].copy_from_slice(&parse_guid("AAAAAAAA-BBBB-CCCC-DDDD-EEEEEEEEEEEE").unwrap());
    entries[32..40].copy_from_slice(&2048u64.to_le_bytes());
    entries[40..48].copy_from_slice(&6143u64.to_le_bytes());
    for (i, u) in "Data".encode_utf16().enumerate() {
        entries[56 + i * 2..58 + i * 2].copy_from_slice(&u.to_le_bytes());
    }
    let last = total_lba as u64 - 1;
    build_gpt(&mut img, 1, 2, last, &entries);
    build_gpt(&mut img, last, last - 32, 1, &entries);
    put(&mut img, 2048 * 512, &ntfs_boot(4095, 0x42));
    img
}

#[test]
fn gpt_primary() {
    let layout = analyze(&MemorySource::new(gpt_image())).unwrap();
    assert_eq!(layout.scheme, Scheme::Gpt);
    assert_eq!(
        layout.disk_guid.as_deref(),
        Some("11111111-2222-3333-4444-555555555555")
    );
    assert_eq!(layout.partitions.len(), 1);
    let p = &layout.partitions[0];
    assert_eq!(p.type_name, "Microsoft Basic Data");
    assert_eq!(p.name.as_deref(), Some("Data"));
    assert_eq!((p.offset, p.length), (2048 * 512, 4096 * 512));
    assert_eq!(p.filesystem.as_ref().unwrap().kind, FsKind::Ntfs);
    assert!(layout.warnings.is_empty(), "{:?}", layout.warnings);
}

#[test]
fn gpt_falls_back_to_backup_header() {
    let mut img = gpt_image();
    img[512 + 20] ^= 0xFF; // corrupt primary header → CRC mismatch
    let layout = analyze(&MemorySource::new(img)).unwrap();
    assert_eq!(layout.scheme, Scheme::Gpt);
    assert_eq!(layout.partitions.len(), 1);
    assert!(layout.warnings.iter().any(|w| w.contains("backup")));
}

#[test]
fn gpt_entry_crc_mismatch_is_reported() {
    let mut img = gpt_image();
    img[2 * 512 + 100] ^= 0x01; // inside entry 1's name
    let layout = analyze(&MemorySource::new(img)).unwrap();
    assert!(layout.warnings.iter().any(|w| w.contains("CRC")));
}

#[test]
fn superfloppy_usb_stick() {
    let mut img = vec![0u8; 2 * MIB];
    put(&mut img, 0, &exfat_boot(4096, 1));
    let layout = analyze(&MemorySource::new(img)).unwrap();
    assert_eq!(layout.scheme, Scheme::Superfloppy);
    assert_eq!(
        layout.partitions[0].filesystem.as_ref().unwrap().kind,
        FsKind::ExFat
    );
}

#[test]
fn lost_ntfs_partition_is_found_with_backup() {
    let mut img = vec![0u8; 8 * MIB];
    // Partition table wiped, but the NTFS volume and its backup boot sector survive.
    let start = 2048 * 512;
    put(&mut img, start, &ntfs_boot(4095, 0x77));
    put(&mut img, start + 4095 * 512, &ntfs_boot(4095, 0x77));
    let src = MemorySource::new(img);
    let layout = analyze(&src).unwrap();
    assert_eq!(layout.scheme, Scheme::Unknown);
    let rep = lost::scan(&src, &layout.partitions, &Control::new(), |_, _| {}).unwrap();
    assert_eq!(rep.candidates.len(), 1, "{:?}", rep.candidates);
    let c = &rep.candidates[0];
    assert_eq!(c.offset, start as u64);
    assert_eq!(c.confidence, lost::Confidence::High);
    assert!(!c.matches_known);
}

#[test]
fn lost_scan_flags_known_partitions() {
    let src = MemorySource::new(gpt_image());
    let layout = analyze(&src).unwrap();
    let rep = lost::scan(&src, &layout.partitions, &Control::new(), |_, _| {}).unwrap();
    assert!(rep.candidates.iter().all(|c| c.matches_known));
}
