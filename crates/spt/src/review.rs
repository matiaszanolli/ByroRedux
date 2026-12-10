//! What the owner has judged, and which trees are the originals (TREE PRD
//! `TREE-VER-017`, `-018`, `-024`).
//!
//! Two checked-in text files, both read here with no dependency:
//!
//! - the **review ledger**: one owner verdict per model, with a hash of the
//!   full-detail output that was judged. A verdict applies only while that hash
//!   still matches ([`Ledger::status`]).
//! - the **original manifest**: one fingerprint of the `TREE-GEN-030` inputs
//!   for every `.spt` `TREE` record of the three base masters
//!   ([`Manifest::contains`]).
//!
//! Both fingerprints are FNV-1a over fixed little-endian bytes, so they do not
//! move with the compiler, the platform or a library's hasher. They detect
//! change; they are not a defence against a deliberate collision.

use crate::generate::{Tree, TreeTextures};
use std::collections::BTreeMap;

/// FNV-1a, 64 bit. The one definition: the species split orders by it too.
use byroredux_core::hash::{FNV1A_64_OFFSET, fnv1a_64_extend};

/// FNV-1a 64-bit hash state, initialized to the canonical offset.
type FNVState = u64;

/// Incremental FNV-1a hash step: same as `Fnv1a::bytes`.
fn fhv1a_step(state: u64, bytes: &[u8]) -> u64 {
    fnv1a_64_extend(state, bytes.iter().copied())
}

/// Variant hash: full-detail output fingerprint.
pub fn variant_hash(tree: &Tree, textures: &TreeTextures) -> u64 {
    let mut h = FNV1A_64_OFFSET;
    for (positions, uvs, indices) in [
        (&tree.bark.positions, &tree.bark.uvs, &tree.bark.indices),
        (
            &tree.leaves.positions,
            &tree.leaves.uvs,
            &tree.leaves.indices,
        ),
    ] {
        h = fhv1a_step(h, &positions.len().to_le_bytes());
        for v in positions.iter().flatten() {
            h = fhv1a_step(h, &v.to_le_bytes());
        }
        for v in uvs.iter().flatten() {
            // hash each f32 value's bit pattern
            let bits = v.to_bits();
            h = fhv1a_step(h, &bits.to_le_bytes());
        }
        h = fhv1a_step(h, &indices.len().to_le_bytes());
        for &i in indices {
            h = fhv1a_step(h, &i.to_le_bytes());
        }
    }
    for resolution in [&textures.bark, &textures.foliage, &textures.fronds] {
        let path = resolution.found.as_ref().map(|p| p.to_ascii_lowercase());
        h = fhv1a_step(h, path.as_deref().map(|s| s.as_bytes()).unwrap_or(&[]));
    }
    h
}

/// One variant's hash, with what names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantHash {
    pub game: String,
    pub editor_id: String,
    /// `None` for a record with no seed whose definition could not be read.
    pub seed: Option<u32>,
    /// [`variant_hash`], or `None` when the variant has no geometry
    /// (a Fallback): that is a state to be judged too.
    pub hash: Option<u64>,
}

/// A model's hash: every variant of it, in every game and record that names it,
/// in a fixed order. A verdict on a model so covers all of them
/// (`TREE-VER-018`): if any variant's output changes, it returns to unreviewed.
pub fn model_hash(variants: &[VariantHash]) -> u64 {
    let mut sorted: Vec<&VariantHash> = variants.iter().collect();
    sorted.sort_by(|a, b| (&a.game, &a.editor_id, a.seed).cmp(&(&b.game, &b.editor_id, b.seed)));
    let mut h = FNV1A_64_OFFSET;
    h = fhv1a_step(h, &sorted.len().to_le_bytes());
    for v in sorted {
        h = fhv1a_step(h, &v.game.as_bytes());
        h = fhv1a_step(h, &v.editor_id.as_bytes());
        h = fhv1a_step(h, &v.seed.map(u32::to_le_bytes).as_ref().map(|b| &b[..]).unwrap_or(&[]));
        h = fhv1a_step(h, v.hash.map(u64::to_le_bytes).as_ref().map(|b| &b[..]).unwrap_or(&[]));
    }
    h
}

/// The generator version a held-out score belongs to (`TREE-VER-022`, `-023`):
/// every model's [`model_hash`], in a fixed order. Any change to what the
/// generator draws for any record changes it.
pub fn generator_version(models: &[(String, u64)]) -> u64 {
    let mut sorted: Vec<&(String, u64)> = models.iter().collect();
    sorted.sort();
    let mut h = FNV1A_64_OFFSET;
    h = fhv1a_step(h, &sorted.len().to_le_bytes());
    for (model, hash) in sorted {
        h = fhv1a_step(h, model.as_bytes());
        h = fhv1a_step(h, &hash.to_le_bytes());
    }
    h
}

/// The `TREE` fields that decide whether a tree is an original
/// (`TREE-GEN-030`), as the record authors them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordFields {
    /// `MODL`.
    pub model: String,
    /// `ICON`.
    pub icon: String,
    /// `SNAM`, in authored order.
    pub seeds: Vec<u32>,
    /// `CNAM` as its eight values: seven `f32` bit patterns and the shadow
    /// radius; `None` without one.
    pub cnam: Option<[u32; 8]>,
    /// `OBND`; `None` without one.
    pub obnd: Option<[i16; 6]>,
    /// `BNAM`: width, height.
    pub bnam: Option<(f32, f32)>,
    /// `MODB`.
    pub modb: f32,
}

/// The fingerprint of one record's `TREE-GEN-030` inputs: the definition's
/// bytes and the record's fields, paths compared without case.
pub fn fingerprint(definition: &[u8], record: &RecordFields) -> u64 {
    let lower = |s: &str| s.to_ascii_lowercase();
    let mut h = FNV1A_64_OFFSET;
    h = fhv1a_step(h, definition);
    h = fhv1a_step(h, lower(&record.model).as_bytes());
    h = fhv1a_step(h, lower(&record.icon).as_bytes());
    h = fhv1a_step(h, &record.seeds.len().to_le_bytes());
    for &s in &record.seeds {
        h = fhv1a_step(h, &u32::to_le_bytes(s));
    }
    h
}
