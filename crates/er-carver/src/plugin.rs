//! # Declarative signature plugins
//!
//! A plugin is a **data-only JSON manifest**: it can describe file signatures but it cannot
//! run code. That is the isolation model of ENYELL RECOVER 2026 — a plugin cannot read
//! arbitrary files, open network connections or write anywhere; the carving engine only
//! interprets the bounded rules below, and every manifest is validated before use.
//!
//! ```json
//! {
//!   "format": "enyell-recover-plugin/1",
//!   "id": "acme-formats", "name": "ACME formats", "version": "1.0.0",
//!   "author": "ACME", "description": "Signatures for ACME data files",
//!   "signatures": [{
//!     "id": "acme-dat", "name": "ACME data", "extension": "adat", "category": "document",
//!     "headers": [{ "offset": 0, "hex": "41434D4521" }],
//!     "min_size": 16, "max_size": 10485760,
//!     "length": { "kind": "field", "offset": 8, "width": 4, "endian": "little", "add": 0 }
//!   }]
//! }
//! ```
//!
//! `length` may be `{"kind":"fixed","size":N}`, `{"kind":"field",...}` (total size stored in
//! the header) or `{"kind":"footer","hex":"...","include_footer":true}` (end marker).
//! A header match without a valid length never produces a result.

use crate::formats::read_at_exact;
use crate::signature::{Category, FileSignature, Integrity, Magic, Measured};
use er_core::{BlockSource, Result, StreamReader};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MANIFEST_FORMAT: &str = "enyell-recover-plugin/1";
pub const MAX_MANIFEST_BYTES: u64 = 256 * 1024;
pub const MAX_SIGNATURES_PER_PLUGIN: usize = 32;
pub const MAX_PLUGINS: usize = 64;
pub const MAX_FILE_SIZE: u64 = 4 << 30;
const MAX_HEADER_OFFSET: usize = 4096;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct HeaderSpec {
    #[serde(default)]
    pub offset: usize,
    pub hex: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LengthSpec {
    Fixed {
        size: u64,
    },
    Field {
        offset: usize,
        width: u8,
        #[serde(default = "little")]
        endian: String,
        #[serde(default)]
        add: i64,
        #[serde(default = "one")]
        multiply: u64,
    },
    Footer {
        hex: String,
        #[serde(default = "yes")]
        include_footer: bool,
    },
}

fn little() -> String {
    "little".into()
}
fn one() -> u64 {
    1
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SignatureSpec {
    pub id: String,
    pub name: String,
    pub extension: String,
    pub category: String,
    pub headers: Vec<HeaderSpec>,
    #[serde(default)]
    pub min_size: u64,
    pub max_size: u64,
    pub length: LengthSpec,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct PluginManifest {
    pub format: String,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    pub signatures: Vec<SignatureSpec>,
}

fn valid_id(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-' || c == b'_')
}

fn parse_hex(s: &str, what: &str) -> std::result::Result<Vec<u8>, String> {
    let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if clean.len() % 2 != 0 {
        return Err(format!("{what}: odd number of hex digits"));
    }
    (0..clean.len())
        .step_by(2)
        .map(|i| {
            u8::from_str_radix(&clean[i..i + 2], 16).map_err(|_| format!("{what}: invalid hex"))
        })
        .collect()
}

fn category_of(s: &str) -> Option<Category> {
    Some(match s {
        "image" => Category::Image,
        "document" => Category::Document,
        "video" => Category::Video,
        "audio" => Category::Audio,
        "archive" => Category::Archive,
        "database" => Category::Database,
        "executable" => Category::Executable,
        "other" => Category::Other,
        _ => return None,
    })
}

#[derive(Debug, Clone)]
enum Length {
    Fixed(u64),
    Field {
        offset: usize,
        width: u8,
        big: bool,
        add: i64,
        multiply: u64,
    },
    Footer {
        pattern: Vec<u8>,
        include: bool,
    },
}

/// A validated signature coming from a plugin manifest.
pub struct DeclarativeSignature {
    id: &'static str,
    name: &'static str,
    ext: &'static str,
    category: Category,
    magics: Vec<Magic>,
    min_size: u64,
    max_size: u64,
    length: Length,
}

// Strings and patterns live for the whole process: the number of plugins and signatures is
// bounded (MAX_PLUGINS × MAX_SIGNATURES_PER_PLUGIN), so the leak is bounded too.
fn leak_str(s: &str) -> &'static str {
    Box::leak(s.to_string().into_boxed_str())
}
fn leak_bytes(b: Vec<u8>) -> &'static [u8] {
    Box::leak(b.into_boxed_slice())
}

impl SignatureSpec {
    fn validate(&self) -> std::result::Result<(), String> {
        if !valid_id(&self.id, 40) {
            return Err(format!(
                "signature id '{}' must be 1-40 chars of [a-z0-9-_]",
                self.id
            ));
        }
        if self.name.trim().is_empty() || self.name.len() > 80 {
            return Err(format!("{}: name must be 1-80 chars", self.id));
        }
        if self.extension.is_empty()
            || self.extension.len() > 10
            || !self.extension.bytes().all(|c| c.is_ascii_alphanumeric())
        {
            return Err(format!(
                "{}: extension must be 1-10 alphanumeric chars",
                self.id
            ));
        }
        if category_of(&self.category).is_none() {
            return Err(format!("{}: unknown category '{}'", self.id, self.category));
        }
        if self.headers.is_empty() || self.headers.len() > 8 {
            return Err(format!("{}: 1-8 headers required", self.id));
        }
        for h in &self.headers {
            let b = parse_hex(&h.hex, &self.id)?;
            // A short magic would flood the scan with false candidates.
            if b.len() < 4 || b.len() > 64 {
                return Err(format!("{}: header must be 4-64 bytes", self.id));
            }
            if h.offset > MAX_HEADER_OFFSET {
                return Err(format!(
                    "{}: header offset must be <= {MAX_HEADER_OFFSET}",
                    self.id
                ));
            }
        }
        if self.max_size == 0 || self.max_size > MAX_FILE_SIZE || self.min_size > self.max_size {
            return Err(format!(
                "{}: need 0 < max_size <= 4 GiB and min_size <= max_size",
                self.id
            ));
        }
        match &self.length {
            LengthSpec::Fixed { size } => {
                if *size == 0 || *size > self.max_size {
                    return Err(format!("{}: fixed size must be in 1..=max_size", self.id));
                }
            }
            LengthSpec::Field {
                offset,
                width,
                endian,
                multiply,
                ..
            } => {
                if ![1, 2, 4, 8].contains(width) || *offset > MAX_HEADER_OFFSET {
                    return Err(format!(
                        "{}: field width must be 1/2/4/8 and offset <= {MAX_HEADER_OFFSET}",
                        self.id
                    ));
                }
                if endian != "little" && endian != "big" {
                    return Err(format!("{}: endian must be 'little' or 'big'", self.id));
                }
                if *multiply == 0 || *multiply > 1 << 20 {
                    return Err(format!("{}: multiply must be 1..=1048576", self.id));
                }
            }
            LengthSpec::Footer { hex, .. } => {
                let b = parse_hex(hex, &self.id)?;
                if b.len() < 2 || b.len() > 64 {
                    return Err(format!("{}: footer must be 2-64 bytes", self.id));
                }
            }
        }
        Ok(())
    }

    fn build(&self) -> std::result::Result<DeclarativeSignature, String> {
        self.validate()?;
        let magics = self
            .headers
            .iter()
            .map(|h| {
                Ok(Magic {
                    offset: h.offset,
                    bytes: leak_bytes(parse_hex(&h.hex, &self.id)?),
                })
            })
            .collect::<std::result::Result<Vec<_>, String>>()?;
        let length = match &self.length {
            LengthSpec::Fixed { size } => Length::Fixed(*size),
            LengthSpec::Field {
                offset,
                width,
                endian,
                add,
                multiply,
            } => Length::Field {
                offset: *offset,
                width: *width,
                big: endian == "big",
                add: *add,
                multiply: *multiply,
            },
            LengthSpec::Footer {
                hex,
                include_footer,
            } => Length::Footer {
                pattern: parse_hex(hex, &self.id)?,
                include: *include_footer,
            },
        };
        Ok(DeclarativeSignature {
            id: leak_str(&self.id),
            name: leak_str(&self.name),
            ext: leak_str(&self.extension.to_ascii_lowercase()),
            category: category_of(&self.category).unwrap(),
            magics,
            min_size: self.min_size,
            max_size: self.max_size,
            length,
        })
    }
}

impl FileSignature for DeclarativeSignature {
    fn id(&self) -> &'static str {
        self.id
    }
    fn name(&self) -> &'static str {
        self.name
    }
    fn extension(&self) -> &'static str {
        self.ext
    }
    fn category(&self) -> Category {
        self.category
    }
    fn magics(&self) -> &[Magic] {
        &self.magics
    }
    fn max_size(&self) -> u64 {
        self.max_size
    }

    fn measure(&self, src: &dyn BlockSource, offset: u64) -> Result<Option<Measured>> {
        // Every header must match (multi-part signatures), not only the one that triggered.
        for m in &self.magics {
            let mut b = vec![0u8; m.bytes.len()];
            if !read_at_exact(src, offset + m.offset as u64, &mut b)? || b != m.bytes {
                return Ok(None);
            }
        }
        let available = src.len().saturating_sub(offset);
        let (length, mut integrity) = match &self.length {
            Length::Fixed(n) => (*n, Integrity::Structural),
            Length::Field {
                offset: fo,
                width,
                big,
                add,
                multiply,
            } => {
                let mut b = [0u8; 8];
                let w = *width as usize;
                if !read_at_exact(src, offset + *fo as u64, &mut b[..w])? {
                    return Ok(None);
                }
                let mut v: u64 = 0;
                for i in 0..w {
                    let byte = if *big { b[i] } else { b[w - 1 - i] } as u64;
                    v = (v << 8) | byte;
                }
                let Some(v) = v.checked_mul(*multiply) else {
                    return Ok(None);
                };
                let Some(v) = (v as i128).checked_add(*add as i128) else {
                    return Ok(None);
                };
                if v <= 0 || v > self.max_size as i128 {
                    return Ok(None);
                }
                (v as u64, Integrity::Structural)
            }
            Length::Footer { pattern, include } => {
                let start = self
                    .magics
                    .iter()
                    .map(|m| m.offset + m.bytes.len())
                    .max()
                    .unwrap_or(0) as u64;
                let mut r =
                    StreamReader::new(src, offset + start, self.max_size.saturating_sub(start));
                match r.find(pattern)? {
                    Some(pos) => {
                        let end = if *include {
                            pos + pattern.len() as u64
                        } else {
                            pos
                        };
                        (end - offset, Integrity::Structural)
                    }
                    None => return Ok(None),
                }
            }
        };
        if length < self.min_size.max(1) {
            return Ok(None);
        }
        let mut length = length;
        if length > available {
            length = available;
            integrity = Integrity::Truncated;
        }
        Ok(Some(
            Measured::new(length, integrity).note("declarative plugin signature"),
        ))
    }
}

