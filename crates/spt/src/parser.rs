//! The `.spt` reader: after the magic header, `(u32 tag, payload)` pairs to
//! the end of the file, each payload sized by [`crate::tag::dispatch_tag`].
//!
//! There is one walk. [`walk`] yields the tags as they sit in the file (the
//! corpus census reads these), and [`parse_spt`] decodes the same walk into
//! an [`SptScene`].
//!
//! ## Stopping short
//!
//! All 159 vanilla files walk to exactly their last byte. A file that does
//! not — a tag or section the table lacks, which mod content may carry, a
//! payload cut off, or an absurd count — stops with a [`WalkStop`] naming
//! the tag and offset (TREE-DEC-010). Everything read before it is kept, so
//! a truncated parse is never silent and never all or nothing.

use crate::scene::{SptScene, SptValue, TagEntry};
use crate::stream::SptStream;
use crate::tag::{SptTagKind, dispatch_tag};
use crate::version::MAGIC_HEAD;
use std::fmt;
use std::io;

/// Largest string or array payload the walk accepts. The corpus tops out at a
/// few hundred bytes; the cap stops a corrupt count from allocating.
const MAX_PAYLOAD: usize = 64 * 1024;

/// One tag as it sits in the file. `payload` excludes the tag word; for
/// strings and arrays it includes the leading count.
#[derive(Debug, Clone, Copy)]
pub struct Item<'a> {
    pub tag: u32,
    pub offset: usize,
    pub payload: &'a [u8],
}

impl Item<'_> {
    /// The `index`th little-endian word of the payload.
    pub fn word(&self, index: usize) -> Option<u32> {
        let at = index * 4;
        let b = self.payload.get(at..at + 4)?;
        Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A string payload, without its leading count.
    pub fn text(&self) -> std::borrow::Cow<'_, str> {
        String::from_utf8_lossy(self.payload.get(4..).unwrap_or_default())
    }

    /// The floats after the first `skip` words.
    pub(crate) fn floats(&self, skip: usize) -> impl Iterator<Item = f32> + '_ {
        (skip..self.payload.len() / 4).filter_map(|i| self.word(i).map(f32::from_bits))
    }

    /// The texture quads of an array payload (10002–10004), each as the
    /// smallest and largest of its four coordinate pairs:
    /// `[u0, v0, u1, v1]`.
    pub fn quad_bounds(&self) -> Vec<[f32; 4]> {
        let values: Vec<f32> = self.floats(1).collect();
        values
            .as_chunks::<8>()
            .0
            .iter()
            .map(|q| {
                let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                for pair in q.as_chunks::<2>().0 {
                    for axis in 0..2 {
                        b[axis] = b[axis].min(pair[axis]);
                        b[axis + 2] = b[axis + 2].max(pair[axis]);
                    }
                }
                b
            })
            .collect()
    }

    /// The decoded value, by the tag's shape. The walk has already sized the
    /// payload to that shape.
    fn value(&self, kind: SptTagKind) -> SptValue {
        let float = |i| self.word(i).map_or(0.0, f32::from_bits);
        match kind {
            SptTagKind::Bare | SptTagKind::Unknown => SptValue::Bare,
            SptTagKind::U8 => SptValue::U8(self.payload.first().copied().unwrap_or(0)),
            SptTagKind::U32 => SptValue::U32(self.word(0).unwrap_or(0)),
            SptTagKind::Vec3 => SptValue::Vec3([float(0), float(1), float(2)]),
            SptTagKind::FixedBytes(_) => SptValue::Fixed(self.payload.to_vec()),
            SptTagKind::String => SptValue::String(self.text().into_owned()),
            SptTagKind::ArrayBytes { stride } => SptValue::ArrayBytes {
                stride,
                count: self.word(0).unwrap_or(0),
                bytes: self.payload.get(4..).unwrap_or_default().to_vec(),
            },
        }
    }
}

/// Why a walk could not continue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    /// The tag is not in the table.
    UnknownTag,
    /// Fewer than four bytes remained where a tag word should be.
    TrailingBytes,
    /// A string or array ends before its count.
    TruncatedCount,
    /// A string or array count asks for more than the payload cap.
    CountOverCap,
    /// The payload runs past the end of the file.
    PayloadPastEnd,
}

/// Where a walk stopped short of the end of the file, and why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalkStop {
    /// Offset of the tag word that could not be read through.
    pub offset: usize,
    /// `None` when there was no whole tag word to read.
    pub tag: Option<u32>,
    pub reason: StopReason,
}

impl fmt::Display for WalkStop {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let why = match self.reason {
            StopReason::UnknownTag => "unknown tag",
            StopReason::TrailingBytes => "trailing bytes",
            StopReason::TruncatedCount => "truncated count",
            StopReason::CountOverCap => "count over the cap",
            StopReason::PayloadPastEnd => "payload runs past the end of the file",
        };
        match self.tag {
            Some(tag) => write!(f, "{why} at tag {tag} (byte {})", self.offset),
            None => write!(f, "{why} at byte {}", self.offset),
        }
    }
}

