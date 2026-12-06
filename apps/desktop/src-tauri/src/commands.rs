//! Tauri commands. Errors are returned as plain sentences the UI can show directly.

use crate::jobs::{category_for, Recoverable, Scan};
use crate::{plugin_dir, AppState};
use er_carver::{CarveOptions, Carver, SignatureRegistry};
use er_core::output::{same_volume, SafeOutputDir};
use er_core::{BlockSource, Control, ImageFile, SliceSource, SourceKind};
use er_device::SourceSpec;
use er_store::{FoundItem, ItemQuery};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Instant;
use tauri::{AppHandle, Emitter, State};

type Res<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn kind_name(k: SourceKind) -> &'static str {
    match k {
        SourceKind::ImageFile => "image_file",
        SourceKind::PhysicalDevice => "physical_device",
        SourceKind::Memory => "memory",
        SourceKind::Slice => "slice",
    }
}

fn open(source: &str) -> Res<(SourceSpec, Arc<dyn BlockSource>)> {
    let spec = SourceSpec::parse(source);
    let src = er_device::open_source(&spec).map_err(err)?;
    Ok((spec, Arc::from(src)))
}

// ------------------------------------------------------------------ system

#[tauri::command]
pub fn app_info() -> Value {
    json!({
        "product": er_core::PRODUCT_NAME,
        "tagline": er_core::PRODUCT_TAGLINE,
        "version": env!("CARGO_PKG_VERSION"),
        "creator": er_core::CREATOR,
        "company": er_core::COMPANY,
        "license": "Apache-2.0",
        "repository": "https://github.com/EnyellValdez/Enyell-Recover",
        "data_dir": crate::data_dir(),
        "plugin_dir": plugin_dir(),
    })
}

#[tauri::command]
pub async fn system_info() -> Value {
    tauri::async_runtime::spawn_blocking(|| {
        json!({
            "capabilities": er_device::capabilities(),
            "devices": er_device::list_devices(),
            "volumes": er_device::list_volumes(),
        })
    })
    .await
    .unwrap_or(Value::Null)
}

#[tauri::command]
pub async fn analyze_source(source: String) -> Res<Value> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_, src) = open(&source)?;
        let layout = er_partition::analyze(src.as_ref()).map_err(err)?;
        Ok(json!({ "label": src.label(), "kind": kind_name(src.kind()), "size": src.len(), "layout": layout }))
    })
    .await
    .map_err(err)?
}

/// Restarts the app with administrator rights (needed for physical drives and volumes).
#[tauri::command]
pub fn relaunch_elevated(app: AppHandle) -> Res<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let exe = std::env::current_exe().map_err(err)?;
        let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
        let verb = wide(std::ffi::OsStr::new("runas"));
        let file = wide(exe.as_os_str());
        let r = unsafe {
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
            )
        };
        if (r as isize) <= 32 {
            return Err(
                "Windows did not grant administrator rights (the prompt was declined or blocked)."
                    .into(),
            );
        }
        app.exit(0);
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Err("Only available on Windows.".into())
    }
}

// ------------------------------------------------------------------ scanning

#[derive(Deserialize)]
pub struct ScanRequest {
    pub source: String,
    /// `quick` (file-system metadata), `deep` (metadata + carving) or `carve` (signatures only).
    pub mode: String,
    /// Byte range to work on (a partition or a lost partition). Default: every partition.
    pub range: Option<(u64, u64)>,
    #[serde(default)]
    pub types: Vec<String>,
    /// Byte-level instead of sector-aligned carving.
    #[serde(default)]
    pub byte_level: bool,
}

#[derive(Serialize, Clone)]
struct ScanProgressEvent {
    session: i64,
    phase: String,
    fraction: f64,
    position: u64,
    total: u64,
    found: i64,
    bytes_per_second: f64,
    /// Positions (fractions 0..1 of the source) where files were found since the last event.
    hits: Vec<f64>,
    paused: bool,
}

#[derive(Serialize, Clone)]
struct ScanDoneEvent {
    session: i64,
    status: String,
    found: i64,
    error: Option<String>,
    unreadable: Vec<(u64, u64)>,
    warnings: Vec<String>,
}

fn registry(store: &er_store::Store) -> SignatureRegistry {
    let mut reg = SignatureRegistry::with_builtin();
    let ids: Vec<&str> = reg.iter().map(|s| s.id()).collect();
    let scan = er_carver::plugin::load_dir(&plugin_dir(), &ids);
    for p in scan.plugins {
        if store
            .plugin_enabled(&p.manifest.id)
            .ok()
            .flatten()
            .unwrap_or(true)
        {
            for s in p.signatures {
                reg.register(s);
            }
        }
    }
    reg
}

fn fs_item(session: i64, fs: &str, e: &er_fs::FsEntry) -> FoundItem {
    let path = e.original_path.clone().unwrap_or_else(|| e.path.clone());
    // A file found in the Recycle Bin is shown under its original name, not its $R name.
    let name = match &e.original_path {
        Some(o) => o.rsplit(['\\', '/']).next().unwrap_or(&e.name).to_string(),
        None => e.name.clone(),
    };
    FoundItem {
        id: 0,
        session_id: session,
        engine: fs.to_lowercase(),
        extension: name.rsplit_once('.').map(|x| x.1.to_lowercase()).unwrap_or_default(),
        category: category_for(&name).into(),
        name,
        size: e.size as i64,
        deleted: e.deleted,
        quality: serde_json::to_value(e.chance).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(),
        modified: e.modified,
        payload: json!({ "notes": e.notes, "created": e.created, "deleted_at": e.deleted_at, "hidden": e.hidden, "system": e.system }).to_string(),
        path,
    }
}

fn carved_item(session: i64, base: u64, f: &er_carver::CarvedFile) -> FoundItem {
    FoundItem {
        id: 0,
        session_id: session,
        engine: "carver".into(),
        path: format!("{}/{}", f.category.folder(), f.suggested_name()),
        name: f.suggested_name(),
        extension: f.extension.clone(),
        category: f.category.folder().into(),
        size: f.length as i64,
        deleted: true,
        quality: serde_json::to_value(f.integrity).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(),
        modified: None,
        payload: json!({ "offset": base + f.offset, "type": f.type_name, "note": f.note, "fragments": f.fragments.len() }).to_string(),
    }
}

