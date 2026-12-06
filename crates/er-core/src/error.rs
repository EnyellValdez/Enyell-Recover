use std::path::PathBuf;

/// Errors produced by the ENYELL RECOVER engine.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("read out of bounds: offset {offset} + {len} bytes exceeds source size {size}")]
    OutOfBounds { offset: u64, len: u64, size: u64 },

    #[error("unsafe destination {path}: {reason}")]
    UnsafeDestination { path: PathBuf, reason: String },

    #[error("invalid file name: {0}")]
    InvalidName(String),

    #[error("parse error: {0}")]
    Parse(String),

    #[error("operation cancelled")]
    Cancelled,
}

pub type Result<T> = std::result::Result<T, Error>;
