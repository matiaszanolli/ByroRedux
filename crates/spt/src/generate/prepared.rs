//! One record's definition, read, with its textures resolved: what each of its
//! variants is grown from. The engine and the comparison tools build variants
//! the same way, so the steps live here once.

use super::{
    Choices, Definition, DefinitionRead, Fallback, LeafShape, Limits, Missing, Part, Tree,
    TreeInputs, TreeTextures, generate,
};
use crate::parser::parse_spt;
use crate::textures::Resolution;
use std::collections::BTreeSet;

/// A definition read once, against the archives it will be drawn from.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub read: DefinitionRead,
    pub textures: TreeTextures,
    leaf: LeafShape,
}

impl Prepared {
    /// Read `definition` (the bytes of an `.spt`) for a record whose `ICON` is
    /// `icon` and whose `CNAM` leaf values are `leaf`. The error is why no
    /// variant of it can be built. `exists` answers for a texture path under
    /// `textures\`.
    pub fn new(
        definition: &[u8],
        icon: Option<&str>,
        leaf: Option<LeafShape>,
        exists: &dyn Fn(&str) -> bool,
    ) -> Result<Self, String> {
        let scene = parse_spt(definition).map_err(|error| error.to_string())?;
        let read = Definition::read(&scene, Limits::FULL.levels)
            .map_err(|fallback| fallback.to_string())?;
        let textures = read.textures.resolve(icon, exists);
        Ok(Self {
            read,
            textures,
            leaf: leaf.unwrap_or_default(),
        })
    }

    /// One full variant, with the generator's default choices.
    pub fn grow(&self, seed: u32) -> Result<Tree, Fallback> {
        self.grow_with(seed, &Choices::default())
    }

    /// One full variant, read as `choices` say.
    pub fn grow_with(&self, seed: u32, choices: &Choices) -> Result<Tree, Fallback> {
        generate(
            &TreeInputs {
                definition: &self.read.definition,
                seed,
                leaf: self.leaf,
                textures: self.textures.sources(),
            },
            choices,
            &Limits::FULL,
        )
    }

    /// The variant's seeds: `record_seeds` (a record's `SNAM`) distinct and in
    /// authored order; without any, the definition's main seed (**reading**,
    /// #7461).
    pub fn seeds(&self, record_seeds: &[u32]) -> Vec<u32> {
        variant_seeds(record_seeds, Some(self.read.main_seed))
            .into_iter()
            .flatten()
            .collect()
    }

    /// Why `result` is not Generated, empty when it is.
    pub fn reasons(&self, result: &Result<Tree, Fallback>) -> Vec<String> {
        match result {
            Err(fallback) => vec![fallback.to_string()],
            Ok(tree) => tree
                .missing
                .iter()
                .map(|missing| match missing {
                    Missing::BarkTexture => unresolved(missing.to_string(), &self.textures.bark),
                    _ => missing.to_string(),
                })
                .collect(),
        }
    }

    /// Each part `tree` was built without, with the texture paths tried.
    pub fn left_out(&self, tree: &Tree) -> Vec<(Part, Vec<String>)> {
        tree.omitted
            .iter()
            .map(|&part| {
                let resolution = match part {
                    Part::Foliage => &self.textures.foliage,
                    Part::Fronds => &self.textures.fronds,
                };
                (part, resolution.tried.clone())
            })
            .collect()
    }
}

/// A record's seeds, distinct and in authored order; without any, the
/// definition's main seed, or `None` when the definition could not be read
/// (**reading**, #7461).
pub fn variant_seeds(record_seeds: &[u32], main_seed: Option<u32>) -> Vec<Option<u32>> {
    let mut seen = BTreeSet::new();
    let seeds: Vec<Option<u32>> = record_seeds
        .iter()
        .filter(|&&s| seen.insert(s))
        .map(|&s| Some(s))
        .collect();
    if seeds.is_empty() {
        vec![main_seed]
    } else {
        seeds
    }
}

/// A missing texture, with every path tried (TREE-GEN-017).
fn unresolved(reason: String, resolution: &Resolution) -> String {
    if resolution.tried.is_empty() {
        format!("{reason}: no path is named")
    } else {
        format!("{reason}: tried `{}`", resolution.tried.join("`, `"))
    }
}
