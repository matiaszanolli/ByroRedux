//! The parameters the generator reads, each behind a typed, named accessor
//! that records where its name came from and how far it is established
//! (TREE-DEC-002).
//!
//! The generator takes a [`Definition`], never an [`SptScene`], and
//! [`Definition::read`] reaches the scene only through the [`Param`]s here.
//! So this list is what the generator reads, and the coverage report derives
//! the Consumed and Provisional states from the same reads (TREE-DEC-012).
//!
//! What each value *means* to the generator is a separate matter: those
//! readings are in [`super::readings`].

use super::{Fallback, TextureNames};
use crate::curve::{Curve, parse_curve};
use crate::level::{Component, Level};
use crate::names::lead_name;
use crate::scene::{SptScene, SptValue, TagEntry};

/// Where a parameter's name came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameSource {
    /// A lead from the spttools format notes ([`crate::names`]).
    SpttoolsLead,
}

/// The evidence that verified a name (TREE-DEC-011).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence {
    /// A corpus check of the census, by its name there.
    Structural(&'static str),
    /// The TREE-VER-010 test.
    GeneratorFit,
}

/// How far a name the generator relies on is established.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameState {
    Provisional,
    Consumed(Evidence),
}

/// What a [`Param`] records about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParamInfo {
    pub tag: u32,
    pub source: NameSource,
    pub state: NameState,
}

impl ParamInfo {
    /// The name the generator reads the tag as.
    pub fn name(&self) -> &'static str {
        lead_name(self.tag)
    }
}

/// A typed accessor for one tag.
#[derive(Debug)]
pub struct Param<T> {
    pub info: ParamInfo,
    decode: fn(&SptValue) -> Option<T>,
}

fn as_float(value: &SptValue) -> Option<f32> {
    value.as_f32().filter(|v| v.is_finite())
}

fn as_flag(value: &SptValue) -> Option<bool> {
    match value {
        SptValue::U8(b) => Some(*b != 0),
        _ => None,
    }
}

fn as_curve(value: &SptValue) -> Option<Curve> {
    parse_curve(value.as_str()?).filter(|c| !c.points.is_empty())
}

fn as_text(value: &SptValue) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn as_vec3(value: &SptValue) -> Option<[f32; 3]> {
    match value {
        SptValue::Vec3(v) => Some(*v).filter(|v| v.iter().all(|c| c.is_finite())),
        _ => None,
    }
}

/// Four `(u, v)` corners per quad, as the file stores them.
fn as_quads(value: &SptValue) -> Option<Vec<Quad>> {
    let SptValue::ArrayBytes {
        stride: 32, bytes, ..
    } = value
    else {
        return None;
    };
    let (floats, rest) = bytes.as_chunks::<4>();
    let (quads, odd) = floats.as_chunks::<8>();
    if !rest.is_empty() || !odd.is_empty() {
        return None;
    }
    quads
        .iter()
        .map(|quad| {
            let v = quad.map(f32::from_le_bytes);
            v.iter().all(|c| c.is_finite()).then_some([
                [v[0], v[1]],
                [v[2], v[3]],
                [v[4], v[5]],
                [v[6], v[7]],
            ])
        })
        .collect()
}

/// The four corners of a texture quad.
pub type Quad = [[f32; 2]; 4];

/// The whole texture, in the corner order and V direction of a stored quad.
pub(super) const WHOLE_TEXTURE: Quad = [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]];

macro_rules! params {
    ($($const_name:ident: $ty:ty = $tag:literal, $decode:expr, $state:expr;)*) => {
        $(
            pub const $const_name: Param<$ty> = Param {
                info: ParamInfo { tag: $tag, source: NameSource::SpttoolsLead, state: $state },
                decode: $decode,
            };
        )*
        /// Every parameter the generator reads.
        pub const PARAMS: &[ParamInfo] = &[$($const_name.info),*];
    };
}

use NameState::{Consumed, Provisional};

