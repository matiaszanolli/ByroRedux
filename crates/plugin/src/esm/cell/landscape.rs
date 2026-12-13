//! Landscape (LAND) record types, extracted from ../mod.rs (#5805
//! type-hub split).
//!
//! Types: `TerrainTextureLayer`, `TerrainQuadrant`, `LandscapeData`,
//! `StoredLandscape`, `LandscapeTextureHavok`.

use std::borrow::Cow;
use std::sync::Arc;

use crate::esm::reader::{FormIdRemap, split_record_payload};

/// An LTEX record's Havok data (#6048): what physics knows about ground
/// painted with this texture. Layouts per xEdit `wbDefinitions*.pas`:
///
/// - Oblivion / FO3 / FNV — `HNAM` = `u8` Material Type, `u8` Friction,
///   `u8` Restitution. The material is the game's Havok material enum,
///   the same `OB_HAV_MAT_*` / `FO_HAV_MAT_*` value a NIF `bhk` shape
///   stores (0 Stone, 2 Dirt, 4 Grass, 14 Snow, FO3 18 Sand, …).
/// - Skyrim / FO4 — `MNAM` = a `MATT` FormID (the material), `HNAM` =
///   `u8` Friction, `u8` Restitution.
///
/// Friction and restitution are kept as authored and not translated: no
/// source states the scale the engine applies to turn them into Havok
/// coefficients. The base masters hardly vary them from one texture to the
/// next: Oblivion, FO3 and FNV author 30 / 30 (one Oblivion LTEX has 20 / 30),
/// Skyrim SE mostly 2 / 0, FO4 30 / 30 or 20 / 20. So `byte / 100`, though
/// it reads well for 30, is no safe guess: it would leave most Skyrim ground
/// at friction 0.02.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LandscapeTextureHavok {
    /// `HNAM` Material Type — Oblivion / FO3 / FNV only.
    pub material: Option<u8>,
    /// `MNAM` `MATT` FormID (load-order remapped) — Skyrim / FO4 only.
    pub material_type_form: Option<u32>,
    /// `HNAM` Friction, as authored.
    pub friction: u8,
    /// `HNAM` Restitution, as authored.
    pub restitution: u8,
}

/// A texture layer within a terrain quadrant.
#[derive(Debug, Clone)]
pub struct TerrainTextureLayer {
    /// LTEX form ID (landscape texture record). 0 = default dirt.
    pub ltex_form_id: u32,
    /// Layer index (0 = base, 1+ = additional blended layers).
    pub layer: u16,
    /// Alpha opacity for each vertex in the 17×17 quadrant grid (sparse).
    /// Only populated for additional layers (ATXT+VTXT), not the base (BTXT).
    /// Index: `[row * 17 + col]`. Gated at parse time (#4484): finite wire
    /// opacities are clamped into 0.0–1.0, non-finite ones decode to 0.0 —
    /// the splat sorter's "NaN cannot appear" premise holds by construction.
    pub alpha: Option<Vec<f32>>,
}

/// Per-quadrant texture layers. Quadrants: 0=SW, 1=SE, 2=NW, 3=NE.
#[derive(Debug, Clone, Default)]
pub struct TerrainQuadrant {
    /// Base texture (BTXT). Covers the whole quadrant at full opacity.
    pub base: Option<u32>, // LTEX form ID
    /// Additional alpha-blended texture layers (ATXT+VTXT), ordered by layer index.
    pub layers: Vec<TerrainTextureLayer>,
}

/// Landscape heightmap data from a LAND record.
///
/// Each exterior cell has a 33×33 vertex grid spanning 4096×4096 game units.
/// Vertex spacing is 128 units. The first row/column overlap with neighboring
/// cells for seamless terrain stitching.
#[derive(Debug, Clone)]
pub struct LandscapeData {
    /// Decoded heightmap: 33×33 heights in game units (Z-up).
    /// Index: `[row * 33 + col]`, row 0 = south edge, col 0 = west edge.
    pub heights: Vec<f32>,
    /// Vertex normals: 33×33 × 3 bytes (X, Y, Z as **signed** `i8`,
    /// mapping to -1.0–1.0 via `i8 as f32 / 127.0`). The signed reading
    /// is deliberate — #4059 corrected the earlier unsigned `(b - 127)
    /// / 127` decode, which tilted every normal; the consume-side
    /// decoder is `cell_loader::terrain::decode_vnml_normal`. Stored
    /// raw here; decode happens at consume time. None if VNML absent.
    pub normals: Option<Vec<u8>>,
    /// Vertex colors: 33×33 × 3 bytes (R, G, B as unsigned bytes 0–255).
    /// None if VCLR absent.
    pub vertex_colors: Option<Vec<u8>>,
    /// Texture layers per quadrant (0=SW, 1=SE, 2=NW, 3=NE).
    pub quadrants: [TerrainQuadrant; 4],
}

