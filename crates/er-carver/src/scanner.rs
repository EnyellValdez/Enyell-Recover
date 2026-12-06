//! The carving scan loop.

use crate::registry::SignatureRegistry;
use crate::signature::{Category, Integrity};
use er_core::Control;
use er_core::{BlockSource, Result};
use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct CarveOptions {
    /// Candidate positions are multiples of this value. `512` (sector) is fast and finds files
    /// that start on sector/cluster boundaries; `1` also finds files embedded at any offset.
    pub alignment: u64,
    /// Bytes read per I/O.
    pub chunk_size: usize,
    /// First byte of the scanned range.
    pub start: u64,
    /// End (exclusive) of the scanned range; `None` = end of source.
    pub end: Option<u64>,
    /// Files smaller than this are ignored.
    pub min_size: u64,
    /// Stop after this many results.
    pub max_results: usize,
}

impl Default for CarveOptions {
    fn default() -> Self {
        Self {
            alignment: 512,
            chunk_size: 8 << 20,
            start: 0,
            end: None,
            min_size: 32,
            max_results: usize::MAX,
        }
    }
}

impl CarveOptions {
    /// Sector-aligned carving.
    pub fn sector_aligned() -> Self {
        Self::default()
    }

    /// Byte-level carving (slower, finds unaligned/embedded files).
    pub fn byte_level() -> Self {
        Self {
            alignment: 1,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CarvedFile {
    pub id: u64,
    pub offset: u64,
    pub length: u64,
    pub signature: String,
    pub type_name: String,
    pub extension: String,
    pub category: Category,
    pub integrity: Integrity,
    pub note: Option<String>,
    /// Physical pieces when the file was reassembled from fragments (empty = contiguous).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fragments: Vec<crate::signature::Fragment>,
}

impl CarvedFile {
    /// Physical `(offset, length)` ranges to read, in file order.
    pub fn ranges(&self) -> Vec<(u64, u64)> {
        if self.fragments.is_empty() {
            vec![(self.offset, self.length)]
        } else {
            self.fragments
                .iter()
                .map(|f| (f.offset, f.length))
                .collect()
        }
    }

    /// Name used on disk: carved files have no original name.
    pub fn suggested_name(&self) -> String {
        format!(
            "er_{:06}_at_{:012X}.{}",
            self.id, self.offset, self.extension
        )
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanProgress {
    pub position: u64,
    pub start: u64,
    pub end: u64,
    pub found: usize,
    pub bytes_per_second: f64,
}

impl ScanProgress {
    pub fn fraction(&self) -> f64 {
        let span = self.end.saturating_sub(self.start);
        if span == 0 {
            1.0
        } else {
            (self.position.saturating_sub(self.start)) as f64 / span as f64
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ScanOutcome {
    pub files: Vec<CarvedFile>,
    /// `(offset, length)` ranges that could not be read.
    pub unreadable_ranges: Vec<(u64, u64)>,
    pub cancelled: bool,
    pub bytes_scanned: u64,
    pub elapsed_ms: u128,
}

type Table = Vec<Vec<(usize, usize)>>;

pub struct Carver {
    registry: SignatureRegistry,
    opts: CarveOptions,
    /// (magic offset, first byte → [(signature index, magic index)])
    tables: Vec<(usize, Table)>,
    /// Bytes beyond a candidate needed to test every magic.
    reach: usize,
}

fn align_up(x: u64, a: u64) -> u64 {
    match x % a {
        0 => x,
        r => x.saturating_add(a - r),
    }
}

impl Carver {
    pub fn new(registry: SignatureRegistry, opts: CarveOptions) -> Self {
        let mut tables: Vec<(usize, Table)> = vec![];
        let mut reach = 1;
        for (si, sig) in registry.iter().enumerate() {
            for (mi, m) in sig.magics().iter().enumerate() {
                assert!(
                    !m.bytes.is_empty(),
                    "signature {} has an empty magic",
                    sig.id()
                );
                reach = reach.max(m.offset + m.bytes.len());
                let idx = match tables.iter().position(|(o, _)| *o == m.offset) {
                    Some(i) => i,
                    None => {
                        tables.push((m.offset, vec![vec![]; 256]));
                        tables.len() - 1
                    }
                };
                tables[idx].1[m.bytes[0] as usize].push((si, mi));
            }
        }
        Self {
            registry,
            opts,
            tables,
            reach,
        }
    }

    pub fn registry(&self) -> &SignatureRegistry {
        &self.registry
    }

    /// Scans `src`. `on_found` is called for each file as soon as it is measured (live results),
    /// `on_progress` after every chunk. Unreadable regions are recorded, not fatal.
    pub fn scan(
        &self,
        src: &dyn BlockSource,
        control: &Control,
        mut on_progress: impl FnMut(&ScanProgress),
        mut on_found: impl FnMut(&CarvedFile),
    ) -> Result<ScanOutcome> {
        let started = Instant::now();
        let len = src.len();
        let end = self.opts.end.map_or(len, |e| e.min(len));
        let align = self.opts.alignment.max(1);
        let chunk = self.opts.chunk_size.max(64 * 1024) as u64;
        let first = align_up(self.opts.start, align);
        let mut s = first;
        let mut buf = vec![0u8; chunk as usize + self.reach];
        let mut files: Vec<crate::CarvedFile> = vec![];
        let mut unreadable = vec![];
        let mut cancelled = false;

        'outer: while s < end {
            if !control.checkpoint() {
                cancelled = true;
                break;
            }
            let chunk_start = s;
            let chunk_end = (s + chunk).min(end);
            let want =
                ((chunk_end - chunk_start) as usize + self.reach).min((len - chunk_start) as usize);
            if src.read_exact_at(chunk_start, &mut buf[..want]).is_err() {
                unreadable.push((chunk_start, chunk_end - chunk_start));
                s = align_up(chunk_end, align);
                continue;
            }
            let data = &buf[..want];

            while s < chunk_end {
                let rel = (s - chunk_start) as usize;
                let mut next = None;
                'sigs: for (moff, table) in &self.tables {
                    let p = rel + moff;
                    if p >= want {
                        continue;
                    }
                    for &(si, mi) in &table[data[p] as usize] {
                        let sig = self.registry.get(si);
                        let m = sig.magics()[mi];
                        if p + m.bytes.len() > want || &data[p..p + m.bytes.len()] != m.bytes {
                            continue;
                        }
                        // Measuring errors (unreadable sectors inside the candidate) only
                        // discard this candidate.
                        if let Ok(Some(meas)) = sig.measure(src, s) {
                            if meas.length >= self.opts.min_size.max(1) {
                                let f = crate::CarvedFile {
                                    id: files.len() as u64 + 1,
                                    offset: s,
                                    length: meas.length,
                                    signature: sig.id().to_string(),
                                    type_name: sig.name().to_string(),
                                    extension: meas
                                        .extension
                                        .unwrap_or(sig.extension())
                                        .to_string(),
                                    category: meas.category.unwrap_or(sig.category()),
                                    integrity: meas.integrity,
                                    note: meas.note,
                                    fragments: meas.fragments,
                                };
                                // A fragmented file only occupies its first piece here: the
                                // gap may hold other files.
                                let occupied =
                                    f.fragments.first().map(|x| x.length).unwrap_or(f.length);
                                on_found(&f);
                                files.push(f);
                                next = Some(align_up(s + occupied, align));
                                break 'sigs;
                            }
                        }
                    }
                }
                s = next.unwrap_or(s + align);
                if files.len() >= self.opts.max_results {
                    break 'outer;
                }
            }

            let elapsed = started.elapsed().as_secs_f64().max(1e-9);
            on_progress(&ScanProgress {
                position: s.min(end),
                start: first,
                end,
                found: files.len(),
                bytes_per_second: (s.min(end) - first) as f64 / elapsed,
            });
        }

        Ok(ScanOutcome {
            bytes_scanned: s.min(end).saturating_sub(first),
            files,
            unreadable_ranges: unreadable,
            cancelled,
            elapsed_ms: started.elapsed().as_millis(),
        })
    }
}
