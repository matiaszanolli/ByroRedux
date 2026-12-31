//! Oblivion bitmap fonts: `.fnt` metrics + `.tex` glyph atlas.
//!
//! Binary layout (reverse-engineered against the five vanilla fonts in
//! `Oblivion - Misc.bsa`; all five are exactly 14 632 bytes, which pins
//! the glyph table at 256 × 56 bytes after a 296-byte header):
//!
//! ```text
//! offset  size  field
//! 0       4     f32  point size (28.0 for Kingthings Regular)
//! 4       4     u32  version (1)
//! 8       4     u32  texture count (1)
//! 12      284   char texture name ("Kingthings_Regular_0_Lod_A"),
//!               NUL-padded — 296-byte header total
//! 296     56×256 glyph records, 14 f32s each:
//!   [0]  left bearing (0 across the vanilla corpus)
//!   [1]  u0 (atlas left edge, as a fraction of the atlas width)
//!   [2]  v0 (atlas top edge, top-down V)
//!   [3]  u1
//!   [4]  v0 (corner repetition; [1]==[5], [2]==[4], [3]==[7], [6]==[8])
//!   [5]  u0
//!   [6]  v1
//!   [7]  u1
//!   [8]  v1
//!   [9]  glyph width, texels
//!   [10] glyph height, texels
//!   [11] left kerning: pen offset before the glyph (0 across the corpus)
//!   [12] right kerning: pen offset after the glyph (−1 / −3 / −4 per font for
//!        inked glyphs, the glow's overlap; the space glyph's whole advance)
//!   [13] ascent: the glyph's top above the baseline (cap height for `D`,
//!        x-height for `o`, ~10 for `.`)
//! ```
//!
//! #6666: the pen advances `[11] + width + [12]` and a glyph's top sits
//! `point size − ascent` below the line's top — OpenMW reads the same
//! record (`GlyphInfo { …, width, height, kerningLeft, kerningRight,
//! ascent }`, `advance = width + kerningRight`, bearing `(kerningLeft,
//! fontSize − ascent)`), and the vanilla Oblivion and New Vegas fonts carry
//! it unchanged. An earlier reading took [13] for the advance and [12] for
//! a y offset, which spaced text by ascent and set every glyph on its top.
//!
//! The companion `.tex` is `u32 width, u32 height, width*height*4` raw
//! RGBA — white glyph ink on transparent, tinted at draw time by the
//! text tile's red/green/blue traits (see [`crate::raster`]).

use crate::tex::Rgba8;

/// Header size before the glyph table.
const HEADER_LEN: usize = 296;
/// Glyph record size (14 f32s).
const GLYPH_LEN: usize = 56;
/// Glyphs per font — the full extended-ASCII page, fixed-size table.
const GLYPH_COUNT: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    /// Atlas rectangle in texel space (top-down V).
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
    /// Inked size in texels.
    pub width: f32,
    pub height: f32,
    /// Horizontal pen advance in texels (left kerning + width + right kerning).
    pub advance: f32,
    /// Horizontal draw offset from the pen (the left kerning).
    pub x_offset: f32,
    /// Vertical draw offset from the line's top (point size − ascent).
    pub y_offset: f32,
    /// Whether the glyph has any ink (false for space/control chars).
    pub inked: bool,
}

#[derive(Debug, Clone)]
pub struct Font {
    pub point_size: f32,
    pub texture_name: String,
    pub glyphs: Vec<Glyph>,
    /// Glyph atlas, decoded from the companion `.tex`.
    pub atlas: Rgba8,
}

