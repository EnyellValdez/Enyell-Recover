//! Windows implementation (Win32 + storage IOCTLs). Output structures are decoded from raw
//! byte buffers at the documented offsets, independently of binding struct layouts.

use crate::aligned::{AlignedSource, SectorIo};
use crate::{Capabilities, DeviceInfo, Support, VolumeInfo, TESTED_BUILDS};
use er_core::{BlockSource, Error, Result, SourceKind};
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::Path;

const IOCTL_DISK_GET_DRIVE_GEOMETRY_EX: u32 = 0x0007_00A0;
const IOCTL_DISK_GET_LENGTH_INFO: u32 = 0x0007_405C;
const IOCTL_STORAGE_QUERY_PROPERTY: u32 = 0x002D_1400;
const IOCTL_STORAGE_PREDICT_FAILURE: u32 = 0x002D_1100;
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;

const FILE_SHARE_READ: u32 = 1;
const FILE_SHARE_WRITE: u32 = 2;

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(Some(0))
        .collect()
}

/// Opens a device for IOCTL queries only (no read/write access → no admin needed).
fn open_query(path: &str) -> Option<File> {
    OpenOptions::new()
        .access_mode(0)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(path)
        .ok()
}

fn ioctl(f: &File, code: u32, input: &[u8], out_len: usize) -> Option<Vec<u8>> {
    let mut out = vec![0u8; out_len];
    let mut ret = 0u32;
    // SAFETY: buffers are valid for the given sizes; handle is open.
    let ok = unsafe {
        windows_sys::Win32::System::IO::DeviceIoControl(
            f.as_raw_handle() as _,
            code,
            if input.is_empty() {
                std::ptr::null()
            } else {
                input.as_ptr() as *const c_void
            },
            input.len() as u32,
            out.as_mut_ptr() as *mut c_void,
            out.len() as u32,
            &mut ret,
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then(|| {
        out.truncate(ret as usize);
        out
    })
}

fn rd_u32(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o + 4)
        .map(|s| u32::from_le_bytes(s.try_into().unwrap()))
}
fn rd_i64(b: &[u8], o: usize) -> Option<i64> {
    b.get(o..o + 8)
        .map(|s| i64::from_le_bytes(s.try_into().unwrap()))
}

fn c_string(b: &[u8], off: u32) -> Option<String> {
    if off == 0 || off as usize >= b.len() {
        return None;
    }
    let s = &b[off as usize..];
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    let t = String::from_utf8_lossy(&s[..end]).trim().to_string();
    (!t.is_empty()).then_some(t)
}

fn bus_name(b: u32) -> &'static str {
    match b {
        1 => "SCSI",
        2 => "ATAPI",
        3 => "ATA",
        4 => "IEEE 1394",
        6 => "Fibre Channel",
        7 => "USB",
        8 => "RAID",
        9 => "iSCSI",
        10 => "SAS",
        11 => "SATA",
        12 => "SD",
        13 => "MMC",
        14 => "Virtual",
        15 => "Virtual (file-backed)",
        16 => "Storage Spaces",
        17 => "NVMe",
        18 => "SCM",
        19 => "UFS",
        _ => "Unknown",
    }
}

fn query_property(f: &File, property_id: u32, out_len: usize) -> Option<Vec<u8>> {
    let mut q = [0u8; 12];
    q[0..4].copy_from_slice(&property_id.to_le_bytes()); // PropertyId
                                                         // QueryType = PropertyStandardQuery (0)
    ioctl(f, IOCTL_STORAGE_QUERY_PROPERTY, &q, out_len)
}

