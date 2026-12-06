//! Writing carved files to a safe destination, with SHA-256 and duplicate detection.

use crate::scanner::CarvedFile;
use er_core::output::SafeOutputDir;
use er_core::{BlockSource, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct ExtractedFile {
    pub carved_id: u64,
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
    /// Id of an earlier extracted file with identical content.
    pub duplicate_of: Option<u64>,
}

/// Copies one carved file from `src` into `out/<category>/`. The source is only read.
pub fn extract(
    src: &dyn BlockSource,
    f: &CarvedFile,
    out: &SafeOutputDir,
) -> Result<ExtractedFile> {
    let (path, file) = out.create_file(Some(f.category.folder()), &f.suggested_name())?;
    match copy_hashed(src, f, file) {
        Ok(sha256) => Ok(ExtractedFile {
            carved_id: f.id,
            path,
            bytes: f.length,
            sha256,
            duplicate_of: None,
        }),
        Err(e) => {
            // Do not leave a partial file that looks complete.
            let _ = std::fs::remove_file(&path);
            Err(e)
        }
    }
}

fn copy_hashed(src: &dyn BlockSource, f: &CarvedFile, file: std::fs::File) -> Result<String> {
    let mut w = std::io::BufWriter::with_capacity(1 << 20, file);
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    for (start, len) in f.ranges() {
        let mut done = 0u64;
        while done < len {
            let n = (len - done).min(buf.len() as u64) as usize;
            src.read_exact_at(start + done, &mut buf[..n])?;
            hasher.update(&buf[..n]);
            w.write_all(&buf[..n])?;
            done += n as u64;
        }
    }
    let file = w.into_inner().map_err(|e| e.into_error())?;
    file.sync_all()?;
    Ok(hex::encode(hasher.finalize()))
}

/// Marks files whose SHA-256 equals an earlier one.
pub fn mark_duplicates(files: &mut [ExtractedFile]) {
    let mut seen: HashMap<String, u64> = HashMap::new();
    for f in files.iter_mut() {
        match seen.get(&f.sha256) {
            Some(&first) => f.duplicate_of = Some(first),
            None => {
                seen.insert(f.sha256.clone(), f.carved_id);
            }
        }
    }
}