/// Identifies a source well enough to tell, in a later run, that a letter or disk number still
/// points to the same drive: its size and a hash of its first sector (boot sector or partition
/// table, which carries the volume serial or disk GUID and does not change with normal use).
fn fingerprint(src: &dyn BlockSource) -> Value {
    let mut buf = vec![0u8; 4096];
    let head = match src.read_at(0, &mut buf) {
        Ok(n) if n >= 512 => Some(er_core::hash::sha256_bytes(&buf[..512])),
        _ => None,
    };
    json!({ "size": src.len(), "head": head })
}

/// The scan behind a session: the one running or finished in this run of the app, or, for a
/// session from the history, its source opened again after checking it is the same drive.
fn session_scan(state: &AppState, session: i64) -> Res<Arc<Scan>> {
    if let Some(s) = state.jobs.scan(session) {
        return Ok(s);
    }
    let (s, has) = {
        let st = state.store.lock().unwrap();
        let s = st
            .session(session)
            .map_err(err)?
            .ok_or("This session no longer exists.")?;
        (s, st.has_locators(session).map_err(err)?)
    };
    if !has {
        return Err("This session was made by an earlier version of ENYELL RECOVER and does not keep where its files are. Scan the source again to recover them.".into());
    }
    let opts: Value = serde_json::from_str(&s.options_json).unwrap_or_default();
    let source = opts["source"]
        .as_str()
        .ok_or("The source of this session was not recorded. Scan it again.")?
        .to_string();
    let (spec, src) = open(&source).map_err(|e| {
        format!("The source of this session ({source}) cannot be opened: {e} Connect the drive or image and try again.")
    })?;
    if fingerprint(src.as_ref()) != opts["fingerprint"] {
        return Err(format!(
            "{source} is no longer the drive this session scanned (its size or first sector changed). Scan it again before recovering."
        ));
    }
    let scan = Arc::new(Scan {
        session,
        source: src,
        source_text: source,
        disk: spec.disk_number(),
        control: Arc::new(Control::new()),
        items: Default::default(),
        running: false.into(),
        from_history: true,
    });
    state
        .jobs
        .scans
        .lock()
        .unwrap()
        .entry(session)
        .or_insert(scan.clone());
    Ok(scan)
}

/// Where to read the given items (all of the session's when `ids` is empty), in id order.
fn locate(state: &AppState, scan: &Scan, ids: &[i64]) -> Vec<(i64, Recoverable)> {
    if !scan.from_history {
        let map = scan.items.lock().unwrap();
        let mut v: Vec<_> = if ids.is_empty() {
            map.iter().map(|(k, v)| (*k, v.clone())).collect()
        } else {
            ids.iter()
                .filter_map(|id| map.get(id).map(|r| (*id, r.clone())))
                .collect()
        };
        v.sort_by_key(|x| x.0);
        return v;
    }
    let rows = state
        .store
        .lock()
        .unwrap()
        .locators(scan.session, (!ids.is_empty()).then_some(ids))
        .unwrap_or_default();
    rows.into_iter()
        .filter_map(|(id, j)| serde_json::from_str(&j).ok().map(|r| (id, r)))
        .collect()
}

fn store_items(state: &AppState, scan: &Scan, items: Vec<(FoundItem, Recoverable)>) -> i64 {
    if items.is_empty() {
        return 0;
    }
    let (rows, recs): (Vec<_>, Vec<_>) = items.into_iter().unzip();
    let mut st = state.store.lock().unwrap();
    if let Ok(ids) = st.add_items(scan.session, &rows) {
        // Kept in the store too, so the results can be recovered in a later run of the app.
        let locators: Vec<(i64, String)> = ids
            .iter()
            .zip(&recs)
            .filter_map(|(id, r)| serde_json::to_string(r).ok().map(|j| (*id, j)))
            .collect();
        if let Err(e) = st.set_locators(&locators) {
            let _ = st.log(
                Some(scan.session),
                "warning",
                &format!("results could not be saved for later recovery: {e}"),
            );
        }
        let mut map = scan.items.lock().unwrap();
        for (id, r) in ids.into_iter().zip(recs) {
            map.insert(id, r);
        }
    }
    st.session(scan.session)
        .ok()
        .flatten()
        .map(|s| s.files_found)
        .unwrap_or(0)
}

#[tauri::command]
pub fn start_scan(app: AppHandle, state: State<'_, AppState>, req: ScanRequest) -> Res<i64> {
    if !matches!(req.mode.as_str(), "quick" | "deep" | "carve") {
        return Err("Unknown scan mode.".into());
    }
    let (spec, src) = open(&req.source)?;
    let options = json!({ "range": req.range, "types": req.types, "byte_level": req.byte_level, "source": req.source, "fingerprint": fingerprint(src.as_ref()) });
    let session = {
        let st = state.store.lock().unwrap();
        let id = st
            .create_session(
                &src.label(),
                kind_name(src.kind()),
                &req.mode,
                &options.to_string(),
            )
            .map_err(err)?;
        let _ = st.log(
            Some(id),
            "info",
            &format!("{} scan started on {}", req.mode, src.label()),
        );
        id
    };
    let scan = Arc::new(Scan {
        session,
        source: src,
        source_text: req.source.clone(),
        disk: spec.disk_number(),
        control: Arc::new(Control::new()),
        items: Default::default(),
        running: true.into(),
        from_history: false,
    });
    state
        .jobs
        .scans
        .lock()
        .unwrap()
        .insert(session, scan.clone());
    let store = state.store.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let outcome = run_scan(&app, &state, &scan, &req);
        scan.running.store(false, Ordering::SeqCst);
        let (status, error, unreadable, warnings) = match outcome {
            Ok((u, w)) if scan.control.is_cancelled() => ("cancelled".to_string(), None, u, w),
            Ok((u, w)) => ("completed".to_string(), None, u, w),
            Err(e) => ("failed".to_string(), Some(e), vec![], vec![]),
        };
        let found = {
            let st = store.lock().unwrap();
            let _ = st.set_status(session, &status, error.as_deref());
            let _ = st.update_progress(
                session,
                if status == "completed" { 1.0 } else { 0.0 },
                0,
                0,
                scan.items.lock().unwrap().len() as i64,
            );
            let _ = st.log(
                Some(session),
                if error.is_some() { "error" } else { "info" },
                &format!(
                    "scan {status}{}",
                    error
                        .as_deref()
                        .map(|e| format!(": {e}"))
                        .unwrap_or_default()
                ),
            );
            for w in &warnings {
                let _ = st.log(Some(session), "warning", w);
            }
            st.session(session)
                .ok()
                .flatten()
                .map(|s| s.files_found)
                .unwrap_or(0)
        };
        let _ = app.emit(
            "scan-done",
            ScanDoneEvent {
                session,
                status,
                found,
                error,
                unreadable,
                warnings,
            },
        );
    });
    Ok(session)
}

