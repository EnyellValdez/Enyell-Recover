//! ENYELL RECOVER 2026 — desktop back-end (Tauri 2).
//! Created by Enyell Valdez · Developed by ENYELL STUDIOS · Apache-2.0
//!
//! Every command is a thin layer over the engine crates. Long operations run on worker
//! threads and report through events; the UI never blocks and every operation can be
//! cancelled (scans can also be paused).

mod commands;
mod jobs;
mod preview;

use er_store::Store;
use jobs::Jobs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub struct AppState {
    pub store: Arc<Mutex<Store>>,
    pub jobs: Jobs,
}

pub fn data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("EnyellRecover")
}

pub fn plugin_dir() -> PathBuf {
    data_dir().join("plugins")
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let store = Store::open(&data_dir().join("enyell-recover.db"))
        .or_else(|_| Store::in_memory())
        .expect("cannot open the history database");
    if let Ok(n) = store.mark_interrupted() {
        if n > 0 {
            let _ = store.log(
                None,
                "warning",
                &format!("{n} session(s) were interrupted when the app last closed"),
            );
        }
    }
    let _ = std::fs::create_dir_all(plugin_dir());
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(AppState {
            store: Arc::new(Mutex::new(store)),
            jobs: Jobs::default(),
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::system_info,
            commands::analyze_source,
            commands::relaunch_elevated,
            commands::start_scan,
            commands::pause_scan,
            commands::resume_scan,
            commands::cancel_task,
            commands::query_items,
            commands::category_counts,
            commands::preview_item,
            commands::check_destination,
            commands::recover_items,
            commands::sessions,
            commands::session,
            commands::delete_session,
            commands::stats,
            commands::recovered_files,
            commands::logs,
            commands::export_session,
            commands::signatures,
            commands::plugins,
            commands::set_plugin_enabled,
            commands::get_setting,
            commands::set_setting,
            commands::lost_partitions,
            commands::start_imaging,
            commands::verify_image,
            commands::hash_file,
            commands::find_duplicates,
            commands::analyze_file,
            commands::live_scans,
        ])
        .run(tauri::generate_context!())
        .expect("error while running ENYELL RECOVER 2026");
}
