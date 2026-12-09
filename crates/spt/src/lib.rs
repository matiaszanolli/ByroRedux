//! SpeedTree `.spt` binary parser — pre-Skyrim era.
//!
//! Oblivion (2006) ships SpeedTree 4.x, Fallout 3 (2008) and Fallout
//! New Vegas (2010) ship SpeedTree 5.x. Both eras serialise as
//! external `.spt` files referenced by TREE records' MODL field.
//! Skyrim and later dropped `.spt` entirely — tree geometry got baked
//! into NIFs rooted at `BSTreeNode`. The Skyrim+ path lives in
//! `crates/nif/`; this crate is for the pre-Skyrim era only.
//!
//! ## Why a clean-room reverse-engineering job
//!
//! IDV (the SpeedTree vendor) never released a public file format
//! spec. OpenMW explicitly skips `.spt` files with `"Ignoring
//! SpeedTree data file"` (`components/resource/scenemanager.cpp`),
//! and OpenMW's TES4 TREE record loader (`loadtree.cpp`) skips every
//! SpeedTree-specific subrecord. There is no upstream decoder to
//! lean on. The only path forward is corpus-driven reverse
//! engineering: stat-sweep every `.spt` in vanilla FO3 / FNV /
//! Oblivion BSAs, identify common headers, partition into sections,
//! validate geometry/leaf splits against the cross-referenced TREE
//! record's ICON / SNAM / CNAM / BNAM data.
//!
//! See `docs/format-notes.md` for the running observation log. The
//! recon harness (feature `recon`) is the tool that produces it.
//!
//! ## Project policy — no SDK linkage, no SDK paraphrasing
//!
//! Per the project's proprietary-dependency rule (memory:
//! `proprietary_dependencies.md`), we parse SpeedTree data but never
//! link the IDV SDK, copy SDK headers, or paraphrase SDK documentation
//! verbatim. Findings in `docs/format-notes.md` describe only black-box
//! observations from the corpus.
//!
//! ## Status
//!
//! The reader walks a whole `.spt` ([`parse_spt`] → [`SptScene`]): curves
//! parse into control points and settings group into levels
//! ([`SptScene::levels`]). The generator ([`generate`], TREE PRD Phase 2) grows
//! a trunk, branches and leaf cards from it, and [`import_generated`] turns a
//! variant into an `ImportedScene`. The placeholder import
//! ([`import_spt_scene`]) draws a yaw-billboard quad.
//! The `recon` feature holds the corpus tools behind `docs/`.

pub mod curve;
pub mod generate;
pub mod import;
pub mod level;
pub mod names;
pub mod parser;
pub mod review;
pub mod scene;
pub mod stream;
pub mod tag;
pub mod textures;
pub mod version;

#[cfg(feature = "recon")]
pub mod recon;

/// The bytes of a small synthetic `.spt` the generator grows into a tree with
/// a trunk, two branch levels and leaf cards, from no game data. For tests
/// (feature `test-support`).
#[cfg(feature = "test-support")]
pub fn synthetic_definition() -> Vec<u8> {
    generate::tests::Synth::tree().bytes()
}

pub use curve::{Curve, CurvePoint, parse_curve};
pub use import::{
    GeneratedVariant, GrownVariant, SptImportParams, grow_prepared, grow_variant, import_generated,
    import_spt_scene, import_variant,
};
pub use level::{Component, Generation, Level};
pub use parser::{Item, StopReason, Walk, WalkStop, parse_spt, walk};
pub use scene::{SptScene, SptValue, TagEntry};
pub use stream::SptStream;
pub use tag::{SptTagKind, dispatch_tag};
pub use version::{SpeedTreeVariant, detect_variant};