use tauri::Manager;

type ScanResult = Result<(Vec<(u64, u64)>, Vec<String>), String>;

fn run_scan(app: &AppHandle, state: &AppState, scan: &Arc<Scan>, req: &ScanRequest) -> ScanResult {
    let src = scan.source.as_ref();
    let total = src.len();
    let mut warnings = vec![];
    let mut unreadable = vec![];
    let emit = |phase: &str, fraction: f64, position: u64, found: i64, bps: f64, hits: Vec<f64>| {
        let _ = app.emit(
            "scan-progress",
            ScanProgressEvent {
                session: scan.session,
                phase: phase.into(),
                fraction,
                position,
                total,
                found,
                bytes_per_second: bps,
                hits,
                paused: scan.control.is_paused(),
            },
        );
    };

    // Volumes to read file-system metadata from.
    let volumes: Vec<(u64, u64)> = match req.range {
        Some(r) => vec![r],
        None => match er_partition::analyze(src) {
            Ok(l) => l
                .partitions
                .iter()
                .filter(|p| p.filesystem.is_some())
                .map(|p| (p.offset, p.length))
                .collect(),
            Err(e) => {
                warnings.push(format!("partition table could not be read: {e}"));
                vec![]
            }
        },
    };

    if req.mode == "quick" || req.mode == "deep" {
        if volumes.is_empty() {
            warnings.push(
                "no NTFS, FAT or exFAT volume was found; use a deep scan or file carving".into(),
            );
        }
        for (vi, &(off, len)) in volumes.iter().enumerate() {
            let vol = SliceSource::new(src, off, len.min(total.saturating_sub(off)));
            let phase = format!("metadata:{}/{}", vi + 1, volumes.len());
            let started = Instant::now();
            let res = er_fs::scan_volume(&vol, &scan.control, |d, t| {
                let frac = d as f64 / t.max(1) as f64;
                let pos = off + (len as f64 * frac) as u64;
                emit(
                    &phase,
                    (vi as f64 + frac) / volumes.len() as f64,
                    pos,
                    0,
                    d as f64 / started.elapsed().as_secs_f64().max(1e-3),
                    vec![],
                );
            });
            match res {
                Ok(fs) => {
                    warnings.extend(
                        fs.warnings
                            .iter()
                            .map(|w| format!("{} at {off}: {w}", fs.filesystem)),
                    );
                    let items: Vec<_> = fs
                        .entries
                        .iter()
                        .filter(|e| !e.is_dir)
                        .map(|e| {
                            (
                                fs_item(scan.session, &fs.filesystem, e),
                                Recoverable::Fs {
                                    part_offset: off,
                                    part_length: len,
                                    entry: e.clone(),
                                },
                            )
                        })
                        .collect();
                    let found = store_items(state, scan, items);
                    emit(
                        &phase,
                        (vi + 1) as f64 / volumes.len() as f64,
                        off + len,
                        found,
                        0.0,
                        vec![],
                    );
                }
                Err(e) => warnings.push(format!("volume at byte {off}: {e}")),
            }
            if scan.control.is_cancelled() {
                return Ok((unreadable, warnings));
            }
        }
    }

    if req.mode == "deep" || req.mode == "carve" {
        let (base, len) = match (req.mode.as_str(), req.range) {
            ("carve", Some(r)) => r,
            _ => (0, total),
        };
        let region = SliceSource::new(src, base, len.min(total.saturating_sub(base)));
        let mut reg = registry(&state.store.lock().unwrap());
        if !req.types.is_empty() {
            reg.retain_ids(&req.types);
            if reg.is_empty() {
                return Err("None of the selected file types is available.".into());
            }
        }
        let opts = if req.byte_level {
            CarveOptions::byte_level()
        } else {
            CarveOptions::sector_aligned()
        };
        let carver = Carver::new(reg, opts);
        let pending: RefCell<Vec<er_carver::CarvedFile>> = RefCell::new(vec![]);
        let found_total = RefCell::new(0i64);
        let flush = |force: bool| {
            let mut p = pending.borrow_mut();
            if p.is_empty() || (!force && p.len() < 64) {
                return vec![];
            }
            let batch: Vec<_> = p.drain(..).collect();
            let hits = batch
                .iter()
                .map(|f| (base + f.offset) as f64 / total.max(1) as f64)
                .collect();
            let items = batch
                .into_iter()
                .map(|f| {
                    (
                        carved_item(scan.session, base, &f),
                        Recoverable::Carved {
                            base,
                            length: region.len(),
                            file: f,
                        },
                    )
                })
                .collect();
            *found_total.borrow_mut() = store_items(state, scan, items);
            hits
        };
        let mut last = Instant::now();
        let outcome = carver
            .scan(
                &region,
                &scan.control,
                |p| {
                    if last.elapsed().as_millis() >= 250 {
                        last = Instant::now();
                        let hits = flush(true);
                        let pos = base + p.position;
                        emit(
                            "carving",
                            p.fraction(),
                            pos,
                            *found_total.borrow(),
                            p.bytes_per_second,
                            hits,
                        );
                        let _ = state.store.lock().unwrap().update_progress(
                            scan.session,
                            p.fraction(),
                            pos,
                            p.position - p.start,
                            *found_total.borrow(),
                        );
                    }
                },
                |f| pending.borrow_mut().push(f.clone()),
            )
            .map_err(err)?;
        let hits = flush(true);
        emit("carving", 1.0, base + len, *found_total.borrow(), 0.0, hits);
        unreadable.extend(
            outcome
                .unreadable_ranges
                .iter()
                .map(|(o, l)| (base + o, *l)),
        );
    }
    Ok((unreadable, warnings))
}

