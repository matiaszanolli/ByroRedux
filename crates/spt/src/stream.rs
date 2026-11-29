//! Tiny little-endian byte reader for the `.spt` parser.
//!
//! Mirrors the surface of `byroredux_nif::stream::NifStream` but
//! without the version-aware string handling — `.spt` is a single
//! version (every file ships `__IdvSpt_02_`), so the readers here
//! are unconditional.
//!
//! Position-overrun is reported as an `UnexpectedEof` error rather than a
//! panic; the walk turns it into a [`crate::parser::WalkStop`].

use std::io;

/// Cursor over a `.spt` byte slice with explicit overrun checking.
pub struct SptStream<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> SptStream<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }

    /// Current byte offset.
    pub fn position(&self) -> usize {
        self.pos
    }

    /// Total stream length.
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Whether the underlying byte buffer is empty.
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// Number of bytes left to read.
    pub fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }

    /// True at end-of-stream (no more bytes available).
    pub fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    /// Read `n` bytes verbatim. Returns `UnexpectedEof` if the
    /// stream doesn't have that many bytes left.
    pub fn read_bytes(&mut self, n: usize) -> io::Result<&'a [u8]> {
        if self.remaining() < n {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                format!(
                    "spt stream: requested {n} bytes at offset {} but only {} remain",
                    self.pos,
                    self.remaining(),
                ),
            ));
        }
        let out = &self.bytes[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    pub fn read_u32_le(&mut self) -> io::Result<u32> {
        let b = self.read_bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Peek the next 4 bytes as a u32 without advancing.
    pub fn peek_u32_le(&self) -> Option<u32> {
        if self.remaining() < 4 {
            return None;
        }
        let s = self.pos;
        Some(u32::from_le_bytes([
            self.bytes[s],
            self.bytes[s + 1],
            self.bytes[s + 2],
            self.bytes[s + 3],
        ]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_u32_advances_cursor() {
        let bytes = [0xEA, 0x03, 0x00, 0x00, 0x42, 0x00];
        let mut s = SptStream::new(&bytes);
        assert_eq!(s.read_u32_le().unwrap(), 1002);
        assert_eq!(s.position(), 4);
        assert_eq!(s.read_bytes(1).unwrap(), [0x42]);
    }

    #[test]
    fn underflow_reports_unexpected_eof() {
        let bytes = [0x01, 0x02];
        let mut s = SptStream::new(&bytes);
        let err = s.read_u32_le().unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);
    }

    #[test]
    fn peek_u32_le_does_not_advance() {
        let bytes = [0xEA, 0x03, 0x00, 0x00];
        let s = SptStream::new(&bytes);
        assert_eq!(s.peek_u32_le(), Some(1002));
        assert_eq!(s.position(), 0);
    }
}
