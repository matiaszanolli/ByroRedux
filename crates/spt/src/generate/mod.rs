//! The tree generator: geometry from a definition (TREE PRD Phase 2, design
//! `docs/engine/exal-trees.md` §8). It grows the trunk and branches, sweeps
//! their bark mesh and places leaf cards and fronds.
//!
//! The input is a [`TreeInputs`], which carries no name, path, form ID or
//! content hash, so the generator cannot treat one model differently from
//! another (TREE-GEN-023), and no value read from a reference billboard
//! (TREE-GEN-022). The same inputs give byte-identical output on any thread
//! and in any process (TREE-GEN-001).
//!
//! A definition is untrusted: every count is checked against [`Limits`] before
//! anything of that size is allocated, and every output number is finite
//! (TREE-GEN-012). What cannot be built ends as a [`Fallback`] naming why
//! (TREE-GEN-020, TREE-DEC-010).

mod bark;
mod fronds;
mod leaves;
mod outcome;
pub mod params;
mod prepared;
mod random;
pub mod readings;
mod skeleton;
// The comparison tool's tests grow their trees with the same synthetic
// definitions, and the engine's through `test-support`.
#[cfg(any(test, feature = "test-support"))]
pub(crate) mod tests;

pub use bark::{BarkMesh, LevelRange};
pub use fronds::{Frond, FrondMesh};
pub use leaves::{Card, LeafMesh};
pub use outcome::{Missing, Outcome, Part, TextureNames, TextureSources, TreeTextures};
pub use params::{
    Definition, DefinitionRead, Evidence, NameSource, NameState, PARAMS, ParamInfo, ParamRead,
};
pub use prepared::{Prepared, placement_seed, variant_seeds};
pub use readings::{Carriers, Choices, Count, Header, LeafOffset, Points, Position, Pull, Spread};
pub use skeleton::Branch;

use crate::parser::WalkStop;
use std::fmt;

/// Which budget a variant passed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Budget {
    Levels,
    Branches,
    LeafCards,
    Vertices,
    Triangles,
}

/// The most one variant may take.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Levels of the definition (tag 1014), the leaf level included.
    pub levels: usize,
    pub branches: usize,
    pub leaf_cards: usize,
    pub vertices: usize,
    pub triangles: usize,
}

impl Limits {
    /// A full variant: the values of TREE PRD §8.1, which is their home.
    pub const FULL: Self = Self {
        levels: 8,
        branches: 4_000,
        leaf_cards: 3_000,
        vertices: 16_000,
        triangles: 20_000,
    };
}

/// The vertices and triangles taken of a variant's limits.
#[derive(Debug, Clone, Copy)]
struct Spend {
    limits: Limits,
    vertices: u64,
    triangles: u64,
}

impl Spend {
    fn new(limits: &Limits) -> Self {
        Self {
            limits: *limits,
            vertices: 0,
            triangles: 0,
        }
    }

    /// Reserve one leaf card.
    fn card(&mut self) -> Result<(), Fallback> {
        self.vertices += 4;
        self.triangles += 2;
        self.room_for(0, 0)
    }

    /// Whether this much more still fits, naming the budget it does not.
    fn room_for(&self, vertices: u64, triangles: u64) -> Result<(), Fallback> {
        let over = |budget, spent: u64, limit: usize| {
            (spent > limit as u64).then_some(Fallback::Budget {
                budget,
                limit: limit as u64,
            })
        };
        let vertices = self.vertices.saturating_add(vertices);
        let triangles = self.triangles.saturating_add(triangles);
        match over(Budget::Vertices, vertices, self.limits.vertices)
            .or_else(|| over(Budget::Triangles, triangles, self.limits.triangles))
        {
            Some(fallback) => Err(fallback),
            None => Ok(()),
        }
    }
}

/// Why a variant has no geometry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fallback {
    /// The walk stopped before the end of the file.
    Stopped(WalkStop),
    /// The level blocks are malformed or do not match the level count.
    Levels,
    /// A parameter is absent, or its value has the wrong type or is not a
    /// finite number or a curve. `level` is `None` for a per-file one.
    Parameter { tag: u32, level: Option<usize> },
    /// A parameter's value gives nothing that can be built.
    Value { tag: u32 },
    /// The variant needs more than `limit` of a budget.
    Budget { budget: Budget, limit: u64 },
    /// The definition's numbers overflow to a non-finite vertex.
    NotFinite,
}