#[tauri::command]
pub fn pause_scan(state: State<'_, AppState>, session: i64) -> Res<()> {
    let s = state
        .jobs
        .scan(session)
        .ok_or("This scan is not running.")?;
    s.control.pause();
    let _ = state
        .store
        .lock()
        .unwrap()
        .set_status(session, "paused", None);
    Ok(())
}

#[tauri::command]
pub fn resume_scan(state: State<'_, AppState>, session: i64) -> Res<()> {
    let s = state
        .jobs
        .scan(session)
        .ok_or("This scan is not running.")?;
    s.control.resume();
    let _ = state
        .store
        .lock()
        .unwrap()
        .set_status(session, "running", None);
    Ok(())
}

/// Cancels a scan (`scan:<session>`) or any task by id.
#[tauri::command]
pub fn cancel_task(state: State<'_, AppState>, id: String) -> Res<()> {
    if let Some(n) = id.strip_prefix("scan:").and_then(|n| n.parse::<i64>().ok()) {
        let s = state.jobs.scan(n).ok_or("This scan is not running.")?;
        s.control.resume();
        s.control.cancel();
        return Ok(());
    }
    match state.jobs.tasks.lock().unwrap().get(&id) {
        Some(c) => {
            c.cancel();
            Ok(())
        }
        None => Err("This task is no longer running.".into()),
    }
}

#[tauri::command]
pub fn live_scans(state: State<'_, AppState>) -> Vec<Value> {
    live_scans_of(&state)
}

/// Scans of this run of the app (sessions reopened from the history are not listed).
fn live_scans_of(state: &AppState) -> Vec<Value> {
    state
        .jobs
        .scans
        .lock()
        .unwrap()
        .values()
        .filter(|s| !s.from_history)
        .map(|s| json!({ "session": s.session, "source": s.source_text, "running": s.running.load(Ordering::SeqCst), "paused": s.control.is_paused(), "recoverable": true }))
        .collect()
}

// ------------------------------------------------------------------ results

#[tauri::command]
pub fn query_items(state: State<'_, AppState>, query: ItemQuery) -> Res<Value> {
    let st = state.store.lock().unwrap();
    let (items, total) = st.query_items(&query).map_err(err)?;
    // Results of a scan from this run are read from memory; earlier ones from the store.
    let live = state
        .jobs
        .scan(query.session_id)
        .is_some_and(|s| !s.from_history);
    let recoverable = live || st.has_locators(query.session_id).unwrap_or(false);
    Ok(json!({ "items": items, "total": total, "recoverable": recoverable, "earlier": !live }))
}

#[tauri::command]
pub fn category_counts(state: State<'_, AppState>, session: i64) -> Res<Vec<(String, i64)>> {
    state
        .store
        .lock()
        .unwrap()
        .category_counts(session)
        .map_err(err)
}

#[tauri::command]
pub async fn preview_item(
    state: State<'_, AppState>,
    session: i64,
    item: i64,
) -> Res<crate::preview::Preview> {
    let scan = session_scan(&state, session)?;
    let rec = locate(&state, &scan, &[item])
        .pop()
        .map(|x| x.1)
        .ok_or("Item not found.")?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::preview::preview(scan.source.as_ref(), &rec).map_err(err)
    })
    .await
    .map_err(err)?
}

#[derive(Serialize)]
pub struct DestinationCheck {
    ok: bool,
    error: Option<String>,
    warning: Option<String>,
    free_bytes: Option<u64>,
}

fn check_dest(source: &str, disk: Option<u32>, dest: &Path) -> DestinationCheck {
    let mut c = DestinationCheck {
        ok: true,
        error: None,
        warning: None,
        free_bytes: None,
    };
    let dest_disks = er_device::disks_of_path(dest);
    if let Some(d) = disk {
        if dest_disks.contains(&d) {
            c.ok = false;
            c.error = Some(format!(
                "This folder is on disk {d}, the disk you are recovering from. Writing there can overwrite the files you want back. Choose a folder on another drive."
            ));
            return c;
        }
        if dest_disks.is_empty() {
            c.warning = Some("The disk of this folder could not be determined. Make sure it is not the drive you are recovering from.".into());
        }
    }
    if let SourceSpec::Image(p) = SourceSpec::parse(source) {
        if let (Ok(a), Ok(b)) = (std::fs::canonicalize(&p), std::fs::canonicalize(dest)) {
            if same_volume(&a, &b).unwrap_or(false) {
                c.warning = Some("The destination is on the same drive as the image file. That is safe for an image, but never recover onto the drive the image was taken from.".into());
            }
        }
    }
    let letter = dest
        .to_string_lossy()
        .chars()
        .next()
        .map(|ch| ch.to_ascii_uppercase());
    c.free_bytes = er_device::list_volumes()
        .into_iter()
        .find(|v| Some(v.letter.chars().next().unwrap_or(' ')) == letter)
        .and_then(|v| v.free_bytes);
    c
}

#[tauri::command]
pub fn check_destination(
    state: State<'_, AppState>,
    session: Option<i64>,
    source: Option<String>,
    dest: String,
) -> DestinationCheck {
    let (src_text, disk) = match session.and_then(|s| session_scan(&state, s).ok()) {
        Some(s) => (s.source_text.clone(), s.disk),
        None => {
            let s = source.unwrap_or_default();
            let d = SourceSpec::parse(&s).disk_number();
            (s, d)
        }
    };
    check_dest(&src_text, disk, Path::new(&dest))
}

