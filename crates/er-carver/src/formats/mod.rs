//! Built-in file signatures. Every format **parses its structure**; none relies on a header
//! match alone.

use crate::signature::FileSignature;
use std::sync::Arc;

pub mod bmp;
pub mod ebml;
pub mod exe;
pub mod flac;
pub mod gif;
pub mod isobmff;
pub mod jpeg;
pub mod mp3;
pub mod pdf;
pub mod png;
pub mod psd;
pub mod rar;
pub mod riff;
pub mod sevenz;
pub mod sqlite;
pub mod tiff;
pub mod zip;

/// Declares a signature type whose `measure` is delegated to a function `fn(src, offset, max)`.
#[macro_export]
macro_rules! define_signature {
    ($ty:ident {
        id: $id:literal,
        name: $name:literal,
        ext: $ext:literal,
        category: $cat:ident,
        max: $max:expr,
        magics: [$(($off:expr, $bytes:expr)),+ $(,)?],
        measure: $f:path $(,)?
    }) => {
        pub struct $ty;
        impl $crate::signature::FileSignature for $ty {
            fn id(&self) -> &'static str { $id }
            fn name(&self) -> &'static str { $name }
            fn extension(&self) -> &'static str { $ext }
            fn category(&self) -> $crate::signature::Category { $crate::signature::Category::$cat }
            fn magics(&self) -> &[$crate::signature::Magic] {
                const M: &[$crate::signature::Magic] =
                    &[$($crate::signature::Magic { offset: $off, bytes: $bytes }),+];
                M
            }
            fn max_size(&self) -> u64 { $max }
            fn measure(
                &self,
                src: &dyn er_core::BlockSource,
                offset: u64,
            ) -> er_core::Result<Option<$crate::signature::Measured>> {
                $f(src, offset, $max)
            }
        }
    };
}

pub const KIB: u64 = 1 << 10;
pub const MIB: u64 = 1 << 20;
pub const GIB: u64 = 1 << 30;

pub fn builtin() -> Vec<Arc<dyn FileSignature>> {
    vec![
        Arc::new(jpeg::Jpeg),
        Arc::new(png::Png),
        Arc::new(gif::Gif),
        Arc::new(bmp::Bmp),
        Arc::new(pdf::Pdf),
        Arc::new(zip::Zip),
        Arc::new(riff::Riff),
        Arc::new(isobmff::IsoBmff),
        Arc::new(sqlite::Sqlite),
        Arc::new(sevenz::SevenZip),
        Arc::new(mp3::Mp3),
        Arc::new(flac::Flac),
        Arc::new(ebml::Matroska),
        Arc::new(exe::Pe),
        Arc::new(exe::Elf),
        Arc::new(rar::Rar),
        Arc::new(psd::Psd),
        Arc::new(tiff::Tiff),
    ]
}

pub(crate) fn u16le(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
pub(crate) fn u32le(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
pub(crate) fn u64le(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}
pub(crate) fn u16be(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}
pub(crate) fn u32be(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(b[o..o + 4].try_into().unwrap())
}

/// Reads `buf.len()` bytes at `offset`; `Ok(false)` if they are not all available.
pub fn read_at_exact(
    src: &dyn er_core::BlockSource,
    offset: u64,
    buf: &mut [u8],
) -> er_core::Result<bool> {
    match src.read_exact_at(offset, buf) {
        Ok(()) => Ok(true),
        Err(er_core::Error::OutOfBounds { .. }) => Ok(false),
        Err(e) => Err(e),
    }
}
