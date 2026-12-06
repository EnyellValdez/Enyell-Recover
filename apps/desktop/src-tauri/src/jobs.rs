//! Running scans and tasks.

use er_carver::CarvedFile;
use er_core::{BlockSource, Control};
use er_fs::FsEntry;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Something found by a scan that can be read back and recovered.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Recoverable {
    Fs {
        part_offset: u64,
        part_length: u64,
        entry: FsEntry,
    },
    Carved {
        base: u64,
        length: u64,
        file: CarvedFile,
    },
}

/// A scan whose results are still recoverable in this run of the app.
pub struct Scan {
    pub session: i64,
    pub source: Arc<dyn BlockSource>,
    pub source_text: String,
    pub disk: Option<u32>,
    pub control: Arc<Control>,
    pub items: Mutex<HashMap<i64, Recoverable>>,
    pub running: std::sync::atomic::AtomicBool,
    /// Reopened from the history: items are looked up in the store, not in `items`.
    pub from_history: bool,
}

#[derive(Default)]
pub struct Jobs {
    pub scans: Mutex<HashMap<i64, Arc<Scan>>>,
    /// Cancellable non-scan tasks (recovery, imaging, hashing…) by task id.
    pub tasks: Mutex<HashMap<String, Arc<Control>>>,
}

impl Jobs {
    pub fn scan(&self, session: i64) -> Option<Arc<Scan>> {
        self.scans.lock().unwrap().get(&session).cloned()
    }

    pub fn new_task(&self, prefix: &str) -> (String, Arc<Control>) {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let id = format!(
            "{prefix}-{}",
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let c = Arc::new(Control::new());
        self.tasks.lock().unwrap().insert(id.clone(), c.clone());
        (id, c)
    }

    pub fn end_task(&self, id: &str) {
        self.tasks.lock().unwrap().remove(id);
    }
}

/// Category folder for a file name (file-system results have real names).
pub fn category_for(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|x| x.1.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "tif" | "tiff" | "webp" | "heic" | "cr2"
        | "nef" | "arw" | "dng" | "psd" | "svg" | "ico" => "images",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "odt" | "ods" | "txt"
        | "rtf" | "csv" | "md" | "epub" => "documents",
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "wmv" | "m4v" | "3gp" => "videos",
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" | "wma" => "audio",
        "zip" | "rar" | "7z" | "gz" | "tar" | "cab" | "iso" => "archives",
        "db" | "sqlite" | "sqlite3" | "mdb" | "accdb" => "databases",
        "exe" | "dll" | "sys" | "msi" | "elf" | "so" => "executables",
        _ => "other",
    }
}