params! {
    LEAF_MAP_COUNT: u32 = 1006, SptValue::as_u32, Consumed(Evidence::Structural("LeafMapCount"));
    LEVEL_COUNT: u32 = 1014, SptValue::as_u32, Consumed(Evidence::Structural("LevelCount"));
    BARK_TEXTURE: String = 2000, as_text, Provisional;
    MAIN_SEED: u32 = 2005, SptValue::as_u32, Provisional;
    SIZE: f32 = 2006, as_float, Provisional;
    SIZE_VARIANCE: f32 = 2007, as_float, Provisional;
    LEAF_ORIENTATION_VARIANCE: f32 = 4002, as_float, Provisional;
    LEAF_ORIGIN: [f32; 3] = 4004, as_vec3, Provisional;
    LEAF_CARD_SIZE: [f32; 3] = 4005, as_vec3, Provisional;
    DISTURBANCE: Curve = 6000, as_curve, Provisional;
    GRAVITY: Curve = 6001, as_curve, Provisional;
    LENGTH: Curve = 6004, as_curve, Provisional;
    RADIUS: Curve = 6005, as_curve, Provisional;
    RADIUS_PROFILE: Curve = 6006, as_curve, Provisional;
    START_ANGLE: Curve = 6007, as_curve, Provisional;
    RING_SIDES: u32 = 6008, SptValue::as_u32, Provisional;
    SEGMENTS: u32 = 6009, SptValue::as_u32, Provisional;
    FIRST_CHILD: f32 = 6010, as_float, Provisional;
    LAST_CHILD: f32 = 6011, as_float, Provisional;
    CHILD_COUNT: f32 = 6012, as_float, Provisional;
    BARK_U_TILING: f32 = 6013, as_float, Provisional;
    BARK_V_TILING: f32 = 6014, as_float, Provisional;
    BARK_U_ABSOLUTE: bool = 6015, as_flag, Provisional;
    BARK_V_ABSOLUTE: bool = 6016, as_flag, Provisional;
    GRAVITY_PROFILE: Curve = 6017, as_curve, Provisional;
    LEAF_QUADS: Vec<Quad> = 10002, as_quads, Provisional;
    FROND_QUADS: Vec<Quad> = 10004, as_quads, Provisional;
    FRONDS_ENABLED: bool = 13007, as_flag, Provisional;
    FROND_MAP: String = 14002, as_text, Provisional;
    FROND_LEVEL: u32 = 13002, SptValue::as_u32, Provisional;
    FROND_BLADES: u32 = 13003, SptValue::as_u32, Provisional;
    FROND_BLADES_PER: u32 = 13004, SptValue::as_u32, Provisional;
    FROND_PROFILE_CURVE: Curve = 13005, as_curve, Provisional;
    FROND_PROFILE_SEGMENTS: u32 = 13006, SptValue::as_u32, Provisional;
    FROND_LOD_COUNT: u32 = 13009, SptValue::as_u32, Provisional;
    FROND_LOD_MAX_AREA: u32 = 13010, SptValue::as_u32, Provisional;
    FROND_LOD_MIN_AREA: u32 = 13011, SptValue::as_u32, Provisional;
    FROND_LOD_FUZZINESS: u32 = 13012, SptValue::as_u32, Provisional;
    FROND_LOD_RETENTION: u32 = 13013, SptValue::as_u32, Provisional;
    FROND_SIZE_FACTOR: u32 = 14004, SptValue::as_u32, Provisional;
    FROND_MIN_OFFSET_ANGLE: u32 = 14005, SptValue::as_u32, Provisional;
    FROND_MAX_OFFSET_ANGLE: u32 = 14006, SptValue::as_u32, Provisional;
    FROND_MIN_LENGTH_SEGMENTS: u32 = 14007, SptValue::as_u32, Provisional;
    FROND_MIN_PROFILE_SEGMENTS: u32 = 14008, SptValue::as_u32, Provisional;
    BARK_V_RANDOM: bool = 15002, as_flag, Provisional;
    BARK_TWIST: f32 = 15003, as_float, Provisional;
    FLARE_COUNT: u32 = 16003, SptValue::as_u32, Provisional;
    FLARE_BALANCE: f32 = 16004, as_float, Provisional;
    FLARE_INFLUENCE: f32 = 16005, as_float, Provisional;
    FLARE_INFLUENCE_VARIANCE: f32 = 16006, as_float, Provisional;
    FLARE_RADIAL_EXPONENT: f32 = 16007, as_float, Provisional;
    FLARE_DISTANCE: f32 = 16008, as_float, Provisional;
    FLARE_DISTANCE_VARIANCE: f32 = 16009, as_float, Provisional;
    FLARE_LENGTH: f32 = 16010, as_float, Provisional;
    FLARE_LENGTH_VARIANCE: f32 = 16011, as_float, Provisional;
    FLARE_LENGTH_EXPONENT: f32 = 16012, as_float, Provisional;
    FLARE_SEED: u32 = 16013, SptValue::as_u32, Provisional;
}