/// A cell's terrain as the index holds it (MRS-IDX-003): the `LAND` record's bytes as they
/// are stored in the plugin, decoded when a consumer asks, because decoded terrain is 2 to 5
/// times the stored bytes and a master has tens of thousands of cells.
///
/// [`Self::get`] is the one way to read it. It decodes with the parser's own decoder, so the
/// heights, normals, vertex colours and texture layers are the ones the parse produced
/// (MRS-IDX-004, checked by the record digest). A record built from decoded data (a runtime
/// fixture, a test) holds that instead and `get` borrows it.
#[derive(Clone)]
pub struct StoredLandscape {
    repr: Repr,
}

#[derive(Clone)]
enum Repr {
    Decoded(Box<LandscapeData>),
    Stored(StoredRecord),
}

/// The record's data section exactly as the file holds it, and what decoding it needs.
#[derive(Clone)]
struct StoredRecord {
    /// The `data_size` bytes after the record header: a 4-byte inflated size and a zlib stream
    /// when [`Self::compressed`]. Exactly those bytes: no header, so the bytes a cell holds are
    /// the bytes its record occupies in the plugin (MRS-IDX-003). A cell that inherits its
    /// parent's terrain (`Use Land Data`) copies them.
    payload: Box<[u8]>,
    compressed: bool,
    form_id: u32,
    /// The plugin's FormID remap, one per plugin. Its LTEX references decode through it.
    remap: Option<Arc<FormIdRemap>>,
    /// What [`StoredLandscape::scale_heights`] has multiplied the heights by.
    height_scale: f32,
}

impl StoredLandscape {
    /// Hold `payload`, the data section of the `LAND` record `form_id`, which decoded when it
    /// was read.
    pub(crate) fn stored(payload: &[u8], compressed: bool, form_id: u32, remap: Option<Arc<FormIdRemap>>) -> Self {
        Self {
            repr: Repr::Stored(StoredRecord {
                payload: Box::from(payload),
                compressed,
                form_id,
                remap,
                height_scale: 1.0,
            }),
        }
    }

    /// Hold terrain that is already decoded: a runtime-built cell or a test fixture, which
    /// have no record to keep.
    pub fn decoded(land: LandscapeData) -> Self {
        Self { repr: Repr::Decoded(Box::new(land)) }
    }

    /// The decoded terrain: borrowed when it is held decoded, decoded now when it is held as
    /// the stored record. A consumer that reads it more than once keeps the value.
    pub fn get(&self) -> Cow<'_, LandscapeData> {
        match &self.repr {
            Repr::Decoded(land) => Cow::Borrowed(land),
            Repr::Stored(record) => Cow::Owned(record.decode()),
        }
    }

    /// Multiply every height by `factor` (Starfield's unit conversion, `spatial_units`).
    pub fn scale_heights(&mut self, factor: f32) {
        match &mut self.repr {
            Repr::Decoded(land) => land.heights.iter_mut().for_each(|h| *h *= factor),
            Repr::Stored(record) => record.height_scale *= factor,
        }
    }

    /// The bytes of the stored record this holds, or `None` when it holds decoded terrain.
    pub fn stored_len(&self) -> Option<usize> {
        match &self.repr {
            Repr::Decoded(_) => None,
            Repr::Stored(record) => Some(record.payload.len()),
        }
    }
}

impl StoredRecord {
    fn decode(&self) -> LandscapeData {
        // The record inflated and split when it was stored, and the bytes have not changed.
        let subs = split_record_payload(&self.payload, self.compressed, self.form_id)
            .expect("a stored LAND record decoded when it was read");
        let mut land = super::walkers::decode_land_subs(&subs, &|raw| {
            self.remap.as_deref().map_or(raw, |remap| remap.remap(raw))
        });
        if self.height_scale != 1.0 {
            land.heights.iter_mut().for_each(|h| *h *= self.height_scale);
        }
        land
    }
}

impl From<LandscapeData> for StoredLandscape {
    fn from(land: LandscapeData) -> Self {
        Self::decoded(land)
    }
}

/// The decoded terrain's text, so a digest of the index sees values and not the layout that
/// holds them.
impl std::fmt::Debug for StoredLandscape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("StoredLandscape").field(&*self.get()).finish()
    }
}
