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

/// Which of a record's seeds a placement grows from (TREE-GEN-015, a
/// **choice**): a fixed hash of the placement's stable identity, its owning
/// plugin and plugin-local object ID, modulo the seed count. The same
/// placement gets the same seed in every process, load order and run, and
/// placements spread over the seeds. `None` for a record with no seed: the
/// caller falls back to the definition's main seed ([`variant_seeds`]).
pub fn placement_seed(record_seeds: &[u32], plugin: u128, local: u32) -> Option<u32> {
    let seeds = variant_seeds(record_seeds, None);
    let seeds: Vec<u32> = seeds.into_iter().flatten().collect();
    if seeds.is_empty() {
        return None;
    }
    // SplitMix64's finaliser over the identity: no std hasher, whose output
    // is not promised to stay the same.
    let plugin = (plugin >> 64) as u64 ^ plugin as u64;
    let mut z = (plugin.rotate_left(32) ^ u64::from(local)).wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    seeds.get((z % seeds.len() as u64) as usize).copied()
}

/// A missing texture, with every path tried (TREE-GEN-017).
fn unresolved(reason: String, resolution: &Resolution) -> String {
    if resolution.tried.is_empty() {
        format!("{reason}: no path is named")
    } else {
        format!("{reason}: tried `{}`", resolution.tried.join("`, `"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_placement_keeps_its_seed_and_placements_spread_over_the_seeds() {
        let seeds = [11, 22, 33, 44];
        let pick = |local| placement_seed(&seeds, 0, local).expect("a seed");
        // The same identity, the same seed.
        assert_eq!(pick(0x1234), pick(0x1234));
        // Every seed is reached, and each by a fair share of 400 placements.
        let mut counts = [0usize; 4];
        for local in 0..400u32 {
            let seed = pick(0x10_0000 + local);
            counts[seeds.iter().position(|&s| s == seed).expect("one of ours")] += 1;
        }
        assert!(
            counts.iter().all(|&n| (60..=140).contains(&n)),
            "{counts:?}"
        );
        // The plugin is part of the identity.
        assert!(
            (0..32u32)
                .any(|local| placement_seed(&seeds, 1, local) != placement_seed(&seeds, 2, local))
        );
    }

    #[test]
    fn the_pick_does_not_move_between_builds() {
        // Pinned: a changed hash would regrow every tree of an existing save.
        assert_eq!(placement_seed(&[11, 22, 33, 44], 0x00, 0x00_1234), Some(11));
        assert_eq!(placement_seed(&[11, 22, 33, 44], 0x03, 0x00_9ABC), Some(33));
    }

    fn synthetic(exists: &dyn Fn(&str) -> bool) -> Prepared {
        let bytes = crate::generate::tests::Synth::tree().bytes();
        Prepared::new(&bytes, Some("leaves.dds"), None, exists).expect("it reads")
    }

    /// TREE-GEN-009: two of a record's seeds give two vertex buffers; a record
    /// with none grows from the definition's main seed (tag 2005).
    #[test]
    fn each_seed_is_its_own_variant_and_a_record_with_none_takes_the_main_seed() {
        let prepared = synthetic(&|_| true);
        assert_eq!(prepared.seeds(&[5, 9, 5]), [5, 9]);
        let (a, b) = (
            prepared.grow(5).expect("grows"),
            prepared.grow(9).expect("grows"),
        );
        assert_ne!(a.bark.positions, b.bark.positions);
        assert_ne!(a.leaves.positions, b.leaves.positions);

        assert_eq!(prepared.read.main_seed, 1234);
        assert_eq!(prepared.seeds(&[]), [1234]);
        let unseeded = crate::import::grow_prepared(prepared.clone(), None).expect("grows");
        assert_eq!(unseeded.seed, 1234, "the engine's route grows the main seed");
    }

    /// TREE-GEN-017: a texture that does not resolve is reported by every path
    /// tried: the bark as the reason a variant is Partial, foliage and fronds
    /// as parts left out (TREE-GEN-031).
    #[test]
    fn a_texture_that_does_not_resolve_is_reported_by_path() {
        let prepared = synthetic(&|_| false);
        let result = prepared.grow(5);
        assert_eq!(
            super::super::Outcome::of(&result),
            super::super::Outcome::Partial
        );
        let reasons = prepared.reasons(&result);
        assert_eq!(reasons.len(), 1, "{reasons:?}");
        assert!(reasons[0].contains("does not resolve"), "{reasons:?}");
        let bark = &prepared.textures.bark.tried;
        assert!(!bark.is_empty());
        for path in bark {
            assert!(
                reasons[0].contains(path.as_str()),
                "{path} not in {reasons:?}"
            );
        }

        let tree = result.expect("a Partial variant has geometry");
        let left_out = prepared.left_out(&tree);
        let foliage = left_out
            .iter()
            .find(|(part, _)| *part == Part::Foliage)
            .expect("foliage is left out");
        assert!(
            foliage.1.iter().any(|p| p.ends_with("leaves.dds")),
            "{foliage:?}"
        );
        assert_eq!(foliage.1, prepared.textures.foliage.tried);

        // With everything resolving, nothing is reported.
        let whole = synthetic(&|_| true);
        let result = whole.grow(5);
        assert!(whole.reasons(&result).is_empty());
        assert!(whole.left_out(&result.expect("grows")).is_empty());
    }

    #[test]
    fn repeated_seeds_count_once_and_a_record_with_none_picks_nothing() {
        assert_eq!(placement_seed(&[7, 7, 7], 0, 5), Some(7));
        assert_eq!(placement_seed(&[], 0, 5), None);
        assert_eq!(variant_seeds(&[], Some(9)), [Some(9)]);
        assert_eq!(variant_seeds(&[3, 4, 3], Some(9)), [Some(3), Some(4)]);
    }
}
