//! Real scenario lab: disks formatted by Windows (see `lab/create-lab.ps1`).
//! Every deleted file listed in the manifest must be found and recovered byte-for-byte.
//! Skipped (with a message) when the lab images have not been generated.

use er_core::output::SafeOutputDir;
use er_core::{Control, ImageFile, SliceSource};
use er_fs::{recover_entry, scan_volume, FsEntry};
use std::path::PathBuf;

#[derive(serde::Deserialize)]
struct Item {
    path: String,
    #[allow(dead_code)]
    size: u64,
    sha256: String,
    deleted: bool,
}

fn lab_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../lab/images")
}

fn manifest(name: &str) -> Option<Vec<Item>> {
    let p = lab_dir().join(format!("{name}.manifest.json"));
    let s = std::fs::read_to_string(p).ok()?;
    let s = s.trim_start_matches('\u{feff}');
    // ConvertTo-Json emits a bare object for single-item arrays.
    let v: serde_json::Value = serde_json::from_str(s).ok()?;
    let arr = if v.is_array() {
        v
    } else {
        serde_json::Value::Array(vec![v])
    };
    serde_json::from_value(arr).ok()
}

fn normalize(e: &FsEntry) -> String {
    match &e.original_path {
        Some(o) => {
            let o = o.replace('\\', "/");
            let o = if o.len() > 1 && o.as_bytes()[1] == b':' {
                o[2..].to_string()
            } else {
                o
            };
            o.to_lowercase()
        }
        None => e.path.to_lowercase(),
    }
}

/// Paths are equal, except that a component found as `_xyz` matches `?xyz`: FAT overwrites
/// the first byte of a deleted short name (a name with no long-name entries), so that letter
/// is lost on every real FAT volume. The content is still checked byte for byte.
fn same_path(found: &str, want: &str) -> bool {
    let (f, w): (Vec<&str>, Vec<&str>) = (found.split('/').collect(), want.split('/').collect());
    f.len() == w.len()
        && f.iter().zip(&w).all(|(a, b)| {
            a == b
                || (a.starts_with('_')
                    && a.len() == b.len()
                    && b.is_char_boundary(1)
                    && a[1..] == b[1..])
        })
}

fn run(name: &str, expected_fs: &str) {
    let img_path = lab_dir().join(format!("{name}.vhd"));
    let (Ok(img), Some(items)) = (ImageFile::open(&img_path), manifest(name)) else {
        eprintln!(
            "SKIPPED: lab image {name} not generated (run lab/create-lab.ps1 as administrator)"
        );
        return;
    };
    let layout = er_partition::analyze(&img).unwrap();
    let p = &layout.partitions[0];
    let vol = SliceSource::new(&img, p.offset, p.length);
    let scan = scan_volume(&vol, &Control::new(), |_, _| {}).unwrap();
    assert_eq!(scan.filesystem, expected_fs);

    let dir = tempfile::tempdir().unwrap();
    let out = SafeOutputDir::prepare(dir.path()).unwrap();
    let (mut found, mut exact, mut total) = (0, 0, 0);
    let mut report = vec![];
    for it in items.iter().filter(|i| i.deleted) {
        total += 1;
        let want = it.path.to_lowercase();
        let hit = scan
            .entries
            .iter()
            .filter(|e| e.deleted && !e.is_dir)
            .find(|e| same_path(&normalize(e), &want));
        let Some(e) = hit else {
            report.push(format!("  MISSING  {}", it.path));
            continue;
        };
        found += 1;
        // Recover from the entry as the app stores it in its history (JSON), so results of an
        // earlier run are proven to come back byte-identical too.
        let e = &serde_json::from_str::<FsEntry>(&serde_json::to_string(e).unwrap()).unwrap();
        match recover_entry(&vol, e, &out, &Control::new()) {
            Ok(r) if r.sha256 == it.sha256 => {
                exact += 1;
                report.push(format!("  OK       {} ({:?})", it.path, e.chance));
            }
            Ok(_) => report.push(format!(
                "  DIFFERS  {} ({:?}) {:?}",
                it.path, e.chance, e.notes
            )),
            Err(err) => report.push(format!("  ERROR    {}: {err}", it.path)),
        }
    }
    // Live files must not be reported as deleted.
    for it in items.iter().filter(|i| !i.deleted) {
        let want = it.path.to_lowercase();
        assert!(
            scan.entries
                .iter()
                .any(|e| !e.deleted && e.path.to_lowercase() == want),
            "live file {} not listed as live",
            it.path
        );
    }
    eprintln!("[{name}] {expected_fs}: deleted files found {found}/{total}, byte-exact {exact}/{total}\n{}", report.join("\n"));
    assert_eq!(found, total, "not all deleted files were found");
    assert_eq!(exact, total, "not all deleted files were recovered intact");
}