/// The result of [`walk`].
#[derive(Debug, Clone, Default)]
pub struct Walk<'a> {
    pub items: Vec<Item<'a>>,
    /// `None` when the last payload ended on the last byte.
    pub stop: Option<WalkStop>,
}

impl<'a> Walk<'a> {
    /// The items of a walk that reached the end of the file.
    pub fn complete(self) -> Result<Vec<Item<'a>>, WalkStop> {
        match self.stop {
            None => Ok(self.items),
            Some(stop) => Err(stop),
        }
    }
}

/// Walk `bytes` from their first byte. The magic header is itself tag 1000
/// holding a string, so a whole file walks from offset 0.
pub fn walk(bytes: &[u8]) -> Walk<'_> {
    let mut stream = SptStream::new(bytes);
    let mut items = Vec::new();
    while !stream.is_eof() {
        match read_item(&mut stream) {
            Ok(item) => items.push(item),
            Err(stop) => {
                return Walk {
                    items,
                    stop: Some(stop),
                };
            }
        }
    }
    Walk { items, stop: None }
}

fn read_item<'a>(stream: &mut SptStream<'a>) -> Result<Item<'a>, WalkStop> {
    let offset = stream.position();
    let fail = |tag, reason| WalkStop {
        offset,
        tag,
        reason,
    };
    let tag = stream
        .read_u32_le()
        .map_err(|_| fail(None, StopReason::TrailingBytes))?;
    let length = match dispatch_tag(tag) {
        SptTagKind::Bare => 0,
        SptTagKind::U8 => 1,
        SptTagKind::U32 => 4,
        SptTagKind::Vec3 => 12,
        SptTagKind::FixedBytes(n) => usize::from(n),
        kind @ (SptTagKind::String | SptTagKind::ArrayBytes { .. }) => {
            let stride = match kind {
                SptTagKind::ArrayBytes { stride } => usize::from(stride),
                _ => 1,
            };
            let count = stream
                .peek_u32_le()
                .ok_or_else(|| fail(Some(tag), StopReason::TruncatedCount))?;
            (count as usize)
                .checked_mul(stride)
                .filter(|n| *n <= MAX_PAYLOAD)
                .ok_or_else(|| fail(Some(tag), StopReason::CountOverCap))?
                + 4
        }
        SptTagKind::Unknown => return Err(fail(Some(tag), StopReason::UnknownTag)),
    };
    let payload = stream
        .read_bytes(length)
        .map_err(|_| fail(Some(tag), StopReason::PayloadPastEnd))?;
    Ok(Item {
        tag,
        offset,
        payload,
    })
}

