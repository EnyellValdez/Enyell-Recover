//! Master Boot Record parsing, including the extended-partition (EBR) chain.

use crate::guid::mbr_type_name;
use crate::Partition;
use er_core::{BlockSource, Result};
use std::collections::HashSet;

const MAX_LOGICAL: usize = 128;

#[derive(Debug, Clone, Copy)]
pub struct MbrEntry {
    pub slot: usize,
    pub status: u8,
    pub ptype: u8,
    pub start: u32,
    pub count: u32,
}

fn raw_entry(sector: &[u8], slot: usize) -> MbrEntry {
    let o = 446 + slot * 16;
    MbrEntry {
        slot,
        status: sector[o],
        ptype: sector[o + 4],
        start: u32::from_le_bytes(sector[o + 8..o + 12].try_into().unwrap()),
        count: u32::from_le_bytes(sector[o + 12..o + 16].try_into().unwrap()),
    }
}

/// Non-empty, plausible entries of a sector that carries a partition table.
pub fn entries(sector: &[u8]) -> Vec<MbrEntry> {
    (0..4)
        .map(|i| raw_entry(sector, i))
        .filter(|e| e.ptype != 0 && e.count != 0 && (e.status == 0 || e.status == 0x80))
        .collect()
}

pub fn is_extended(t: u8) -> bool {
    matches!(t, 0x05 | 0x0F | 0x85)
}

fn make(index: u32, e: &MbrEntry, start_lba: u64) -> Partition {
    Partition {
        index,
        start_lba,
        sector_count: e.count as u64,
        offset: start_lba * 512,
        length: e.count as u64 * 512,
        type_id: format!("0x{:02X}", e.ptype),
        type_name: mbr_type_name(e.ptype).to_string(),
        name: None,
        unique_guid: None,
        bootable: e.status == 0x80,
        filesystem: None,
    }
}

pub fn parse(
    src: &dyn BlockSource,
    primary: &[MbrEntry],
    warnings: &mut Vec<String>,
) -> Result<Vec<Partition>> {
    let mut out = vec![];
    for e in primary {
        if is_extended(e.ptype) {
            walk_extended(src, e.start as u64, &mut out, warnings)?;
        } else {
            out.push(make(e.slot as u32 + 1, e, e.start as u64));
        }
    }
    Ok(out)
}

fn walk_extended(
    src: &dyn BlockSource,
    ext_start: u64,
    out: &mut Vec<Partition>,
    warnings: &mut Vec<String>,
) -> Result<()> {
    let mut ebr = ext_start;
    let mut visited = HashSet::new();
    let mut index = 5u32;
    let mut sector = vec![0u8; 512];
    for _ in 0..MAX_LOGICAL {
        if !visited.insert(ebr) {
            warnings.push(format!("extended partition chain loops at LBA {ebr}"));
            return Ok(());
        }
        let off = ebr * 512;
        if off + 512 > src.len() {
            warnings.push(format!("EBR at LBA {ebr} is beyond the end of the source"));
            return Ok(());
        }
        src.read_exact_at(off, &mut sector)?;
        if sector[510] != 0x55 || sector[511] != 0xAA {
            warnings.push(format!("EBR at LBA {ebr} has no 0x55AA signature"));
            return Ok(());
        }
        let logical = raw_entry(&sector, 0);
        if logical.ptype != 0 && logical.count != 0 {
            out.push(make(index, &logical, ebr + logical.start as u64));
            index += 1;
        }
        let next = raw_entry(&sector, 1);
        if is_extended(next.ptype) && next.start != 0 {
            ebr = ext_start + next.start as u64;
        } else {
            return Ok(());
        }
    }
    warnings.push(format!(
        "extended partition chain truncated after {MAX_LOGICAL} entries"
    ));
    Ok(())
}