/// One entry the generator read, by its byte offset in the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParamRead {
    pub offset: usize,
    pub param: ParamInfo,
}

/// Reads parameters and remembers which entries it took.
#[derive(Default)]
struct Reader {
    reads: Vec<ParamRead>,
}

impl Reader {
    fn take<T>(
        &mut self,
        entry: Option<&TagEntry>,
        param: &Param<T>,
        level: Option<usize>,
    ) -> Result<T, Fallback> {
        let missing = Fallback::Parameter {
            tag: param.info.tag,
            level,
        };
        let entry = entry.ok_or(missing.clone())?;
        let value = (param.decode)(&entry.value).ok_or(missing)?;
        self.reads.push(ParamRead {
            offset: entry.offset,
            param: param.info,
        });
        Ok(value)
    }
}

impl Reader {
    /// The leaf maps: 4002, 4004 and 4005 occur once per map, in map order,
    /// and 10002 holds either a quad per map or none.
    fn leaf_maps(&mut self, scene: &SptScene) -> Result<Vec<LeafMap>, Fallback> {
        let first = |tag| scene.entries_with_tag(tag).next();
        let count = self.take(first(LEAF_MAP_COUNT.info.tag), &LEAF_MAP_COUNT, None)? as usize;
        // Compared before anything of `count`'s size is built.
        for tag in [
            LEAF_ORIENTATION_VARIANCE.info.tag,
            LEAF_ORIGIN.info.tag,
            LEAF_CARD_SIZE.info.tag,
        ] {
            if scene.entries_with_tag(tag).count() != count {
                return Err(Fallback::Parameter { tag, level: None });
            }
        }
        let quads = self.take(first(LEAF_QUADS.info.tag), &LEAF_QUADS, None)?;
        if !quads.is_empty() && quads.len() != count {
            return Err(Fallback::Value {
                tag: LEAF_QUADS.info.tag,
            });
        }
        let mut origins = scene.entries_with_tag(LEAF_ORIGIN.info.tag);
        let mut sizes = scene.entries_with_tag(LEAF_CARD_SIZE.info.tag);
        scene
            .entries_with_tag(LEAF_ORIENTATION_VARIANCE.info.tag)
            .enumerate()
            .map(|(map, variance)| {
                let orientation_variance =
                    self.take(Some(variance), &LEAF_ORIENTATION_VARIANCE, None)?;
                let [ox, oy, _] = self.take(origins.next(), &LEAF_ORIGIN, None)?;
                let [width, height, _] = self.take(sizes.next(), &LEAF_CARD_SIZE, None)?;
                Ok(LeafMap {
                    origin: [ox, oy],
                    size: [width, height],
                    orientation_variance,
                    region: quads.get(map).copied().unwrap_or(WHOLE_TEXTURE),
                })
            })
            .collect()
    }
}

/// How the children of a level are placed on their parents.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Children {
    /// First and last attachment position along a parent, 0 to 1.
    pub first: f32,
    pub last: f32,
    pub count: f32,
}

/// The settings of the trunk or of one branch level.
#[derive(Debug, Clone, PartialEq)]
pub struct BranchLevel {
    /// `None` for the trunk.
    pub children: Option<Children>,
    pub disturbance: Curve,
    pub gravity: Curve,
    pub gravity_profile: Curve,
    pub length: Curve,
    pub radius: Curve,
    pub radius_profile: Curve,
    pub start_angle: Curve,
    pub ring_sides: u32,
    pub segments: u32,
    pub bark_u_tiling: f32,
    pub bark_v_tiling: f32,
    pub bark_u_absolute: bool,
    pub bark_v_absolute: bool,
    pub bark_v_random: bool,
    pub bark_twist: f32,
}

