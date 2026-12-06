//! # er-core
//!
//! Core primitives of **ENYELL RECOVER 2026** (created by Enyell Valdez, developed by
//! ENYELL STUDIOS):
//!
//! * [`BlockSource`] — a *read-only* random-access view of a disk, volume, image or memory buffer.
//! * [`StreamReader`] — a buffered forward reader over a `BlockSource`, used by parsers.
//! * [`hash`] — SHA-256 helpers for integrity verification.
//! * [`output::SafeOutputDir`] — the only way the engine writes recovered data.

pub mod control;
pub mod error;
pub mod hash;
pub mod output;
pub mod reader;
pub mod source;

pub use control::Control;
pub use error::{Error, Result};
pub use reader::StreamReader;
pub use source::{BlockSource, ImageFile, MemorySource, SliceSource, SourceKind};

pub const PRODUCT_NAME: &str = "ENYELL RECOVER 2026";
pub const PRODUCT_TAGLINE: &str = "Advanced Data Recovery Engine";
pub const CREATOR: &str = "Enyell Valdez";
pub const COMPANY: &str = "ENYELL STUDIOS";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
