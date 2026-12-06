//! File-system detection from a volume boot sector (VBR).
//!
//! References: Microsoft FAT specification (fatgen103), Microsoft exFAT specification,
//! NTFS boot sector layout (BPB + extended BPB), BitLocker `-FVE-FS-` signature,
//! ReFS volume boot record (`ReFS` + `FSRS`).

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FsKind {
    Ntfs,
    Fat12,
    Fat16,
    Fat32,
    ExFat,
    ReFs,
    BitLocker,
}

impl FsKind {
    pub fn name(self) -> &'static str {
        match self {
            FsKind::Ntfs => "NTFS",
            FsKind::Fat12 => "FAT12",
            FsKind::Fat16 => "FAT16",
            FsKind::Fat32 => "FAT32",
            FsKind::ExFat => "exFAT",
            FsKind::ReFs => "ReFS",
            FsKind::BitLocker => "BitLocker",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FsInfo {
    pub kind: FsKind,
    pub bytes_per_sector: u32,
    pub cluster_size: u32,
    /// Size of the volume as declared by the boot sector.
    pub total_bytes: u64,
    pub label: Option<String>,
    pub serial: Option<String>,
    pub notes: Vec<String>,
}

fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

fn valid_bps(bps: u32) -> bool {
    matches!(bps, 512 | 1024 | 2048 | 4096)
}

fn text(b: &[u8]) -> Option<String> {
    let s: String = b
        .iter()
        .map(|&c| {
            if c.is_ascii_graphic() || c == b' ' {
                c as char
            } else {
                ' '
            }
        })
        .collect();
    let s = s.trim().to_string();
    (!s.is_empty() && s != "NO NAME").then_some(s)
}

/// Detects the file system described by a 512-byte (or larger) boot sector.
pub fn detect(boot: &[u8]) -> Option<FsInfo> {
    if boot.len() < 512 {
        return None;
    }
    let sig = boot[510] == 0x55 && boot[511] == 0xAA;

    if &boot[3..11] == b"-FVE-FS-" {
        return Some(FsInfo {
            kind: FsKind::BitLocker,
            bytes_per_sector: u16le(boot, 11) as u32,
            cluster_size: 0,
            total_bytes: 0,
            label: None,
            serial: None,
            notes: vec![
                "Encrypted BitLocker volume: contents cannot be analyzed until it is unlocked."
                    .into(),
            ],
        });
    }

    if &boot[3..11] == b"NTFS    " && sig {
        let bps = u16le(boot, 11) as u32;
        let spc_raw = boot[13];
        if !valid_bps(bps) || spc_raw == 0 {
            return None;
        }
        let spc: u32 = if spc_raw <= 0x80 {
            spc_raw as u32
        } else {
            // Values > 0x80 encode 2^(256 - value) sectors per cluster.
            let shift = 256u32 - spc_raw as u32;
            if shift > 20 {
                return None;
            }
            1 << shift
        };
        if !spc.is_power_of_two() {
            return None;
        }
        let total_sectors = u64le(boot, 40);
        let mft_lcn = u64le(boot, 48);
        if total_sectors == 0 || mft_lcn == 0 {
            return None;
        }
        return Some(FsInfo {
            kind: FsKind::Ntfs,
            bytes_per_sector: bps,
            cluster_size: bps * spc,
            total_bytes: total_sectors.saturating_mul(bps as u64),
            label: None,
            serial: Some(format!("{:016X}", u64le(boot, 72))),
            notes: vec![],
        });
    }

    if &boot[3..11] == b"EXFAT   " && sig {
        if boot[11..64].iter().any(|&b| b != 0) {
            return None;
        }
        let bps_shift = boot[108] as u32;
        let spc_shift = boot[109] as u32;
        if !(9..=12).contains(&bps_shift) || bps_shift + spc_shift > 25 {
            return None;
        }
        let vol_len = u64le(boot, 72);
        return Some(FsInfo {
            kind: FsKind::ExFat,
            bytes_per_sector: 1 << bps_shift,
            cluster_size: 1 << (bps_shift + spc_shift),
            total_bytes: vol_len.saturating_mul(1u64 << bps_shift),
            label: None,
            serial: Some(format!("{:08X}", u32le(boot, 100))),
            notes: vec![],
        });
    }

    if &boot[3..11] == b"ReFS\0\0\0\0" && &boot[16..20] == b"FSRS" {
        let sectors = u64le(boot, 0x18);
        let bps = u32le(boot, 0x20);
        let spc = u32le(boot, 0x24);
        return Some(FsInfo {
            kind: FsKind::ReFs,
            bytes_per_sector: bps,
            cluster_size: bps.saturating_mul(spc),
            total_bytes: sectors.saturating_mul(bps as u64),
            label: None,
            serial: Some(format!("{:016X}", u64le(boot, 0x38))),
            notes: vec![format!(
                "ReFS {}.{} detected. Analysis only: ReFS recovery is not implemented yet.",
                boot[0x28], boot[0x29]
            )],
        });
    }

    detect_fat(boot, sig)
}

fn detect_fat(boot: &[u8], sig: bool) -> Option<FsInfo> {
    if !sig || !(boot[0] == 0xEB || boot[0] == 0xE9) {
        return None;
    }
    let is_fat32_str = &boot[82..87] == b"FAT32";
    let is_fat_str = &boot[54..57] == b"FAT";
    if !is_fat32_str && !is_fat_str {
        return None;
    }
    let bps = u16le(boot, 11) as u32;
    let spc = boot[13] as u32;
    let rsvd = u16le(boot, 14) as u64;
    let nfats = boot[16] as u64;
    let root_ent = u16le(boot, 17) as u64;
    let tot16 = u16le(boot, 19) as u64;
    let fatsz16 = u16le(boot, 22) as u64;
    let tot32 = u32le(boot, 32) as u64;
    let fatsz32 = u32le(boot, 36) as u64;
    if !valid_bps(bps)
        || spc == 0
        || !spc.is_power_of_two()
        || rsvd == 0
        || !(1..=2).contains(&nfats)
    {
        return None;
    }
    let fatsz = if fatsz16 != 0 { fatsz16 } else { fatsz32 };
    let total = if tot16 != 0 { tot16 } else { tot32 };
    if fatsz == 0 || total == 0 {
        return None;
    }
    let root_sectors = (root_ent * 32).div_ceil(bps as u64);
    let meta = rsvd + nfats * fatsz + root_sectors;
    if meta >= total {
        return None;
    }
    let clusters = (total - meta) / spc as u64;
    let kind = if clusters < 4085 {
        FsKind::Fat12
    } else if clusters < 65525 {
        FsKind::Fat16
    } else {
        FsKind::Fat32
    };
    let (label, serial) = if kind == FsKind::Fat32 {
        (text(&boot[71..82]), u32le(boot, 67))
    } else {
        (text(&boot[43..54]), u32le(boot, 39))
    };
    Some(FsInfo {
        kind,
        bytes_per_sector: bps,
        cluster_size: bps * spc,
        total_bytes: total * bps as u64,
        label,
        serial: Some(format!("{:04X}-{:04X}", serial >> 16, serial & 0xFFFF)),
        notes: vec![],
    })
}

#[cfg(test)]
pub(crate) mod testdata {
    //! Synthetic boot sectors shared by the crate's tests.

    pub fn ntfs_boot(total_sectors: u64, serial: u64) -> Vec<u8> {
        let mut b = vec![0u8; 512];
        b[0..3].copy_from_slice(&[0xEB, 0x52, 0x90]);
        b[3..11].copy_from_slice(b"NTFS    ");
        b[11..13].copy_from_slice(&512u16.to_le_bytes());
        b[13] = 8;
        b[21] = 0xF8;
        b[40..48].copy_from_slice(&total_sectors.to_le_bytes());
        b[48..56].copy_from_slice(&4u64.to_le_bytes());
        b[56..64].copy_from_slice(&8u64.to_le_bytes());
        b[72..80].copy_from_slice(&serial.to_le_bytes());
        b[510] = 0x55;
        b[511] = 0xAA;
        b
    }

    pub fn fat32_boot(total_sectors: u32, serial: u32, label: &[u8; 11]) -> Vec<u8> {
        let mut b = vec![0u8; 512];
        b[0..3].copy_from_slice(&[0xEB, 0x58, 0x90]);
        b[3..11].copy_from_slice(b"MSDOS5.0");
        b[11..13].copy_from_slice(&512u16.to_le_bytes());
        b[13] = 1;
        b[14..16].copy_from_slice(&32u16.to_le_bytes());
        b[16] = 2;
        b[21] = 0xF8;
        b[32..36].copy_from_slice(&total_sectors.to_le_bytes());
        // enough clusters to be FAT32
        let fatsz = (total_sectors / 128) + 1;
        b[36..40].copy_from_slice(&fatsz.to_le_bytes());
        b[44..48].copy_from_slice(&2u32.to_le_bytes());
        b[66] = 0x29;
        b[67..71].copy_from_slice(&serial.to_le_bytes());
        b[71..82].copy_from_slice(label);
        b[82..90].copy_from_slice(b"FAT32   ");
        b[510] = 0x55;
        b[511] = 0xAA;
        b
    }

    pub fn exfat_boot(sectors: u64, serial: u32) -> Vec<u8> {
        let mut b = vec![0u8; 512];
        b[0..3].copy_from_slice(&[0xEB, 0x76, 0x90]);
        b[3..11].copy_from_slice(b"EXFAT   ");
        b[72..80].copy_from_slice(&sectors.to_le_bytes());
        b[100..104].copy_from_slice(&serial.to_le_bytes());
        b[108] = 9;
        b[109] = 3;
        b[510] = 0x55;
        b[511] = 0xAA;
        b
    }
}

#[cfg(test)]
mod tests {
    use super::testdata::*;
    use super::*;

    #[test]
    fn detects_ntfs() {
        let fs = detect(&ntfs_boot(204800, 0x1122334455667788)).unwrap();
        assert_eq!(fs.kind, FsKind::Ntfs);
        assert_eq!(fs.cluster_size, 4096);
        assert_eq!(fs.total_bytes, 204800 * 512);
        assert_eq!(fs.serial.as_deref(), Some("1122334455667788"));
    }

    #[test]
    fn detects_fat32_with_label() {
        let fs = detect(&fat32_boot(2_000_000, 0xABCD1234, b"ENYELL USB ")).unwrap();
        assert_eq!(fs.kind, FsKind::Fat32);
        assert_eq!(fs.label.as_deref(), Some("ENYELL USB"));
        assert_eq!(fs.serial.as_deref(), Some("ABCD-1234"));
    }

    #[test]
    fn detects_exfat() {
        let fs = detect(&exfat_boot(1_000_000, 7)).unwrap();
        assert_eq!(fs.kind, FsKind::ExFat);
        assert_eq!(fs.cluster_size, 4096);
    }

    #[test]
    fn detects_bitlocker_and_rejects_noise() {
        let mut b = ntfs_boot(100, 1);
        b[3..11].copy_from_slice(b"-FVE-FS-");
        assert_eq!(detect(&b).unwrap().kind, FsKind::BitLocker);
        assert!(detect(&[0u8; 512]).is_none());
        let mut noise = vec![0xA5u8; 512];
        noise[510] = 0x55;
        noise[511] = 0xAA;
        assert!(detect(&noise).is_none());
    }
}
