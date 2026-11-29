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

use super::Fallback;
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
    LEVEL_COUNT: u32 = 1014, SptValue::as_u32, Consumed(Evidence::Structural("LevelCount"));
    SIZE: f32 = 2006, as_float, Provisional;
    SIZE_VARIANCE: f32 = 2007, as_float, Provisional;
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

/// Everything the generator reads from a definition.
#[derive(Debug, Clone, PartialEq)]
pub struct Definition {
    pub size: f32,
    pub size_variance: f32,
    /// The trunk, then each branch level. Never empty.
    pub levels: Vec<BranchLevel>,
    pub flare: Flare,
}

/// A decoded definition and the entries decoding it took.
#[derive(Debug, Clone)]
pub struct DefinitionRead {
    pub definition: Definition,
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

        Ok(DefinitionRead {
            definition: Definition {
                size,
                size_variance,
                levels,
                flare,
            },
            reads: reader.reads,
        })
    }
}
