//! # er-device
//!
//! Storage-device layer of **ENYELL RECOVER 2026** (Windows):
//!
//! * enumeration of physical drives (`\\.\PhysicalDriveN`) with model, serial, bus, removable,
//!   SSD / TRIM detection and failure prediction — **without** administrator rights;
//! * enumeration of volumes (letters, label, file system, capacity, free space, owning disk);
//! * read-only raw access to drives and volumes through sector-aligned reads
//!   (administrator rights required by Windows);
//! * platform capability detection (Windows version/build, architecture, elevation).
//!
//! Every handle is opened for reading only. Nothing here can write to a device.

pub mod aligned;
#[cfg(windows)]
mod win;

pub use aligned::{AlignedBuf, AlignedSource, SectorIo};

use er_core::{BlockSource, ImageFile, Result};
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct VolumeInfo {
    /// `C:` style mount point.
    pub letter: String,
    pub label: Option<String>,
    pub filesystem: Option<String>,
    pub total_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    /// fixed, removable, network, cdrom, ramdisk, unknown
    pub drive_type: String,
    /// Physical drive that holds the (first extent of the) volume.
    pub disk_number: Option<u32>,
    pub offset_on_disk: Option<u64>,
    /// `true` if Windows runs from this volume.
    pub is_system: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceInfo {
    pub index: u32,
    /// `\\.\PhysicalDriveN`
    pub path: String,
    pub size: u64,
    pub sector_size: u32,
    pub vendor: Option<String>,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub revision: Option<String>,
    pub bus: String,
    pub removable: bool,
    /// `Some(true)` for solid-state storage (no seek penalty).
    pub ssd: Option<bool>,
    /// TRIM enabled: deleted data on SSDs is usually erased quickly.
    pub trim: Option<bool>,
    /// Drive's own failure prediction (SMART summary), when the driver supports it. For NVMe
    /// drives that do not answer the generic query it comes from the health log's critical
    /// warning (spare, reliability, read-only).
    pub failure_predicted: Option<bool>,
    /// NVMe SMART / health information log (page 02h), when the drive gives it.
    pub health: Option<NvmeHealth>,
    pub volumes: Vec<VolumeInfo>,
    pub contains_system: bool,
}

/// What an NVMe drive reports about itself in its SMART / health information log
/// (NVM Express base specification, log page 02h). Read with a query; nothing is sent to the
/// drive that changes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NvmeHealth {
    /// Critical warning bits: 0 spare below threshold, 1 temperature, 2 reliability degraded,
    /// 3 read-only, 4 volatile backup failed.
    pub critical_warning: u8,
    pub temperature_c: i32,
    /// Remaining spare capacity, percent.
    pub available_spare: u8,
    pub spare_threshold: u8,
    /// Estimated life used, percent (can exceed 100).
    pub percentage_used: u8,
    pub data_read_bytes: u64,
    pub data_written_bytes: u64,
    pub power_on_hours: u64,
    pub power_cycles: u64,
    pub unsafe_shutdowns: u64,
    pub media_errors: u64,
    pub error_log_entries: u64,
}

impl NvmeHealth {
    /// Decodes the 512-byte health log page. `None` if it is too short or empty.
    pub fn decode(b: &[u8]) -> Option<Self> {
        if b.len() < 192 || b[..192].iter().all(|&x| x == 0) {
            return None;
        }
        // 128-bit counters; the low 64 bits are more than any real drive reaches.
        let u = |o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
        // Data units are thousands of 512-byte blocks.
        let units = |o: usize| u(o).saturating_mul(512_000);
        let kelvin = u16::from_le_bytes([b[1], b[2]]) as i32;
        Some(Self {
            critical_warning: b[0],
            temperature_c: if kelvin > 0 { kelvin - 273 } else { 0 },
            available_spare: b[3],
            spare_threshold: b[4],
            percentage_used: b[5],
            data_read_bytes: units(32),
            data_written_bytes: units(48),
            power_cycles: u(112),
            power_on_hours: u(128),
            unsafe_shutdowns: u(144),
            media_errors: u(160),
            error_log_entries: u(176),
        })
    }

    /// The drive says it is failing or worn out: spare below threshold, reliability degraded
    /// or switched to read-only. A temperature warning alone is not a failure.
    pub fn failing(&self) -> bool {
        self.critical_warning & 0b1101 != 0
    }
}

