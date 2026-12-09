//! `.tri` files contain FaceGen animated morph targets and their topology.
//!
//! `.tri` files carry animated face morphs (talk shapes, blinks,
//! emotion presets) keyed by string label. Format is significantly
//! richer than EGM and EGT. The speech reader consumes the named
//! difference morphs for classic Fallout and Skyrim heads. Stat targets and
//! additional TRI layouts stay outside this path (#3544).
//! See the [FaceGen SDK](https://facegen.com/dl/sdk/doc/manual/fileformats.html#tri).
//!
//! ## Header (FRTRI003)
//!
//! The SDK names the ten header words, in order:
//! `V, T, Q, LV, LS, X, ext, Md, Ms, K`. We keep those letters as the
//! field names and assert only the meanings the vanilla data pins
//! down — `V` matches headhuman.nif's vertex count, `T` its triangle
//! count, and `Q` (quad faces) is 0 on faces. The remaining letters
//! are stored verbatim; fabricating semantics for them was exactly
//! the pre-#4668 bug (X was being read as "modifier vertices", Md as
//! "uv coords", Ms as "quards", ext as "modifiers").
//!
//! ```text
//! struct Header {                  // 64 bytes read; body deferred
//!     magic: [u8; 8],              // "FRTRI003"
//!     V: u32, T: u32, Q: u32,
//!     LV: u32, LS: u32, X: u32,
//!     ext: u32, Md: u32, Ms: u32, K: u32,
//!     // 16 reserved bytes, then the body (vertices, faces, morphs)
//! }
//! ```
//!
//! Vanilla FNV `headhuman.tri` words (359 972 bytes):
//! `1211, 2294, 0, 0, 0, 1211, 1, 38, 8, 238` — V/T match
//! headhuman.nif's geometry exactly.

use crate::{read_u32_le, FaceGenError, SpeechRefusal};
use crate::lip::PHONEMES;

const TRI_MAGIC: &[u8; 8] = b"FRTRI003";
const HEADER_BYTES: usize = 64;

/// Parsed header of a `.tri` file. Fields carry the SDK's own letters (#4668).
#[derive(Debug, Clone)]
pub struct TriHeader {
    /// `V` — vertices in the base mesh (vanilla 1211).
    pub num_vertices: u32,
    /// `T` — triangles (vanilla 2294).
    pub num_triangles: u32,
    /// `Q` — quad faces; 0 on vanilla faces (tri-only).
    pub num_quads: u32,
    /// `LV` — SDK letter, meaning not pinned (vanilla 0).
    pub lv: u32,
    /// `LS` — SDK letter, meaning not pinned (vanilla 0).
    pub ls: u32,
    /// `X` — SDK letter, meaning not pinned (vanilla 1211).
    pub x: u32,
    /// `ext` — SDK letter, meaning not pinned (vanilla 1).
    pub ext: u32,
    /// `Md` — SDK letter, meaning not pinned (vanilla 38).
    pub md: u32,
    /// `Ms` — SDK letter, meaning not pinned (vanilla 8).
    pub ms: u32,
    /// `K` — SDK letter, meaning not pinned (vanilla 238).
    pub k: u32,
}

impl TriHeader {
    /// Parse the 64-byte `.tri` header. Body bytes (vertex /
    /// triangle / modifier tables) past the header are not consumed.
    pub fn parse(bytes: &[u8]) -> Result<Self, FaceGenError> {
        if bytes.len() < HEADER_BYTES {
            return Err(FaceGenError::Truncated {
                needed: HEADER_BYTES,
                offset: 0,
                file_len: bytes.len(),
            });
        }
        if &bytes[..8] != TRI_MAGIC {
            return Err(FaceGenError::BadMagic {
                expected: "FRTRI003",
                found: bytes[..8].to_vec(),
            });
        }

        // The ten SDK words, in order: V T Q LV LS X ext Md Ms K (#4668).
        let words: [u32; 10] = {
            let mut out = [0u32; 10];
            for (i, word) in out.iter_mut().enumerate() {
                *word = read_u32_le(bytes, 8 + i * 4)?;
            }
            out
        };
        let [num_vertices, num_triangles, num_quads, lv, ls, x, ext, md, ms, k] = words;

        Ok(Self {
            num_vertices,
            num_triangles,
            num_quads,
            lv,
            ls,
            x,
            ext,
            md,
            ms,
            k,
        })
    }
}

