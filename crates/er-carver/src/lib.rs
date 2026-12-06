//! # er-carver
//!
//! File-carving engine of **ENYELL RECOVER 2026**. It recovers files *without* file-system
//! metadata by locating format signatures and then **parsing the format** to find the real
//! end of each file (JPEG segments, PNG chunks + CRC, ZIP central directory, ISO-BMFF boxes,
//! 7z header CRCs…). A header match alone never produces a result.
//!
//! The signature set is open: anything implementing [`FileSignature`] can be registered in a
//! [`SignatureRegistry`] — this is the entry point for format plugins.

pub mod extract;
pub mod formats;
pub mod gap;
pub mod plugin;
pub mod registry;
pub mod scanner;
pub mod signature;

pub use extract::{extract, mark_duplicates, ExtractedFile};
pub use registry::SignatureRegistry;
pub use scanner::{CarveOptions, CarvedFile, Carver, ScanOutcome, ScanProgress};
pub use signature::{Category, FileSignature, Fragment, Integrity, Magic, Measured};