/// NVMe SMART / health log (page 02h) through `IOCTL_STORAGE_QUERY_PROPERTY` with
/// `StorageDeviceProtocolSpecificProperty`: a query, it sends nothing that changes the drive.
/// Some drivers answer it on a query-only handle; others need read access (administrator).
fn nvme_health(path: &str, query: &File) -> Option<crate::NvmeHealth> {
    const STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY: u32 = 50;
    const PROTOCOL_TYPE_NVME: u32 = 3;
    const NVME_DATA_TYPE_LOG_PAGE: u32 = 2;
    const NVME_LOG_PAGE_HEALTH_INFO: u32 = 2;
    const SPECIFIC_DATA_LEN: usize = 40; // STORAGE_PROTOCOL_SPECIFIC_DATA
    const LOG_LEN: usize = 512;

    // STORAGE_PROPERTY_QUERY { PropertyId, QueryType, AdditionalParameters: STORAGE_PROTOCOL_SPECIFIC_DATA }
    let mut q = vec![0u8; 8 + SPECIFIC_DATA_LEN + LOG_LEN];
    let mut put = |o: usize, v: u32| q[o..o + 4].copy_from_slice(&v.to_le_bytes());
    put(0, STORAGE_DEVICE_PROTOCOL_SPECIFIC_PROPERTY);
    put(4, 0); // PropertyStandardQuery
    put(8, PROTOCOL_TYPE_NVME);
    put(12, NVME_DATA_TYPE_LOG_PAGE);
    put(16, NVME_LOG_PAGE_HEALTH_INFO);
    put(24, SPECIFIC_DATA_LEN as u32); // ProtocolDataOffset
    put(28, LOG_LEN as u32); // ProtocolDataLength

    let ask = |f: &File| -> Option<crate::NvmeHealth> {
        // STORAGE_PROTOCOL_DATA_DESCRIPTOR { Version, Size, ProtocolSpecificData }
        let d = ioctl(f, IOCTL_STORAGE_QUERY_PROPERTY, &q, q.len())?;
        let off = rd_u32(&d, 8 + 16)? as usize;
        let len = rd_u32(&d, 8 + 20)? as usize;
        let start = 8 + off;
        crate::NvmeHealth::decode(d.get(start..start + len.min(LOG_LEN))?)
    };
    ask(query).or_else(|| {
        const GENERIC_READ: u32 = 0x8000_0000;
        let f = OpenOptions::new()
            .access_mode(GENERIC_READ)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(path)
            .ok()?;
        ask(&f)
    })
}

/// Windows reports some serial numbers (NVMe EUI-64) with a trailing period.
fn clean_serial(s: String) -> Option<String> {
    let t = s.trim().trim_end_matches('.').trim().to_string();
    (!t.is_empty()).then_some(t)
}

pub fn list_devices() -> Vec<DeviceInfo> {
    let volumes = list_volumes();
    let mut out = vec![];
    for i in 0..64u32 {
        let path = format!(r"\\.\PhysicalDrive{i}");
        let Some(f) = open_query(&path) else { continue };
        let Some(geo) = ioctl(&f, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], 256) else {
            continue;
        };
        let sector_size = rd_u32(&geo, 20).unwrap_or(512).max(512);
        let size = rd_i64(&geo, 24).unwrap_or(0).max(0) as u64;
        let (mut vendor, mut model, mut serial, mut revision) = (None, None, None, None);
        let (mut bus, mut removable) = ("Unknown".to_string(), false);
        if let Some(d) = query_property(&f, 0, 1024) {
            removable = d.get(10).copied().unwrap_or(0) != 0;
            vendor = rd_u32(&d, 12).and_then(|o| c_string(&d, o));
            model = rd_u32(&d, 16).and_then(|o| c_string(&d, o));
            revision = rd_u32(&d, 20).and_then(|o| c_string(&d, o));
            serial = rd_u32(&d, 24)
                .and_then(|o| c_string(&d, o))
                .and_then(clean_serial);
            bus = bus_name(rd_u32(&d, 28).unwrap_or(0)).to_string();
        }
        let ssd = query_property(&f, 7, 12).and_then(|d| d.get(8).map(|&s| s == 0));
        let trim = query_property(&f, 8, 12).and_then(|d| d.get(8).map(|&t| t != 0));
        let failure_predicted = ioctl(&f, IOCTL_STORAGE_PREDICT_FAILURE, &[], 516)
            .and_then(|d| rd_u32(&d, 0))
            .map(|v| v != 0);
        let health = (bus == "NVMe").then(|| nvme_health(&path, &f)).flatten();
        let failure_predicted = failure_predicted.or(health.as_ref().map(|h| h.failing()));
        let vols: Vec<VolumeInfo> = volumes
            .iter()
            .filter(|v| v.disk_number == Some(i))
            .cloned()
            .collect();
        out.push(DeviceInfo {
            index: i,
            path,
            size,
            sector_size,
            vendor,
            model,
            serial,
            revision,
            bus,
            removable,
            ssd,
            trim,
            failure_predicted,
            health,
            contains_system: vols.iter().any(|v| v.is_system),
            volumes: vols,
        });
    }
    out
}