/// The lobes at the base of the trunk.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flare {
    pub count: u32,
    pub balance: f32,
    pub influence: f32,
    pub influence_variance: f32,
    pub radial_exponent: f32,
    pub distance: f32,
    pub distance_variance: f32,
    pub length: f32,
    pub length_variance: f32,
    pub length_exponent: f32,
    pub seed: u32,
}

/// One kind of leaf card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeafMap {
    /// Where the card is attached, as fractions of it.
    pub origin: [f32; 2],
    /// Width and height.
    pub size: [f32; 2],
    pub orientation_variance: f32,
    /// The part of the leaf sheet the card shows, as stored.
    pub region: Quad,
}

/// The leaf settings.
#[derive(Debug, Clone, PartialEq)]
pub struct Foliage {
    /// Where cards sit along a branch that carries them, and how many.
    pub placement: Children,
    /// How far a card sits off its branch.
    pub distance: Curve,
    pub maps: Vec<LeafMap>,
}

/// One frond texture map.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrondMap {
    pub region: Quad,
}

/// The frond settings.
#[derive(Debug, Clone, PartialEq)]
pub struct Fronds {
    pub level: u32,
    pub blades: u32,
    pub blades_per: u32,
    pub profile_curve: Curve,
    pub profile_segments: u32,
    pub lod_count: u32,
    pub lod_max_area: u32,
    pub lod_min_area: u32,
    pub lod_fuzziness: u32,
    pub lod_retention: u32,
    pub size_factor: u32,
    pub min_offset_angle: u32,
    pub max_offset_angle: u32,
    pub min_length_segments: u32,
    pub min_profile_segments: u32,
    pub maps: Vec<FrondMap>,
}

/// Everything the generator reads from a definition. It holds no name or
/// path (TREE-GEN-023): those are in [`DefinitionRead`].
#[derive(Debug, Clone, PartialEq)]
pub struct Definition {
    pub size: f32,
    pub size_variance: f32,
    /// The trunk, then each branch level. Never empty.
    pub levels: Vec<BranchLevel>,
    pub flare: Flare,
    pub foliage: Foliage,
    pub fronds: Fronds,
    /// The settings call for fronds.
    pub fronds_enabled: bool,
}

/// A decoded definition, what its caller needs to build [`super::TreeInputs`]
/// for it, and the entries decoding it took.
#[derive(Debug, Clone)]
pub struct DefinitionRead {
    pub definition: Definition,
    /// The texture paths it names, to resolve against the archives. The
    /// generator is told only which resolved.
    pub textures: TextureNames,
    /// The seed for a record that authors none.
    pub main_seed: u32,
    pub reads: Vec<ParamRead>,
}

