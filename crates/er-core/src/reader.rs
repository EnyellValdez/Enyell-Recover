//! Buffered forward reader over a [`BlockSource`], bounded by a hard limit.
//!
//! Format parsers use it to walk structures (segments, chunks, boxes…) without ever
//! reading beyond `start + limit` or the end of the source.

use crate::{BlockSource, Result};

pub struct StreamReader<'a> {
    src: &'a dyn BlockSource,
    pos: u64,
    end: u64,
    buf: Vec<u8>,
    buf_start: u64,
    buf_len: usize,
}

impl<'a> StreamReader<'a> {
    pub const DEFAULT_BUFFER: usize = 64 * 1024;

    /// Reader positioned at `start`, allowed to read at most `limit` bytes.
    pub fn new(src: &'a dyn BlockSource, start: u64, limit: u64) -> Self {
        Self::with_buffer(src, start, limit, Self::DEFAULT_BUFFER)
    }

    pub fn with_buffer(src: &'a dyn BlockSource, start: u64, limit: u64, buffer: usize) -> Self {
        let end = start.saturating_add(limit).min(src.len());
        Self {
            src,
            pos: start,
            end,
            buf: vec![0u8; buffer.max(16)],
            buf_start: 0,
            buf_len: 0,
        }
    }

    /// Absolute position in the source.
    pub fn position(&self) -> u64 {
        self.pos
    }

    /// Absolute exclusive limit.
    pub fn end(&self) -> u64 {
        self.end
    }

    pub fn remaining(&self) -> u64 {
        self.end.saturating_sub(self.pos)
    }

    /// `true` when the limit is the end of the source (not an artificial cap).
    pub fn limit_is_source_end(&self) -> bool {
        self.end == self.src.len()
    }

    pub fn seek(&mut self, pos: u64) {
        self.pos = pos;
    }

    /// Advances `n` bytes. Returns `false` (without moving) if that would pass the limit.
    pub fn skip(&mut self, n: u64) -> bool {
        match self.pos.checked_add(n) {
            Some(p) if p <= self.end => {
                self.pos = p;
                true
            }
            _ => false,
        }
    }

    /// Makes sure `pos` is inside the buffer. Returns `false` at the limit.
    fn fill(&mut self) -> Result<bool> {
        if self.pos >= self.end {
            return Ok(false);
        }
        if self.pos >= self.buf_start && self.pos < self.buf_start + self.buf_len as u64 {
            return Ok(true);
        }
        let want = (self.end - self.pos).min(self.buf.len() as u64) as usize;
        let n = self.src.read_at(self.pos, &mut self.buf[..want])?;
        self.buf_start = self.pos;
        self.buf_len = n;
        Ok(n > 0)
    }

    fn buffered(&self) -> &[u8] {
        let off = (self.pos - self.buf_start) as usize;
        &self.buf[off..self.buf_len]
    }

    pub fn read_u8(&mut self) -> Result<Option<u8>> {
        if !self.fill()? {
            return Ok(None);
        }
        let b = self.buffered()[0];
        self.pos += 1;
        Ok(Some(b))
    }

    /// Fills `out` completely. Returns `false` if the limit is reached first
    /// (position is then unspecified).
    pub fn read_exact(&mut self, out: &mut [u8]) -> Result<bool> {
        if (out.len() as u64) > self.remaining() {
            return Ok(false);
        }
        let mut done = 0;
        while done < out.len() {
            if !self.fill()? {
                return Ok(false);
            }
            let avail = self.buffered();
            let n = avail.len().min(out.len() - done);
            out[done..done + n].copy_from_slice(&avail[..n]);
            done += n;
            self.pos += n as u64;
        }
        Ok(true)
    }

    pub fn read_u16_be(&mut self) -> Result<Option<u16>> {
        let mut b = [0u8; 2];
        Ok(self.read_exact(&mut b)?.then(|| u16::from_be_bytes(b)))
    }

