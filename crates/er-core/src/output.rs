//! Safe destination handling.
//!
//! All recovered data is written through [`SafeOutputDir`], which:
//! * canonicalizes the destination root,
//! * sanitizes every path component (no separators, `..`, reserved Windows names, control chars),
//! * never overwrites an existing file (`create_new` + numbered suffixes),
//! * verifies the final path is still inside the root,
//! * lets callers detect when the destination is on the same volume as the source.

use crate::{Error, Result};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

const MAX_COMPONENT_CHARS: usize = 180;
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Turns an arbitrary (possibly hostile) recovered name into a single safe path component.
pub fn sanitize_component(name: &str) -> Result<String> {
    let mut out: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    // Windows silently strips trailing dots and spaces; do it explicitly.
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    let trimmed = out.trim_start().to_string();
    out = trimmed;
    if out.is_empty() || out == "." || out == ".." {
        return Err(Error::InvalidName(name.to_string()));
    }
    let stem = out.split('.').next().unwrap_or("").to_ascii_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        out.insert(0, '_');
    }
    if out.chars().count() > MAX_COMPONENT_CHARS {
        // Keep the extension when truncating.
        let ext = out.rsplit_once('.').map(|(_, e)| e.to_string());
        let keep = MAX_COMPONENT_CHARS - ext.as_ref().map_or(0, |e| e.len() + 1);
        let mut s: String = out.chars().take(keep).collect();
        if let Some(e) = ext {
            if e.len() < 16 {
                s.push('.');
                s.push_str(&e);
            }
        }
        out = s;
    }
    Ok(out)
}

pub struct SafeOutputDir {
    root: PathBuf,
}

impl SafeOutputDir {
    /// Creates (if needed) and canonicalizes the destination directory.
    pub fn prepare(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        std::fs::create_dir_all(path)?;
        let root = std::fs::canonicalize(path)?;
        if !root.is_dir() {
            return Err(Error::UnsafeDestination {
                path: root,
                reason: "destination is not a directory".into(),
            });
        }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Like [`SafeOutputDir::create_file`] but `subpath` may contain several `/`-separated
    /// folders (each one sanitized). Used to rebuild original directory trees.
    pub fn create_file_nested(&self, subpath: &str, name: &str) -> Result<(PathBuf, File)> {
        let mut dir = self.root.clone();
        for part in subpath.split(['/', '\\']).filter(|p| !p.is_empty()) {
            dir.push(sanitize_component(part).unwrap_or_else(|_| "_".into()));
        }
        if !dir.starts_with(&self.root) {
            return Err(Error::UnsafeDestination {
                path: dir,
                reason: "path escapes the destination root".into(),
            });
        }
        std::fs::create_dir_all(&dir)?;
        self.create_in(&dir, name)
    }

    /// Creates a brand-new file `root/[subdir/]name`. If the name exists, `name (1).ext`,
    /// `name (2).ext`… are tried. Existing files are never touched.
    pub fn create_file(&self, subdir: Option<&str>, name: &str) -> Result<(PathBuf, File)> {
        let mut dir = self.root.clone();
        if let Some(sd) = subdir {
            dir.push(sanitize_component(sd)?);
            std::fs::create_dir_all(&dir)?;
        }
        self.create_in(&dir, name)
    }

    fn create_in(&self, dir: &Path, name: &str) -> Result<(PathBuf, File)> {
        let safe = sanitize_component(name)?;
        let (stem, ext) = match safe.rsplit_once('.') {
            Some((s, e)) if !s.is_empty() => (s.to_string(), Some(e.to_string())),
            _ => (safe.clone(), None),
        };
        for n in 0u32..10_000 {
            let candidate = if n == 0 {
                safe.clone()
            } else {
                match &ext {
                    Some(e) => format!("{stem} ({n}).{e}"),
                    None => format!("{stem} ({n})"),
                }
            };
            let full = dir.join(&candidate);
            if !full.starts_with(&self.root) {
                return Err(Error::UnsafeDestination {
                    path: full,
                    reason: "path escapes the destination root".into(),
                });
            }
            match OpenOptions::new().write(true).create_new(true).open(&full) {
                Ok(f) => return Ok((full, f)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err(Error::InvalidName(format!(
            "too many collisions for {name}"
        )))
    }
}

/// Returns an identifier of the volume that contains `path` (which must exist).
pub fn volume_id(path: &Path) -> Result<String> {
    let canon = std::fs::canonicalize(path)?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Storage::FileSystem::GetVolumePathNameW;
        let wide: Vec<u16> = canon.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut out = vec![0u16; 1024];
        // SAFETY: `wide` is NUL-terminated and `out` has the advertised capacity.
        let ok = unsafe { GetVolumePathNameW(wide.as_ptr(), out.as_mut_ptr(), out.len() as u32) };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let len = out.iter().position(|&c| c == 0).unwrap_or(out.len());
        let s = String::from_utf16_lossy(&out[..len]);
        Ok(s.trim_start_matches(r"\\?\").to_ascii_uppercase())
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!("dev:{}", std::fs::metadata(canon)?.dev()))
    }
}

/// `true` when both existing paths live on the same volume.
pub fn same_volume(a: &Path, b: &Path) -> Result<bool> {
    Ok(volume_id(a)? == volume_id(b)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_hostile_names() {
        assert_eq!(
            sanitize_component("..\\..\\evil.exe").unwrap(),
            ".._.._evil.exe"
        );
        assert_eq!(sanitize_component("a/b:c*?.txt").unwrap(), "a_b_c__.txt");
        assert_eq!(sanitize_component("CON.txt").unwrap(), "_CON.txt");
        assert_eq!(sanitize_component("name. . ").unwrap(), "name");
        assert!(sanitize_component("..").is_err());
        assert!(sanitize_component("   ").is_err());
        assert!(sanitize_component("").is_err());
        let long = format!("{}.jpg", "x".repeat(400));
        let s = sanitize_component(&long).unwrap();
        assert!(s.chars().count() <= MAX_COMPONENT_CHARS && s.ends_with(".jpg"));
    }

    #[test]
    fn never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let out = SafeOutputDir::prepare(dir.path().join("out")).unwrap();
        let (p1, _) = out.create_file(Some("images"), "photo.jpg").unwrap();
        let (p2, _) = out.create_file(Some("images"), "photo.jpg").unwrap();
        assert_ne!(p1, p2);
        assert!(p2.ends_with("photo (1).jpg"));
        let (p3, _) = out.create_file(Some("../escape"), "x.bin").unwrap();
        assert!(p3.starts_with(out.root()));
    }

    #[test]
    fn same_volume_detects_temp_dirs() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        assert!(same_volume(a.path(), b.path()).unwrap());
    }
}