#[test]
fn ntfs_lab() {
    run("ntfs", "NTFS");
}

#[test]
fn fat32_lab() {
    run("fat32", "FAT32");
}

#[test]
fn exfat_lab() {
    run("exfat", "exFAT");
}

/// Carves a formatted lab image and returns (structured files recovered intact, expected,
/// total carving results).
fn carve_formatted(name: &str) -> Option<(usize, usize, usize)> {
    let img_path = lab_dir().join(format!("{name}.vhd"));
    let (Ok(img), Some(items)) = (ImageFile::open(&img_path), manifest(name)) else {
        eprintln!("SKIPPED: lab image {name} not generated");
        return None;
    };
    let carver = er_carver::Carver::new(
        er_carver::SignatureRegistry::with_builtin(),
        er_carver::CarveOptions::sector_aligned(),
    );
    let outcome = carver.scan(&img, &Control::new(), |_| {}, |_| {}).unwrap();
    let hashes: Vec<String> = outcome
        .files
        .iter()
        .map(|f| er_core::hash::sha256_range(&img, f.offset, f.length).unwrap())
        .collect();
    let carvable = ["jpg", "png", "gif", "pdf", "wav"];
    let mut report = vec![];
    let (mut ok, mut total) = (0, 0);
    for it in &items {
        let ext = it.path.rsplit('.').next().unwrap_or("").to_lowercase();
        if !carvable.contains(&ext.as_str()) {
            continue;
        }
        total += 1;
        if hashes.contains(&it.sha256) {
            ok += 1;
            report.push(format!("  OK       {}", it.path));
        } else {
            report.push(format!("  MISSING  {}", it.path));
        }
    }
    eprintln!(
        "[{name}] carving recovered {ok}/{total} structured files ({} results in total)\n{}",
        outcome.files.len(),
        report.join("\n")
    );
    Some((ok, total, outcome.files.len()))
}

/// Formatted drive: FAT32 full of files, quick-formatted to NTFS while TRIM is on (the
/// Windows default). Windows trims the whole volume and the virtual disk zeroes it, exactly
/// like an SSD: the old files are physically gone, and the only correct result is to report
/// nothing at all.
#[test]
fn formatted_drive_with_trim_lab() {
    let Some((ok, total, results)) = carve_formatted("formatted") else {
        return;
    };
    if ok == 0 && results == 0 {
        eprintln!(
            "[formatted] the old data was erased by TRIM during format; nothing was invented"
        );
        return;
    }
    // If this Windows did not trim, the data is still there and must be recovered in full.
    assert_eq!(
        ok, total,
        "data is present but not every structured file was carved"
    );
}

