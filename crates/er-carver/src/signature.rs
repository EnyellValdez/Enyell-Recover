use er_core::{BlockSource, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Image,
    Document,
    Video,
    Audio,
    Archive,
    Database,
    Executable,
    Other,
}

impl Category {
    /// Folder used for recovered files of this category.
    pub fn folder(self) -> &'static str {
        match self {
            Category::Image => "images",
            Category::Document => "documents",
            Category::Video => "videos",
            Category::Audio => "audio",
            Category::Archive => "archives",
            Category::Database => "databases",
            Category::Executable => "executables",
            Category::Other => "other",
        }
    }
}

/// How much we trust a carved file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Integrity {
    /// Full structure parsed and checksums / end markers verified.
    Verified,
    /// Length derived from consistent header fields; content not verified.
    Structural,
    /// The file starts correctly but its end is missing or overwritten.
    Truncated,
    /// Structure complete but a checksum or mandatory element failed.
    Damaged,
}

/// A byte pattern expected at `offset` from the start of a file.
#[derive(Debug, Clone, Copy)]
pub struct Magic {
    pub offset: usize,
    pub bytes: &'static [u8],
}

/// Result of measuring a candidate file.
#[derive(Debug, Clone)]
pub struct Measured {
    pub length: u64,
    pub integrity: Integrity,
    /// Overrides the signature's default extension (e.g. `docx` for a ZIP).
    pub extension: Option<&'static str>,
    /// Overrides the signature's default category.
    pub category: Option<Category>,
    pub note: Option<String>,
    /// Physical ranges of a fragmented file, in order. Empty = contiguous
    /// `[offset, offset + length)`.
    pub fragments: Vec<Fragment>,
}

/// One physical piece of a fragmented file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fragment {
    pub offset: u64,
    pub length: u64,
}

impl Measured {
    pub fn fragments(mut self, f: Vec<Fragment>) -> Self {
        self.fragments = f;
        self
    }

    pub fn new(length: u64, integrity: Integrity) -> Self {
        Self {
            length,
            integrity,
            extension: None,
            category: None,
            note: None,
            fragments: Vec::new(),
        }
    }

    pub fn ext(mut self, e: &'static str) -> Self {
        self.extension = Some(e);
        self
    }

    pub fn cat(mut self, c: Category) -> Self {
        self.category = Some(c);
        self
    }

    pub fn note(mut self, n: impl Into<String>) -> Self {
        self.note = Some(n.into());
        self
    }
}

/// A file format the carver can recognise and measure.
pub trait FileSignature: Send + Sync {
    /// Stable identifier, e.g. `"jpeg"`.
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn extension(&self) -> &'static str;
    fn category(&self) -> Category;
    /// Header patterns; any of them triggers [`FileSignature::measure`].
    fn magics(&self) -> &[Magic];
    /// Hard cap on the size of one file of this type.
    fn max_size(&self) -> u64;
    /// Parses the candidate at `offset`. Returns `None` if it is not a real file of this type.
    fn measure(&self, src: &dyn BlockSource, offset: u64) -> Result<Option<Measured>>;
}