    pub fn read_u16_le(&mut self) -> Result<Option<u16>> {
        let mut b = [0u8; 2];
        Ok(self.read_exact(&mut b)?.then(|| u16::from_le_bytes(b)))
    }

    pub fn read_u32_be(&mut self) -> Result<Option<u32>> {
        let mut b = [0u8; 4];
        Ok(self.read_exact(&mut b)?.then(|| u32::from_be_bytes(b)))
    }

    pub fn read_u32_le(&mut self) -> Result<Option<u32>> {
        let mut b = [0u8; 4];
        Ok(self.read_exact(&mut b)?.then(|| u32::from_le_bytes(b)))
    }

    pub fn read_u64_be(&mut self) -> Result<Option<u64>> {
        let mut b = [0u8; 8];
        Ok(self.read_exact(&mut b)?.then(|| u64::from_be_bytes(b)))
    }

    pub fn read_u64_le(&mut self) -> Result<Option<u64>> {
        let mut b = [0u8; 8];
        Ok(self.read_exact(&mut b)?.then(|| u64::from_le_bytes(b)))
    }

    /// Searches forward for `pattern`, starting at the current position.
    /// On success the reader is positioned *at* the match and its absolute offset is returned.
    /// On failure the reader is positioned at the limit.
    pub fn find(&mut self, pattern: &[u8]) -> Result<Option<u64>> {
        assert!(!pattern.is_empty(), "empty search pattern");
        let plen = pattern.len() as u64;
        loop {
            if !self.fill()? {
                return Ok(None);
            }
            let window_start = self.pos;
            let window = self.buffered();
            let wlen = window.len();
            let mut from = 0usize;
            while let Some(i) = memchr::memchr(pattern[0], &window[from..]) {
                let idx = from + i;
                let abs = window_start + idx as u64;
                if abs + plen > self.end {
                    self.pos = self.end;
                    return Ok(None);
                }
                let matched = if idx + pattern.len() <= wlen {
                    &window[idx..idx + pattern.len()] == pattern
                } else {
                    let mut tmp = vec![0u8; pattern.len()];
                    self.src.read_exact_at(abs, &mut tmp).is_ok() && tmp == pattern
                };
                if matched {
                    self.pos = abs;
                    return Ok(Some(abs));
                }
                from = idx + 1;
            }
            self.pos = window_start + wlen as u64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemorySource;

    #[test]
    fn reads_and_limits() {
        let src = MemorySource::new((0u8..=255).collect());
        let mut r = StreamReader::with_buffer(&src, 10, 20, 16);
        assert_eq!(r.read_u8().unwrap(), Some(10));
        assert_eq!(r.read_u16_be().unwrap(), Some(0x0B0C));
        let mut b = [0u8; 17];
        assert!(r.read_exact(&mut b).unwrap());
        assert_eq!(b[16], 29);
        assert_eq!(r.read_u8().unwrap(), None);
        assert!(!r.skip(1));
    }

    #[test]
    fn find_across_buffer_boundary() {
        let mut data = vec![0u8; 100];
        data[30..34].copy_from_slice(b"%EOF");
        data[70..74].copy_from_slice(b"%EOF");
        let src = MemorySource::new(data);
        let mut r = StreamReader::with_buffer(&src, 0, 100, 16);
        assert_eq!(r.find(b"%EOF").unwrap(), Some(30));
        r.skip(1);
        assert_eq!(r.find(b"%EOF").unwrap(), Some(70));
        r.skip(1);
        assert_eq!(r.find(b"%EOF").unwrap(), None);
    }

    #[test]
    fn find_respects_limit() {
        let mut data = vec![0u8; 64];
        data[40..44].copy_from_slice(b"ABCD");
        let src = MemorySource::new(data);
        let mut r = StreamReader::new(&src, 0, 42);
        assert_eq!(r.find(b"ABCD").unwrap(), None);
    }
}