/// Triangle indices and the 16 named FaceGen speech morphs. Only the
/// difference targets are sampled. The stat-target tail is skipped.
pub struct TriSpeech {
    pub vertex_count: usize,
    pub indices: Vec<u32>,
    pub deltas: [Vec<[f32; 3]>; PHONEMES.len()],
}

impl TriSpeech {
    /// Read the triangle-only FRTRI003 layout used by Fallout and Skyrim heads. A file in another
    /// layout, or one whose morph table lacks any of the 16 phonemes, is
    /// [`SpeechRefusal::Unsupported`]: the vanilla mouth, tongue, teeth, brow and beard parts name
    /// only the phonemes that move them (13 such files in Fallout 3, #7890). One that is
    /// truncated, indexes past its vertices, names a phoneme twice or carries a non-finite target
    /// is [`SpeechRefusal::Defective`].
    pub fn parse(bytes: &[u8]) -> Result<Self, SpeechRefusal> {
        const TRUNCATED: SpeechRefusal = SpeechRefusal::Defective("truncated");
        let h = TriHeader::parse(bytes).map_err(|_| SpeechRefusal::Defective("not a FRTRI003 header"))?;
        if h.num_vertices == 0 || h.num_quads != 0 || h.lv != 0 || h.ls != 0
            || h.ext & !1 != 0
        {
            return Err(SpeechRefusal::Unsupported);
        }
        let vertex_count = h.num_vertices as usize;
        let triangle_bytes = (h.num_triangles as usize).checked_mul(12).ok_or(TRUNCATED)?;
        let positions = vertex_count.checked_add(h.k as usize).and_then(|n| n.checked_mul(12)).ok_or(TRUNCATED)?;
        let mut remaining = HEADER_BYTES.checked_add(positions).and_then(|at| bytes.get(at..)).ok_or(TRUNCATED)?;
        let triangles = take(&mut remaining, triangle_bytes).ok_or(TRUNCATED)?;
        let indices: Vec<_> = triangles.as_chunks::<4>().0.iter().copied()
            .map(u32::from_le_bytes).collect();
        if indices.iter().any(|&index| index >= h.num_vertices) {
            return Err(SpeechRefusal::Defective("a triangle indexes past the vertex table"));
        }
        if h.ext & 1 != 0 {
            if h.x == 0 {
                take(&mut remaining, vertex_count.checked_mul(8).ok_or(TRUNCATED)?).ok_or(TRUNCATED)?;
            } else {
                take(&mut remaining, (h.x as usize).checked_mul(8).ok_or(TRUNCATED)?).ok_or(TRUNCATED)?;
                take(&mut remaining, triangle_bytes).ok_or(TRUNCATED)?;
            }
        }

        let mut deltas: [Vec<[f32; 3]>; PHONEMES.len()] = std::array::from_fn(|_| Vec::new());
        let delta_bytes = vertex_count.checked_mul(6).ok_or(TRUNCATED)?;
        for _ in 0..h.md {
            let name_len = number(&mut remaining).ok_or(TRUNCATED)? as usize;
            let name = take(&mut remaining, name_len).ok_or(TRUNCATED)?
                .strip_suffix(&[0])
                .ok_or(SpeechRefusal::Defective("a morph name is not NUL-terminated"))?;
            let scale = f32::from_bits(number(&mut remaining).ok_or(TRUNCATED)?);
            let target = take(&mut remaining, delta_bytes).ok_or(TRUNCATED)?;
            let name = if name.eq_ignore_ascii_case(b"Eee") { b"Ee" } else { name };
            let Some(i) = PHONEMES.iter().position(|key| name.eq_ignore_ascii_case(key.as_bytes()))
            else { continue };
            if !deltas[i].is_empty() {
                return Err(SpeechRefusal::Defective("a phoneme is named twice"));
            }
            if !scale.is_finite() {
                return Err(SpeechRefusal::Defective("a speech target's scale is not finite"));
            }
            for delta in target.as_chunks::<6>().0 {
                let out = std::array::from_fn(|axis| {
                    let at = axis * 2;
                    f32::from(i16::from_le_bytes([delta[at], delta[at + 1]])) * scale
                });
                if out.iter().any(|v| !v.is_finite()) {
                    return Err(SpeechRefusal::Defective("a speech target's delta is not finite"));
                }
                deltas[i].push(out);
            }
        }
        if deltas.iter().any(Vec::is_empty) {
            return Err(SpeechRefusal::Unsupported);
        }
        Ok(Self { vertex_count, indices, deltas })
    }
}

fn take<'a>(remaining: &mut &'a [u8], count: usize) -> Option<&'a [u8]> {
    let (prefix, rest) = remaining.split_at_checked(count)?;
    *remaining = rest;
    Some(prefix)
}