impl Definition {
    /// Decode a walked scene. A walk that stopped short (TREE-DEC-010),
    /// malformed levels, more levels than `max_levels` or a missing or
    /// mistyped parameter is a [`Fallback`] naming it.
    pub fn read(scene: &SptScene, max_levels: usize) -> Result<DefinitionRead, Fallback> {
        if let Some(stop) = scene.stop {
            return Err(Fallback::Stopped(stop));
        }
        let mut reader = Reader::default();
        let first = |tag| scene.entries_with_tag(tag).next();

        let declared = reader.take(first(LEVEL_COUNT.info.tag), &LEVEL_COUNT, None)?;
        if declared as usize > max_levels {
            return Err(Fallback::Budget {
                budget: super::Budget::Levels,
                limit: max_levels as u64,
            });
        }
        let all = scene.levels().ok_or(Fallback::Levels)?;
        let branch: Vec<&Level<'_>> = all
            .iter()
            .filter(|l| l.component == Component::Branch)
            .collect();

        let size = reader.take(first(SIZE.info.tag), &SIZE, None)?;
        let size_variance = reader.take(first(SIZE_VARIANCE.info.tag), &SIZE_VARIANCE, None)?;

        let mut levels = Vec::with_capacity(branch.len());
        for (index, level) in branch.iter().enumerate() {
            let at = Some(index);
            macro_rules! own {
                ($param:ident) => {
                    reader.take(level.setting($param.info.tag), &$param, at)?
                };
            }
            macro_rules! by_order {
                ($param:ident) => {
                    reader.take(level.setting_by_order($param.info.tag), &$param, at)?
                };
            }
            // 6010–6012 of a level sit in the block before it.
            macro_rules! from_before {
                ($param:ident) => {
                    reader.take(level.generation_setting($param.info.tag), &$param, at)?
                };
            }
            let children = if index == 0 {
                None
            } else {
                Some(Children {
                    first: from_before!(FIRST_CHILD),
                    last: from_before!(LAST_CHILD),
                    count: from_before!(CHILD_COUNT),
                })
            };
            levels.push(BranchLevel {
                children,
                disturbance: own!(DISTURBANCE),
                gravity: own!(GRAVITY),
                gravity_profile: own!(GRAVITY_PROFILE),
                length: own!(LENGTH),
                radius: own!(RADIUS),
                radius_profile: own!(RADIUS_PROFILE),
                start_angle: own!(START_ANGLE),
                ring_sides: own!(RING_SIDES),
                segments: own!(SEGMENTS),
                bark_u_tiling: own!(BARK_U_TILING),
                bark_v_tiling: own!(BARK_V_TILING),
                bark_u_absolute: own!(BARK_U_ABSOLUTE),
                bark_v_absolute: own!(BARK_V_ABSOLUTE),
                bark_v_random: by_order!(BARK_V_RANDOM),
                bark_twist: by_order!(BARK_TWIST),
            });
        }

        let trunk = branch.first().ok_or(Fallback::Levels)?;
        macro_rules! flare {
            ($param:ident) => {
                reader.take(trunk.setting_by_order($param.info.tag), &$param, Some(0))?
            };
        }
        let flare = Flare {
            count: flare!(FLARE_COUNT),
            balance: flare!(FLARE_BALANCE),
            influence: flare!(FLARE_INFLUENCE),
            influence_variance: flare!(FLARE_INFLUENCE_VARIANCE),
            radial_exponent: flare!(FLARE_RADIAL_EXPONENT),
            distance: flare!(FLARE_DISTANCE),
            distance_variance: flare!(FLARE_DISTANCE_VARIANCE),
            length: flare!(FLARE_LENGTH),
            length_variance: flare!(FLARE_LENGTH_VARIANCE),
            length_exponent: flare!(FLARE_LENGTH_EXPONENT),
            seed: reader.take(first(FLARE_SEED.info.tag), &FLARE_SEED, None)?,
        };

        // The leaves: their level's block, and the generation values from the
        // block before it.
        let leaf = all.last().ok_or(Fallback::Levels)?;
        let at = Some(all.len() - 1);
        macro_rules! leaf_before {
            ($param:ident) => {
                reader.take(leaf.generation_setting($param.info.tag), &$param, at)?
            };
        }
        let placement = Children {
            first: leaf_before!(FIRST_CHILD),
            last: leaf_before!(LAST_CHILD),
            count: leaf_before!(CHILD_COUNT),
        };
        let distance = reader.take(leaf.setting(LENGTH.info.tag), &LENGTH, at)?;
        let maps = reader.leaf_maps(scene)?;

        let fronds_enabled = reader.take(first(FRONDS_ENABLED.info.tag), &FRONDS_ENABLED, None)?;
        let bark = reader.take(first(BARK_TEXTURE.info.tag), &BARK_TEXTURE, None)?;
        let main_seed = reader.take(first(MAIN_SEED.info.tag), &MAIN_SEED, None)?;
        let frond_maps = scene
            .entries_with_tag(FROND_MAP.info.tag)
            .map(|entry| reader.take(Some(entry), &FROND_MAP, None))
            .collect::<Result<Vec<_>, _>>()?;
        let frond_quads = reader
            .take(first(FROND_QUADS.info.tag), &FROND_QUADS, None)?;

        // Parse frond parameters (TREE-GEN-004).
        let frond_level = reader.take(first(FROND_LEVEL.info.tag), &FROND_LEVEL, None)?;
        let frond_blades = reader.take(first(FROND_BLADES.info.tag), &FROND_BLADES, None)?;
        let frond_blades_per = reader.take(first(FROND_BLADES_PER.info.tag), &FROND_BLADES_PER, None)?;
        let frond_profile_curve = reader.take(first(FROND_PROFILE_CURVE.info.tag), &FROND_PROFILE_CURVE, None)?;
        let frond_profile_segments = reader.take(first(FROND_PROFILE_SEGMENTS.info.tag), &FROND_PROFILE_SEGMENTS, None)?;
        let frond_lod_count = reader.take(first(FROND_LOD_COUNT.info.tag), &FROND_LOD_COUNT, None)?;
        let frond_lod_max_area = reader.take(first(FROND_LOD_MAX_AREA.info.tag), &FROND_LOD_MAX_AREA, None)?;
        let frond_lod_min_area = reader.take(first(FROND_LOD_MIN_AREA.info.tag), &FROND_LOD_MIN_AREA, None)?;
        let frond_lod_fuzziness = reader.take(first(FROND_LOD_FUZZINESS.info.tag), &FROND_LOD_FUZZINESS, None)?;
        let frond_lod_retention = reader.take(first(FROND_LOD_RETENTION.info.tag), &FROND_LOD_RETENTION, None)?;
        let frond_size_factor = reader.take(first(FROND_SIZE_FACTOR.info.tag), &FROND_SIZE_FACTOR, None)?;
        let frond_min_offset_angle = reader.take(first(FROND_MIN_OFFSET_ANGLE.info.tag), &FROND_MIN_OFFSET_ANGLE, None)?;
        let frond_max_offset_angle = reader.take(first(FROND_MAX_OFFSET_ANGLE.info.tag), &FROND_MAX_OFFSET_ANGLE, None)?;
        let frond_min_length_segments = reader.take(first(FROND_MIN_LENGTH_SEGMENTS.info.tag), &FROND_MIN_LENGTH_SEGMENTS, None)?;
        let frond_min_profile_segments = reader.take(first(FROND_MIN_PROFILE_SEGMENTS.info.tag), &FROND_MIN_PROFILE_SEGMENTS, None)?;

        // Build FrondMap structs from frond quads (one per frond map, like leaf maps).
        let mut frond_map_iter = frond_quads.into_iter();
        let frond_maps_struct: Vec<FrondMap> = frond_maps
            .iter()
            .map(|_| {
                FrondMap {
                    region: frond_map_iter.next().unwrap_or(WHOLE_TEXTURE),
                }
            })
            .collect();
        let frond_quads_count = frond_maps_struct.len();

        let fronds = Fronds {
            level: frond_level,
            blades: frond_blades,
            blades_per: frond_blades_per,
            profile_curve: frond_profile_curve,
            profile_segments: frond_profile_segments,
            lod_count: frond_lod_count,
            lod_max_area: frond_lod_max_area,
            lod_min_area: frond_lod_min_area,
            lod_fuzziness: frond_lod_fuzziness,
            lod_retention: frond_lod_retention,
            size_factor: frond_size_factor,
            min_offset_angle: frond_min_offset_angle,
            max_offset_angle: frond_max_offset_angle,
            min_length_segments: frond_min_length_segments,
            min_profile_segments: frond_min_profile_segments,
            maps: frond_maps_struct,
        };

        Ok(DefinitionRead {
            definition: Definition {
                size,
                size_variance,
                levels,
                flare,
                foliage: Foliage {
                    placement,
                    distance,
                    maps,
                },
                fronds,
                fronds_enabled,
            },
            textures: TextureNames {
                bark,
                frond_maps: if fronds_enabled { frond_maps } else { Vec::new() },
                frond_quads: if fronds_enabled { frond_quads_count } else { 0 },
            },
            main_seed,
            reads: reader.reads,
        })
    }
}
