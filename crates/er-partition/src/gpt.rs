//! GUID Partition Table parsing (UEFI specification, chapter 5).

use crate::guid::{format_guid, gpt_type_name};
use crate::Partition;
use er_core::{BlockSource, Result};

pub struct GptDisk {
    pub disk_guid: String,
    pub partitions: Vec<Partition>,
    pub warnings: Vec<String>,
}

const MAX_ENTRIES: u64 = 4096;

/// Parses a GPT header located at `lba` with the given sector size.
/// Returns `None` when there is no valid header there (bad signature or CRC).
pub fn parse(src: &dyn BlockSource, sector: u32, lba: u64) -> Result<Option<GptDisk>> {
    let ss = sector as u64;
    let off = lba * ss;
    if off + ss > src.len() {
        return Ok(None);
    }
    let mut hdr = vec![0u8; sector as usize];
    src.read_exact_at(off, &mut hdr)?;
    if &hdr[0..8] != b"EFI PART" {
        return Ok(None);
    }
    let hsize = u32::from_le_bytes(hdr[12..16].try_into().unwrap()) as usize;
    if !(92..=sector as usize).contains(&hsize) {
        return Ok(None);
    }
    let stored_crc = u32::from_le_bytes(hdr[16..20].try_into().unwrap());
    let mut tmp = hdr[..hsize].to_vec();
    tmp[16..20].fill(0);
    if crc32fast::hash(&tmp) != stored_crc {
        return Ok(None);
    }
    let rd64 = |o: usize| u64::from_le_bytes(hdr[o..o + 8].try_into().unwrap());
    let rd32 = |o: usize| u32::from_le_bytes(hdr[o..o + 4].try_into().unwrap());
    let first_usable = rd64(40);
    let last_usable = rd64(48);
    let disk_guid = format_guid(hdr[56..72].try_into().unwrap());
    let entries_lba = rd64(72);
    let count = rd32(80) as u64;
    let esize = rd32(84) as u64;
    let entries_crc = rd32(88);

    let mut warnings = vec![];
    if esize < 128 || esize % 8 != 0 || esize > 4096 || count == 0 || count > MAX_ENTRIES {
        warnings.push(format!(
            "implausible GPT entry array ({count} x {esize} bytes)"
        ));
        return Ok(Some(GptDisk {
            disk_guid,
            partitions: vec![],
            warnings,
        }));
    }
    let array_len = (count * esize) as usize;
    let array_off = entries_lba * ss;
    if array_off + array_len as u64 > src.len() {
        warnings.push("GPT entry array lies beyond the end of the source".into());
        return Ok(Some(GptDisk {
            disk_guid,
            partitions: vec![],
            warnings,
        }));
    }
    let mut array = vec![0u8; array_len];
    src.read_exact_at(array_off, &mut array)?;
    if crc32fast::hash(&array) != entries_crc {
        warnings.push("GPT partition entry array CRC mismatch: entries may be damaged".into());
    }

    let mut partitions = vec![];
    for i in 0..count as usize {
        let e = &array[i * esize as usize..(i + 1) * esize as usize];
        let type_raw: [u8; 16] = e[0..16].try_into().unwrap();
        if type_raw == [0u8; 16] {
            continue;
        }
        let first = u64::from_le_bytes(e[32..40].try_into().unwrap());
        let last = u64::from_le_bytes(e[40..48].try_into().unwrap());
        if last < first {
            warnings.push(format!("GPT entry {} has last LBA < first LBA", i + 1));
            continue;
        }
        if first < first_usable || last > last_usable {
            warnings.push(format!("GPT entry {} lies outside the usable area", i + 1));
        }
        let name_units: Vec<u16> = e[56..128]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&u| u != 0)
            .collect();
        let name = String::from_utf16_lossy(&name_units);
        let type_guid = format_guid(&type_raw);
        let attrs = u64::from_le_bytes(e[48..56].try_into().unwrap());
        partitions.push(Partition {
            index: i as u32 + 1,
            start_lba: first,
            sector_count: last - first + 1,
            offset: first * ss,
            length: (last - first + 1) * ss,
            type_name: gpt_type_name(&type_guid).to_string(),
            type_id: type_guid,
            name: (!name.is_empty()).then_some(name),
            unique_guid: Some(format_guid(e[16..32].try_into().unwrap())),
            bootable: attrs & 0x4 != 0,
            filesystem: None,
        });
    }
    Ok(Some(GptDisk {
        disk_guid,
        partitions,
        warnings,
    }))
}