#[derive(Serialize, Clone)]
struct TaskProgress {
    task: String,
    label: String,
    done: u64,
    total: u64,
    detail: Option<String>,
}

#[derive(Serialize, Clone)]
struct TaskDone {
    task: String,
    ok: bool,
    cancelled: bool,
    result: Value,
    error: Option<String>,
}

fn task_progress(
    app: &AppHandle,
    task: &str,
    label: &str,
    done: u64,
    total: u64,
    detail: Option<String>,
) {
    let _ = app.emit(
        "task-progress",
        TaskProgress {
            task: task.into(),
            label: label.into(),
            done,
            total,
            detail,
        },
    );
}

fn task_done(
    app: &AppHandle,
    task: &str,
    ok: bool,
    cancelled: bool,
    result: Value,
    error: Option<String>,
) {
    let _ = app.emit(
        "task-done",
        TaskDone {
            task: task.into(),
            ok,
            cancelled,
            result,
            error,
        },
    );
}

/// Recovers items (all of them when `items` is empty). Returns the task id.
#[tauri::command]
pub fn recover_items(
    app: AppHandle,
    state: State<'_, AppState>,
    session: i64,
    items: Vec<i64>,
    dest: String,
) -> Res<String> {
    let scan = session_scan(&state, session)?;
    let check = check_dest(&scan.source_text, scan.disk, Path::new(&dest));
    if let Some(e) = check.error {
        return Err(e);
    }
    let out = SafeOutputDir::prepare(Path::new(&dest)).map_err(err)?;
    let selected = locate(&state, &scan, &items);
    if selected.is_empty() {
        return Err("None of the selected items can be read back from the source.".into());
    }
    let (task, control) = state.jobs.new_task("recover");
    let store = state.store.clone();
    let t = task.clone();
    {
        let st = store.lock().unwrap();
        let _ = st.set_destination(session, &out.root().display().to_string());
        let _ = st.log(
            Some(session),
            "info",
            &format!(
                "recovering {} item(s) to {}",
                selected.len(),
                out.root().display()
            ),
        );
    }
    std::thread::spawn(move || {
        let total = selected.len() as u64;
        let (mut ok, mut failed, mut bytes) = (0u64, 0u64, 0u64);
        let mut errors = vec![];
        for (i, (id, rec)) in selected.iter().enumerate() {
            if !control.checkpoint() {
                break;
            }
            let res = match rec {
                Recoverable::Fs {
                    part_offset,
                    part_length,
                    entry,
                } => {
                    let vol = SliceSource::new(scan.source.as_ref(), *part_offset, *part_length);
                    er_fs::recover_entry(&vol, entry, &out, &control)
                        .map(|r| (r.output, r.sha256, r.bytes))
                }
                Recoverable::Carved { base, length, file } => {
                    let vol = SliceSource::new(scan.source.as_ref(), *base, *length);
                    er_carver::extract(&vol, file, &out).map(|r| (r.path, r.sha256, r.bytes))
                }
            };
            match res {
                Ok((path, sha, n)) => {
                    ok += 1;
                    bytes += n;
                    let _ = store.lock().unwrap().add_recovered(
                        session,
                        Some(*id),
                        path.display().to_string().trim_start_matches(r"\\?\"),
                        &sha,
                        n,
                    );
                    task_progress(
                        &app,
                        &t,
                        "recovering",
                        i as u64 + 1,
                        total,
                        Some(
                            path.file_name()
                                .map(|f| f.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                        ),
                    );
                }
                Err(e) => {
                    failed += 1;
                    let msg = format!("item {id}: {e}");
                    let _ = store.lock().unwrap().log(Some(session), "error", &msg);
                    errors.push(msg);
                    task_progress(&app, &t, "recovering", i as u64 + 1, total, None);
                }
            }
        }
        let cancelled = control.is_cancelled();
        let root = out
            .root()
            .display()
            .to_string()
            .trim_start_matches(r"\\?\")
            .to_string();
        // Session report next to the recovered files.
        {
            let st = store.lock().unwrap();
            if let (Ok(Some(s)), Ok(rec), Ok(logs)) = (
                st.session(session),
                st.recovered(Some(session), 1_000_000),
                st.logs(Some(session), 10_000),
            ) {
                let items = st.items(session, None, 1_000_000, 0).unwrap_or_default();
                if let Ok((_, mut f)) = out.create_file(None, "enyell-recover-report.html") {
                    use std::io::Write;
                    let _ = f.write_all(
                        er_store::export::session_html(&s, &items, &rec, &logs).as_bytes(),
                    );
                }
            }
            let _ = st.log(
                Some(session),
                "info",
                &format!(
                    "recovered {ok} item(s), {failed} failed{}",
                    if cancelled { " (cancelled)" } else { "" }
                ),
            );
        }
        task_done(
            &app,
            &t,
            failed == 0 && !cancelled,
            cancelled,
            json!({ "recovered": ok, "failed": failed, "bytes": bytes, "destination": root, "errors": errors }),
            None,
        );
        app.state::<AppState>().jobs.end_task(&t);
    });
    Ok(task)
}

// ------------------------------------------------------------------ history

#[tauri::command]
pub fn sessions(state: State<'_, AppState>, limit: Option<i64>) -> Res<Vec<er_store::Session>> {
    state
        .store
        .lock()
        .unwrap()
        .sessions(limit.unwrap_or(200))
        .map_err(err)
}

#[tauri::command]
pub fn session(state: State<'_, AppState>, id: i64) -> Res<Option<er_store::Session>> {
    state.store.lock().unwrap().session(id).map_err(err)
}

#[tauri::command]
pub fn delete_session(state: State<'_, AppState>, id: i64) -> Res<()> {
    if state
        .jobs
        .scan(id)
        .is_some_and(|s| s.running.load(Ordering::SeqCst))
    {
        return Err("Stop the scan before deleting it.".into());
    }
    state.jobs.scans.lock().unwrap().remove(&id);
    state.store.lock().unwrap().delete_session(id).map_err(err)
}

#[tauri::command]
pub fn stats(state: State<'_, AppState>) -> Res<er_store::Stats> {
    state.store.lock().unwrap().stats().map_err(err)
}

#[tauri::command]
pub fn recovered_files(
    state: State<'_, AppState>,
    session: Option<i64>,
    limit: Option<i64>,
) -> Res<Vec<er_store::RecoveredFile>> {
    state
        .store
        .lock()
        .unwrap()
        .recovered(session, limit.unwrap_or(1000))
        .map_err(err)
}

#[tauri::command]
pub fn logs(
    state: State<'_, AppState>,
    session: Option<i64>,
    limit: Option<i64>,
) -> Res<Vec<er_store::LogEntry>> {
    state
        .store
        .lock()
        .unwrap()
        .logs(session, limit.unwrap_or(500))
        .map_err(err)
}

/// Writes a session report (`html`, `csv` or `json`) to `path`.
#[tauri::command]
pub fn export_session(
    state: State<'_, AppState>,
    id: i64,
    format: String,
    path: String,
) -> Res<String> {
    let st = state.store.lock().unwrap();
    let s = st.session(id).map_err(err)?.ok_or("Session not found.")?;
    let items = st.items(id, None, 10_000_000, 0).map_err(err)?;
    let rec = st.recovered(Some(id), 10_000_000).map_err(err)?;
    let logs = st.logs(Some(id), 100_000).map_err(err)?;
    let text = match format.as_str() {
        "html" => er_store::export::session_html(&s, &items, &rec, &logs),
        "csv" => er_store::export::items_csv(&items),
        "json" => serde_json::to_string_pretty(&json!({
            "product": er_core::PRODUCT_NAME, "created_by": er_core::CREATOR, "developed_by": er_core::COMPANY,
            "session": s, "items": items, "recovered": rec, "logs": logs
        }))
        .map_err(err)?,
        _ => return Err("Unknown report format.".into()),
    };
    std::fs::write(&path, text).map_err(err)?;
    Ok(path)
}

// ------------------------------------------------------------------ plugins & settings

#[tauri::command]
pub fn signatures(state: State<'_, AppState>) -> Vec<Value> {
    let reg = registry(&state.store.lock().unwrap());
    reg.iter().map(|s| json!({ "id": s.id(), "name": s.name(), "extension": s.extension(), "category": s.category() })).collect()
}

#[tauri::command]
pub fn plugins(state: State<'_, AppState>) -> Value {
    let reg = SignatureRegistry::with_builtin();
    let ids: Vec<&str> = reg.iter().map(|s| s.id()).collect();
    let scan = er_carver::plugin::load_dir(&plugin_dir(), &ids);
    let st = state.store.lock().unwrap();
    let list: Vec<Value> = scan
        .plugins
        .iter()
        .map(|p| json!({ "info": p.info(), "enabled": st.plugin_enabled(&p.manifest.id).ok().flatten().unwrap_or(true) }))
        .collect();
    let errors: Vec<Value> = scan
        .errors
        .iter()
        .map(|(p, e)| json!({ "file": p, "error": e }))
        .collect();
    json!({ "directory": plugin_dir(), "plugins": list, "errors": errors })
}

#[tauri::command]
pub fn set_plugin_enabled(state: State<'_, AppState>, id: String, enabled: bool) -> Res<()> {
    let st = state.store.lock().unwrap();
    st.set_plugin_enabled(&id, enabled).map_err(err)?;
    let _ = st.log(
        None,
        "info",
        &format!(
            "plugin {id} {}",
            if enabled { "enabled" } else { "disabled" }
        ),
    );
    Ok(())
}

#[tauri::command]
pub fn get_setting(state: State<'_, AppState>, key: String) -> Res<Option<String>> {
    state.store.lock().unwrap().setting(&key).map_err(err)
}

#[tauri::command]
pub fn set_setting(state: State<'_, AppState>, key: String, value: String) -> Res<()> {
    state
        .store
        .lock()
        .unwrap()
        .set_setting(&key, &value)
        .map_err(err)
}

// ------------------------------------------------------------------ tools

#[tauri::command]
pub fn lost_partitions(app: AppHandle, state: State<'_, AppState>, source: String) -> Res<String> {
    let (_, src) = open(&source)?;
    let (task, control) = state.jobs.new_task("lost");
    let t = task.clone();
    std::thread::spawn(move || {
        let res = er_partition::analyze(src.as_ref()).and_then(|layout| {
            er_partition::lost::scan(src.as_ref(), &layout.partitions, &control, |d, tot| {
                task_progress(&app, &t, "lost", d, tot, None)
            })
        });
        match res {
            Ok(rep) => task_done(
                &app,
                &t,
                true,
                rep.cancelled,
                serde_json::to_value(&rep).unwrap_or(Value::Null),
                None,
            ),
            Err(e) => task_done(&app, &t, false, false, Value::Null, Some(e.to_string())),
        }
        app.state::<AppState>().jobs.end_task(&t);
    });
    Ok(task)
}

#[tauri::command]
pub fn start_imaging(
    app: AppHandle,
    state: State<'_, AppState>,
    source: String,
    dest: String,
) -> Res<String> {
    let (spec, src) = open(&source)?;
    let dest = PathBuf::from(dest);
    if let (Some(disk), Some(parent)) = (spec.disk_number(), dest.parent()) {
        if er_device::disks_of_path(parent).contains(&disk) {
            return Err(format!(
                "The image cannot be saved on disk {disk}, the disk being imaged."
            ));
        }
    }
    let session = {
        let st = state.store.lock().unwrap();
        st.create_session(
            &src.label(),
            kind_name(src.kind()),
            "imaging",
            &json!({ "dest": dest }).to_string(),
        )
        .map_err(err)?
    };
    let (task, control) = state.jobs.new_task("image");
    let t = task.clone();
    let store = state.store.clone();
    std::thread::spawn(move || {
        let res =
            er_imaging::create_image(src.as_ref(), &dest, &Default::default(), &control, |p| {
                task_progress(
                    &app,
                    &t,
                    "imaging",
                    p.done,
                    p.total,
                    Some(
                        json!({ "bad_bytes": p.bad_bytes, "bps": p.bytes_per_second }).to_string(),
                    ),
                )
            });
        let st = store.lock().unwrap();
        match res {
            Ok(rep) => {
                let _ = st.set_destination(session, &rep.image.display().to_string());
                if let Some(h) = &rep.sha256 {
                    let _ = st.add_recovered(
                        session,
                        None,
                        &rep.image.display().to_string(),
                        h,
                        rep.bytes,
                    );
                }
                let _ = st.set_status(
                    session,
                    if rep.completed {
                        "completed"
                    } else {
                        "interrupted"
                    },
                    None,
                );
                task_done(
                    &app,
                    &t,
                    rep.completed,
                    rep.cancelled,
                    serde_json::to_value(&rep).unwrap_or(Value::Null),
                    None,
                );
            }
            Err(e) => {
                let _ = st.set_status(session, "failed", Some(&e.to_string()));
                task_done(&app, &t, false, false, Value::Null, Some(e.to_string()));
            }
        }
        drop(st);
        app.state::<AppState>().jobs.end_task(&t);
    });
    Ok(task)
}

#[tauri::command]
pub fn verify_image(app: AppHandle, state: State<'_, AppState>, path: String) -> Res<String> {
    let (task, control) = state.jobs.new_task("verify");
    let t = task.clone();
    std::thread::spawn(move || {
        let p = PathBuf::from(&path);
        let total = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        match er_imaging::verify_image(&p, &control, |d| {
            task_progress(&app, &t, "verify", d, total, None)
        }) {
            Ok((ok, sha)) => task_done(
                &app,
                &t,
                ok,
                control.is_cancelled(),
                json!({ "matches": ok, "sha256": sha }),
                None,
            ),
            Err(e) => task_done(&app, &t, false, false, Value::Null, Some(e.to_string())),
        }
        app.state::<AppState>().jobs.end_task(&t);
    });
    Ok(task)
}

#[tauri::command]
pub fn hash_file(app: AppHandle, state: State<'_, AppState>, path: String) -> Res<String> {
    let (task, control) = state.jobs.new_task("hash");
    let t = task.clone();
    std::thread::spawn(move || {
        let res = ImageFile::open(&path).and_then(|f| {
            let total = f.len();
            er_core::hash::sha256_range_controlled(&f, 0, total, &control, |d| {
                task_progress(&app, &t, "hash", d, total, None)
            })
            .map(|h| (h, total))
        });
        match res {
            Ok((h, n)) => task_done(
                &app,
                &t,
                true,
                false,
                json!({ "path": path, "sha256": h, "bytes": n }),
                None,
            ),
            Err(e) => task_done(
                &app,
                &t,
                false,
                control.is_cancelled(),
                Value::Null,
                Some(e.to_string()),
            ),
        }
        app.state::<AppState>().jobs.end_task(&t);
    });
    Ok(task)
}

/// Groups identical files (same size, then same SHA-256) under `folder`.
#[tauri::command]
pub fn find_duplicates(app: AppHandle, state: State<'_, AppState>, folder: String) -> Res<String> {
    let (task, control) = state.jobs.new_task("dups");
    let t = task.clone();
    std::thread::spawn(move || {
        let mut files: Vec<(PathBuf, u64)> = vec![];
        let mut stack = vec![PathBuf::from(&folder)];
        while let Some(dir) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in rd.flatten() {
                let Ok(md) = e.metadata() else { continue };
                if md.is_dir() {
                    stack.push(e.path());
                } else if md.is_file() && md.len() > 0 {
                    files.push((e.path(), md.len()));
                }
            }
        }
        let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        for (p, n) in files.iter() {
            by_size.entry(*n).or_default().push(p.clone());
        }
        let candidates: Vec<_> = by_size.into_iter().filter(|(_, v)| v.len() > 1).collect();
        let total: u64 = candidates.iter().map(|(_, v)| v.len() as u64).sum();
        let mut done = 0;
        let mut groups: HashMap<String, (u64, Vec<String>)> = HashMap::new();
        'outer: for (size, paths) in candidates {
            for p in paths {
                if control.is_cancelled() {
                    break 'outer;
                }
                if let Ok(h) = er_core::hash::sha256_file(&p) {
                    groups
                        .entry(h)
                        .or_insert((size, vec![]))
                        .1
                        .push(p.display().to_string());
                }
                done += 1;
                task_progress(&app, &t, "dups", done, total, None);
            }
        }
        let mut list: Vec<Value> = groups
            .into_iter()
            .filter(|(_, (_, v))| v.len() > 1)
            .map(|(h, (size, v))| json!({ "sha256": h, "size": size, "files": v }))
            .collect();
        list.sort_by_key(|g| {
            std::cmp::Reverse(
                g["size"].as_u64().unwrap_or(0)
                    * (g["files"].as_array().map(|a| a.len()).unwrap_or(1) as u64 - 1),
            )
        });
        task_done(
            &app,
            &t,
            true,
            control.is_cancelled(),
            json!({ "files_scanned": files.len(), "groups": list }),
            None,
        );
        app.state::<AppState>().jobs.end_task(&t);
    });
    Ok(task)
}

/// What a file really is (by content) versus what its extension claims, plus timestamps.
#[tauri::command]
pub async fn analyze_file(state: State<'_, AppState>, path: String) -> Res<Value> {
    let reg = registry(&state.store.lock().unwrap());
    tauri::async_runtime::spawn_blocking(move || {
        let md = std::fs::metadata(&path).map_err(err)?;
        let f = ImageFile::open(&path).map_err(err)?;
        let mut detected = None;
        let mut head = [0u8; 64];
        let n = f.read_at(0, &mut head).map_err(err)?;
        for s in reg.iter() {
            let hit = s.magics().iter().any(|m| m.offset + m.bytes.len() <= n && &head[m.offset..m.offset + m.bytes.len()] == m.bytes);
            if hit {
                if let Ok(Some(meas)) = s.measure(&f, 0) {
                    detected = Some(json!({
                        "signature": s.id(), "type": s.name(),
                        "extension": meas.extension.unwrap_or(s.extension()),
                        "integrity": meas.integrity, "length": meas.length, "note": meas.note,
                        "trailing_bytes": f.len().saturating_sub(meas.length),
                    }));
                    break;
                }
            }
        }
        let ext = Path::new(&path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        let mismatch = detected.as_ref().map(|d| {
            let de = d["extension"].as_str().unwrap_or("");
            let same = de == ext || matches!((de, ext.as_str()), ("jpg", "jpeg") | ("tif", "tiff") | ("mkv", "webm") | ("webm", "mkv") | ("zip", "jar"));
            !same
        });
        let unix = |t: std::io::Result<std::time::SystemTime>| t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs());
        Ok(json!({
            "path": path, "size": md.len(), "extension": ext,
            "created": unix(md.created()), "modified": unix(md.modified()), "accessed": unix(md.accessed()),
            "readonly": md.permissions().readonly(),
            "detected": detected, "extension_mismatch": mismatch,
        }))
    })
    .await
    .map_err(err)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use er_fs::{Chance, Content, Extent, FsEntry};
    use er_store::Store;
    use std::sync::Mutex;

    const AT: u64 = 8192;
    const LEN: usize = 5000;

    fn content() -> Vec<u8> {
        (0..LEN).map(|i| (i * 7 % 251) as u8).collect()
    }

    /// A small "drive" with a deleted file whose data sits at a known place.
    fn image(dir: &Path) -> PathBuf {
        let mut img = vec![0u8; 64 * 1024];
        img[..4].copy_from_slice(b"BOOT");
        img[AT as usize..AT as usize + LEN].copy_from_slice(&content());
        let p = dir.join("drive.img");
        std::fs::write(&p, img).unwrap();
        p
    }

    fn entry() -> FsEntry {
        FsEntry {
            id: 42,
            name: "nota.bin".into(),
            path: "/docs/nota.bin".into(),
            is_dir: false,
            deleted: true,
            size: LEN as u64,
            created: None,
            modified: None,
            accessed: None,
            hidden: false,
            system: false,
            chance: Chance::Good,
            content: Content::Extents {
                extents: vec![Extent {
                    offset: Some(AT),
                    length: LEN as u64,
                }],
            },
            original_path: None,
            deleted_at: None,
            notes: vec![],
        }
    }

    fn state(store: Arc<Mutex<Store>>) -> AppState {
        AppState {
            store,
            jobs: Default::default(),
        }
    }

    /// Runs a "scan" of the image in one app run and returns the session id.
    fn scan_in_first_run(store: &Arc<Mutex<Store>>, source: &str) -> i64 {
        let st1 = state(store.clone());
        let (spec, src) = open(source).unwrap();
        let opts = json!({ "source": source, "fingerprint": fingerprint(src.as_ref()) });
        let session = store
            .lock()
            .unwrap()
            .create_session("drive.img", "image", "quick", &opts.to_string())
            .unwrap();
        let scan = Scan {
            session,
            source: src,
            source_text: source.into(),
            disk: spec.disk_number(),
            control: Arc::new(Control::new()),
            items: Default::default(),
            running: false.into(),
            from_history: false,
        };
        let e = entry();
        let rec = Recoverable::Fs {
            part_offset: 0,
            part_length: 64 * 1024,
            entry: e.clone(),
        };
        assert_eq!(
            store_items(&st1, &scan, vec![(fs_item(session, "NTFS", &e), rec)]),
            1
        );
        session
    }

    #[test]
    fn results_from_an_earlier_run_are_recovered_byte_identical() {
        let dir = tempfile::tempdir().unwrap();
        let img = image(dir.path());
        let source = img.display().to_string();
        let store = Arc::new(Mutex::new(Store::in_memory().unwrap()));
        let session = scan_in_first_run(&store, &source);

        // The app is closed and opened again: nothing of the scan is left in memory.
        let st2 = state(store.clone());
        let scan = session_scan(&st2, session).unwrap();
        assert!(scan.from_history);
        let found = locate(&st2, &scan, &[]);
        assert_eq!(found.len(), 1);
        let Recoverable::Fs {
            part_offset,
            part_length,
            entry,
        } = &found[0].1
        else {
            panic!("expected a file-system item")
        };
        let out = SafeOutputDir::prepare(dir.path().join("out")).unwrap();
        let vol = SliceSource::new(scan.source.as_ref(), *part_offset, *part_length);
        let r = er_fs::recover_entry(&vol, entry, &out, &Control::new()).unwrap();
        assert_eq!(std::fs::read(&r.output).unwrap(), content());
        // A reopened session is not listed as a running scan.
        assert!(live_scans_of(&st2).is_empty());
    }

    #[test]
    fn a_different_drive_under_the_same_name_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let img = image(dir.path());
        let source = img.display().to_string();
        let store = Arc::new(Mutex::new(Store::in_memory().unwrap()));
        let session = scan_in_first_run(&store, &source);
        // Another drive now answers to the same name: its first sector differs.
        let mut bytes = std::fs::read(&img).unwrap();
        bytes[..4].copy_from_slice(b"OTHR");
        std::fs::write(&img, bytes).unwrap();
        let err = session_scan(&state(store.clone()), session).err().unwrap();
        assert!(err.contains("no longer the drive"), "{err}");
    }

    #[test]
    fn sessions_without_locators_ask_for_a_new_scan() {
        let store = Arc::new(Mutex::new(Store::in_memory().unwrap()));
        let session = {
            let mut s = store.lock().unwrap();
            let id = s.create_session("D:", "volume", "quick", "{}").unwrap();
            s.add_items(id, &[fs_item(id, "NTFS", &entry())]).unwrap();
            id
        };
        let err = session_scan(&state(store), session).err().unwrap();
        assert!(err.contains("earlier version"), "{err}");
    }
}