impl Font {
    /// Parse a `.fnt` and its companion `.tex` bytes.
    pub fn parse(fnt: &[u8], tex: &[u8]) -> Result<Self, FontError> {
        if fnt.len() < HEADER_LEN {
            return Err(FontError::TruncatedHeader(fnt.len()));
        }
        let point_size = f32::from_le_bytes(fnt[0..4].try_into().unwrap());
        let name_end = fnt[12..HEADER_LEN]
            .iter()
            .position(|&b| b == 0)
            .map(|p| 12 + p)
            .unwrap_or(HEADER_LEN);
        let texture_name = String::from_utf8_lossy(&fnt[12..name_end]).to_string();
        // Oblivion atlases are `.tex` (raw u32-header RGBA); FO3/FNV ship
        // both, so fall back to DDS when the `.tex` candidate is absent.
        let atlas = Rgba8::parse_font_tex(tex)
            .or_else(|e| Rgba8::decode_dds(tex).ok_or(e))
            .map_err(FontError::BadAtlas)?;

        let expect = HEADER_LEN + GLYPH_COUNT * GLYPH_LEN;
        if fnt.len() < expect {
            return Err(FontError::TruncatedGlyphTable {
                have: fnt.len(),
                expect,
            });
        }
        let mut glyphs = Vec::with_capacity(GLYPH_COUNT);
        for c in 0..GLYPH_COUNT {
            let base = HEADER_LEN + c * GLYPH_LEN;
            let f = |i: usize| {
                f32::from_le_bytes(fnt[base + i * 4..base + i * 4 + 4].try_into().unwrap())
            };
            // #6994 — x before y: the rect these read is the glyph's padded cell in
            // every vanilla Oblivion, FO3 and FNV font (`clean_glyph_rects` in the
            // corpus tests), and its texel extent equals [9] x [10].
            let u0 = f(1);
            let v0 = f(2);
            let u1 = f(3);
            let v1 = f(6);
            let width = f(9);
            let height = f(10);
            let (kerning_left, kerning_right, ascent) = (f(11), f(12), f(13));
            let inked = width > 0.0 && height > 0.0;
            glyphs.push(Glyph {
                u0,
                v0,
                u1,
                v1,
                width,
                height,
                advance: kerning_left + width + kerning_right,
                x_offset: kerning_left,
                y_offset: if inked { point_size - ascent } else { 0.0 },
                inked,
            });
        }
        Ok(Self {
            point_size,
            texture_name,
            glyphs,
            atlas,
        })
    }

    pub fn glyph(&self, ch: u8) -> &Glyph {
        &self.glyphs[ch as usize]
    }

    /// Measured advance width of `text` in texels.
    pub fn measure_width(&self, text: &str) -> f32 {
        let mut w = 0.0;
        for &b in text.as_bytes() {
            w += self.glyph(b).advance;
        }
        w
    }

    /// Line height: the authored point size doubles as the row pitch
    /// (28 pt font, 28 px rows in the HUD's authored coordinates).
    pub fn line_height(&self) -> f32 {
        self.point_size
    }

    /// The tallest glyph picture in the font — what a one-line text tile
    /// measures high in the original (fonts.md §3.1). Not the point size:
    /// font 6 is 34 pt but its tallest glyph is 38 units high.
    pub fn tallest_glyph_height(&self) -> f32 {
        self.glyphs.iter().map(|g| g.height).fold(0.0, f32::max)
    }
}

/// Per-font line pitch in interface units (fonts.md §3.1, NVForever
/// `tiles/draw.rs::line_pitch`). One number per vanilla slot 1–8; any
/// other slot (including 9) falls back to the font's point size.
///
/// Observed values: 31, 35, 32, 36, 25, 38, 38, 52 for fonts 1–8.
/// For fonts 2, 3, 6 and 7 this is not the file's point size, which is
/// why the engine must not use `point_size` as the row pitch.
pub fn line_pitch(font_number: u8, font: &Font) -> f32 {
    match font_number {
        1 => 31.0,
        2 => 35.0,
        3 => 32.0,
        4 => 36.0,
        5 => 25.0,
        6 | 7 => 38.0,
        8 => 52.0,
        _ => font.point_size,
    }
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum FontError {
    #[error("fnt header truncated: {0} bytes")]
    TruncatedHeader(usize),
    #[error("fnt glyph table truncated: {have} of {expect} bytes")]
    TruncatedGlyphTable { have: usize, expect: usize },
    #[error("glyph atlas unusable: {0:?}")]
    BadAtlas(crate::tex::TexError),
}
