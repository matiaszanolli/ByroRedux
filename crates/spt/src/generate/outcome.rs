//! A variant's outcome (TREE PRD §3), and the textures it depends on.

use super::{Fallback, Tree};
use crate::textures::{
    Resolution, bark_candidates, frond_map_candidates, leaf_sheet_candidates, resolve,
};
use std::fmt;

/// A part that is there only with a texture to draw it with (TREE-GEN-031).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Foliage,
    Fronds,
}

/// Why a variant with geometry is only Partial.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Missing {
    BarkTexture,
    /// Foliage is enabled and no card could be placed.
    LeafCards,
    /// Fronds are enabled; their geometry is Phase 3 work.
    FrondGeometry,
}

impl fmt::Display for Missing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::BarkTexture => "the bark texture does not resolve",
            Self::LeafCards => "foliage is enabled and no leaf card was placed",
            Self::FrondGeometry => "fronds are enabled and frond geometry is not built yet",
        })
    }
}

/// The three outcomes of TREE PRD §3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Generated,
    Partial,
    Fallback,
}

impl Outcome {
    /// The outcome of what [`super::generate`] returned.
    pub fn of(result: &Result<Tree, Fallback>) -> Self {
        match result {
            Ok(tree) if tree.missing.is_empty() => Self::Generated,
            Ok(_) => Self::Partial,
            Err(_) => Self::Fallback,
        }
    }
}

/// Which of a tree's textures resolved: all the generator is told of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextureSources {
    pub bark: bool,
    /// The sheet leaf cards sample: the record's `ICON`.
    pub foliage: bool,
    /// A frond map, or a frond quad on a leaf sheet that resolves.
    pub fronds: bool,
}

/// The texture paths a definition names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextureNames {
    /// Tag 2000, as authored.
    pub bark: String,
    /// Tag 14002, as authored.
    pub frond_maps: Vec<String>,
    /// How many frond quads (10004) there are.
    pub frond_quads: usize,
}

/// How each of a tree's textures resolved, with every path tried
/// (TREE-GEN-017, -031).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TreeTextures {
    pub bark: Resolution,
    pub foliage: Resolution,
    pub fronds: Resolution,
}

impl TreeTextures {
    pub fn sources(&self) -> TextureSources {
        TextureSources {
            bark: self.bark.found.is_some(),
            foliage: self.foliage.found.is_some(),
            fronds: self.fronds.found.is_some(),
        }
    }
}

impl TextureNames {
    /// Resolve against the archives. `icon` is the record's `ICON`, `None`
    /// without a record or with an empty one; `exists` answers for a path
    /// under `textures\`.
    pub fn resolve(&self, icon: Option<&str>, exists: &dyn Fn(&str) -> bool) -> TreeTextures {
        let sheet = || {
            icon.filter(|i| !i.is_empty())
                .map_or_else(Vec::new, leaf_sheet_candidates)
        };
        let foliage = resolve(sheet(), exists);
        let mut fronds = resolve(
            self.frond_maps
                .iter()
                .flat_map(|name| frond_map_candidates(name))
                .collect(),
            exists,
        );
        if self.frond_quads > 0 {
            fronds.tried.extend(sheet());
            if fronds.found.is_none() {
                fronds.found = foliage.found.clone();
            }
        }
        TreeTextures {
            bark: resolve(bark_candidates(&self.bark), exists),
            foliage,
            fronds,
        }
    }
}