/// Formatted drive without TRIM (a USB stick or a hard disk). Windows zeroes a virtual disk
/// when it formats it, whatever the TRIM setting, so this scenario is composed instead: the
/// FAT32 lab volume, with its files still on disk, receives every non-zero block that a real
/// NTFS quick format wrote (taken from `formatted.vhd`, same size and layout). That is what a
/// quick format does on a disk without TRIM: new metadata over old data, nothing else erased.
///
/// Ground truth comes from the FAT32 engine (validated byte for byte above): each structured
/// file whose clusters were not touched by the new metadata must be carved back intact.
#[test]
fn formatted_drive_without_trim_lab() {
    let (Ok(mut disk), Ok(fresh), Some(items)) = (
        std::fs::read(lab_dir().join("fat32.vhd")),
        std::fs::read(lab_dir().join("formatted.vhd")),
        manifest("fat32"),
    ) else {
        eprintln!("SKIPPED: fat32 / formatted lab images not generated");
        return;
    };
    assert_eq!(
        disk.len(),
        fresh.len(),
        "lab images must have the same size"
    );

    // Ground truth: where each file lives on the old FAT32 volume.
    let truth = {
        let img = er_core::MemorySource::new(disk.clone());
        let layout = er_partition::analyze(&img).unwrap();
        let p = &layout.partitions[0];
        let vol = SliceSource::new(&img, p.offset, p.length);
        let scan = scan_volume(&vol, &Control::new(), |_, _| {}).unwrap();
        (p.offset, scan.entries)
    };
    let (part, entries) = truth;

    // Write the new file system's metadata over the old data.
    const BLOCK: usize = 4096;
    let mut written = vec![false; disk.len().div_ceil(BLOCK)];
    for (i, (old, new)) in disk.chunks_mut(BLOCK).zip(fresh.chunks(BLOCK)).enumerate() {
        if new.iter().any(|&b| b != 0) {
            old.copy_from_slice(new);
            written[i] = true;
        }
    }

    let carvable = ["jpg", "png", "gif", "pdf", "wav"];
    let mut expected = vec![];
    let mut lost = vec![];
    for it in &items {
        let ext = it.path.rsplit('.').next().unwrap_or("").to_lowercase();
        if !carvable.contains(&ext.as_str()) {
            continue;
        }
        let want = it.path.to_lowercase();
        let Some(e) = entries
            .iter()
            .find(|e| !e.is_dir && same_path(&normalize(e), &want))
        else {
            panic!("{} not found by the FAT32 engine", it.path);
        };
        let er_fs::Content::Extents { extents } = &e.content else {
            continue;
        };
        let hit = extents.iter().any(|x| {
            x.offset.is_some_and(|o| {
                let (a, b) = (part + o, part + o + x.length);
                (a as usize / BLOCK..(b as usize).div_ceil(BLOCK)).any(|i| written[i])
            })
        });
        if hit {
            lost.push(it.path.clone());
        } else {
            expected.push(it);
        }
    }

    let img = er_core::MemorySource::new(disk);
    // The old file system must really be gone: the volume now reads as the new NTFS.
    let kind = er_partition::analyze(&img).unwrap().partitions[0]
        .filesystem
        .as_ref()
        .map(|f| f.kind);
    assert_eq!(kind, Some(er_partition::FsKind::Ntfs));
    eprintln!(
        "[formatted, no TRIM] {} KiB of new metadata written over the old FAT32 volume",
        written.iter().filter(|w| **w).count() * BLOCK / 1024
    );
    let carver = er_carver::Carver::new(
        er_carver::SignatureRegistry::with_builtin(),
        er_carver::CarveOptions::sector_aligned(),
    );
    let outcome = carver.scan(&img, &Control::new(), |_| {}, |_| {}).unwrap();
    let hashes: Vec<String> = outcome
        .files
        .iter()
        .map(|f| er_core::hash::sha256_range(&img, f.offset, f.length).unwrap())
        .collect();
    let mut report = vec![];
    let mut ok = 0;
    for it in &expected {
        if hashes.contains(&it.sha256) {
            ok += 1;
            report.push(format!("  OK       {}", it.path));
        } else {
            report.push(format!("  MISSING  {}", it.path));
        }
    }
    for p in &lost {
        report.push(format!("  GONE     {p} (overwritten by the new metadata)"));
    }
    eprintln!(
        "[formatted, no TRIM] carving recovered {ok}/{} intact structured files\n{}",
        expected.len(),
        report.join("\n")
    );
    assert!(!expected.is_empty(), "scenario has no file left to recover");
    assert_eq!(
        ok,
        expected.len(),
        "not every intact file was recovered after the format"
    );
}