impl fmt::Display for Fallback {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let named = |tag: u32| format!("tag {tag} ({})", crate::names::lead_name(tag));
        match self {
            Self::Stopped(stop) => write!(f, "the walk stopped: {stop}"),
            Self::Levels => f.write_str("the level blocks do not match the level count"),
            Self::Parameter { tag, level } => {
                write!(f, "{} is missing or unreadable", named(*tag))?;
                match level {
                    Some(level) => write!(f, " at level {level}"),
                    None => Ok(()),
                }
            }
            Self::Value { tag } => write!(f, "{} has a value that builds nothing", named(*tag)),
            Self::Budget { budget, limit } => {
                write!(f, "over the {budget:?} budget of {limit}")
            }
            Self::NotFinite => f.write_str("the geometry is not finite"),
        }
    }
}

/// The `TREE` record's values that shape leaf cards (`CNAM`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeafShape {
    /// How far card normals lean outward.
    pub curvature: f32,
    /// The range of a card's tilt, in degrees.
    pub min_angle: f32,
    pub max_angle: f32,
}

impl Default for LeafShape {
    /// For a tree with no `CNAM`: the defaults of xEdit's TES4 definition
    /// (**choice**).
    fn default() -> Self {
        Self {
            curvature: 2.5,
            min_angle: 5.0,
            max_angle: 85.0,
        }
    }
}

/// What one variant is generated from.
#[derive(Debug, Clone, Copy)]
pub struct TreeInputs<'a> {
    pub definition: &'a Definition,
    /// The variant's seed.
    pub seed: u32,
    pub leaf: LeafShape,
    /// Which textures resolved.
    pub textures: TextureSources,
}

/// A generated variant.
#[derive(Debug, Clone)]
pub struct Tree {
    /// The trunk, then each level's branches in turn.
    pub branches: Vec<Branch>,
    /// Y-up, the origin at the foot of the trunk.
    pub bark: BarkMesh,
    pub leaves: LeafMesh,
    pub fronds: FrondMesh,
    /// What the variant should have and does not; any makes it Partial.
    pub missing: Vec<Missing>,
    /// What the settings call for and no texture source allows
    /// (TREE-GEN-031). Leaving it out does not make a variant Partial.
    pub omitted: Vec<Part>,
}

/// Whether the box round `positions` has a finite centre and bounding-sphere
/// radius, computed as the import computes a mesh's bound. Every vertex can be
/// finite while the box is not: a size past ~1.8e19 squares the half extents out
/// of `f32` (#7908), and an infinite radius would reach the mesh's `LocalBound`.
fn bound_is_finite<'a>(positions: impl Iterator<Item = &'a [f32; 3]>) -> bool {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut any = false;
    for position in positions {
        any = true;
        for axis in 0..3 {
            min[axis] = min[axis].min(position[axis]);
            max[axis] = max[axis].max(position[axis]);
        }
    }
    if !any {
        return true;
    }
    let half: [f32; 3] = std::array::from_fn(|axis| (max[axis] - min[axis]) * 0.5);
    let centre_finite = (0..3).all(|axis| ((min[axis] + max[axis]) * 0.5).is_finite());
    centre_finite && (half[0] * half[0] + half[1] * half[1] + half[2] * half[2]).sqrt().is_finite()
}

/// Generate one variant.
pub fn generate(
    inputs: &TreeInputs<'_>,
    choices: &Choices,
    limits: &Limits,
) -> Result<Tree, Fallback> {
    let skeleton = skeleton::grow(inputs, choices, limits)?;
    let mut spend = Spend::new(limits);
    let mut missing = Vec::new();
    let mut omitted = Vec::new();
    if !inputs.textures.bark {
        missing.push(Missing::BarkTexture);
    }
    // Foliage and fronds are enabled only when the settings call for them and
    // there is a texture to draw them with (TREE-GEN-031). Which settings
    // call for them is a lead: a leaf count, and tag 13007.
    let mut leaves = LeafMesh::default();
    if inputs.definition.foliage.placement.count.round() > 0.0 {
        if inputs.textures.foliage {
            leaves = leaves::build(inputs, choices, &skeleton, &mut spend)?;
            if leaves.cards.is_empty() {
                missing.push(Missing::LeafCards);
            }
        } else {
            omitted.push(Part::Foliage);
        }
    }
    let mut fronds = FrondMesh::default();
    if inputs.definition.fronds_enabled {
        if inputs.textures.fronds {
            fronds = fronds::build(inputs, choices, &skeleton, &mut spend)?;
            if fronds.fronds.is_empty() {
                missing.push(Missing::FrondGeometry);
            }
        } else {
            omitted.push(Part::Fronds);
        }
    }
    // The cards are placed first: the bark takes what they leave, drawn with
    // less detail if it must be.
    let bark = bark::build(inputs, &skeleton, &spend)?;
    if !bound_is_finite(bark.positions.iter().chain(&leaves.positions).chain(&fronds.positions)) {
        return Err(Fallback::NotFinite);
    }
    Ok(Tree {
        branches: skeleton.branches,
        bark,
        leaves,
        fronds,
        missing,
        omitted,
    })
}
