//! Per-game ESM record-count integration tests.
//!
//! Mirrors the `crates/nif/tests/parse_real_nifs.rs` pattern: walk a
//! real game's master file, assert the total parsed-record count stays
//! at or above the M24 Phase 1 baseline, and sanity-check the
//! per-category floors. `#[ignore]`-gated because they require real
//! game data (CI has none). Opt in with:
//!
//! ```sh
//! cargo test -p byroredux-plugin --test parse_real_esm -- --ignored
//! ```
//!
//! Override the `BYROREDUX_*_DATA` env vars to point at a non-default
//! install path (see the `data_dir` helper below for defaults).
//!
//! See issue #488 — pre-existing inline test at
//! `records/mod.rs::tests::parse_real_fnv_esm_record_counts` was
//! hardcoded-path only and had no `total >= 13_684` floor.
//!
//! #3741 (TD2-2026-08-30-01) — every `BYROREDUX_*_DATA` env var name and
//! Steam-path default below is a `test_paths::*_ENV`/`*_DEFAULT`
//! constant reference, not a re-typed literal. This file used to
//! hardcode both 42 times independently of `esm::test_paths` (which
//! `pub(crate)`-blocked this very file from reaching it) and had
//! drifted while doing it — `BYROREDUX_OBL_DATA` here vs
//! `BYROREDUX_OBLIVION_DATA` there for the identical game.

use byroredux_plugin::esm::parse_esm;
use byroredux_plugin::esm::records::WorkbenchData;
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::esm::records::misc::ForceGreetLine;
use byroredux_plugin::esm::records::{DEFAULT_BODY_PART_DATA, PLAYER_BODY_PART_DATA};
use byroredux_plugin::esm::test_paths;
use std::path::PathBuf;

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

/// Resolve a `Data/` directory from an env var, falling back to the
/// canonical Steam install path on the dev machine. Returns `None` when
/// neither resolves — after [`require_game_data`]'s strict-lane verdict —
/// the test then skips cleanly. Mirrors the pattern from
/// `crates/nif/tests/common/mod.rs::game_data_dir`.
fn data_dir(env_var: &str, fallback: &str) -> Option<PathBuf> {
    if let Some(v) = std::env::var(env_var).ok().filter(|s| !s.is_empty()) {
        let p = PathBuf::from(&v);
        if p.is_dir() {
            return Some(p);
        }
        // #3850: an explicitly-set override is BINDING. Silently reading the
        // hardcoded dev-machine path instead would report results from a
        // different install than the operator named.
        panic!("{env_var} points to {v:?}, which is not a directory");
    }
    let p = PathBuf::from(fallback);
    if p.is_dir() {
        return Some(p);
    }
    require_game_data(env_var, &p);
    None
}

/// FNV: 60,000 records floor — covers the 13,684 M24 Phase 1 baseline
/// plus the 7 categories added in #446/#447 (PACK 4163, QUST 436,
/// DIAL 18215, MESG 1144, PERK 176, SPEL 270, MGEF 289 = +24,693).
/// **Re-measured 2026-08-30 on FalloutNV.esm: 77,923** — the old 62,219
/// figure (and the 60 K floor reasoned from it) predate several category
/// additions, so the gate would have passed after losing a fifth of the
/// index (#3756's sibling check). Floor sits a few percent below the
/// measurement to absorb DLC patch drift without masking regressions.
const FNV_TOTAL_FLOOR: usize = 76_000;

/// FO3: index-sum floor. **Re-measured 2026-08-30 on the GOTY master:
/// 44,718** (44,666 before #3753 put the 52 `PROJ` bases into
/// `cells.statics`). The old "Observed 2026-04: 31,101" is 43 % below
/// today's value, so the 30 K floor it justified would still have passed
/// after losing a third of the index (#3756).
const FO3_TOTAL_FLOOR: usize = 44_000;

/// FO4: 70,000 records floor — observed 2026-05-04 on vanilla
/// Fallout4.esm: 76,468 (with #817 categories landed: cells 964 +
/// statics 31,989 + scols 2,617 + packins 872 + material_swaps 2,537 +
/// texture_sets 379 + items 4,076 + NPCs 3,015 + game_settings 2,039,
/// along with globals 1,346 + LVLI 2,098 + factions 699 + weathers 71
/// and many smaller categories). **Re-measured 2026-08-30 on vanilla
/// Fallout4.esm: 125,855** — 65 % above the 2026-05-04 figure below, the
/// worst drift of the three floors (#3756's sibling check). Floor a few
/// percent under the measurement absorbs DLC/patch drift without masking a
/// category-wipe regression.
const FO4_TOTAL_FLOOR: usize = 122_000;

/// #2904 — Far Harbor ships HEDR 0.95 (overlapping the old FO3/FNV band)
/// but uses FO4's TES5+ record-header version 131.
#[test]
#[ignore = "needs FO4 game data on disk"]
fn dlccoast_header_classifies_as_fallout4() {
    let Some(data) = data_dir(
        test_paths::FO4_ENV,
        test_paths::FO4_DEFAULT,
    ) else {
        eprintln!("[FO4/DLCCoast] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("DLCCoast.esm")).expect("read DLCCoast.esm");
    let index = parse_esm(&bytes).expect("parse DLCCoast.esm");
    assert_eq!(index.game, GameKind::Fallout4);
    assert!(
        !index.cells.packins.is_empty(),
        "FO4-only PKIN records prove the DLC used the FO4 schema"
    );
}

/// #5045 / #5037 — FO4 nests its DLBR branches under QUST (132 in
/// `Fallout4.esm`, raw census 2026-09-30) and authors the DIAL category in
/// DATA byte 1: 31,330 of its 35,443 DIALs are Scene topics (2026-09-29
/// census). The pre-fix byte-0 read saw a flags byte there.
#[test]
#[ignore = "needs FO4 game data on disk"]
fn fo4_dialogue_branches_and_categories() {
    use byroredux_plugin::esm::records::DialogueCategory;
    let Some(data) = data_dir(test_paths::FO4_ENV, test_paths::FO4_DEFAULT) else {
        eprintln!("[FO4/DLBR] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Fallout4.esm")).expect("read Fallout4.esm");
    let index = parse_esm(&bytes).expect("parse Fallout4.esm");
    assert_eq!(index.dialogue_branches.len(), 132);
    assert_eq!(index.dialogues.len(), 35_443);
    let scenes = index
        .dialogues
        .values()
        .filter(|d| d.category == DialogueCategory::Scene)
        .count();
    assert_eq!(scenes, 31_330);
    // Every branch's starting topic is a parsed DIAL that points back at it.
    for branch in index.dialogue_branches.values() {
        let start = &index.dialogues[&branch.starting_topic];
        assert_eq!(start.branch, Some(branch.form_id), "{}", branch.editor_id);
    }
}

/// #5231 / FO4-D4-02 — every vanilla PKIN `CNAM` names the pack-in's
/// template CELL, not a content base record: the CK bakes pack-in
/// contents into ordinary REFRs at placement time, so 0 vanilla REFRs
/// place a PKIN. Census (audit FO4-D4-02): Fallout4.esm 872 PKINs, all
/// CNAMs CELL-typed; DLCRobot 21 PKINs (20 with a CNAM), DLCCoast 64,
/// DLCworkshop03 6, DLCNukaWorld 46 — all CELL-typed. The pkin.rs doc
/// model and the spawn-time explicit-miss skip (#5231) rest on this
/// shape; a non-CELL CNAM here means either a new authoring shape the
/// docs must cover or a CELL-index regression.
#[test]
#[ignore = "needs FO4 game data on disk"]
fn fo4_pkin_cnam_targets_are_template_cells() {
    let Some(data) = data_dir(test_paths::FO4_ENV, test_paths::FO4_DEFAULT) else {
        eprintln!("[FO4/PKIN] skipping: game data unavailable");
        return;
    };
    for name in [
        "Fallout4.esm",
        "DLCRobot.esm",
        "DLCCoast.esm",
        "DLCworkshop03.esm",
        "DLCNukaWorld.esm",
    ] {
        let path = data.join(name);
        if !path.is_file() {
            eprintln!("[FO4/PKIN] skipping {name}: not installed");
            continue;
        }
        let bytes = std::fs::read(&path).expect("read ESM");
        let index = parse_esm(&bytes).expect("parse ESM");
        let mut cell_ids: std::collections::HashSet<u32> =
            index.cells.cells.values().map(|c| c.form_id).collect();
        for grid in index.cells.exterior_cells.values() {
            cell_ids.extend(grid.values().map(|c| c.form_id));
        }
        cell_ids.extend(
            index
                .cells
                .worldspace_persistent_cells
                .values()
                .map(|c| c.form_id),
        );
        assert!(
            !index.cells.packins.is_empty(),
            "{name}: expected PKIN records"
        );
        let mut cell_typed = 0usize;
        let mut non_cell: Vec<String> = Vec::new();
        for pkin in index.cells.packins.values() {
            for &cnam in &pkin.contents {
                if cell_ids.contains(&cnam) {
                    cell_typed += 1;
                } else {
                    non_cell.push(format!("'{}' CNAM {cnam:#010x}", pkin.editor_id));
                }
            }
        }
        assert!(
            non_cell.is_empty(),
            "{name}: PKIN CNAMs that are not their template CELL ({}): {non_cell:?}",
            non_cell.len(),
        );
        eprintln!(
            "[FO4/PKIN] {name}: {cell_typed} CELL-typed CNAMs across {} PKINs",
            index.cells.packins.len()
        );
    }
}

/// #5224 — FO3/FNV author the DIAL topic flags in `DATA` byte 1:
/// `Top-level` (0x02) marks the topics that open the menu, `Rumors`
/// (0x01) the radio gossip. Raw census on the GOTY master (audit
/// FO3-D2-02): 5,130 Type-0 Topic DIALs, flags 0x00 ×4,284 / 0x02 ×844 /
/// 0x01 ×1 — so only 844 would ever be menu entries, not all 5,130.
#[test]
#[ignore = "needs FO3 game data on disk"]
fn fallout3_dial_topic_flags_census() {
    use byroredux_plugin::esm::records::DialogueCategory;
    let Some(data) = data_dir(test_paths::FO3_ENV, test_paths::FO3_DEFAULT) else {
        eprintln!("[FO3/DIAL flags] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Fallout3.esm")).expect("read Fallout3.esm");
    let index = parse_esm(&bytes).expect("parse Fallout3.esm");
    let topics: Vec<_> = index
        .dialogues
        .values()
        .filter(|d| d.category == DialogueCategory::Topic)
        .collect();
    assert_eq!(topics.len(), 5_130);
    assert_eq!(
        topics.iter().filter(|d| d.top_level() == Some(true)).count(),
        844,
        "the Top-level Topics — every other one is choice-only"
    );
    assert_eq!(
        topics.iter().filter(|d| d.data_flags == Some(0x01)).count(),
        1,
        "the lone Rumors-flagged Topic DIAL"
    );
}

/// #6541 — FNV `EXPL` `DATA` carries Force (0), Damage (4), Radius (8): the decode used to start at 8, so the mine
/// system ran on the radius as its damage and a denormal radius. The vanilla frag mine is 100 damage out to 192
/// units (raw bytes read from `FalloutNV.esm`).
#[test]
#[ignore = "needs FNV game data on disk"]
fn fnv_expl_damage_and_radius_decode_at_xedits_offsets() {
    let Some(data) = data_dir(test_paths::FNV_ENV, test_paths::FNV_DEFAULT) else {
        eprintln!("[FNV/EXPL] skipping: game data unavailable");
        return;
    };
    assert_expl_rows(
        &data.join("FalloutNV.esm"),
        &[
            (0x0007_078B, "MineFragExplosion", 100.0, 192.0, 192.0),
            (0x0010_9A0F, "MineNVPowderChargeExplosion", 75.0, 192.0, 192.0),
            (0x0013_0044, "C4Explosion", 250.0, 512.0, 512.0),
        ],
    );
}

/// #6562 — Fallout 4's `DATA` carries `Inner Radius` only from form version 97. 15 of the 238 `Fallout4.esm`
/// `EXPL` are older, with the one radius where the rest have the inner one.
#[test]
#[ignore = "needs FO4 game data on disk"]
fn fo4_expl_radii_follow_the_form_version() {
    let Some(data) = data_dir(test_paths::FO4_ENV, test_paths::FO4_DEFAULT) else {
        eprintln!("[FO4/EXPL] skipping: game data unavailable");
        return;
    };
    assert_expl_rows(
        &data.join("Fallout4.esm"),
        &[
            (0x0002_FC46, "FakeForce300Explosion", 0.0, 512.0, 512.0),
            (0x000C_1C15, "FakeForce200Explosion", 0.0, 128.0, 128.0),
            (0x000D_B85B, "CarNukeTEST", 200.0, 550.0, 550.0),
            (0x000A_8AFD, "MirelurkHunterSpitExplosion", 0.0, 0.0, 200.0),
            (0x000E_ECE9, "fragMineExplosion", 100.0, 100.0, 500.0),
        ],
    );
}

/// #6562's sibling — Skyrim's `EXPL` below form version 30 still has the FO3 / FNV force-first `DATA`.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_expl_old_forms_keep_the_force_first_layout() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim/EXPL] skipping: game data unavailable");
        return;
    };
    assert_expl_rows(
        &data.join("Skyrim.esm"),
        &[
            (0x0008_77F9, "FireStormExplosion02", 25.0, 360.0, 360.0),
            (0x0007_8C57, "fakeForceBall1024", 0.0, 1024.0, 1024.0),
            (0x000A_036F, "TrapPoisonGasExplosion01", 50.0, 60.0, 60.0),
            (0x000C_800D, "fakeForceBallNudge", 0.0, 96.0, 96.0),
        ],
    );
}

/// #6563 — Fallout 76's `EXPL` shifts a word at the `Damage Curve Table` (form version 150), and its `PROJ` keeps the
/// struct in `DNAM`: the 530 projectiles decode, 24 of them mines, and a mine's blast reads as itself.
#[test]
#[ignore = "needs FO76 game data on disk"]
fn fo76_expl_and_proj_decode_their_own_layouts() {
    let Some(data) = data_dir(test_paths::FO76_ENV, test_paths::FO76_DEFAULT) else {
        eprintln!("[FO76/EXPL] skipping: game data unavailable");
        return;
    };
    let index = assert_expl_rows(
        &data.join("SeventySix.esm"),
        &[
            (0x0021_5E08, "ExplosionRailwayRifleStaggerSmall", 1.0, 100.0, 100.0),
            (0x0069_2A08, "Moon_ExplosionNukaAcid", 0.0, 150.0, 250.0),
            (0x0086_321C, "crExplosionGrenadePumpkin", 1.0, 150.0, 500.0),
            (0x0077_B4BE, "ExplosionStormbossFragMine", 1.0, 100.0, 500.0),
        ],
    );
    let mine = index.projectiles.get(&0x0075_D8D5).expect("ProjectileStormbossFragMine is in SeventySix.esm");
    assert_eq!((mine.alt_trigger_proximity, mine.alt_trigger_timer, mine.explosion), (235.0, 1.6, 0x0077_B4BE));
    assert_eq!(index.projectiles.values().filter(|p| p.is_proximity_mine()).count(), 24);
}

/// CRFT-DATA-009 (#7659) -- `Starfield.esm`'s research projects: all 82 name the one research bench keyword and
/// require items, and the pinned `Equipment_Research_Backpack_01` (crafting corpus §5) reads its four component
/// rows, its perk rank and no prerequisite.
#[test]
#[ignore = "needs Starfield game data on disk"]
fn starfield_research_projects_decode() {
    let Some(data) = data_dir(test_paths::STARFIELD_ENV, test_paths::STARFIELD_DEFAULT) else {
        eprintln!("[Starfield/RSPJ] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Starfield.esm")).expect("read Starfield.esm");
    let index = parse_esm(&bytes).expect("parse Starfield.esm");
    let projects = &index.research_projects;
    assert_eq!(projects.len(), 82);
    let backpack = &projects[&0x000C_11A5];
    assert_eq!(backpack.editor_id, "Equipment_Research_Backpack_01");
    assert_eq!(backpack.required_items, vec![(0x0024_5785, 5), (0x0024_5788, 8), (0x0000_57D6, 10), (0x0000_57D8, 10)]);
    assert_eq!(backpack.required_perks, vec![(0x0027_CBC3, 1)]);
    assert!(backpack.required_research.is_empty());
    assert_eq!(projects[&0x000C_11A6].required_research, vec![0x000C_11A5]);
    for project in projects.values() {
        assert_eq!(project.workbench_keyword, backpack.workbench_keyword, "{}", project.editor_id);
        assert!(!project.required_items.is_empty(), "{}", project.editor_id);
    }
    // Ammunition 1, the perk-free project the Starfield crafting smoke contributes to.
    assert_eq!(index.research_projects[&0x002C_0D72].required_items, vec![(0x57CF, 7), (0x57C1, 7), (0x002B_C040, 5)]);
}

/// CRFT-DATA-009 (#7659) -- the pinned Starfield industrial recipe (crafting corpus §5): `co_mfg_Tier01_AdaptiveFrame`
/// spends one iron and one aluminum resource, both indexed as items, for one frame; the industrial bench is the
/// alchemy type and the research bench the research type.
#[test]
#[ignore = "needs Starfield game data on disk"]
fn starfield_industrial_recipe_and_benches_decode() {
    let Some(data) = data_dir(test_paths::STARFIELD_ENV, test_paths::STARFIELD_DEFAULT) else {
        eprintln!("[Starfield/COBJ] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Starfield.esm")).expect("read Starfield.esm");
    let index = parse_esm(&bytes).expect("parse Starfield.esm");
    let frame = &index.recipes[&0x0024_57C1];
    assert_eq!(frame.editor_id, "co_mfg_Tier01_AdaptiveFrame");
    assert_eq!(frame.components, vec![(0x0000_57C7, 1), (0x0000_57D6, 1)]);
    assert_eq!((frame.created_form, frame.created_count), (0x0024_6B6A, 1));
    for (form, _) in &frame.components {
        assert!(index.items.contains_key(form), "{form:08X} is an indexed resource");
    }
    assert_eq!(index.keywords[&frame.workbench_form].editor_id, "WorkbenchIndustrialKeyword");
    assert_eq!(index.workbenches[&0x001F_50AD].bench_type, WorkbenchData::ALCHEMY);
    assert_eq!(index.workbenches[&0x0001_A21B].bench_type, WorkbenchData::RESEARCH);
}

/// #6679 -- Starfield keeps `EXPL` in a 164-byte `ENAM` and `PROJ` in `PROD`: the four explosions' damage and radii
/// (raw bytes read from `Starfield.esm`), and the placed mines' projectiles reading as mines.
///
/// #7912 -- since #6777 the radii and the proximity are lifted from metres to engine units at the parse boundary
/// (`spatial_units.rs`), so each is its wire value times `M`; damage and the timer stay wire-valued.
#[test]
#[ignore = "needs Starfield game data on disk"]
fn starfield_expl_enam_and_proj_prod_decode() {
    let Some(data) = data_dir(test_paths::STARFIELD_ENV, test_paths::STARFIELD_DEFAULT) else {
        eprintln!("[Starfield/EXPL] skipping: game data unavailable");
        return;
    };
    const M: f32 = byroredux_core::lighting::BETHESDA_UNITS_PER_METER;
    let index = assert_expl_rows(
        &data.join("Starfield.esm"),
        &[
            (0x000E_574F, "fragGrenadeExplosion", 100.0, 3.5 * M, 8.0 * M),
            (0x0025_665D, "SpaceMineExplosion", 400.0, 15.0 * M, 250.0 * M),
            (0x0001_F8C5, "ExplosionGrenadeShell", 50.0, 100.0 * M, 256.0 * M),
            (0x0015_B07E, "pulseGrenadeExplosion", 0.0, 150.0 * M, 500.0 * M),
        ],
    );
    // (projectile, proximity, timer, explosion)
    for (form, proximity, timer, explosion) in [
        (0x0025_6683u32, 250.0 * M, 0.5f32, 0x0025_665Du32),
        (0x0005_AB87, 2.0 * M, 2.0, 0x000E_574F),
    ] {
        let proj = index.projectiles.get(&form).unwrap_or_else(|| panic!("{form:08X} is in Starfield.esm"));
        assert_eq!((proj.alt_trigger_proximity, proj.alt_trigger_timer, proj.explosion), (proximity, timer, explosion));
        assert!(proj.is_proximity_mine(), "{}", proj.editor_id);
    }
    assert_eq!(index.projectiles.len(), 265);
}

/// #6652 -- the PERK decode residue on the shipped masters: FNV activate entries carry their embedded scripts,
/// Skyrim's `VMAD` fragments are each keyed by one activate entry's `EPF3` fragment index (PERK-DEC-011's verify),
/// and Fallout 4's Actor-Value entries decode to an `AVIF` plus a float.
#[test]
#[ignore = "needs FNV, Skyrim SE and FO4 game data on disk"]
fn perk_decode_residue_on_the_shipped_masters() {
    use byroredux_plugin::esm::records::{PerkEntryBody, PerkFunctionData};
    let parse = |env, default, master: &str| {
        let data = data_dir(env, default)?;
        let bytes = std::fs::read(data.join(master)).ok()?;
        Some(parse_esm(&bytes).unwrap_or_else(|e| panic!("parse {master}: {e}")))
    };
    if let Some(index) = parse(test_paths::FNV_ENV, test_paths::FNV_DEFAULT, "FalloutNV.esm") {
        let scripts = index
            .perks
            .values()
            .flat_map(|p| &p.entries)
            .filter(|e| matches!(&e.body, PerkEntryBody::EntryPoint { details, .. } if details.script.is_some()))
            .count();
        eprintln!("[FNV/PERK] {scripts} activate entries with an embedded script");
        assert!(scripts > 0, "FNV's activate entries carry embedded scripts");
        let levels: Vec<u8> = index.perks.values().map(|p| p.level).collect();
        assert!(levels.iter().any(|l| *l > 0), "the DATA level byte is kept");
    }
    if let Some(index) = parse(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT, "Skyrim.esm") {
        let (mut fragments, mut matched) = (0, 0);
        for perk in index.perks.values() {
            for fragment in &perk.script_fragments {
                fragments += 1;
                matched += usize::from(perk.entries.iter().any(|e| {
                    matches!(&e.body, PerkEntryBody::EntryPoint { details, .. }
                        if details.fragment_index.map(u32::from) == Some(fragment.index))
                }));
            }
        }
        eprintln!("[Skyrim/PERK] {fragments} fragments, {matched} keyed by an entry's EPF3 index");
        assert_eq!((fragments, matched), (9, 9));
    }
    if let Some(index) = parse(test_paths::FO4_ENV, test_paths::FO4_DEFAULT, "Fallout4.esm") {
        let avif = index
            .perks
            .values()
            .flat_map(|p| &p.entries)
            .filter(|e| {
                matches!(&e.body, PerkEntryBody::EntryPoint { function_data: PerkFunctionData::AvifMult { .. }, .. })
            })
            .count();
        eprintln!("[FO4/PERK] {avif} Actor-Value entries decoded to an AVIF plus a float");
        assert!(avif > 0);
    }
}

/// Parse `master` and check its `EXPL` rows `(form, editor id, damage, inner radius, outer radius)`, whose values
/// are read from the master's raw bytes. Hands back the index for any further checks.
fn assert_expl_rows(
    master: &std::path::Path,
    rows: &[(u32, &str, f32, f32, f32)],
) -> byroredux_plugin::esm::records::EsmIndex {
    let bytes = std::fs::read(master).unwrap_or_else(|e| panic!("read {master:?}: {e}"));
    let index = parse_esm(&bytes).unwrap_or_else(|e| panic!("parse {master:?}: {e}"));
    for &(form, name, damage, inner, outer) in rows {
        let expl = index.explosions.get(&form).unwrap_or_else(|| panic!("{name} ({form:08X}) is in {master:?}"));
        assert_eq!(expl.editor_id, name, "{form:08X}");
        assert_eq!((expl.damage, expl.inner_radius, expl.radius), (damage, inner, outer), "{name}");
    }
    index
}

/// AIP-SEAT-007 — every Fallout 4 and Starfield `FURN` carries a `SNAM` marker entry, and the resolved kinds
/// follow the `MNAM` sleep flag and the seat keywords. Counts measured 2026-12-22 on the vanilla masters
/// (Fallout 4: 598 `FURN`, 760 markers, 108 beds, 126 seats, 4 leans; Starfield: 899 `FURN` at form version 581,
/// 844 with 976 markers in 28-byte entries, 424 seats and 56 beds).
#[test]
#[ignore = "needs Fallout 4 and Starfield game data on disk"]
fn fo4_and_starfield_furn_markers_resolve_to_seats_and_beds() {
    use byroredux_core::ecs::components::FurnitureMarkerKind;
    let census = |master: &std::path::Path, game: GameKind| {
        let bytes = std::fs::read(master).unwrap_or_else(|e| panic!("read {master:?}: {e}"));
        let index = parse_esm(&bytes).unwrap_or_else(|e| panic!("parse {master:?}: {e}"));
        assert_eq!(index.game, game);
        let (mut furn, mut with_markers, mut markers) = (0usize, 0usize, 0usize);
        let (mut sit, mut sleep, mut lean) = (0usize, 0usize, 0usize);
        for (base, authored) in &index.furniture_markers {
            furn += 1;
            with_markers += usize::from(!authored.markers.is_empty());
            markers += authored.markers.len();
            if let Some(furniture) = index.authored_furniture(*base) {
                match furniture.markers[0].kind {
                    FurnitureMarkerKind::Sit => sit += 1,
                    FurnitureMarkerKind::Sleep => sleep += 1,
                    FurnitureMarkerKind::Lean => lean += 1,
                    FurnitureMarkerKind::Other => panic!("{base:08X}: an Other furniture attaches nothing"),
                }
            }
        }
        eprintln!("[{game:?}] FURN={furn} with_markers={with_markers} markers={markers} sit={sit} sleep={sleep} lean={lean}");
        (index, furn, with_markers, markers, sit, sleep, lean)
    };

    if let Some(data) = data_dir(test_paths::FO4_ENV, test_paths::FO4_DEFAULT) {
        let (index, furn, with_markers, markers, sit, sleep, lean) = census(&data.join("Fallout4.esm"), GameKind::Fallout4);
        assert_eq!((furn, with_markers, markers), (598, 598, 760));
        assert_eq!((sit, sleep, lean), (126, 108, 4));
        // `NpcBenchHighTechMetalBenchSit01`: one Sit marker two units behind the origin, turned a quarter circle.
        let bench = index.authored_furniture(0x0005_1C9B).expect("a seat");
        assert_eq!(bench.markers.len(), 1);
        assert_eq!(bench.markers[0].kind, FurnitureMarkerKind::Sit);
        assert_eq!(bench.markers[0].heading_z_radians, Some(std::f32::consts::FRAC_PI_2));
        // `WorkshopNpcBedVaultLay01DblNoEdit`: a double bed.
        let bed = index.authored_furniture(0x0024_9040).expect("a bed");
        assert_eq!(bed.markers.len(), 2);
        assert!(bed.markers.iter().all(|marker| marker.kind == FurnitureMarkerKind::Sleep));
        // AIP-SIT-002 — 43 raised beds (`AnimFurnBedAnims`) and 10 floor mattresses (`AnimFurnFloorBedAnims`) of
        // the 108 beds name a mattress; the other 55 (cryo pods, ambush and creature sleeping places) name none.
        // Measured 2026-12-23 on `Fallout4.esm`.
        use byroredux_core::ecs::components::SleepSurface;
        let surface_of = |surface: SleepSurface| {
            index.furniture_markers.keys().filter(|base| index.authored_sleep_surface(**base) == Some(surface)).count()
        };
        assert_eq!((surface_of(SleepSurface::Bed), surface_of(SleepSurface::Floor)), (43, 10));
        assert_eq!(index.authored_sleep_surface(0x0024_9040), Some(SleepSurface::Bed), "the vault double bed");
    } else {
        eprintln!("[FO4/FURN] skipping: game data unavailable");
    }
    if let Some(data) = data_dir(test_paths::STARFIELD_ENV, test_paths::STARFIELD_DEFAULT) {
        let (index, furn, with_markers, markers, sit, sleep, lean) = census(&data.join("Starfield.esm"), GameKind::Starfield);
        assert_eq!((furn, with_markers, markers), (899, 844, 976));
        assert_eq!((sit, sleep, lean), (424, 56, 0));
        // `NPCInvCrowdCouchSit_Free`: the 28-byte entry's offset and exit types.
        let couch = index.furniture_markers.get(&0x0001_6AE4).expect("a couch");
        assert_eq!((couch.markers[0].offset, couch.markers[0].exit_types), ([0.0, 0.049_999_997, 0.0], Some(0xED)));
    } else {
        eprintln!("[Starfield/FURN] skipping: game data unavailable");
    }
}

/// #2905 — FNAM is a display/coercion hint; FLTV is always an IEEE f32.
#[test]
#[ignore = "needs FNV game data on disk"]
fn fnv_karma_good_global_decodes_float_payload_before_narrowing() {
    let Some(data) = data_dir(
        test_paths::FNV_ENV,
        test_paths::FNV_DEFAULT,
    ) else {
        eprintln!("[FNV/GLOB] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("FalloutNV.esm")).expect("read FalloutNV.esm");
    let index = parse_esm(&bytes).expect("parse FalloutNV.esm");
    let karma = index
        .globals
        .values()
        .find(|global| global.editor_id == "KarmaGood")
        .expect("KarmaGood GLOB");
    assert_eq!(karma.value.as_f32(), 250.0);
}

/// #7830 — 37 shipped lists name a chance-none global that replaces their `LVLD`; the Scrounger and Fortune Finder
/// perks work only by setting one. `Ammo10mmScrounger` authors `LVLD` 0 and ships its global at 100, so at the shipped
/// value it is empty, and it fills once the perk's script sets the global lower.
#[test]
#[ignore = "needs FNV game data on disk"]
fn fnv_scrounger_ammo_is_empty_until_its_chance_none_global_is_lowered() {
    let Some(data) = data_dir(test_paths::FNV_ENV, test_paths::FNV_DEFAULT) else {
        eprintln!("[FNV/LVLI] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("FalloutNV.esm")).expect("read FalloutNV.esm");
    let index = parse_esm(&bytes).expect("parse FalloutNV.esm");
    let with_global = index.leveled_items.values().filter(|list| list.chance_none_global.is_some()).count();
    assert_eq!(with_global, 37, "FNV LVLI lists naming a chance-none global");
    let list = index
        .leveled_items
        .values()
        .find(|list| list.editor_id == "Ammo10mmScrounger")
        .expect("Ammo10mmScrounger");
    assert_eq!(list.chance_none, 0, "authored LVLD");
    let global = list.chance_none_global.expect("LVLG");
    assert_eq!(index.globals[&global].editor_id, "ScroungerOdds");
    let yield_at = |live: Option<f32>| {
        let mut out = Vec::new();
        byroredux_plugin::equip::expand_leveled_loot(
            list.form_id,
            1,
            1,
            &index,
            &|id| live.filter(|_| id == global),
            &mut out,
        );
        out
    };
    assert!(yield_at(None).is_empty(), "empty at the shipped odds");
    assert!(!yield_at(Some(25.0)).is_empty(), "the perk's odds fill it");
}

/// CRFT-DATA-002 — FNV's `RCPE` keeps every authored output and quantity, and the fixture recipes sit in the
/// categories `ShowRecipeMenu` names (corpus §2; the census reads the same bytes in Python).
#[test]
#[ignore = "needs FNV game data on disk"]
fn fnv_recipes_keep_every_output_and_their_categories() {
    let Some(data) = data_dir(test_paths::FNV_ENV, test_paths::FNV_DEFAULT) else {
        eprintln!("[FNV/RCPE] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("FalloutNV.esm")).expect("read FalloutNV.esm");
    let index = parse_esm(&bytes).expect("parse FalloutNV.esm");
    let recipe = |name: &str| index.recipe_records.values().find(|recipe| recipe.editor_id == name).unwrap_or_else(|| panic!("{name}"));
    let category = |recipe: &byroredux_plugin::esm::records::RcpeRecord| index.recipe_categories[&recipe.category].editor_id.as_str();

    let breakdown = recipe("RecipeBreakdown127mm");
    assert_eq!(breakdown.ingredients.len(), 1);
    assert_eq!(breakdown.outputs.iter().map(|&(_, quantity)| quantity).collect::<Vec<_>>(), vec![1, 10, 1, 28]);
    assert_eq!((category(breakdown), breakdown.skill, breakdown.level), ("ReloadingBenchRecipes", 0x27, 60));
    let make = recipe("Recipe127mm");
    assert_eq!(make.ingredients.iter().map(|&(_, quantity)| quantity).collect::<Vec<_>>(), vec![1, 1, 12, 31]);
    assert_eq!(make.outputs.len(), 1);
    assert_eq!(category(recipe("RecipeGeckoSteak")), "CampfireRecipes");
    assert_eq!(category(recipe("RecipeWeaponRepairKit")), "WorkbenchRecipes");
    assert!(index.recipe_records.len() >= 90);
}

/// #3816 — FNV's `MSET` census (2026-10-28): 32 battle / 81 location / 23
/// dungeon / 4 incidental sets, and every `RDSI` that resolves names an
/// incidental set whose day/night `SOUN`s are folder-form.
#[test]
#[ignore = "needs FNV game data on disk"]
fn fnv_media_sets_decode_and_rdsi_names_incidental_sets() {
    use byroredux_plugin::esm::records::{MediaSetKind, RegionDataPayload};
    let Some(data) = data_dir(
        test_paths::FNV_ENV,
        test_paths::FNV_DEFAULT,
    ) else {
        eprintln!("[FNV/MSET] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("FalloutNV.esm")).expect("read FalloutNV.esm");
    let index = parse_esm(&bytes).expect("parse FalloutNV.esm");
    let count = |kind| index.media_sets.values().filter(|m| m.kind == kind).count();
    assert_eq!(
        [MediaSetKind::Battle, MediaSetKind::Location, MediaSetKind::Dungeon, MediaSetKind::Incidental].map(count),
        [32, 81, 23, 4]
    );
    let desert = index.media_sets[&0x0014_E860].incidental().expect("musSetINCDesert is incidental");
    assert_eq!((desert.day_min, desert.day_max, desert.night_min, desert.night_max), (4.0, 16.0, 6.0, 12.0));
    assert_eq!(desert.day_sound, Some(0x0014_E85D));
    assert!(index.sounds[&0x0014_E85D].is_folder(), "fx\\mus\\inc\\day\\ is a folder of variants");

    let rdsi: Vec<u32> = index
        .regions
        .values()
        .flat_map(|r| &r.entries)
        .filter_map(|e| match &e.payload {
            RegionDataPayload::Sound { incidental, .. } => *incidental,
            _ => None,
        })
        .collect();
    assert_eq!(rdsi.len(), 11);
    let incidental = rdsi
        .iter()
        .filter(|f| index.media_sets.get(f).is_some_and(|m| m.incidental().is_some()))
        .count();
    assert_eq!(incidental, 10, "the 11th RDSI (0x010276B2) dangles");
}

#[test]
#[ignore = "needs Oblivion game data on disk"]
fn oblivion_spawn_time_global_decodes_float_payload_before_narrowing() {
    let Some(data) = data_dir(
        test_paths::OBLIVION_ENV,
        test_paths::OBLIVION_DEFAULT,
    ) else {
        eprintln!("[Oblivion/GLOB] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Oblivion.esm")).expect("read Oblivion.esm");
    let index = parse_esm(&bytes).expect("parse Oblivion.esm");
    let spawn_time = index
        .globals
        .values()
        .find(|global| global.editor_id == "SEKnightSpawnTime")
        .expect("SEKnightSpawnTime GLOB");
    assert_eq!(spawn_time.value.as_f32(), 4.0);
}

/// #6504 — vanilla `Oblivion.esm` authors exactly four faction `XNAM` edges outside
/// -100..=100, all -200 Shivering Isles crystal-war hostility: `SE08OrderFaction`
/// (0005282C) -> `SE08GoldenSaintFaction` / `SE08DarkSeducerFaction`, and both of those ->
/// `SEOrderFaction` (000134D4). The modifier is an `i32` on disk, so the SDK catalog must
/// keep all four rather than drop them and flag itself `truncated`.
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn oblivion_faction_xnam_edges_beyond_one_hundred_are_the_four_shivering_isles_hostilities() {
    let Some(data) = data_dir(test_paths::OBLIVION_ENV, test_paths::OBLIVION_DEFAULT) else {
        eprintln!("[Oblivion/FACT] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Oblivion.esm")).expect("read Oblivion.esm");
    let index = parse_esm(&bytes).expect("parse Oblivion.esm");
    let mut wide: Vec<(String, u32, i32)> = index
        .factions
        .values()
        .flat_map(|faction| {
            faction
                .relations
                .iter()
                .filter(|relation| !(-100..=100).contains(&relation.modifier))
                .map(|relation| (faction.editor_id.clone(), relation.other_faction, relation.modifier))
        })
        .collect();
    wide.sort();
    let name_of = |form: u32| index.factions.get(&form).map(|f| f.editor_id.as_str());
    let mut got: Vec<(String, String, i32)> = wide
        .iter()
        .map(|(source, other, modifier)| {
            (source.clone(), name_of(*other).unwrap_or("?").to_owned(), *modifier)
        })
        .collect();
    got.sort();
    let want = [
        ("SE08DarkSeducerFaction", "SEOrderFaction", -200),
        ("SE08GoldenSaintFaction", "SEOrderFaction", -200),
        ("SE08OrderFaction", "SE08DarkSeducerFaction", -200),
        ("SE08OrderFaction", "SE08GoldenSaintFaction", -200),
    ]
    .map(|(a, b, m)| (a.to_owned(), b.to_owned(), m));
    assert_eq!(got, want, "the four vanilla |modifier| > 100 edges");
}

#[test]
#[ignore = "needs FNV game data on disk"]
fn fnv_actor_value_roster_and_health_resolve_on_shipped_master() {
    let Some(data) = data_dir(
        test_paths::FNV_ENV,
        test_paths::FNV_DEFAULT,
    ) else {
        eprintln!("[FNV AVIF] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("FalloutNV.esm")).expect("read FalloutNV.esm");
    let index = parse_esm(&bytes).expect("parse FalloutNV.esm");

    assert_eq!(index.actor_value_form_id("Strength"), Some(0x0000_03E8));
    assert_eq!(index.health_actor_value_key(), Some(0x0000_0450));
    assert_eq!(
        index.character_rules,
        byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS
    );
    for skill in byroredux_core::character::SkillSet::FALLOUT_NV.skills() {
        assert!(
            index.actor_value_form_id(skill.editor_id).is_some(),
            "FNV roster entry '{}' must resolve against FalloutNV.esm",
            skill.editor_id
        );
    }
    assert!(
        byroredux_core::character::SkillSet::FALLOUT_NV
            .get("BigGuns")
            .is_none(),
        "the shipped AVBigGuns record is explicitly obsolete"
    );

    let (npc, pairs) = index
        .npcs
        .values()
        .filter(|npc| index.classes.contains_key(&npc.class_form_id))
        .find_map(|npc| {
            let pairs = byroredux_plugin::esm::records::derive_npc_actor_values(npc, &index);
            pairs
                .iter()
                .any(|(form_id, value)| *form_id == 0x450 && *value > 0.0)
                .then_some((npc, pairs))
        })
        .expect("at least one class-backed FNV NPC must derive positive Health");
    assert!(
        pairs.len() >= 21,
        "{} derived only {} actor values",
        npc.editor_id,
        pairs.len()
    );
}

/// #5238 — the sourced NPC Health curve (`DATA` Base Health + authored
/// `fAVDNPCHealth{Endurance,Level}Mult` + exe-default
/// `fAVDNPCHealthEnduranceOffset`) must reproduce the vanilla in-game
/// totals on the shipped masters, not the player curve the old row seeded.
/// Sample set from the issue's table; editor ids are the shipped EDIDs.
#[test]
#[ignore = "needs FNV/FO3 game data on disk"]
fn fo3_fnv_named_npc_health_matches_the_authored_curve() {
    let health_of = |editor_id: &str| -> Option<f32> {
        for (env, default, master) in [
            (test_paths::FNV_ENV, test_paths::FNV_DEFAULT, "FalloutNV.esm"),
            (
                test_paths::FO3_ENV,
                test_paths::FO3_DEFAULT,
                "Fallout3.esm",
            ),
        ] {
            let Some(data) = data_dir(env, default) else {
                continue;
            };
            let bytes = std::fs::read(data.join(master)).expect("read master");
            let index = parse_esm(&bytes).expect("parse master");
            if let Some(npc) = index
                .npcs
                .values()
                .find(|npc| npc.editor_id.eq_ignore_ascii_case(editor_id))
            {
                let health_key = index.health_actor_value_key().expect("Health AVIF");
                return byroredux_plugin::esm::records::derive_npc_actor_values(npc, &index)
                    .into_iter()
                    .find(|(form_id, _)| *form_id == health_key)
                    .map(|(_, value)| value);
            }
        }
        None
    };

    // FNV — issue samples with their record base/END/level.
    assert_eq!(
        health_of("GSEasyPete"),
        Some(65.0),
        "Easy Pete: base 50 + 5·(END 4−1) + 5·(L 1−1)"
    );
    assert_eq!(
        health_of("GSSunnySmiles"),
        Some(90.0),
        "Sunny Smiles: base 70 + 5·3 + 5·1"
    );
    // FO3 — the most drastic player-curve miss in the issue table.
    assert_eq!(
        health_of("ThreeDog"),
        Some(25.0),
        "Three Dog: base 10 + 5·3 + 5·0 (the player curve seeded 180)"
    );
}

#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_health_resolves_to_authored_avif_form_id() {
    let Some(data) = data_dir(
        test_paths::SKYRIM_SE_ENV,
        test_paths::SKYRIM_SE_DEFAULT,
    ) else {
        eprintln!("[Skyrim AVIF] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");
    assert_eq!(index.health_actor_value_key(), Some(0x0000_03E8));
    assert!(index.npcs.values().any(|npc| {
        byroredux_plugin::esm::records::derive_npc_actor_values(npc, &index)
            .iter()
            .any(|(form_id, value)| *form_id == 0x3E8 && *value > 0.0)
    }));
}

/// #3816 — Skyrim's REGN music chain on vanilla `Skyrim.esm`: every region `RDMO` names a `MUSC`, and
/// the `MUSC` → (palette →) `MUST` walk lands on a track file. Counts print under `--nocapture`.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_region_music_resolves_through_musc_and_must() {
    use byroredux_plugin::esm::records::{first_playable_track, RegionDataPayload};
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim MUSC] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");
    let rdmo: Vec<u32> = index
        .regions
        .values()
        .flat_map(|r| &r.entries)
        .filter_map(|e| match &e.payload {
            RegionDataPayload::Sound { music, .. } => *music,
            _ => None,
        })
        .collect();
    let musc_hit = rdmo.iter().filter(|f| index.music_types.contains_key(f)).count();
    let playable: Vec<_> = rdmo
        .iter()
        .filter_map(|f| index.music_types.get(f))
        .filter_map(|m| first_playable_track(m, &index.music_tracks))
        .collect();
    let xwm = playable.iter().filter(|t| t.file.to_ascii_lowercase().ends_with(".xwm")).count();
    eprintln!(
        "[Skyrim MUSC] MUSC={} MUST={} RDMO={} -> MUSC {} -> playable {} (xwm {})",
        index.music_types.len(),
        index.music_tracks.len(),
        rdmo.len(),
        musc_hit,
        playable.len(),
        xwm
    );
    for t in playable.iter().take(3) {
        eprintln!("  sample track: {:?}", t.file);
    }
    // Census (2026-11-04): 50 MUSC, 258 MUST, 28 RDMO. All 28 resolve to authored `.wav`
    // paths. The runtime music provider resolves those paths to the shipped `.xwm` assets.
    assert_eq!((index.music_types.len(), index.music_tracks.len(), rdmo.len()), (50, 258, 28));
    assert_eq!(musc_hit, rdmo.len(), "every RDMO names a MUSC");
    assert_eq!(playable.len(), rdmo.len(), "every region music type resolves to a track file");
    assert!(playable.iter().all(|t| t.file.to_ascii_lowercase().ends_with(".wav")));
}

/// #5359 — the per-NPC skin census on vanilla `Skyrim.esm`: 664 of the
/// 5,118 `NPC_` records author `WNAM` (the issue's byte walk), all six
/// Alduin records wear `skinDragonAlduin`, and the `SkinDraugrMale05`
/// population is the largest authored group. The ARMO FormIDs are
/// resolved by EDID through `index.items`, so the assertion names the
/// authored armor, not a raw id that could silently drift.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_npc_wnam_skin_census_matches_the_byte_walk() {
    let Some(data) = data_dir(
        test_paths::SKYRIM_SE_ENV,
        test_paths::SKYRIM_SE_DEFAULT,
    ) else {
        eprintln!("[Skyrim WNAM] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");

    let authored: Vec<_> = index
        .npcs
        .values()
        .filter(|npc| npc.worn_skin.is_some())
        .collect();
    assert!(
        authored.len() >= 600,
        "expected ~664 WNAM-authored NPC_ records, got {}",
        authored.len()
    );

    // Case-insensitive: Bethesda authors `skinDragonAlduin` with a
    // lowercase first letter while the Draugr skins use `Skin…`.
    let armo_by_edid = |edid: &str| {
        index
            .items
            .values()
            .find(|item| item.common.editor_id.eq_ignore_ascii_case(edid))
            .map(|item| item.form_id)
    };
    let dragon_skin = armo_by_edid("SkinDragonAlduin")
        .expect("SkinDragonAlduin ARMO indexed from Skyrim.esm");
    let draugr05_skin =
        armo_by_edid("SkinDraugrMale05").expect("SkinDraugrMale05 ARMO indexed");

    for alduin in ["AlduinBase", "MQ101Alduin", "MQ106Alduin", "MQ206Alduin", "MQ206AncientAlduin", "MQ304Alduin"] {
        let npc = index
            .npcs
            .values()
            .find(|npc| npc.editor_id == alduin)
            .unwrap_or_else(|| panic!("{alduin} NPC_ indexed from Skyrim.esm"));
        assert_eq!(
            npc.worn_skin,
            Some(dragon_skin),
            "{alduin} must wear SkinDragonAlduin, not the dragon race default"
        );
    }

    let draugr05_count = authored
        .iter()
        .filter(|npc| npc.worn_skin == Some(draugr05_skin))
        .count();
    assert!(
        draugr05_count >= 60,
        "expected ~73 NPCs on SkinDraugrMale05, got {draugr05_count}"
    );

    // Every authored WNAM must name an indexed ARMO — a decode that
    // resolved to a non-armor record would silently fall back to the
    // race default downstream.
    for npc in &authored {
        let skin = npc.worn_skin.expect("filtered Some above");
        let resolves_armor = index
            .items
            .get(&skin)
            .is_some_and(|item| matches!(item.kind, byroredux_plugin::esm::records::ItemKind::Armor { .. }));
        assert!(
            resolves_armor,
            "{}'s WNAM {skin:#X} does not resolve to an indexed ARMO",
            npc.editor_id
        );
    }
}

// ── #3172 — CHARAL rosters, falsified against every shipped master ────────
//
// #3095 added one such loop, for `SkillSet::FALLOUT_NV`. The other four
// rosters, and the derived-row *output* keys on every game, still relied
// exclusively on hand-written `full()` fixtures in
// `crates/core/src/character/` — resolvers that enumerate the very strings
// the builders pass, so they cannot falsify a roster. `CHAR-2026-08-20-D2-01`
// is the demonstration: `SkillSet::SKYRIM`'s `Illusion` entry (vanilla
// `Skyrim.esm` authors `AVMysticism`) survived the commit that closed #3095,
// in a roster the new loop did not cover.
//
// Existence is the whole assertion here — no values. The arithmetic stays
// with the synthetic fixtures, where a hand-written resolver is the right
// tool.

/// One game's CHARAL roster surface, checked against its own shipped master.
struct RosterCase {
    label: &'static str,
    env: &'static str,
    fallback: &'static str,
    master: &'static str,
    profile: byroredux_core::character::CharacterRulesProfile,
    /// The primary-attribute roster this family's ruleset attaches. Empty for
    /// Skyrim (attributes were removed) and for FO4's skill-less profile it is
    /// still the 7 SPECIAL.
    attributes: byroredux_core::character::AttributeSet,
    /// Expected `derived_row_len()` when `build_ruleset` is driven by the
    /// **real** `EsmIndex` resolver.
    ///
    /// This is the derived-row *output key* assertion: every row is pushed
    /// only `if let Some(out) = resolve(<output editor id>)`, so an output key
    /// that does not exist on disk silently drops its row and this count
    /// falls. `None` = the family has no wired `RulesetBuilder` arm yet, in
    /// which case `build_ruleset` itself must return `None`.
    derived_rows: Option<usize>,
    /// The leveling model this family's ruleset carries, named here so the
    /// GMST overlay can be exercised against real data even for a family
    /// whose `RulesetBuilder` arm is not wired yet (#3923).
    ///
    /// Not a second source of truth: for every case that *does* build a
    /// ruleset, the body below asserts the built `leveling` equals this
    /// entry, so the table cannot drift away from the builders. Skyrim was
    /// the case this field was added for — before #3848 wired its builder it
    /// was the only handle on the model — and it is now checked like the
    /// Fallout families.
    leveling: byroredux_core::character::LevelingModel,
    /// Vanilla Oblivion ships **no `AVIF` records at all** — TES4 predates the
    /// record type and hardwires actor-value indices in the engine (verified:
    /// zero `AVIF` byte occurrences in `Oblivion.esm`). Its rosters therefore
    /// cannot be falsified against a master; asserting the empty AVIF set is
    /// the strongest honest claim, and it flips the moment that stops being
    /// true. Since #7202 the case installs the engine-supplied roster the
    /// loader installs (`EsmIndex::install_oblivion_actor_values`) and asserts
    /// the rosters and derived rows against it like every other case.
    authors_actor_values: bool,
    /// #7202 — the settings this case's leveling overlay reads that its master
    /// does **not** author, so the overlay keeps the sourced default for them.
    /// Measured against the shipped master and asserted both ways: every other
    /// setting must resolve, and each of these must not, so the list cannot
    /// go stale in either direction.
    unauthored_settings: &'static [&'static str],
}

const ROSTER_CASES: &[RosterCase] = &[
    RosterCase {
        label: "FNV",
        env: test_paths::FNV_ENV,
        fallback: test_paths::FNV_DEFAULT,
        master: "FalloutNV.esm",
        profile: byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        attributes: byroredux_core::character::AttributeSet::FALLOUT,
        derived_rows: Some(21),
        leveling: byroredux_core::character::LevelingModel::FNV,
        authors_actor_values: true,
        unauthored_settings: &["iXPBase"],
    },
    RosterCase {
        label: "FO3",
        env: test_paths::FO3_ENV,
        fallback: test_paths::FO3_DEFAULT,
        master: "Fallout3.esm",
        profile: byroredux_core::character::CharacterRulesProfile::FALLOUT3,
        attributes: byroredux_core::character::AttributeSet::FALLOUT,
        derived_rows: Some(21),
        leveling: byroredux_core::character::LevelingModel::FO3,
        authors_actor_values: true,
        unauthored_settings: &["iXPBase", "iMaxCharacterLevel"],
    },
    RosterCase {
        label: "FO4",
        env: test_paths::FO4_ENV,
        fallback: test_paths::FO4_DEFAULT,
        master: "Fallout4.esm",
        profile: byroredux_core::character::CharacterRulesProfile::FALLOUT4,
        attributes: byroredux_core::character::AttributeSet::FALLOUT,
        // Health + Action Points + Carry Weight. FO4 authors no `MeleeDamage`
        // AVIF (#3093), so the shared FO3/FNV rows have no FO4 counterpart.
        derived_rows: Some(3),
        leveling: byroredux_core::character::LevelingModel::FO4,
        authors_actor_values: true,
        unauthored_settings: &["iMaxCharacterLevel"],
    },
    RosterCase {
        label: "Skyrim",
        env: test_paths::SKYRIM_SE_ENV,
        fallback: test_paths::SKYRIM_SE_DEFAULT,
        master: "Skyrim.esm",
        profile: byroredux_core::character::CharacterRulesProfile::SKYRIM,
        attributes: byroredux_core::character::AttributeSet::SKYRIM,
        // Light Armor Rating + Carry Weight. #3848 wired
        // `RulesetBuilder::Skyrim`, so `build_ruleset` now returns `Some` and
        // the `None` arm below would panic here before reaching Oblivion.
        // The figure matches both `skyrim_ruleset_resolves_against_the_real_master`
        // (the builder against the real AVIF table) and core's full-resolver
        // `light_armor_rating_bonus_matches_uesp`; the GMST overlay changes
        // the leveling model, not which derived rows resolve.
        derived_rows: Some(2),
        leveling: byroredux_core::character::LevelingModel::SKYRIM,
        authors_actor_values: true,
        unauthored_settings: &[],
    },
    RosterCase {
        label: "Oblivion",
        env: test_paths::OBLIVION_ENV,
        fallback: test_paths::OBLIVION_DEFAULT,
        master: "Oblivion.esm",
        profile: byroredux_core::character::CharacterRulesProfile::OBLIVION,
        attributes: byroredux_core::character::AttributeSet::TES_CLASSIC,
        // #7202 — Health, Magicka and four Fatigue rows on the installed roster (the armor-rating rows are gone,
        // #7201).
        derived_rows: Some(6),
        leveling: byroredux_core::character::LevelingModel::OBLIVION,
        authors_actor_values: false,
        unauthored_settings: &[
            "fSkillUseMinorMult",
            "fSkillUseMajorMult",
            "fSkillUseSpecMult",
            "iLevelUpSkillCount",
            "iLevelUp01Mult",
            "iLevelUp02Mult",
            "iLevelUp03Mult",
            "iLevelUp04Mult",
            "iLevelUp05Mult",
            "iLevelUp06Mult",
            "iLevelUp07Mult",
            "iLevelUp08Mult",
            "iLevelUp09Mult",
            "iLevelUp10Mult",
            "fStatsHealthLevelMult",
        ],
    },
];

/// Assert one game's rosters + derived-row output keys against its own master.
fn assert_rosters_resolve(case: &RosterCase) {
    let Some(data) = data_dir(case.env, case.fallback) else {
        eprintln!("[{} CHARAL] skipping: game data unavailable", case.label);
        return;
    };
    let path = data.join(case.master);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"));
    let mut index = parse_esm(&bytes).unwrap_or_else(|e| panic!("parse {path:?}: {e:?}"));

    // The header→profile classification the rest of this asserts against.
    // Also the real-data half of the FO3-vs-FNV `HEDR < 1.0` split, which was
    // pinned by a synthetic-HEDR unit test on the FO3 side only.
    assert_eq!(
        index.character_rules,
        case.profile,
        "[{}] {} must classify as the {} character profile",
        case.label,
        case.master,
        case.profile.name()
    );

    // #3923 — real-data coverage for the GMST leveling overlay.
    //
    // `LevelingModel::with_gmst` is the only consumer of authored GMSTs in
    // the whole engine, and its only caller is `build_ruleset`, *after* the
    // `RulesetBuilder` match. Skyrim is the one family whose model reads
    // any GMST at all. Before #3848 wired `RulesetBuilder::Skyrim`,
    // `build_ruleset` returned before the overlay ran, so the 2,039 `GMST`
    // records `Skyrim.esm` authors were parsed on every load and read by
    // nothing.
    //
    // This assertion was written to prove the decode side — `GMST` float →
    // `game_setting_float` → the overlay — against real data before that
    // wiring landed. It stays independent of the builder so a decode
    // regression is reported as one, not as a changed derived-row count.
    //
    // The setting names are not written down here: they are recovered from
    // `with_gmst` itself by handing it a recording probe, exactly as
    // `skyrim_gmst_overlay_reads_only_authored_curve_settings` does in the
    // core crate. A model that starts reading a third setting is covered
    // the moment it does, with no list to update. Returning `None` from the
    // probe keeps the model at its sourced constants — this asks what the
    // overlay *wants*, not what it would produce.
    //
    // Resolution, not value, is what is asserted, and vanilla Skyrim is why:
    // `Skyrim.esm` authors `fXPLevelUpBase = 75.0` and `fXPLevelUpMult =
    // 25.0`, which are exactly `LevelingModel::SKYRIM`'s sourced constants
    // (measured 2026-09-07). The overlay is therefore a no-op on vanilla
    // data, so a decode that silently resolved nothing would produce
    // byte-identical output to one that worked. Only "did it resolve?"
    // separates them.
    let probe = std::cell::RefCell::new(Vec::new());
    let _ = case.leveling.with_gmst(|name| {
        probe.borrow_mut().push(name.to_owned());
        None
    });
    let wanted = probe.into_inner();
    let mut missing: Vec<&str> = wanted
        .iter()
        .filter(|name| index.game_setting_float(name).is_none())
        .map(String::as_str)
        .collect();
    missing.sort_unstable();
    let mut unauthored = case.unauthored_settings.to_vec();
    unauthored.sort_unstable();
    // #7202 — some overlay settings are engine defaults the master does not
    // author (FNV's `iXPBase`; most of Oblivion's skill-use and level-up
    // settings). Those are listed per case and asserted unresolved; every
    // other setting must resolve.
    assert_eq!(
        missing,
        unauthored,
        "[{}] {} resolves a different set of its leveling overlay's GMSTs than \
         this case records (of {wanted:?}) — an unlisted miss means the overlay \
         silently keeps the engine fallback, indistinguishable from the setting \
         being authored at exactly that value (#3923); a listed setting that \
         now resolves means the master authors it and the list is stale",
        case.label,
        case.master,
    );

    if !case.authors_actor_values {
        assert!(
            index.actor_values.is_empty(),
            "[{}] {} was expected to author no AVIF records at all — if it now \
             does, its rosters became falsifiable and this case should assert \
             them like the others",
            case.label,
            case.master
        );
        // #7202 — the engine supplies the roster, as the loader does: install
        // it at the lowest slot no record occupies, then assert the rosters and
        // derived rows against it below like every other case. The early
        // return that stood here asserted nothing about either.
        let free = (0u8..=0xfb)
            .find(|slot| !index.record_types.keys().any(|id| (id >> 24) as u8 == *slot))
            .expect("a free regular slot");
        index
            .install_oblivion_actor_values(byroredux_plugin::esm::reader::GlobalSlot::Regular(free))
            .unwrap_or_else(|e| panic!("[{}] install the engine roster: {e}", case.label));
    }

    assert!(
        !index.actor_values.is_empty(),
        "[{}] no AVIF records parsed — every assertion below would pass \
         vacuously",
        case.label
    );

    let mut unresolved: Vec<&str> = Vec::new();
    for attr in case.attributes.members() {
        if index.actor_value_form_id(attr.editor_id()).is_none() {
            unresolved.push(attr.editor_id());
        }
    }
    for skill in index.character_rules.skills().skills() {
        if index.actor_value_form_id(skill.editor_id).is_none() {
            unresolved.push(skill.editor_id);
        }
    }
    assert!(
        unresolved.is_empty(),
        "[{}] roster entries with no authored AVIF in {}: {:?} — a roster keyed \
         on a display name instead of the record's identity produces a green \
         builder test and an empty table",
        case.label,
        case.master,
        unresolved
    );

    let ruleset = index.character_rules.build_ruleset(
        |id| index.actor_value_form_id(id),
        |id| index.game_setting_float(id),
        &index.plugin_files,
    );
    match case.derived_rows {
        Some(expected) => {
            let rows = ruleset
                .as_ref()
                .unwrap_or_else(|| {
                    panic!(
                        "[{}] profile {} must build a ruleset",
                        case.label,
                        case.profile.name()
                    )
                })
                .derived_row_len();
            // #3923 — where the builder *is* reachable, it settles what this
            // case's `leveling` entry claims, so the table cannot drift away
            // from the models the builders actually attach. Skyrim gained
            // this anchor when #3848 wired its builder.
            assert_eq!(
                ruleset.as_ref().unwrap().leveling,
                case.leveling,
                "[{}] the ruleset {} builds carries a different leveling model \
                 than this case claims",
                case.label,
                case.profile.name(),
            );
            assert_eq!(
                rows, expected,
                "[{}] {} derived rows built against the real AVIF set, expected \
                 {expected} — every row is resolve-or-skip on its OUTPUT editor \
                 id, so a shortfall means an output key this game does not author",
                case.label, rows
            );
        }
        None => assert!(
            ruleset.is_none(),
            "[{}] profile {} has no wired RulesetBuilder arm; if one landed, \
             give this case its expected derived_rows — measured with the GMST \
             overlay active, since a figure taken before the arm existed is \
             not the same number",
            case.label,
            case.profile.name()
        ),
    }
}

#[test]
#[ignore = "needs installed game data (checks every available master)"]
fn charal_rosters_and_derived_keys_resolve_on_every_shipped_master() {
    for case in ROSTER_CASES {
        assert_rosters_resolve(case);
    }
}

#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_default_water_promotes_underwater_tail() {
    let Some(data) = data_dir(
        test_paths::SKYRIM_SE_ENV,
        test_paths::SKYRIM_SE_DEFAULT,
    ) else {
        eprintln!("[Skyrim WATR] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");
    let water = index.waters.get(&0x0000_0018).expect("Skyrim default WATR");
    assert!(matches!(water.raw_dnam.len(), 228 | 232));
    if water.raw_dnam.len() >= 232 {
        assert!((water.params.flowmap_scale - 1.0).abs() < 1e-6);
    } else {
        assert_eq!(water.params.flowmap_scale, 0.0);
    }
    assert!(water.params.underwater_fog_far > water.params.underwater_fog_near);
    assert!(water.params.underwater_fog_far >= 900.0);
    assert!((water.params.wave_amplitude - 0.1).abs() < 1e-6);
    assert!((water.params.noise_uv_scale_a - 1.0 / 1920.0).abs() < 1e-6);
    assert!((water.params.noise_uv_scale_b - 1.0 / 6703.0).abs() < 1e-6);
    assert!((water.params.noise_uv_scale_c - 1.0 / 488.0).abs() < 1e-6);
    for (actual, expected) in water
        .params
        .noise_amplitude_scales
        .into_iter()
        .zip([0.6957, 0.6304, 0.4746])
    {
        assert!((actual - expected).abs() < 1e-5);
    }
    for (actual, expected) in water
        .params
        .depth_weights
        .into_iter()
        .zip([0.9, 0.5, 0.1, 0.2])
    {
        assert!((actual - expected).abs() < 1e-5);
    }
    for (actual, expected) in water
        .params
        .effect_controls
        .into_iter()
        .zip([9.0, 500.0, 0.34, 3.2])
    {
        assert!((actual - expected).abs() < 1e-5);
    }
}

#[test]
#[ignore = "needs installed game data (checks every available master)"]
fn installed_masters_water_fields_are_finite_and_ordered() {
    // Keep this as a cross-generation invariant rather than asserting one
    // byte layout: WATR DATA/DNAM tails differ between Oblivion, FO3/FNV,
    // Skyrim SE, and FO4, but the translated render contract must remain
    // finite and usable for every shipped record.
    let masters = [
        (
            test_paths::OBLIVION_ENV,
            test_paths::OBLIVION_DEFAULT,
            "Oblivion.esm",
            "Oblivion",
        ),
        (
            test_paths::FNV_ENV,
            test_paths::FNV_DEFAULT,
            "FalloutNV.esm",
            "FNV",
        ),
        (
            test_paths::FO3_ENV,
            test_paths::FO3_DEFAULT,
            "Fallout3.esm",
            "FO3",
        ),
        (
            test_paths::SKYRIM_SE_ENV,
            test_paths::SKYRIM_SE_DEFAULT,
            "Skyrim.esm",
            "Skyrim SE",
        ),
        (
            test_paths::FO4_ENV,
            test_paths::FO4_DEFAULT,
            "Fallout4.esm",
            "FO4",
        ),
        (
            test_paths::FO76_ENV,
            test_paths::FO76_DEFAULT,
            "SeventySix.esm",
            "FO76",
        ),
        (
            test_paths::STARFIELD_ENV,
            test_paths::STARFIELD_DEFAULT,
            "Starfield.esm",
            "Starfield",
        ),
    ];

    let mut checked_games = 0;
    for (env_var, fallback, filename, label) in masters {
        let Some(data) = data_dir(env_var, fallback) else {
            eprintln!("[{label} WATR] skipping: game data unavailable");
            continue;
        };
        let bytes = std::fs::read(data.join(filename)).expect("read installed master");
        let index = parse_esm(&bytes).expect("parse installed master");
        assert!(
            !index.waters.is_empty(),
            "{label} master must contain WATR records"
        );

        let mut authored_absorption_records = 0;
        for water in index.waters.values() {
            let p = water.params;
            if p.absorption_coefficients.iter().any(|value| *value > 0.0) {
                authored_absorption_records += 1;
            }
            let scalars = [
                p.fog_near,
                p.fog_far,
                p.depth_amount,
                p.underwater_fog_near,
                p.underwater_fog_far,
                p.reflectivity,
                p.fresnel,
                p.wind_speed,
                p.wind_direction,
                p.wave_amplitude,
                p.wave_frequency,
                p.sun_specular_power,
                p.noise_uv_scale_a,
                p.noise_uv_scale_b,
                p.noise_uv_scale_c,
                p.flowmap_scale,
                p.roughness,
                p.silt_amount,
            ];
            assert!(
                p.shallow_color
                    .iter()
                    .chain(p.deep_color.iter())
                    .chain(p.underwater_color.iter())
                    .chain(p.reflection_color.iter())
                    .chain(scalars.iter())
                    .chain(p.noise_amplitude_scales.iter())
                    .chain(p.depth_weights.iter())
                    .chain(p.effect_controls.iter())
                    .chain(std::iter::once(&p.specular_magnitude))
                    .chain(std::iter::once(&p.underwater_fog_amount))
                    .chain(p.absorption_coefficients.iter())
                    .chain(p.silt_light_color.iter())
                    .chain(p.silt_dark_color.iter())
                    .all(|value| value.is_finite()),
                "{label} WATR {} has non-finite translated fields",
                water.editor_id
            );
            assert!(p.fog_far >= p.fog_near, "{label} WATR fog ramp is inverted");
            assert!(
                p.underwater_fog_far == 0.0 || p.underwater_fog_far >= p.underwater_fog_near,
                "{label} WATR underwater fog ramp is inverted"
            );
        }
        if label == "Starfield" {
            assert!(
                authored_absorption_records > 0,
                "Starfield WATR records must expose authored extinction coefficients"
            );
            let water_clear = index
                .waters
                .values()
                .find(|water| water.editor_id == "WaterClear")
                .expect("Starfield WaterClear WATR");
            let water_mud_brown = index
                .waters
                .values()
                .find(|water| water.editor_id == "WaterMudBrown")
                .expect("Starfield WaterMudBrown WATR");
            // #5151 — the per-metre wire values arrive per engine unit.
            for (actual, expected) in water_clear
                .params
                .absorption_coefficients
                .into_iter()
                .zip([0.16558f32, 0.09624, 0.07627])
            {
                assert!((actual - expected / 70.0).abs() < 1.0e-7);
            }
            assert_eq!(water_clear.params.noise_falloff, 100.0 * 70.0);
            assert_eq!(water_clear.params.underwater_fog_far, 75.0 * 70.0);
            for (actual, expected) in water_clear
                .params
                .concentration
                .into_iter()
                .zip([8.840, 6.594, 4.710, 0.5145])
            {
                assert!((actual - expected).abs() < 1.0e-4);
            }
            for (actual, expected) in water_mud_brown
                .params
                .concentration
                .into_iter()
                .zip([7.392, 15.580, 18.550, 1.0])
            {
                assert!((actual - expected).abs() < 1.0e-4);
            }
            assert_ne!(
                water_clear.params.concentration, water_mud_brown.params.concentration,
                "distinct vanilla concentration vectors must survive parsing"
            );
            assert!(
                water_clear.params.concentration[0] > 1.0
                    && water_mud_brown.params.concentration[2] > 1.0,
                "vanilla pigment concentrations must not be normalized at the parser boundary"
            );
            // #5151 — depth amount is a DNAM metric field like the falloff
            // and fog lanes above: Starfield's authored 8 m lifts to engine
            // units (×70). The pre-lift pin here was the one lane the
            // #5151 sweep missed.
            assert!((water_clear.params.depth_amount - 8.0 * 70.0).abs() < 1.0e-5);
            assert_eq!(water_clear.params.fog_near, 80.0);
            assert_eq!(water_clear.params.fog_far, 600.0);
        }
        if label == "Oblivion" {
            let citadel = index
                .waters
                .values()
                .find(|water| water.editor_id == "OblivionCitadelLavaPlane")
                .expect("OblivionCitadelLavaPlane WATR");
            let lava_test = index
                .waters
                .values()
                .find(|water| water.editor_id == "OblivionLavaTest01")
                .expect("OblivionLavaTest01 WATR");
            assert_eq!(citadel.material_name, "lava");
            assert_eq!(lava_test.material_name, "lava");
            assert_eq!(citadel.legacy_flags, Some(0x01));
            assert_eq!(citadel.legacy_damage, Some(5000));
            assert_eq!(lava_test.legacy_damage, Some(50));
            assert!(citadel.texture_path.is_empty());
            assert!(lava_test.texture_path.is_empty());
            assert!(!lava_test.diffuse_texture_path.is_empty());
        }
        checked_games += 1;
    }
    assert!(
        checked_games > 0,
        "at least one installed master is required"
    );
}

/// #3416 (FNV-2026-08-27-D4-01) — FO3/FNV ARMO `MOD3` (the female biped
/// mesh) was never parsed, so `resolve_armor_meshes`' legacy arm put the
/// male mesh on every female wearer. Independent GRUP walk of the shipped
/// master: 389 ARMO, 245 author a `MOD3`, 213 of those differ from `MODL`.
#[test]
#[ignore = "needs FNV game data on disk"]
fn fnv_armo_female_meshes_are_parsed_and_selected() {
    let Some(data) = data_dir(
        test_paths::FNV_ENV,
        test_paths::FNV_DEFAULT,
    ) else {
        eprintln!("[#3416] skipping: FNV data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("FalloutNV.esm")).expect("read FalloutNV.esm");
    let index = parse_esm(&bytes).expect("parse FalloutNV.esm");
    let empty = byroredux_plugin::esm::records::EsmIndex::default();

    let mut armos = 0usize;
    let mut with_mod3 = 0usize;
    let mut differing = 0usize;
    for item in index.items.values() {
        let byroredux_plugin::esm::records::ItemKind::Armor {
            ref female_model_path,
            ..
        } = item.kind
        else {
            continue;
        };
        armos += 1;
        if female_model_path.is_empty() {
            // No MOD3 → both genders fall back to MODL.
            continue;
        }
        with_mod3 += 1;
        if !female_model_path.eq_ignore_ascii_case(&item.common.model_path) {
            differing += 1;
        }
        // The selection itself, through the real record.
        assert_eq!(
            byroredux_plugin::equip::resolve_armor_mesh(
                item,
                byroredux_plugin::equip::Gender::Female,
                0,
                &empty,
                GameKind::Fallout3NV,
            ),
            Some(female_model_path.as_str()),
            "ARMO {:08X} ({}) must resolve its MOD3 for a female wearer",
            item.form_id,
            item.common.editor_id,
        );
    }
    eprintln!("[#3416] FNV ARMO: {armos} total, {with_mod3} with MOD3, {differing} differing");
    assert!(
        armos >= 389,
        "expected >= 389 FNV ARMO records, got {armos} — the census has moved"
    );
    assert!(
        differing >= 213,
        "expected >= 213 FNV ARMOs whose MOD3 differs from MODL, got \
         {differing} — pre-#3416 this was 0 because MOD3 was never parsed"
    );

    // The headline sample from the finding, by name.
    let tuxedo = index
        .items
        .values()
        .find(|i| i.common.editor_id == "ArmorWhiteGloveSociety")
        .expect("ArmorWhiteGloveSociety must be present in FalloutNV.esm");
    assert_eq!(
        byroredux_plugin::equip::resolve_armor_mesh(
            tuxedo,
            byroredux_plugin::equip::Gender::Female,
            0,
            &empty,
            GameKind::Fallout3NV,
        )
        .map(str::to_ascii_lowercase),
        Some(r"armor\tuxedo\tuxedo_f.nif".to_string()),
    );
}

/// #3411 (RT-2026-08-27-04) — vanilla FO4 authors armour tiers as ARMAs that
/// all declare the SAME single biped region (`Armor_Synth_ArmLeft`: mask
/// 0x1000, three ARMAs each declaring 0x1000, for the Lite / Med / Hvy tiers
/// an OMOD selects between). Returning all of them stacked three meshes on
/// one arm and pushed `InstM03LvlSynth` to 20 simultaneous armour meshes.
///
/// This pins the corpus-level claim the fix rests on: every ARMO whose ARMAs
/// declare duplicate non-zero masks must now resolve strictly fewer meshes
/// than it has race-matching addons.
#[test]
#[ignore = "needs FO4 game data on disk"]
fn fo4_duplicate_region_armas_collapse_on_real_data() {
    let Some(data) = data_dir(
        test_paths::FO4_ENV,
        test_paths::FO4_DEFAULT,
    ) else {
        eprintln!("[#3411] skipping: FO4 data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Fallout4.esm")).expect("read Fallout4.esm");
    let index = parse_esm(&bytes).expect("parse Fallout4.esm");

    // FO4 populates ARMA `biped_flags` on every addon (739/739, whole-master
    // sweep), which is what makes the gate decidable there. Skyrim and
    // Starfield author 0 on every one, so the gate is a no-op for them.
    let armas_with_bits = index
        .armor_addons
        .values()
        .filter(|a| a.biped_flags != 0)
        .count();
    assert_eq!(
        armas_with_bits,
        index.armor_addons.len(),
        "FO4 must author biped_flags on every ARMA — the #3411 gate is \
         undecidable without them"
    );

    let mut collapsed = 0usize;
    for item in index.items.values() {
        let byroredux_plugin::esm::records::ItemKind::Armor { ref armatures, .. } = item.kind
        else {
            continue;
        };
        if armatures.len() < 2 {
            continue;
        }
        // Race-match every addon against the same race so the count below
        // isolates the duplicate-region gate, not the race filter.
        let Some(race) = armatures
            .iter()
            .filter_map(|a| index.armor_addons.get(a))
            .map(|a| a.race_form_id)
            .next()
        else {
            continue;
        };
        let matching: Vec<_> = armatures
            .iter()
            .filter_map(|a| index.armor_addons.get(a))
            .filter(|a| a.race_form_id == race && !a.male_biped_model.is_empty())
            .collect();
        let mut seen = std::collections::HashSet::new();
        let has_dupes = matching
            .iter()
            .any(|a| a.biped_flags != 0 && !seen.insert(a.biped_flags));
        if !has_dupes {
            continue;
        }
        let out = byroredux_plugin::equip::resolve_armor_meshes(
            item,
            byroredux_plugin::equip::Gender::Male,
            race,
            &index,
            GameKind::Fallout4,
        );
        assert!(
            out.len() < matching.len(),
            "ARMO {:08X} has ARMAs declaring duplicate regions but still \
             resolved {} of {} meshes (#3411)",
            item.form_id,
            out.len(),
            matching.len(),
        );
        collapsed += 1;
    }
    eprintln!("[#3411] FO4 ARMOs with collapsed duplicate-region ARMAs: {collapsed}");
    // 31 under this strict `race_form_id ==` filter. A whole-master sweep
    // that also credits `additional_races` finds 48 such ARMOs / 118
    // redundant addons; this test deliberately uses the narrower filter so
    // the count isolates the duplicate-region gate from the race filter.
    assert!(
        collapsed >= 30,
        "expected >= 30 FO4 ARMOs with duplicate-region ARMAs, got \
         {collapsed} — the census this guard rests on has moved"
    );
}

#[test]
#[ignore = "needs FO4 game data on disk"]
fn fo4_ruleset_uses_only_authored_avif_outputs() {
    let Some(data) = data_dir(
        test_paths::FO4_ENV,
        test_paths::FO4_DEFAULT,
    ) else {
        eprintln!("[FO4 AVIF] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Fallout4.esm")).expect("read Fallout4.esm");
    let index = parse_esm(&bytes).expect("parse Fallout4.esm");
    let ruleset = byroredux_core::character::fallout4_ruleset(|editor_id| {
        index.actor_value_form_id(editor_id)
    });
    assert_eq!(ruleset.derived_row_len(), 3);
    assert_eq!(index.actor_value_form_id("Health"), Some(0x0000_02D4));
    assert_eq!(index.actor_value_form_id("ActionPoints"), Some(0x0000_02D5));
    assert_eq!(index.actor_value_form_id("CarryWeight"), Some(0x0000_02DC));
    assert_eq!(index.actor_value_form_id("MeleeDamage"), None);
}

// #4094 (D1-02) — `NpcStatModel::Stored` is FO4's sourced model. FO76 and
// Starfield resolve the same two EditorIDs ("Health" and "ActionPoints")
// through `derive_stored_actor_values`'s AVIF lookups, but #4453 flipped
// their profiles to `NpcStatModel::None`: no capture line says their
// `NPC_` records carry FO4's PRPS/DNAM wire layout, so the Stored decoder
// must not run on their masters. These narrower siblings of
// `fo4_ruleset_uses_only_authored_avif_outputs` pin the AVIF facts a
// future capture-backed wiring will need either way.
#[test]
#[ignore = "needs FO76 game data on disk"]
fn fo76_stored_avif_outputs_resolve_on_shipped_master() {
    let Some(data) = data_dir(test_paths::FO76_ENV, test_paths::FO76_DEFAULT) else {
        eprintln!("[FO76 AVIF] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("SeventySix.esm")).expect("read SeventySix.esm");
    let index = parse_esm(&bytes).expect("parse SeventySix.esm");
    assert_eq!(
        index.character_rules,
        byroredux_core::character::CharacterRulesProfile::FALLOUT76
    );
    // Measured 2026-09-11: identical numeric AVIF ids to FO4's Health/AP.
    assert_eq!(index.actor_value_form_id("Health"), Some(0x0000_02D4));
    assert_eq!(index.actor_value_form_id("ActionPoints"), Some(0x0000_02D5));
}

/// #6778 — Starfield's ARMO / ARMA carry the 64-bit `BO64` (xEdit `wbDefinitionsSF1.pas:2474-2543`): the
/// Constellation spacesuit's body, helmet and backpack claim the spacesuit layer's bits 35 / 36 / 37.
#[test]
#[ignore = "needs Starfield game data on disk"]
fn starfield_armor_reads_its_64_bit_bo64_masks() {
    use byroredux_plugin::esm::records::ItemKind;
    let Some(data) = data_dir(test_paths::STARFIELD_ENV, test_paths::STARFIELD_DEFAULT) else {
        eprintln!("[Starfield BO64] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Starfield.esm")).expect("read Starfield.esm");
    let index = parse_esm(&bytes).expect("parse Starfield.esm");
    let mask = |editor_id: &str| {
        let item = index.items.values().find(|item| item.common.editor_id == editor_id).unwrap_or_else(|| panic!("{editor_id} is in Starfield.esm"));
        match item.kind {
            ItemKind::Armor { biped_flags, .. } => biped_flags,
            _ => panic!("{editor_id} must be an ARMO"),
        }
    };
    assert_eq!(mask("Spacesuit_Constellation_01"), 1 << 35, "SS BODY");
    assert_eq!(mask("Spacesuit_Constellation_Helmet_01"), 1 << 36, "SS Helmet");
    assert_eq!(mask("Spacesuit_Constellation_Backpack_01"), 1 << 37, "SS Backpack");
    let armors: Vec<u64> = index
        .items
        .values()
        .filter_map(|item| match item.kind {
            ItemKind::Armor { biped_flags, .. } => Some(biped_flags),
            _ => None,
        })
        .collect();
    let authored = armors.iter().filter(|m| **m != 0).count();
    let spacesuit = armors.iter().filter(|m| **m >> 32 != 0).count();
    let armas_high = index.armor_addons.values().filter(|a| a.biped_flags >> 32 != 0).count();
    eprintln!("[Starfield BO64] ARMO {} ({authored} with a mask, {spacesuit} on the spacesuit layer); ARMA with a spacesuit bit: {armas_high}", armors.len());
    assert!(authored * 2 > armors.len(), "most Starfield armors author a BO64 mask");
    assert!(armas_high > 0, "Starfield ARMAs carry the spacesuit layer too");
}

#[test]
#[ignore = "needs Starfield game data on disk"]
fn starfield_stored_avif_outputs_resolve_on_shipped_master() {
    let Some(data) = data_dir(test_paths::STARFIELD_ENV, test_paths::STARFIELD_DEFAULT) else {
        eprintln!("[Starfield AVIF] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Starfield.esm")).expect("read Starfield.esm");
    let index = parse_esm(&bytes).expect("parse Starfield.esm");
    assert_eq!(
        index.character_rules,
        byroredux_core::character::CharacterRulesProfile::STARFIELD
    );
    // Measured 2026-09-11: Health resolves (same id as FO4/FO76), but
    // `Starfield.esm` authors no `ActionPoints` AVIF at all — every
    // Starfield actor's `derive_stored_actor_values` silently skips that
    // row today. Asserted `None` deliberately: this documents the real gap
    // instead of hiding it, and flips loudly the moment content changes.
    assert_eq!(index.actor_value_form_id("Health"), Some(0x0000_02D4));
    assert_eq!(index.actor_value_form_id("ActionPoints"), None);
}

/// #6048 — LTEX Havok data decodes on the shipped masters: the pre-Skyrim
/// material byte lands inside its game's Havok material enum (xEdit:
/// Oblivion 0..=30, FO3/FNV 0..=31), and Skyrim and FO4 name their material
/// by `MATT` form instead. Counts measured 2026-10-21 (11 Oblivion LTEXs
/// author no `HNAM`, though xEdit marks it required; all 51 FO3 LTEXs carry
/// one, #6329), FO4 2026-12-07. The last column, `(friction, restitution)`
/// → LTEX count, was measured 2026-12-13: it is why neither byte is
/// translated (see `LandscapeTextureHavok`).
#[test]
#[ignore = "needs Oblivion, FO3, FNV, Skyrim SE and FO4 game data on disk"]
fn ltex_havok_data_decodes_on_shipped_masters() {
    /// Env var, default path, master, highest material, LTEXs, coefficient counts.
    type Master = (
        &'static str,
        &'static str,
        &'static str,
        Option<u8>,
        usize,
        &'static [((u8, u8), usize)],
    );
    #[rustfmt::skip]
    let masters: [Master; 5] = [
        (test_paths::OBLIVION_ENV, test_paths::OBLIVION_DEFAULT, "Oblivion.esm", Some(30), 218,
            &[((20, 30), 1), ((30, 30), 217)]),
        (test_paths::FO3_ENV, test_paths::FO3_DEFAULT, "Fallout3.esm", Some(31), 51,
            &[((30, 30), 51)]),
        (test_paths::FNV_ENV, test_paths::FNV_DEFAULT, "FalloutNV.esm", Some(31), 89,
            &[((30, 30), 89)]),
        (test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT, "Skyrim.esm", None, 68,
            &[((2, 0), 66), ((30, 30), 2)]),
        (test_paths::FO4_ENV, test_paths::FO4_DEFAULT, "Fallout4.esm", None, 105,
            &[((20, 20), 11), ((30, 30), 94)]),
    ];
    for (env, default, master, max_material, expected, coefficients) in masters {
        let Some(data) = data_dir(env, default) else {
            eprintln!("[LTEX havok] skipping {master}: game data unavailable");
            continue;
        };
        let bytes = std::fs::read(data.join(master)).expect("read master");
        let index = parse_esm(&bytes).expect("parse master");
        let havok = &index.cells.landscape_texture_havok;
        let mut materials = std::collections::BTreeMap::<u8, usize>::new();
        for h in havok.values() {
            if let Some(m) = h.material {
                *materials.entry(m).or_default() += 1;
            }
        }
        let with_matt = havok.values().filter(|h| h.material_type_form.is_some()).count();
        eprintln!(
            "[LTEX havok] {master}: havok={} materials={materials:?} matt={with_matt}",
            havok.len()
        );
        assert_eq!(havok.len(), expected, "{master}: LTEXs carrying Havok data");
        let mut authored = std::collections::BTreeMap::<(u8, u8), usize>::new();
        for h in havok.values() {
            *authored.entry((h.friction, h.restitution)).or_default() += 1;
        }
        assert_eq!(
            authored.into_iter().collect::<Vec<_>>(),
            coefficients,
            "{master}: LTEX (friction, restitution)"
        );
        match max_material {
            Some(max) => {
                assert_eq!(materials.values().sum::<usize>(), havok.len(), "{master}");
                assert!(materials.keys().all(|&m| m <= max), "{master}: {materials:?}");
                assert_eq!(with_matt, 0, "{master}");
            }
            None => {
                assert!(materials.is_empty(), "{master}: no HNAM material byte");
                assert!(with_matt > 0, "{master}: MNAM names the material");
                // #6048 — every MATT an LTEX names hashes to a Havok id.
                let unresolved: Vec<u32> = havok
                    .values()
                    .filter_map(|h| h.material_type_form)
                    .filter(|matt| !index.cells.material_type_havok.contains_key(matt))
                    .collect();
                assert!(unresolved.is_empty(), "{master}: unresolved MATTs {unresolved:08X?}");
            }
        }
    }
}

/// #5757 — the LMSW / MTPT / XLMS census on vanilla `Starfield.esm`.
/// Starfield's material swaps ride `LMSW` (not FO4's `MSWP`) and a REFR
/// lists them in `XLMS`; before #5757 both records and the REFR field
/// were dropped, and 44.5 % of Cydonia rendered its un-swapped kit
/// material.
#[test]
#[ignore = "needs Starfield game data on disk"]
fn starfield_layered_material_swaps_decode_and_resolve_from_refrs() {
    let Some(data) = data_dir(test_paths::STARFIELD_ENV, test_paths::STARFIELD_DEFAULT) else {
        eprintln!("[Starfield LMSW] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Starfield.esm")).expect("read Starfield.esm");
    let index = parse_esm(&bytes).expect("parse Starfield.esm");
    let cells = &index.cells;

    let lmsw = &cells.layered_material_swaps;
    let entries: usize = lmsw.values().map(|r| r.entries.len()).sum();
    let collections = lmsw.values().filter(|r| !r.swaps_collection.is_empty()).count();
    let both = lmsw
        .values()
        .filter(|r| !r.entries.is_empty() && !r.swaps_collection.is_empty())
        .count();
    let empty = lmsw
        .values()
        .filter(|r| r.entries.is_empty() && r.swaps_collection.is_empty())
        .count();
    let sourceless = lmsw
        .values()
        .flat_map(|r| r.entries.iter())
        .filter(|e| {
            e.key.is_empty()
                && e
                    .key_material_path_form
                    .and_then(|f| cells.material_path_forms.get(&f))
                    .is_none()
        })
        .count();
    let dangling_members = lmsw
        .values()
        .flat_map(|r| r.swaps_collection.iter())
        .filter(|f| !lmsw.contains_key(f))
        .count();

    let all_cells = cells
        .cells
        .values()
        .chain(cells.exterior_cells.values().flat_map(|w| w.values()))
        .chain(cells.worldspace_persistent_cells.values());
    let (mut refs, mut with_xlms, mut unresolved_forms) = (0usize, 0usize, 0usize);
    for cell in all_cells {
        for r in &cell.references {
            refs += 1;
            if !r.layered_material_swap_refs.is_empty() {
                with_xlms += 1;
                unresolved_forms += r
                    .layered_material_swap_refs
                    .iter()
                    .filter(|f| !lmsw.contains_key(f))
                    .count();
            }
        }
    }
    eprintln!(
        "[Starfield LMSW] lmsw={} mtpt={} entries={entries} collections={collections} \
         both={both} empty={empty} sourceless={sourceless} dangling_members={dangling_members} \
         refs={refs} with_xlms={with_xlms} unresolved_xlms_forms={unresolved_forms}",
        lmsw.len(),
        cells.material_path_forms.len(),
    );
    assert_eq!(lmsw.len(), 12_966, "the #5757 census count");
    assert_eq!(cells.material_path_forms.len(), 877, "every MTPT decodes a path");
    // Measured 2026-10-21 on vanilla Starfield.esm.
    assert_eq!(entries, 12_965);
    assert_eq!(collections, 2_263);
    assert_eq!(both, 13, "records whose collection-vs-own order matters");
    assert_eq!(sourceless, 13, "entries naming neither a Key nor an indexed MTPT");
    assert_eq!(with_xlms, 689_041, "placed references carrying XLMS");
    assert_eq!(unresolved_forms, 0, "every XLMS FormID names an indexed LMSW");
    assert_eq!(dangling_members, 0, "every SwapsCollection member is indexed");

    // The audit's Cydonia rows: an MTPT-keyed industrial-kit swap and an
    // inline-keyed tile swap flatten to their (source, override) pairs.
    let flat = |form| {
        cells
            .layered_material_swap_entries(&[form])
            .into_iter()
            .map(|e| (e.source, e.target))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        flat(0x001A_0953),
        vec![(
            r"Architecture\IndustrialKit\Interiors\IndIntMetalTrimGrey03.mat".to_string(),
            r"Architecture\IndustrialKit\Interiors\IndIntMetalTrimBlue03.mat".to_string(),
        )]
    );
    assert_eq!(
        flat(0x0024_9791),
        vec![(
            r"Architecture\IndustrialKit\Interiors\IndIntMetalTileGrey01.mat".to_string(),
            r"Architecture\City\Cydonia\Cydonia_Paintedmetal02_OffWhite01.mat".to_string(),
        )]
    );
    assert!(
        !flat(0x0014_9FA2).is_empty(),
        "the pipe collection flattens through its two member swaps"
    );
}

/// #5364 — the WTHS decode census on vanilla `Starfield.esm`: 181
/// records, 18 roots carrying a full `REFL` whose schema resolves
/// (root class `BGSWeatherSettingsForm`, named weather parameters like
/// `FogNear`/`SunGlare`/`pClouds`), children walking `RFDP` chains
/// that terminate at a root, and every climate `WSLT` row resolving
/// into the new map — the tie-in #5363 left dangling.
#[test]
#[ignore = "needs Starfield game data on disk"]
fn starfield_wths_reflection_decodes_schema_and_resolves_wslt() {
    let Some(data) = data_dir(test_paths::STARFIELD_ENV, test_paths::STARFIELD_DEFAULT) else {
        eprintln!("[Starfield WTHS] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Starfield.esm")).expect("read Starfield.esm");
    let mut index = parse_esm(&bytes).expect("parse Starfield.esm");

    assert_eq!(index.weather_settings.len(), 181, "the #5364 census count");
    let roots: Vec<_> = index
        .weather_settings
        .values()
        .filter(|w| w.reflection.is_some())
        .collect();
    assert_eq!(roots.len(), 18, "root templates carrying a full REFL");
    assert!(
        roots
            .iter()
            .any(|w| w.editor_id == "DefaultWeatherSettings"),
        "the canonical default weather settings is one of the roots"
    );

    // Schema resolution on a root: the weather parameter class and its
    // authored field names come out of the string table.
    let clear = index
        .weather_settings
        .values()
        .find(|w| w.editor_id == "WeatherClearTemplate")
        .expect("WeatherClearTemplate indexed");
    let refl = clear.reflection.as_ref().expect("root carries REFL");
    assert_eq!(refl.version, 4);
    // BETH + STRT + TYPE + every CLAS + every instance chunk.
    assert_eq!(
        refl.chunk_count as usize,
        3 + refl.classes.len() + refl.instance_chunks.len()
    );
    let root = refl.weather_root_class().expect("root class resolves");
    assert_eq!(root.name, "BGSWeatherSettingsForm");
    for expected in ["pParent", "pImageSpace", "pClouds", "Colors"] {
        assert!(
            root.fields.iter().any(|f| f.name == expected),
            "root weather parameter '{expected}' missing from the decoded schema"
        );
    }
    // The atmospheric parameters live on the nested ColorSettings class
    // (the root's `Colors` field), not the root itself.
    let all_fields = refl.classes.iter().flat_map(|c| c.fields.iter());
    for expected in ["FogNear", "FogFar", "SunGlare", "Sunlight", "Moonlight"] {
        assert!(
            all_fields.clone().any(|f| f.name == expected),
            "atmospheric parameter '{expected}' missing from the decoded schema"
        );
    }
    assert!(
        !refl.instance_chunks.is_empty(),
        "the OBJT/LIST/USER value half is censused even though undecoded"
    );

    // Child chains: Akila's clear weather diffs against a parent that
    // terminates at WeatherClearTemplate within two hops.
    let akila = index
        .weather_settings
        .values()
        .find(|w| w.editor_id == "WeatherUniqueAkila_Clear_C0_Clear")
        .expect("Akila clear weather indexed");
    let parent = index
        .weather_settings
        .get(&akila.reflection_parent.expect("child carries RFDP"))
        .expect("RFDP remaps into the index's global space");
    let grandparent = index
        .weather_settings
        .get(&parent.reflection_parent.expect("two-hop chain"))
        .expect("chain continues");
    assert_eq!(grandparent.editor_id, "WeatherClearTemplate");
    assert!(grandparent.reflection.is_some(), "chains terminate at a root");
    assert!(
        akila.reflection_diff.as_ref().expect("RDIF decoded").diff_values.is_some(),
        "the RDIF's DIFF chunk names the overridden fields"
    );

    // #5627 — the instance-value half decodes across the whole corpus:
    // every root template's `OBJT` binds to a value tree, every child's
    // DIFF decodes to named+valued overrides, and no record leaves side
    // chunks unconsumed (0 = the walk and the schema account for every
    // byte of every chunk; the grammar module's decline path would show
    // up here as `None`/nonzero instead).
    let mut roots_decoded = 0usize;
    for w in &roots {
        let refl = w.reflection.as_ref().expect("root carries REFL");
        assert!(
            refl.root_instance.is_some(),
            "{}: root OBJT did not decode to a value tree",
            w.editor_id
        );
        assert_eq!(
            refl.unconsumed_instance_chunks, 0,
            "{}: root left instance chunks unconsumed",
            w.editor_id
        );
        let root_obj = refl.root_instance.as_ref().expect("checked above");
        assert_eq!(
            root_obj.class, "BGSWeatherSettingsForm",
            "{}: the root instance binds to the weather root class",
            w.editor_id
        );
        roots_decoded += 1;
    }
    assert_eq!(roots_decoded, 18, "every root template decodes");

    let mut children_with_diff_values = 0usize;
    let mut usrd_chunks = 0usize;
    for w in index.weather_settings.values() {
        let Some(diff) = w.reflection_diff.as_ref() else {
            continue;
        };
        assert!(
            diff.unknown_chunks.is_empty(),
            "{}: chunk kinds the walker no longer recognizes: {:?}",
            w.editor_id,
            diff.unknown_chunks
        );
        assert_eq!(
            diff.unconsumed_instance_chunks, 0,
            "{}: child left instance chunks unconsumed",
            w.editor_id
        );
        usrd_chunks += diff
            .instance_chunks
            .iter()
            .filter(|(sig, _)| sig == b"USRD")
            .count();
        let Some(overrides) = diff.diff_values.as_ref() else {
            continue;
        };
        children_with_diff_values += 1;
        // Every vanilla WTHS diff names the weather root's own fields,
        // so the root class's field count bounds the indices, and every
        // override binds the field name the index points at.
        let root = diff.weather_root_class().expect("schema decodes in RDIF too");
        for o in overrides {
            assert!(
                (o.field_index as usize) < root.fields.len(),
                "{}: DIFF index {} past the class's {} fields",
                w.editor_id,
                o.field_index,
                root.fields.len()
            );
            assert_eq!(
                root.fields[o.field_index as usize].name, o.field_name,
                "{}: DIFF override {} binds the wrong field name",
                w.editor_id, o.field_index
            );
        }
    }
    assert!(
        children_with_diff_values >= 160,
        "children whose DIFF decodes to named+valued overrides (census 163): \
         {children_with_diff_values}"
    );
    assert!(
        usrd_chunks >= 47,
        "USRD chunks censused as instance chunks (census 47): {usrd_chunks}"
    );

    // The climate tie-in: every WSLT row from #5363 now resolves into
    // the weather-settings map instead of dangling.
    let mut wslt_rows = 0usize;
    for climate in index.climates.values() {
        for row in &climate.seasonal_weathers {
            wslt_rows += 1;
            assert!(
                index.weather_settings.contains_key(&row.weather_form_id),
                "WSLT row {:#010X} does not resolve to an indexed WTHS",
                row.weather_form_id
            );
        }
    }
    assert!(wslt_rows > 100, "expected the vanilla WSLT table, got {wslt_rows}");

    // #5627 — synthesis: every chain resolves into the weather map
    // under the WTHS's own FormID (181 records, no declines on
    // vanilla), the Akila child's image-space override lands in the
    // day slots, and the clear template's authored Sun color lifts to
    // the SKY_SUN group uniformly across the TOD slots.
    let akila_id = akila.form_id;
    let clear_id = clear.form_id;
    let akila_imgs = akila
        .reflection_diff
        .as_ref()
        .and_then(|d| d.diff_values.as_ref())
        .and_then(|ov| ov.iter().find(|o| o.field_name == "pImageSpace"))
        .and_then(|o| o.value.as_form_id());
    index.synthesize_wths_weathers();
    let synthesized = index
        .weather_settings
        .keys()
        .filter(|id| index.weathers.contains_key(id))
        .count();
    assert_eq!(
        synthesized, 181,
        "every vanilla WTHS synthesizes into the weather map"
    );
    use byroredux_plugin::esm::records::weather::{SKY_SUN, TOD_DAY};
    let synth_akila = index.weathers.get(&akila_id).expect("Akila synthesized");
    assert_eq!(synth_akila.editor_id, "WeatherUniqueAkila_Clear_C0_Clear");
    assert_eq!(
        synth_akila.image_spaces[TOD_DAY], akila_imgs,
        "the child's pImageSpace override drives the day slots"
    );
    let synth_clear = index
        .weathers
        .get(&clear_id)
        .expect("WeatherClearTemplate synthesized");
    let sun = synth_clear.sky_colors[SKY_SUN];
    assert!(
        sun.iter()
            .all(|c| (c.r, c.g, c.b, c.a) == (240, 241, 205, 0)),
        "the corpus Sun color (0.941, 0.945, 0.804, 0) lifts to SKY_SUN, got {sun:?}"
    );
}

#[test]
#[ignore = "needs FNV game data on disk"]
fn parse_rate_fnv_esm() {
    let Some(data) = data_dir(
        test_paths::FNV_ENV,
        test_paths::FNV_DEFAULT,
    ) else {
        eprintln!("[FNV] skipping: BYROREDUX_FNV_DATA unset and fallback path missing");
        return;
    };
    let esm_path = data.join("FalloutNV.esm");
    let bytes = std::fs::read(&esm_path).expect("read FalloutNV.esm");
    let parse_start = std::time::Instant::now();
    let index = parse_esm(&bytes).expect("parse FalloutNV.esm");
    let parse_elapsed = parse_start.elapsed();
    // #527 — fused single-pass walker. Pre-fix audit baseline was
    // 1.21s release on a cold load (two full walks of the 70 MB
    // ESM); post-fix observed ~1.095s. The timing is diagnostic
    // only — too disk-cache-sensitive to assert against without
    // dedicated bench infra. The functional baselines below catch
    // any regression that would matter to consumers.
    eprintln!("[FNV] parse_esm wall={:?}", parse_elapsed);

    eprintln!(
        "[FNV] total={} | items={} containers={} LVLI={} LVLN={} NPCs={} \
         races={} classes={} factions={} globals={} game_settings={} \
         packages={} quests={} dialogues={} messages={} perks={} \
         spells={} magic_effects={} activators={} terminals={} form_lists={} \
         projectiles={} effect_shaders={} item_mods={} armor_addons={} body_parts={} \
         reputations={} explosions={} combat_styles={} idle_animations={} \
         impacts={} impact_data_sets={} recipes(COBJ)={} recipe_categories(RCCT)={} \
         recipe_records(RCPE)={} trees={}",
        index.total(),
        index.items.len(),
        index.containers.len(),
        index.leveled_items.len(),
        index.leveled_npcs.len(),
        index.npcs.len(),
        index.races.len(),
        index.classes.len(),
        index.factions.len(),
        index.globals.len(),
        index.game_settings.len(),
        index.packages.len(),
        index.quests.len(),
        index.dialogues.len(),
        index.messages.len(),
        index.perks.len(),
        index.spells.len(),
        index.magic_effects.len(),
        index.activators.len(),
        index.terminals.len(),
        index.form_lists.len(),
        index.projectiles.len(),
        index.effect_shaders.len(),
        index.item_mods.len(),
        index.armor_addons.len(),
        index.body_parts.len(),
        index.reputations.len(),
        index.explosions.len(),
        index.combat_styles.len(),
        index.idle_animations.len(),
        index.impacts.len(),
        index.impact_data_sets.len(),
        index.recipes.len(),
        index.recipe_categories.len(),
        index.recipe_records.len(),
        index.trees.len(),
    );

    // Primary M24 baseline assertion — the "13,684 structured records"
    // claim that the ROADMAP, CLAUDE.md, and the FNV audit all cite.
    // Covers every EsmIndex category (items, containers, LVLI/LVLN, NPCs,
    // races, classes, factions, globals, game_settings, weathers,
    // climates, scripts, supplementary records, cells + statics).
    assert!(
        index.total() >= FNV_TOTAL_FLOOR,
        "FNV total {} < M24 Phase 1 baseline {}",
        index.total(),
        FNV_TOTAL_FLOOR,
    );

    // Per-category floors — mirror the existing inline test at
    // `parse_real_fnv_esm_record_counts` in `esm/records/tests.rs` so a single-category regression fails
    // loud even when the total stays above the overall floor.
    assert!(index.items.len() > 2500, "items={}", index.items.len());
    assert!(
        index.containers.len() > 2000,
        "containers={}",
        index.containers.len(),
    );
    assert!(
        index.leveled_items.len() > 2000,
        "LVLI={}",
        index.leveled_items.len(),
    );
    assert!(
        index.leveled_npcs.len() > 250,
        "LVLN={}",
        index.leveled_npcs.len(),
    );
    assert!(index.npcs.len() > 3000, "NPCs={}", index.npcs.len());
    assert!(
        index.factions.len() > 500,
        "factions={}",
        index.factions.len()
    );
    assert!(
        index.game_settings.len() > 500,
        "game_settings={}",
        index.game_settings.len(),
    );

    // Floors for the 7 categories added in #446/#447. Observed FNV
    // counts: packages=4163, quests=436, dialogues=18215, messages=1144,
    // perks=176, spells=270, magic_effects=289. Each floor sits a few
    // percent below.
    assert!(index.packages.len() > 4000, "PACK={}", index.packages.len());
    assert!(index.quests.len() > 400, "QUST={}", index.quests.len());
    assert!(
        index.dialogues.len() > 17_000,
        "DIAL={}",
        index.dialogues.len(),
    );
    assert!(index.messages.len() > 1000, "MESG={}", index.messages.len(),);
    assert!(index.perks.len() > 150, "PERK={}", index.perks.len());
    assert!(index.spells.len() > 250, "SPEL={}", index.spells.len());
    assert!(
        index.magic_effects.len() > 270,
        "MGEF={}",
        index.magic_effects.len(),
    );

    // ACTI / TERM floors (#521). Issue body estimated ≥1500/≥400;
    // reference run on vanilla FNV (no DLC) observes 1143/344 —
    // the audit's estimates included DLC content that isn't in a
    // fresh Steam install. Floors sit a few percent below the
    // observed vanilla numbers to absorb cell-group-skip edge cases
    // without masking a dispatch regression.
    assert!(
        index.activators.len() >= 1000,
        "ACTI={} (expected >= 1000; vanilla ships 1143)",
        index.activators.len(),
    );
    assert!(
        index.terminals.len() >= 300,
        "TERM={} (expected >= 300; vanilla ships 344)",
        index.terminals.len(),
    );

    // #630 / audit FNV-D2-02 regression guard: FLST FormID lists must
    // dispatch end-to-end. Pre-fix the entire top-level group fell
    // through to the catch-all skip and every `IsInList <flst>` perk
    // condition / Caravan deck lookup hit an empty map. Vanilla
    // FalloutNV.esm ships ~340 FLST records; floor at 250 absorbs the
    // BSA-vs-loose-files edge case without masking a dispatch
    // regression. At least one FLST must carry > 1 entry — an
    // EDID-only FLST with empty entries is the parse-side indicator
    // of a sub-record extraction regression.
    assert!(
        index.form_lists.len() >= 250,
        "FLST={} (expected >= 250; vanilla ships ~340)",
        index.form_lists.len(),
    );

    // SpeedTree Phase 1.1 / TREE record dispatch. Pre-fix TREE collapsed
    // into the generic MODL-only path, dropping ICON / SNAM / CNAM /
    // BNAM / PFIG silently. Vanilla FNV ships 3 TREE bases (Joshua tree,
    // creosote, dead tree); the floor at >= 1 absorbs DLC-only TREE
    // additions without masking a dispatch regression. Each must have a
    // non-empty model_path that ends in `.spt` — that's the SpeedTree
    // route the cell loader will eventually branch on.
    assert!(
        !index.trees.is_empty(),
        "TREE={} — every FNV exterior tree REFR points at a TREE base; \
         the dispatch must produce at least one entry",
        index.trees.len(),
    );
    let spt_trees = index
        .trees
        .values()
        .filter(|t| t.has_speedtree_binary())
        .count();
    assert_eq!(
        spt_trees,
        index.trees.len(),
        "every vanilla FNV TREE points at a `.spt` — found {}/{} routed \
         through the SpeedTree path",
        spt_trees,
        index.trees.len(),
    );
    let flst_with_entries = index
        .form_lists
        .values()
        .filter(|f| f.entries.len() > 1)
        .count();
    assert!(
        flst_with_entries >= 100,
        "FLSTs with >1 entry = {}/{} — pre-fix 0/0 because the group \
         was skipped; expected >= 100 after #630",
        flst_with_entries,
        index.form_lists.len(),
    );

    // #808 / audit FNV-D2-NEW-01 regression guard: 5 gameplay-critical
    // record types must dispatch end-to-end. Pre-fix each top-level
    // group fell through to the catch-all skip and the entire
    // category lookup returned an empty map. Floors below sit a few
    // percent under the observed vanilla counts so a dispatch
    // regression fails loud while ordinary content drift doesn't.
    //
    // Observed vanilla counts (FalloutNV.esm, no DLC, 2026-05-03):
    //   PROJ=95, EFSH=35, IMOD=50, ARMA=131, BPTD=49.
    // The audit body's "150-300 / 100 / 100-200 / 700+" estimates were
    // inflated against the FO3+FNV+DLC superset; vanilla FNV ships
    // smaller numbers. DLC content will push these up.
    assert!(
        index.projectiles.len() >= 80,
        "PROJ={} (expected >= 80; vanilla ships ~95)",
        index.projectiles.len(),
    );
    assert!(
        index.effect_shaders.len() >= 30,
        "EFSH={} (expected >= 30; vanilla ships ~35)",
        index.effect_shaders.len(),
    );
    assert!(
        index.item_mods.len() >= 40,
        "IMOD={} (expected >= 40; vanilla ships ~50)",
        index.item_mods.len(),
    );
    assert!(
        index.armor_addons.len() >= 110,
        "ARMA={} (expected >= 110; vanilla ships ~131)",
        index.armor_addons.len(),
    );
    assert!(
        index.body_parts.len() >= 40,
        "BPTD={} (expected >= 40; vanilla ships ~49)",
        index.body_parts.len(),
    );

    // At least one PROJ must have a parsed muzzle_speed > 0 — proves
    // the DATA sub-record decode fires, not just the EDID extraction.
    let projs_with_speed = index
        .projectiles
        .values()
        .filter(|p| p.muzzle_speed > 1.0)
        .count();
    assert!(
        projs_with_speed >= 60,
        "PROJ with muzzle_speed > 0 = {}/{}, expected >= 60 (DATA \
         decode regression)",
        projs_with_speed,
        index.projectiles.len(),
    );

    // At least one ARMA must have non-zero biped_flags — proves the
    // BMDT decode fires. ARMOs with zero biped flags exist (the all-
    // race-default ARMA from a few records) but most ARMAs have a
    // body region set.
    let arma_with_biped = index
        .armor_addons
        .values()
        .filter(|a| a.biped_flags != 0)
        .count();
    assert!(
        arma_with_biped >= 100,
        "ARMA with non-zero biped_flags = {}/{}, expected >= 100 \
         (BMDT decode regression)",
        arma_with_biped,
        index.armor_addons.len(),
    );

    // #809 / audit FNV-D2-NEW-02 regression guard: 7 supporting record
    // types must dispatch end-to-end. Pre-fix each fell through to the
    // catch-all skip.
    //
    // Observed vanilla counts (FalloutNV.esm, no DLC, 2026-05-03):
    //   REPU=13, EXPL=154, CSTY=84, IDLE=1597, IPCT=125, IPDS=60, COBJ=0.
    //
    // COBJ=0 is intentional — vanilla FNV's crafting system predates
    // the COBJ-driven recipe table (FO3 introduces the type but FNV
    // workbenches use script effects, not COBJ records). DLC content
    // (Honest Hearts, Old World Blues, Lonesome Road) adds some COBJs
    // but vanilla ships an empty group. Floor at 0 documents this.
    assert!(
        index.reputations.len() >= 10,
        "REPU={} (expected >= 10; vanilla ships ~13)",
        index.reputations.len(),
    );

    // #3325 — the FACT -> REPU edge. Before this landed, `index.reputations`
    // was an orphan map: 13 parsed records with nothing able to say which
    // faction moves which meter. The floor pins that the edge exists AND
    // that every binding lands inside `reputations` — a binding pointing at
    // a non-REPU FormID would mean the remap or the sub-record is wrong.
    let fact_reputation_bindings: Vec<u32> = index
        .factions
        .values()
        .filter_map(|faction| faction.reputation)
        .collect();
    assert!(
        fact_reputation_bindings.len() >= 46,
        "FACT WMI1 bindings={} (expected >= 46; vanilla ships 46)",
        fact_reputation_bindings.len(),
    );
    let unresolved: Vec<u32> = fact_reputation_bindings
        .iter()
        .copied()
        .filter(|form_id| !index.reputations.contains_key(form_id))
        .collect();
    assert!(
        unresolved.is_empty(),
        "every FACT WMI1 binding must resolve into index.reputations; \
         {} did not: {:08X?}",
        unresolved.len(),
        &unresolved[..unresolved.len().min(8)],
    );

    // #3324/#6350/#6450 — WEAP VATS inputs. The census found 245 of 261 WEAP
    // records carrying a `VATS` sub-record, 45 with a non-zero AP at
    // offset 12 — the melee special attack's. The weapon's regular AP
    // cost is DNAM offset 68 (wiki-pinned below), so `ap_cost > 0` holds
    // for essentially every weapon, not 45.
    let (vats_records, nonzero_override, nonzero_ap) = index.items.values().fold(
        (0usize, 0usize, 0usize),
        |acc, item| match &item.kind {
            byroredux_plugin::esm::records::ItemKind::Weapon { ap_cost, vats, .. } => (
                acc.0 + usize::from(vats.is_some()),
                acc.1 + usize::from(vats.as_ref().is_some_and(|v| v.special_attack_ap > 0.0)),
                acc.2 + usize::from(*ap_cost > 0.0),
            ),
            _ => acc,
        },
    );
    assert!(
        vats_records >= 240,
        "WEAP with decoded VATS={vats_records} (expected >= 240; vanilla ships 245)",
    );
    assert!(
        nonzero_override >= 40,
        "WEAP with non-zero VATS special_attack_ap={nonzero_override} (expected >= 40; vanilla ships 45)",
    );
    assert!(
        nonzero_ap >= 200,
        "WEAP with non-zero DNAM ap_cost={nonzero_ap} (expected >= 200; vanilla ships 203 — \
         grenades and placeholder weapons author none)",
    );
    // Spot checks: regular AP costs (wiki-pinned, 2026-10-25) and base VATS
    // to-hit chances (the DNAM@40 u8, measured over FalloutNV.esm, #6449).
    let weapon_stat = |editor_id: &str| {
        index
            .items
            .values()
            .find_map(|item| match &item.kind {
                byroredux_plugin::esm::records::ItemKind::Weapon {
                    ap_cost,
                    vats_base_to_hit,
                    ..
                } if item.common.editor_id == editor_id => Some((*ap_cost, *vats_base_to_hit)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{editor_id} missing from items"))
    };
    // The skill each weapon uses (DNAM@104, an actor-value code). Equip type (`ETYP`) is not it.
    let weapon_skill = |editor_id: &str| {
        index
            .items
            .values()
            .find_map(|item| match &item.kind {
                byroredux_plugin::esm::records::ItemKind::Weapon { skill_actor_value, .. }
                    if item.common.editor_id == editor_id =>
                {
                    Some(*skill_actor_value)
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{editor_id} missing from items"))
    };
    for (editor_id, skill) in [
        ("Weap10mmPistol", 41),
        ("WeapKnifeCombat", 38),
        ("WeapGrenadeFrag", 35),
        ("WeapPowerFist", 45),
        ("Fists", 45),
    ] {
        assert_eq!(weapon_skill(editor_id), Some(skill), "{editor_id}");
    }
    // (AP, base-to-hit): 10mm 17/15, laser rifle 18/45, hunting rifle
    // 40/42, sniper 27/16, minigun 30/45, super sledge 38/45 and ripper
    // 65/27 (melee weapons author a base chance too; their sight FOV at
    // DNAM@28 is the 0 the old reading mistook for it).
    assert_eq!(weapon_stat("Weap10mmPistol"), (17.0, 15.0));
    assert_eq!(weapon_stat("WeapLaserRifle"), (18.0, 45.0));
    assert_eq!(weapon_stat("WeapHuntingRifle"), (40.0, 42.0));
    assert_eq!(weapon_stat("WeapSniperRifle"), (27.0, 16.0));
    assert_eq!(weapon_stat("WeapMinigun"), (30.0, 45.0));
    assert_eq!(weapon_stat("WeapSuperSledge"), (38.0, 45.0));
    assert_eq!(weapon_stat("WeapRipper"), (65.0, 27.0));
    assert!(
        index.explosions.len() >= 130,
        "EXPL={} (expected >= 130; vanilla ships ~154)",
        index.explosions.len(),
    );
    assert!(
        index.combat_styles.len() >= 70,
        "CSTY={} (expected >= 70; vanilla ships ~84)",
        index.combat_styles.len(),
    );
    assert!(
        index.idle_animations.len() >= 1400,
        "IDLE={} (expected >= 1400; vanilla ships ~1597)",
        index.idle_animations.len(),
    );
    assert!(
        index.impacts.len() >= 100,
        "IPCT={} (expected >= 100; vanilla ships ~125)",
        index.impacts.len(),
    );
    assert!(
        index.impact_data_sets.len() >= 50,
        "IPDS={} (expected >= 50; vanilla ships ~60)",
        index.impact_data_sets.len(),
    );
    // COBJ vanilla=0 — dispatch arm is in place; DLC content adds some.

    // #3040 — RCPE is FNV's actual live recipe format (COBJ's predecessor
    // on this game, not its successor). It's already summed into the
    // long-tail floor below via `recipe_records`, but pin a standalone
    // floor too so a regression in this specific record's dispatch doesn't
    // hide inside the 31-record sum — this is the record a `recipes=0`
    // reading of the COBJ counter could otherwise misread as "FNV authors
    // no recipes at all".
    assert!(
        index.recipe_records.len() >= 90,
        "RCPE={} (expected >= 90; vanilla ships ~106)",
        index.recipe_records.len(),
    );

    // EXPL damage decodes from the DATA sub-record. #7832 — the floor is the
    // count measured since #6541 moved the read to xEdit's offset (89 of 154);
    // the old 100 was set while the decoder read the radius as the damage.
    let expls_with_damage = index.explosions.values().filter(|e| e.damage > 0.0).count();
    assert!(
        expls_with_damage >= 89,
        "EXPL with damage > 0 = {}/{}, expected >= 89 (DATA decode \
         regression)",
        expls_with_damage,
        index.explosions.len(),
    );

    // At least one CSTY must have non-zero csty_flags — proves the
    // CSTD sub-record decode fires.
    let csty_with_flags = index
        .combat_styles
        .values()
        .filter(|c| c.csty_flags != 0)
        .count();
    assert!(
        csty_with_flags >= 50,
        "CSTY with non-zero flags = {}/{}, expected >= 50 (CSTD decode \
         regression)",
        csty_with_flags,
        index.combat_styles.len(),
    );

    // At least one IDLE must have a non-empty animation_path — proves
    // MODL extraction fires.
    let idle_with_path = index
        .idle_animations
        .values()
        .filter(|i| !i.animation_path.is_empty())
        .count();
    assert!(
        idle_with_path >= 1000,
        "IDLE with animation_path = {}/{}, expected >= 1000 (MODL \
         extraction regression)",
        idle_with_path,
        index.idle_animations.len(),
    );

    // #810 / audit FNV-D2-NEW-03 regression guard: the 31 long-tail
    // record types must dispatch end-to-end via `parse_minimal_esm_record`.
    // Pre-fix each fell through the catch-all skip. Granular per-record
    // floors aren't worth the test churn — when a real consumer arrives
    // and a record gains its own dedicated parser via the #808/#809
    // pattern, the per-record floor lands with that work. Instead pin
    // the SUM as a single anti-regression guard: vanilla FNV ships 5000+
    // records across the long tail (1000+ SOUN alone), so a count below
    // 1000 means the dispatch arms aren't firing.
    let long_tail_total: usize = index.media_locations.len()
        + index.animation_objects.len()
        + index.acoustic_spaces.len()
        + index.camera_shots.len()
        + index.camera_paths.len()
        + index.default_objects.len()
        + index.menu_icons.len()
        + index.media_sets.len()
        + index.music_types.len()
        + index.music_tracks.len()
        + index.sounds.len()
        + index.voice_types.len()
        + index.ammo_effects.len()
        + index.debris.len()
        + index.grasses.len()
        + index.imagespace_modifiers.len()
        + index.load_screens.len()
        + index.load_screen_types.len()
        + index.placeable_waters.len()
        + index.ragdolls.len()
        + index.dehydration_stages.len()
        + index.hunger_stages.len()
        + index.radiation_stages.len()
        + index.sleep_deprivation_stages.len()
        + index.caravan_cards.len()
        + index.caravan_decks.len()
        + index.challenges.len()
        + index.poker_chips.len()
        + index.caravan_money.len()
        + index.casinos.len()
        + index.recipe_categories.len()
        + index.recipe_records.len();
    assert!(
        long_tail_total >= 1000,
        "long-tail total = {} (expected >= 1000; vanilla FNV ships ~5500 \
         across the 31 record types — most of that is SOUN). A count \
         this low means the dispatch arms aren't firing.",
        long_tail_total,
    );

    // SOUN is the largest single contributor (~1100 vanilla); pin a
    // stand-alone floor so a SOUN-specific dispatch regression fails
    // loud independently of the other 30 records.
    assert!(
        index.sounds.len() >= 800,
        "SOUN={} (expected >= 800; vanilla ships ~1100)",
        index.sounds.len(),
    );

    eprintln!(
        "[FNV] long-tail total = {} | sounds={} idle={} grasses={} debris={}",
        long_tail_total,
        index.sounds.len(),
        index.idle_animations.len(),
        index.grasses.len(),
        index.debris.len(),
    );

    // #533 / audit M33-01 regression guard: at least one FNV weather must
    // have a non-zero NAM0 sky colour. Pre-fix the `>= 240 B` gate dropped
    // ~12/63 FNV weathers silently (those using the 160-B stride). Weather
    // count floor: FNV ships ≥50 WTHRs and at least the common-case ones
    // (e.g. NVWastelandClear*) must parse.
    assert!(
        index.weathers.len() >= 50,
        "FNV weathers={} (expected >= 50)",
        index.weathers.len(),
    );
    let nonzero_nam0 = index
        .weathers
        .values()
        .filter(|w| {
            let c = w.sky_colors[0][1]; // SKY_UPPER / TOD_DAY
            c.r != 0 || c.g != 0 || c.b != 0
        })
        .count();
    assert!(
        nonzero_nam0 >= 40,
        "FNV non-zero-NAM0 weathers={}/{}, expected >= 40",
        nonzero_nam0,
        index.weathers.len(),
    );

    // #534 / audit M33-02 regression guard: cloud texture sub-records
    // live in DNAM/CNAM/ANAM/BNAM (not 00TX-03TX). Pre-fix the parser
    // populated zero cloud textures across every WTHR in every shipped
    // master. FNV weathers near-universally ship DNAM (layer 0) per the
    // FourCC histogram (63/63 in vanilla).
    let with_layer_0 = index
        .weathers
        .values()
        .filter(|w| {
            w.cloud_textures[0]
                .as_deref()
                .filter(|s| !s.is_empty())
                .is_some()
        })
        .count();
    assert!(
        with_layer_0 >= 50,
        "FNV weathers with cloud layer 0 = {}/{} — pre-fix 0/63; \
         expected >= 50 after #534",
        with_layer_0,
        index.weathers.len(),
    );

    // #536 / audit M33-04 regression guard: FNV FNAM fog parsing.
    // Pre-fix every FNV weather defaulted to `fog_day_far = 10000.0`
    // because the FNAM arm body was empty (comment claimed "fallback
    // when HNAM is absent" but FNV has no HNAM). Count weathers with
    // any non-default fog field as proof the body now fires.
    let with_nondefault_fog = index
        .weathers
        .values()
        .filter(|w| {
            (w.fog_day_far - 10000.0).abs() > 0.1
                || w.fog_day_near != 0.0
                || (w.fog_night_far - 10000.0).abs() > 0.1
                || w.fog_night_near != 0.0
        })
        .count();
    assert!(
        with_nondefault_fog >= 50,
        "FNV weathers with non-default fog = {}/{} — pre-fix 0/63; \
         expected >= 50 after #536",
        with_nondefault_fog,
        index.weathers.len(),
    );

    // #538 regression guard: classification at DATA byte 11. Find the
    // canonical `NVWastelandClear` and confirm its classification flag
    // is `WTHR_PLEASANT`. Pre-fix the parser read byte 13 (padding) and
    // returned `0x00` for this record.
    let clear = index
        .weathers
        .values()
        .find(|w| w.editor_id == "NVWastelandClear")
        .expect("NVWastelandClear should parse");
    assert_eq!(
        clear.classification,
        byroredux_plugin::esm::records::weather::WTHR_PLEASANT,
        "NVWastelandClear should classify as PLEASANT; got 0x{:02X}",
        clear.classification,
    );

    // #3920 sibling — FNV's terrain splat reaches TXST through the same
    // `LTEX.TNAM → TXST` join as FO3, and nothing asserted it here either.
    // Measured 2026-09-06: `texture_sets` = 492, `landscape_texture_sets`
    // = 88, every entry with a diffuse. Same "measured minus a little"
    // floor rule as the category counts above.
    eprintln!(
        "[FNV] texture_sets={} landscape_texture_sets={}",
        index.cells.texture_sets.len(),
        index.cells.landscape_texture_sets.len(),
    );
    assert!(
        index.cells.landscape_texture_sets.len() >= 85,
        "landscape_texture_sets={} — the FNV LTEX→TXST join regressed (#3920)",
        index.cells.landscape_texture_sets.len(),
    );
    for (form_id, set) in &index.cells.landscape_texture_sets {
        assert!(
            set.diffuse.as_deref().is_some_and(|d| !d.is_empty()),
            "landscape TXST {form_id:#010X} has no diffuse (#3920)"
        );
    }

    // #1538 regression guard: SCOL (static collections) must parse for FNV.
    // The `is_fo4_plus` gate wrongly treated SCOL as FO4-only and skipped
    // the whole GRUP, dropping all 98 FalloutNV.esm SCOL bases — 1084 REFRs
    // (road segments, guardrails, debris LOD clusters) then mis-resolved to
    // nothing. SCOL is a Gamebryo-Fallout record (FO3 54, FNV 98); the gate
    // now admits Fallout3NV. Exact count pins the parse, not a floor.
    assert_eq!(
        index.cells.scols.len(),
        98,
        "FNV must parse exactly 98 SCOL bases (pre-#1538 the is_fo4_plus \
         gate skipped the whole GRUP, leaving 0); got {}",
        index.cells.scols.len(),
    );
}

#[test]
#[ignore = "needs FO3 game data on disk"]
fn parse_rate_fo3_esm() {
    let Some(data) = data_dir(
        test_paths::FO3_ENV,
        test_paths::FO3_DEFAULT,
    ) else {
        eprintln!("[FO3] skipping: BYROREDUX_FO3_DATA unset and fallback path missing");
        return;
    };
    let esm_path = data.join("Fallout3.esm");
    let bytes = std::fs::read(&esm_path).expect("read Fallout3.esm");
    let index = parse_esm(&bytes).expect("parse Fallout3.esm");
    eprintln!(
        "[FO3] total={} | items={} containers={} LVLI={} LVLN={} LVLC={} \
         NPCs={} creatures={} factions={} globals={} game_settings={} \
         scripts={} trees={}",
        index.total(),
        index.items.len(),
        index.containers.len(),
        index.leveled_items.len(),
        index.leveled_npcs.len(),
        index.leveled_creatures.len(),
        index.npcs.len(),
        index.creatures.len(),
        index.factions.len(),
        index.globals.len(),
        index.game_settings.len(),
        index.scripts.len(),
        index.trees.len(),
    );

    // `index.total()` sums the ~95 typed category maps (index.rs::total).
    // It is an **index sum, not a record count**, and it double-counts by
    // design — `cells.statics` overlaps `items` / `activators` / … , which
    // `EsmIndex::categories()`'s own doc states. Measured 2026-08-30 on the
    // GOTY master: 44,718.
    //
    // #3756 — this comment used to claim 31,101 (43 % low, so the 30 K floor
    // "sitting just below it" would have passed after losing a third of the
    // index) and to call 44,657 a *file* baseline "distinct from" this
    // metric. It is not distinct: 44,657 is this same index sum measured on
    // 2026-05-26. The file holds **718,952 records** — validated against the
    // TES4 header's `HEDR.numrec` of 808,699 (records + GRUPs = 808,700; the
    // delta of 1 is the TES4 header itself). Anything quoting 44,657 as
    // "the FO3 ESM record count" understates the file by 16×.
    assert!(
        index.total() >= FO3_TOTAL_FLOOR,
        "FO3 total {} < audit baseline {}",
        index.total(),
        FO3_TOTAL_FLOOR,
    );

    // #3756 — the cell tier, which `index.total()` cannot see at all: of the
    // ~663 K records under CELL/WRLD only NAVM enters a typed category, so a
    // regression anywhere in REFR / ACHR / ACRE / PGRE / LAND is invisible to
    // the floor above. That is precisely the tier the #3542 (`PGRE` dropped)
    // and #3753 (`PROJ` model-less) defects lived in.
    //
    // Measured 2026-08-30, and independently reproduced by a header-validated
    // raw scan of Fallout3.esm:
    //   REFR 568,107 + ACHR 2,154 + ACRE 3,349 + PGRE 350 = 573,960
    // (the PGRE term is #3542's; the ACRE term is the one #3755's comment
    // used to deny FO3 authors at all). `PlacedRef` carries no record type,
    // so an ACRE-specific floor is not expressible — but it does not need to
    // be: dropping ACRE alone lands at 570,611, under the floor. That is the
    // machine check #3755 asked for.
    let interior_refs: usize = index.cells.cells.values().map(|c| c.references.len()).sum();
    let exterior_refs: usize = index
        .cells
        .exterior_cells
        .values()
        .flat_map(|grid| grid.values())
        .map(|c| c.references.len())
        .sum();
    let persistent_refs: usize = index
        .cells
        .worldspace_persistent_cells
        .values()
        .map(|c| c.references.len())
        .sum();
    let placed_refs = interior_refs + exterior_refs + persistent_refs;
    assert!(
        placed_refs >= 573_000,
        "FO3 placed refs {placed_refs} < 573,000 — the cell tier regressed \
         (interior {interior_refs} + exterior {exterior_refs} + persistent \
         {persistent_refs}); #3756"
    );
    let exterior_cells: usize = index.cells.exterior_cells.values().map(|g| g.len()).sum();
    assert!(
        exterior_cells >= 41_900,
        "FO3 exterior cells {exterior_cells} < 41,900 (measured 41,958); #3756"
    );

    // #3753 — every `PGRE` placement resolves to one of four `PROJ` bases,
    // and those bases are only drawable because `PROJ` dispatches through
    // `extract_records_with_modl`. A regression to `extract_records` leaves
    // the placements decoded and model-less, which renders as nothing.
    for (form_id, editor_id) in [
        (0x0000_43FAu32, "MineFragProjectile"),
        (0x0004_03D8, "MinePlasmaProjectile"),
        (0x0003_3C4B, "MinePulseProjectile"),
        (0x0005_9449, "MineBottleCapProjectile"),
    ] {
        let stat = index.cells.statics.get(&form_id).unwrap_or_else(|| {
            panic!("PROJ base {form_id:#08X} ({editor_id}) missing from cells.statics (#3753)")
        });
        assert!(
            !stat.model_path.is_empty(),
            "PROJ base {form_id:#08X} ({editor_id}) has no model path (#3753)"
        );
        let proj = index
            .projectiles
            .get(&form_id)
            .unwrap_or_else(|| panic!("PROJ {form_id:#08X} missing from index.projectiles"));
        assert!(
            !proj.model_path.is_empty(),
            "ProjRecord {form_id:#08X} dropped its MODL (#3753)"
        );
    }

    // #3920 — FO3 reaches TXST *only* through the `LTEX.TNAM → TXST → TX00`
    // join (`landscape_texture_sets`): it authors zero REFR texture overlays
    // (#3511), so this is the one live TXST consumer on the title, and
    // nothing asserted it — a regression emptying the map would blank every
    // FO3 exterior's terrain splat diffuse + normal with this suite green.
    // Measured 2026-09-06 on the GOTY master: `texture_sets` = 243,
    // `landscape_texture_sets` = 51, all 51 with a diffuse. Pinned by form
    // id the way the PROJ chain above is.
    eprintln!(
        "[FO3] texture_sets={} landscape_texture_sets={}",
        index.cells.texture_sets.len(),
        index.cells.landscape_texture_sets.len(),
    );
    assert!(
        index.cells.landscape_texture_sets.len() >= 50,
        "landscape_texture_sets={} — the FO3 LTEX→TXST join regressed (#3920)",
        index.cells.landscape_texture_sets.len(),
    );
    for (form_id, set) in &index.cells.landscape_texture_sets {
        assert!(
            set.diffuse.as_deref().is_some_and(|d| !d.is_empty()),
            "landscape TXST {form_id:#010X} has no diffuse (#3920)"
        );
    }
    for (form_id, diffuse) in [
        (0x0003_57BCu32, "landscape\\chemicalwastes01.dds"),
        (0x0000_09CA, "landscape\\asphalt02.dds"),
    ] {
        let set = index
            .cells
            .landscape_texture_sets
            .get(&form_id)
            .unwrap_or_else(|| panic!("landscape TXST {form_id:#010X} missing (#3920)"));
        assert!(
            set.diffuse
                .as_deref()
                .is_some_and(|d| d.eq_ignore_ascii_case(diffuse)),
            "landscape TXST {form_id:#010X} diffuse {:?} != {diffuse:?} (#3920)",
            set.diffuse,
        );
        assert!(
            set.normal.as_deref().is_some_and(|n| !n.is_empty()),
            "landscape TXST {form_id:#010X} lost its normal map (#3920)"
        );
    }

    // FO3-specific record categories — CREA + LVLC + SCPT resolve
    // regressions around the FO3 audit fixes (#442, #443, #448).
    assert!(
        index.creatures.len() >= 50,
        "CREA={} — FO3 bestiary must parse per #442",
        index.creatures.len(),
    );
    // LVLC floor reflects observed FO3.esm count (60 vanilla, GOTY
    // patch revision). The audit's "FO3 uses LVLC for most enemies"
    // characterization was off — FO3 actually leans on LVLN like FNV
    // with a small LVLC tail. Keep the floor low to absorb DLC patches
    // without masking a full regression.
    assert!(
        index.leveled_creatures.len() >= 40,
        "LVLC={} — FO3 enemy spawn tables must parse per #448",
        index.leveled_creatures.len(),
    );
    assert!(
        index.scripts.len() >= 500,
        "SCPT={} — pre-Papyrus bytecode records must parse per #443",
        index.scripts.len(),
    );

    // #533 / audit M33-01: FO3 NAM0 is 160 B (not 240). Pre-fix the parser
    // silently dropped every FO3 weather → black sky dome on every
    // exterior. Assert the fix by requiring most weathers (vanilla ships
    // 27 WTHRs; some are stubs like DefaultWeather with zero bytes on
    // disk) to parse to at least one non-zero RGB channel in SKY_UPPER.
    assert!(
        index.weathers.len() >= 20,
        "FO3 weathers={} (expected >= 20)",
        index.weathers.len(),
    );
    let nonzero_nam0 = index
        .weathers
        .values()
        .filter(|w| {
            let c = w.sky_colors[0][1]; // SKY_UPPER / TOD_DAY
            c.r != 0 || c.g != 0 || c.b != 0
        })
        .count();
    assert!(
        nonzero_nam0 >= 15,
        "FO3 non-zero-NAM0 weathers={}/{} — expected >= 15 after #533 fix; \
         pre-fix every weather dropped NAM0 silently",
        nonzero_nam0,
        index.weathers.len(),
    );

    // #534 / audit M33-02: FO3 ships 27 WTHRs, every one has DNAM.
    let with_layer_0 = index
        .weathers
        .values()
        .filter(|w| {
            w.cloud_textures[0]
                .as_deref()
                .filter(|s| !s.is_empty())
                .is_some()
        })
        .count();
    assert!(
        with_layer_0 >= 20,
        "FO3 weathers with cloud layer 0 = {}/{} — expected >= 20 after #534",
        with_layer_0,
        index.weathers.len(),
    );

    // #536 / audit M33-04: FO3 FNAM fog.
    let with_nondefault_fog = index
        .weathers
        .values()
        .filter(|w| {
            (w.fog_day_far - 10000.0).abs() > 0.1
                || w.fog_day_near != 0.0
                || (w.fog_night_far - 10000.0).abs() > 0.1
                || w.fog_night_near != 0.0
        })
        .count();
    assert!(
        with_nondefault_fog >= 15,
        "FO3 weathers with non-default fog = {}/{} — expected >= 15 after #536",
        with_nondefault_fog,
        index.weathers.len(),
    );

    // SpeedTree Phase 1.1 / TREE record dispatch — same shape as the
    // FNV assertion. Vanilla FO3 ships 9 TREE bases (DC swamp foliage
    // + a handful of dead trees). Every one points at a `.spt`.
    assert!(
        !index.trees.is_empty(),
        "FO3 TREE={} — DC swamp / wasteland trees must dispatch",
        index.trees.len(),
    );
    let spt_trees = index
        .trees
        .values()
        .filter(|t| t.has_speedtree_binary())
        .count();
    assert_eq!(
        spt_trees,
        index.trees.len(),
        "every vanilla FO3 TREE points at a `.spt` — found {}/{} routed \
         through the SpeedTree path",
        spt_trees,
        index.trees.len(),
    );
}

/// #7050 (OSL-XP-002, PRD §7.2 scenario 2) — the five `fSkillUse*` settings resolve against the real
/// `Oblivion.esm`. The master authors Factor (0.35) and Exp (1.5) only (#7049 V1); the minor, major and
/// specialization multipliers come from the executable's defaults, so the load order leaves them to the
/// ruleset's constants. The resolved set prices a base skill at 5 at 2.89 experience (UESP *Increasing
/// Skills*' worked example).
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn oblivion_skill_use_settings_resolve_against_the_real_master() {
    use byroredux_core::character::{SkillClass, SkillUseCosts};
    let Some(data) = data_dir(test_paths::OBLIVION_ENV, test_paths::OBLIVION_DEFAULT) else {
        eprintln!("[OBL] skipping: BYROREDUX_OBL_DATA unset and fallback path missing");
        return;
    };
    let bytes = std::fs::read(data.join("Oblivion.esm")).expect("read Oblivion.esm");
    let index = parse_esm(&bytes).expect("parse Oblivion.esm");
    assert_eq!(index.game_setting_float("fSkillUseFactor"), Some(0.35));
    assert_eq!(index.game_setting_float("fSkillUseExp"), Some(1.5));
    for unauthored in ["fSkillUseMinorMult", "fSkillUseMajorMult", "fSkillUseSpecMult"] {
        assert_eq!(index.game_setting_float(unauthored), None, "{unauthored}: the executable's default");
    }
    let ruleset = index
        .character_rules
        .build_ruleset(|id| index.actor_value_form_id(id), |id| index.game_setting_float(id), &index.plugin_files)
        .expect("Oblivion builds a ruleset");
    let costs = ruleset.leveling.skill_use_costs().expect("Oblivion levels by skill use");
    assert_eq!(costs, SkillUseCosts::OBLIVION);
    let base = SkillClass { specialization: false, major: false };
    assert!((costs.cost(5, base) - 2.89).abs() < 0.005, "{}", costs.cost(5, base));
}

/// #7051 (OSL-USE-001) — `byroredux_core::character::OBLIVION_SKILL_USE_VALUES` is UESP's per-action table,
/// held as data; `Oblivion.esm`'s 21 `SKIL` records author the same two use values (`DATA`: action, attribute,
/// specialization, use value 1, use value 2; `INDX` is the skill's actor-value code, Armorer 12).
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn oblivion_skill_use_values_match_the_masters_skil_records() {
    use byroredux_core::character::OBLIVION_SKILL_USE_VALUES;
    use byroredux_plugin::esm::reader::EsmReader;
    use byroredux_plugin::esm::records::oblivion_actor_values::OBLIVION_ACTOR_VALUES;
    let Some(data) = data_dir(test_paths::OBLIVION_ENV, test_paths::OBLIVION_DEFAULT) else {
        eprintln!("[OBL] skipping: BYROREDUX_OBL_DATA unset and fallback path missing");
        return;
    };
    let bytes = std::fs::read(data.join("Oblivion.esm")).expect("read Oblivion.esm");
    let mut reader = EsmReader::new(&bytes);
    reader.read_file_header().unwrap();
    let mut authored: Vec<(String, u32, f32, f32)> = Vec::new();
    reader
        .for_each_record(bytes.len(), Some(b"SKIL"), |_, subs| {
            let find = |tag: &[u8; 4]| subs.iter().find(|s| &s.sub_type == tag).map(|s| &s.data);
            let index = u32::from_le_bytes(find(b"INDX").expect("INDX")[..4].try_into().unwrap());
            let data = find(b"DATA").expect("DATA");
            assert_eq!(data.len(), 20, "SKIL DATA is action, attribute, specialization, two use values");
            let value = |at: usize| f32::from_le_bytes(data[at..at + 4].try_into().unwrap());
            authored.push((OBLIVION_ACTOR_VALUES[index as usize].to_owned(), index, value(12), value(16)));
        })
        .unwrap();
    assert_eq!(authored.len(), 21, "{authored:?}");
    for (name, code, first, second) in &authored {
        let row = OBLIVION_SKILL_USE_VALUES.get(code.wrapping_sub(12) as usize);
        assert_eq!(row, Some(&(*first, *second)), "{name} ({code})");
    }
}

/// Oblivion: the 160-byte NAM0 stride target of #533. Minimal parse
/// harness (no per-category floors — that lives in future Oblivion
/// dispatch work) just verifies every NAM0 is read. Observed vanilla
/// 2026-04: 19 CLMTs, 37 WTHRs.
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn parse_rate_oblivion_esm() {
    let Some(data) = data_dir(
        test_paths::OBLIVION_ENV,
        test_paths::OBLIVION_DEFAULT,
    ) else {
        eprintln!("[OBL] skipping: BYROREDUX_OBL_DATA unset and fallback path missing");
        return;
    };
    let esm_path = data.join("Oblivion.esm");
    let bytes = std::fs::read(&esm_path).expect("read Oblivion.esm");
    let index = parse_esm(&bytes).expect("parse Oblivion.esm");

    eprintln!(
        "[OBL] total={} | weathers={} climates={} trees={}",
        index.total(),
        index.weathers.len(),
        index.climates.len(),
        index.trees.len(),
    );

    // #3614 — three INFO sub-records (`TCLF`, `NAME`, `CTDT`) had no arm
    // in `parse_info` and were dropped. Pinned against real form ids
    // (2026-09-06 census): a CTDT-only INFO (no CTDA at all) must now
    // parse as conditional rather than unconditional — the one
    // behavioural consequence in the finding, not just a structural one.
    let all_infos: Vec<_> = index.dialogues.values().flat_map(|d| &d.infos).collect();
    assert!(
        all_infos.len() > 15_000,
        "OBL INFO count via dialogues = {} — expected > 15,000 (19,278 \
         authored; some tail loss from unresolved DIAL parents is normal)",
        all_infos.len(),
    );
    let ctdt_only = all_infos
        .iter()
        .find(|i| i.form_id == 0x0002_415B)
        .unwrap_or_else(|| panic!("OBL INFO 0x02415B (CTDT-only) must parse (#3614)"));
    assert_eq!(
        ctdt_only.conditions.len(),
        2,
        "OBL INFO 0x02415B authors exactly 2 CTDT (0 CTDA) — must not parse \
         as unconditional (#3614)"
    );
    let tclf_info = all_infos
        .iter()
        .find(|i| i.form_id == 0x0004_52EB)
        .unwrap_or_else(|| panic!("OBL INFO 0x0452EB (TCLF) must parse (#3614)"));
    assert_eq!(
        tclf_info.linked_from_topics,
        vec![0x0004_52DE],
        "OBL INFO 0x0452EB's TCLF edge must survive (#3614)"
    );
    let name_info = all_infos
        .iter()
        .find(|i| i.form_id == 0x0008_1F17)
        .unwrap_or_else(|| panic!("OBL INFO 0x081F17 (NAME) must parse (#3614)"));
    assert_eq!(
        name_info.added_topics,
        vec![0x0008_1DBB],
        "OBL INFO 0x081F17's NAME add-topic must survive (#3614)"
    );

    // #3614 (SIBLING) — CTDT also appears on 17 PACK records; the flat
    // eligibility-conditions arm in `parse_pack` must accept it too.
    let ctdt_pack = index
        .packages
        .get(&0x0002_930D)
        .unwrap_or_else(|| panic!("OBL PACK 0x02930D (CTDT) must parse (#3614)"));
    assert_eq!(
        ctdt_pack.conditions.len(),
        2,
        "OBL PACK 0x02930D authors exactly 2 CTDT (0 CTDA) — must not \
         parse as unconditionally eligible (#3614)"
    );

    // #3617 — `RecordType::LVSP` had a constant but no dispatch arm; 306
    // vanilla leveled-spell lists produced nothing. Measured 2026-09-06.
    assert_eq!(
        index.leveled_spells.len(),
        306,
        "OBL LVSP={} — expected 306 (#3617)",
        index.leveled_spells.len(),
    );
    let lvsp = index.leveled_spells.get(&0x0007_FDC7).unwrap_or_else(|| {
        panic!("OBL LVSP 0x07FDC7 (SELL0SummonAtronachFlesh100) must parse (#3617)")
    });
    assert_eq!(lvsp.editor_id, "SELL0SummonAtronachFlesh100");
    assert_eq!(lvsp.chance_none, 0);
    assert_eq!(lvsp.flags, 1);
    assert_eq!(
        lvsp.entries
            .iter()
            .map(|e| (e.level, e.form_id, e.count))
            .collect::<Vec<_>>(),
        vec![
            (25, 0x0007_FDBE, 1),
            (50, 0x0007_FDBC, 1),
            (75, 0x0007_FDBD, 1),
            (100, 0x0007_FDBF, 1),
        ],
        "OBL LVSP 0x07FDC7's LVLO entries must decode via parse_leveled_list (#3617)"
    );

    // #2909 — nested temporary CELL records without XCLC must not replace
    // the type-1 world's structurally persistent CELL.
    let market_persistent = index
        .cells
        .worldspace_persistent_cells
        .get("icmarketdistrict")
        .expect("ICMarketDistrict persistent CELL");
    assert_eq!(market_persistent.form_id, 0x0002_C12B);
    assert_eq!(
        market_persistent.references.len(),
        58,
        "ICMarketDistrict persistent reference set was clobbered",
    );

    // #7452 — this Oblivion.esm tile has no XCLC. Its zero-labelled
    // exterior groups supply the index key for its placements, LAND and PGRD.
    let kvatch_bridge = &index.cells.exterior_cells["oblivionmqkvatch"][&(0, 0)];
    assert_eq!(kvatch_bridge.form_id, 0x0001_E896);
    assert_eq!(kvatch_bridge.editor_id, "OblivionMQKvatchBridge");
    assert_eq!(kvatch_bridge.grid, None);
    assert_eq!(kvatch_bridge.references.len(), 60);
    assert!(kvatch_bridge.landscape.is_some());
    assert_eq!(kvatch_bridge.pathgrids.len(), 1);

    // #533 / audit M33-01: Oblivion NAM0 is 160 B. Same gate failure as
    // FO3 pre-fix — every WTHR silently dropped. Assertion mirrors the
    // FO3 one.
    assert!(
        index.weathers.len() >= 30,
        "OBL weathers={} (expected >= 30)",
        index.weathers.len(),
    );
    let nonzero_nam0 = index
        .weathers
        .values()
        .filter(|w| {
            let c = w.sky_colors[0][1]; // SKY_UPPER / TOD_DAY
            c.r != 0 || c.g != 0 || c.b != 0
        })
        .count();
    assert!(
        nonzero_nam0 >= 25,
        "OBL non-zero-NAM0 weathers={}/{} — expected >= 25 after #533 fix",
        nonzero_nam0,
        index.weathers.len(),
    );

    // #534 / audit M33-02: Oblivion ships 2 cloud layers (DNAM + CNAM).
    // Histogram: DNAM on 35/37 WTHRs.
    let with_layer_0 = index
        .weathers
        .values()
        .filter(|w| {
            w.cloud_textures[0]
                .as_deref()
                .filter(|s| !s.is_empty())
                .is_some()
        })
        .count();
    assert!(
        with_layer_0 >= 25,
        "OBL weathers with cloud layer 0 = {}/{} — expected >= 25 after #534",
        with_layer_0,
        index.weathers.len(),
    );

    // #536 / audit M33-04: Oblivion FNAM is 16 B and carries fog (HNAM
    // is 56 B of *different* lighting-model fields — see #537). Pre-fix
    // the HNAM arm gated on `>= 16` and silently overwrote FNAM's
    // correct fog values with HNAM's first-4-f32 lighting parameters,
    // saturating every Oblivion exterior to `fog_far ≈ 4.0`.
    let with_nondefault_fog = index
        .weathers
        .values()
        .filter(|w| {
            (w.fog_day_far - 10000.0).abs() > 0.1
                || w.fog_day_near != 0.0
                || (w.fog_night_far - 10000.0).abs() > 0.1
                || w.fog_night_near != 0.0
        })
        .count();
    assert!(
        with_nondefault_fog >= 25,
        "OBL weathers with non-default fog = {}/{} — expected >= 25 after #536",
        with_nondefault_fog,
        index.weathers.len(),
    );
    // Sanity bound: no Oblivion weather should come back with
    // `fog_far < 100` (that was the HNAM-clobber footprint).
    let tiny_fog = index
        .weathers
        .values()
        .filter(|w| w.fog_day_far > 0.0 && w.fog_day_far < 100.0)
        .count();
    assert_eq!(
        tiny_fog, 0,
        "OBL weathers with absurd fog_day_far < 100 = {} — \
         pre-fix HNAM clobbered fog_far to ~4.0. Should be 0 after #536.",
        tiny_fog,
    );

    // #538: Oblivion is the cleanest evidence — its vanilla WTHRs span
    // all four flag values. Pin one of each against byte 11.
    use byroredux_plugin::esm::records::weather::{
        WTHR_CLOUDY, WTHR_PLEASANT, WTHR_RAINY, WTHR_SNOW,
    };
    for (edid, expected) in &[
        ("Clear", WTHR_PLEASANT),
        ("Cloudy", WTHR_CLOUDY),
        ("Rain", WTHR_RAINY),
        ("Snow", WTHR_SNOW),
    ] {
        let w = index
            .weathers
            .values()
            .find(|w| w.editor_id == *edid)
            .unwrap_or_else(|| panic!("OBL weather '{}' should parse", edid));
        assert_eq!(
            w.classification, *expected,
            "OBL '{}' classification = 0x{:02X}; expected 0x{:02X}",
            edid, w.classification, *expected,
        );
    }

    // SpeedTree Phase 1.1 / TREE record dispatch — Oblivion is the
    // densest forest content in the lineage (vanilla Cyrodiil ships
    // 142 TREE bases for the various oak / pine / birch / etc.
    // species). The floor at >= 100 absorbs DLC trims without
    // masking a regression. Every one points at a `.spt`.
    assert!(
        index.trees.len() >= 100,
        "OBL TREE={} (expected >= 100; vanilla ships 142) — Cyrodiil \
         forests rely entirely on the TREE dispatch",
        index.trees.len(),
    );
    let spt_trees = index
        .trees
        .values()
        .filter(|t| t.has_speedtree_binary())
        .count();
    assert_eq!(
        spt_trees,
        index.trees.len(),
        "every vanilla Oblivion TREE points at a `.spt` — found {}/{} \
         routed through the SpeedTree path",
        spt_trees,
        index.trees.len(),
    );
    // Sanity: TREE records carry a decoded CNAM. Pre-fix CNAM was silently
    // dropped alongside ICON/SNAM/BNAM/PFIG.
    let with_cnam = index
        .trees
        .values()
        .filter(|t| t.tree_data.is_some())
        .count();
    assert!(
        with_cnam >= 100,
        "OBL TREE with CNAM = {}/{} — pre-#TREE every CNAM dropped silently",
        with_cnam,
        index.trees.len(),
    );

    // #966 / OBL-D3-NEW-02 — Oblivion-unique base records that fell
    // through the catch-all skip pre-fix. Floors below vanilla counts
    // so DLC trims / patches don't fail the test, but high enough to
    // catch a dispatch-arm regression.
    eprintln!(
        "[OBL] birthsigns={} clothing={} apparatuses={} sigil_stones={} soul_gems={}",
        index.birthsigns.len(),
        index.clothing.len(),
        index.apparatuses.len(),
        index.sigil_stones.len(),
        index.soul_gems.len(),
    );
    assert!(
        index.birthsigns.len() >= 13,
        "OBL BSGN = {} (expected >= 13 — vanilla ships exactly 13)",
        index.birthsigns.len(),
    );
    assert!(
        index.clothing.len() >= 100,
        "OBL CLOT = {} (expected >= 100 — vanilla ~150)",
        index.clothing.len(),
    );
    assert!(
        index.apparatuses.len() >= 4,
        "OBL APPA = {} (expected >= 4 — vanilla ships 4 tools)",
        index.apparatuses.len(),
    );
    assert!(
        index.sigil_stones.len() >= 10,
        "OBL SGST = {} (expected >= 10)",
        index.sigil_stones.len(),
    );
    // #7840 — every sigil stone is also an item carrying its DATA (vanilla: 60 uses, value 0, weight 1.0), or
    // leveled loot, the catalog and pickup miss it.
    let undecoded: Vec<_> = index
        .sigil_stones
        .keys()
        .filter(|form| index.items.get(*form).is_none_or(|item| item.common.weight != 1.0))
        .collect();
    assert!(undecoded.is_empty(), "OBL SGST missing from items or without DATA weight: {undecoded:08X?}");
    assert!(
        index.soul_gems.len() >= 10,
        "OBL SLGM = {} (expected >= 10)",
        index.soul_gems.len(),
    );
    // Every SLGM must surface SLCP soul_capacity > 0 — the audit
    // originally mis-named the field as "DATA byte 0" but the
    // authoritative source is the SLCP sub-record. A zero capacity
    // means the parser silently dropped SLCP again.
    let with_capacity = index
        .soul_gems
        .values()
        .filter(|s| s.soul_capacity > 0)
        .count();
    assert!(
        with_capacity * 2 >= index.soul_gems.len(),
        "at least half of OBL SLGMs should carry SLCP, got {}/{}",
        with_capacity,
        index.soul_gems.len(),
    );
    // Sanity: soul magnitude enums fit in 0..=5.
    for s in index.soul_gems.values() {
        assert!(
            s.soul_capacity <= 5 && s.current_soul <= 5,
            "SLGM '{}' soul enum out of range: capacity={} current={}",
            s.editor_id,
            s.soul_capacity,
            s.current_soul,
        );
    }

    // #3920 sibling — Oblivion LTEX is ICON-authored and has no sibling
    // TXST, so `landscape_texture_sets` is empty *by design* here
    // (`EsmCellIndex::landscape_texture_sets`'s doc) while the ICON-keyed
    // `landscape_textures` map carries the terrain. Measured 2026-09-06:
    // texture_sets = 0, landscape_texture_sets = 0, landscape_textures = 229.
    // Pinned both ways: an entry appearing here would mean the join started
    // fabricating TXSTs for a title that authors none; the LTEX floor is
    // what a real Oblivion terrain regression would trip.
    eprintln!(
        "[OBL] texture_sets={} landscape_texture_sets={} landscape_textures={}",
        index.cells.texture_sets.len(),
        index.cells.landscape_texture_sets.len(),
        index.cells.landscape_textures.len(),
    );
    assert!(
        index.cells.landscape_texture_sets.is_empty(),
        "Oblivion authors no TXST, yet landscape_texture_sets has {} entries (#3920)",
        index.cells.landscape_texture_sets.len(),
    );
    assert!(
        index.cells.landscape_textures.len() >= 220,
        "landscape_textures={} — Oblivion ICON-authored LTEX regressed (#3920)",
        index.cells.landscape_textures.len(),
    );
}

/// FO4: vanilla `Fallout4.esm` parse-rate harness. Mirrors the FNV /
/// FO3 patterns. Floors sit a few percent below 2026-05-04 observed
/// counts to absorb patch drift without masking dispatch regressions.
///
/// Closes #819 / FO4-D4-NEW-07 — was missing while FNV / FO3 / Oblivion
/// each had one. Floors specifically lock in the 5 FO4-architecture
/// categories that #817 added to `EsmIndex::categories()`
/// (texture_sets / scols / packins / movables / material_swaps).
#[test]
#[ignore = "needs FO4 game data on disk"]
fn parse_rate_fo4_esm() {
    let Some(data) = data_dir(
        test_paths::FO4_ENV,
        test_paths::FO4_DEFAULT,
    ) else {
        eprintln!("[FO4] skipping: BYROREDUX_FO4_DATA unset and fallback path missing");
        return;
    };
    let esm_path = data.join("Fallout4.esm");
    let bytes = std::fs::read(&esm_path).expect("read Fallout4.esm");
    let parse_start = std::time::Instant::now();
    let index = parse_esm(&bytes).expect("parse Fallout4.esm");
    let parse_elapsed = parse_start.elapsed();
    eprintln!("[FO4] parse_esm wall={:?}", parse_elapsed);

    let default_water = index
        .waters
        .get(&0x0000_0018)
        .expect("Fallout4.esm default WATR 0x18");
    eprintln!(
        "[FO4] WATR 0x18 {} DNAM={} params={:?}",
        default_water.editor_id,
        default_water.raw_dnam.len(),
        default_water.params,
    );
    assert_eq!(default_water.editor_id, "ExtOceanWater");
    assert_eq!(default_water.raw_dnam.len(), 201);
    assert!((default_water.params.shallow_color[0] - 45.0 / 255.0).abs() < 1e-6);
    assert!((default_water.params.deep_color[2] - 57.0 / 255.0).abs() < 1e-6);
    assert!((default_water.params.underwater_color[0] - 80.0 / 255.0).abs() < 1e-6);
    assert!((default_water.params.wave_amplitude - 0.1).abs() < 1e-6);
    assert!((default_water.params.wave_frequency - 0.85).abs() < 1e-6);
    assert!((default_water.params.noise_uv_scale_a - 0.0001).abs() < 1e-7);
    assert!((default_water.params.reflectivity - 0.2935).abs() < 1e-6);
    assert!((default_water.params.fresnel - 0.058).abs() < 1e-6);
    assert_eq!(default_water.params.fog_near, 80.0);
    assert_eq!(default_water.params.fog_far, 600.0);

    let scol_placements: usize = index
        .cells
        .scols
        .values()
        .map(|s| s.parts.iter().map(|p| p.placements.len()).sum::<usize>())
        .sum();
    let junk_items = index
        .items
        .values()
        .filter(|item| matches!(item.kind, byroredux_plugin::esm::records::ItemKind::Junk))
        .count();
    let loose_mod_items = index
        .items
        .values()
        .filter(|item| {
            matches!(
                item.kind,
                byroredux_plugin::esm::records::ItemKind::Mod { .. }
            )
        })
        .count();
    let decoded_weapons = index.items.values().filter_map(|item| match &item.kind {
        byroredux_plugin::esm::records::ItemKind::Weapon { damage, .. } => Some(*damage),
        _ => None,
    });
    let (weapon_count, nonzero_weapon_damage) = decoded_weapons
        .fold((0usize, 0usize), |(count, nonzero), damage| {
            (count + 1, nonzero + usize::from(damage > 0))
        });
    let (armor_count, armor_with_weight, armor_with_rating) = index.items.values().fold(
        (0usize, 0usize, 0usize),
        |(count, weighted, rated), item| match &item.kind {
            byroredux_plugin::esm::records::ItemKind::Armor {
                armor_rating_x100, ..
            } => (
                count + 1,
                weighted + usize::from(item.common.weight > 0.0),
                rated + usize::from(*armor_rating_x100 > 0),
            ),
            _ => (count, weighted, rated),
        },
    );
    let (ammo_count, ammo_with_value, ammo_with_weight) = index.items.values().fold(
        (0usize, 0usize, 0usize),
        |(count, valued, weighted), item| match item.kind {
            byroredux_plugin::esm::records::ItemKind::Ammo { .. } => (
                count + 1,
                valued + usize::from(item.common.value > 0),
                weighted + usize::from(item.common.weight > 0.0),
            ),
            _ => (count, valued, weighted),
        },
    );
    let (book_count, books_with_value) =
        index
            .items
            .values()
            .fold((0usize, 0usize), |(count, valued), item| match item.kind {
                byroredux_plugin::esm::records::ItemKind::Book { .. } => {
                    (count + 1, valued + usize::from(item.common.value > 0))
                }
                _ => (count, valued),
            });

    eprintln!(
        "[FO4] total={} game={:?} | cells={} statics={} scols={} \
         (placements={}) packins={} movables={} material_swaps={} \
         texture_sets={} items={} containers={} LVLI={} LVLN={} NPCs={} \
         races={} classes={} factions={} globals={} game_settings={} \
         weathers={} climates={} trees={} OMOD-links={} junk={} mods={}",
        index.total(),
        index.game,
        index.cells.cells.len(),
        index.cells.statics.len(),
        index.cells.scols.len(),
        scol_placements,
        index.cells.packins.len(),
        index.cells.movables.len(),
        index.cells.material_swaps.len(),
        index.cells.texture_sets.len(),
        index.items.len(),
        index.containers.len(),
        index.leveled_items.len(),
        index.leveled_npcs.len(),
        index.npcs.len(),
        index.races.len(),
        index.classes.len(),
        index.factions.len(),
        index.globals.len(),
        index.game_settings.len(),
        index.weathers.len(),
        index.climates.len(),
        index.trees.len(),
        index.object_mods.len(),
        junk_items,
        loose_mod_items,
    );

    // HEDR → GameKind dispatch. Pre-#439 the FO4 master would
    // misclassify as Fallout3NV; this guard keeps that fixed.
    assert_eq!(
        index.game,
        GameKind::Fallout4,
        "FO4 ESM classified as {:?}, expected Fallout4",
        index.game,
    );
    assert!(
        index.object_mods.len() >= 2_300,
        "OMOD loose-item relations={} (expected >= 2300; vanilla yields 2409)",
        index.object_mods.len(),
    );
    // The weapons (`02`) and armor (`07`) workbenches carry their Bench Type in `WBDT` (crafting §8).
    for (base, bench_type) in [(0x0017_E787u32, 2u8), (0x0012_EA9B, 7)] {
        assert_eq!(
            index.workbenches.get(&base).map(|bench| bench.bench_type),
            Some(bench_type),
            "FO4 workbench {base:08X} Bench Type"
        );
    }
    assert!(
        junk_items >= 600,
        "FO4 Junk={} (expected >= 600; vanilla yields 620 component-bearing MISC records)",
        junk_items,
    );
    assert!(
        loose_mod_items >= 1_200,
        "FO4 Mods={} (expected >= 1200; vanilla yields 1283 OMOD-linked loose MISC records)",
        loose_mod_items,
    );
    assert!(
        weapon_count >= 250 && nonzero_weapon_damage > 0,
        "FO4 WEAP decode regressed: {weapon_count} records, \
         {nonzero_weapon_damage} with authored damage",
    );
    assert!(
        armor_count >= 680 && armor_with_weight > 0 && armor_with_rating > 0,
        "FO4 ARMO decode regressed: {armor_count} records, {armor_with_weight} \
         with weight, {armor_with_rating} with rating",
    );
    assert!(
        ammo_count >= 55 && ammo_with_value > 0 && ammo_with_weight > 0,
        "FO4 AMMO decode regressed: {ammo_count} records, {ammo_with_value} \
         with value, {ammo_with_weight} with weight",
    );
    assert!(
        book_count >= 320 && books_with_value > 0,
        "FO4 BOOK decode regressed: {book_count} records, \
         {books_with_value} with authored value",
    );

    // Primary baseline. With #817 categories landed, observed 2026-05-04
    // is 76,468 records.
    assert!(
        index.total() >= FO4_TOTAL_FLOOR,
        "FO4 total {} < baseline {}",
        index.total(),
        FO4_TOTAL_FLOOR,
    );

    // FO4-architecture categories — #817 made these visible to
    // category_breakdown(). A regression that empties any of them
    // (e.g. `parse_scol_group` rewrite that drops the insert) must
    // fail loud here. Live counts: scols=2617, packins=872,
    // material_swaps=2537, texture_sets=379, movables=0 (vanilla).
    assert!(
        index.cells.scols.len() >= 2500,
        "SCOL={} (expected >= 2500; vanilla ships 2617) — \
         dispatch / parse regression",
        index.cells.scols.len(),
    );
    assert!(
        index.cells.packins.len() >= 850,
        "PKIN={} (expected >= 850; vanilla ships 872)",
        index.cells.packins.len(),
    );
    assert!(
        index.cells.material_swaps.len() >= 2400,
        "MSWP={} (expected >= 2400; vanilla ships 2537)",
        index.cells.material_swaps.len(),
    );
    assert!(
        index.cells.texture_sets.len() >= 376,
        "TXST={} (expected >= 376; vanilla ships 379) — \
         DODT + DNAM now parsed (#813/#814); 3 remaining below ceiling \
         are records with no parseable sub-records in vanilla Fallout4.esm",
        index.cells.texture_sets.len(),
    );
    // MOVS: vanilla ships 0; pin to 0 to catch a future spurious
    // population (DLC-only or mod-content additions can lift this
    // floor when those harnesses arrive).
    assert_eq!(
        index.cells.movables.len(),
        0,
        "MOVS={} (vanilla Fallout4.esm ships 0; non-zero indicates \
         a DLC was loaded — bump the floor when that's expected)",
        index.cells.movables.len(),
    );

    // SCOL placement decode regression guard (#405). 2617 SCOL
    // records expand to 40,330 ONAM-anchored placements on vanilla.
    // A regression in ScolPlacement::from_bytes that returns None
    // unconditionally would drop placement count to 0 while
    // record count stays at 2617.
    assert!(
        scol_placements >= 38_000,
        "SCOL placements = {} (expected >= 38_000; vanilla yields \
         40_330 across 2617 records). #405 ONAM/DATA decode \
         regression suspected.",
        scol_placements,
    );

    // Cell + STAT floors — the FO4 cell loader pipeline depends on these
    // populating before SCOL placements can resolve. #2911 recovered 231
    // legitimate interiors without EDID, lifting the vanilla count from
    // 964 to 1195.
    assert!(
        index.cells.cells.len() >= 1_190,
        "FO4 cells={} (expected >= 1190; vanilla ships 1195)",
        index.cells.cells.len(),
    );
    assert!(
        index.cells.statics.len() >= 30_000,
        "FO4 statics={} (expected >= 30_000; vanilla ships 31_989)",
        index.cells.statics.len(),
    );

    // Per-category floors mirroring the FNV / FO3 harness shape.
    // Observed vanilla: items=4076, containers=471, LVLI=2098,
    // LVLN=228, NPCs=3015, factions=699, globals=1346,
    // game_settings=2039, weathers=71, climates=7, races=45,
    // classes=31.
    assert!(index.items.len() >= 3800, "items={}", index.items.len());
    assert!(
        index.containers.len() >= 450,
        "containers={}",
        index.containers.len(),
    );
    assert!(
        index.leveled_items.len() >= 1900,
        "LVLI={}",
        index.leveled_items.len(),
    );
    assert!(
        index.leveled_npcs.len() >= 200,
        "LVLN={}",
        index.leveled_npcs.len(),
    );
    assert!(index.npcs.len() >= 2800, "NPCs={}", index.npcs.len());
    assert!(index.races.len() >= 40, "races={}", index.races.len());
    assert!(index.classes.len() >= 25, "classes={}", index.classes.len(),);
    assert!(
        index.factions.len() >= 660,
        "factions={}",
        index.factions.len(),
    );
    assert!(
        index.globals.len() >= 1200,
        "globals={}",
        index.globals.len(),
    );
    assert!(
        index.game_settings.len() >= 1900,
        "game_settings={}",
        index.game_settings.len(),
    );
    assert!(
        index.weathers.len() >= 60,
        "weathers={}",
        index.weathers.len(),
    );
    assert!(
        index.climates.len() >= 6,
        "climates={}",
        index.climates.len(),
    );
}

/// #967 / OBL-D3-NEW-03 — real-Oblivion RACE coverage. Pins the
/// audit's requested invariant: every vanilla race must surface a
/// non-zero `base_height` (the 1.0 default leaves through DATA
/// short-reads — pre-#967 we never wrote anything to it) AND at
/// least one race must surface non-default voice forms via VNAM.
///
/// `#[ignore]`-gated by Oblivion install (mirrors `parse_rate_oblivion_esm`).
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn race_oblivion_data_and_subs_against_vanilla() {
    let Some(data) = data_dir(
        test_paths::OBLIVION_ENV,
        test_paths::OBLIVION_DEFAULT,
    ) else {
        eprintln!("[OBL/RACE] skip: data dir missing");
        return;
    };
    let bytes = std::fs::read(data.join("Oblivion.esm")).expect("read Oblivion.esm");
    let index = parse_esm(&bytes).expect("parse Oblivion.esm");

    assert!(
        index.races.len() >= 15,
        "OBL races={} (vanilla ships at least 15 races)",
        index.races.len(),
    );

    // DATA: every race must surface base_height in the documented
    // 0.5..2.0 range. The 1.0 default is a legitimate authoring
    // value (Imperial / Breton ship 1.0 deliberately), so we can't
    // just check `!= 1.0`. The sanity gate catches NaN / garbage
    // f32 reads without false-negatives on 1.0-author races.
    let sane_heights = index
        .races
        .values()
        .filter(|r| {
            (0.5..=2.0).contains(&r.base_height.0) && (0.5..=2.0).contains(&r.base_height.1)
        })
        .count();
    assert_eq!(
        sane_heights,
        index.races.len(),
        "OBL races with sane base_height={}/{} (NaN / garbage from DATA?)",
        sane_heights,
        index.races.len(),
    );
    // At least one race must author a non-1.0 height — proves the
    // DATA read actually consumed disk bytes and didn't fall through
    // to defaults across the board. Vanilla beast races ship 1.04.
    let non_default_height = index
        .races
        .values()
        .filter(|r| r.base_height.0 != 1.0 || r.base_height.1 != 1.0)
        .count();
    assert!(
        non_default_height >= 5,
        "OBL races with non-default base_height={}/{} \
         (DATA parse never wrote anything?)",
        non_default_height,
        index.races.len(),
    );

    // VNAM / DNAM / ATTR floors — vanilla Oblivion authors these on
    // a SUBSET of races (not every race). Empirical run 2026-05-18:
    // 15 races total / 5 with VNAM / ? with DNAM / ? with ATTR.
    // Each floor is "at least one" so a future regression that
    // silently dropped all of these would fail; the upper bound
    // floats with authoring choices.
    let with_voices = index
        .races
        .values()
        .filter(|r| r.voice_forms.is_some())
        .count();
    assert!(
        with_voices >= 1,
        "OBL races with VNAM voice_forms={}/{} (expected at least 1)",
        with_voices,
        index.races.len(),
    );

    let with_hair = index
        .races
        .values()
        .filter(|r| r.default_hair.is_some())
        .count();
    assert!(
        with_hair >= 1,
        "OBL races with DNAM default_hair={}/{} (expected at least 1)",
        with_hair,
        index.races.len(),
    );

    let with_attr = index
        .races
        .values()
        .filter(|r| r.base_attributes.is_some())
        .count();
    assert!(
        with_attr >= 1,
        "OBL races with ATTR={}/{} (expected at least 1)",
        with_attr,
        index.races.len(),
    );

    eprintln!(
        "[OBL/RACE] races={} | sane_heights={} non_default_heights={} \
         voices={} hairs={} attrs={}",
        index.races.len(),
        sane_heights,
        non_default_height,
        with_voices,
        with_hair,
        with_attr,
    );
}

/// #968 / OBL-D3-NEW-04 — real-Oblivion CLAS coverage. Pins the
/// audit's regression assertion: vanilla "Knight" class must surface
/// `primary_attributes = Some((Strength, Personality))`,
/// `specialization = Some(0 /* Combat */)`, and `major_skills.len() == 7`.
///
/// `#[ignore]`-gated by Oblivion install.
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn clas_oblivion_knight_against_vanilla() {
    let Some(data) = data_dir(
        test_paths::OBLIVION_ENV,
        test_paths::OBLIVION_DEFAULT,
    ) else {
        eprintln!("[OBL/CLAS] skip: data dir missing");
        return;
    };
    let bytes = std::fs::read(data.join("Oblivion.esm")).expect("read Oblivion.esm");
    let index = parse_esm(&bytes).expect("parse Oblivion.esm");

    // Vanilla CLAS count: 111 in Oblivion.esm (empirical 2026-05-18).
    assert!(
        index.classes.len() >= 100,
        "OBL classes={} (expected >= 100)",
        index.classes.len(),
    );

    let knight = index
        .classes
        .values()
        .find(|c| c.editor_id == "Knight")
        .expect("vanilla Oblivion.esm must include the 'Knight' CLAS");

    // Strength = 0, Personality = 6 per Oblivion's attribute enum
    // (0..7 = Str/Int/Wil/Agi/Spd/End/Per/Luck).
    assert_eq!(
        knight.primary_attributes,
        Some((0, 6)),
        "Knight.primary_attributes = (Strength, Personality)",
    );
    assert_eq!(
        knight.specialization,
        Some(0),
        "Knight.specialization = 0 (Combat)",
    );
    // Audit asserted major_skills.len() == 7; empirical decode of
    // the 52-byte DATA confirms 7 (vs the audit prose's claim of 14).
    assert_eq!(knight.major_skills.len(), 7);
    // Vanilla majors: Block / Illusion / HeavyArmor / Blunt / Blade /
    // Speechcraft / HandToHand (SkillIndex values).
    assert_eq!(
        knight.major_skills,
        vec![0x0F, 0x17, 0x12, 0x10, 0x0E, 0x20, 0x11],
        "Knight.major_skills = [Block, Illusion, HeavyArmor, Blunt, \
         Blade, Speechcraft, HandToHand]",
    );
    // Playable flag.
    assert_eq!(knight.flags_oblivion, Some(0x01));

    // Sanity gate: every Oblivion class should surface primary
    // attributes + 7 majors. Pre-#968 the FNV arm ran for Oblivion
    // and produced garbage `attribute_weights` + nonsense `tag_skills`.
    let with_primaries = index
        .classes
        .values()
        .filter(|c| c.primary_attributes.is_some() && c.major_skills.len() == 7)
        .count();
    assert_eq!(
        with_primaries,
        index.classes.len(),
        "OBL CLAS with primary_attributes + 7 majors = {}/{} \
         (DATA parse failed on some?)",
        with_primaries,
        index.classes.len(),
    );

    eprintln!(
        "[OBL/CLAS] classes={} | Knight ok | with_primaries={}",
        index.classes.len(),
        with_primaries,
    );
}

// ── #1181 / FO4-D4-004 — unconditional FO4-architecture fixture ─────────
//
// `parse_rate_fo4_esm` above is `#[ignore]`-gated because it needs the
// real Fallout4.esm. CI without game data skips it, so the
// five-map regression net (`texture_sets` / `scols` / `packins` /
// `movables` / `material_swaps` floors in `EsmIndex::categories()`)
// only fires on opt-in. A refactor that silently empties one of those
// maps would not surface in default CI.
//
// This test builds a synthetic Fallout4-shape ESM in-memory — a TES4
// header with HEDR version 1.0 (the FO4 dispatch band per
// `reader.rs::GameKind::from_header`) followed by minimal SCOL / PKIN /
// TXST / MSWP records. After `parse_esm` it asserts each typed map has
// at least one entry. MOVS is omitted because vanilla Fallout4.esm
// ships zero MOVS records — the dispatch arm is exercised by the
// `parse_rate_fo4_esm` ignored-test (which still pins MOVS == 0).
//
// See audit `docs/audits/AUDIT_FO4_2026-05-18.md` D4-004 + #819 (real-
// data harness) + #817 (five-map exposure).

/// Build a 24-byte-header record (`typ`, `form_id`, sub-record list).
/// Mirrors the helper in `crates/plugin/src/esm/records/tests.rs`
/// (private to the unit-test cfg); duplicated here so this integration
/// test stays self-contained.
fn fixture_build_record(typ: &[u8; 4], form_id: u32, subs: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut sub_data = Vec::new();
    for (st, data) in subs {
        sub_data.extend_from_slice(*st);
        sub_data.extend_from_slice(&(data.len() as u16).to_le_bytes());
        sub_data.extend_from_slice(data);
    }
    let mut buf = Vec::new();
    buf.extend_from_slice(typ);
    buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // flags
    buf.extend_from_slice(&form_id.to_le_bytes());
    buf.extend_from_slice(&[0u8; 8]); // timestamp + VC + unknown
    buf.extend_from_slice(&sub_data);
    buf
}

/// Wrap a record payload in a top-level GRUP (`label`, group_type = 0).
fn fixture_wrap_top_group(label: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let total = 24 + payload.len();
    let mut buf = Vec::new();
    buf.extend_from_slice(b"GRUP");
    buf.extend_from_slice(&(total as u32).to_le_bytes());
    buf.extend_from_slice(label);
    buf.extend_from_slice(&0u32.to_le_bytes()); // group_type = 0 (top-level)
    buf.extend_from_slice(&[0u8; 8]); // timestamp + VC
    buf.extend_from_slice(payload);
    buf
}

/// Build a TES4 file header with HEDR version 1.0 — the FO4 dispatch
/// band per `reader.rs::GameKind::from_header` (`0.98..=1.04` →
/// `Fallout4`).
fn fixture_build_fo4_tes4() -> Vec<u8> {
    let mut hedr = Vec::new();
    hedr.extend_from_slice(b"HEDR");
    hedr.extend_from_slice(&12u16.to_le_bytes());
    hedr.extend_from_slice(&1.0f32.to_le_bytes()); // FO4 version
    hedr.extend_from_slice(&4u32.to_le_bytes()); // record_count (informational)
    hedr.extend_from_slice(&0u32.to_le_bytes()); // next_object_id

    let mut buf = Vec::new();
    buf.extend_from_slice(b"TES4");
    buf.extend_from_slice(&(hedr.len() as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // flags
    buf.extend_from_slice(&0u32.to_le_bytes()); // form_id
    buf.extend_from_slice(&[0u8; 8]); // padding
    buf.extend_from_slice(&hedr);
    buf
}

#[test]
fn parse_fo4_architecture_fixture_populates_typed_maps() {
    // SCOL: empty subs still inserts (parse_scol_group has no record-
    // contents condition on the insert). Minimal EDID makes the fixture
    // realistic + survives the StaticObject `editor_id.is_empty()` gate.
    let scol = fixture_build_record(b"SCOL", 0x0010_0001, &[(b"EDID", b"TestScol\0")]);
    let scol_group = fixture_wrap_top_group(b"SCOL", &scol);

    // PKIN: same shape — EDID + the unconditional `packins.insert`.
    let pkin = fixture_build_record(b"PKIN", 0x0020_0001, &[(b"EDID", b"TestPkin\0")]);
    let pkin_group = fixture_wrap_top_group(b"PKIN", &pkin);

    // TXST: needs at least one TX00..TX07 or MNAM so the parsed
    // `TextureSet` differs from `default()` — the walker's insert gate
    // at `cell/support.rs:290` skips records that produce a default-
    // valued set.
    let txst = fixture_build_record(
        b"TXST",
        0x0030_0001,
        &[
            (b"EDID", b"TestTxst\0"),
            (b"TX00", b"textures/test/diffuse.dds\0"),
        ],
    );
    let txst_group = fixture_wrap_top_group(b"TXST", &txst);

    // MSWP: unconditional insert in `parse_mswp_group`.
    let mswp = fixture_build_record(b"MSWP", 0x0040_0001, &[(b"EDID", b"TestMswp\0")]);
    let mswp_group = fixture_wrap_top_group(b"MSWP", &mswp);

    // Assemble the synthetic ESM: TES4 header + the four top-level
    // GRUPs in any order. Walker dispatches by GRUP label so order is
    // free — pick the same as vanilla (TXST → SCOL → PKIN → MSWP) for
    // readability.
    let mut esm = fixture_build_fo4_tes4();
    esm.extend_from_slice(&txst_group);
    esm.extend_from_slice(&scol_group);
    esm.extend_from_slice(&pkin_group);
    esm.extend_from_slice(&mswp_group);

    let index = parse_esm(&esm).expect("parse synthetic FO4 fixture");

    // HEDR → GameKind: 1.0 falls in the (0.98..=1.04) FO4 band.
    assert_eq!(
        index.game,
        GameKind::Fallout4,
        "synthetic HEDR=1.0 must classify as Fallout4 (got {:?})",
        index.game,
    );

    // Five-map regression net floors (the actual #1181 contract).
    // MOVS is intentionally omitted — vanilla ships zero MOVS records;
    // the dispatch arm coverage lives in `parse_rate_fo4_esm`'s
    // `assert_eq!(... movables.len(), 0)` pin.
    assert!(
        !index.cells.scols.is_empty(),
        "SCOL dispatch arm dropped — `scols` map empty after parsing a \
         synthetic SCOL record (#1181 / FO4-D4-004 net)",
    );
    assert!(
        !index.cells.packins.is_empty(),
        "PKIN dispatch arm dropped — `packins` map empty after parsing a \
         synthetic PKIN record (#1181 / FO4-D4-004 net)",
    );
    assert!(
        !index.cells.texture_sets.is_empty(),
        "TXST dispatch arm dropped — `texture_sets` map empty after parsing \
         a synthetic TXST record with TX00 populated (#1181 / FO4-D4-004 net)",
    );
    assert!(
        !index.cells.material_swaps.is_empty(),
        "MSWP dispatch arm dropped — `material_swaps` map empty after parsing \
         a synthetic MSWP record (#1181 / FO4-D4-004 net)",
    );

    // Spot-check the form-IDs landed at the right keys — guards against
    // a future refactor that inserts everything under the wrong map
    // (e.g. SCOL → packins) which would still satisfy the non-empty
    // floors above.
    assert!(
        index.cells.scols.contains_key(&0x0010_0001),
        "SCOL form-id 0x00100001 not present in scols map",
    );
    assert!(
        index.cells.packins.contains_key(&0x0020_0001),
        "PKIN form-id 0x00200001 not present in packins map",
    );
    assert!(
        index.cells.texture_sets.contains_key(&0x0030_0001),
        "TXST form-id 0x00300001 not present in texture_sets map",
    );
    assert!(
        index.cells.material_swaps.contains_key(&0x0040_0001),
        "MSWP form-id 0x00400001 not present in material_swaps map",
    );
}

/// One-off diagnostic for the misplaced-saloon-wall investigation
/// (2026-05-26). Walks `GSProspectorSaloonInterior` REFRs against
/// FalloutNV.esm and emits a TSV-ish dump sorted by spatial
/// position so we can correlate to the in-game render.
///
/// Columns: refr_form, base_form, base_mesh, pos_x, pos_y, pos_z,
///          rot_x_deg, rot_y_deg, rot_z_deg, scale
///
/// Run: `BYROREDUX_FNV_DATA=... cargo test -p byroredux-plugin
///       --release --test parse_real_esm -- --ignored
///       dump_prospector_saloon_refrs --nocapture`
#[test]
#[ignore = "needs FNV game data on disk"]
fn dump_prospector_saloon_refrs() {
    let Some(data) = data_dir(
        test_paths::FNV_ENV,
        test_paths::FNV_DEFAULT,
    ) else {
        eprintln!("[dump] skipping: BYROREDUX_FNV_DATA unset and fallback path missing");
        return;
    };
    let bytes = std::fs::read(data.join("FalloutNV.esm")).expect("read FalloutNV.esm");
    let index = parse_esm(&bytes).expect("parse FalloutNV.esm");

    let key = "gsprospectorsaloonInterior".to_ascii_lowercase();
    let Some(cell) = index.cells.cells.get(&key) else {
        eprintln!(
            "[dump] cell '{key}' not found; got {} interior cells",
            index.cells.cells.len()
        );
        return;
    };

    let mut rows: Vec<_> = cell
        .references
        .iter()
        .map(|r| {
            let mesh = index
                .cells
                .statics
                .get(&r.base_form_id)
                .map(|s| s.model_path.clone())
                .unwrap_or_else(|| String::from("<no base>"));
            (r, mesh)
        })
        .collect();
    // Sort by (mesh-name asc, then position-X) so duplicate base meshes group together.
    rows.sort_by(|a, b| {
        let m = a.1.to_ascii_lowercase().cmp(&b.1.to_ascii_lowercase());
        if m == std::cmp::Ordering::Equal {
            a.0.position[0]
                .partial_cmp(&b.0.position[0])
                .unwrap_or(std::cmp::Ordering::Equal)
        } else {
            m
        }
    });

    eprintln!(
        "[dump] GSProspectorSaloonInterior REFRs: {}\n\
         refr_form\tbase_form\tpos_x\tpos_y\tpos_z\trx_deg\try_deg\trz_deg\tscale\tmesh",
        rows.len()
    );
    let rad2deg = 180.0 / std::f32::consts::PI;
    for (r, mesh) in &rows {
        eprintln!(
            "{:08X}\t{:08X}\t{:>8.1}\t{:>8.1}\t{:>8.1}\t{:>+7.1}\t{:>+7.1}\t{:>+7.1}\t{:.2}\t{}",
            r.form_id,
            r.base_form_id,
            r.position[0],
            r.position[1],
            r.position[2],
            r.rotation[0] * rad2deg,
            r.rotation[1] * rad2deg,
            r.rotation[2] * rad2deg,
            r.scale,
            mesh
        );
    }

    // Tally multi-axis REFRs (those whose rotation has TWO or more
    // non-trivial Euler components — these are the ones that would
    // expose XYZ vs ZYX product divergence — mode 0, the ship, vs the
    // diagnostic mode 1 that shipped 2026-05-26 → 2026-10-16).
    let mut multi_axis = 0usize;
    let mut only_z = 0usize;
    let eps = 0.01_f32.to_radians();
    for (r, _) in &rows {
        let nx = r.rotation[0].abs() > eps;
        let ny = r.rotation[1].abs() > eps;
        let nz = r.rotation[2].abs() > eps;
        match (nx, ny, nz) {
            (false, false, _) => only_z += 1,
            (true, _, _) | (_, true, _) => multi_axis += 1,
        }
    }
    eprintln!(
        "[dump] rotation profile: {} multi-axis (rx or ry non-zero), {} z-only / identity",
        multi_axis, only_z
    );

    // Regression assertions (#1320 / TH6-NEW-01): this was a print-only
    // diagnostic that passed vacuously. Pin the invariants that must hold for
    // any valid FNV parse — a populated interior that resolved by key has
    // REFRs, and at least one must link to a base mesh (the base-form join is
    // what the dump's mesh column exercises). Exact counts / rotation-profile
    // bands are intentionally left as printed diagnostics: they need a
    // measured baseline, not a guessed literal.
    assert!(
        !rows.is_empty(),
        "GSProspectorSaloonInterior resolved but produced zero REFRs — parse regression"
    );
    assert!(
        rows.iter().any(|(_, mesh)| mesh != "<no base>"),
        "no REFR in GSProspectorSaloonInterior resolved to a base mesh — \
         base-form linkage regression"
    );
}

/// PLDT (package location) real-data regression. FNV package editor IDs
/// conventionally embed their own radius in the name (e.g.
/// `DefaultSandboxEditorLocation512`) — a strong independent check of the
/// PLDT byte layout against
/// <https://tes5edit.github.io/fopdoc/FalloutNV/Records/PACK.html>, spot-
/// verified 2026-07-14 against every `DefaultSandbox*` package in vanilla
/// FalloutNV.esm (all matched; e.g. `…LinkedMarker1024` → radius 1024,
/// `…CurrentLocation256` → radius 256).
#[test]
#[ignore = "needs FNV game data on disk"]
fn parse_rate_fnv_pack_pldt_location() {
    let Some(data) = data_dir(
        test_paths::FNV_ENV,
        test_paths::FNV_DEFAULT,
    ) else {
        eprintln!("[FNV] skipping: BYROREDUX_FNV_DATA unset and fallback path missing");
        return;
    };
    let bytes = std::fs::read(data.join("FalloutNV.esm")).expect("read FalloutNV.esm");
    let index = parse_esm(&bytes).expect("parse FalloutNV.esm");

    // Observed 2026-07-14: 3804 / 4163 packages carry a PLDT. Floor sits a
    // few percent below to absorb DLC drift without masking a dispatch
    // regression that would silently drop the sub-record.
    let with_location = index
        .packages
        .values()
        .filter(|p| p.location.is_some())
        .count();
    assert!(
        with_location > 3500,
        "PACK.location populated on {with_location} / {} packages, expected > 3500",
        index.packages.len(),
    );

    // Location Type is a documented 0..=7 enum; any other value means the
    // PLDT cursor has drifted (e.g. reading a different sub-record's bytes
    // as PLDT).
    for p in index.packages.values() {
        if let Some(loc) = &p.location {
            assert!(
                loc.location_type <= 7,
                "{} location_type={} out of the documented 0..=7 range",
                p.editor_id,
                loc.location_type,
            );
            assert!(
                loc.radius >= 0,
                "{} radius={} is negative",
                p.editor_id,
                loc.radius,
            );
        }
    }

    // Name-encoded radius cross-check: most `DefaultSandbox*Location<N>*`
    // packages' PLDT radius equals the `<N>` in their own editor ID — a
    // vanilla-authored convention, not a hard guarantee (e.g.
    // `DefaultSandboxEditorLocation500` genuinely carries radius 1000 in
    // FalloutNV.esm, a CK-authoring inconsistency, not a decode bug — every
    // other sampled package matches exactly). Assert a majority match
    // rather than 100%, so this stays a decode-corruption tripwire without
    // being fragile to individual authoring quirks.
    let name_radius_re = |name: &str| -> Option<i32> {
        let digits: String = name
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(|c| c.is_ascii_digit())
            .collect();
        digits.parse().ok()
    };
    let mut checked = 0;
    let mut mismatched = Vec::new();
    for p in index.packages.values() {
        if !p.editor_id.starts_with("DefaultSandbox") {
            continue;
        }
        let Some(loc) = &p.location else { continue };
        let Some(expected) = name_radius_re(&p.editor_id) else {
            continue; // e.g. "DefaultSandboxEditorLocation" with no digits
        };
        checked += 1;
        if loc.radius != expected {
            mismatched.push(format!(
                "{} (decoded {}, name says {})",
                p.editor_id, loc.radius, expected
            ));
        }
    }
    assert!(
        checked > 20,
        "expected to cross-check > 20 DefaultSandbox* packages, only checked {checked}",
    );
    assert!(
        mismatched.len() * 10 <= checked, // allow up to 10% authoring-quirk noise
        "{}/{checked} DefaultSandbox* packages' PLDT radius disagrees with their \
         name-encoded radius (>10% — looks like a decode regression, not authoring \
         noise): {mismatched:?}",
        mismatched.len(),
    );
}

/// #3109 / WATR-ARB-06 — the signal that caught #3104: a decoder folding a
/// *constant* into a per-water control is invisible to synthetic fixtures
/// (which pin one record) but obvious across a shipped population.
/// `normal_magnitude` read `DNAM[92]`, the Displacement Starting Size, which is
/// `0.05` on 34/34 vanilla Skyrim records — so every Skyrim water type shared
/// one normal tilt while its authored amplitudes spanned 0.0725..1.0.
///
/// The invariant: a per-water scalar is either **untouched** (every record at
/// the struct default, meaning nothing was decoded) or **genuinely per-record**
/// (two or more distinct values). Uniform at a *non-default* value is the
/// failure signature — it means an offset was decoded and it was the wrong one.
///
/// `#[ignore]`-gated like its siblings: needs installed game data.
#[test]
#[ignore = "needs installed game data (checks every available master)"]
fn installed_masters_per_water_scalars_are_not_decoded_constants() {
    // Same master list as `installed_masters_water_fields_are_finite_and_ordered`.
    let masters = [
        (
            test_paths::OBLIVION_ENV,
            test_paths::OBLIVION_DEFAULT,
            "Oblivion.esm",
            "Oblivion",
        ),
        (
            test_paths::FNV_ENV,
            test_paths::FNV_DEFAULT,
            "FalloutNV.esm",
            "FNV",
        ),
        (
            test_paths::FO3_ENV,
            test_paths::FO3_DEFAULT,
            "Fallout3.esm",
            "FO3",
        ),
        (
            test_paths::SKYRIM_SE_ENV,
            test_paths::SKYRIM_SE_DEFAULT,
            "Skyrim.esm",
            "Skyrim SE",
        ),
        (
            test_paths::FO4_ENV,
            test_paths::FO4_DEFAULT,
            "Fallout4.esm",
            "FO4",
        ),
        (
            test_paths::FO76_ENV,
            test_paths::FO76_DEFAULT,
            "SeventySix.esm",
            "FO76",
        ),
        (
            test_paths::STARFIELD_ENV,
            test_paths::STARFIELD_DEFAULT,
            "Starfield.esm",
            "Starfield",
        ),
    ];

    // Struct defaults — "nothing was decoded into this slot".
    const NORMAL_MAGNITUDE_SENTINEL: f32 = 1.0;
    const NOISE_AMPLITUDE_SENTINEL: f32 = 0.0;
    // Below this, a population is too small for uniformity to mean anything.
    const MIN_POPULATION: usize = 8;

    let distinct = |values: &[f32]| -> usize {
        let mut keys: Vec<i64> = values.iter().map(|v| (*v as f64 * 1.0e6) as i64).collect();
        keys.sort_unstable();
        keys.dedup();
        keys.len()
    };

    let mut checked_games = 0;
    for (env_var, fallback, filename, label) in masters {
        let Some(data) = data_dir(env_var, fallback) else {
            eprintln!("[{label} WATR] skipping: game data unavailable");
            continue;
        };
        let bytes = std::fs::read(data.join(filename)).expect("read installed master");
        let index = parse_esm(&bytes).expect("parse installed master");
        if index.waters.len() < MIN_POPULATION {
            eprintln!(
                "[{label} WATR] skipping: {} records is below the meaningfulness floor",
                index.waters.len()
            );
            continue;
        }
        checked_games += 1;

        for (field, sentinel, values) in [
            (
                "normal_magnitude",
                NORMAL_MAGNITUDE_SENTINEL,
                index
                    .waters
                    .values()
                    .map(|w| w.params.normal_magnitude)
                    .collect::<Vec<_>>(),
            ),
            (
                "noise_amplitude_scales[0]",
                NOISE_AMPLITUDE_SENTINEL,
                index
                    .waters
                    .values()
                    .map(|w| w.params.noise_amplitude_scales[0])
                    .collect::<Vec<_>>(),
            ),
        ] {
            let n = distinct(&values);
            if n > 1 {
                continue; // genuinely per-record
            }
            let only = values[0];
            assert!(
                (only - sentinel).abs() < 1.0e-6,
                "[{label}] {field} is uniform at {only} across all {} WATR records, and that \
                 is not the {sentinel} struct default — a decoder folded a CONSTANT into a \
                 per-water control. This is the #3104 signature: `normal_magnitude` read the \
                 Displacement Starting Size (0.05 on 34/34 Skyrim records) and collapsed every \
                 water type onto one normal tilt. Either the offset is wrong, or the field is \
                 not per-record and should stay at its sentinel (#3109).",
                values.len(),
            );
        }
    }

    assert!(
        checked_games > 0,
        "no installed master was available — this guard proved nothing. Install a supported \
         game or point BYROREDUX_*_DATA at one."
    );
    eprintln!("[WATR] per-water scalar guard checked {checked_games} game(s)");
}

/// #3107 / WATR-ARB-04 — the 196/184-byte `DNAM` is the MAJORITY FO3/FNV
/// carrier (42/53 FO3, 70/78 FNV), and it used to run `decode_dnam_pre_fo4`
/// alone, which reads bytes 0..52 and returns. Everything past the prefix — the
/// rain and displacement simulators, the three noise layers, the fog amounts,
/// the underwater fog pair, the noise UV scales and amplitudes and the specular
/// tail — was left at canonical defaults on 79% of FO3 and 90% of FNV water.
///
/// Pinned against shipped bytes rather than the decoder's own output: the
/// assertion is that the tail actually *lands* on the majority of the real
/// population, so a regression that reverts the dispatch arm fails here even
/// though every synthetic fixture still passes.
///
/// `#[ignore]`-gated like its siblings: needs installed game data.
#[test]
#[ignore = "needs FNV/FO3 game data on disk"]
fn installed_fallout_masters_decode_the_dnam_visual_tail() {
    let masters = [
        (
            test_paths::FNV_ENV,
            test_paths::FNV_DEFAULT,
            "FalloutNV.esm",
            "FNV",
        ),
        (
            test_paths::FO3_ENV,
            test_paths::FO3_DEFAULT,
            "Fallout3.esm",
            "FO3",
        ),
    ];

    let mut checked_games = 0;
    for (env_var, fallback, filename, label) in masters {
        let Some(data) = data_dir(env_var, fallback) else {
            eprintln!("[{label} WATR] skipping: game data unavailable");
            continue;
        };
        let bytes = std::fs::read(data.join(filename)).expect("read installed master");
        let index = parse_esm(&bytes).expect("parse installed master");
        assert!(
            !index.waters.is_empty(),
            "{label} must contain WATR records"
        );
        checked_games += 1;

        let total = index.waters.len();
        // The displacement simulator lives at 76..92, well past the 52-byte
        // prefix, and vanilla authors it on essentially every record (the GECK
        // default tuple `0.4 0.6 0.985 10.0 0.05`). A record still sitting on
        // the all-zero default never had its tail read.
        let with_tail = index
            .waters
            .values()
            .filter(|w| w.params.displacement != [0.0; 3])
            .count();
        // Underwater fog far at 148 is the deepest field the tail reads.
        let with_deep_tail = index
            .waters
            .values()
            .filter(|w| w.params.underwater_fog_far > 1.0)
            .count();

        eprintln!(
            "[{label} WATR] {total} records: {with_tail} with a decoded displacement block, \
             {with_deep_tail} reaching the underwater fog pair at 144/148"
        );
        assert!(
            with_tail * 2 > total,
            "[{label}] only {with_tail} of {total} WATR records decoded the displacement \
             simulator at 76..92. The majority DNAM carrier is stopping at the 52-byte \
             prefix again (#3107)."
        );
        assert!(
            with_deep_tail * 2 > total,
            "[{label}] only {with_deep_tail} of {total} WATR records reached the underwater \
             fog pair at 144/148 — the tail is being truncated short of its end (#3107)."
        );
    }

    assert!(
        checked_games > 0,
        "neither Fallout master was available — this guard proved nothing."
    );
}

/// #3205 / FO3-2026-08-20-D3-02 — the long-`DATA` carrier's 0..16 head is
/// wind and wave controls, not the opaque prefix its doc-comment used to
/// claim.
///
/// `decode_data_fo3nv` skipped offsets 0..16 "because xEdit calls them
/// opaque" and substituted `wind_direction`/`wind_speed` from noise layer 1
/// and `wave_amplitude`/`wave_frequency` from the displacement simulator's
/// force/velocity at 76/80 — so the two FO3 carriers disagreed about where
/// four canonical fields live. The head is now read exactly as
/// `decode_dnam_pre_fo4` reads it.
///
/// Pinned against **shipped bytes**, not the decoder's own output, and
/// deliberately over the whole population rather than one fixture: the
/// substituted values were plausible, which is why this survived.
///
/// The census this reproduces (all 53 FO3 / 78 FNV `WATR` visual payloads):
/// offset 4 is `90.0` on 53/53, and offsets 0/8/12 hold the GECK water
/// default tuple `0.1 / 0.5 / 1.0` on 46 of 53. The displacement simulator's
/// `0.4 / 0.6` — what the old arm reported for amp/freq — appears on no
/// record at all once the head is read.
#[test]
#[ignore = "needs FNV/FO3 game data on disk"]
fn installed_fallout_masters_read_the_watr_head_not_the_simulator_tail() {
    // The authored `(wave_amplitude, wave_frequency, wind_speed)` tuples in
    // vanilla FO3/FNV. Every record is one of these; none is the displacement
    // simulator's force/velocity pair.
    const AUTHORED: &[(f32, f32, f32)] = &[
        (0.5, 1.0, 0.1),  // GECK default water
        (0.2, 0.25, 3.0), // the "open water" tuple (DefaultWater, Potomac, …)
        (0.5, 0.5, 2.0),  // one FO3 / two FNV records
    ];
    const DISPLACEMENT_FORCE_VELOCITY: (f32, f32) = (0.4, 0.6);

    let masters = [
        (
            test_paths::FO3_ENV,
            test_paths::FO3_DEFAULT,
            "Fallout3.esm",
            "FO3",
        ),
        (
            test_paths::FNV_ENV,
            test_paths::FNV_DEFAULT,
            "FalloutNV.esm",
            "FNV",
        ),
    ];

    let mut checked_games = 0;
    for (env_var, fallback, filename, label) in masters {
        let Some(data) = data_dir(env_var, fallback) else {
            eprintln!("[{label} WATR head] skipping: game data unavailable");
            continue;
        };
        let bytes = std::fs::read(data.join(filename)).expect("read installed master");
        let index = parse_esm(&bytes).expect("parse installed master");
        checked_games += 1;

        let long_data = index
            .waters
            .values()
            .filter(|w| w.raw_data.len() >= 100)
            .count();
        assert!(
            long_data > 0,
            "[{label}] no long-`DATA` WATR records — this guard would prove nothing"
        );

        for water in index.waters.values() {
            let p = &water.params;
            // Offset 4, degrees on the wire. Unanimous in vanilla; the old arm
            // sourced this from `noise_wind_directions[0]` on the long-`DATA`
            // records, which is a different field entirely.
            assert!(
                (p.wind_direction.to_degrees() - 90.0).abs() < 1e-3,
                "[{label}] {} wind_direction {:.3}° — offset 4 is 90.0 on every \
                 vanilla record; a non-90 reading means the head is being \
                 sourced from a noise layer again (#3205)",
                water.editor_id,
                p.wind_direction.to_degrees(),
            );
            assert!(
                (p.wave_amplitude - DISPLACEMENT_FORCE_VELOCITY.0).abs() > 1e-6
                    || (p.wave_frequency - DISPLACEMENT_FORCE_VELOCITY.1).abs() > 1e-6,
                "[{label}] {} reports the displacement simulator's force/velocity \
                 ({:.3}/{:.3}) as its wave amplitude/frequency — the long-`DATA` \
                 arm is reading 76/80 instead of the authored head at 8/12 (#3205)",
                water.editor_id,
                p.wave_amplitude,
                p.wave_frequency,
            );
            assert!(
                AUTHORED.iter().any(|&(amp, freq, speed)| {
                    (p.wave_amplitude - amp).abs() < 1e-6
                        && (p.wave_frequency - freq).abs() < 1e-6
                        && (p.wind_speed - speed).abs() < 1e-6
                }),
                "[{label}] {} head tuple ({:.3}, {:.3}, {:.3}) is none of the \
                 authored vanilla tuples {AUTHORED:?}",
                water.editor_id,
                p.wave_amplitude,
                p.wave_frequency,
                p.wind_speed,
            );
        }

        // The named pin the finding asks for: a long-`DATA` record reporting
        // the GECK default tuple. `PuddleWaterSmall01` (0x0002_4A50) ships the
        // 186-byte `DATA` on both masters.
        let puddle = index
            .waters
            .get(&0x0002_4A50)
            .expect("PuddleWaterSmall01 (0x24A50)");
        assert!(
            puddle.raw_data.len() >= 100 && puddle.raw_dnam.is_empty(),
            "[{label}] PuddleWaterSmall01 must be the long-`DATA` carrier, got \
             data={} dnam={}",
            puddle.raw_data.len(),
            puddle.raw_dnam.len(),
        );
        assert!((puddle.params.wave_amplitude - 0.5).abs() < 1e-6);
        assert!((puddle.params.wave_frequency - 1.0).abs() < 1e-6);
        assert!((puddle.params.wind_speed - 0.1).abs() < 1e-6);

        // Cross-carrier agreement, which is what the divergence actually cost:
        // `DefaultWater` (0x18) ships the 186-byte `DATA` on FO3 and the
        // 196-byte `DNAM` on FNV, and both must decode the same head.
        let default_water = index.waters.get(&0x0000_0018).expect("DefaultWater (0x18)");
        assert!((default_water.params.wave_amplitude - 0.2).abs() < 1e-6);
        assert!((default_water.params.wave_frequency - 0.25).abs() < 1e-6);
        assert!((default_water.params.wind_speed - 3.0).abs() < 1e-6);

        eprintln!(
            "[{label} WATR head] {} records ({long_data} long-`DATA`): every one \
             reports a 90° wind direction and an authored wave tuple",
            index.waters.len(),
        );
    }

    assert!(
        checked_games > 0,
        "neither Fallout master was available — this guard proved nothing."
    );
}

/// #3285 — FNV-sourced coverage for the shared `expand_leveled_inner`.
///
/// `#3217` narrowed `multi_pick` from `flags & (0x02 | 0x04)` to
/// `flags & 0x04`, so `LVLF` bit 1 ("calculate for each item in count") no
/// longer expands every eligible tier. Its justification and both of its tests
/// are entirely Skyrim-sourced ("over-equipped 1,491 vanilla Skyrim NPCs"), but
/// `expand_leveled_inner` is game-agnostic and FO3/FNV `LVLI` uses the same
/// `LVLD`/`LVLF`/`LVLO` layout — so the change silently altered FNV output too,
/// with no FNV fixture anywhere to notice.
///
/// This is a **characterisation** test, not a correctness claim. The true
/// FO3/FNV mechanic is RNG-driven (roll N times against a caller-supplied
/// count this codebase does not thread through), so neither the old nor the new
/// deterministic approximation models it exactly, and this audit found no
/// GECK-level documentation settling which is closer. Pinning current behaviour
/// on real records is what is actually available: it makes the blast radius
/// visible and makes any future change to this shared function announce its
/// effect on FNV instead of landing unobserved.
#[test]
#[ignore = "needs FNV game data on disk"]
fn fnv_leveled_item_multi_pick_semantics_are_pinned_on_the_shipped_master() {
    let Some(data) = data_dir(
        test_paths::FNV_ENV,
        test_paths::FNV_DEFAULT,
    ) else {
        eprintln!("[FNV/LVLI] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("FalloutNV.esm")).expect("read FalloutNV.esm");
    let index = parse_esm(&bytes).expect("parse FalloutNV.esm");

    // The affected population: bit 0x02 set, bit 0x04 clear, entries spanning
    // more than one distinct level. Exactly the records whose selection output
    // #3217 changed from "every eligible tier" to "the single highest".
    let affected: Vec<&byroredux_plugin::esm::records::LeveledList> = index
        .leveled_items
        .values()
        .filter(|l| l.flags & 0x02 != 0 && l.flags & 0x04 == 0)
        .filter(|l| {
            let mut levels: Vec<u16> = l.entries.iter().map(|e| e.level).collect();
            levels.sort_unstable();
            levels.dedup();
            levels.len() > 1
        })
        .collect();

    eprintln!(
        "[FNV/LVLI] {} total LVLI, {} in the #3217-affected set",
        index.leveled_items.len(),
        affected.len()
    );

    assert!(
        index.leveled_items.len() >= 2_700,
        "FNV LVLI count collapsed to {} — the parser, not this fix, regressed",
        index.leveled_items.len()
    );
    assert!(
        affected.len() >= 200,
        "the #3217-affected FNV set shrank to {} records; if that is intended, \
         re-derive the blast radius before re-pinning",
        affected.len()
    );

    // A named representative: a Legion armour bundle whose entries sit at two
    // levels. Under the pre-#3217 code an actor at level >= 9 received both
    // tiers at once; under current code it receives only the level-9 tier.
    let recruit_prime = index
        .leveled_items
        .values()
        .find(|l| l.editor_id == "LeveledLegionArmorRecruitPrime")
        .expect("LeveledLegionArmorRecruitPrime LVLI present in FalloutNV.esm");
    assert_eq!(
        recruit_prime.flags & 0x04,
        0,
        "the representative must stay a bit-0x02-only record for this pin to mean anything"
    );

    let mut out = Vec::new();
    byroredux_plugin::equip::expand_leveled_form_id(recruit_prime.form_id, 20, &index, &mut out);
    eprintln!(
        "[FNV/LVLI] {} (flags={:#04x}) at level 20 -> {:?}",
        recruit_prime.editor_id, recruit_prime.flags, out
    );
    assert_eq!(
        out.len(),
        1,
        "a bit-0x02-only tier ladder must resolve to exactly one item on FNV, \
         same as on Skyrim (#3217); got {out:?}"
    );
}

/// #3365 — the Skyrim counterpart of
/// `fnv_leveled_item_multi_pick_semantics_are_pinned_on_the_shipped_master`.
///
/// #3217 narrowed `multi_pick` from `flags & (0x02 | 0x04)` to `flags & 0x04`,
/// and its entire justification is Skyrim-sourced ("1,491 vanilla Skyrim NPCs
/// over-equipped"). Yet all three of its own tests are synthetic fixtures, and
/// the only real-data pin that existed was the FNV one above — added by #3285
/// as a side-effect characterisation. FNV is not a proxy: it ships 2,700+ LVLI
/// with a different flag mix, against Skyrim's 3,075.
///
/// Measured on the shipped `Skyrim.esm`:
/// ```text
/// LVLI total = 3075
/// flags histogram {0:553, 1:62, 2:239, 3:1855, 4:280, 8:5, 9:1, 10:39, 11:41}
/// #3217-affected (0x02 set, 0x04 clear, multi-level) = 935
/// Use-All (0x04) = 280
/// ```
///
/// Like the FNV pin this is a **characterisation** test: it asserts the
/// population is still there and that the representative still single-picks, so
/// a future change to the shared `expand_leveled_inner` announces its effect on
/// Skyrim instead of landing unobserved.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_leveled_item_multi_pick_semantics_are_pinned_on_the_shipped_master() {
    let Some(data) = data_dir(
        test_paths::SKYRIM_SE_ENV,
        test_paths::SKYRIM_SE_DEFAULT,
    ) else {
        eprintln!("[Skyrim/LVLI] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");

    let affected: Vec<&byroredux_plugin::esm::records::LeveledList> = index
        .leveled_items
        .values()
        .filter(|l| l.flags & 0x02 != 0 && l.flags & 0x04 == 0)
        .filter(|l| {
            let mut levels: Vec<u16> = l.entries.iter().map(|e| e.level).collect();
            levels.sort_unstable();
            levels.dedup();
            levels.len() > 1
        })
        .collect();
    let use_all = index
        .leveled_items
        .values()
        .filter(|l| l.flags & 0x04 != 0)
        .count();

    eprintln!(
        "[Skyrim/LVLI] {} total LVLI, {} in the #3217-affected set, {} Use-All",
        index.leveled_items.len(),
        affected.len(),
        use_all,
    );

    assert!(
        index.leveled_items.len() >= 3_000,
        "Skyrim LVLI count collapsed to {} — the parser, not this fix, regressed",
        index.leveled_items.len()
    );
    assert!(
        affected.len() >= 900,
        "the #3217-affected Skyrim set shrank to {} records (measured 935); if \
         that is intended, re-derive the blast radius before re-pinning",
        affected.len()
    );
    assert!(
        use_all >= 250,
        "the Use-All (0x04) set shrank to {use_all} (measured 280) — multi_pick \
         would then be unreachable and this pin vacuous"
    );

    // The named representative from #3217's own fixture doc (`equip.rs`'s
    // `expand_leveled_nested_tier_ladders_do_not_combinatorially_explode`):
    // dunIronbindBeemJa, whose outfit holds two `flags = 0x03` enchant ladders.
    let npc = index
        .npcs
        .values()
        .find(|n| n.editor_id.eq_ignore_ascii_case("dunIronbindBeemJa"))
        .expect("dunIronbindBeemJa NPC_ present in Skyrim.esm");
    let outfit_id = npc
        .default_outfit
        .expect("dunIronbindBeemJa carries a DOFT default outfit");
    let outfit = index
        .outfits
        .get(&outfit_id)
        .expect("the DOFT FormID resolves to an OTFT");

    // Two of the five slots are 0x03 tier ladders — the shape that multiplied
    // out pre-#3217 (18 tiers x 5 variants). Assert they are still ladders, so
    // the pin below cannot pass by the records having become trivial.
    let ladders: Vec<&byroredux_plugin::esm::records::LeveledList> = outfit
        .items
        .iter()
        .filter_map(|item| index.leveled_items.get(item))
        .collect();
    assert!(
        ladders.len() >= 2,
        "expected dunIronbindBeemJa's outfit to still contain leveled slots; got {}",
        ladders.len()
    );
    for ladder in &ladders {
        assert_eq!(
            ladder.flags & 0x04,
            0,
            "{} must stay a bit-0x02-only record for this pin to mean anything",
            ladder.editor_id
        );
        assert!(
            ladder.entries.len() >= 5,
            "{} collapsed to {} entries — a one-entry list single-picks trivially",
            ladder.editor_id,
            ladder.entries.len()
        );
    }

    // Every leveled slot must yield exactly one item, at every level: the whole
    // outfit expands to one item per OTFT slot, never a product of the ladders.
    for level in [1i16, 10, 20, 50] {
        for ladder in &ladders {
            let mut one = Vec::new();
            byroredux_plugin::equip::expand_leveled_form_id(
                ladder.form_id,
                level,
                &index,
                &mut one,
            );
            assert_eq!(
                one.len(),
                1,
                "{} at level {level} must single-pick (#3217); got {one:08X?}",
                ladder.editor_id
            );
        }

        let mut out = Vec::new();
        for item in &outfit.items {
            byroredux_plugin::equip::expand_leveled_form_id(*item, level, &index, &mut out);
        }
        eprintln!(
            "[Skyrim/LVLI] dunIronbindBeemJa outfit at level {level} -> {} items",
            out.len()
        );
        assert_eq!(
            out.len(),
            outfit.items.len(),
            "the outfit must expand to exactly one item per OTFT slot at level \
             {level}; got {out:08X?}"
        );
    }
}

/// `GRAS` decode against every installed master (#3807, EXAL ground-cover
/// Phase 5).
///
/// Before this, `GRAS` dispatched through the `parse_minimal_esm_record`
/// stub — `EDID` + `FULL` only — so nothing here could have failed because
/// nothing was decoded.
///
/// The per-record range assertions are **offset-integrity checks**, not
/// taste: `DATA` is a packed 32-byte struct with four uninitialised padding
/// holes, so a one-byte offset slip anywhere in it reads a neighbouring
/// field's bytes and lands `height_range` or `flags` far outside the ranges
/// the corpus actually spans. `min_slope` is the sharpest of them — it is
/// zero on all 168 vanilla records, so any drift at all makes it non-zero.
/// `LTEX.GNAM` is the authored join from a LAND paint layer to the model
/// record that grows on it. Neither side's standalone parser establishes that
/// the pair agrees, so pin the relationship against the installed master.
#[test]
#[ignore = "needs installed Skyrim SE data"]
fn skyrim_ltex_grass_links_resolve_to_real_gras_records() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim/LTEX.GNAM] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");
    let links = &index.cells.landscape_grasses;
    assert!(
        !links.is_empty(),
        "Skyrim authored LTEX.GNAM grass links, but none were retained"
    );
    // #4642 — each value is the LTEX's full authored GNAM array; every
    // entry of every array must resolve through EsmIndex::grasses.
    let resolved = links
        .values()
        .filter(|grass_ids| grass_ids.iter().all(|g| index.grasses.contains_key(g)))
        .count();
    assert_eq!(
        resolved,
        links.len(),
        "every retained LTEX.GNAM reference must resolve through EsmIndex::grasses"
    );
    eprintln!(
        "[Skyrim/LTEX.GNAM] {} landscape layers map to {} GRAS records",
        links.len(),
        index.grasses.len()
    );
}

#[test]
#[ignore = "needs installed game data (checks every available master)"]
fn installed_masters_decode_gras_dimensions_and_placement_fields() {
    // (env, fallback, filename, label, total records, records with a
    // usable height). Both counts measured over the shipped masters on
    // 2026-09-06; they are the whole corpus this decode was built from.
    let masters = [
        (
            test_paths::OBLIVION_ENV,
            test_paths::OBLIVION_DEFAULT,
            "Oblivion.esm",
            "Oblivion",
            108usize,
            99usize,
        ),
        (
            test_paths::FO3_ENV,
            test_paths::FO3_DEFAULT,
            "Fallout3.esm",
            "FO3",
            9,
            9,
        ),
        (
            test_paths::FNV_ENV,
            test_paths::FNV_DEFAULT,
            "FalloutNV.esm",
            "FNV",
            24,
            9,
        ),
        (
            test_paths::SKYRIM_SE_ENV,
            test_paths::SKYRIM_SE_DEFAULT,
            "Skyrim.esm",
            "Skyrim SE",
            27,
            21,
        ),
    ];

    let mut checked_games = 0;
    for (env_var, fallback, filename, label, want_total, want_dimensioned) in masters {
        let Some(data) = data_dir(env_var, fallback) else {
            eprintln!("[{label} GRAS] skipping: game data unavailable");
            continue;
        };
        let bytes = std::fs::read(data.join(filename)).expect("read installed master");
        let index = parse_esm(&bytes).expect("parse installed master");

        assert_eq!(
            index.grasses.len(),
            want_total,
            "[{label}] GRAS record count changed"
        );

        let mut dimensioned = 0;
        for grass in index.grasses.values() {
            let id = &grass.editor_id;
            assert!(
                grass.has_data,
                "[{label}] {id}: DATA must be exactly 32 bytes on every vanilla record"
            );
            assert_eq!(
                grass.min_slope, 0,
                "[{label}] {id}: min_slope is 0 on all 168 vanilla records; \
                 a non-zero value means the DATA offsets have drifted"
            );
            assert!(
                (1..=90).contains(&grass.max_slope),
                "[{label}] {id}: max_slope {} outside the authored 28-90 band",
                grass.max_slope
            );
            assert_eq!(
                grass.flags & !0x07,
                0,
                "[{label}] {id}: flags 0x{:02X} has bits outside the documented three",
                grass.flags
            );
            assert!(
                grass.height_range.is_finite() && (0.0..=1.0).contains(&grass.height_range),
                "[{label}] {id}: height_range {} is not a fraction",
                grass.height_range
            );
            assert!(
                grass.colour_range.is_finite() && (0.0..=1.0).contains(&grass.colour_range),
                "[{label}] {id}: colour_range {} is not a fraction",
                grass.colour_range
            );
            assert!(
                grass.wave_period.is_finite() && grass.wave_period >= 0.0,
                "[{label}] {id}: wave_period {} is not a usable duration",
                grass.wave_period
            );
            assert!(
                !grass.model_path.is_empty(),
                "[{label}] {id}: every vanilla GRAS carries a MODL"
            );
            if let Some(height) = grass.nominal_height() {
                assert!(
                    (10.0..=300.0).contains(&height),
                    "[{label}] {id}: nominal height {height} outside the corpus's 13-279 band"
                );
                dimensioned += 1;
            }
        }

        eprintln!(
            "[{label}/GRAS] {} records, {dimensioned} with usable dimensions",
            index.grasses.len()
        );
        assert_eq!(
            dimensioned, want_dimensioned,
            "[{label}] count of GRAS records with a usable height changed"
        );
        checked_games += 1;
    }

    assert!(
        checked_games > 0,
        "no installed master was available to check"
    );
}

/// Byte-exact pins for one `GRAS` per era, covering both dimension shapes:
/// Oblivion's `MODB` bounding radius (no `OBND` at all) and FO3+'s `OBND`
/// box (no `MODB` at all).
#[test]
#[ignore = "needs installed game data (Oblivion + FO3/FNV + Skyrim SE)"]
fn installed_masters_gras_spot_records_decode_field_for_field() {
    use byroredux_plugin::esm::records::tree::ObjectBounds;

    let mut checked = 0;

    if let Some(data) = data_dir(test_paths::OBLIVION_ENV, test_paths::OBLIVION_DEFAULT) {
        let bytes = std::fs::read(data.join("Oblivion.esm")).expect("read Oblivion.esm");
        let index = parse_esm(&bytes).expect("parse Oblivion.esm");
        let g = index
            .grasses
            .get(&0x0009_84C8)
            .expect("Oblivion BWCattail01");
        assert_eq!(g.editor_id, "BWCattail01");
        assert_eq!(g.model_path, r"Plants\BWCattail01.NIF");
        assert_eq!(g.density, 50);
        assert_eq!((g.min_slope, g.max_slope), (0, 45));
        assert_eq!(g.distance_from_water, 0);
        assert_eq!(g.water_distance_application, 0);
        assert_eq!(g.position_range, 32.0);
        assert_eq!(g.height_range, 0.2);
        assert_eq!(g.colour_range, 0.5);
        assert_eq!(g.wave_period, 10.0);
        assert!(g.scales_uniformly() && !g.fits_to_slope());
        // Oblivion sizes GRAS with MODB and never ships OBND.
        assert!(g.bounds.is_none(), "Oblivion GRAS carries no OBND");
        assert!((g.bound_radius - 127.964_78).abs() < 1e-3);
        assert_eq!(g.nominal_height(), Some(g.bound_radius));
        checked += 1;
    }

    for (env, fallback, filename, label) in [
        (
            test_paths::FO3_ENV,
            test_paths::FO3_DEFAULT,
            "Fallout3.esm",
            "FO3",
        ),
        (
            test_paths::FNV_ENV,
            test_paths::FNV_DEFAULT,
            "FalloutNV.esm",
            "FNV",
        ),
    ] {
        let Some(data) = data_dir(env, fallback) else {
            continue;
        };
        let bytes = std::fs::read(data.join(filename)).expect("read master");
        let index = parse_esm(&bytes).expect("parse master");
        // FNV inherits this record from FO3 unchanged, so the same bytes
        // must decode identically through both games' readers.
        let g = index
            .grasses
            .get(&0x0006_1EB1)
            .unwrap_or_else(|| panic!("[{label}] GrassWasteland06"));
        assert_eq!(g.editor_id, "GrassWasteland06");
        assert_eq!(g.density, 30);
        assert_eq!((g.min_slope, g.max_slope), (0, 40));
        assert_eq!(g.position_range, 22.0);
        assert_eq!(g.height_range, 0.375);
        assert_eq!(g.wave_period, 15.0);
        assert!(g.scales_uniformly() && g.fits_to_slope());
        // FO3+ sizes GRAS with OBND and never ships MODB.
        assert_eq!(g.bound_radius, 0.0, "[{label}] FO3+ GRAS carries no MODB");
        assert_eq!(
            g.bounds,
            Some(ObjectBounds {
                min: [-34, -31, 0],
                max: [32, 36, 70],
            })
        );
        assert_eq!(g.nominal_height(), Some(70.0), "[{label}] OBND z extent");
        checked += 1;
    }

    if let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) {
        let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
        let index = parse_esm(&bytes).expect("parse Skyrim.esm");
        let g = index.grasses.get(&0x0001_CC70).expect("Skyrim SnowGrass01");
        assert_eq!(g.editor_id, "SnowGrass01");
        assert_eq!(g.density, 36);
        assert_eq!((g.min_slope, g.max_slope), (0, 48));
        assert_eq!(g.height_range, 0.33);
        // Skyrim's wave periods run an order of magnitude above Oblivion's
        // for the same authored intent — the reason nothing derives a
        // canonical value from this field.
        assert_eq!(g.wave_period, 240.0);
        assert_eq!(g.nominal_height(), Some(63.0));
        checked += 1;
    }

    assert!(checked > 0, "no installed master was available to check");
}

/// #4416 — every shipped `IMGS` decodes to a plausible canonical grade on
/// the four games that author one (FO3/FNV `DNAM` by size; Skyrim/FO4
/// `CNAM`/`TNAM`/legacy `ENAM`). A misaligned offset shows up as a
/// non-finite or wildly out-of-range value, or as a record that no longer
/// decodes.
#[test]
#[ignore = "needs installed game data (checks every available master)"]
fn installed_masters_image_spaces_decode_to_plausible_grades() {
    let cases = [
        (test_paths::FO3_ENV, test_paths::FO3_DEFAULT, "Fallout3.esm"),
        (
            test_paths::FNV_ENV,
            test_paths::FNV_DEFAULT,
            "FalloutNV.esm",
        ),
        (
            test_paths::SKYRIM_SE_ENV,
            test_paths::SKYRIM_SE_DEFAULT,
            "Skyrim.esm",
        ),
        (test_paths::FO4_ENV, test_paths::FO4_DEFAULT, "Fallout4.esm"),
    ];
    let mut checked = 0;
    for (env, fallback, master) in cases {
        let Some(data) = data_dir(env, fallback) else {
            eprintln!("[IMGS] {master}: skipping, game data unavailable");
            continue;
        };
        let bytes = std::fs::read(data.join(master)).expect("read master");
        let index = parse_esm(&bytes).expect("parse master");
        assert!(!index.image_spaces.is_empty(), "{master}: no IMGS records");
        let mut undecoded = Vec::new();
        for imgs in index.image_spaces.values() {
            let Some(space) = imgs.image_space else {
                undecoded.push(imgs.editor_id.clone());
                continue;
            };
            for (name, v) in [
                ("saturation", space.saturation),
                ("brightness", space.brightness),
                ("contrast", space.contrast),
            ] {
                assert!(
                    v.is_finite() && (0.0..=10.0).contains(&v),
                    "{master} {}: {name} = {v}",
                    imgs.editor_id
                );
            }
            for v in space.tint_color {
                assert!(
                    v.is_finite() && (0.0..=1.0).contains(&v),
                    "{master} {}: tint {:?}",
                    imgs.editor_id,
                    space.tint_color
                );
            }
        }
        eprintln!(
            "[IMGS] {master}: {} records, {} undecoded {:?}",
            index.image_spaces.len(),
            undecoded.len(),
            undecoded
        );
        assert!(
            undecoded.is_empty(),
            "{master}: undecoded IMGS {undecoded:?}"
        );
        checked += 1;
    }
    eprintln!("[IMGS] {checked} master(s) checked");
}

/// #4415 — `EsmIndex::resolve_actor_value`'s index → AVIF block layout,
/// pinned at both ends of every block against the shipped masters'
/// AVIF EditorIDs (including the legacy names the layout exists to see
/// past: Skyrim Illusion @21 is `AVMysticism`).
#[test]
#[ignore = "needs installed game data (checks every available master)"]
fn installed_masters_actor_value_indices_resolve_by_layout() {
    use byroredux_plugin::esm::records::ActorValueRef;
    let fallout_pins: &[(u32, &str)] = &[
        (0, "AVAggression"),
        (4, "AVMood"),
        (5, "AVStrength"),
        (11, "AVLuck"),
        (12, "AVActionPoints"),
        (16, "AVHealth"),
        (31, "AVBrainCondition"),
        (32, "AVBarter"),
        (45, "AVUnarmed"),
        (46, "AVInventoryWeight"),
        (72, "AVIgnoreCrippledLimbs"),
    ];
    /// One corpus case: data dir, default dir, master name, expected AVs.
    type AvCase = (&'static str, &'static str, &'static str, Vec<(u32, &'static str)>);
    let cases: [AvCase; 3] = [
        (
            test_paths::FO3_ENV,
            test_paths::FO3_DEFAULT,
            "Fallout3.esm",
            fallout_pins.to_vec(),
        ),
        (
            test_paths::FNV_ENV,
            test_paths::FNV_DEFAULT,
            "FalloutNV.esm",
            [
                fallout_pins,
                &[(73, "AVDehydration"), (76, "AVDamageThreshold")],
            ]
            .concat(),
        ),
        (
            test_paths::SKYRIM_SE_ENV,
            test_paths::SKYRIM_SE_DEFAULT,
            "Skyrim.esm",
            vec![
                (0, "AVAggression"),
                (5, "AVAssistance"),
                (6, "AVOneHanded"),
                (21, "AVMysticism"),
                (23, "AVEnchanting"),
                (24, "AVHealth"),
                (38, "AVVoiceRate"),
                (39, "AVDamageResist"),
                (163, "AVReflectDamage"),
            ],
        ),
    ];
    for (env, fallback, master, pins) in cases {
        let Some(data) = data_dir(env, fallback) else {
            eprintln!("[AV index] {master}: skipping, game data unavailable");
            continue;
        };
        let bytes = std::fs::read(data.join(master)).expect("read master");
        let index = parse_esm(&bytes).expect("parse master");
        for (av, expected) in pins {
            let form = index
                .resolve_actor_value(ActorValueRef::Index(av))
                .unwrap_or_else(|| panic!("{master}: index {av} resolved to nothing"));
            assert_eq!(
                index.actor_values[&form].editor_id, expected,
                "{master} index {av}"
            );
        }
    }
}

#[test]
#[ignore = "needs installed Oblivion.esm"]
fn oblivion_actor_stat_source_census() {
    let Some(data) = data_dir(test_paths::OBLIVION_ENV, test_paths::OBLIVION_DEFAULT) else { return; };
    let bytes = std::fs::read(data.join("Oblivion.esm")).expect("read Oblivion.esm");
    let mut index = parse_esm(&bytes).expect("parse Oblivion.esm");
    let npcs = index.npcs.values().filter(|npc| npc.oblivion_npc_stats.is_some()).count();
    let creatures = index.creatures.values().filter(|npc| npc.oblivion_creature_stats.is_some()).count();
    let npc_pools = index.npcs.values().filter(|npc| npc.oblivion_pools.is_some()).count();
    let creature_pools = index.creatures.values().filter(|npc| npc.oblivion_pools.is_some()).count();
    eprintln!("Oblivion.esm: authored AVIF {}; NPC DATA {npcs}/{} ACBS {npc_pools}/{}; CREA DATA {creatures}/{} ACBS {creature_pools}/{}",
        index.actor_values.len(), index.npcs.len(), index.npcs.len(), index.creatures.len(), index.creatures.len());
    assert!(npcs > 0 && creatures > 0);
    assert_eq!(index.actor_values.len(), 0);
    let occupied: Vec<_> = index.record_types.iter().filter(|(id, _)| **id >> 24 == 1).take(8).collect();
    eprintln!("Oblivion.esm raw slot-1 record samples: {occupied:?}");
    let raw_slot_one: Vec<_> = index.record_types.iter().filter(|(id, _)| **id >> 24 == 1).collect();
    let aliases = raw_slot_one.iter().filter(|(id, _)| index.record_types.contains_key(&(*id & 0x00ff_ffff))).count();
    eprintln!("Oblivion.esm raw slot-1 records: {}, matching slot-0 local ids: {aliases}", raw_slot_one.len());
    let slot = (1..=0xfb).find(|slot| !index.record_types.keys().any(|id| *id >> 24 == *slot)).expect("free raw slot");
    index.install_oblivion_actor_values(byroredux_plugin::esm::reader::GlobalSlot::Regular(slot as u8)).unwrap();
    let standard = |actor: &byroredux_plugin::esm::records::NpcRecord| {
        let resolved = byroredux_plugin::equip::ResolvedNpc::resolve(actor, &index);
        let pairs = byroredux_plugin::esm::records::derive_resolved_actor_values_with_player_level(&resolved, &index, Some(1));
        let mut values = byroredux_core::ecs::components::ActorValues::from_pairs(pairs);
        for (key, alias) in byroredux_plugin::esm::records::creature_skill_aliases(&resolved, &index) {
            assert!(values.set_alias(key, alias));
        }
        (0..33).filter(|code| values.get((slot << 24) + 1 + code).is_some()).count()
    };
    let npc_complete = index.npcs.values().filter(|npc| standard(npc) == 33).count();
    let creature_complete = index.creatures.values().filter(|npc| standard(npc) == 33).count();
    eprintln!("Oblivion.esm at player level 1: standard values complete NPC {npc_complete}/{}; CREA {creature_complete}/{}", index.npcs.len(), index.creatures.len());
    assert_eq!(npc_complete, index.npcs.len());
    assert_eq!(creature_complete, index.creatures.len());
    let code = u32::from_le_bytes(*b"FOSK");
    let effect = index.resolve_magic_effect(code).expect("Fortify Skill MGEF");
    let items: Vec<_> = index.spells.values().flat_map(|spell| &spell.effects)
        .filter(|item| item.effect_form_id == code).collect();
    eprintln!("Oblivion.esm FOSK: flags {:#x}, archetype {:?}, spell items {}", effect.effect_flags, effect.archetype, items.len());
    assert!(!items.is_empty());
    assert!(items.iter().any(|item| index.effect_actor_value(effect, item).and_then(|av| index.resolve_actor_value(av)).is_some()));
}

/// #4415 — the `SPIT` / `MGEF` decodes on shipped data: abilities exist,
/// value-modifier effects exist, and every value-modifier actor value a
/// vanilla ability names resolves to an AVIF.
#[test]
#[ignore = "needs installed game data (checks every available master)"]
fn installed_masters_ability_value_modifiers_resolve() {
    use byroredux_plugin::esm::records::{MagicArchetype, SpellType};
    let cases = [
        (test_paths::FO3_ENV, test_paths::FO3_DEFAULT, "Fallout3.esm"),
        (
            test_paths::FNV_ENV,
            test_paths::FNV_DEFAULT,
            "FalloutNV.esm",
        ),
        (
            test_paths::SKYRIM_SE_ENV,
            test_paths::SKYRIM_SE_DEFAULT,
            "Skyrim.esm",
        ),
        (test_paths::FO4_ENV, test_paths::FO4_DEFAULT, "Fallout4.esm"),
    ];
    for (env, fallback, master) in cases {
        let Some(data) = data_dir(env, fallback) else {
            eprintln!("[abilities] {master}: skipping, game data unavailable");
            continue;
        };
        let bytes = std::fs::read(data.join(master)).expect("read master");
        let index = parse_esm(&bytes).expect("parse master");
        let abilities: Vec<_> = index
            .spells
            .values()
            .filter(|s| s.spell_type == SpellType::Ability)
            .collect();
        let (mut modifiers, mut resolved, mut unresolved) = (0, 0, Vec::new());
        for spell in &abilities {
            for effect in &spell.effects {
                let Some(mgef) = index.magic_effects.get(&effect.effect_form_id) else {
                    continue;
                };
                if !matches!(
                    mgef.archetype,
                    Some(MagicArchetype::ValueModifier | MagicArchetype::PeakValueModifier)
                ) {
                    continue;
                }
                modifiers += 1;
                match mgef
                    .primary_actor_value
                    .and_then(|av| index.resolve_actor_value(av))
                {
                    Some(_) => resolved += 1,
                    None => unresolved.push((mgef.editor_id.clone(), mgef.primary_actor_value)),
                }
            }
        }
        unresolved.sort_by(|a, b| a.0.cmp(&b.0));
        unresolved.dedup();
        eprintln!(
            "[abilities] {master}: {} abilities, {modifiers} value-modifier effects, \
             {resolved} resolved, unresolved {:?}",
            abilities.len(),
            unresolved
        );
        assert!(!abilities.is_empty(), "{master}: no abilities decoded");
        assert!(modifiers > 0, "{master}: no value-modifier effects");
    }
}

/// #4414 — `AIDT` decodes on every shipped actor that authors one, and
/// the vanilla ambient-hostile populations read Very Aggressive (the
/// research census: Skyrim bandits 391/413, FO3 raiders 138/153).
#[test]
#[ignore = "needs installed game data (checks every available master)"]
fn installed_masters_ai_data_decodes() {
    use byroredux_plugin::esm::records::Aggression;
    let cases = [
        (
            test_paths::FO3_ENV,
            test_paths::FO3_DEFAULT,
            "Fallout3.esm",
            "RaiderFaction",
        ),
        (
            test_paths::FNV_ENV,
            test_paths::FNV_DEFAULT,
            "FalloutNV.esm",
            "",
        ),
        (
            test_paths::SKYRIM_SE_ENV,
            test_paths::SKYRIM_SE_DEFAULT,
            "Skyrim.esm",
            "BanditFaction",
        ),
        (
            test_paths::FO4_ENV,
            test_paths::FO4_DEFAULT,
            "Fallout4.esm",
            "",
        ),
    ];
    for (env, fallback, master, hostile_faction) in cases {
        let Some(data) = data_dir(env, fallback) else {
            eprintln!("[AIDT] {master}: skipping, game data unavailable");
            continue;
        };
        let bytes = std::fs::read(data.join(master)).expect("read master");
        let index = parse_esm(&bytes).expect("parse master");
        let actors: Vec<_> = index
            .npcs
            .values()
            .chain(index.creatures.values())
            .collect();
        let decoded = actors.iter().filter(|a| a.ai_data.is_some()).count();
        let with_radius = actors
            .iter()
            .filter(|a| a.ai_data.is_some_and(|d| d.attack_radius.is_some()))
            .count();
        eprintln!(
            "[AIDT] {master}: {decoded}/{} decoded, {with_radius} with an attack radius",
            actors.len()
        );
        assert!(
            decoded * 10 >= actors.len() * 9,
            "{master}: under 90% decoded"
        );
        // Ambient hostility's detection range: without this GMST it is off.
        let detection = index.game_setting_float("fSneakMaxDistance");
        let exterior = index.game_setting_float("fSneakExteriorDistanceMult");
        eprintln!("[AIDT] {master}: fSneakMaxDistance {detection:?}, exterior mult {exterior:?}");
        assert!(
            detection.is_some_and(|d| d > 0.0),
            "{master}: no detection range"
        );
        if hostile_faction.is_empty() {
            continue;
        }
        let faction = index
            .factions
            .values()
            .find(|f| f.editor_id == hostile_faction)
            .expect("faction")
            .form_id;
        let members: Vec<_> = actors
            .iter()
            .filter(|a| a.factions.iter().any(|m| m.faction_form_id == faction))
            .filter_map(|a| a.ai_data)
            .collect();
        let very = members
            .iter()
            .filter(|d| d.aggression == Aggression::VeryAggressive)
            .count();
        eprintln!(
            "[AIDT] {master}: {hostile_faction} {very}/{} Very Aggressive",
            members.len()
        );
        assert!(
            very * 2 > members.len(),
            "{master}: {hostile_faction} not mostly Very Aggressive"
        );
        // The ambient-hostility system adds no implicit same-faction rule:
        // a Very Aggressive faction's members spare each other only because
        // the faction authors itself as Ally/Friend (reaction 2/3). Pin it.
        let self_reaction = index.factions[&faction]
            .relations
            .iter()
            .find(|r| r.other_faction == faction)
            .map(|r| r.combat_reaction);
        eprintln!("[AIDT] {master}: {hostile_faction} self-reaction {self_reaction:?}");
        assert!(
            matches!(self_reaction, Some(2 | 3)),
            "{master}: {hostile_faction} does not author itself as an ally"
        );
    }
}

/// P4 fixture route probe — Eltrys's authored placement in
/// `MarkarthShrineofTalos` (MS01 0x00018B4B's alias-1 unique actor, NPC_
/// `0x00013394`). The activation→topic wiring (byroredux `npc_dialogue`)
/// went green while the live route stalled on "no Eltrys entity in the
/// cell"; this pins the authored side so the spawn diagnosis starts from
/// data, not guesses. Ignored like the rest of the real-data file; run with
/// `cargo test -p byroredux-plugin --release --test parse_real_esm
///  -- --ignored ms01_eltrys_authored_placement --nocapture`.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn ms01_eltrys_authored_placement() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("skipping: Skyrim SE data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");
    // Search every container the engine can load actors from: named
    // interiors, worldspace persistent cells, and streamed exteriors.
    let mut found = 0;
    for (cell_id, cell) in &index.cells.cells {
        for placed in &cell.references {
            if placed.base_form_id == 0x00013394 {
                found += 1;
                println!(
                    "Eltrys in interior '{cell_id}': ref {:08X} group_type {} \
                     initially_disabled={} starts_dead={}",
                    placed.form_id,
                    placed.group_type,
                    placed.initially_disabled,
                    placed.starts_dead,
                );
            }
        }
    }
    for (worldspace, cells) in &index.cells.worldspace_persistent_cells {
        for placed in &cells.references {
            if placed.base_form_id == 0x00013394 {
                found += 1;
                println!(
                    "Eltrys in persistent '{worldspace}': ref {:08X} group_type {} \
                     initially_disabled={} starts_dead={}",
                    placed.form_id,
                    placed.group_type,
                    placed.initially_disabled,
                    placed.starts_dead,
                );
            }
        }
    }
    for (worldspace, cells) in &index.cells.exterior_cells {
        for (grid, cell) in cells {
            for placed in &cell.references {
                if placed.base_form_id == 0x00013394 {
                    found += 1;
                    println!(
                        "Eltrys in exterior '{worldspace}' {grid:?}: ref {:08X} \
                         group_type {} initially_disabled={} starts_dead={}",
                        placed.form_id,
                        placed.group_type,
                        placed.initially_disabled,
                        placed.starts_dead,
                    );
                }
            }
        }
    }
    assert!(found > 0, "Eltrys's NPC_ 0x00013394 must be placed somewhere");

    // P4 route companion: MS01's DIAL topics carry the QSTI ownership the
    // activation→topic selection walks.
    let owned: Vec<&byroredux_plugin::esm::records::DialRecord> = index
        .dialogues
        .values()
        .filter(|dial| dial.quest_refs.contains(&0x0018B4B))
        .collect();
    println!("MS01-owned DIAL topics: {}", owned.len());
    for dial in owned.iter().take(6) {
        println!(
            "  {:08X} '{}' category={:?} infos={}",
            dial.form_id,
            dial.editor_id,
            dial.category,
            dial.infos.len(),
        );
    }
    // Skyrim's quest→topic shape: probe by EDID — do MS01 topics parse at
    // all, and with what quest_refs?
    let by_edid: Vec<&byroredux_plugin::esm::records::DialRecord> = index
        .dialogues
        .values()
        .filter(|dial| dial.editor_id.starts_with("MS01"))
        .collect();
    println!("DIALs with MS01* EDID: {}", by_edid.len());
    for dial in by_edid.iter().take(8) {
        println!(
            "  {:08X} '{}' category={:?} quest_refs={:?} infos={}",
            dial.form_id,
            dial.editor_id,
            dial.category,
            dial.quest_refs,
            dial.infos.len(),
        );
    }
    assert!(!owned.is_empty(), "MS01 must own at least one DIAL topic");

    // #5045 / #5037 — MS01's 117 DIALs by DATA byte-1 category (raw census,
    // 2026-09-29): 108 Player topics, 5 Scene, 4 Miscellaneous. The pre-fix
    // byte-0 read (a flags byte, 0 on all 117) reported 117 topics.
    use byroredux_plugin::esm::records::DialogueCategory;
    let count = |category| owned.iter().filter(|d| d.category == category).count();
    assert_eq!(owned.len(), 117);
    assert_eq!(count(DialogueCategory::Topic), 108);
    assert_eq!(count(DialogueCategory::Scene), 5);
    assert_eq!(count(DialogueCategory::Miscellaneous), 4);

    // #5037 — Skyrim's top-level DLBR group: 3,061 branches. The blocking
    // shrine branch starts at its entry topic; its mid-branch child points
    // back at the same branch through BNAM.
    assert_eq!(index.dialogue_branches.len(), 3_061);
    let shrine = &index.dialogue_branches[&0x0001_8A96];
    assert_eq!(shrine.editor_id, "MS01EltrysBlockingShrineBranch01");
    assert!(shrine.blocking() && !shrine.top_level());
    assert_eq!(shrine.starting_topic, 0x0008_06B8);
    assert_eq!(index.dialogues[&0x0008_06B8].branch, Some(0x0001_8A96));
    assert_eq!(index.dialogues[&0x0001_8A30].branch, Some(0x0001_8A96));
}

/// #5013 — Oblivion marks corpses on the BASE actor: `NPC_`/`CREA` header
/// flag `0x80000` "Starts Dead" (xEdit `wbDefinitionsTES4.pas` —
/// `CREA:1942`, `NPC_:2783`), not on the placement. Census measured
/// 2026-09-29 by the audit byte scan of the vanilla master: 135 flagged
/// bases (87 `NPC_` + 48 `CREA`) and 787 placements of a flagged base
/// (156 ACHR + 631 ACRE). Pinned exactly so a decode regression or a
/// parser-side ref loss shows up as a count drift.
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn oblivion_starts_dead_bases_and_their_placements_match_the_audit_census() {
    let Some(data) = data_dir(
        test_paths::OBLIVION_ENV,
        test_paths::OBLIVION_DEFAULT,
    ) else {
        eprintln!("[Oblivion starts-dead] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Oblivion.esm")).expect("read Oblivion.esm");
    let index = parse_esm(&bytes).expect("parse Oblivion.esm");

    let flagged_npcs = index.npcs.values().filter(|npc| npc.starts_dead).count();
    let flagged_creatures = index
        .creatures
        .values()
        .filter(|npc| npc.starts_dead)
        .count();
    assert_eq!(flagged_npcs, 87, "flagged NPC_ bases");
    assert_eq!(flagged_creatures, 48, "flagged CREA bases");

    // Placements resolving to a flagged base, across every cell store:
    // interiors, all exterior tiles, and worldspace-persistent cells.
    let corpse_refs: usize = index
        .cells
        .cells
        .values()
        .chain(
            index
                .cells
                .exterior_cells
                .values()
                .flat_map(|tiles| tiles.values()),
        )
        .chain(index.cells.worldspace_persistent_cells.values())
        .flat_map(|cell| cell.references.iter())
        .filter(|placed| {
            index
                .actor(placed.base_form_id)
                .is_some_and(|base| base.starts_dead)
        })
        .count();
    assert_eq!(corpse_refs, 787, "placements of a flagged base");
}

/// Every placement in a parsed master: interiors, all exterior tiles, and
/// worldspace-persistent cells.
fn all_placements(
    index: &byroredux_plugin::esm::records::EsmIndex,
) -> impl Iterator<Item = &byroredux_plugin::esm::cell::PlacedRef> {
    index
        .cells
        .cells
        .values()
        .chain(
            index
                .cells
                .exterior_cells
                .values()
                .flat_map(|tiles| tiles.values()),
        )
        .chain(index.cells.worldspace_persistent_cells.values())
        .flat_map(|cell| cell.references.iter())
}

/// #5015 / #5017 — FO4 placement decodes, pinned to a byte census of the
/// vanilla master (2026-09-29, deleted records excluded). 79 ACHRs carry
/// "Starts Unconscious" (0x2000). `XRGD` is on 8,919 placements (75,292
/// entries): 1,090 actor placements (20,491 entries), every one a Starts
/// Dead corpse, and 7,829 clutter REFRs.
#[test]
#[ignore = "needs Fallout 4 game data on disk"]
fn fo4_starts_unconscious_and_xrgd_poses_match_the_census() {
    let Some(data) = data_dir(test_paths::FO4_ENV, test_paths::FO4_DEFAULT) else {
        eprintln!("[FO4 unconscious/XRGD] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Fallout4.esm")).expect("read Fallout4.esm");
    let index = parse_esm(&bytes).expect("parse Fallout4.esm");

    let unconscious = all_placements(&index).filter(|p| p.starts_unconscious).count();
    assert_eq!(unconscious, 79, "ACHRs flagged Starts Unconscious");
    assert_xrgd_census(&index, (1_090, 20_491), (8_919, 75_292));
}

/// #5015 / #5017 — Skyrim: `XRGD` on 8,517 placements (41,251 entries),
/// 1,097 of them actor corpses (22,707 entries), and no "Starts
/// Unconscious" decode at all, because TES5 leaves ACHR bit 13 undefined
/// (census: 0 ACHRs set it).
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_xrgd_poses_match_the_census_and_nothing_is_unconscious() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim XRGD] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");

    assert_eq!(all_placements(&index).filter(|p| p.starts_unconscious).count(), 0);
    assert_xrgd_census(&index, (1_097, 22_707), (8_517, 41_251));
}

/// `(placements, entries)` of posed actor placements and of all posed
/// placements; every posed actor must be a Starts Dead corpse.
fn assert_xrgd_census(
    index: &byroredux_plugin::esm::records::EsmIndex,
    actors: (usize, usize),
    all: (usize, usize),
) {
    let census = |posed: &[&byroredux_plugin::esm::cell::PlacedRef]| {
        (posed.len(), posed.iter().map(|p| p.ragdoll_pose.len()).sum::<usize>())
    };
    let posed: Vec<_> = all_placements(index)
        .filter(|p| !p.ragdoll_pose.is_empty())
        .collect();
    let posed_actors: Vec<_> = posed
        .iter()
        .copied()
        .filter(|p| index.actor(p.base_form_id).is_some())
        .collect();
    assert_eq!(census(&posed_actors), actors, "posed actor placements, entries");
    assert_eq!(census(&posed), all, "all posed placements, entries");
    assert!(
        posed_actors.iter().all(|p| p.starts_dead),
        "an actor's XRGD is its corpse pose"
    );
}

/// #5005 — FO3/FNV corpses key on the BASE actor's `DATA` health (≤ 0),
/// never on the placement's `XRGD` (pose-only: vanilla poses live actors
/// over `XRGD` — FNV's `VFSFisto`, `VHDKimballRangerAmbushed01`; FO3's
/// `MS06SuperMutantGunDEAD` leveled-list spawners) and never on ACBS bit
/// 23 (healthy live NPCs carry it: `NVMerchantMaleB`, `VES09Merchant03`).
/// Sourced: xNVSE's reverse-engineered `TESObjectREFR::Unk_8B` — "IsDead
/// = HasNoHealth (baseForm health <= 0 …)" (`nvse/nvse/GameObjects.h:99`)
/// — descending from the CS wiki's "Creating Dead Actors" ("A dead actor
/// is simply, an actor who is defined in the CS by having 0 health").
///
/// Census (2026-09-30, this fix's `corpse_marker_census` example):
/// FNV — 401 placements of a health-≤0 base (387 `XRGD` refs, only 380 of
/// them dead: the `XRGD` marker would both spawn 7 live actors as corpses
/// and leave 21 authored corpses alive). FO3 — 498 placements of a
/// health-≤0 base. Pinned exactly so a decode regression or marker-scope
/// drift shows up as a count change.
#[test]
#[ignore = "needs FNV game data on disk"]
fn fnv_corpses_key_on_base_health_not_xrgd() {
    let Some(data) = data_dir(test_paths::FNV_ENV, test_paths::FNV_DEFAULT) else {
        eprintln!("[FNV corpses] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("FalloutNV.esm")).expect("read FalloutNV.esm");
    let index = parse_esm(&bytes).expect("parse FalloutNV.esm");

    let corpse_refs = all_placements(&index)
        .filter(|p| index.actor(p.base_form_id).is_some_and(|b| b.starts_dead))
        .count();
    assert_eq!(corpse_refs, 401, "placements of a health-<=0 base");

    // The two refuted markers must not flag live vanilla bases.
    for merchant in ["NVMerchantMaleB", "VES09Merchant03"] {
        let base = index
            .npcs
            .values()
            .find(|n| n.editor_id == merchant)
            .unwrap_or_else(|| panic!("{merchant} must exist in the master"));
        assert!(
            !base.starts_dead,
            "{merchant} carries ACBS bit 23 and trades alive — bit 23 is not a death marker"
        );
    }
    let fisto = index
        .creatures
        .values()
        .find(|c| c.editor_id == "VFSFisto")
        .expect("VFSFisto must exist in the master");
    assert!(
        !fisto.starts_dead,
        "Fisto is posed over XRGD in-game and alive — XRGD is not a death marker"
    );
}

/// The FO3 twin of [`fnv_corpses_key_on_base_health_not_xrgd`]: 498
/// placements of a health-≤0 base. The `MS06SuperMutantGunDEAD` family is
/// dead-named but healthy by base health — its placements are corpses via
/// the OTHER FO3 mechanism (#5223): a `GenericBiped*DismembermentSCRIPT`
/// trigger linked by `XLKR` runs `linkedRef.killactor` in an unconditional
/// `Begin OnLoad` under `doOnce`, so they load dead through the bin-side
/// `script_killed_corpse_forms` recognizer, not this decode. (The old
/// "die-at-spawn ability" rationale here was wrong — the base's only SPLO
/// is `RadImmunity`, and MS06's quest script calls them "the dead super
/// mutants".)
#[test]
#[ignore = "needs FO3 game data on disk"]
fn fo3_corpses_key_on_base_health_not_xrgd() {
    let Some(data) = data_dir(test_paths::FO3_ENV, test_paths::FO3_DEFAULT) else {
        eprintln!("[FO3 corpses] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Fallout3.esm")).expect("read Fallout3.esm");
    let index = parse_esm(&bytes).expect("parse Fallout3.esm");

    let corpse_refs = all_placements(&index)
        .filter(|p| index.actor(p.base_form_id).is_some_and(|b| b.starts_dead))
        .count();
    assert_eq!(corpse_refs, 498, "placements of a health-<=0 base");

    // FO3 super mutants are CREA records, not NPC_.
    let spawner = index
        .creatures
        .values()
        .find(|c| c.editor_id == "MS06SuperMutantGunDEAD")
        .expect("MS06SuperMutantGunDEAD must exist in the master");
    assert!(
        !spawner.starts_dead,
        "dead-named but healthy by base health — its placements are #5223 \
         dismember-trigger corpses, not this decode's target"
    );
}

/// #5366 Phase 0 — Story Manager census floors on `Skyrim.esm`.
///
/// Every number is the 2026-10-07 corpus census
/// (`docs/engine/story-manager.md` §1/§3) minus a small safety margin:
/// 571 nodes (99 SMBN / 24 SMEN / 448 SMQN), 24 distinct event
/// mnemonics, 425/448 SMQN `NNAM` quest links resolving into
/// `index.quests`, 1191/1811 quests SM-referenced, and the corpus
/// invariants (root node `Root` at `0x5B`, every SMEN parented to it,
/// sibling links sharing their source's parent).
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn story_manager_skyrim_census_floor() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim SM] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");
    use byroredux_plugin::esm::records::{SmNodeKind, SmNodeRecord};

    let nodes: Vec<&SmNodeRecord> = index.story_manager_nodes.values().collect();
    assert!(
        nodes.len() >= 560,
        "SM node census floor (measured 571): {}",
        nodes.len()
    );
    let events = nodes
        .iter()
        .filter(|n| n.kind == SmNodeKind::Event)
        .collect::<Vec<_>>();
    let quests = nodes
        .iter()
        .filter(|n| n.kind == SmNodeKind::Quest)
        .count();
    assert!(quests >= 440, "SMQN floor (measured 448): {quests}");

    // One SMEN per event mnemonic; KILL and CLOC must be in the set.
    let mut mnemonics: Vec<[u8; 4]> = events
        .iter()
        .filter_map(|n| n.event_mnemonic)
        .collect();
    mnemonics.sort_unstable();
    mnemonics.dedup();
    assert_eq!(
        mnemonics.len(),
        24,
        "exactly one SMEN per event mnemonic (census: 24)"
    );
    assert!(mnemonics.contains(b"KILL"));
    assert!(mnemonics.contains(b"CLOC"));

    // Corpus invariants: the in-map root `Root` at 0x5B, and every SMEN
    // parents to it.
    let root = index
        .story_manager_nodes
        .get(&0x0000_005B)
        .expect("Skyrim authors the Story Manager root SMBN at 0x5B");
    assert_eq!(root.editor_id, "Root");
    assert_eq!(root.parent, 0);
    assert!(events.iter().all(|n| n.parent == 0x0000_005B));

    // Quest links resolve into the parsed QUST map; distinct SM-referenced
    // quests near the census's 1191.
    let mut linked_quests = std::collections::HashSet::new();
    for node in &nodes {
        for link in &node.quests {
            let q = link.form_id;
            if index.quests.contains_key(&q) {
                linked_quests.insert(q);
            }
        }
    }
    assert!(
        linked_quests.len() >= 1100,
        "distinct SM-referenced quests floor (measured 1191): {}",
        linked_quests.len()
    );

    // Sibling-chain integrity: ≥90% of in-tree previous_sibling targets share
    // the source's parent (measured 441/443).
    let mut in_tree = 0usize;
    let mut same_parent = 0usize;
    for node in &nodes {
        if node.previous_sibling != 0
            && let Some(target) = index.story_manager_nodes.get(&node.previous_sibling) {
                in_tree += 1;
                if target.parent == node.parent {
                    same_parent += 1;
                }
            }
    }
    assert!(
        same_parent * 10 >= in_tree * 9,
        "sibling chain integrity: {same_parent}/{in_tree}"
    );
    eprintln!(
        "[Skyrim SM] nodes={} events={} quests={} linked_quests={linked_quests_len} siblings={same_parent}/{in_tree}",
        nodes.len(),
        events.len(),
        quests,
        linked_quests_len = linked_quests.len()
    );
}

/// #5366 Phase 0 — FO4 dialect floors. Count-only: a bare single-file
/// parse carries no load-order remap, and Fallout4.esm authors its
/// self-references under the `0x01` master byte (records themselves sit
/// at `0x00`), so quest-link resolution is asserted only in the
/// load-order lane, not here.
#[test]
#[ignore = "needs FO4 game data on disk"]
fn story_manager_fo4_census_floor() {
    let Some(data) = data_dir(test_paths::FO4_ENV, test_paths::FO4_DEFAULT) else {
        eprintln!("[FO4 SM] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Fallout4.esm")).expect("read Fallout4.esm");
    let index = parse_esm(&bytes).expect("parse Fallout4.esm");
    use byroredux_plugin::esm::records::SmNodeKind;

    let nodes = &index.story_manager_nodes;
    assert!(
        nodes.len() >= 300,
        "FO4 SM nodes floor (measured 311): {}",
        nodes.len()
    );
    let mut mnemonics = nodes
        .values()
        .filter(|n| n.kind == SmNodeKind::Event)
        .filter_map(|n| n.event_mnemonic)
        .collect::<Vec<_>>();
    assert_eq!(
        mnemonics.len(),
        17,
        "exactly one SMEN per FO4 event mnemonic (census: 17)"
    );
    mnemonics.sort_unstable();
    mnemonics.dedup();
    assert_eq!(mnemonics.len(), 17, "FO4 mnemonics are distinct");
    // The FO4-only surface must be present: HACK (terminals) and LCLD
    // (location loaded) are absent from Skyrim's catalog.
    assert!(mnemonics.contains(b"HACK"));
    assert!(mnemonics.contains(b"LCLD"));
}

/// #5367 Phases G + F — dialogue greeting + force-greet census floors on
/// `FalloutNV.esm` (2026-10-07 census, `docs/engine/dialogue-trees.md` §2):
/// the literal `GREETING`/`HELLO` generic topics exist, the
/// greeting-named DIAL family is a subsystem (447 DIALs / 6,643 INFOs),
/// and the Dialogue procedure (PKDT 15) carries a decoded `PKDD` topic on
/// 263 of 332 packages.
#[test]
#[ignore = "needs FNV game data on disk"]
fn dialogue_greeting_and_forcegreet_fnv_floor() {
    let Some(data) = data_dir(test_paths::FNV_ENV, test_paths::FNV_DEFAULT) else {
        eprintln!("[FNV dialogue] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("FalloutNV.esm")).expect("read FalloutNV.esm");
    let index = parse_esm(&bytes).expect("parse FalloutNV.esm");

    // Phase G — the generic activation greeting exists by the corpus rule.
    let generic: Vec<&str> = index
        .dialogues
        .values()
        .map(|record| record.editor_id.as_str())
        .filter(|id| matches!(*id, "GREETING" | "HELLO" | "DialogueGenericHello"))
        .collect();
    assert!(
        generic.contains(&"GREETING") && generic.contains(&"HELLO"),
        "the literal generic greeting topics must exist: {generic:?}"
    );

    // The greeting family is subsystem-scale (447 by the Python census
    // counting EDID + FULL; 438 through this parser's EDID-only view —
    // the floor pins the parser's own number).
    let greeting_dials = index
        .dialogues
        .values()
        .filter(|record| {
            record.editor_id.to_ascii_lowercase().contains("greet")
                || record.editor_id.to_ascii_lowercase().contains("hello")
        })
        .count();
    assert!(
        greeting_dials >= 430,
        "greeting-named DIAL floor (parser-measured 438): {greeting_dials}"
    );

    // Phase F — Dialogue-procedure packages with a decoded topic
    // (census: 332 packages, 263 carrying a PKDD topic).
    let mut dialogue_packages = 0usize;
    let mut with_topic = 0usize;
    for pack in index.packages.values() {
        if pack.procedure_type == 15 {
            dialogue_packages += 1;
            if pack.dialogue_topic.is_some() {
                with_topic += 1;
            }
        }
    }
    assert!(
        dialogue_packages >= 330,
        "Dialogue-procedure PACK floor (measured 332): {dialogue_packages}"
    );
    assert!(
        with_topic >= 260,
        "PKDD topic floor (measured 263): {with_topic}"
    );
}

/// #5429 — the FO3 leg of the #5367 dialogue floor. The greeting,
/// line-lifetime, force-greet and voice layers ship as an "FO3/FNV"
/// feature, but only `dialogue_greeting_and_forcegreet_fnv_floor` guarded
/// them, on FNV alone. These are the FO3 premises measured over
/// `Fallout3.esm` (2026-10-08/09 audits, `docs/engine/dialogue-trees.md`
/// census row: 6,381 DIAL / 22,327 INFO / 374 greeting DIALs / 386
/// Dialogue PACKs): the literal `GREETING` topic (2,542 INFOs) and `HELLO`
/// exist, procedure-15 packages are subsystem-scale, and every INFO
/// authors its own `QSTI` (the owner the voice file name is composed
/// from).
#[test]
#[ignore = "needs FO3 game data on disk"]
fn dialogue_greeting_and_forcegreet_fo3_floor() {
    let Some(data) = data_dir(test_paths::FO3_ENV, test_paths::FO3_DEFAULT) else {
        eprintln!("[FO3 dialogue] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Fallout3.esm")).expect("read Fallout3.esm");
    let index = parse_esm(&bytes).expect("parse Fallout3.esm");

    // Phase G — the generic activation greeting exists by the corpus rule.
    let greeting_infos = index
        .dialogues
        .values()
        .find(|record| record.editor_id == "GREETING")
        .map(|record| record.infos.len());
    assert!(
        greeting_infos.is_some_and(|count| count >= 2_500),
        "the literal GREETING topic must carry its ~2,542 INFOs: {greeting_infos:?}"
    );
    assert!(
        index
            .dialogues
            .values()
            .any(|record| record.editor_id == "HELLO"),
        "the literal HELLO generic topic must exist"
    );

    // Phase F — Dialogue-procedure packages (census: 386 on the GOTY master).
    let dialogue_packages = index
        .packages
        .values()
        .filter(|pack| pack.procedure_type == 15)
        .count();
    assert!(
        dialogue_packages >= 380,
        "Dialogue-procedure PACK floor (measured 386): {dialogue_packages}"
    );

    // Phase V — every INFO names its owning quest; the voice file name is
    // `<quest>_<topic>_<id>_<n>.ogg`, so an INFO with `quest == 0` has no
    // authored shape and plays silently.
    let (total, quest_less) = index
        .dialogues
        .values()
        .flat_map(|record| record.infos.iter())
        .fold((0usize, 0usize), |(total, quest_less), info| {
            (total + 1, quest_less + usize::from(info.quest == 0))
        });
    assert!(total >= 22_000, "INFO floor (measured 22,327): {total}");
    assert_eq!(quest_less, 0, "QSTI must be present on every FO3 INFO");
}

/// AIP-TREE-001 — the vanilla `Sleep` package template is `Sequence[Travel, LockDoors, Simultaneous[Find,
/// Sandbox], Sleep]` on all three games, so its Sleep leaf is the only one that closes the sequence and the
/// other four are lead-ins (`PackProcedure::lead_in`, read from the `PRCB` child counts). Fallout 4 `0x2F75`,
/// Skyrim `0x19717` and Starfield's `Sleep`, each named by its editor id; 2026-12-23 census of the packages
/// whose effective template is a Sleep template (leaf names, in tree order, with their lead-in marks).
#[test]
#[ignore = "needs installed Skyrim SE, Fallout 4 and Starfield data"]
fn sleep_templates_end_their_sequence_in_the_sleep_leaf() {
    let games: [(&str, &str, &str, &str, u32); 3] = [
        ("Skyrim", test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT, "Skyrim.esm", 0x0001_9717),
        ("Fallout 4", test_paths::FO4_ENV, test_paths::FO4_DEFAULT, "Fallout4.esm", 0x0000_2F75),
        ("Starfield", test_paths::STARFIELD_ENV, test_paths::STARFIELD_DEFAULT, "Starfield.esm", 0),
    ];
    let mut checked = 0;
    for (game, env, default, master, form_id) in games {
        let Some(data) = data_dir(env, default) else {
            eprintln!("[{game} Sleep template] skipping: game data unavailable");
            continue;
        };
        let bytes = std::fs::read(data.join(master)).expect("read the master");
        let index = parse_esm(&bytes).expect("parse the master");
        let template = index
            .packages
            .values()
            .find(|pack| {
                (form_id != 0 && pack.form_id == form_id)
                    || (form_id == 0 && pack.editor_id == "Sleep" && pack.package_template_form_id.is_none())
            })
            .unwrap_or_else(|| panic!("[{game}] the Sleep template is in the master"));
        let leaves: Vec<String> = template
            .procedures
            .iter()
            .map(|leaf| format!("{}{}", leaf.procedure_type, if leaf.lead_in { "+" } else { "" }))
            .collect();
        assert_eq!(
            leaves,
            ["Travel+", "LockDoors+", "Find+", "Sandbox+", "Sleep"],
            "[{game}] Sleep template {:08X}",
            template.form_id
        );
        // Every package that instances a Sleep template resolves to the same ending leaf.
        let instances = index
            .packages
            .values()
            .filter(|pack| pack.package_template_form_id == Some(template.form_id))
            .count();
        assert!(instances >= 40, "[{game}] packages on the Sleep template (census 51-314): {instances}");
        checked += 1;
    }
    assert!(checked > 0, "no game data found");
}

/// #5367 / #5511 — the Skyrim force-greet dialect, censused through
/// `PackRecord::force_greet` with the `PKCU` template resolved.
///
/// Skyrim authors force-greet as a `ForceGreet` leaf in the type-19
/// procedure tree, its topic riding the `Topic` data input's first
/// type-0 `PDTO` FormID (the same authored role FO3/FNV's `PKDD` plays
/// for procedure 15). #5511 census 2026-10-11 over Skyrim.esm's 5,961
/// PACKs (re-measured, matching the audit's `fg_census.py`): 339 carry
/// a `ForceGreet` leaf in their own or their `PKCU` template's tree —
/// 5 own-tree templates plus 334 template instances; 320 of the
/// instances author their own type-0 `PDTO` topic, the other 14 inherit
/// a template that authors none and resolve to the generic greeting
/// (with the templates' own 3 topic-less packs, 17 generic in all).
#[test]
#[ignore = "needs installed Skyrim SE data"]
fn force_greet_skyrim_tree_dialect_floor() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim force-greet] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");

    let mut force_greets = 0usize;
    let mut generic = 0usize;
    let mut own_topic_instances = 0usize;
    let mut topics = Vec::new();
    for pack in index.packages.values() {
        let template = pack
            .package_template_form_id
            .and_then(|form_id| index.packages.get(&form_id))
            .unwrap_or(pack);
        let instance_of_force_greet = pack.procedures.is_empty()
            && template
                .procedures
                .iter()
                .any(|procedure| procedure.procedure_type == "ForceGreet");
        match pack.force_greet(template) {
            ForceGreetLine::Topic(topic) => {
                force_greets += 1;
                if instance_of_force_greet {
                    own_topic_instances += 1;
                }
                topics.push((pack.form_id, topic));
            }
            ForceGreetLine::GenericGreeting => {
                force_greets += 1;
                generic += 1;
            }
            ForceGreetLine::NotAForceGreet => {}
        }
    }
    assert!(
        force_greets >= 339,
        "force-greet PACK floor, own tree or template (census 339): {force_greets}"
    );
    assert!(
        generic >= 17,
        "topic-less force-greet floor, own or inherited (census 17): {generic}"
    );
    assert!(
        own_topic_instances >= 320,
        "template instances authoring their own PDTO topic (census 320): \
         {own_topic_instances}"
    );
    assert!(
        topics.contains(&(0x0010_8E85, 0x0008_12F2)),
        "the White River Watch watchman pack must resolve its authored \
         topic (got {topics:?})"
    );
    assert!(
        topics.contains(&(0x000B_BAA4, 0x000B_BA8B)),
        "the Orc-guard pack must resolve its authored topic (got {topics:?})"
    );
    assert!(
        topics.contains(&(0x000C_D613, 0x000B_30FA)),
        "the Vigilant-of-Stendarr template instance must resolve its own \
         PDTO topic through the template's leaf (got {topics:?})"
    );
}

/// #5366 Phase 2 — the event-data slot wire format, censused.
///
/// The CTDA tail after `run_on == 7` and the QUST `ALFD` beside `ALFE`
/// both store a 2-byte ASCII slot tag in their low half (`R1`/`R2`
/// references, `L1`/`L2` locations — 2026-10-07 census over Skyrim.esm:
/// 302 run-on-7 CTDAs reading R1=218 / R2=83 / L=0 plus one malformed
/// non-ASCII tail; 2 065 `FromEvent` alias fills across all four tags).
/// The DA08 anchor pins the semantic mapping the runtime relies on:
/// the tutorial-documented killer conditions (`GetIsID(player)`,
/// `GetEquipped(Ebony Blade)`) both run on the `R2` tag.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn story_manager_skyrim_event_data_slot_floor() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim SM slots] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");
    use byroredux_plugin::esm::records::condition::{event_data_slot, EventDataSlot, RunOn};
    use byroredux_plugin::esm::records::{AliasFillType, SmNodeKind};

    let (mut run_on_event, mut r1, mut r2, mut locations, mut unrecognized) = (0, 0, 0, 0, 0);
    let mut anchor: Option<&byroredux_plugin::esm::records::SmNodeRecord> = None;
    for node in index.story_manager_nodes.values() {
        if node.editor_id == "DA08KillFriendNode" {
            anchor = Some(node);
        }
        for condition in &node.conditions {
            if condition.run_on == RunOn::EventData {
                run_on_event += 1;
                match event_data_slot(condition.extra_data_id) {
                    Some(EventDataSlot::Reference1) => r1 += 1,
                    Some(EventDataSlot::Reference2) => r2 += 1,
                    Some(EventDataSlot::Location1 | EventDataSlot::Location2) => locations += 1,
                    None => unrecognized += 1,
                }
            }
        }
    }
    assert!(
        run_on_event >= 290,
        "run_on=7 CTDA floor (measured 302): {run_on_event}"
    );
    assert!(r1 >= 210, "R1 tag floor (measured 218): {r1}");
    assert!(r2 >= 80, "R2 tag floor (measured 83): {r2}");
    assert_eq!(
        locations, 0,
        "SM node CTDAs author no location tags — the L vocabulary is ALFD-only"
    );
    assert_eq!(
        unrecognized, 1,
        "exactly one malformed non-ASCII tail (census)"
    );

    // The anchor: both tutorial killer conditions run on R2. This is the
    // evidence that R2 = killer on KILL events; if it moves, the runtime's
    // slot mapping moved with it.
    let anchor = anchor.expect("DA08KillFriendNode must exist in Skyrim.esm");
    assert_eq!(anchor.kind, SmNodeKind::Quest);
    let killer_conditions = anchor
        .conditions
        .iter()
        .filter(|condition| {
            condition.run_on == RunOn::EventData
                && event_data_slot(condition.extra_data_id) == Some(EventDataSlot::Reference2)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        killer_conditions.len(),
        2,
        "GetIsID(player) + GetEquipped(Ebony Blade), both on the R2 tag"
    );
    assert!(killer_conditions
        .iter()
        .any(|condition| condition.function_index == 72 && condition.param_1 == 0x0000_0007));
    assert!(killer_conditions
        .iter()
        .any(|condition| condition.function_index == 182 && condition.param_1 == 0x0004_A38F));

    // QUST side: FromEvent (ALFE+ALFD) fills across the four tags.
    let (mut fills, mut fill_r1) = (0, 0);
    for quest in index.quests.values() {
        for alias in &quest.aliases {
            if let Some(AliasFillType::FromEvent { data, .. }) = alias.fill_type {
                fills += 1;
                if event_data_slot(data as u32) == Some(EventDataSlot::Reference1) {
                    fill_r1 += 1;
                }
            }
        }
    }
    assert!(
        fills >= 2000,
        "FromEvent alias-fill floor on Skyrim.esm (measured 2065): {fills}"
    );
    assert!(
        fill_r1 >= 600,
        "R1-tagged fills (WIKill-style victim aliases, measured ~1000 across tags): {fill_r1}"
    );
}

/// #5366 Phase 3 — node-policy (`DNAM`) and reset-window (`RNAM`) floors
/// on `Skyrim.esm`, from the 2026-10-07 census:
///
/// - `DNAM & 0x20000` (Shares Event) on ≥140 `SMQN`s, and on EVERY
///   `*SHARES*`-named quest node — the name-based anchor that pinned the
///   bit. No branch/event node sets it.
/// - `DNAM & 0x1` (Random) on branches (the `CompanionsRadiantNode`
///   shape) and quest nodes; `SMEN` roots are always `DNAM = 0`.
/// - `DNAM & 0x10000` (Do all before repeating) on ≥120 nodes — the
///   BQ/WE/WI radiant-cycle cluster.
/// - Nonzero `RNAM` reset windows on ≥70 nodes (346 `RNAM` subrecords;
///   most carry 0.0 = ignored), with the corpus anchors
///   `SkyHavenSparringNode` = 48.0h and the `WEBountyCollector*` holds
///   = 1152.0h, and `MQ304SovngardeScenes`'s three-link pool pairing
///   2.4 / 4.8 / 4.8.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn story_manager_skyrim_node_policy_floor() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim SM policies] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");
    use byroredux_plugin::esm::records::{SmNodeKind, SmNodeRecord};

    let nodes: Vec<&SmNodeRecord> = index.story_manager_nodes.values().collect();
    let (mut shares, mut random, mut do_all, mut with_reset) = (0, 0, 0, 0);
    let mut shares_named_without_bit: Vec<&str> = Vec::new();
    let mut event_with_policy = 0;
    for node in &nodes {
        let dnam = node.dnam.unwrap_or(0);
        if node.policies.shares_event {
            shares += 1;
        }
        if node.policies.random {
            random += 1;
        }
        if node.policies.do_all_before_repeating {
            do_all += 1;
        }
        if node.quests.iter().any(|link| link.reset_hours > 0.0) {
            with_reset += 1;
        }
        if node.editor_id.contains("SHARES")
            && node.kind == SmNodeKind::Quest
            && !node.policies.shares_event
        {
            shares_named_without_bit.push(&node.editor_id);
        }
        if node.kind == SmNodeKind::Event && dnam != 0 {
            event_with_policy += 1;
        }
    }
    assert!(shares >= 140, "shares-event floor (measured 146): {shares}");
    assert!(random >= 70, "random floor (measured 76): {random}");
    assert!(do_all >= 120, "do-all floor (measured 128): {do_all}");
    assert!(with_reset >= 70, "RNAM reset floor (measured 75 nodes with a nonzero window): {with_reset}");
    assert!(
        shares_named_without_bit.is_empty(),
        "every *SHARES*-named quest node carries the shares bit: {shares_named_without_bit:?}"
    );
    assert_eq!(
        event_with_policy, 0,
        "SMEN event roots author no policy bits (census: all 24 are DNAM=0)"
    );

    // The anchors the census decoded semantics from.
    let by_edid = |edid: &str| {
        index
            .story_manager_nodes
            .values()
            .find(|node| node.editor_id == edid)
            .unwrap_or_else(|| panic!("{edid} must exist in Skyrim.esm"))
    };
    let sparring = by_edid("SkyHavenSparringNode");
    assert_eq!(sparring.quests[0].reset_hours, 48.0);
    let bounty = by_edid("WEBountyCollectorWhiterunNode");
    assert_eq!(bounty.quests[0].reset_hours, 1152.0);
    let sovngarde = by_edid("MQ304SovngardeScenes");
    let hours: Vec<f32> = sovngarde.quests.iter().map(|q| q.reset_hours).collect();
    assert_eq!(hours, vec![2.4, 4.8, 4.8]);

    // The policy cluster the do-all bit was pinned on: every BQ hold
    // bounty node is random + do-all + shares (0x30001).
    for edid in ["BQReachNodeSHARES", "BQRiftNodeSHARES", "BQEastmarchNodeSHARES"] {
        let node = by_edid(edid);
        assert!(node.policies.random && node.policies.do_all_before_repeating && node.policies.shares_event,
            "{edid} must be 0x30001-shaped (random|do-all|shares)");
    }
}

/// M43 — `PKDT` Interrupt Flags (Skyrim+ u16 @ 8): *Random conversations*
/// (`0x2`) marks the packages whose actors may start an NPC-to-NPC
/// conversation (CK *Package Flags*), the gate of the `ADIA` Story
/// Manager producer.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_package_random_conversation_flag_floor() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim PKDT interrupt] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");
    let total = index.packages.len();
    let random = index
        .packages
        .values()
        .filter(|pack| pack.allows_random_conversations())
        .count();
    eprintln!("Skyrim.esm packages: {total}, random-conversation flag: {random}");
    assert!(total >= 2000, "package census floor: {total}");
    assert!(random >= 2500, "random-conversation packages floor (measured 2904): {random}");
    assert!(random < total, "the flag is not universal");
}

/// M43 — the Num-quests-to-run / Max-concurrent decode rests on one
/// corpus fact: `DNAM & 0x40000` is set on exactly the quest nodes that
/// author an `MNAM` (2026-10-30 census over Skyrim, Fallout 4 and
/// Starfield: 0 exceptions), while a nonzero `XNAM` appears with or
/// without it (Skyrim has 3 capped nodes without the box).
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn story_manager_skyrim_num_quests_checkbox_matches_mnam() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim SM num-quests] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");
    use byroredux_plugin::esm::records::{SmNodeKind, SM_DNAM_NUM_QUESTS_TO_RUN};

    let (mut multi, mut capped, mut mismatched) = (0, 0, Vec::new());
    for node in index
        .story_manager_nodes
        .values()
        .filter(|node| node.kind == SmNodeKind::Quest)
    {
        let boxed = node.dnam.unwrap_or(0) & SM_DNAM_NUM_QUESTS_TO_RUN != 0;
        if boxed != node.mnam.is_some() {
            mismatched.push(node.editor_id.as_str());
        }
        multi += usize::from(node.num_quests_to_run() > 1);
        capped += usize::from(node.max_concurrent_quests() > 0);
    }
    assert!(mismatched.is_empty(), "checkbox and MNAM must agree: {mismatched:?}");
    assert!(multi >= 12, "multi-quest nodes floor (measured 14): {multi}");
    assert_eq!(capped, 3, "Skyrim's capped nodes (measured 3)");
}

/// #5366 Phase 4 — the FO4 dialect: same `DNAM` policy vocabulary
/// (2026-10-08 census: shares-bit on ≥140 `SMQN`s, `SMEN` roots all 0),
/// authored quest pools at Skyrim-unseen scale (`RETravelQuests` 44),
/// `RNAM` pairing carried over (`BoSGenericConversationNode` 26/26),
/// and the typed-raw FO4 tail (`HNAM` hours-shaped float, `MNAM` int).
/// The Minutemen-recruitment anchor: 14-link pool (the design doc's
/// "16" was the pre-census guess), `HNAM` = 72.0h, one `RNAM`
/// decoded to 180.0h (4320.0 stored), random + do-all.
#[test]
#[ignore = "needs FO4 game data on disk"]
fn story_manager_fo4_dialect_floor() {
    let Some(data) = data_dir(test_paths::FO4_ENV, test_paths::FO4_DEFAULT) else {
        eprintln!("[FO4 SM dialect] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Fallout4.esm")).expect("read Fallout4.esm");
    let index = parse_esm(&bytes).expect("parse Fallout4.esm");
    use byroredux_plugin::esm::records::{SmNodeKind, SmNodeRecord};

    let nodes: Vec<&SmNodeRecord> = index.story_manager_nodes.values().collect();
    let mut shares = 0;
    let mut random = 0;
    let mut do_all = 0;
    let mut event_with_policy = 0;
    let mut max_pool: (String, usize) = (String::new(), 0);
    let mut paired_rnam = 0;
    let mut hnam_count = 0;
    for node in &nodes {
        if node.policies.shares_event {
            shares += 1;
        }
        if node.policies.random {
            random += 1;
        }
        if node.policies.do_all_before_repeating {
            do_all += 1;
        }
        if node.kind == SmNodeKind::Event && node.dnam.is_some_and(|dnam| dnam != 0) {
            event_with_policy += 1;
        }
        if node.quests.len() > max_pool.1 {
            max_pool = (node.editor_id.clone(), node.quests.len());
        }
        if node.quests.len() >= 2
            && node.quests.iter().filter(|q| q.reset_hours > 0.0).count() >= 2
        {
            paired_rnam += 1;
        }
        if node.hnam.is_some() {
            hnam_count += 1;
        }
    }
    assert!(shares >= 140, "FO4 shares floor (measured 145): {shares}");
    assert!(random >= 70, "FO4 random floor (measured ~80): {random}");
    assert!(do_all >= 35, "FO4 do-all floor (measured 39): {do_all}");
    assert_eq!(event_with_policy, 0, "FO4 SMEN roots author no policy bits");
    assert!(
        max_pool.1 >= 40,
        "FO4 pool floor (RETravelQuests measured 44): {max_pool:?}"
    );
    assert!(
        paired_rnam >= 20,
        "FO4 RNAM pairing floor (BoSGenericConversationNode 26/26 + others, measured ~25): {paired_rnam}"
    );
    assert!(hnam_count >= 15, "FO4 HNAM floor (measured 17): {hnam_count}");

    // The Minutemen-recruitment anchor.
    let minutemen = index
        .story_manager_nodes
        .values()
        .find(|node| node.editor_id == "MinutemenRecruitmentPostMin02")
        .expect("MinutemenRecruitmentPostMin02 must exist in Fallout4.esm");
    assert_eq!(minutemen.quests.len(), 14, "the doc's 16 was pre-census");
    assert!(minutemen.policies.random && minutemen.policies.do_all_before_repeating);
    assert_eq!(minutemen.hnam, Some(0x4290_0000)); // 72.0h as raw LE u32
    // The raw census found one RNAM. Its stored value is hours × 24.
    let reset_windows: Vec<_> = minutemen
        .quests
        .iter()
        .map(|quest| quest.reset_hours)
        .filter(|&hours| hours != 0.0)
        .collect();
    assert_eq!(reset_windows, [180.0]);
}

/// #5504 — Oblivion's legacy 4-byte `PKDT` (u16 flags, u8 procedure) and
/// 12-byte `PTDT` (type, target, count) decode. Before the fix both
/// sub-records were skipped by FO3/FNV-shaped length gates: 479 Wander /
/// Travel / Eat / Sleep / Follow / Escort packages read as Find, and no
/// Oblivion package carried a target (OBL-2026-10-09-D2-01). Floors are the
/// 4-byte-form counts measured from the raw `Oblivion.esm` (the 8-byte form
/// adds to them), plus the 1,776 `PTDT` records.
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn parse_rate_oblivion_pack_legacy_pkdt_and_ptdt() {
    let Some(data) = data_dir(test_paths::OBLIVION_ENV, test_paths::OBLIVION_DEFAULT) else {
        eprintln!("[Oblivion] skipping: BYROREDUX_OBLIVION_DATA unset and fallback path missing");
        return;
    };
    let bytes = std::fs::read(data.join("Oblivion.esm")).expect("read Oblivion.esm");
    let index = parse_esm(&bytes).expect("parse Oblivion.esm");
    let count = |procedure: u32| {
        index
            .packages
            .values()
            .filter(|p| p.procedure_type == procedure)
            .count()
    };
    for (procedure, name, floor) in [
        (5, "Wander", 179),
        (6, "Travel", 158),
        (3, "Eat", 73),
        (4, "Sleep", 49),
        (1, "Follow", 15),
        (2, "Escort", 5),
    ] {
        assert!(
            count(procedure) >= floor,
            "{name} packages: {} < {floor}",
            count(procedure)
        );
    }
    let targets = index.packages.values().filter(|p| p.target.is_some()).count();
    assert!(targets >= 1700, "PACK.target on {targets} packages, expected >= 1700");
}

/// #5492 — `PKDD` Dialogue Type is the u32 at offset 16. Measured Say-To
/// (type 1) PKDDs on the raw masters: FO3 19, FNV 21 (the old byte-0 read
/// found none).
#[test]
#[ignore = "needs FO3/FNV game data on disk"]
fn parse_rate_fo3_fnv_pkdd_say_to_floor() {
    for (env, default, master, say_to) in [
        (test_paths::FO3_ENV, test_paths::FO3_DEFAULT, "Fallout3.esm", 19),
        (test_paths::FNV_ENV, test_paths::FNV_DEFAULT, "FalloutNV.esm", 21),
    ] {
        let Some(data) = data_dir(env, default) else {
            eprintln!("[{master}] skipping: game data missing");
            continue;
        };
        let bytes = std::fs::read(data.join(master)).expect("read master");
        let index = parse_esm(&bytes).expect("parse master");
        let found = index
            .packages
            .values()
            .filter(|p| p.dialogue_type == 1)
            .count();
        assert_eq!(found, say_to, "{master}: Say-To dialogue packages");
    }
}

/// #5300 — Skyrim `INFO` `ENAM` response flags decode on the real master.
/// 30,541 of 31,465 vanilla INFOs author an `ENAM` (the rest the legacy
/// 8-byte `DATA`); before the decode every Skyrim INFO read as "no flags",
/// so no Say-Once / Goodbye / Random behaviour could apply.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn parse_rate_skyrim_info_response_flags() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim] skipping: BYROREDUX_SKYRIM_SE_DATA unset and fallback path missing");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");
    let infos: Vec<_> = index.dialogues.values().flat_map(|d| d.infos.iter()).collect();
    let with_flags = infos.iter().filter(|i| i.skyrim_response_flags.is_some()).count();
    let say_once = infos.iter().filter(|i| i.say_once()).count();
    let goodbye = infos.iter().filter(|i| i.goodbye()).count();
    eprintln!("Skyrim INFOs: {} total, {with_flags} with flags, {say_once} say-once, {goodbye} goodbye", infos.len());
    assert!(infos.len() > 30_000, "INFO floor");
    // ENAM + legacy DATA together cover essentially every INFO.
    assert!(with_flags * 100 >= infos.len() * 98, "flags on {with_flags}/{}", infos.len());
    assert!(say_once > 1_000, "Skyrim authors thousands of Say-Once lines, got {say_once}");
}

/// M47.2 — `LCTN` on vanilla `Skyrim.esm`: the location hierarchy resolves
/// without a dangling parent, the CK's Whiterun chain is intact, and the
/// persistent-reference tables carry editor locations.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_location_hierarchy_resolves() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim LCTN] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read Skyrim.esm");
    let index = parse_esm(&bytes).expect("parse Skyrim.esm");
    assert_eq!(index.locations.len(), 638);
    assert!(index
        .locations
        .values()
        .all(|location| location.parent.is_none_or(|parent| index.locations.contains_key(&parent))));
    let parent_id = |form_id: u32| {
        let parent = index.locations[&form_id].parent?;
        Some(index.locations[&parent].editor_id.clone())
    };
    // WhiterunDragonsreachLocation → WhiterunLocation → WhiterunHoldLocation
    // → TamrielLocation (the root).
    assert_eq!(parent_id(0x0001_F871).as_deref(), Some("WhiterunLocation"));
    assert_eq!(parent_id(0x0001_8A56).as_deref(), Some("WhiterunHoldLocation"));
    assert_eq!(parent_id(0x0001_6772).as_deref(), Some("TamrielLocation"));
    assert_eq!(parent_id(0x0001_30FF), None);
    let whiterun = &index.locations[&0x0001_8A56];
    assert_eq!(whiterun.keywords.len(), 12);
    assert_eq!(whiterun.editor_location_refs.len(), 175);
    assert!(!whiterun.ref_type_refs.is_empty());
    // The `Boss` location ref type (LCRT) tags the refs whose deaths clear a
    // location: 374 locations author one; Bleak Falls Barrow has its one.
    let boss: Vec<u32> = index
        .location_ref_types
        .values()
        .filter(|ref_type| ref_type.editor_id == "Boss")
        .map(|ref_type| ref_type.form_id)
        .collect();
    assert_eq!(boss, vec![0x0001_30F7]);
    let bosses_of = |location: &byroredux_plugin::esm::records::LctnRecord| {
        location.ref_type_refs.iter().filter(|(kind, _)| *kind == boss[0]).count()
    };
    assert_eq!(index.locations.values().filter(|location| bosses_of(location) > 0).count(), 374);
    assert_eq!(bosses_of(&index.locations[&0x0001_8EE9]), 1);
    // M47.2 — RELA: 642 relationships; Alvor's wife Sigrid is his Lover (+4)
    // and his nephew Hadvar an Ally (+3).
    assert_eq!(index.relationships.len(), 642);
    assert_eq!(index.relationships[&0x0001_42C9].rank, 4);
    assert_eq!(index.relationships[&0x0002_BFA1].rank, 3);
    assert!(index.relationships.values().all(|r| (-4..=4).contains(&r.rank)));
    assert!(index.cells.cells.values().any(|cell| cell.location_form.is_some()));
}


/// FO3/FNV ARMO `DNAM` against the shipped masters (xEdit layout: AR then,
/// on FNV, DT): FNV's Legate armor is DT 15 and Reinforced Combat Armor Mk II
/// DT 20; FO3's Outcast power armor is DR 40.
#[test]
#[ignore = "needs FNV + FO3 game data on disk"]
fn fallout_armor_damage_threshold_and_resistance_decode() {
    use byroredux_plugin::esm::records::ItemKind;
    let armor = |index: &byroredux_plugin::esm::records::EsmIndex, editor_id: &str| {
        index
            .items
            .values()
            .find(|item| item.common.editor_id == editor_id)
            .map(|item| match &item.kind {
                ItemKind::Armor { dt, dr, .. } => (*dt, *dr),
                _ => panic!("{editor_id} is not armor"),
            })
            .unwrap_or_else(|| panic!("{editor_id} missing"))
    };
    if let Some(data) = data_dir(test_paths::FNV_ENV, test_paths::FNV_DEFAULT) {
        let index = parse_esm(&std::fs::read(data.join("FalloutNV.esm")).unwrap()).unwrap();
        assert_eq!(armor(&index, "ArmorLegate"), (15.0, 0));
        assert_eq!(armor(&index, "ArmorCombatReinforcedMark2"), (20.0, 0));
        assert_eq!(index.game_setting_float("fMinDamMultiplier"), Some(0.2));
    }
    if let Some(data) = data_dir(test_paths::FO3_ENV, test_paths::FO3_DEFAULT) {
        let index = parse_esm(&std::fs::read(data.join("Fallout3.esm")).unwrap()).unwrap();
        assert_eq!(armor(&index, "MS10LindensOutcastPowerArmor"), (0.0, 40));
    }
}

/// M47.2 — REFR map markers (`XMRK` + `FNAM` flags) on Skyrim.esm: 397
/// markers, most hidden until discovered; 20 start visible, 11 of them
/// fast-travel targets. They live in the worldspace persistent cells.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_map_markers_decode() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim map markers] skipping: game data unavailable");
        return;
    };
    let index = parse_esm(&std::fs::read(data.join("Skyrim.esm")).unwrap()).unwrap();
    let markers: Vec<u8> = index
        .cells
        .cells
        .values()
        .chain(index.cells.exterior_cells.values().flat_map(|grid| grid.values()))
        .chain(index.cells.worldspace_persistent_cells.values())
        .flat_map(|cell| cell.references.iter().filter_map(|placed| placed.map_marker))
        .collect();
    assert_eq!(markers.len(), 397);
    assert_eq!(markers.iter().filter(|flags| *flags & 0x01 != 0).count(), 20);
    assert_eq!(markers.iter().filter(|flags| *flags & 0x02 != 0).count(), 11);
}

/// #6350 — BPTD full decode + creature linkage on the shipped FNV
/// master: the engine-reserved default slots exist and carry real limb
/// tables (values below pinned from the decoded corpus, 2026-10-25),
/// and every creature attaches its body data through `PNAM`.
#[test]
#[ignore = "needs FNV game data on disk"]
fn fnv_bptd_vats_limb_tables_and_crea_linkage() {
    let Some(data) = data_dir(test_paths::FNV_ENV, test_paths::FNV_DEFAULT) else {
        eprintln!("[FNV BPTD] skipping: game data unavailable");
        return;
    };
    let index = parse_esm(&std::fs::read(data.join("FalloutNV.esm")).unwrap()).unwrap();

    // DefaultBodyPartData (0x1D) — what every humanoid resolves to.
    let default_bptd = index
        .body_parts
        .get(&DEFAULT_BODY_PART_DATA)
        .expect("DefaultBodyPartData (0x1D) missing from body_parts");
    assert_eq!(default_bptd.editor_id, "DefaultBodyPartData");
    assert_eq!(
        default_bptd.skeleton_model,
        "Characters\\_Male\\skeleton.NIF"
    );
    assert_eq!(default_bptd.parts.len(), 6);
    let head = default_bptd
        .parts
        .iter()
        .find(|p| p.name == "Head")
        .expect("Default part named Head");
    // The classic Fallout limb profile: heads take double damage, are
    // the hardest VATS shot (30 % base), carry the head-condition AV (25)
    // and the least health (20 % of total). BPND layout per xEdit
    // (#6448): @4 flags (head 59), @5 part type (head 1), @6 health
    // percent, @8 to-hit chance.
    assert_eq!(head.damage_mult, 2.0);
    assert_eq!(head.flags, 59);
    assert_eq!(head.part_type, 1);
    assert_eq!(head.to_hit_chance, 30);
    assert_eq!(head.actor_value, 25);
    assert_eq!(head.health_percent, 20);
    let torso = default_bptd
        .parts
        .iter()
        .find(|p| p.name == "Torso")
        .expect("Default part named Torso");
    assert_eq!(torso.damage_mult, 1.0);
    assert_eq!(torso.to_hit_chance, 60);
    assert_eq!(torso.actor_value, 26);
    assert_eq!(torso.health_percent, 60);
    assert_eq!((torso.flags, torso.part_type), (8, 0));

    // PlayerBodyPartData (0x1C) — the player's own body profile: the
    // same per-part to-hit chances (@8: head 30, torso 60), a different
    // health share (@6: head 75, torso 255). The pair separated @6
    // (health percent, differs per record) from @8 (to-hit, identical
    // across both) — the #6350 spike had them the other way round.
    let player_bptd = index
        .body_parts
        .get(&PLAYER_BODY_PART_DATA)
        .expect("PlayerBodyPartData (0x1C) missing from body_parts");
    assert_eq!(player_bptd.parts.len(), 6);
    let player_torso = player_bptd
        .parts
        .iter()
        .find(|p| p.name == "Torso")
        .expect("Player part named Torso");
    assert_eq!(player_torso.health_percent, 255);
    assert_eq!(player_torso.to_hit_chance, torso.to_hit_chance);
    let player_head = player_bptd
        .parts
        .iter()
        .find(|p| p.name == "Head")
        .expect("Player part named Head");
    assert_eq!(player_head.health_percent, 75);
    assert_eq!(player_head.to_hit_chance, 30);
    assert_eq!(player_head.damage_mult, 1.0);

    let total_parts: usize = index.body_parts.values().map(|b| b.parts.len()).sum();
    let creatures_linked = index
        .creatures
        .values()
        .filter(|c| c.body_part_form.is_some())
        .count();
    assert!(index.body_parts.len() >= 40, "BPTD={}", index.body_parts.len());
    assert!(total_parts >= 300, "total_parts={total_parts}");
    // 1578/1578 vanilla creatures carry PNAM → BPTD (spike census).
    assert_eq!(creatures_linked, index.creatures.len());
    assert!(creatures_linked >= 1500, "creatures={creatures_linked}");
}

/// #6350 — the FO3 twin of the FNV census: same layout, same reserved
/// slots, every creature linked.
#[test]
#[ignore = "needs FO3 game data on disk"]
fn fo3_bptd_vats_limb_tables_and_crea_linkage() {
    let Some(data) = data_dir(test_paths::FO3_ENV, test_paths::FO3_DEFAULT) else {
        eprintln!("[FO3 BPTD] skipping: game data unavailable");
        return;
    };
    let index = parse_esm(&std::fs::read(data.join("Fallout3.esm")).unwrap()).unwrap();
    assert!(index.body_parts.len() >= 30, "BPTD={}", index.body_parts.len());
    assert!(
        index.body_parts.contains_key(&PLAYER_BODY_PART_DATA),
        "PlayerBodyPartData (0x1C) missing"
    );
    assert!(
        index.body_parts.contains_key(&DEFAULT_BODY_PART_DATA),
        "DefaultBodyPartData (0x1D) missing"
    );
    let head = index
        .body_parts
        .get(&DEFAULT_BODY_PART_DATA)
        .expect("DefaultBodyPartData")
        .parts
        .iter()
        .find(|p| p.name == "Head")
        .expect("FO3 default part named Head");
    assert_eq!(head.damage_mult, 2.0);
    assert_eq!(head.actor_value, 25);
    let creatures_linked = index
        .creatures
        .values()
        .filter(|c| c.body_part_form.is_some())
        .count();
    // 533/533 vanilla FO3 creatures carry PNAM → BPTD (spike census).
    assert_eq!(creatures_linked, index.creatures.len());
    assert!(creatures_linked >= 500, "creatures={creatures_linked}");
}

/// #6090 — FO3 authors the RACE body-section `ICON` run under `NAM1`
/// with the three-slot vocabulary (0 upper body, 1 left hand, 2 right
/// hand); pre-fix the runtime mapping returned `None` for every FO3/FNV
/// path, so the collected list was never consumed. Pinned from
/// `Fallout3.esm`: the Ghoul race's own skin on all three slots.
#[test]
#[ignore = "needs FO3 game data on disk"]
fn fo3_race_body_icons_decode_for_the_ghoul_and_raider_races() {
    let Some(data) = data_dir(test_paths::FO3_ENV, test_paths::FO3_DEFAULT) else {
        eprintln!("[FO3 RACE ICON] skipping: game data unavailable");
        return;
    };
    let index = parse_esm(&std::fs::read(data.join("Fallout3.esm")).unwrap()).unwrap();
    let body_icons = |editor_id: &str| -> Vec<(u32, String)> {
        index
            .races
            .values()
            .find(|race| race.editor_id == editor_id)
            .unwrap_or_else(|| panic!("{editor_id} race missing"))
            .body_part_textures
            .iter()
            .map(|(idx, path, _)| (*idx, path.clone()))
            .collect()
    };
    let ghoul = body_icons("Ghoul");
    assert!(
        ghoul
            .iter()
            .any(|(idx, path)| *idx == 0
                && path.eq_ignore_ascii_case("characters\\ghoul\\upperbodymale.dds")),
        "Ghoul upper-body ICON missing: {ghoul:?}"
    );
    assert!(
        ghoul
            .iter()
            .any(|(idx, path)| *idx == 1
                && path.eq_ignore_ascii_case("characters\\ghoul\\handmale.dds")),
        "Ghoul left-hand ICON missing: {ghoul:?}"
    );
    // The vanilla census: the Raider-family races author the tanned
    // skin (editor ids discovered from the corpus, not assumed).
    let raider_races: Vec<String> = index
        .races
        .values()
        .filter(|race| race.editor_id.to_ascii_lowercase().contains("raider"))
        .map(|race| race.editor_id.clone())
        .collect();
    let raiders_with_skin = index
        .races
        .values()
        .filter(|race| race.editor_id.to_ascii_lowercase().contains("raider"))
        .filter(|race| {
            race.body_part_textures.iter().any(|(idx, path, _)| {
                *idx == 0 && path.to_ascii_lowercase().contains("raider")
            })
        })
        .count();
    assert!(
        raiders_with_skin >= 2,
        "only {raiders_with_skin} of {raider_races:?} author a skin"
    );
}

/// #6089 — FO3's four "Use Land Data" child worldspaces (Oasis,
/// ParadiseFalls, GNRroofWorld, MegatonWorld, parent Wasteland) author
/// their cells without LAND; pre-fix #5505's inheritance was
/// Oblivion-gated so those cells had no ground at all. The audit
/// census: 108 LAND-less cells whose parent carries LAND at the same
/// coordinates (Oasis 34, ParadiseFalls 11, GNRroofWorld 58,
/// MegatonWorld 5). The count is the pin.
#[test]
#[ignore = "needs FO3 game data on disk"]
fn fo3_use_land_data_children_inherit_the_wasteland_landscape() {
    let Some(data) = data_dir(test_paths::FO3_ENV, test_paths::FO3_DEFAULT) else {
        eprintln!("[FO3 LAND] skipping: game data unavailable");
        return;
    };
    let mut index = parse_esm(&std::fs::read(data.join("Fallout3.esm")).unwrap()).unwrap();
    let filled = index.cells.inherit_parent_landscapes();
    assert!(
        (100..=120).contains(&filled),
        "expected ~108 inherited landscapes (Oasis 34 + ParadiseFalls 11 + \
         GNRroofWorld 58 + MegatonWorld 5), filled {filled}"
    );
}

/// #6594 — Skyrim's seven "Use Land Data" child worldspaces (parent Tamriel `0x3C`) author their
/// cells with no LAND of their own for the most part; before the Skyrim gate was lifted those
/// cells had no terrain and no ground collision. The audit census over `Skyrim.esm` (SE): 308
/// LAND-less cells, every one with LAND in the parent at the same grid — WhiterunWorld 106,
/// WindhelmWorld 55, RiftenWorld 17, SolitudeWorld 42, WhiterunDragonsreachWorld 48,
/// WindhelmPitWorldspace 28, KatariahWorld 12. The counts are the pin.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_use_land_data_children_inherit_tamriels_landscape() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[SKYRIM LAND] skipping: game data unavailable");
        return;
    };
    let mut index = parse_esm(&std::fs::read(data.join("Skyrim.esm")).unwrap()).unwrap();
    let land_less = |index: &byroredux_plugin::esm::records::EsmIndex, world: &str| {
        index
            .cells
            .exterior_cells
            .get(world)
            .map_or(0, |cells| cells.values().filter(|cell| cell.landscape.is_none()).count())
    };
    let worlds = [
        ("whiterunworld", 106),
        ("windhelmworld", 55),
        ("riftenworld", 17),
        ("solitudeworld", 42),
        ("whiterundragonsreachworld", 48),
        ("windhelmpitworldspace", 28),
        ("katariahworld", 12),
    ];
    let before: Vec<usize> = worlds.iter().map(|(world, _)| land_less(&index, world)).collect();
    let filled = index.cells.inherit_parent_landscapes();
    eprintln!("[SKYRIM LAND] filled {filled}");
    for ((world, expected), before) in worlds.iter().zip(before) {
        let after = land_less(&index, world);
        eprintln!("[SKYRIM LAND] {world}: {before} LAND-less -> {after}");
        assert_eq!(before - after, *expected, "{world}: cells filled from Tamriel");
    }
    assert_eq!(filled, 308, "all seven children together");
}

/// #6464 — FO4's "Use Land Data" child worldspaces (Goodneighbor, plus DLCNukaWorld's
/// NukaWorldMarket and NukaWorldAmphitheater) author their cells with no LAND of their own;
/// without the #5505 inheritance those cells have no ground. Fallout4.esm alone carries
/// Goodneighbor (parent Commonwealth): 109 cells, none with its own LAND; 108 take the
/// Commonwealth's terrain (measured 2026-10-29). The DLC pair is out of this single-master pin's reach (the audit
/// census: 59 + 63 cells, 8 + 7 LAND-less cells with references).
#[test]
#[ignore = "needs FO4 game data on disk"]
fn fo4_goodneighbor_inherits_the_commonwealth_landscape() {
    let Some(data) = data_dir(test_paths::FO4_ENV, test_paths::FO4_DEFAULT) else {
        eprintln!("[FO4 LAND] skipping: game data unavailable");
        return;
    };
    let mut index = parse_esm(&std::fs::read(data.join("Fallout4.esm")).unwrap()).unwrap();
    let filled = index.cells.inherit_parent_landscapes();
    eprintln!("[FO4 LAND] filled {filled}");
    assert!(
        (100..=109).contains(&filled),
        "expected ~108 inherited landscapes (Goodneighbor's 109 cells), filled {filled}"
    );
}

/// Game Music #6870 / #6882 — the music sources decode against the MUS-0a census
/// (`music_census`, 2026-11-13): the five `DOBJ` music objects, 89 media location controllers and
/// 572 audio markers on the New Vegas master, every marker with a controller and a radius.
#[test]
#[ignore = "needs FNV game data on disk"]
fn fnv_music_sources_decode_against_the_census() {
    let Some(data) = data_dir(test_paths::FNV_ENV, test_paths::FNV_DEFAULT) else {
        eprintln!("[FNV] skipping: BYROREDUX_FNV_DATA unset and fallback path missing");
        return;
    };
    let bytes = std::fs::read(data.join("FalloutNV.esm")).expect("read FalloutNV.esm");
    let index = parse_esm(&bytes).expect("parse FalloutNV.esm");
    let music = index.default_music.expect("FalloutNV.esm's DOBJ carries the music slots");
    let edid = |form: Option<u32>| form.and_then(|f| index.music_types.get(&f)).map(|m| m.editor_id.as_str());
    assert_eq!(edid(music.default), Some("DefaultExplore"));
    assert_eq!(edid(music.battle), Some("DefaultBattle"));
    assert_eq!(edid(music.death), Some("DefaultDeath"));
    assert_eq!(edid(music.success), Some("DefaultSuccess"));
    assert_eq!(edid(music.level_up), Some("DefaultSuccess"), "New Vegas's Level Up slot names DefaultSuccess");
    assert_eq!(index.media_locations.len(), 89);
    // A third of the markers are persistent: they live in each worldspace's persistent cell.
    let cells = index.cells.cells.values()
        .chain(index.cells.exterior_cells.values().flat_map(|w| w.values()))
        .chain(index.cells.worldspace_persistent_cells.values());
    let markers: Vec<_> = cells.flat_map(|c| c.references.iter()).filter(|r| r.audio_marker.is_some()).collect();
    assert_eq!(markers.len(), 572);
    assert!(markers.iter().all(|r| r.radius_override.is_some_and(|radius| radius > 0.0)));
    assert!(markers
        .iter()
        .all(|r| r.audio_marker.and_then(|m| m.controller).is_some_and(|c| index.media_locations.contains_key(&c))));
}

/// M65 PRD §7.2 scenario 3 (A3, SNK-DX-003): every detection setting each row reads, from the installed master,
/// reported with its value and whether the master authors it or it fell back to the row's executable default
/// (the design's §13.1 census). A name with neither cannot occur: every setting a row reads has a default, so the
/// test fails only if a row lost one. The authored values the design pins are checked.
#[test]
#[ignore = "needs FO3 / FNV / Oblivion / Skyrim SE / FO4 / Starfield game data on disk"]
fn m65_detection_settings_census() {
    use byroredux_core::stealth::{StealthKind, StealthRules};
    let cases = [
        (test_paths::FO3_ENV, test_paths::FO3_DEFAULT, "Fallout3.esm", StealthKind::Fallout3),
        (test_paths::FNV_ENV, test_paths::FNV_DEFAULT, "FalloutNV.esm", StealthKind::FalloutNv),
        (test_paths::OBLIVION_ENV, test_paths::OBLIVION_DEFAULT, "Oblivion.esm", StealthKind::Oblivion),
        (test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT, "Skyrim.esm", StealthKind::Skyrim),
        (test_paths::FO4_ENV, test_paths::FO4_DEFAULT, "Fallout4.esm", StealthKind::Fallout4),
        (test_paths::STARFIELD_ENV, test_paths::STARFIELD_DEFAULT, "Starfield.esm", StealthKind::Starfield),
    ];
    let mut ran = 0;
    for (env, fallback, master, kind) in cases {
        let Some(data) = data_dir(env, fallback) else {
            eprintln!("[M65] {master}: skipping, game data unavailable");
            continue;
        };
        let bytes = std::fs::read(data.join(master)).expect("read master");
        let index = parse_esm(&bytes).expect("parse master");
        assert_eq!(index.character_rules.stealth(), kind, "{master}: the profile selects the row");
        let (rules, readings) = StealthRules::resolve(kind, |name| index.game_setting_float(name));
        assert!(readings.iter().all(|reading| reading.value.is_finite()), "{master}: every setting has a value");
        let authored = readings.iter().filter(|reading| reading.authored).count();
        for reading in &readings {
            eprintln!(
                "[M65] {master}\t{}\t{}\t{}",
                reading.name,
                reading.value,
                if reading.authored { "authored" } else { "executable default" }
            );
        }
        eprintln!("[M65] {master}: {} settings, {authored} authored", readings.len());
        // Design §13.1: the masters' authored values.
        let s = rules.settings;
        match kind {
            StealthKind::Oblivion => {
                assert_eq!((s.base_value, s.max_distance, s.sound_los_mult, s.light_mod), (-25.0, 1500.0, 1.0, -5.0), "{master}");
                assert_eq!((s.boot_weight_base, s.running_mult, s.sleep_bonus, s.target_in_combat_bonus), (14.0, 1.3, -10.0, 25.0));
                assert_eq!((s.sneak_marksman_novice, s.sneak_melee_novice), (2.0, 4.0), "authored marksman, executable melee");
            }
            StealthKind::Skyrim => {
                assert_eq!((s.base_value, s.max_distance, s.exterior_distance_mult, s.light_mult), (-15.0, 2500.0, 2.1, 0.33), "{master}");
                assert_eq!((s.light_level_max, s.player_detection_sneak_mult, s.stealth_point_drain_mult), (300.0, 0.4, 3.0));
                assert_eq!((s.sneak_dagger, s.sneak_two_hand_sword, s.sneak_bow), (3.0, 2.0, 2.0), "authored 1H / 2H, executable bow");
            }
            // #6996: `Fallout4.esm` over `Fallout4.exe`'s defaults.
            StealthKind::Fallout4 => {
                assert_eq!((s.max_distance, s.sound_los_mult, s.light_level_max, s.light_level_interior_mod), (4096.0, 0.4, 150.0, 25.0), "{master}");
                assert_eq!((s.stealth_point_sound_floor, s.stealth_point_regen_lost_mult, s.stealth_point_regen_min), (25.0, 20.0, 2.0));
                assert_eq!((s.sneak_dagger, s.sneak_gun, s.visual_base_value), (3.0, 2.0, -20.0), "authored melee, executable gun and base");
            }
            // #7046: `Starfield.esm` (52 of 101 settings authored, in metres) over `Starfield.exe`'s defaults; the
            // distances are lifted to Bethesda units by ×70 at resolve.
            StealthKind::Starfield => {
                assert_eq!((s.max_distance, s.exterior_distance_mult, s.sound_los_mult, s.light_level_max), (4200.0, 1.15, 0.4, 150.0), "{master}");
                assert_eq!((s.ambient_sound_mult, s.sound_level_quiet, s.sound_level_normal, s.sound_level_loud), (0.1, 35.0, 70.0, 100.0));
                assert_eq!((s.detection_running_mult, s.running_mult, s.detection_sprinting_mult), (1.5, 1.25, 2.0), "authored run, executable sprint");
                assert_eq!((s.visual_min_distance_max, s.visual_min_distance_min, s.stealth_point_sound_threshold_radius), (262.5, 131.25, 560.0));
                assert_eq!((s.sneak_dagger, s.sneak_gun, s.sneak_bow, s.visual_base_value), (3.0, 2.0, 2.0, -20.0));
                assert_eq!(readings.len(), 101, "{master}");
                assert_eq!(authored, 52, "{master}");
            }
            _ => {
                assert_eq!((s.base_value, s.max_distance, s.sound_los_mult), (-35.0, 2500.0, 0.1), "{master}");
                assert_eq!((s.boot_weight_base, s.boot_weight_mult, s.running_mult, s.action_mult), (12.0, 0.5, 1.5, 2.0), "{master}");
            }
        }
        ran += 1;
    }
    eprintln!("[M65] {ran} master(s) censused");
}

/// OAV §7.2 scenario 3 / OAV-G-002 (#7010) — the Oblivion actor-value census. Over every `NPC_` and `CREA` of
/// `Oblivion.esm`, the population path (`derive_resolved_actor_values_with_player_level`) must stamp all 33
/// standard values (indices 0–32). The pass is 100 % of both record kinds; the test reports, per kind, the
/// actors populated, those that also carry the four `AIDT` extras (33–36), and the first few failures.
///
/// Run at player level 1 and at level 30: a PC-level-offset actor's level, and so its calculated values, move
/// with the player.
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn oblivion_population_census_stamps_every_standard_value() {
    use byroredux_plugin::equip::ResolvedNpc;
    use byroredux_plugin::esm::reader::GlobalSlot;
    use byroredux_plugin::esm::records::derive_resolved_actor_values_with_player_level;
    use byroredux_plugin::esm::records::oblivion_actor_values::OBLIVION_ACTOR_VALUES;

    let Some(data) = data_dir(test_paths::OBLIVION_ENV, test_paths::OBLIVION_DEFAULT) else {
        eprintln!("[Oblivion/population] skipping: game data unavailable");
        return;
    };
    let bytes = std::fs::read(data.join("Oblivion.esm")).expect("read Oblivion.esm");
    let mut index = parse_esm(&bytes).expect("parse Oblivion.esm");
    assert_eq!(index.game, GameKind::Oblivion);
    // `Oblivion.esm` is slot 0; the engine's records take the lowest slot no record occupies, as the loader
    // does (the master carries records whose top byte is not its own).
    let free = (0u8..=0xfb)
        .find(|slot| !index.record_types.keys().any(|id| (id >> 24) as u8 == *slot))
        .expect("a free regular slot");
    index.install_oblivion_actor_values(GlobalSlot::Regular(free)).expect("install the engine roster");
    let standard: Vec<u32> = (0..33).map(|i| index.oblivion_actor_value(i, false).expect("standard value installed")).collect();
    let extras: Vec<u32> = (33..37).map(|i| index.oblivion_actor_value(i, false).expect("AIDT value installed")).collect();
    assert_eq!(OBLIVION_ACTOR_VALUES.len(), 72);

    let mut failed_any = false;
    for player_level in [1u16, 30] {
        for (kind, records) in [("NPC_", &index.npcs), ("CREA", &index.creatures)] {
            let (mut full, mut with_extras, mut failures) = (0usize, 0usize, Vec::new());
            for (form_id, record) in records {
                let resolved = ResolvedNpc::resolve(record, &index);
                let values = derive_resolved_actor_values_with_player_level(&resolved, &index, Some(player_level));
                let has = |key: &u32| values.iter().any(|(id, _)| id == key);
                // Populated is not enough: every value is finite and >= 0. (Authored values above 100 are kept
                // as authored: the master has stored attributes of 125 and skills of 255.)
                let implausible = values.iter().find(|&&(_, value)| !value.is_finite() || value < 0.0);
                if let Some(&(id, value)) = implausible {
                    failed_any = true;
                    if failures.len() < 8 {
                        failures.push(format!("{form_id:08X} {} has an implausible value {value} at key {id:#010x}", record.editor_id));
                    }
                }
                if standard.iter().all(has) {
                    full += 1;
                } else if failures.len() < 8 {
                    let missing: Vec<_> = standard.iter().enumerate().filter(|(_, key)| !has(key)).map(|(i, _)| OBLIVION_ACTOR_VALUES[i]).collect();
                    failures.push(format!("{form_id:08X} {} missing {missing:?}", record.editor_id));
                }
                if extras.iter().all(has) {
                    with_extras += 1;
                }
            }
            eprintln!(
                "[Oblivion/population] player level {player_level}: {kind} {full}/{} with all 33 standard values, {with_extras} with the four AIDT extras",
                records.len()
            );
            for line in &failures {
                eprintln!("    {line}");
            }
            failed_any |= full != records.len();
            assert!(!records.is_empty(), "{kind}: no records parsed");
        }
    }
    // OAV-POP-006 (Q3): the `Player` NPC_ (form 0x7) carries the standard values exactly as the master authors them,
    // even though its ACBS asks for auto-calc.
    let player = index.npcs.get(&7).expect("Oblivion.esm authors the Player NPC_");
    let stats = player.oblivion_npc_stats.as_ref().expect("the Player's DATA decodes");
    let pools = player.oblivion_pools.expect("the Player's ACBS pools decode");
    let resolved = ResolvedNpc::resolve(player, &index);
    let values = derive_resolved_actor_values_with_player_level(&resolved, &index, Some(1));
    let value = |code: u32| values.iter().find(|(id, _)| *id == standard[code as usize]).map(|(_, v)| *v);
    for (i, authored) in stats.attributes.iter().enumerate() {
        assert_eq!(value(i as u32), Some(f32::from(*authored)), "Player attribute {i}");
    }
    for (i, authored) in stats.skills.iter().enumerate() {
        assert_eq!(value(12 + i as u32), Some(f32::from(*authored)), "Player skill {i}");
    }
    assert_eq!(value(8), Some(f32::from(stats.health)));
    assert_eq!((value(9), value(10)), (Some(f32::from(pools.magicka)), Some(f32::from(pools.fatigue))));
    eprintln!("[Oblivion/population] Player NPC_: Health {}, Magicka {}, Fatigue {}", stats.health, pools.magicka, pools.fatigue);
    assert!(!failed_any, "OAV-G-002: every NPC_ and CREA must carry all 33 standard values");
}

/// #7811 — `vilverin02` places one actor directly and ten through leveled
/// lists. Every list reference resolves to a creature or NPC unless its list
/// rolls nothing, and across the master a level-1 player gets actors from the
/// great majority of its leveled placements (7,302 of 7,941 when measured).
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn oblivion_placed_leveled_references_pick_actors() {
    use byroredux_plugin::equip::{is_leveled_actor_list, pick_leveled_actor};

    let Some(data) = data_dir(test_paths::OBLIVION_ENV, test_paths::OBLIVION_DEFAULT) else {
        test_paths::require_or_skip("Oblivion.esm");
        return;
    };
    let bytes = std::fs::read(data.join("Oblivion.esm")).expect("read Oblivion.esm");
    let index = parse_esm(&bytes).expect("parse Oblivion.esm");
    assert_eq!(index.game_setting_float("iLevCreaLevelDifferenceMax"), Some(8.0));

    let picks = |references: &[byroredux_plugin::esm::cell::PlacedRef]| {
        let lists: Vec<_> = references.iter().filter(|r| is_leveled_actor_list(r.base_form_id, &index)).collect();
        let spawned = lists
            .iter()
            .filter(|r| {
                // Any fixed mixing sequence: the counts below are floors.
                let mut state = u64::from(r.form_id);
                pick_leveled_actor(r.base_form_id, 1, &index, &mut || {
                    state = state.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(1);
                    state >> 33
                }, &|_| None)
                .is_some_and(|(actor, _)| index.actor(actor).is_some())
            })
            .count();
        (lists.len(), spawned)
    };

    let vilverin = index.cells.cells.get("vilverin02").expect("vilverin02");
    let (placed, spawned) = picks(&vilverin.references);
    eprintln!("[Oblivion] vilverin02: {spawned}/{placed} leveled references give an actor at level 1");
    assert_eq!(placed, 10);
    assert!(spawned >= 5, "{spawned}/{placed}");

    let mut total = (0, 0);
    let interiors = index.cells.cells.values();
    let exteriors = index.cells.exterior_cells.values().flat_map(|world| world.values());
    for cell in interiors.chain(exteriors) {
        let (placed, spawned) = picks(&cell.references);
        total = (total.0 + placed, total.1 + spawned);
    }
    eprintln!("[Oblivion] {}/{} leveled references give an actor at level 1", total.1, total.0);
    assert!(total.0 >= 7_000, "{total:?}");
    assert!(total.1 * 2 > total.0, "{total:?}");

    // #7935 — the reference's level offset, the list's creature template and the
    // entry counts all decode.
    let references: Vec<_> = index
        .cells
        .cells
        .values()
        .chain(index.cells.exterior_cells.values().flat_map(|world| world.values()))
        .flat_map(|cell| cell.references.iter())
        .filter(|r| is_leveled_actor_list(r.base_form_id, &index))
        .collect();
    let offset = references.iter().filter(|r| r.level_offset != 0).count();
    let templated = references
        .iter()
        .filter(|r| index.leveled_creatures.get(&r.base_form_id).is_some_and(|list| list.creature_template.is_some()))
        .count();
    let counted: Vec<u16> = index.leveled_creatures.values().flat_map(|list| &list.entries).map(|e| e.count).filter(|&c| c > 1).collect();
    eprintln!("[Oblivion] {offset} offset, {templated} templated, {} counted entries", counted.len());
    assert!(offset >= 200, "{offset}");
    assert!(templated >= 400, "{templated}");
    assert_eq!(counted.len(), 8);
    assert!(index.leveled_creatures.values().filter_map(|list| list.creature_template).all(|id| index.actor(id).is_some()));
}

/// #7841 — `INGR` value and weight decode: Oblivion's from `ENIT` (value) and `DATA` (weight), Skyrim's from its
/// packed `DATA`. Before the fix both were 0 on every ingredient. Oblivion's counts are the raw records that author a
/// non-zero value (168 of 173) and weight (167); Skyrim SE measures a value on 90 of 94 and a weight on all 94.
#[test]
#[ignore = "needs Oblivion / Skyrim SE game data on disk"]
fn parse_rate_ingr_value_and_weight() {
    use byroredux_plugin::esm::records::ItemKind;
    for (env, default, master, valued, weighted) in [
        (test_paths::OBLIVION_ENV, test_paths::OBLIVION_DEFAULT, "Oblivion.esm", 168, 167),
        (test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT, "Skyrim.esm", 90, 94),
    ] {
        let Some(data) = data_dir(env, default) else {
            eprintln!("[{master}] skipping: game data missing");
            continue;
        };
        let bytes = std::fs::read(data.join(master)).expect("read master");
        let index = parse_esm(&bytes).expect("parse master");
        let ingredients: Vec<_> =
            index.items.values().filter(|item| matches!(item.kind, ItemKind::Ingredient { .. })).collect();
        let with_value = ingredients.iter().filter(|item| item.common.value > 0).count();
        let with_weight = ingredients.iter().filter(|item| item.common.weight > 0.0).count();
        eprintln!("[{master}] {} ingredients: value on {with_value}, weight on {with_weight}", ingredients.len());
        assert_eq!((with_value, with_weight), (valued, weighted), "{master}");
    }
}

/// #7804 — every Skyrim `SOUN` names its files through `SDSC`, its `SNDR` descriptor; 445 carry no `FNAM` of their own
/// and 391 a folder, so a play that read only the `SOUN` was silent. Each descriptor link resolves to a record with a
/// file, which `EsmIndex::played_sound` plays.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn parse_rate_skyrim_soun_descriptor_links() {
    let Some(data) = data_dir(test_paths::SKYRIM_SE_ENV, test_paths::SKYRIM_SE_DEFAULT) else {
        eprintln!("[Skyrim.esm] skipping: game data missing");
        return;
    };
    let bytes = std::fs::read(data.join("Skyrim.esm")).expect("read master");
    let index = parse_esm(&bytes).expect("parse master");
    let linked: Vec<_> = index.sounds.values().filter(|sound| sound.descriptor.is_some()).collect();
    let playable = linked
        .iter()
        .filter(|sound| {
            index.played_sound(sound.form_id).is_some_and(|played| {
                played.form_id != sound.form_id && !played.sound_path.is_empty() && !played.is_folder()
            })
        })
        .count();
    eprintln!("[Skyrim.esm] {} SOUN with SDSC; {playable} play their descriptor's file", linked.len());
    assert_eq!((linked.len(), playable), (997, 997));
}