impl DeviceInfo {
    /// Human-readable warnings to show before a recovery.
    pub fn warnings(&self) -> Vec<String> {
        let mut w = vec![];
        if self.contains_system {
            w.push("This drive contains the running Windows installation. Every minute of use can overwrite deleted data; for important cases, image it from another computer.".into());
        }
        if self.ssd == Some(true) && self.trim != Some(false) {
            w.push("Solid-state drive with TRIM: deleted files are often erased by the drive itself shortly after deletion. Recovery chances are low.".into());
        }
        if self.failure_predicted == Some(true) {
            w.push("The drive reports an imminent failure. Create a disk image first and recover from the image.".into());
        }
        w
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Support {
    /// The exact build was validated by the test lab.
    Tested,
    /// A supported Windows family but this build was not validated.
    Compatible,
    /// Unknown or unsupported platform.
    Unverified,
}

#[derive(Debug, Clone, Serialize)]
pub struct Capabilities {
    pub os: String,
    pub build: Option<u32>,
    pub display_version: Option<String>,
    pub arch: &'static str,
    pub elevated: bool,
    pub support: Support,
    pub raw_device_access: bool,
    pub notes: Vec<String>,
}

/// Windows builds validated by the project's test lab.
pub const TESTED_BUILDS: &[u32] = &[19045];

pub fn capabilities() -> Capabilities {
    #[cfg(windows)]
    {
        win::capabilities()
    }
    #[cfg(not(windows))]
    {
        Capabilities {
            os: std::env::consts::OS.to_string(),
            build: None,
            display_version: None,
            arch: std::env::consts::ARCH,
            elevated: false,
            support: Support::Unverified,
            raw_device_access: false,
            notes: vec![
                "Device access is only implemented for Windows. Disk images work everywhere."
                    .into(),
            ],
        }
    }
}

pub fn is_elevated() -> bool {
    #[cfg(windows)]
    {
        win::is_elevated()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Physical drives with their volumes. Works without administrator rights.
pub fn list_devices() -> Vec<DeviceInfo> {
    #[cfg(windows)]
    {
        win::list_devices()
    }
    #[cfg(not(windows))]
    {
        vec![]
    }
}

pub fn list_volumes() -> Vec<VolumeInfo> {
    #[cfg(windows)]
    {
        win::list_volumes()
    }
    #[cfg(not(windows))]
    {
        vec![]
    }
}

/// Physical drives that hold the volume containing `path` (which must exist).
pub fn disks_of_path(path: &Path) -> Vec<u32> {
    #[cfg(windows)]
    {
        win::disks_of_path(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        vec![]
    }
}

/// What the user asked to analyse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceSpec {
    /// `disk:N` or `\\.\PhysicalDriveN`
    Disk(u32),
    /// `volume:C` or `\\.\C:` or `C:`
    Volume(char),
    /// A disk image file.
    Image(std::path::PathBuf),
}

impl SourceSpec {
    pub fn parse(s: &str) -> Self {
        let t = s.trim();
        let lower = t.to_ascii_lowercase();
        if let Some(n) = lower.strip_prefix("disk:").and_then(|n| n.parse().ok()) {
            return SourceSpec::Disk(n);
        }
        if let Some(n) = lower
            .strip_prefix(r"\\.\physicaldrive")
            .and_then(|n| n.parse().ok())
        {
            return SourceSpec::Disk(n);
        }
        let vol = lower
            .strip_prefix("volume:")
            .or_else(|| lower.strip_prefix(r"\\.\"))
            .unwrap_or(&lower);
        let vol = vol.trim_end_matches(['\\', '/']);
        let b = vol.as_bytes();
        if (b.len() == 1 || (b.len() == 2 && b[1] == b':')) && b[0].is_ascii_alphabetic() {
            return SourceSpec::Volume(b[0].to_ascii_uppercase() as char);
        }
        SourceSpec::Image(t.into())
    }

    /// The physical drive this source reads from, when known.
    pub fn disk_number(&self) -> Option<u32> {
        match self {
            SourceSpec::Disk(n) => Some(*n),
            SourceSpec::Volume(c) => list_volumes()
                .into_iter()
                .find(|v| v.letter.starts_with(*c))
                .and_then(|v| v.disk_number),
            SourceSpec::Image(_) => None,
        }
    }
}

/// Opens any source read-only.
pub fn open_source(spec: &SourceSpec) -> Result<Box<dyn BlockSource>> {
    match spec {
        SourceSpec::Image(p) => Ok(Box::new(ImageFile::open(p)?)),
        #[cfg(windows)]
        SourceSpec::Disk(n) => win::open_raw(&format!(r"\\.\PhysicalDrive{n}")),
        #[cfg(windows)]
        SourceSpec::Volume(c) => win::open_raw(&format!(r"\\.\{c}:")),
        #[cfg(not(windows))]
        _ => Err(er_core::Error::Parse(
            "raw device access is only available on Windows".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_source_specs() {
        assert_eq!(SourceSpec::parse("disk:2"), SourceSpec::Disk(2));
        assert_eq!(
            SourceSpec::parse(r"\\.\PhysicalDrive11"),
            SourceSpec::Disk(11)
        );
        assert_eq!(SourceSpec::parse("volume:e"), SourceSpec::Volume('E'));
        assert_eq!(SourceSpec::parse(r"\\.\F:"), SourceSpec::Volume('F'));
        assert_eq!(SourceSpec::parse("g:"), SourceSpec::Volume('G'));
        assert_eq!(SourceSpec::parse(r"D:\"), SourceSpec::Volume('D'));
        assert_eq!(
            SourceSpec::parse(r"D:\images\usb.img"),
            SourceSpec::Image(r"D:\images\usb.img".into())
        );
    }

    /// A health log page laid out as the NVMe specification says.
    #[test]
    fn decodes_the_nvme_health_log() {
        let mut p = [0u8; 512];
        p[0] = 0b0100; // reliability degraded
        p[1..3].copy_from_slice(&311u16.to_le_bytes()); // 311 K = 38 °C
        p[3] = 97;
        p[4] = 10;
        p[5] = 4;
        p[32..40].copy_from_slice(&2_000u64.to_le_bytes());
        p[48..56].copy_from_slice(&1_000u64.to_le_bytes());
        p[112..120].copy_from_slice(&850u64.to_le_bytes());
        p[128..136].copy_from_slice(&1_234u64.to_le_bytes());
        p[144..152].copy_from_slice(&41u64.to_le_bytes());
        p[160..168].copy_from_slice(&3u64.to_le_bytes());
        p[176..184].copy_from_slice(&12u64.to_le_bytes());
        let h = NvmeHealth::decode(&p).unwrap();
        assert_eq!(h.temperature_c, 38);
        assert_eq!(
            (h.available_spare, h.spare_threshold, h.percentage_used),
            (97, 10, 4)
        );
        assert_eq!(h.data_read_bytes, 1_024_000_000);
        assert_eq!(h.data_written_bytes, 512_000_000);
        assert_eq!(
            (h.power_cycles, h.power_on_hours, h.unsafe_shutdowns),
            (850, 1_234, 41)
        );
        assert_eq!((h.media_errors, h.error_log_entries), (3, 12));
        assert!(h.failing());

        p[0] = 0b0010; // temperature only
        assert!(!NvmeHealth::decode(&p).unwrap().failing());
        assert_eq!(NvmeHealth::decode(&[0u8; 512]), None);
        assert_eq!(NvmeHealth::decode(&[1u8; 100]), None);
    }

    #[test]
    fn capabilities_are_reported() {
        let c = capabilities();
        assert!(!c.arch.is_empty());
        #[cfg(windows)]
        assert!(c.build.is_some(), "{c:?}");
    }

    /// Enumeration must work without administrator rights.
    #[cfg(windows)]
    #[test]
    fn enumerates_real_devices_and_volumes() {
        let devs = list_devices();
        assert!(!devs.is_empty(), "no physical drives found");
        assert!(devs.iter().all(|d| d.size > 0 && d.sector_size >= 512));
        let vols = list_volumes();
        let sys = vols.iter().find(|v| v.is_system).expect("system volume");
        assert!(sys.total_bytes.unwrap_or(0) > 0);
        assert!(devs.iter().any(|d| d.contains_system));
        let tmp = std::env::temp_dir();
        assert!(!disks_of_path(&tmp).is_empty());
    }
}
