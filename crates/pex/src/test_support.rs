//! Test-only helpers shared by the reader's tests.

/// A tiny hand-built `.pex` writer, just enough to exercise the reader
/// end-to-end. Mirrors the on-disk layout field-for-field so the
/// round-trip pins the reader's read order. `big_endian` selects the
/// Skyrim dialect (BE magic + BE multi-byte fields); the magic itself is
/// always written little-endian regardless: the reader decodes it as a
/// little-endian word before it knows the byte order.
pub(crate) struct PexWriter {
    pub(crate) buf: Vec<u8>,
    pub(crate) strings: Vec<String>,
    big_endian: bool,
}

impl PexWriter {
    pub(crate) fn new() -> Self {
        Self {
            buf: Vec::new(),
            strings: Vec::new(),
            big_endian: false,
        }
    }
    pub(crate) fn new_be() -> Self {
        Self {
            buf: Vec::new(),
            strings: Vec::new(),
            big_endian: true,
        }
    }
    pub(crate) fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    pub(crate) fn u16(&mut self, v: u16) {
        let b = if self.big_endian {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        };
        self.buf.extend_from_slice(&b);
    }
    pub(crate) fn u32(&mut self, v: u32) {
        let b = if self.big_endian {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        };
        self.buf.extend_from_slice(&b);
    }
    pub(crate) fn i64(&mut self, v: i64) {
        let b = if self.big_endian {
            v.to_be_bytes()
        } else {
            v.to_le_bytes()
        };
        self.buf.extend_from_slice(&b);
    }
    /// Magic is always little-endian on disk regardless of dialect.
    pub(crate) fn magic(&mut self, v: u32) {
        self.buf.extend_from_slice(&v.to_le_bytes());
    }
    pub(crate) fn string(&mut self, s: &str) {
        self.u16(s.len() as u16);
        self.buf.extend_from_slice(s.as_bytes());
    }
    /// Intern a string and return its table index.
    pub(crate) fn intern(&mut self, s: &str) -> u16 {
        if let Some(i) = self.strings.iter().position(|x| x == s) {
            return i as u16;
        }
        self.strings.push(s.to_string());
        (self.strings.len() - 1) as u16
    }
    pub(crate) fn sidx(&mut self, s: &str) {
        let i = self.intern(s);
        self.u16(i);
    }
}