/// A loaded plugin with its validated signatures.
pub struct LoadedPlugin {
    pub manifest: PluginManifest,
    pub path: Option<PathBuf>,
    pub sha256: String,
    pub signatures: Vec<Arc<dyn FileSignature>>,
}

/// Summary for UIs / CLI listing.
#[derive(Debug, Clone, Serialize)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub description: String,
    pub path: Option<String>,
    pub sha256: String,
    pub signature_ids: Vec<String>,
}

impl LoadedPlugin {
    pub fn info(&self) -> PluginInfo {
        PluginInfo {
            id: self.manifest.id.clone(),
            name: self.manifest.name.clone(),
            version: self.manifest.version.clone(),
            author: self.manifest.author.clone(),
            description: self.manifest.description.clone(),
            path: self.path.as_ref().map(|p| p.display().to_string()),
            sha256: self.sha256.clone(),
            signature_ids: self
                .manifest
                .signatures
                .iter()
                .map(|s| s.id.clone())
                .collect(),
        }
    }
}

/// Parses and validates a manifest. `reserved` are signature ids already taken
/// (built-in formats and other plugins); collisions are rejected.
pub fn load_manifest(text: &str, reserved: &[&str]) -> std::result::Result<LoadedPlugin, String> {
    if text.len() as u64 > MAX_MANIFEST_BYTES {
        return Err("manifest larger than 256 KiB".into());
    }
    let m: PluginManifest = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("invalid JSON: {e}"))?;
    if m.format != MANIFEST_FORMAT {
        return Err(format!(
            "unsupported manifest format '{}' (expected {MANIFEST_FORMAT})",
            m.format
        ));
    }
    if !valid_id(&m.id, 64) {
        return Err(format!(
            "plugin id '{}' must be 1-64 chars of [a-z0-9-_]",
            m.id
        ));
    }
    if m.name.trim().is_empty() || m.name.len() > 80 || m.version.is_empty() || m.version.len() > 32
    {
        return Err("plugin name (1-80 chars) and version (1-32 chars) are required".into());
    }
    if m.signatures.is_empty() || m.signatures.len() > MAX_SIGNATURES_PER_PLUGIN {
        return Err(format!(
            "a plugin must declare 1-{MAX_SIGNATURES_PER_PLUGIN} signatures"
        ));
    }
    let mut seen: Vec<&str> = reserved.to_vec();
    for s in &m.signatures {
        if seen.contains(&s.id.as_str()) {
            return Err(format!(
                "signature id '{}' collides with an existing signature",
                s.id
            ));
        }
        seen.push(&s.id);
        s.validate()?;
    }
    let signatures = m
        .signatures
        .iter()
        .map(|s| s.build().map(|d| Arc::new(d) as Arc<dyn FileSignature>))
        .collect::<std::result::Result<Vec<_>, String>>()?;
    use sha2::Digest;
    let sha256 = hex::encode(sha2::Sha256::digest(text.as_bytes()));
    Ok(LoadedPlugin {
        manifest: m,
        path: None,
        sha256,
        signatures,
    })
}