fn volume_extent(letter: char) -> Option<(u32, u64)> {
    let f = open_query(&format!(r"\\.\{letter}:"))?;
    let d = ioctl(&f, IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS, &[], 256)?;
    if rd_u32(&d, 0)? == 0 {
        return None;
    }
    Some((rd_u32(&d, 8)?, rd_i64(&d, 16)?.max(0) as u64))
}

fn system_letter() -> Option<char> {
    std::env::var("SystemDrive")
        .ok()
        .and_then(|s| s.chars().next())
        .map(|c| c.to_ascii_uppercase())
}

pub fn list_volumes() -> Vec<VolumeInfo> {
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDriveStringsW, GetVolumeInformationW,
    };
    let mut buf = vec![0u16; 512];
    // SAFETY: buffer length passed matches allocation.
    let n = unsafe { GetLogicalDriveStringsW(buf.len() as u32, buf.as_mut_ptr()) } as usize;
    let sys = system_letter();
    let mut out = vec![];
    for root in buf[..n.min(buf.len())]
        .split(|&c| c == 0)
        .filter(|s| !s.is_empty())
    {
        let root_s = String::from_utf16_lossy(root);
        let letter = root_s.chars().next().unwrap_or('?').to_ascii_uppercase();
        let root_w = wide(&root_s);
        // SAFETY: NUL-terminated wide strings / valid out pointers below.
        let dtype = unsafe { GetDriveTypeW(root_w.as_ptr()) };
        let drive_type = match dtype {
            2 => "removable",
            3 => "fixed",
            4 => "network",
            5 => "cdrom",
            6 => "ramdisk",
            _ => "unknown",
        }
        .to_string();
        let mut label = vec![0u16; 261];
        let mut fsname = vec![0u16; 261];
        let (mut serial, mut maxc, mut flags) = (0u32, 0u32, 0u32);
        let info_ok = unsafe {
            GetVolumeInformationW(
                root_w.as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                &mut serial,
                &mut maxc,
                &mut flags,
                fsname.as_mut_ptr(),
                fsname.len() as u32,
            )
        } != 0;
        let z = |v: &[u16]| {
            let e = v.iter().position(|&c| c == 0).unwrap_or(v.len());
            let s = String::from_utf16_lossy(&v[..e]);
            (!s.is_empty()).then_some(s)
        };
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        let space_ok =
            unsafe { GetDiskFreeSpaceExW(root_w.as_ptr(), &mut avail, &mut total, &mut free) } != 0;
        let extent = if dtype == 4 {
            None
        } else {
            volume_extent(letter)
        };
        out.push(VolumeInfo {
            letter: format!("{letter}:"),
            label: if info_ok { z(&label) } else { None },
            filesystem: if info_ok { z(&fsname) } else { None },
            total_bytes: space_ok.then_some(total),
            free_bytes: space_ok.then_some(free),
            drive_type,
            disk_number: extent.map(|e| e.0),
            offset_on_disk: extent.map(|e| e.1),
            is_system: Some(letter) == sys,
        });
    }
    out
}

