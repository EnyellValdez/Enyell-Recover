//! Views used by bifragment ("gap") carving: a file whose first part ends at `split` and
//! continues `gap` bytes later.

use er_core::{BlockSource, Result, SourceKind};

/// Logical view of `inner` with the bytes `[split, split + gap)` removed.
/// Positions before `split` are unchanged, so file offsets keep their meaning.
pub struct GapSource<'a> {
    inner: &'a dyn BlockSource,
    split: u64,
    gap: u64,
}

impl<'a> GapSource<'a> {
    pub fn new(inner: &'a dyn BlockSource, split: u64, gap: u64) -> Self {
        Self { inner, split, gap }
    }

    /// Physical position of logical position `p`.
    pub fn physical(&self, p: u64) -> u64 {
        if p < self.split {
            p
        } else {
            p + self.gap
        }
    }
}

impl BlockSource for GapSource<'_> {
    fn len(&self) -> u64 {
        self.inner
            .len()
            .saturating_sub(self.gap)
            .max(self.split.min(self.inner.len()))
    }
    fn sector_size(&self) -> u32 {
        self.inner.sector_size()
    }
    fn kind(&self) -> SourceKind {
        SourceKind::Slice
    }
    fn label(&self) -> String {
        format!("{} (gap {}+{})", self.inner.label(), self.split, self.gap)
    }
    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if offset >= self.len() {
            return Ok(0);
        }
        let max = ((self.len() - offset) as usize).min(buf.len());
        if offset < self.split {
            let n = ((self.split - offset) as usize).min(max);
            return self.inner.read_at(offset, &mut buf[..n]);
        }
        self.inner.read_at(offset + self.gap, &mut buf[..max])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use er_core::MemorySource;

    #[test]
    fn skips_the_gap() {
        let src = MemorySource::new((0u8..20).collect());
        let g = GapSource::new(&src, 5, 10);
        assert_eq!(g.len(), 10);
        let mut b = [0u8; 10];
        g.read_exact_at(0, &mut b).unwrap();
        assert_eq!(b, [0, 1, 2, 3, 4, 15, 16, 17, 18, 19]);
        assert_eq!(g.physical(6), 16);
    }
}