/// Result of scanning a plugin directory: valid plugins and per-file errors.
pub struct PluginScan {
    pub plugins: Vec<LoadedPlugin>,
    pub errors: Vec<(PathBuf, String)>,
}

/// Loads every `*.json` manifest in `dir` (not recursive). Invalid files are reported, never
/// fatal. Missing directory = no plugins.
pub fn load_dir(dir: &Path, builtin_ids: &[&str]) -> PluginScan {
    let mut scan = PluginScan {
        plugins: vec![],
        errors: vec![],
    };
    let Ok(rd) = std::fs::read_dir(dir) else {
        return scan;
    };
    let mut files: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        })
        .collect();
    files.sort();
    let mut reserved: Vec<String> = builtin_ids.iter().map(|s| s.to_string()).collect();
    let mut plugin_ids: Vec<String> = vec![];
    for path in files {
        if scan.plugins.len() >= MAX_PLUGINS {
            scan.errors
                .push((path, format!("more than {MAX_PLUGINS} plugins; ignored")));
            continue;
        }
        let res = std::fs::metadata(&path)
            .map_err(|e| e.to_string())
            .and_then(|md| {
                if md.len() > MAX_MANIFEST_BYTES {
                    Err("manifest larger than 256 KiB".into())
                } else {
                    Ok(())
                }
            })
            .and_then(|_| std::fs::read_to_string(&path).map_err(|e| e.to_string()))
            .and_then(|text| {
                let r: Vec<&str> = reserved.iter().map(|s| s.as_str()).collect();
                load_manifest(&text, &r)
            });
        match res {
            Ok(mut p) if plugin_ids.contains(&p.manifest.id) => {
                p.signatures.clear();
                scan.errors
                    .push((path, format!("duplicate plugin id '{}'", p.manifest.id)));
            }
            Ok(mut p) => {
                reserved.extend(p.manifest.signatures.iter().map(|s| s.id.clone()));
                plugin_ids.push(p.manifest.id.clone());
                p.path = Some(path);
                scan.plugins.push(p);
            }
            Err(e) => scan.errors.push((path, e)),
        }
    }
    scan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CarveOptions, Carver, SignatureRegistry};
    use er_core::{Control, MemorySource};

    const BUILTIN: &[&str] = &["jpeg", "png"];

    fn manifest(length: &str) -> String {
        format!(
            r#"{{"format":"enyell-recover-plugin/1","id":"acme","name":"ACME","version":"1.0.0",
            "signatures":[{{"id":"acme-dat","name":"ACME data","extension":"adat","category":"document",
            "headers":[{{"offset":0,"hex":"41434D4521"}}],"min_size":16,"max_size":65536,"length":{length}}}]}}"#
        )
    }

    fn disk_with(file: &[u8], at: usize) -> MemorySource {
        let mut d = vec![0u8; 64 * 1024];
        d[at..at + file.len()].copy_from_slice(file);
        MemorySource::new(d)
    }

    fn carve(p: &LoadedPlugin, src: &MemorySource) -> Vec<crate::CarvedFile> {
        let mut reg = SignatureRegistry::empty();
        for s in &p.signatures {
            reg.register(s.clone());
        }
        Carver::new(reg, CarveOptions::sector_aligned())
            .scan(src, &Control::new(), |_| {}, |_| {})
            .unwrap()
            .files
    }

    #[test]
    fn field_length_plugin_carves_exact_size() {
        let p = load_manifest(
            &manifest(r#"{"kind":"field","offset":8,"width":4,"endian":"little"}"#),
            BUILTIN,
        )
        .unwrap();
        let mut f = b"ACME!\0\0\0".to_vec();
        f.extend_from_slice(&100u32.to_le_bytes());
        f.resize(100, 7);
        let files = carve(&p, &disk_with(&f, 4096));
        assert_eq!(files.len(), 1);
        assert_eq!(
            (
                files[0].offset,
                files[0].length,
                files[0].extension.as_str()
            ),
            (4096, 100, "adat")
        );
    }

    #[test]
    fn footer_plugin_and_missing_footer() {
        let p = load_manifest(&manifest(r#"{"kind":"footer","hex":"454E4421"}"#), BUILTIN).unwrap();
        let mut f = b"ACME!".to_vec();
        f.extend_from_slice(&[1u8; 50]);
        f.extend_from_slice(b"END!");
        let files = carve(&p, &disk_with(&f, 8192));
        assert_eq!((files.len(), files[0].length), (1, 59));
        // Header alone, no footer anywhere: nothing.
        assert!(carve(&p, &disk_with(b"ACME!xxxxxxxxxxxxxxxxxxxxxxx", 8192)).is_empty());
    }

    #[test]
    fn implausible_length_field_is_rejected() {
        let p = load_manifest(
            &manifest(r#"{"kind":"field","offset":8,"width":4}"#),
            BUILTIN,
        )
        .unwrap();
        let mut f = b"ACME!\0\0\0".to_vec();
        f.extend_from_slice(&u32::MAX.to_le_bytes()); // > max_size
        assert!(carve(&p, &disk_with(&f, 0)).is_empty());
    }

    #[test]
    fn invalid_manifests_are_rejected() {
        let bad = [
            manifest(r#"{"kind":"fixed","size":0}"#),
            manifest(r#"{"kind":"field","offset":8,"width":3}"#),
            manifest(r#"{"kind":"footer","hex":"4"}"#),
            manifest(r#"{"kind":"fixed","size":10}"#).replace("41434D4521", "4143"), // short magic
            manifest(r#"{"kind":"fixed","size":10}"#).replace("document", "malware"),
            manifest(r#"{"kind":"fixed","size":10}"#).replace("acme-dat", "png"), // collision
            manifest(r#"{"kind":"fixed","size":10}"#).replace("enyell-recover-plugin/1", "other/9"),
            manifest(r#"{"kind":"fixed","size":10}"#).replace("\"adat\"", "\"../x\""),
            "{not json".to_string(),
        ];
        for b in &bad {
            assert!(load_manifest(b, BUILTIN).is_err(), "accepted: {b}");
        }
    }

    #[test]
    fn directory_loading_reports_errors_and_duplicates() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("a.json"),
            manifest(r#"{"kind":"fixed","size":32}"#),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("b.json"),
            manifest(r#"{"kind":"fixed","size":32}"#),
        )
        .unwrap(); // dup ids
        std::fs::write(dir.path().join("c.json"), "garbage").unwrap();
        std::fs::write(dir.path().join("readme.txt"), "ignored").unwrap();
        let s = load_dir(dir.path(), BUILTIN);
        assert_eq!(s.plugins.len(), 1);
        assert_eq!(s.errors.len(), 2);
        assert_eq!(s.plugins[0].info().signature_ids, vec!["acme-dat"]);
        assert!(load_dir(&dir.path().join("missing"), BUILTIN)
            .plugins
            .is_empty());
    }
}