pub fn disks_of_path(path: &Path) -> Vec<u32> {
    let Ok(vol) = er_core::output::volume_id(path) else {
        return vec![];
    };
    let mut c = vol.chars();
    match (c.next(), c.next()) {
        (Some(l), Some(':')) => volume_extent(l.to_ascii_uppercase())
            .map(|e| vec![e.0])
            .unwrap_or_default(),
        _ => vec![],
    }
}

pub fn is_elevated() -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Security::GetTokenInformation;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_ELEVATION: i32 = 20;
    let mut token = std::ptr::null_mut();
    // SAFETY: standard token query sequence; handle closed afterwards.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = 0u32;
        let mut ret = 0u32;
        let ok = GetTokenInformation(
            token,
            TOKEN_ELEVATION,
            &mut elevation as *mut u32 as *mut c_void,
            4,
            &mut ret,
        );
        CloseHandle(token);
        ok != 0 && elevation != 0
    }
}

fn reg_string(name: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};
    let key = wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let val = wide(name);
    let mut buf = vec![0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: valid key/value strings and output buffer.
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut len,
        )
    };
    if r != 0 {
        return None;
    }
    let e = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..e]))
}

pub fn capabilities() -> Capabilities {
    let build: Option<u32> = reg_string("CurrentBuildNumber").and_then(|b| b.parse().ok());
    let display_version = reg_string("DisplayVersion");
    let os = match build {
        Some(b) if b >= 22000 => "Windows 11".to_string(),
        Some(b) if b >= 10240 => "Windows 10".to_string(),
        Some(_) => "Windows (older than 10)".to_string(),
        None => "Windows (unknown build)".to_string(),
    };
    let support = match build {
        Some(b) if TESTED_BUILDS.contains(&b) => Support::Tested,
        Some(b) if b >= 10240 => Support::Compatible,
        _ => Support::Unverified,
    };
    let elevated = is_elevated();
    let mut notes = vec![];
    if !elevated {
        notes.push("Not running as administrator: drives can be listed, but reading a drive or volume directly requires elevation. Disk images work without it.".into());
    }
    if matches!(support, Support::Compatible) {
        notes.push("This Windows build is supported but has not been validated by the ENYELL RECOVER test lab yet.".into());
    }
    if std::env::consts::ARCH == "aarch64" {
        notes.push("ARM64 build: storage drivers on ARM devices are less tested.".into());
    }
    Capabilities {
        os,
        build,
        display_version,
        arch: std::env::consts::ARCH,
        elevated,
        support,
        raw_device_access: elevated,
        notes,
    }
}

struct WinDisk(File);

impl SectorIo for WinDisk {
    fn read_sectors(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.seek_read(buf, offset)
    }
}

pub fn open_raw(path: &str) -> Result<Box<dyn BlockSource>> {
    let f = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .open(path)
        .map_err(|e| {
            if e.raw_os_error() == Some(5) {
                Error::Parse(format!("access to {path} denied: run ENYELL RECOVER as administrator to read drives directly"))
            } else {
                Error::Io(e)
            }
        })?;
    let len = ioctl(&f, IOCTL_DISK_GET_LENGTH_INFO, &[], 8)
        .and_then(|d| rd_i64(&d, 0))
        .ok_or_else(|| Error::Parse(format!("cannot read the size of {path}")))?
        as u64;
    let sector = ioctl(&f, IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, &[], 256)
        .and_then(|g| rd_u32(&g, 20))
        .filter(|s| s.is_power_of_two() && *s >= 512)
        .unwrap_or(512);
    Ok(Box::new(AlignedSource::new(
        WinDisk(f),
        len,
        sector,
        SourceKind::PhysicalDevice,
        path.to_string(),
    )))
}