/// Parse a `.spt` byte stream into an [`SptScene`].
///
/// The only error is a missing magic header (`InvalidData`). A walk that
/// stops short returns what it read, with [`SptScene::stop`] set.
pub fn parse_spt(bytes: &[u8]) -> io::Result<SptScene> {
    if !bytes.starts_with(MAGIC_HEAD) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "spt magic header missing — file does not begin with `__IdvSpt_02_` signature",
        ));
    }
    let walked = walk(bytes);
    // The first item is the magic header itself.
    let entries = walked
        .items
        .iter()
        .skip(1)
        .map(|item| TagEntry {
            tag: item.tag,
            value: item.value(dispatch_tag(item.tag)),
            offset: item.offset,
        })
        .collect();
    Ok(SptScene {
        entries,
        stop: walked.stop,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(out: &mut Vec<u8>, v: u32) {
        out.extend_from_slice(&v.to_le_bytes());
    }

    fn string(out: &mut Vec<u8>, tag: u32, text: &str) {
        word(out, tag);
        word(out, text.len() as u32);
        out.extend_from_slice(text.as_bytes());
    }

    /// Magic plus one of each shape, ending on the last byte.
    fn every_shape() -> Vec<u8> {
        let mut b = MAGIC_HEAD.to_vec();
        word(&mut b, 1001);
        word(&mut b, 2002);
        b.push(0x42);
        word(&mut b, 2001);
        word(&mut b, 1100.0f32.to_bits());
        word(&mut b, 4001);
        for v in [1.0f32, 2.0, 3.0] {
            word(&mut b, v.to_bits());
        }
        word(&mut b, 8003);
        b.extend_from_slice(&[7; 52]);
        string(&mut b, 2000, "trees/oak/bark.dds");
        word(&mut b, 10002);
        word(&mut b, 1);
        b.extend_from_slice(&[0; 32]);
        b
    }

    #[test]
    fn every_shape_walks_to_the_last_byte_and_decodes() {
        let bytes = every_shape();
        let scene = parse_spt(&bytes).expect("parses");
        assert_eq!(scene.stop, None);
        let values: Vec<_> = scene.entries.iter().map(|e| (e.tag, &e.value)).collect();
        assert_eq!(values[0], (1001, &SptValue::Bare));
        assert_eq!(values[1], (2002, &SptValue::U8(0x42)));
        assert_eq!(scene.entries[2].value.as_f32(), Some(1100.0));
        assert_eq!(values[3], (4001, &SptValue::Vec3([1.0, 2.0, 3.0])));
        assert_eq!(values[4], (8003, &SptValue::Fixed(vec![7; 52])));
        assert_eq!(scene.bark_textures(), ["trees/oak/bark.dds"]);
        assert_eq!(
            values[6],
            (
                10002,
                &SptValue::ArrayBytes {
                    stride: 32,
                    count: 1,
                    bytes: vec![0; 32]
                }
            )
        );
        assert_eq!(scene.entries.len(), 7, "the magic header is not an entry");
    }

    #[test]
    fn a_missing_magic_header_is_the_only_error() {
        let err = parse_spt(&[0xDE, 0xAD, 0xBE, 0xEF]).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        let scene = parse_spt(MAGIC_HEAD).expect("bare magic parses");
        assert!(scene.entries.is_empty());
        assert_eq!(scene.stop, None);
    }

    /// TREE-DEC-010: each way of stopping names the tag and keeps what was
    /// read. Four of these used to discard the whole scene.
    #[test]
    fn a_walk_that_stops_names_the_tag_and_keeps_what_it_read() {
        let mut good = MAGIC_HEAD.to_vec();
        string(&mut good, 2000, "bark.dds");
        let at = good.len();
        let stopped = |rest: &[u8]| {
            let mut bytes = good.clone();
            bytes.extend_from_slice(rest);
            let scene = parse_spt(&bytes).expect("never an error after the magic");
            assert_eq!(scene.bark_textures(), ["bark.dds"]);
            scene.stop.expect("stopped")
        };
        let tag_then = |tag: u32, rest: &[u8]| [&tag.to_le_bytes()[..], rest].concat();
        for (bytes, tag, reason) in [
            // A later-version section.
            (
                tag_then(23002, &[0; 8]),
                Some(23002),
                StopReason::UnknownTag,
            ),
            (tag_then(2005, &[0]), Some(2005), StopReason::PayloadPastEnd),
            (
                tag_then(10002, &u32::MAX.to_le_bytes()),
                Some(10002),
                StopReason::CountOverCap,
            ),
            (
                tag_then(2000, &[1, 0]),
                Some(2000),
                StopReason::TruncatedCount,
            ),
            (
                tag_then(2000, &100u32.to_le_bytes()),
                Some(2000),
                StopReason::PayloadPastEnd,
            ),
            (vec![1, 2], None, StopReason::TrailingBytes),
        ] {
            let want = WalkStop {
                offset: at,
                tag,
                reason,
            };
            assert_eq!(stopped(&bytes), want);
        }
        assert_eq!(
            stopped(&tag_then(23002, &[])).to_string(),
            format!("unknown tag at tag 23002 (byte {at})")
        );
    }

    /// Tag 13005 is an ordinary counted string: a curve in all 159 vanilla
    /// files. An empty one reads the same way, so the tag after it is found
    /// either way (the old reader guessed per instance, #999 / #1822 / #3531).
    #[test]
    fn tag_13005_is_a_counted_string_whether_empty_or_not() {
        for text in ["", "BezierSpline 0 1 0 { 1 0 1 1 0 0.1 }"] {
            let mut bytes = MAGIC_HEAD.to_vec();
            string(&mut bytes, 13005, text);
            word(&mut bytes, 13006);
            word(&mut bytes, 7);
            let scene = parse_spt(&bytes).expect("parses");
            assert_eq!(scene.stop, None);
            assert_eq!(scene.entries[0].value.as_str(), Some(text));
            assert_eq!(scene.entries[1].value, SptValue::U32(7));
        }
    }

    #[test]
    fn quad_bounds_cover_each_set_of_four_corners() {
        let mut b = Vec::new();
        word(&mut b, 10002);
        word(&mut b, 2);
        for v in [
            1.0f32, 0.5, 0.0, 0.5, 0.0, 0.0, 1.0, 0.0, // top half
            0.5, 1.0, 0.25, 1.0, 0.25, 0.5, 0.5, 0.5,
        ] {
            word(&mut b, v.to_bits());
        }
        let items = walk(&b).complete().expect("walks");
        assert_eq!(
            items[0].quad_bounds(),
            [[0.0, 0.0, 1.0, 0.5], [0.25, 0.5, 0.5, 1.0]]
        );
    }
}
