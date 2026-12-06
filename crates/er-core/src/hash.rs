//! SHA-256 helpers used for image verification and recovered-file integrity.

use crate::{BlockSource, Control, Error, Result};
use sha2::{Digest, Sha256};

pub fn sha256_bytes(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

/// Hashes `len` bytes of `src` starting at `offset`.
pub fn sha256_range(src: &dyn BlockSource, offset: u64, len: u64) -> Result<String> {
    sha256_range_controlled(src, offset, len, &Control::new(), |_| {})
}

/// Hashes a range with progress reporting (bytes done), pause and cancellation.
pub fn sha256_range_controlled(
    src: &dyn BlockSource,
    offset: u64,
    len: u64,
    control: &Control,
    mut progress: impl FnMut(u64),
) -> Result<String> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    while done < len {
        if !control.checkpoint() {
            return Err(Error::Cancelled);
        }
        let n = (len - done).min(buf.len() as u64) as usize;
        src.read_exact_at(offset + done, &mut buf[..n])?;
        hasher.update(&buf[..n]);
        done += n as u64;
        progress(done);
    }
    Ok(hex::encode(hasher.finalize()))
}

/// SHA-256 of a file on disk.
pub fn sha256_file(path: &std::path::Path) -> Result<String> {
    let src = crate::ImageFile::open(path)?;
    sha256_range(&src, 0, src.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemorySource;

    #[test]
    fn known_vector() {
        // SHA-256("abc")
        let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256_bytes(b"abc"), expected);
        let src = MemorySource::new(b"xxabcxx".to_vec());
        assert_eq!(sha256_range(&src, 2, 3).unwrap(), expected);
    }
}