fn number(remaining: &mut &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(take(remaining, 4)?.try_into().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synth_tri_header(words: [u32; 10]) -> Vec<u8> {
        let mut out = Vec::with_capacity(HEADER_BYTES);
        out.extend_from_slice(b"FRTRI003");
        for word in words {
            out.extend_from_slice(&word.to_le_bytes());
        }
        // The ten words end at byte 48; pad the remaining 16 header bytes.
        out.extend_from_slice(&[0u8; 16]);
        debug_assert_eq!(out.len(), HEADER_BYTES);
        out
    }

    /// The vanilla `headhuman.tri` header words, verbatim from the audit.
    const VANILLA_WORDS: [u32; 10] = [1211, 2294, 0, 0, 0, 1211, 1, 38, 8, 238];

    /// #4668 — the SDK field order is V T Q LV LS X ext Md Ms K, and the
    /// vanilla words must land in exactly those fields. The old parser
    /// read the same bytes but named them num_modifier_vertices (X),
    /// num_modifiers (ext), num_uv_coords (Md) and num_quads (Ms) —
    /// fabricated semantics, with the real Q/LV/LS/K words discarded.
    #[test]
    fn vanilla_words_land_in_the_sdk_order() {
        let bytes = synth_tri_header(VANILLA_WORDS);
        let hdr = TriHeader::parse(&bytes).expect("parse");
        assert_eq!(hdr.num_vertices, 1211);
        assert_eq!(hdr.num_triangles, 2294);
        assert_eq!(hdr.num_quads, 0);
        assert_eq!(hdr.lv, 0);
        assert_eq!(hdr.ls, 0);
        assert_eq!(hdr.x, 1211);
        assert_eq!(hdr.ext, 1);
        assert_eq!(hdr.md, 38);
        assert_eq!(hdr.ms, 8);
        assert_eq!(hdr.k, 238);
    }

    #[test]
    fn rejects_bad_magic() {
        let mut bytes = synth_tri_header([2, 2, 0, 0, 0, 2, 1, 8, 0, 238]);
        bytes[0] = b'Z';
        let err = TriHeader::parse(&bytes).unwrap_err();
        assert!(matches!(err, FaceGenError::BadMagic { .. }));
    }

    #[test]
    fn rejects_truncated() {
        let bytes = vec![0u8; 32];
        let err = TriHeader::parse(&bytes).unwrap_err();
        assert!(matches!(err, FaceGenError::Truncated { .. }));
    }

    /// A three-vertex, one-triangle FRTRI003 file with one difference morph per name.
    fn synth_speech_tri(names: &[&str], quads: u32) -> Vec<u8> {
        let mut out = synth_tri_header([3, 1, quads, 0, 0, 0, 0, names.len() as u32, 0, 0]);
        out.extend_from_slice(&[0u8; 3 * 12]);
        for index in [0u32, 1, 2] {
            out.extend_from_slice(&index.to_le_bytes());
        }
        for name in names {
            out.extend_from_slice(&(name.len() as u32 + 1).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.push(0);
            out.extend_from_slice(&1.0f32.to_le_bytes());
            out.extend_from_slice(&[0u8; 3 * 6]);
        }
        out
    }

    /// #7889 — a file in another layout, or without all 16 phonemes in its morph table, is not a
    /// head's speech file and its caller stays quiet; truncated bytes are defective.
    #[test]
    fn refusals_tell_a_non_speech_file_from_a_defective_one() {
        assert!(TriSpeech::parse(&synth_speech_tri(&PHONEMES, 0)).is_ok());
        assert_eq!(TriSpeech::parse(&synth_speech_tri(&["Smile", "Brow"], 0)).err(), Some(SpeechRefusal::Unsupported));
        assert_eq!(TriSpeech::parse(&synth_speech_tri(&PHONEMES, 1)).err(), Some(SpeechRefusal::Unsupported));

        let all = synth_speech_tri(&PHONEMES, 0);
        assert!(matches!(TriSpeech::parse(&all[..all.len() - 1]), Err(SpeechRefusal::Defective(_))));
        assert_eq!(TriSpeech::parse(&synth_speech_tri(&PHONEMES[1..], 0)).err(), Some(SpeechRefusal::Unsupported), "a mouth part");
        let mut twice = PHONEMES.to_vec();
        twice.push("Aah");
        assert!(matches!(TriSpeech::parse(&synth_speech_tri(&twice, 0)), Err(SpeechRefusal::Defective(_))));
    }
}
