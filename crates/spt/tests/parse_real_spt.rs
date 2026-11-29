//! Corpus-integration tests for the `.spt` reader.
//!
//! Env-var gated and `#[ignore]`d, like `crates/nif/tests/parse_real_nifs.rs`:
//! they need vanilla archives on disk. The gate is the TREE PRD's Phase 1
//! exit: **every** `.spt` of the three games and Shivering Isles walks to its
//! last byte, every curve parses and every level is attributed. Every file
//! must also decode for the generator, and generating it must neither panic
//! nor emit a number that is not finite (TREE-GEN-012).
//!
//! The generation check says nothing about any one model's result, and must
//! not: some of these files are held out (TREE-VER-011, -013).
//!
//! ## Usage
//!
//! ```bash
//! BYROREDUX_FNV_DATA="/path/to/Fallout New Vegas/Data" \
//!     cargo test -p byroredux-spt --release \
//!     --test parse_real_spt -- --ignored --nocapture
//! ```
//!
//! Same env-var convention as the other real-corpus tests
//! (`BYROREDUX_FNV_DATA` / `_FO3_DATA` / `_OBL_DATA`).

use byroredux_bsa::BsaArchive;
use byroredux_spt::generate::{
    Choices, Definition, LeafShape, Limits, TextureSources, TreeInputs, generate,
};
use byroredux_spt::parse_spt;
use std::path::{Path, PathBuf};

/// #3850 — the strict lane for real-data tests.
///
/// `BYROREDUX_REQUIRE_GAME_DATA=1` turns an absent corpus into a hard
/// failure instead of a silent libtest `ok`. Without it the `--ignored`
/// lane — the only lane these `#[ignore]`d tests ever execute in —
/// records a pass for a test that never touched a byte of game data, so
/// a green run is not evidence of anything. This is the Rust-side
/// counterpart of the shell gates' "explicit SKIP with exit code 77,
/// never a pass" rule (`docs/smoke-tests/README.md`, #3003).
#[track_caller]
fn require_game_data(env_var: &str, tried: &std::path::Path) {
    if std::env::var("BYROREDUX_REQUIRE_GAME_DATA").is_ok_and(|v| v != "0") {
        panic!(
            "BYROREDUX_REQUIRE_GAME_DATA is set, but no game data was found: \
             {env_var} is unset (or names a non-directory) and the default \
             {tried:?} is not a directory"
        );
    }
}

fn data_dir(env_var: &str, fallback: &str) -> Option<PathBuf> {
    if let Some(v) = std::env::var(env_var).ok().filter(|s| !s.is_empty()) {
        let p = PathBuf::from(&v);
        if p.exists() {
            return Some(p);
        }
        panic!("{env_var} points to {v:?}, which does not exist");
    }
    let p = PathBuf::from(fallback);
    if p.exists() {
        return Some(p);
    }
    require_game_data(env_var, &p);
    None
}

/// Walk every `.spt` of one archive and require all of them to read whole.
/// `expected` is the vanilla file count, so a file that drops out of the
/// listing cannot shrink the gate.
fn assert_archive_reads_whole(bsa_path: &Path, label: &str, expected: usize) {
    let archive = BsaArchive::open(bsa_path).expect("open BSA");
    let files: Vec<String> = archive
        .list_files()
        .into_iter()
        .filter(|f| f.to_ascii_lowercase().ends_with(".spt"))
        .map(str::to_string)
        .collect();
    assert_eq!(files.len(), expected, "[{label}] `.spt` files listed");

    let (mut entries, mut curves) = (0, 0);
    let mut failures = Vec::new();
    for path in &files {
        let bytes = archive
            .extract(path)
            .unwrap_or_else(|e| panic!("[{label}] extract {path}: {e}"));
        let scene = parse_spt(&bytes).unwrap_or_else(|e| panic!("[{label}] parse {path}: {e}"));
        entries += scene.entries.len();
        if let Some(stop) = scene.stop {
            failures.push(format!("{path}: {stop}"));
            continue;
        }
        for (tag, curve) in scene.curves() {
            curves += 1;
            if curve.is_none() {
                failures.push(format!(
                    "{path}: tag {tag} holds text outside the curve grammar"
                ));
            }
        }
        if scene.levels().is_none() {
            failures.push(format!("{path}: levels not attributed"));
        }
        match Definition::read(&scene, Limits::FULL.levels) {
            Err(fallback) => failures.push(format!("{path}: {fallback}")),
            Ok(read) => {
                // Every texture source on, so that the leaves are built too.
                let inputs = TreeInputs {
                    definition: &read.definition,
                    seed: 1,
                    leaf: LeafShape::default(),
                    textures: TextureSources {
                        bark: true,
                        foliage: true,
                        fronds: false,
                    },
                };
                // Which outcome is deliberately not looked at.
                if let Ok(tree) = generate(&inputs, &Choices::default(), &Limits::FULL) {
                    let mut vertices = tree.bark.positions.iter().chain(&tree.leaves.positions);
                    if !vertices.all(|v| v.iter().all(|c| c.is_finite())) {
                        failures.push(format!("{path}: a vertex that is not finite"));
                    }
                }
            }
        }
    }
    eprintln!(
        "[{label}] {} files, {entries} entries, {curves} curves, {} failures",
        files.len(),
        failures.len()
    );
    assert!(failures.is_empty(), "[{label}] {failures:#?}");
}

#[test]
#[ignore = "needs FNV game data on disk"]
fn parse_rate_fnv_spt() {
    let Some(data) = data_dir(
        "BYROREDUX_FNV_DATA",
        "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data",
    ) else {
        eprintln!("[FNV] skip: BYROREDUX_FNV_DATA unset and fallback missing");
        return;
    };
    assert_archive_reads_whole(&data.join("Fallout - Meshes.bsa"), "FNV", 10);
}

#[test]
#[ignore = "needs FO3 game data on disk"]
fn parse_rate_fo3_spt() {
    let Some(data) = data_dir(
        "BYROREDUX_FO3_DATA",
        "/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data",
    ) else {
        eprintln!("[FO3] skip: BYROREDUX_FO3_DATA unset and fallback missing");
        return;
    };
    assert_archive_reads_whole(&data.join("Fallout - Meshes.bsa"), "FO3", 10);
}

/// Oblivion and Shivering Isles, from one Data directory.
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn parse_rate_oblivion_spt() {
    let Some(data) = data_dir(
        "BYROREDUX_OBL_DATA",
        "/mnt/data/SteamLibrary/steamapps/common/Oblivion/Data",
    ) else {
        eprintln!("[OBL] skip: BYROREDUX_OBL_DATA unset and fallback missing");
        return;
    };
    assert_archive_reads_whole(&data.join("Oblivion - Meshes.bsa"), "OBL", 113);
    assert_archive_reads_whole(&data.join("DLCShiveringIsles - Meshes.bsa"), "SI", 26);
}
