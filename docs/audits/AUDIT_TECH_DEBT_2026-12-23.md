# Tech-Debt Audit — 2026-12-23

**HEAD**: 77087f049 (equal to `origin/main` when the audit finished) · **Baseline**: `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (HEAD b83efe25f; 255 commits since) · **Audited**: all 9 dimensions, delta-first, `--depth deep` · **Unchanged since baseline (skimmed)**: none (every dimension's paths have commits; Dim 5 came out clean)

Run against a frozen detached worktree at 77087f049, because the shared checkout was dirty and other sessions were committing to it during the run. No Cargo, engine or smoke script was run: the audit is static, and `/mnt/data` was at 99 % full. The Clippy, unused-dependency and test state comes from CI: run 51363075769 (built 725cd9ea8) and run 51421316838 (built 77087f049, finished as a failure), whose failed-job logs were read. Everything else is `git log`, grep, reading and small scratch scanners. Two behavioural claims (TD2-01's unbounded precision and TD2-02's INI directory) were read from the source, not run; TD2-02's directory fact was also checked against the installed Fallout: New Vegas tree.

## Executive Summary

**36 findings: 0 CRITICAL, 0 HIGH, 2 MEDIUM, 34 LOW.** Three are regressions or partial fixes of 2026-12-09 issues (TD2-08 of #7973, TD8-02 of #8002, TD3-06 of #7990). The rest are new.

| Dimension | MEDIUM | LOW |
|---|---:|---:|
| 1 Complexity | 0 | 3 |
| 2 Duplication | 2 | 6 |
| 3 Stale docs and comments | 0 | 7 |
| 4 Audit-finding rot | 0 | 5 |
| 5 Stale markers | 0 | 0 |
| 6 Stubs and placeholders | 0 | 1 |
| 7 Magic numbers | 0 | 3 |
| 8 Dead code and cruft | 0 | 4 |
| 9 Test hygiene | 0 | 5 |

- **`main` CI has been red for eight days, and five independent causes are why (TD9-01 to TD9-05).** The last green CI run is bbec28bfb (2026-12-15). Of the 72 runs since, 66 failed and 5 were cancelled. At 77087f049 three jobs fail (`Test + lock-order detector`, `Clippy + feature gates`, `Text-source integrity`):
  - **TD9-01:** an sdk test, failing since the commit that added it (e7ae0d915, 2026-12-16), acknowledged in a later commit message and never filed.
  - **TD9-02:** `SleepSurface` has the `inspect` derive but no debug-server registration.
  - **TD9-03:** a scripting test holds an `AnimationPlayer` guard while reading `AnimationStack`, which the lock-order detector aborts.
  - **TD9-04:** the Skyrim rules row ships `FurnitureOwnership::Open /* TEMP_AB */`, which fails one core test and six bin tests.
  - **TD9-05:** a test-doc splice in `cloud_noise/metrics.rs`.

  All five are trivial and none is a production defect, so they stay LOW under the severity table, but each hid behind the one before it. They are the same class as #8010 / #8011 from the last report: a change verified with `-p byroredux --bin byroredux` only. Put them first. The non-blocking `--all-targets` clippy lane is also red (19 lints in five crates, TD8-04); the blocking clippy step is green.
- **Two MEDIUM duplications, each a second copy missing the first copy's guard.**
  - **TD2-01:** the native-UI MCM slider formatter lacks the `{N}` decimals cap (6) that the scripting formatter has. The format string is mod-authored, so `{4000000000}` asks `format!` for that many digits on every draw.
  - **TD2-02:** `hud.rs::parse_hud_color_ini` hand-rolls the INI read beside `game_ini::{read_default_ini, ini_f32}`. It looks for `Fallout_default.ini` in `Data/`, but the file sits in the install root (checked on the installed FNV tree), so it never finds the file and returns its hard-coded default (26, 255, 128). It also lacks the finite-number check of #6929.
- **Size is stable.** One file is over 2000 production lines, `shader_constants_data.rs` (3925, a data table, not filed). The `combat.rs` split (#7969) held: the largest child is 527 lines. `asset_provider/material/merge.rs` is 1983, 17 under the line (TD1-01). `plugin/esm/cell/index.rs` grew 297 lines from Memory Residency Phase 6 and is the fastest grower, still 389 lines short.
- **Dead-code growth is one cause.** All 12 new `allow(dead_code)` sites (52 to 64) are the gait and transition systems, which #8002's fix wired and scheduled but nothing feeds (TD8-02, producers tracked by open #7438). Two more uncompiled files, `systems/rnd2.rs` and `components/treetype.rs`, are the same class as #8002 two weeks later (TD8-01). Propose the missing guard in the same change: no workspace test checks that every `.rs` file is reached by a `mod`.
- **The `combat.rs` split left doc rot behind it:** 14 doc and comment sites plus a generator in Dim 3 (TD3-01) and eleven audit-skill sites in Dim 4 (TD4-01). This skill's own "Measured 2026-12-09" block is stale on four figures and carries a "live finding" for a file that no longer exists (TD4-02). Eight "still open" callouts in other skills name issues GitHub has closed (TD4-05).
- **Prior-report fixes:** of the 46 findings of 2026-12-09, 34 issues are closed and 31 of those hold. Three are partial (above). Twelve issues are open: nine are still true (#7986, #7987, #7988, #7989, #7997, #7999, #8006, #8012, #8013) and **three are fixed in code and can be closed: #7985, #7996, #7998.**

## Baseline Snapshot

| Count | 2026-12-09 (b83efe25f) | 2026-12-23 (77087f049) |
|---|---:|---:|
| markers (TODO/FIXME/HACK/XXX/TBD/WIP/KLUDGE), all false positives | 43 | 43 |
| `allow(dead_code)` | 52 | 64 |
| `unimplemented!` / `todo!()` | 0 | 0 |
| `#[ignore]` tests | 591 | 610 |
| files over 2000 production lines | 2 | 1 |
| files over 2000 total lines | 100 | 102 |
| functions over 200 code lines (all / excluding examples) | 105 / 85 | 114 / 93 |
| functions over 300 code lines | 20 | 17 |
| `match` expressions with 50 or more arms | 9 | 9 |

The function rows come from two different scratch scanners (one per report), so the deltas are indicative: Dim 1 found no function that newly crossed 200 code lines, and one that grew substantially (TD1-02). The nesting count (179 / 131 excluding examples, a brace-depth measure that over-counts struct literals and closures) is not comparable with the earlier 174 / 128 and is not tabulated.

- **Marker count:** none added or removed since b83efe25f; 21 are `XXXX`, 18 the FO4 `HACK` FourCC, 3 quoted upstream FIXMEs and 1 a documented `TBD`. The MIT notice in `crates/renderer/shaders/triangle.frag` is intact after five commits touched the file.
- **`allow(dead_code)`:** +12, all in `systems/gait.rs` (4), `systems/transition.rs` (4) and `components/ai_anim.rs` (4); none removed.
- **`#[ignore]`:** +19, all data or Vulkan gates (6 `cloud_deck_*` harnesses, 13 game-data tests); none guards a closed CRITICAL or HIGH fix, so no `.github/real-data-pins.txt` row is owed.
- **Watch list, within 5 % of the line (prod LOC, change since b83efe25f):** `asset_provider/material/merge.rs` 1983 (+1), `app_step.rs` 1968 (0), `systems/character.rs` 1952 (-1), `plugin/esm/records/items.rs` 1943 (+29), `vulkan/buffer.rs` 1933 (+4), `context/build_and_upload_instances.rs` 1931 (+5), `physics/src/world/mod.rs` 1906 (+41, newly in the band). Just under it: `plugin/esm/records/index.rs` 1858 (+68), `commands/scene.rs` 1811 (+42), `cell_loader/spawn.rs` 1792, `save_io/live_load.rs` 1705 (+30), `plugin/esm/cell/index.rs` 1611 (+297).
- **Split directories:** no child of an earlier split has grown back over the line. New split since the last report: `byroredux/src/material_translate/` (`core.rs` 384, `water.rs` 377, hub 173).
- **Function pins:** none is over its pin. Zero margin: `advance_actor_synth` 151/151 and about ten others, set exactly by their split commits. Within 3 lines: `render_one_frame` 492/494, `build_blas_batched` 146/148, `build_pipelines_and_finish` 378/380.
- **CI:** last green run bbec28bfb (2026-12-15); 66 of the 72 runs since failed, 5 were cancelled.

## Top 10 Quick Wins

1. **TD9-01 to TD9-05** (all trivial, one sitting): get the default lane green. Fix the sdk test contract (255 vs 0xFFFF), add `register_component::<SleepSurface>` beside `Seated`, scope the `AnimationPlayer` guard in the scripting test, restore the Skyrim `HeldOnly` row or change the enum doc, test and `npc-spawn-ai-packages.md` together (check the `TEMP_AB` intent first), and move one doc line in `cloud_noise/metrics.rs`. Seven tests and two hosted jobs go green.
2. **TD2-02** (trivial, MEDIUM): replace the `parse_hud_color_ini` body with `read_default_ini` plus three `ini_f32` reads.
3. **TD2-01** (small, MEDIUM): one slider formatter in core, cap kept, no-placeholder rule decided once.
4. **TD4-01 + TD3-01** (trivial to small): repoint the 25 sites that still name `byroredux/src/combat.rs` (11 in audit skills, 14 in docs and comments), and repoint the UI-string generator plus regenerate its TSV.
5. **TD4-02** (small): re-run Phase 1 step 6 and rewrite this skill's baseline block (64 / 610 / 1 / 102), dropping the `combat.rs` "live finding".
6. **TD4-03, TD4-04, TD4-05** (trivial to small): drop `FnvHasher`, `condition_factor`, `hand_to_hand` and the fixed combat-feedback bug paragraph from the skills, and reword the eight stale "still open" callouts.
7. **Housekeeping, no report row:** close #7985, #7996 and #7998 (fixed in code, see Already tracked).
8. **TD8-01** (small): delete `rnd2.rs`, `treetype.rs` and the `TreeType` allowlist row, and add the mod-reachability guard to `workspace_hygiene_tests` so a third occurrence fails CI.
9. **TD8-02** (small): delete the two `make_*` factories, `extract_clip_velocity`, the four constants and the dead parameters, and give each remaining `allow(dead_code)` a removal condition (#7438).
10. **TD2-03 + TD2-08 + TD3-05 + TD1-03 + TD7-01** (all trivial): one shared `alpha_test_passes`; the two bytewise FNV-1a test copies to `core::hash`; move one doc paragraph in `sky_weather.rs`; extract `note_absent` from `stable_form_id::from_repr`; pin the radiance-cache update shader's six constants with an `include_str!` check.

## Top 5 Medium Investments

1. **TD1-01:** split `asset_provider/material/merge.rs` by sidecar kind into `material/merge/{mod,cdb,bgsm,bgem}.rs`. It is 17 lines from the line, and every material-flag feature edits it. Two text readers (`material/mod.rs:67` and the `merge_bgsm_arm` pin test) move with it.
2. **TD1-02:** cut `travel_system_inner` (295 code lines, depth 8, unpinned, grew 54 lines in two commits) into its three existing passes, with pins in `scheduler_access_tests.rs`.
3. **TD2-04 + TD2-05 + TD2-06 + TD2-07:** four consolidations onto existing homes: a shared quad-mesh module for `spt/generate/{leaves,fronds}.rs`; `CachedNifImport::geometry_only` beside `from_scene`; `create_compute_pipeline_from_module` for the ground-cover passes (plus a guard needle); and `load_one_shot_clip` for the three FO4/Skyrim installers.
4. **TD8-04:** one sweep commit for the 19 test-target lints, run in a side target dir with `--keep-going`, then re-read the crates it unhid. It is a lower bound.
5. **TD7-02 + TD7-01 + TD7-03:** tie the radiance-cache header block, its six update-order constants and the NVNM row strides to named constants and tests, so a shader or layout edit fails a test instead of shifting offsets silently.


## Findings: MEDIUM

### Dimension 2: Duplication

#### TD2-2026-12-23-01: the native-UI MCM slider formatter is a second, unhardened copy of the scripting one
- **Severity**: MEDIUM (duplicated logic where one copy carries a guard the other lacks; the input is mod-authored)
- **Dimension**: 2 Duplication
- **Location**: `crates/native-ui/src/mcm.rs:279` (`format_slider_value`) vs `crates/scripting/src/mcm.rs:136` (`format_slider`)
- **Status**: NEW
- **Age**: scripting copy ce0f153ce (2026-11-23); native-UI copy e843fb09f (2026-11-23), written the same day
- **Effort**: small
- **Description**: Both parse SkyUI's `{N}` slider format (find `{`, find `}`, parse N, `format!("{value:.decimals$}")`, copy the rest). The scripting copy only honors `Ok(decimals) if decimals <= 6`; the native-UI copy honors any `usize`, so a format string such as `{4000000000}` asks `format!` for that many fractional digits on every draw of the dialog. The format is the option's text, set by the mod's script (`set_option_number(id, number, format)`, `scripting/src/mcm.rs:324`) and handed to the dialog by `dialog_view` (`byroredux/src/mcm_page.rs:123`). The two also disagree on a format with no placeholder: scripting returns the text alone, native-UI prefixes the number (`"7 seconds"`); each is pinned by its own tests, so neither can be called the bug without a decision. I did not run it; the unbounded precision is read from the source.
- **Evidence**:
  ```rust
  // scripting/src/mcm.rs:143   Ok(decimals) if decimals <= 6 => { ... }
  // native-ui/src/mcm.rs:287   Ok(decimals) => { out.push_str(&format!("{value:.decimals$}")); used = true; }
  ```
- **Suggested Fix**: one definition. `native-ui` depends on `byroredux-core` only (not scripting), so the shared home is a small function in core (or a leaf module both already reach); keep the cap and decide the no-placeholder rule once (SkyUI shows the format text as-is). Callers: `McmOption::value_text` (`scripting/src/mcm.rs:125`) and `draw_dialog` (`native-ui/src/mcm.rs:316`); re-export `format_slider_value` from native-ui if its public name matters.

#### TD2-2026-12-23-02: the HUD tint reads `Fallout_default.ini` by hand beside the one default-INI reader, and skips its fixes
- **Severity**: MEDIUM (divergent bug-fix history: #6929's finite-number rule exists in `game_ini::ini_f32` only)
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/hud.rs:45-95` (`parse_hud_color_ini`, called at `:715`); home `byroredux/src/game_ini.rs` (`read_default_ini`, `ini_value`, `ini_f32`) over `byroredux_core::ini::ini_entries`
- **Status**: NEW
- **Age**: ad26897d3 (2026-12-13), 14 days after #7498 consolidated the INI walkers
- **Effort**: trivial
- **Description**: `parse_hud_color_ini` does its own `std::fs::read`, its own `[section]` line walk (`line.starts_with('[') && line.ends_with(']')`) and its own `key => value.parse::<f32>().clamp(0, 255)`. Against the home it differs in three ways. (1) It joins `Fallout_default.ini` onto the BSA's own directory (`misc_path.parent()`, i.e. `Data/`), whereas `read_default_ini` looks one level up (`data.parent()`, "beside the executable", with `find_entry_ci`), so on an install laid out the way every other caller assumes it never finds the file and silently returns the same hard-coded default it would have parsed (26, 255, 128). (2) Keys and the section are matched case-sensitively in the key arms; `ini_value` is case-insensitive. (3) `f32::from_str` accepts `nan`/`inf`, and `NaN.clamp(0.0, 255.0)` stays NaN, which is the hazard #6929 closed for `ini_f32`; the HUD tint would be fed into `set_override` uncleaned. No test names the function (`grep parse_hud_color_ini` finds only its definition and one call). Point (1) is from reading the path logic, not from running the loader.
- **Evidence**:
  ```rust
  // hud.rs:46   let ini_path = data_dir.join("Fallout_default.ini");   // data_dir = misc_path.parent()
  // game_ini.rs:27  find_entry_ci(data.parent()?, default_ini_name(game)?, Path::is_file)
  ```
- **Suggested Fix**: replace the body with `read_default_ini(&crate::cli_args::effective_args(), GameKind::Fallout3NV)` plus three `ini_f32(text, "Interface", "iSystemColorHUDMain{Red,Green,Blue}")` reads with the existing defaults; delete the walker. Add one test over a text fixture.

## Findings: LOW

### Dimension 1: Complexity

#### TD1-2026-12-23-01: `asset_provider/material/merge.rs` is 1983 production lines, 17 under the line, and grew again; its three sidecar arms are the seam

- **Severity**: LOW
- **Dimension**: 1 Complexity (file size, within 2 % of the line)
- **Location**: `byroredux/src/asset_provider/material/merge.rs:1-1967` (production body, 1952 lines by `prod_loc` once the test-only `impl MergeOutcome` at `:53` is removed; tests follow from `:1968`, file total 2600; the recipe's 1983 also counts 31 blank and comment lines that sit between the test modules)
- **Status**: NEW (searched closed issues: #5735 split `merge_bgsm_arm` itself in October, #6385 only re-counted the watch list; no file-level finding exists for this file)
- **Age**: 1982 at b83efe25f, 1983 now, two commits in the window: 329f9fd1e (2026-12-09, #7721) and d271e8fb6 (2026-12-13, +26 -16, the No-Specular texture-set flag). It was a watch-list row at 1982 and is the closest file to the line.
- **Effort**: medium
- **Description**: The file is one pipeline entry point plus three per-sidecar-kind arms, in this order: shared helpers and `MergeOutcome` (`:54-282`, `fill` `:204` is used by all three arms), the Starfield CDB arm (`fill_database_map` `:236`, `apply_cdb_material` `:282`, 110 code lines, and `apply_loose_mat` `:1944`), the dispatcher `merge_external_material` (`:545`, 126 code lines), the BGSM arm (three state structs and `apply_bgsm_texture_slots` / `apply_bgsm_scalars` / `apply_bgsm_alpha_and_addressing` / `merge_bgsm_arm`, `:813-1659`, about 850 lines), and the BGEM arm (`merge_bgem_arm` `:1659`, 152 code lines, about 285 lines). Seventeen lines of headroom is one more material flag.
- **Evidence**: `prod_loc` = 1983 (1982 at b83efe25f). Call graph: only `merge_external_material` (`:545`) calls the arms (`merge_bgsm_arm` `:715`, `merge_bgem_arm` `:727`, `apply_loose_mat` `:652`); the BGSM and BGEM arms share nothing with each other except `fill` and `resolve_through_cdb` (`:204`, `:108`), so the arms are siblings with one shared helper layer.
- **Impact**: Every material-flag feature (Starfield CDB, FO4 BGSM, effect shaders) edits this file; at 17 lines of room the next one crosses 2000 and pays a forced split.
- **Suggested Fix**: split by sidecar kind into `material/merge/`: `mod.rs` hub (about 600: `MergeOutcome`, `trace_merge_outcome`, `fill`, `resolve_through_cdb`, `record_external_texture_sources`, `merge_external_material`), `cdb.rs` (about 480: `fill_database_map`, `apply_cdb_material`, `apply_loose_mat`), `bgsm.rs` (about 850) and `bgem.rs` (about 285), arms `pub(super)` so `merge_external_material` stays the one `pub(crate)` entry (the module doc's #2412 invariant). Hazards: `include_str!("merge.rs")` at `material/mod.rs:67` (the shared source list) needs the children, and the `merge_bgsm_arm` pin test at `merge.rs:2540` reads `include_str!("merge.rs")` so it moves to `bgsm.rs`. The module doc at the top says the arms must stay private to this entry; keep that wording on the hub.
- **Related**: #5735, #3857 (the original `material.rs` split).

#### TD1-2026-12-23-02: `systems/travel.rs::travel_system_inner` grew 241 to 295 code lines in two commits, has no size pin, and reaches brace depth 8

- **Severity**: LOW
- **Dimension**: 1 Complexity (function over 200 lines, growing; nesting)
- **Location**: `byroredux/src/systems/travel.rs:375-753`
- **Status**: NEW (searched `travel_system_inner`: only closed AI issues mention it)
- **Age**: 241 code lines at b83efe25f; 291 at 322ad7d14 (2026-12-16, #7818 furniture Travel goals + blocked-waypoint recovery, +50); 295 at 9c4394621 (2026-12-22, Near Linked Reference keyword, +4). It is the largest unpinned function that grew in the window.
- **Effort**: small
- **Description**: The function is three numbered passes already separated by scoped blocks and comments: Pass 1a resolves destinations (`:402-573`, one `for (entity, behavior) in behavior_q.iter()` over seven component queries), Pass 1b steps movement (`:584-684`, drains `scratch.pending` into `scratch.decisions`), Pass 2 applies the writes (`:689-753`: `write_back_walk`, hops, `reach_door`, `TravelState`). They communicate only through `TravelScratch` (`pending`, `decisions`, `hops`) plus two locals (`speaker`, `residency_generation`).
- **Evidence**: scanner: 241 -> 291 -> 295 code lines, max brace depth 8 at all three. The `*_inner` pattern next door (`npc_walk_animation_system_inner`, `eat_sleep_system_inner`, `escort_system_inner`) has the same shape and the same missing pin; those did not grow in the window.
- **Impact**: Both recent features landed in Pass 1a, which already holds the whole resolve decision tree at depth 8; the next Travel feature deepens it.
- **Suggested Fix**: three functions in `travel.rs`, `resolve_travel_destinations(world, scratch, &behavior_q, speaker, residency_generation)`, `step_pending_travelers(world, scratch)` and `apply_travel_decisions(world, scratch)`, each keeping its lock scope; leave `travel_system_inner` as the orchestrator (about 30 lines) and add pins for the four functions next to the `register_*` pins in `scheduler_access_tests.rs`, in the style of #6143. Read the lock order in the "Pass 1a" comment first: `PhysicsWorld` must not be acquired inside the Pass 1a scope (#2134); the split keeps that because the passes are already disjoint scopes.
- **Related**: #6143 (frame-driver pins), #7818.

#### TD1-2026-12-23-03: `stable_form_id::from_repr` reached block nesting 6 when #7952 added the absent-reference listing

- **Severity**: LOW
- **Dimension**: 1 Complexity (nesting depth over 5)
- **Location**: `crates/core/src/stable_form_id.rs:165-196` (`from_repr`, 33 code lines)
- **Status**: NEW (the 12-09 `transfer_loot` nesting finding, #7971, is closed and its fix holds: `transfer_loot` is 148 lines at depth 4)
- **Age**: 2adf66d5e, 2026-12-21 (Fix #7952). At b83efe25f the innermost `if` sat five blocks down.
- **Effort**: trivial
- **Description**: The innermost `if scope.report.absent_references.len() < ABSENT_REFERENCES_LISTED` is six blocks below the body: `match repr` (1), the `SCOPE.with(|scope| {` closure (2), `match scope.translator.global(pair)` (3), the `None` arm (4), `if scope.listed_seen.insert(...)` (5), the length `if` (6), and the `AbsentReference { .. }` literal makes it seven.
- **Evidence**: `stable_form_id.rs:171-193` (read in the snapshot); b83efe25f's `from_repr` ended the `None` arm after one `if` (`:103-108`).
- **Impact**: It is a thread-local-scoped helper on the load path of every `#[serde(with = "stable_form_id")]` FormID; each further absent-plugin diagnostic nests it again.
- **Suggested Fix**: extract `fn note_absent(scope: &mut Scope, pair: FormIdPair)` holding the `absent_seen` count and the `listed_seen` / listing branch; the `None` arm becomes `{ note_absent(scope, pair); None }`, depth 4.
- **Related**: #7952, #7971 (precedent).

### Dimension 2: Duplication

#### TD2-2026-12-23-03: two byte-identical Rust copies of the shader's `alphaComparePass` in the bin
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/cell_loader/spawn/alpha_cutout.rs:50` (`alpha_test_passes`) and `byroredux/src/cornell/mitsuba_export.rs:715` (`alpha_compare_pass`); the GLSL is `crates/renderer/shaders/include/alpha_compare.glsl`
- **Status**: NEW
- **Age**: mitsuba copy 316be73db (2026-11-02); alpha_cutout copy 48087b313 (2026-12-22)
- **Effort**: trivial
- **Description**: Both functions are the same 13 lines (the `threshold <= 0 || func == 0` shortcut, then the six compare arms with the `1/255` tolerance arms for EQUAL and NOTEQUAL, then `_ => false`); the function-body hash is identical. Each doc comment says the shader is the one definition and the arms must be "kept in step" with it, so a change to the shader now has three places to follow. The newer copy cites `alpha_compare.glsl`, the older `include/ray_hit.glsl`.
- **Suggested Fix**: one `pub(crate) fn alpha_test_passes(alpha, threshold, func) -> bool` in `byroredux/src/helpers.rs` (beside `lerp_f32`), or in core's material component module if the renderer should share it; both call sites and `mitsuba_export.rs:1281`'s test move to it.

#### TD2-2026-12-23-04: `spt/generate/fronds.rs` is a rename-copy of `leaves.rs`
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/spt/src/generate/fronds.rs` (`CORNERS`, `TRIANGLES`, `engine_uv`, `Placed`, `carriers`, `push_frond`, `FrondMesh::is_finite`, `Frond`/`FrondMesh`) vs `crates/spt/src/generate/leaves.rs` (`push_card`, `Card`/`LeafMesh`, ...)
- **Status**: NEW
- **Age**: fronds.rs 86e4c7009 (2026-12-14); leaves.rs 0c7bf4dc4 (2026-11-29)
- **Effort**: small
- **Description**: After mapping `frond|card|leaf` to one token, 89 of fronds.rs's 116 significant lines (77 %) occur verbatim in leaves.rs. The two `carriers` functions (16 lines: the "which branches carry the count" filter over `Carriers::{LastLevel, Childless, EveryBranch}`) are identical, as are the two corner tables, the triangle table, the V-flip `engine_uv`, the `Placed` frame struct and the mesh structs (`positions/normals/uvs/indices` + a record list). `fronds.rs` also has no `sanitized`-style input guard that `leaves.rs` carries for its shape (`finite()`), and a dead `let _x = match choices.position {...}`, which is what a copy that is not kept in step looks like.
- **Suggested Fix**: move `CORNERS`, `TRIANGLES`, `engine_uv`, `Placed`, `carriers` and a generic quad-mesh struct into one module (`generate/quads.rs`, or onto `Skeleton` for `carriers`); `leaves.rs` and `fronds.rs` keep only their placement rule. Callers: `generate/mod.rs`, `tests.rs` (held-carrier test at `:1154`).

#### TD2-2026-12-23-05: two non-NIF producers hand-write all 27 fields of `CachedNifImport` beside the one constructor #5795 made
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/cell_loader/precombined.rs:1110` (`geometry_only_cached`), `byroredux/src/cell_loader/references/import.rs:564` (`spt_cached_import`); home `byroredux/src/cell_loader/nif_import_registry.rs:492` (`CachedNifImport::from_scene`); five more full literals in test fixtures (`attach_points_spawn_tests.rs:22`, `nif_import_registry_tests.rs:20`, `synthesize_trimesh_tests.rs:287,531`, `finish_partial_tests.rs:30`)
- **Status**: NEW
- **Age**: precombined 067adc345 (2026-06-01); spt 2026-12-05 f7e819506 (`generated_tree` arm)
- **Effort**: small
- **Description**: `from_scene`'s doc says it is "the one constructor both NIF cache-fill paths build through, so a satellite extracted from the scene cannot land on only one path again" (#5795). The two non-NIF producers still spell every field, 27 each, with 21 of them identical (`Default::default()`, `Vec::new()`, `None`, `0`). The struct has no `Default`. Each new field (`furniture`, `pre_merge_materials`, `cell_skin`, ...) needed eight edits (`from_scene`, the two producers, five fixtures), and a missed one is a compile error only because there is no `..` base, so the cost is churn, not silent drift; the shape is the one #6372 (`ItemKind::weapon_stub`) fixed for fixtures.
- **Suggested Fix**: add `CachedNifImport::geometry_only(meshes)` (all satellites empty) and have `from_scene`, `spt_cached_import` (`..geometry_only(imported.meshes)` plus its four values), `geometry_only_cached` and the five test literals build on it.

#### TD2-2026-12-23-06: the ground-cover passes re-spell `pipeline::create_compute_pipeline` and `load_shader_module`
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/renderer/src/vulkan/groundcover_models.rs:455-497` (own `read_spv` module + pipeline + `destroy_shader_module`), `groundcover/construct.rs:568,595`, `groundcover_bench.rs:790,807` (bare `ComputePipelineCreateInfo::default()`), `groundcover_bench.rs:970` (`create_shader_module`, a second `load_shader_module`); home `crates/renderer/src/vulkan/pipeline.rs:17,58`
- **Status**: NEW (origin: #1751 / TD2-002 consolidated bloom / ssao / volumetrics / skin_compute; 26 call sites use the helper, the ground-cover files are the only remainder)
- **Age**: bench 40b5c5b6a (2026-09-06), models aabd99a05 (2026-09-24); helper 69a19c55c (2026-06-26)
- **Effort**: small
- **Description**: `groundcover_models.rs` is the helper's exact shape (load module, make one compute pipeline against a layout, free the module on both paths) written out by hand with `read_spv` instead of `load_shader_module`. The other four sites take a shared `vk::ShaderModule` (so the helper's load-and-destroy does not fit as is) and `groundcover_bench.rs` adds `SpecializationInfo`. `descriptors.rs`'s guard `passes_build_layouts_writes_and_teardown_through_the_shared_helpers` covers bindings, writes, samplers and image infos but not pipeline or module creation, which is why this stayed.
- **Suggested Fix**: `groundcover_models.rs` and `create_shader_module` move to the existing helpers now; for the other sites add `create_compute_pipeline_from_module(device, cache, module, entry, layout, spec: Option<&SpecializationInfo>, name)` in `pipeline.rs` (the existing function becomes its caller) and extend the descriptors guard with a `ComputePipelineCreateInfo::default()` / `create_shader_module(` needle and an allowlist.

#### TD2-2026-12-23-07: three FO4/Skyrim clip installers repeat the "install one-shot, read its duration" tail, and the Draugr installer predates `load_character_clip` and copies its decode chain
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/asset_provider/animation.rs:308`, `:332`, `:359` (the `get(handle).map(|clip| clip.duration)?` tail in `load_skyrim_sit_clip`, `load_fallout4_sit_clip`, the `load_fallout4_sleep_clips` closure); `:455-495` (`populate_draugr_combat_clips`'s `decode_one` closure) vs `:375-410` (`load_character_clip`)
- **Status**: NEW
- **Age**: `load_character_clip` and the sit/sleep installers 374607963 / 869d93f9f (2026-12-22/23); Draugr installer ec3a18d2f (2026-09-21)
- **Effort**: trivial
- **Description**: Three installers call `load_character_clip(..., one_shot = true, None)?` and then look the handle up in `AnimationClipRegistry` for its duration. The Draugr combat installer is the same chain (extract skeleton, `decode_skeleton`, extract and `decode_animation` per take, `convert_hkx_clip(..., true, None)`, `get_or_insert_by_path`) hand-written, including its own already-registered short-circuit, with its own warn strings; it pre-dates the helper, which now owns that sequence. `load_character_clip` re-decodes the rig skeleton per call, which is the one reason to keep the Draugr closure (a shared skeleton), so the fix carries that.
- **Suggested Fix**: add `load_one_shot_clip(world, provider, rig, path, name) -> Option<(u32, f32)>` and use it in the three installers; let `load_character_clip` take an already-decoded skeleton (or a small `CharacterRig` for `skeletonf.hkx`) so the Draugr installer calls it three times and keeps its all-or-nothing install rule.

#### TD2-2026-12-23-08: #7973's FNV-1a consolidation left two bytewise test-side copies in crates that reach `core::hash`
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/save_io/serde_default_guard_tests.rs:596` (`save_shape_fingerprint`), `crates/spt/src/generate/tests.rs:642` (`digest`); home `crates/core/src/hash.rs` (`FNV1A_64_OFFSET`, `fnv1a_64_extend`, `Fnv1a64`)
- **Status**: Regression of #7973 (partial fix; closed with "removes the save and bench Hasher twins plus two stray copies")
- **Age**: serde guard 06f867420 (2026-08-24); spt test 2d106d100 (2026-11-28); both pre-date the 12-09 report but neither was in its list
- **Effort**: trivial
- **Description**: Both are the same `h ^= byte; h = h.wrapping_mul(0x100000001b3)` loop starting at `0xcbf29ce484222325`. `spt` already depends on `byroredux-core` and the bin tests can reach `byroredux_core::hash` (30 call sites do). Not touched: `binkaudio/tests/fixture.rs:28` and `bink2/tests/probe_stream.rs:20` (crates without a core dependency, test-only) and the word-fold hashes (`caustic.rs`, `groundcover_bench.rs:994`, `render/skinned.rs`, `created.rs::mix_key`), which are a different hash.
- **Suggested Fix**: both call `fnv1a_64_extend(FNV1A_64_OFFSET, bytes)`.

### Dimension 3: Stale docs and comments

#### TD3-2026-12-23-01: `byroredux/src/combat.rs` was deleted into `combat/`; 14 doc and comment sites, one generator and its data file still name the old path
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**:
  - gate STALE rows: `docs/engine/ecs.md:670`, `docs/engine/m47-2-design.md:379`, `docs/engine/skill-use.md:182`
  - gate-blind (the gate does not see `path::symbol`, `combat.rs::fn` or files outside `docs/engine`): `docs/engine/charal-oblivion-ruleset.md:485` (`combat.rs::attack_damage`), `docs/engine/sneak-detection.md:518` (`combat.rs::sneak_strike`), `docs/feature-matrix.md:257` ("Implementation: `byroredux/src/combat.rs` (melee vertical slice)"), `docs/prd/p2p-coop.md:360`, `docs/prd/sneak-and-detection.md:145`
  - source comments: `crates/core/src/combat.rs:6`, `crates/core/src/character/fallout.rs:208`, `byroredux/src/cell_loader/references/mod.rs:421` (all backticked `byroredux/src/combat.rs`); bare `combat.rs` in `crates/core/src/ecs/components/creature_attack.rs:16`, `byroredux/src/npc_spawn/tests.rs:445`, `byroredux/src/boot/schedule/update/interaction_and_crime/interaction.rs:24`
  - generator: `scripts/game-ui-data/generators/menu-inventory-and-strings/page_strings.py:241` (`CB = 'byroredux/src/combat.rs'`, five `R('hud message', CB, ...)` rows) and the five `byroredux/src/combat.rs:LINE` cells of `docs/data/game-ui/native-page-strings.tsv`
- **Status**: NEW (the file split is #7969, CLOSED, which fixed no references; the audit-skill rows of the same path are Dim 4's)
- **Age**: c1b44da3d (2026-12-13, "Implement combat death and experience systems") deleted `byroredux/src/combat.rs`; `combat/{common,damage,death,defense,experience,input}.rs` replaced it
- **Effort**: small (path swaps; the TSV needs a regenerate)
- **Description**: `attack_damage`, `sneak_strike`, `melee_damage_charal_bonus` and `resolve_actor_root` now live in `byroredux/src/combat/common.rs`; the XP / level-up notices live in `combat/experience.rs`. `PendingSkillAdvances` (named by `skill-use.md:182` as living in the old file) is defined in `byroredux_scripting`, not in `combat/`. The generator opens `ROOT + path` for every `R(...)` row (`locate()`, line 55), so it exits with `FileNotFoundError` at the first CB row; the checked-in TSV has five rows pointing at line numbers in a file that no longer exists.
- **Evidence**: `ls byroredux/src/combat/`; `git log --diff-filter=D -1 -- byroredux/src/combat.rs`; `grep -rn "fn attack_damage\|fn sneak_strike" byroredux/src`.
- **Impact**: An auditor following `feature-matrix.md` or the ruleset docs to the melee path lands on a missing file; the UI-string generator cannot be re-run.
- **Suggested Fix**: Point each at `byroredux/src/combat/common.rs` (or the `combat/` module) and the symbol; repoint `CB` in the script at `combat/experience.rs` and regenerate the TSV; one commit for the docs, one for the generator + TSV.
- **Merge note**: the eleven audit-skill sites that name the same deleted path are TD4-2026-12-23-01.

#### TD3-2026-12-23-02: Crafting status prose still says Phase 1 is in progress and "nothing is built", after #7656-#7658 closed
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `ROADMAP.md:314` (crafting row: "**Phase 1 in progress (#7656)** ... #7656 stays open on one item: ... (CRFT-UI-002)"); `docs/engine/crafting.md:3-9` ("**Status**: DESIGN (Phase 0, 2026-11-30) ... Nothing here is built beyond the Skyrim path"); `docs/engine/index.md:78` (same status text); `docs/engine/crafting.md:88` (§4 names the resource `CraftingCatalog`; the code has `CraftingBook` and `CraftingSession`)
- **Status**: NEW
- **Age**: #7656 closed COMPLETED 2026-12-12 (`gh issue view 7656`); #7657 and #7658 closed 2026-12-06; the same row already says "Phase 2 landed" and "Phase 3 landed and closed", so the row contradicts itself
- **Effort**: trivial per file (ROADMAP is at its 800-line cap, so the edit must not add a line)
- **Description**: `byroredux/src/crafting/{transaction,modify,sourcing,schematics}.rs` and `crafting-fnv.sh` / `-fo3.sh` / `-fo4.sh` are built and live-gated. The design doc's header still reads as a Phase 0 document and says §4's catalog and §7's transaction are unbuilt; the ROADMAP row calls Phase 1 in progress although its tracking issue is closed.
- **Evidence**: `gh issue view 7656 --json state,closedAt` (CLOSED 2026-12-12); `ls byroredux/src/crafting/`; `grep -rn "CraftingCatalog" byroredux crates` is empty.
- **Impact**: An auditor or contributor reading the index treats a shipped, gated subsystem as design-only, and Phase 1 as open work.
- **Suggested Fix**: Re-state the ROADMAP row's Phase 1 as closed (keep CRFT-UI-002 as the named leftover if it is still open in the PRD); set the `crafting.md` header and index row to "BUILT through Phase 3; Phase 4 (#7659) open"; either rename `CraftingCatalog` in §4 or note it as the design name of `CraftingBook`.

#### TD3-2026-12-23-03: `shader-pipeline.md` says `cacheUpdateStride` is "read by no shader yet"; `radiance_cache_update.comp` reads it
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/shader-pipeline.md:938` (descriptor-set row, set 1 binding 11, `GpuRayBudget`)
- **Status**: NEW for this claim; the same row's word-name defect is Existing #7986 (OPEN)
- **Age**: `3212c17c1` (2026-12-13, "Enhance Radiance Cache System with Update Pass") made `radiance_cache_update.comp:70` read `rayBudget.cacheUpdateStride`; the "read by no shader yet" text came with `e482410ad` (2026-11-19)
- **Effort**: trivial
- **Description**: The row says `cacheUpdateStride` is "CPU-written per tier from `CACHE_UPDATE_STRIDE_BY_TIER`, read by no shader yet" and lists `triangle` as the only consuming stage. The update pass reads it (`uint stride = rayBudget.cacheUpdateStride; if (stride == 0u ...) return;`) and `docs/engine/radiance-cache.md:199-202` documents it as the update pass's block size. The table row's consumer column omits the compute pass.
- **Evidence**: `grep -n cacheUpdateStride crates/renderer/shaders/radiance_cache_update.comp`; `git log -S"rayBudget.cacheUpdateStride"`.
- **Impact**: The binding table is the reference for who reads set 1 binding 11; a reader checking pipeline hazards on that SSBO misses the compute reader.
- **Suggested Fix**: Edit the row together with #7986's word-name fix: drop "read by no shader yet" and add `radiance_cache_update` (and the resolve pass if it reads the buffer) to the consumer column.

#### TD3-2026-12-23-04: In-range `triangle.frag` line references now point at unrelated code (the out-of-range guard cannot see them)
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/shadow-pipeline-tradeoffs.md:21,91` (`triangle.frag:2225`, `:2221` and `#L2225` / `#L2221` anchors); `crates/core/src/ecs/components/material.rs:1367` (`triangle.frag:2652`); `crates/renderer/src/shader_constants_data.rs:277-279` (`triangle.frag:1092,1723,2712`, `:2037`, `:2025`); `docs/engine/radiance-cache.md:13` (`triangle.frag` L1140/L4912 for the `rtLOD < RT_LOD_GI` gate)
- **Status**: NEW
- **Age**: `shadow-pipeline-tradeoffs.md` last touched ea979a6f7 (2026-11-18); `triangle.frag` has grown to 5 440 lines since
- **Effort**: trivial
- **Description**: `RESERVOIR_W_CLAMP` is at `triangle.frag:3604`, not 2225; line 2652 is a "Fallback-texture detection" comment, the `roughness < 0.6` gate is at `:3238/:3257`; `REFRACT_MAX_REACH` is at `:2589`, not 2037; line 1140 is `float rtLodScale = ...` and 4912 is an `#endif`, and `RT_LOD_GI` no longer exists in the fragment shader (`shader_contract_tests.rs:4621` asserts its removal, RCG-COV-002), so the `radiance-cache.md` §1 sentence cites line numbers for a gate that is deleted. `stale_line_references.rs` only fails a line past the end of the file, so these pass.
- **Evidence**: `grep -n "RESERVOIR_W_CLAMP\|REFRACT_MAX_REACH" crates/renderer/shaders/triangle.frag`; `sed -n 2225p`, `sed -n 2652p`.
- **Impact**: The doc's "Where:" anchors send a reader to the wrong shader lines; the remedy the repo already prescribes (name the symbol) was not applied.
- **Suggested Fix**: Replace each line number with the symbol name and file; in `radiance-cache.md` §1 say the gate was removed by RCG-COV-002.

#### TD3-2026-12-23-05: `the_cloud_type_follows_the_signals_the_deck_used_to_read` carries the lightning test's doc paragraph
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `byroredux/src/env_translate/sky_weather.rs:1169-1177` (doc block), `:1201` (`lightning_frequency_decodes_the_inverted_byte_behind_a_thunder_sound`, no doc)
- **Status**: NEW (found by `python3 scripts/check-rust-doc-owners.py b83efe25f HEAD`, its single report; CI checks only each push range)
- **Age**: ef4fb3429 (2026-12-21, "make the cloud type a state of the cloud deck")
- **Effort**: trivial
- **Description**: The three-line paragraph "The lightning byte is inverted (255 low, 15 high) ... (`lightning_frequency`)" sits above the new cloud-type test's own paragraph and above its `#[test]`, while the lightning test below has no doc.
- **Evidence**: the script's line: "`the_cloud_type_follows_...` picked up documentation from `lightning_frequency_decodes_...`".
- **Impact**: Two contracts concatenated on the wrong test.
- **Suggested Fix**: Move the first paragraph down onto `lightning_frequency_decodes_the_inverted_byte_behind_a_thunder_sound`.

#### TD3-2026-12-23-06: History-narrating comments (#6719 rule): `dispatch.rs` still carries 32 after #7990, and the delta added 42 fresh lines in 19 files
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `crates/nif/src/blocks/dispatch.rs` (32 comment lines: `Pre-#713`, `Pre-#717`, `Pre-#550`, `Pre-fix 2,961 instances` at `:290,296,309,323,338,409,415,433,441,475,483,718,735,751,777,913,1097`); of the 175 production files changed in the window, the heaviest by the same match are `crates/bsa/src/ba2.rs` (22), `crates/renderer/src/shader_constants_data.rs` (21), `crates/core/src/ecs/components/material.rs` (21), `crates/physics/src/world/mod.rs` (18), `crates/plugin/src/esm/records/index.rs` (17), `byroredux/src/cell_loader/spawn/mesh_instance.rs` (17), `byroredux/src/asset_provider/material/merge.rs` (17); fresh lines added in the window: `byroredux/src/combat/tests.rs` (6), `crates/plugin/src/esm/cell/placed_decode.rs` (6, `Pre-#412`), `byroredux/src/material_translate/translate_tests.rs` (5), `completeness_tests.rs` (4)
- **Status**: Regression of #7990 for `dispatch.rs` only (CLOSED 2026-12-12 by 0e778651a / 54d675f7d; `dispatch.rs` went 37 -> 32 lines, the other three files named there are down to 2, 8 and 3); the rest NEW
- **Age**: dispatch.rs lines cite #431, #455, #550, #553, #713, #717 (old issue numbers; not blamed); the fresh lines were added 2026-12-13..21
- **Effort**: small per file, comment-only diffs, one file per commit
- **Description**: Match used: comment lines containing `used to`, `Pre-fix`, `Pre-#N`, `previously`, `formerly`, `the first fix`, `before this fix`. `dispatch.rs` is the largest single file by the rule; the first-pass model is `skinned_blas_refit.rs`. Fresh lines in `combat/tests.rs` and `placed_decode.rs` are new-file comments moved or written during the window, so they never had the rule applied.
- **Evidence**: `python3 -I` scan of the 436 changed `.rs` (scratch `/tmp/audit/tech-debt/scratch_3/hist2.py`); counts at `b83efe25f` vs HEAD for the four #7990 files: water.rs 9 -> 2, weather.rs 21 -> 8, geometry_ssbo.rs 10 -> 3, dispatch.rs 37 -> 32.
- **Impact**: Issue history `git log` already holds; the live rule is harder to find in the NIF block dispatcher, the file every parser change touches.
- **Suggested Fix**: One commit per file, starting with `dispatch.rs`; rewrite to the current rule plus the issue number, after searching for tests that pin comment text. Not a bulk sweep.

#### TD3-2026-12-23-07: The `docs/engine` advisory list (51 rows) is unclassified; none are live deleted-file refs, but 38 of them still print on every gate run
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: the "ADVISORY (deleted-file refs)" rows under `docs/engine/` in the gate output
- **Status**: NEW (the 13 memory-note rows are Existing #7989; the audit-skill rows `inspect.rs` and `boot.toml` are Dim 4's)
- **Age**: mixed; `launcher.md` rows date from the launcher design (2026-11)
- **Effort**: small
- **Description**: Triage of every row, none of which is a repo file that was deleted and still named as live:
  - 13 memory-note citations (Existing #7989): `format_abstraction.md` ×6, `cell_record_structure.md`, `ai_packages_procedures.md` ×2, `perk_entry_points.md`, `papyrus_*.md` / `scripting_as_ecs.md` ×3.
  - 10 runtime or user config names the engine reads or writes, not repo files: `profiles.toml`, `boot.toml`, `launcher-boot.toml`, `settings.toml` (`launcher.md`, `dialogue-trees.md`, `mcm-host.md`), `plugin.toml`.
  - 11 in-game menu XML or export names: `hud_main_menu.xml`, `loading_menu.xml`, `message_menu.xml`, `list_box.xml`, `levelup_menu.xml`, `meter.xml` (`ui.md`, `sneak-detection.md`, `playable-vertical-slice.md`), `recipe_menu.xml`, `start_menu.xml`, and `scene.xml` ×2 (`path-tracing.md` export file).
  - 8 deliberate history sentences: `tes3.rs` / `tes4.rs` (`esm-records.md:840`), `npc_spawn.rs` / `ai.rs` (`npc-spawn-ai-packages.md:517,885`), `dispatch_tests.rs` (`testing.md:272`), rapier-internal `sap_axis.rs` ×2 and `rigid_body_components.rs` (`dependencies.md`, `physics.md`, `dependency-update-followups-plan.md`).
  - 9 scratch or planned names: `mem.frag` (a console cell name, `debug-cli.md:440,971`), `volumetrics_local_march.comp` (planned, `fire-volumetrics-plan.md:109`), `p2-combat-feel.sh` (suggested), `flat-floor-probe.rs` / `variant-probe.rs` (/tmp artifacts), `ab.sh`.
- **Evidence**: `sed -n <line>p` on each row; `ls` for the repo-file candidates.
- **Impact**: The gate cannot go quiet, so a real deleted-file ref added later hides among 51 rows ("clear it, do not learn to scroll past it").
- **Suggested Fix**: Italicise the 38 non-memory rows (the SKILL's own instruction), and fold the 13 memory rows into #7989. Do not add an allowlist.

### Dimension 4: Audit-finding rot

#### TD4-2026-12-23-01: Eleven `byroredux/src/combat.rs` refs in audit skills name a file that became the `combat/` directory (c1b44da3d, #7969)
- **Severity**: LOW (the gate fails on them, so CI-adjacent; no audit shown misled yet)
- **Dimension**: 4 Audit-Finding Rot
- **Location**: `.claude/commands/audit-character/SKILL.md:35,41,72,113,158` (and `:161` bare `combat.rs` = a different file, see -03),
  `audit-oblivion/SKILL.md:120`, `audit-tech-debt/SKILL.md:107,253`, `_audit-owners.md:286` (owner row matches no path),
  `audit-runtime/SKILL.md:46` (bare `combat.rs`, the "shared hit path")
- **Status**: NEW
- **Description**: c1b44da3d (2026-12-13) split `byroredux/src/combat.rs` (4657 lines) into `byroredux/src/combat/{common,damage,death,defense,experience,input}.rs`
  plus tests; `byroredux/src/combat.rs` no longer exists. Each citation must follow the symbol to its child:
  - `install_{armor_rating,block,fall}_model` (audit-character:35, audit-oblivion:120's `installer_doc_source_tests`) -> `combat/common.rs:414-440`; the
    doc-splice test `every_rule_row_installer_documents_its_own_model` (audit-tech-debt:253) -> `combat/installer_doc_source_tests.rs`.
  - `melee_damage_charal_bonus` (audit-character:41) -> `combat/common.rs:137`; `grant_experience` (audit-character:41,72) -> `combat/experience.rs:208`.
  - `the_player_rule_row_installers_follow_the_profile_not_the_game` (audit-character:113) -> `combat/tests.rs:1026`.
  - "Consumers in `byroredux/src/combat.rs`" (audit-character:158) -> `byroredux/src/combat/` (`common.rs`, `damage.rs`, `defense.rs`).
  - `_audit-owners.md:286` row -> `byroredux/src/combat` (same shape as the `byroredux/src/inventory` / `crafting` rows beside it); the audit-gameplay Paths line already says `byroredux/src/combat/`.
  - audit-tech-debt:107 is the live-finding paragraph for `combat.rs` 2044 prod LOC; see -02.
- **Evidence**: `git ls-files byroredux/src/combat*` -> only `combat/`; `git grep -nw` of each symbol above resolves to the child cited.
- **Related**: `crates/core/src/combat.rs` (`OblivionDamageSettings`) is a different, live file; `_audit-owners.md:51` and the `crates/core/src/combat.rs` refs are correct.
- **Suggested Fix**: replace each path with the child above; make the owners row the directory. Effort: trivial. Age: c1b44da3d, 2026-12-13.

#### TD4-2026-12-23-02: audit-tech-debt's own "Measured 2026-12-09" block misstates the file-size and dead-code baselines
- **Severity**: LOW (promote to MEDIUM if the next audit follows it: "production >2000: 2" and a combat.rs "live finding" send Dim 1 to a file that is gone)
- **Dimension**: 4
- **Location**: `.claude/commands/audit-tech-debt/SKILL.md:101-109` (baseline bullets), `:120-121`, `:11-12`
- **Status**: NEW
- **Description**: re-measured at 77087f049 (`baseline.txt`, `dim1_big.txt`, `prod_loc`):
  - `allow(dead_code)` "52 (52, the same files and counts)" is **64** now (+23%, over the 20% bar). The 12 new are not in the "Not debt" list:
    `byroredux/src/systems/gait.rs` 4, `systems/transition.rs` 4, `components/ai_anim.rs` 4, the allows landed in a462e3314 (2026-12-12) on files that 3a55822de (12-08, "stub modules for
    in-progress movement/animation features") added; they sit on items the schedule registers (`gait_selection_system`, `transition_system`), so the allows may
    be redundant now - a Dim 2/8 call, not decided here.
  - "production >2000 LOC: **2**" and the whole `byroredux/src/combat.rs` 2044 "newly crossed ... a live finding" bullet are false: the count is **1**
    (`shader_constants_data.rs` 3925, the skill says 3832, +2%). `byroredux/src/combat/` has no prod file over 527 lines (largest `common.rs` 527, `experience.rs` 460);
    `combat/tests.rs` 2473 is the test bucket. This is the skill's own stated premise, so it is a finding in the skill under audit, not only a ref.
  - "total-LOC >2000 bucket: 100 (102), the two above included" is **102** now and no longer includes `combat.rs`.
  - "#[ignore] 588" is 610 (+3.8%, fine); markers 43 and `unimplemented!/todo!` 0 are exact, and the 21 `XXXX` / 18 `HACK` / 4 other composition still holds.
  - `:11-12` "16 of 35 crate dirs unnamed ... on 2026-11-30" is a dated figure, but the same recipe against the current last report (2026-12-09) leaves **23 of 35** unnamed
    (audio bgsm bink2 binkaudio boot-request cxx-bridge debug-protocol debug-server debug-ui facegen fsr3-sys game-detect menuxml papyrus pex platform sdk settings-io sfmaterial terrain-height ui video xwma);
    `hkx` and `save` (named in its list) are now named. "No crate has been added since that report" still holds (`git log --diff-filter=A --since=2026-11-30 -- crates/*/Cargo.toml` empty).
- **Evidence**: see Measurements. Watch-list LOCs (merge.rs 1982->1983, app_step 1968, character.rs 1953->1952, buffer.rs 1929->1933, items.rs 1914->1943, physics `world/mod.rs` 1865->1906,
  volumetrics 1892, composite 1829->1833) are all within 3% - the stale facts are the counts and the combat bullet, not the watch list.
- **Suggested Fix**: re-run Phase 1 step 6 and rewrite the block (drop the combat.rs bullet, add the three new `allow(dead_code)` files to either the "Not debt" list or Dim 8, restate 1 / 102 / 64 / 610,
  and either re-date the crate-dir figure or compute it). Effort: small.

#### TD4-2026-12-23-03: Two audit skills cite symbols the code deleted; one of them describes an invariant with no code left to guard
- **Severity**: LOW
- **Dimension**: 4
- **Location**: `.claude/commands/audit-save/SKILL.md:296` (`FnvHasher`); `.claude/commands/audit-character/SKILL.md:161` (`condition_factor`, `hand_to_hand`)
- **Status**: NEW (gate FAIL, both)
- **Description**:
  - `FnvHasher` (save): #7973 (3ea9526fb, 2026-12-21) deleted save's own wrapper; the fingerprint now uses `byroredux_core::hash::Fnv1a64` (`crates/core/src/hash.rs:51`, used at `crates/save/src/registry.rs:512`).
    Rewrite the bullet to `Fnv1a64` ("canonical FNV-1a 64 constants, hashes names/order/policy only").
  - `condition_factor` / `hand_to_hand` (character): 5044fd74c (2026-12-10) deleted both `OblivionDamageSettings` methods as dead; 1b13d208c restored the settings test without them.
    The skill still lists them as methods and states "The condition factor is `fDamageWeaponConditionBase + ratio·fDamageWeaponConditionMult` ... a restated literal beside any of those settings is the regression".
    `condition_base` / `condition_mult` are still parsed (`with_gmst`) but have **no remaining damage reader** in `crates/core/src/combat.rs` or `byroredux/src/combat/`
    (the only other `condition_base` is the unrelated barter field, `byroredux/src/barter.rs:136`), and `hand_health_*` are likewise read by nothing. Drop the two method names and either delete the
    condition-factor sentence or turn it into an open question for the owner (Oblivion weapon-condition scaling is not applied by any code path).
- **Evidence**: `git grep -nw condition_factor FnvHasher -- '*.rs'` -> empty; `git log -S` -> 5044fd74c, 3ea9526fb.
- **Suggested Fix**: as above. Effort: trivial.

#### TD4-2026-12-23-04: `audit-gameplay/SKILL.md:98` reports a combat-feedback ordering bug that #8043 fixed, names a file that does not exist, and says no test pins it
- **Severity**: LOW (the paragraph tells the next auditor to "check it"; the check is already done and pinned)
- **Dimension**: 4
- **Location**: `.claude/commands/audit-gameplay/SKILL.md:98` ("PostUpdate runs ... combat feedback ...", "So combat feedback now runs BEFORE the walk animation, the reverse of the order `post_update/combat_feedback.rs` and `systems/combat_anim.rs` say its takes rely on, and no test pins that pair; check it.")
- **Status**: NEW (gate FAIL on `post_update/combat_feedback.rs`)
- **Description**: the paragraph was written 2026-12-14 (6b21a5cba) from /audit-incremental finding INC-16 = #8043 (CLOSED 2026-12-16). The fix, 3b37cac28 (12-14), moved
  `make_combat_feedback_system` from PostUpdate into PrePhysics **after** `npc_walk_animation_system` (`byroredux/src/boot/schedule/pre_physics.rs:177-187`) and pinned the pair with
  `combat_feedback_registers_after_walk_animation` (`byroredux/src/boot/schedule/mod.rs:822`). So: combat feedback is no longer in the PostUpdate list; there is no `post_update/combat_feedback.rs`
  (`post_update/` holds `ambient_ai`, `particles`, `transform_propagation`, `world_bound`); and a test does pin the pair. The skill's sync after the fix never revisited the line.
- **Suggested Fix**: delete the bug sentence, remove "combat feedback" from the PostUpdate list and add it to the PrePhysics list after `npc_walk_animation_system`, cite `combat_feedback_registers_after_walk_animation` and #8043. Effort: trivial.

#### TD4-2026-12-23-05: Eight "still open" callouts name issues GitHub has closed
- **Severity**: LOW (several skills contradict each other on the same issue, e.g. `#6048`)
- **Dimension**: 4
- **Location / state** (`gh issue view N --json state`; all checked live):
  - `#6048` terrain collider material - CLOSED 2026-12-13 (66a069357, "closed on that basis"), yet `audit-audio/SKILL.md:89` ("all part of open #6048"), `audit-exterior/SKILL.md:47` ("part of open #6048"),
    `audit-skyrim/SKILL.md:14` ("which stays open"), `audit-esm/SKILL.md:662` ("which stays OPEN") still call it open; `audit-physics:52` and `audit-fo3:71` already say closed.
  - `#7458` KF corpse heading - CLOSED 2026-12-12 (1859d9ada): `audit-ai/SKILL.md:17` "#7457 and #7458 stay open" (`audit-ecs:599` has it right; #7457 is still open).
  - `#7428` FogParam roles - CLOSED 2026-12-12: `audit-exterior/SKILL.md:37` "whether the original matches stays open, #7428".
  - `#7449` SpeedTree Phase 3 - CLOSED 2026-12-14: `audit-fo3/SKILL.md:100` ("#7449 is open") and `audit-speedtree/SKILL.md:95` ("3 (#7449, ...), 4 (#7450) and 5 (#7451) are open"); #7450/#7451 are open.
  - `#6662` M42 Phase 4 Wave 3 - CLOSED 2026-12-14: `audit-oblivion/SKILL.md:71` "#6662 stays open for the rest of that wave (CastMagic, the remaining Find classes)" (the skill's own `:120`/`:90` text treats CastMagic and object-type Find as done).
- **Description**: sampled all 68 distinct issue numbers within 100 characters of an open-state phrase ("still open", "stays open", "is open", "Known-open", "Existing", "open #") across `.claude/commands`
  and read the 37 CLOSED ones in context; the above are the ones where the skill genuinely calls the issue open. The reverse direction (207 "closed/fixed #N" claims) found none that are actually OPEN
  (the two regex hits, #6065 and #6350, are worded "open"/"part-shipped" and are correct). `audit-scripting:85`'s Known-open list was re-verified 2026-12-14 and is right.
- **Suggested Fix**: reword each to past tense with the closing commit; for #7428 and #6662 say what residue (if any) is tracked elsewhere. `_audit-validate.sh`'s closed-issue cue (#6383) missed these because the phrasing is "stays open" next to a hash, not "known open". Effort: small.

### Dimension 6: Stubs and placeholders

#### TD6-2026-12-23-01: Starfield research and workbench decoders (`RSPJ`, `parse_workbench_starfield`) are parsed and indexed but nothing reads them, and the consumer that read them was reverted
- **Severity**: LOW
- **Dimension**: 6 Stubs and placeholders
- **Location**: `crates/plugin/src/esm/records/index.rs:645` (`research_projects`), `crates/plugin/src/esm/records/dispatch_misc_gameplay_b.rs:201` (the writer), `crates/plugin/src/esm/records/misc/equipment.rs` (`parse_rspj`, `RspjRecord`, `parse_workbench_starfield`, `WorkbenchData::STARFIELD_{INDUSTRIAL,WEAPON,SPACESUIT,CHEMISTRY}`, `is_starfield_research_bench`), `crates/plugin/src/esm/records/dispatch_world_placement.rs:44-51`
- **Status**: NEW (feature phase tracked by open #7659, Crafting Phase 4; the debt remnant itself has no issue)
- **Age**: 5914a4b5a (2026-12-12) added parser + consumer; bc3b4afd9 (2026-12-13, "fix: make the engine binary build again") removed the consumer (`ResearchProject`, `ResearchProgress`, `plan_research`, the research menu page; `git grep -i ResearchProgress` is empty at HEAD) and left the parsers
- **Effort**: small (wire in Phase 4) / trivial (drop the unused half)
- **Description**: `research_projects` is filled for every Starfield load (82 RSPJ records, a row in the 121-row category table) and has no reader outside `crates/plugin/src/esm` (`git grep -nw research_projects` = writer, field, category-table row, one test comment). `parse_workbench_starfield` has no production caller: `dispatch_world_placement.rs:44` only runs `parse_workbench` for `Skyrim | Fallout4`, and `equipment.rs:351` says "Starfield's layout is not read by this". So the four `STARFIELD_*` bench-type consts and `is_starfield_research_bench` are reachable only from tests. The commit body of 5914a4b5a still lists "Research Menu UI ... Research Transaction ... ResearchProgress" as landed; none of it exists at HEAD.
- **Evidence**: `git grep -nw parse_workbench_starfield` -> `misc.rs:75` re-export + 5 test lines in `equipment.rs:787-807`. `docs/smoke-tests/crafting-starfield.sh` is phase-gated (`CRAFT_PHASE_LANDED=0`, SKIP) and `docs/engine/crafting.md:398` lists research as Phase 4, so no doc claims it is wired.
- **Impact**: Low. Parse-only data that costs a map and a decode per Starfield load; the risk is that Phase 4 starts from a decoder written against a consumer that is gone.
- **Related**: #7659 (OPEN, Phase 4), TD8-2026-12-23-02 (same pattern: scheduled/parsed with no producer or reader), bc3b4afd9
- **Suggested Fix**: Land Phase 4 (read `index.research_projects` in `crafting.rs` and dispatch `parse_workbench_starfield` for `GameKind::Starfield` in `dispatch_world_placement.rs`), or, if Phase 4 is not next, leave as is and publish nothing: this is an in-flight parser-ahead-of-consumer, not a false claim. Do not file separately if #7659 is scheduled this cycle.
- **Merge note**: Dim 8 listed `WorkbenchData::is_starfield_research_bench` and the four `STARFIELD_*` constants as new rows for open #8006 (accessors called only from tests). They are the same symbols; keep them here and do not add them to #8006.

### Dimension 7: Magic numbers

#### TD7-2026-12-23-01: The radiance-cache update pass's block-order constants are copied into a CPU mirror test that does not pin the shader
- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/shaders/radiance_cache_update.comp:56-64`; `crates/renderer/src/vulkan/radiance_cache.rs:821-832`
- **Status**: NEW
- **Age**: 8f2fc9ac4, 2026-12-17
- **Effort**: trivial
- **Description**: `updateBlockOfThread` shuffles the update blocks with `l -> (a * l + h) mod n`. The shader holds six literals: the two hash multipliers `2654435761u` and `2246822519u`, and four per-frame multipliers `4294967291ul / 4294967279ul / 4294967231ul / 4294967197ul`. The shader comment says "A CPU mirror in vulkan/radiance_cache.rs tests pins the constants and the bijection." The mirror retypes all six (`UPDATE_ORDER_MULTIPLIERS`, `frame.wrapping_mul(2654435761)`, `h.wrapping_mul(2246822519)`) and proves the bijection on its own copy. The only test that reads the update shader's text (`update_dispatch_covers_every_block`) checks the `local_size` line and nothing else. So the "pins the constants" claim is false.
- **Evidence**: `grep -rn 4294967 crates/renderer` finds only the shader and the mirror. The bijection needs `a` coprime with the thread count `n`; the shader comment argues it because each `a` is prime and above every thread count.
- **Impact**: Retuning a multiplier in the shader (or replacing one with a composite) can drop or repeat update blocks, which is the exact failure the mirror exists to catch. The mirror stays green because it tests its own copy. Nothing is wrong today.
- **Suggested Fix**: In `update_dispatch_covers_every_block` (or a sibling), `include_str!` the shader and assert it contains each mirror literal (`format!("{a}ul")` for the four multipliers, plus the two `u` hash constants). Then the shader's claim becomes true. Alternatively move the six numbers to `shader_constants_data.rs` (the generator has no `ulong` define kind today, so the text pin is cheaper).

#### TD7-2026-12-23-02: The radiance-cache buffer header is a positional six-word array with a bare `src_offset(16)`, and no test ties it to the two shader declarations
- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/src/vulkan/radiance_cache.rs:46-49,562-569,611`; header blocks at `crates/renderer/shaders/include/radiance_cache.glsl:69-77` and `crates/renderer/shaders/radiance_cache_resolve.comp:24-33`
- **Status**: NEW
- **Age**: `src_offset(16)` from 2894e6b34 (2026-12-07); the header layout from the cache's introduction
- **Effort**: small
- **Description**: Two shader files each declare `RadianceCacheBuffer` as six `uint` header words (`cacheEntryCount, cacheFrame, cacheLevelCount, cacheStaleFrames, cacheOccupancy, cacheEvictions`) followed by `entries[]`. The host mirrors that three ways: `CACHE_HEADER_WORDS = 6` with `write_header`'s positional `[u32; 6]` (field order only in a comment), `CACHE_ENTRIES_OFFSET = (6 * 4).next_multiple_of(16)` (host-only `assert_eq!(…, 32)`), and the telemetry readback `.src_offset(16) // cacheOccupancy at word 4` with `TELEMETRY_SLOT_BYTES = 8`. #7893's `radiance_cache_entry_glsl_is_the_host_stride` (`shader_contract_tests.rs:8757`) parses and pins `struct RadianceCacheEntry` in both shaders, but nothing parses the header block.
- **Evidence**: `grep -rn "RadianceCacheBuffer\|CACHE_HEADER_WORDS" crates/renderer/src` finds no test that reads the header fields. `src_offset(16)` is the only place `4 * 4` is spelled.
- **Impact**: Adding or reordering one header word in a shader (a new counter is the likely edit, the telemetry fields were added this way) shifts `entries[]` and the occupancy/eviction offsets. The host then writes the header and reads telemetry from the old offsets, and the entry array starts at the wrong place for one of the three passes. There is no failing test, and no validation error, since set 2 is not reflected (the #7893 doc says so).
- **Suggested Fix**: Extend the #7893 test: parse the scalar fields of `RadianceCacheBuffer` before `entries[]` in both shader copies, assert the count equals `CACHE_HEADER_WORDS`, the names match the order in `write_header`'s doc, and `cacheOccupancy` is word 4. Replace `src_offset(16)` with a named `CACHE_OCCUPANCY_OFFSET` (`4 * 4`) that the test also checks.

#### TD7-2026-12-23-03: The NVNM navmesh decoder spells its row strides as bare literals next to named flag offsets, and repeats them in the NAVM arms
- **Severity**: LOW
- **Dimension**: 7 Magic numbers (ESM sub-record sizes)
- **Location**: `crates/plugin/src/esm/records/misc/world/navigation.rs:561-566,569,574,579,601-606,616` (NVNM body) and `:407-450` (NAVM arms)
- **Status**: NEW
- **Age**: 99963a70e, 2026-12-13 (#7797, the Fallout 4 body added the `(21, FALLOUT4_FLAGS_AT, 11)` tuple); the NAVM arms are older
- **Effort**: small
- **Description**: The file already names its layout facts: `NVNM_MAX_DIVISOR`, `NVNM_VERSION_FALLOUT4`, and `NVTR_FLAGS_AT = 12` / `FALLOUT4_FLAGS_AT = 17`, whose doc says they are offsets in "a 16-byte NVTR … and Fallout 4's 21-byte" row. The strides those offsets sit inside are bare: `(21, FALLOUT4_FLAGS_AT, 11)` and `(16, NVTR_FLAGS_AT, 10)` pair a named offset with an unnamed stride, `rows(cur.counted(12).ok()?, 12)` types the vertex stride twice, and the door rows use `rows(cur.counted(10).ok()?, 10)` with hand-indexed `u16::from_le_bytes([r[0], r[1]])` / `u32::from_le_bytes([r[2]..r[5]])` / `[r[6]..r[9]]`, while `decode_nvtr_row` in the same file already uses `le_u32_at`. The 12-byte vertex and 16-byte NVTR strides recur in the NAVM arms (`rows_exact(data, 12)` l.407, `rows_exact(data, 16)` l.424), which are the same rows from the older record.
- **Evidence**: `decode_nvtr_row(r, flags_at)` reads `le_u32_at(r, flags_at)` and `w(i)` as `r[i * 2]`, so the stride and `flags_at` have to move together.
- **Impact**: A stride edit without the matching flag offset or index list either panics on `r[9]` (a parse of untrusted plugin data) or reads the flag word from the wrong bytes. The census-backed layouts are well commented, so this is a drift risk only.
- **Suggested Fix**: Add `NVTR_BYTES = 16`, `FALLOUT4_NVTR_BYTES = 21`, `NVEX_BYTES = 10`, `FALLOUT4_NVEX_BYTES = 11`, `NAVM_VERTEX_BYTES = 12`, `NVDP_PACKED_BYTES = 10` beside `NVTR_FLAGS_AT`, derive the flag offsets' doc from them, and read the door row through `le_u16_at` / `le_u32_at`.

### Dimension 8: Dead code and cruft

#### TD8-2026-12-23-01: `rnd2.rs` and `treetype.rs` are committed but reached by no `mod` declaration, and neither could compile
- **Severity**: LOW (the 2026-12-09 report already filed this class once, #8002; this is a second occurrence two weeks later)
- **Dimension**: 8 Dead code & cruft (uncompiled files; also a Dim 6 stub)
- **Location**: `byroredux/src/systems/rnd2.rs` (111 lines), `crates/core/src/ecs/components/treetype.rs` (46 lines); allowlist row `byroredux/src/save_io/registry_completeness_tests.rs:1109` (`("TreeType", ...)`)
- **Status**: NEW (open tracker for the feature: #7450 "SpeedTree geometry Phase 4: forests"; no issue names the files)
- **Age**: both files added by `8b31c2139` (2026-12-15, "feat(treetype): implement TreeType classification for billboard materials"); never declared by any `mod` line in their history (`git log -S'mod rnd2'` / `-S'mod treetype'` empty)
- **Effort**: small (delete) or medium (write the real system under #7450)
- **Description**: The module-reachability scan (every `.rs` outside `examples/tests/benches/bin` must be named by a `mod <stem>` in its parent `mod.rs`/`lib.rs`/`<dir>.rs` or a `#[path]`) finds exactly four unreached files: these two, plus `shader_constants_data.rs` / `shader_constants_gen.rs`, which are legitimate (`include!`d by `crates/renderer/build.rs:36-37`). `grep -rn rnd2` finds nothing; `TreeType` appears nowhere in `crates/core/src` outside `treetype.rs`, and `components/mod.rs` has no `treetype` line.
  Neither file would build if a `mod` line were added: `rnd2.rs` uses `once_lock::sync::OnceLock` (no such dependency in any `Cargo.toml`/`Cargo.lock`), `FixedMeshHandle` (no definition anywhere), `world.entity_mut(..)` (no such method in `crates/core`), reads `tt_q` outside the block that declares it, and keys a `HashMap` and calls `.copied()` on `TreeType`, which derives nothing (no `Copy`/`Hash`/`Eq`). `treetype.rs` also carries `pub const fn default_tree_type()` with zero callers. The registry allowlist row exists because `every_component_or_resource_impl_is_saved_or_explicitly_allowlisted` reads `impl Component for TreeType` out of the uncompiled file's text, so the guard now vouches for a component that does not exist.
- **Evidence**: reachability script `/tmp/audit/tech-debt/scratch_8/orphans.py`; `git grep -nE "once_lock|FixedMeshHandle|fn entity_mut"` returns no definitions; `git show --stat 8b31c2139` = these two files plus the allowlist line plus two `.claude/issues` notes.
- **Impact**: 157 lines that read as the shipped TREE-RND-002/003 implementation (module docs cite the PRD requirement IDs, `docs/prd/speedtree-geometry.md:419-422`) while doing nothing; the next person wiring #7450 inherits code that fails on first build and an allowlist row that mislabels it.
- **Related**: #8002 (same class, closed by wiring, not by a guard), #7450, `docs/prd/speedtree-geometry.md` TREE-RND-002/003.
- **Suggested Fix**: Delete both files and the allowlist row, and let #7450 write the system against the real tree classification; or land them only with `mod` lines and a compiling body. Add a `workspace_hygiene_tests` guard ("every `.rs` file under `crates/ byroredux/ tools/` is reached by a `mod`/`#[path]`/`include!`, minus a two-entry allowlist for `shader_constants_*`") so a third occurrence fails CI instead of an audit; there is no such guard today (`grep` of `workspace_hygiene_tests.rs` for reachability/orphan finds nothing).

#### TD8-2026-12-23-02: Partial fix of #8002: gait and transition systems are compiled and scheduled every frame, but nothing produces their data, and 12 new `allow(dead_code)` sites hide the gap
- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (`allow(dead_code)` 52 -> 64; also a Dim 6 stub)
- **Location**: `byroredux/src/systems/gait.rs:14,18,90,96`; `byroredux/src/systems/transition.rs:18,22,173,182`; `byroredux/src/components/ai_anim.rs:324,333,350,469`; scheduled at `byroredux/src/boot/schedule/pre_physics.rs:159,165`
- **Status**: Regression of #8002 (closed 2026-12-10 by wiring the modules; the wiring half landed, the data half did not). Producers belong to #7438 (OPEN, "Natural movement Phase 2: gaits and transitions"); the dead leftovers below are not tracked.
- **Age**: wired by `8f082597c` (2026-12-09) / `c477172c2` (Fix #8039, 2026-12-14); allows added in the same window. Every one of the 12 is a NEW site vs b83efe25f; the other 52 are unchanged.
- **Effort**: small (delete the dead leftovers), medium (the producers, #7438's job)
- **Description**: `gait_selection_system` and `transition_system` are now registered as `add_exclusive` in `Stage::PrePhysics`. Both iterate `world.query::<LocomotionSet>()`; no code ever inserts a `LocomotionSet` (`git grep -nw LocomotionSet` outside the two files and `ai_anim.rs`: one test-allowlist string), because `resolve_locomotion_set`, the only constructor, has zero callers. `transition_system` returns at its first line since no `TransitionConfig` resource is ever inserted. So both systems are per-frame no-ops, which #8039 ("INC-12: the newly registered gait system would panic once it had data (latent)") already assumed. Triage of the 12 new `allow(dead_code)` sites:
  - still dead, deletable now: `make_gait_selection_system`, `make_transition_system` (the schedule registers the bare `fn`; `git grep -nw` = definition only), `extract_clip_velocity` (no caller; its job, velocity carryover, is not implemented: `carried_velocity` is always `Vec3::ZERO`), the four constants `GAIT_MIN_SPEED`, `GAIT_HYSTERESIS`, `TRANSITION_DISCONTINUITY_BOUND`, `TRANSITION_VELOCITY_BOUND` (no reader; `LocomotionSet::select_gait` re-declares `8.0` and a local `const HYSTERESIS: f32 = 0.15` instead of reading `GAIT_MIN_SPEED`/`GAIT_HYSTERESIS`, so the two copies can drift);
  - dead only until #7438 lands its first producer: `resolve_locomotion_set` (also carries `_skeleton_root: EntityId`, never read), and the types `GaitClip`, `GaitType`, `LocomotionSet`, `TransitionState`, whose allows come off when it is called. `select_gait(.., _heading, ..)` is always passed `0.0` (gait.rs:76), the MOT-GAIT-001 heading placeholder.
  `match_step_phase` returns `true` without matching anything and says phase matching "is handled by gait_selection_system"; `gait_selection_system` has no phase code.
- **Evidence**: `git grep -nw` for each symbol (results above); `registry_completeness_tests.rs:1106-1107` say `LocomotionSet` is "resolved at actor spawn ... via resolve_locomotion_set" and `TransitionConfig` is "built at import from HKX transition effects": neither is true at HEAD.
- **Impact**: Two scheduled systems cost a query setup per frame for nothing and read as shipped MOT-GAIT/MOT-TRN behaviour; the `allow(dead_code)` attributes keep rustc from reporting what is genuinely unreferenced; the constants/literals pair is drift bait.
- **Related**: #8002, #8039, #7993 (derived_motion never written; `AnimationClip::derived_motion` is still always `None`), #7438, #7435.
- **Suggested Fix**: Delete the two `make_*` factories, `extract_clip_velocity` and the four constants (or have `select_gait` read the first two), drop `_skeleton_root`, and correct the two allowlist reasons to say "no producer yet (#7438)". Leave `resolve_locomotion_set` and the four types, each with a one-line `// dead until #7438` reason on its `allow`, so the allow carries a removal condition. Optionally gate the two `add_exclusive` lines on the producer landing.

#### TD8-2026-12-23-03: Ten `adapt_papyrus_game_*_virtual` functions in `byroredux-sdk` are called by nothing (eight not even by a test)
- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (zero-caller `pub fn` in a library crate)
- **Location**: `crates/sdk/src/virtual_legacy_index.rs:415-540` (`adapt_papyrus_game_get_mod_by_name_virtual`, `_get_mod_name_virtual`, `_get_form_from_file_virtual`, `_get_mod_count_virtual`, `_is_plugin_installed_virtual`, `_get_light_mod_count_virtual`, `_get_light_mod_by_name_virtual`, `_get_light_mod_name_virtual`, `_get_light_mod_dependency_count_virtual`, `_get_nth_light_mod_dependency_virtual`) and `VirtualLegacyIndex::get_source` (`:324`)
- **Status**: NEW
- **Age**: `e7ae0d915` (2026-12-16, "Implement Virtual Legacy Index ... (LMC-ID-005)"); clippy touch-up `148a890f1`
- **Effort**: small
- **Description**: The live `Game.GetModByName` / `GetModCount` / `GetModName` ... natives call the catalog-based family `byroredux_sdk::compatibility::adapt_papyrus_game_*` (`crates/scripting/src/fragment/vm/natives/game_utility.rs:255-266`). Only the ObScript path uses the virtual index (`adapt_virtual_legacy_obscript_load_order`, `crates/scripting/src/obscript_more/extras.rs:422`). The ten `_virtual` Papyrus adapters are a parallel, unrouted copy: `git grep -nw` of eight of them returns the definition alone; `get_mod_by_name_virtual` and `get_mod_name_virtual` are called only from `virtual_legacy_index.rs` tests (`:659-686`). `get_source` has no caller at all.
- **Evidence**: `git grep -nE "adapt_papyrus_game|virtual_legacy" -- crates/scripting docs` shows the scripting side calling only the non-`_virtual` names.
- **Impact**: Roughly 130 lines of `pub` surface that an `/audit-scripting` or SDK reader will take for the Papyrus-over-254-plugins answer when the VM does not route through it. If the owner intends the VM to switch to the virtual index when the catalog exceeds the 8-bit limit, that is a wiring gap for #6670 / `docs/engine/plugin-loading.md:203`, not a deletion.
- **Related**: #6670 (LMC Phase 1), LMC-ID-005.
- **Suggested Fix**: Ask the owner which family is canonical. If the catalog path, delete the ten adapters, their two tests and `get_source`; if the virtual path, route `game_utility.rs:255-266` through them and delete the catalog twins.
- **Merge note**: `VirtualLegacyIndex::get_source` (`:324`), which Dim 6 found with zero references, is part of this finding. The sdk test that fails in CI (TD9-2026-12-23-01) belongs to the same family.

#### TD8-2026-12-23-04: The non-blocking `--all-targets` clippy lane is red at 77087f049: 19 lints in five crates, all in test code
- **Severity**: LOW (lower-priority bucket per the skill; the blocking `cargo clippy --workspace --keep-going -- -D warnings` step finished green in the same job, no `error` lines)
- **Dimension**: 8 Dead code & cruft (clippy gate, non-blocking lane)
- **Location**: from job 158890399714 (run 51421316838, still in progress at audit time), step `cargo clippy --workspace --all-targets --keep-going -- -D warnings`:
  - `crates/spt/src/generate/tests.rs:1453` unused `mut`;
  - `crates/renderer/src/radiance_cache.rs:385,538` assertions on constants; `crates/renderer/src/vulkan/cloud_noise/metrics.rs:533` `chunks_exact` with a constant size, `:1448` loop variable `repeat` indexes `means[k]`;
  - `crates/scripting/src/fragment/vm/tests.rs:6` and `crates/scripting/src/obscript_more/tests.rs:6` unused import `GlobalSlot as PluginGlobalSlot`; `crates/sdk/src/virtual_legacy_index.rs:560` unused import `FormRef`;
  - `byroredux/src/systems/travel.rs:1572,1606,1645,1675` hex literals not in equal groups; `byroredux/src/cornell/recede_lab.rs:197` assertion on a constant; `byroredux/src/systems/eat_sleep.rs:1389,1504` field assignment after `Default::default()` and `:1453,1494` `type_complexity`; `byroredux/src/systems/sandbox.rs:983` `type_complexity`, `:1003` field assignment.
- **Status**: NEW (the earlier re-zeroings #7530, 3c9949ec9 are closed; this is accumulation since; the lane's own annotation reads "test/example-target lints have accumulated (non-blocking, #5621 / #6492)")
- **Age**: eat_sleep.rs, sandbox.rs and travel.rs are all touched by the head commit `77087f049`; metrics.rs by the same commit; the rest not dated (budget)
- **Effort**: trivial per site, small in all
- **Description**: 1 + 4 + 3 + 11 = 19 `error` lines (the bin's "11 previous errors" = travel 4 + recede_lab 1 + eat_sleep 4 + sandbox 2). Because `byroredux-spt`, `byroredux-renderer`, `byroredux-scripting` and `byroredux-sdk` fail as "lib test" targets, their remaining test-target lints are not shown either; this list is a lower bound.
- **Impact**: Hides further test-target lints behind the first failure per crate; the lane stays red-but-green-reporting until someone sweeps it, the usual accumulation pattern.
- **Suggested Fix**: One sweep commit (`cargo clippy --workspace --all-targets --keep-going` in a side target dir, per the `--keep-going` note), then re-read the crates it unhid.

### Dimension 9: Test hygiene

#### TD9-2026-12-23-01: `virtual_index_papyrus_get_mod_by_name_light` has failed since the commit that added it (2026-12-16), so `main` CI has not been green for 66 consecutive runs and three later breakages hid behind it
- **Severity**: LOW (tech-debt default; no production defect, trivial fix. The lane has been red for eight days and the later breaks TD9-02..05 hid behind it, so it leads the quick-win queue)
- **Dimension**: 9 Test hygiene
- **Location**: `crates/sdk/src/virtual_legacy_index.rs:665-673` (test), `:415-421` (`adapt_papyrus_game_get_mod_by_name_virtual`)
- **Age**: e7ae0d915 (2026-12-16, "Implement Virtual Legacy Index", LMC-ID-005). 148a890f1 (2026-12-16) knew of it: its message says the suites "pass apart from one sdk test that was already failing (virtual_index_papyrus_get_mod_by_name_light)". Nothing touched the file after.
- **Status**: NEW (no issue names the test: `gh issue list --state all --search virtual_index_papyrus_get_mod_by_name_light` is empty)
- **Effort**: trivial
- **Description**: The test asserts `adapt_papyrus_game_get_mod_by_name_virtual(&index, "Missing.esl") == 0xFFFF`. The adapter returns `LEGACY_OBSCRIPT_MISSING_MOD_INDEX` (255) for any name `get_virtual_index_and_kind` does not know, because an unknown name has no kind; only an *overflow* light plugin returns `PAPYRUS_GAME_MISSING_LIGHT_MOD_INDEX` (0xFFFF) (doc at `:412-414`). CI panics `left: 255, right: 65535` at `virtual_legacy_index.rs:672`.
- **Evidence**: run 51363075769 log: `test result: FAILED. 120 passed; 1 failed` for `byroredux-sdk` in both `cargo test --workspace --no-fail-fast` and the lock-order step. `gh run list --branch main --workflow CI`: last green run is bbec28bfb (2026-12-15 21:33Z); of the 72 runs since, 66 failed, 5 were cancelled, 0 succeeded; the first failure is e7ae0d915 itself.
- **Impact**: Same class as TD9-2026-12-09-01 (#8010, closed): the lane stays red, so a later red test is not noticed. In the window the lane went red for three more independent reasons (TD9-02, TD9-03, TD9-04) that nobody saw as new.
- **Related**: #8010 / #8011 (the prior report's red-lane findings, closed), LMC-ID-005
- **Suggested Fix**: Decide the contract from the SKSE `GetModByName` text, then change one side: either the test expects 255 for a name not in the index (an unknown name has no kind), or the adapter infers `.esl` from the extension. Do not leave the failure acknowledged-but-unowned; file it and make the CI lane the gate.
- **Merge note**: the test lives in `crates/sdk/src/virtual_legacy_index.rs`, the file whose unrouted Papyrus adapters are TD8-2026-12-23-03. If the owner deletes that adapter family, this test goes with it.

#### TD9-2026-12-23-02: `every_inspectable_component_is_registered` fails because `SleepSurface` carries the `inspect` derive but has no debug registration
- **Severity**: LOW (same lane as TD9-01)
- **Dimension**: 9 Test hygiene
- **Location**: `crates/debug-server/src/registration.rs:748` (test, scan at `:725-750`); component at `crates/core/src/ecs/components/furniture.rs:118-129`; registration site `crates/debug-server/src/registration.rs:217-222` (next to `Furniture`, `Seated`)
- **Age**: 869d93f9f (2026-12-23, "lay Fallout 4 sleepers down on a decoded lying-down enter clip")
- **Status**: NEW (same class as #4755, which the test's own message cites; and as TD9-2026-12-09-01/02: a commit verified by the bin's tests only)
- **Effort**: trivial
- **Description**: The commit added `SleepSurface` with `#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]` and added it to `byroredux/src/save_io/registry_completeness_tests.rs` (so the bin's guard was satisfied), but not to `register_components` in the debug-server crate. The roster test scans core's component sources for the derive and requires `register_component::<Name>` in `registration.rs`.
- **Evidence**: run 51363075769: `["SleepSurface"] carry the inspect derive but have no debug registration — byro-dbg cannot inspect them (#4755)`, `test result: FAILED. 28 passed; 1 failed` for `byroredux-debug-server`, in both test steps. `git log -S SleepSurface` over registration.rs is empty.
- **Impact**: `byro-dbg` cannot inspect the component that selects a sleeper's enter clip, the thing the commit's own feature needs to debug; and the lane is red (TD9-01).
- **Related**: #4755, TD9-2026-12-09-01 (the `-p byroredux --bin byroredux`-only verification gap named in CLAUDE.md §Toolchain)
- **Suggested Fix**: Add `register_component::<SleepSurface>(registry, "SleepSurface", vec![]);` beside `Seated` (`registration.rs:222`). Process: a core component change needs `cargo test -p byroredux-debug-server` in the verify recipe, or CLAUDE.md's "verify any `byroredux/src/` change this way" line should say `--workspace` after adding a component.

#### TD9-2026-12-23-03: `a_seat_holding_a_pose_pauses_the_graph_until_it_lets_go` holds an `AnimationPlayer` guard while reading `AnimationStack`, which the lock-order detector aborts
- **Severity**: LOW
- **Dimension**: 9 Test hygiene
- **Location**: `crates/scripting/src/animation_graph.rs:2102-2108` (the `player = world.get::<AnimationPlayer>(3)` block; `world.get::<AnimationStack>(3)` at `:2105`)
- **Age**: 374607963 (2026-12-22, "seat Fallout 4 actors on a decoded sit-enter clip and pause their behaviour graph")
- **Status**: NEW (same class as closed TD9-2026-12-09-02 / #8011: a test's hoisted guard inverting an order the process already settled)
- **Effort**: trivial
- **Description**: Inside the second-to-last block the test binds `player` and, with it still alive, calls `world.get::<AnimationStack>(3)`. Earlier steps of the same process observed `AnimationStack` -> `AnimationPlayer`, so the second step's graph closes a cycle. Single-threaded this cannot deadlock; it is the test's own guard scope.
- **Evidence**: run 51363075769, lock-order step: `attempted acquisition of AnimationStack while holding AnimationPlayer ... cycle AnimationStack -> AnimationPlayer -> AnimationStack`, frame 9 `./src/animation_graph.rs:2105:27`; `test result: FAILED. 1648 passed; 1 failed` for `byroredux-scripting`. It passes in the first step.
- **Impact**: Red second step; the wrapper prints "a real lock-order cycle" for a test-ordering slip (#4603).
- **Related**: #8011 (closed, same shape), #4982, #313 / #2675
- **Suggested Fix**: Read the tuple into a local (`let held = { let p = world.get::<AnimationPlayer>(3)...; (p.clip_handle, p.local_time, p.playing) };`) before the `AnimationStack` read, or drop `player` first. Run `BYRO_LOCK_ORDER_CHECK=1 cargo test -p byroredux-scripting animation_graph::` before pushing a test that holds two ECS guards.

#### TD9-2026-12-23-04: the Skyrim profile row ships `FurnitureOwnership::Open /* TEMP_AB */`, which fails the test added in the same commit
- **Severity**: LOW (the lane is red; the marker is a leftover A/B toggle in a shipped rules table)
- **Dimension**: 9 Test hygiene
- **Location**: `crates/core/src/character/profile.rs:710` (row) and `:1834-1846` (`furniture_ownership_follows_each_games_own_text`, expects `HeldOnly` for `CharacterRulesProfile::SKYRIM`)
- **Age**: 77087f049 (2026-12-23, titled "Refactor cloud shader logic and improve documentation" although 8 of its 16 files are inventory/AI/CHARAL code)
- **Status**: NEW
- **Effort**: trivial
- **Description**: The commit introduced `FurnitureOwnership` (`Open` / `BedsOfOtherNpcs` / `HeldOnly`) and its table test in the same hunk. The test expects Skyrim and Fallout 4 `HeldOnly` (CK *Find*, *Sandbox*); the Skyrim row is `Open /* TEMP_AB */`. `TEMP_AB` appears nowhere else (`git grep TEMP_AB`).
- **Evidence**: run 51421316838 (at 77087f049), job `Clippy + feature gates`, step `cargo test (core without parallel-scheduler)`: `character::profile::tests::furniture_ownership_follows_each_games_own_text` panics at `profile.rs:1846` `assertion left == right failed: Skyrim, left: Open, right: HeldOnly`. The `Test + lock-order detector` job of the same run was still in progress; it runs the same core suite, so it will fail the same way.
- **Impact**: A new red in the default lane, and the enum's own doc says Skyrim is `HeldOnly` while the table row (which `eat_sleep`/`sandbox`/`find_package` read in the same commit) says `Open`. The one-line commit message gives no hint, so a reader of the log cannot find the change.
- **Merge note (orchestrator, run 51421316838 finished after the Dim 9 read)**: the same row also fails six `byroredux` bin tests, all built through `owner_aware_sleeper_under(CharacterRulesProfile::SKYRIM)` (`byroredux/src/systems/eat_sleep.rs:1397`): `eat_sleep::tests::{a_bed_the_package_names_is_taken_whoever_owns_it, a_piece_a_travel_or_find_package_names_is_seated_whoever_owns_it, a_sleeper_takes_the_nearest_bed_it_may_use, a_sleeper_whose_every_bed_belongs_to_another_idles_and_reserves_nothing}`, `find_package::tests::a_furniture_search_skips_a_piece_another_npc_owns` and `sandbox::tests::a_sandboxer_passes_over_a_chair_another_npc_owns` (4852 passed, 6 failed in the `Test + lock-order detector` job). One cause, seven red tests. The shared checkout had uncommitted edits to `crates/core/src/character/profile.rs` when this audit started and 77087f049 may have absorbed them, so check whether the `TEMP_AB` marker is a deliberate A/B experiment before restoring the row.
- **Related**: #6660 (the issue the test cites), `docs/engine/npc-spawn-ai-packages.md`
- **Suggested Fix**: Restore `FurnitureOwnership::HeldOnly` on the Skyrim row (or, if the experiment's result is "Skyrim is open", change the enum doc, the test and `npc-spawn-ai-packages.md` together and delete the marker).

#### TD9-2026-12-23-05: a new test-harness helper in `cloud_noise/metrics.rs` took over `deck_table`'s doc, which fails the `Text-source integrity` job
- **Severity**: LOW (the job is red; the splice is a doc, not behaviour)
- **Dimension**: 9 Test hygiene (the file is `#[cfg(test)] mod metrics;`, `crates/renderer/src/vulkan/cloud_noise.rs:328-329`, so this is a test-doc splice; Dim 3 should not file it again)
- **Location**: `crates/renderer/src/vulkan/cloud_noise/metrics.rs:617-621` (doc block + `fn opaque_follows_coverage`) and `:642` (`unsafe fn deck_table`, now with no doc)
- **Age**: d44366090 (2026-12-21) wrote `/// The deck's own numbers (§8 of the PRD): one row per sky.` above `deck_table`; 77087f049 (2026-12-23) inserted `opaque_follows_coverage` and its own doc directly below that line (blame lines 617-621).
- **Status**: NEW
- **Effort**: trivial
- **Description**: The new helper's doc now reads "The deck's own numbers (§8 of the PRD): one row per sky. CLD-WX-003: a type 0 deck renders opaque within ..." and the helper is documented as the deck table; `deck_table` lost the line. `scripts/check-rust-doc-owners.py` is built to catch exactly this transfer.
- **Evidence**: run 51421316838 (77087f049), job `Text-source integrity`, step "Check Rust doc comment ownership in the change range": `crates/renderer/src/vulkan/cloud_noise/metrics.rs:621: opaque_follows_coverage picked up documentation from deck_table`, exit code 1.
- **Impact**: A red hosted gate on every push until fixed; the table's doc is wrong for both functions.
- **Suggested Fix**: Move the "deck's own numbers" line down to sit directly above `unsafe fn deck_table` (`:642`) and keep the CLD-WX-003 lines on `opaque_follows_coverage`.

## Deferred

- **TD8-02** (and the `derived_motion` leg of the closed #7993) waits on the natural-movement PRD's open phase, #7438 (gait and transition producers), under #7435. The cheap half, deleting the dead leftovers, does not.
- **TD8-03** is the owner's call: which Papyrus `Game.*` adapter family is canonical, the catalog family the VM calls today or the virtual-index family written for LMC-ID-005 (#6670, `docs/engine/plugin-loading.md:203`). Deleting the unrouted ten also removes TD9-01's failing test.
- **TD6-01** waits on Crafting Phase 4, #7659. Do not file it separately if Phase 4 is scheduled this cycle.
- **TD9-04:** the shared checkout carried uncommitted edits to `crates/core/src/character/profile.rs` when the audit started, so `TEMP_AB` may be an experiment in progress. Ask before restoring the row.
- **TD2-04** touches the SpeedTree generator, which the open SpeedTree PRD phases (#7450, #7451) are still changing; do it between phases.

## Already tracked (evidence only, not filed)

Issues from the 2026-12-09 report that are still open, with their state at 77087f049:

- **Fixed in code, close them:**
  - **#7985** (`animation.md` KFM state machine): `animation.md:7` and the "State machine: None" row now say the opposite; fixed by 54d675f7d.
  - **#7996** (far-sun shadow tunables): 955019e8c added `FAR_SUN_REACH`, `FAR_SUN_MAX_TAPS`, `FAR_SUN_RAMP_WIDTH` and four more to `shader_constants_data.rs`, and both shaders use them. Residue: the clamp bounds `4/80`, `60/420` and the edge fade `6.0` stay inline in one shader with no counterpart. The data-file comment at `shader_constants_data.rs:1452-1471` ("bare literals that the shaders currently embed") is now stale.
  - **#7998** (radiance-cache workgroup and slice sizes): 35ad5fa2d made resolve one thread per entry and named `UPDATE_WORKGROUP_SIZE` / `RESOLVE_WORKGROUP_SIZE`, and `update_dispatch_covers_every_block` / `resolve_dispatch_covers_every_entry` pin each shader's `local_size` text. Close it, or re-scope to "move the two names into `shader_constants_data.rs`".
- **Still true:**
  - **#7986** (`GpuRayBudget` anchors): `radiance-cache.md:35` links a heading now titled "448 bytes", and `shader-pipeline.md:938` still names `lodFragments`... for `rtLodFragments`.... TD3-03 is a second defect in the same row.
  - **#7987** (`sneak-detection.md` §7 "Today" column names deleted sight tests).
  - **#7988** (engine index and status headers). Extended: `radiance-cache.md:3` says PROPOSED although the cache update and resolve passes are built, and `index.md` has no row for `locomotion-baseline.md`, `radiance-cache.md` or `xwma-phase0-findings.md`.
  - **#7989** (docs cite user-global memory notes): 13 gate rows, plus `feedback_format_translation.md` named as a file in eight `docs/engine` pages.
  - **#7997** (Worley-fBm weights 0.625 / 0.25 / 0.125 at `clouds.glsl:374,391,448` and `generate.rs:31`).
  - **#7999** (the window-pane `4.0 *` at `triangle.frag:1983`).
  - **#8006** (ten `pub` accessors called only from tests): add `PhysicsWorld::spawn_fixed_trimesh_box` (`crates/physics/src/world/mod.rs:621`, a test helper in a production `impl`). The Starfield workbench rows Dim 8 proposed are TD6-01 instead.
  - **#8012** (assertion-free census probes `ai_package_census.rs` and `window_daylight_card_census`).
  - **#8013** (source-scan tests with no classification row): six more have landed since the 35 counted on 2026-12-09, none with a "why no runtime form" sentence: `cell_loader/load_order.rs:2317`, `memory_report/other.rs:162`, `ownership_sample_tests.rs:194`, `renderer/src/shader_constants.rs:1644`, `vulkan/radiance_cache.rs:935` and `vulkan/volumetrics/noise.rs:538`. The first three read like candidates for a runtime form.
- **Other open issues the findings lean on:** #7438 (natural movement phase 2: gaits and transitions), #7659 (Crafting Phase 4), #7450 / #7451 (SpeedTree geometry phases 4 and 5), #6670 (LMC Phase 1).

## Not verified

- No local Clippy, machete or test run. The gate state is CI's: run 51363075769 for 725cd9ea8 and run 51421316838 for 77087f049, with each failing site re-read in the snapshot. The blocking clippy step and `cargo machete --with-metadata` were green in both. The per-test failure list in TD9-01 to TD9-04 was read from the 77087f049 run's failed-job logs.
- Whether TD9-01's expected value (255 or 0xFFFF) is the right contract was not decided from SKSE documentation; the finding names both sides.
- Golden-image staleness against the 20 shader commits since the last report: needs a Vulkan run, and the golden lane is manual-only.
- Dim 1's function and nesting figures come from a scratch scanner, not `function_line_count`, and `clippy::cognitive_complexity` was not run. The pin tests were not run.
- Dim 2 read the nif block and ESM record families by scan only, not line by line against siblings, and did not compare `crates/sdk/src/virtual_legacy_index.rs` with its neighbours.
- Dim 3 did not re-measure `docs/engine/game-compatibility.md` against ROADMAP's matrix or any `docs/feature-matrix.md` row but the combat one, and did not read `docs/prd/` beyond the two pages that name the deleted `combat.rs`.
- Dim 4 did not sample audit reports dated before 2026-06-07 (not evidence either way, #3875) or re-measure `_audit-owners.md`'s 494 rows beyond the one the gate flags.
- Dim 6 did not finish the resource half of "inserted but never read" (the heuristic was too noisy) or re-walk the record types older than the eight newest.
- Dim 7 did not scan per-game numeric tables duplicated across ESM records or re-sweep old shader includes outside the delta.
- Dim 8 did not re-sweep pre-existing zero-caller `pub` items beyond the delta, and its reachability script does not look at `include_str!` targets.

Suggest: `/audit-publish docs/audits/AUDIT_TECH_DEBT_2026-12-23.md`

## Appendix: per-dimension carried items, measurements and coverage

Verbatim from the dimension agents (Dim 5 is the orchestrator's own pass). IDs inside refer to this report's findings.

### Dimension 1 — File / Function / Module Complexity

**Carried**

None. All three 2026-12-09 Dimension 1 findings are closed and their fixes hold: #7969 (combat split: `combat/mod.rs` has 6 `pub(crate) use <child>::*` globs, largest child `common.rs` 527), #7970 (`cloud_noise/metrics.rs` is in `prod_loc.sh`'s list and in the self-test, which prints ok), #7971 (`transfer_loot` 148 lines, depth 4).

**Measurements**

**Primary bucket (>2000 production LOC): 1**, `crates/renderer/src/shader_constants_data.rs` 3925 (3832 at b83efe25f; +93 in 11 commits). It is a generated-style data table: wants a static table or generation, not a split (SKILL rule); not filed. **Secondary bucket (total LOC >2000): 102** files, equal to baseline.txt (`wc -l` re-run); none has its own prod_loc over 2000.

**Watch list (prod LOC >= 1900), vs the 2026-12-09 report:**

| file | now | b83efe25f | delta | to the line |
|---|---:|---:|---:|---:|
| `asset_provider/material/merge.rs` | 1983 | 1982 | +1 | 17 (TD1-01) |
| `app_step.rs` | 1968 | 1968 | 0 (no commits) | 32 |
| `systems/character.rs` | 1952 | 1953 | -1 | 48 |
| `plugin/esm/records/items.rs` | 1943 | 1914 | +29 (3 commits: #7761 craft XP 75005fef9, #8000, #7840 sigil stones) | 57 |
| `vulkan/buffer.rs` | 1933 | 1929 | +4 | 67 |
| `context/build_and_upload_instances.rs` | 1931 | 1926 | +5 | 69 |
| `physics/src/world/mod.rs` | 1906 | 1865 | +41 (3 commits), newly in the >=1900 band | 94 |

Below the band but growing: `plugin/esm/records/index.rs` 1858 (+68), `commands/scene.rs` 1811 (+42), `cell_loader/spawn.rs` 1792 (+11), `save_io/live_load.rs` 1705 (+30); and `plugin/esm/cell/index.rs` 1611, **+297 since b83efe25f (1314)**, the fastest grower, from the Memory Residency Phase 6 locator work (10 commits, 338898256 to a2c606043; Phase 7 #7723 is still ahead), 389 lines from the line. No file crossed 2000. Axes read for the near-line rows, for the next audit: `items.rs` is three record families (combat gear `parse_weap`/`parse_armo`/`parse_ammo` plus `WeaponAttack`/`WeaponVats` `:33-1184`, the FO4 OMOD/CMPO crafting block `:1280-1466`, consumables and misc `parse_alch`/`ingr`/`appa`/`scrl`/`book`/`note` `:1486-1943`), the by-record-family axis of #6947; `app_step.rs` is one `impl App` whose cell-transition and arrival group (`step_cell_transition` 138, `load_exterior_arrival` 93, `apply_replay_cell_transition` 87, from `:1397` to the end of the production region at `:1945`) is the cohesive extraction.

**combat/ (#7969):** children by prod LOC: `common.rs` 527, `experience.rs` 460, `input.rs` 441, `death.rs` 361, `damage.rs` 205, `defense.rs` 112, `mod.rs` 35 (sum 2141 vs the single file's 2044: +97 from Mod Exp, craft XP and the ragdoll corpse fix). None near 1500. Hub `pub use` count: 6.

**Previously split directories, children re-measured (none grown back over 2000):** `npc_spawn/ai_package.rs` 1817 (unchanged net, 3 commits), `npc_spawn/resumable/runtime.rs` 1623 (0), `npc_spawn/loot_appearance.rs` 1338 (0), `save_io/live_load.rs` 1705 (+30, 6 commits), `resources/telemetry.rs` 1555 (0), `texture_registry/`: `mod.rs` 1402, `upload.rs` 1164, `streaming.rs` 983, `descriptors.rs` 645; `app_frame.rs` 1381, `app_frame/groundcover.rs` 371, `ui_overlay.rs` 338; `app_events.rs` 1260, `harness.rs` 606; `app_step/streaming.rs` 301; `core/ecs/resources/mod.rs` 206, `capture.rs` 265; `input_actions.rs` 1095, `interaction.rs` 1115; `fragment/vm/interp.rs` 1536 (0). New split since the last report, `byroredux/src/material_translate/` (from 2026-12-13): `core.rs` 384, `water.rs` 377, hub `mod.rs` 173.

**Function size pins, re-measured at 77087f049 (code lines / pin):** zero margin: `advance_actor_synth` 151/151, `build_inject_pass` 150/150, `create_froxel_volumes` 164/164, `build_integration_pass` 128/128, `volumetrics::new_inner` 69/69, `advance_runtime_unit` 22/22, `flush_upload_batch` 43/43, `collect_static_mesh_draws` 112/112, `step_skyrim_items` 16/16 and the four sibling `scaleform_items` pins (41, 53, 47, 67, all exact). Within 3: `render_one_frame` 492/494, `build_blas_batched` 146/148, `build_pipelines_and_finish` 378/380, `import_embedded_animations` 103/106, `load_references_budgeted` 253/256, `record_skinned_blas_refit` 100/103. None over its pin (no pin test fails on size). No pinned function was touched since b83efe25f except `draw_frame` (330/409, shrank from 349) and `build_and_upload_instances` (255/281). All exact-zero pins were set exactly at the measured size by their own split commits, so they are deliberate, not stale.

**Functions over 200 code lines:** 114 in the tree at 77087f049 (93 excluding `examples/` census tools and the test-gated `cloud_noise/metrics.rs::measure`; 17 over 300). Largest: `render_one_frame` 492 (pinned), `quest_alias.rs::refresh_bindings` 455, `water.rs::apply_buoyancy_with_scratch` 432 (pin 441, margin 9). Diffed over the changed files: nothing crossed 200 in the window; new or re-homed over-200 functions: `plugin/esm/records/parse.rs::parse_with_reader` 352 (the 342-line `parse_esm_with_options` renamed behind a new wrapper, +10), `cell/placed_decode.rs::decode_placed_ref` 274 (extracted from `parse_refr_group_inner` 335, which is now smaller). Grew substantially: `travel_system_inner` +54 (TD1-02), `cloud_noise/metrics.rs::measure` +126 (test-only, ignored), `spt/generate/params.rs::read` 131 -> 174 (+43, under 200). Shrank: `install_scene_runtime_tables` -32, `draw_frame` -19, `resolve_mesh_paths_with_pre_merge` -56, `radiance_cache.rs::new` -39.

**Nesting (brace depth >= 6 below the fn body, non-test):** 179 functions in the tree, 131 outside `examples/` and `tools/`; this brace measure counts struct literals and closures as levels, so it over-counts against the "blocks" rule used by #7971. Diffed over the changed files, new at >= 6: `from_repr` (TD1-03) and three `cloud_noise/metrics.rs` test fns; `hud.rs::launch_hud` grew 122 -> 148 at an unchanged depth 6.

**Match arms >= 50:** `ui_input.rs:253` 134, `translate/effects/model.rs:996` 106, `input_actions.rs:338` 102, `papyrus/token.rs:371` 84, `condition/eval.rs:587` 83 (79 at b83efe25f; the only one that moved, +4), `ui_input.rs:394` 80, `native-ui/mcm.rs:431` 75, `hud_feed_paths.rs` example 57, `pex/opcode.rs:126` 51. All pre-existing dispatch tables; none new.

**`pub use` hubs over 20** (top-level `pub use` lines): `scripting/lib.rs` 69, `core/ecs/components/mod.rs` 49, `byroredux/cell_loader.rs` 40, `byroredux/systems.rs` 34 (32 at b83efe25f, +2), `plugin/esm/records/mod.rs` 32, `core/character/mod.rs` 26, `plugin/esm/records/misc.rs` 23 (22, +1), `scripting/fragment.rs` 21. All re-export facades already accepted by the 2026-11-28 report; the two that grew are +2 and +1 re-exports. Not filed.

**`prod_loc.sh` test-file list:** TD1-2026-12-09-02's fix holds (`metrics.rs` listed, self-test ok). Swept every `#[cfg(test)]` / `#[cfg(all(test` / `#[cfg(any(test, feature = "test-support"))]` `mod x;` declaration (267), followed to its file and then to every ungated `mod` child of those files; every one reports 0 under `prod_loc`. No file-level `#![cfg(test)]` exists. The 44 files added since b83efe25f were each measured: no test-only file is counted as production (the new test files are all `*_tests.rs`, `tests.rs` or under `tests/`). No next TD1-02-style gap exists today.

**Not covered**

- Cognitive-complexity (`clippy::cognitive_complexity`) was not run (no cargo); the function sweep is line and brace-depth based.
- The >200-line function baseline over files unchanged since b83efe25f (about 80 of the 114) was counted but not individually read; only the delta and the pin margins were judged.
- Old-tree comparison of functions covers files that existed at b83efe25f; for the 44 added files every function counts as new (none reached 200 except `decode_placed_ref`, an extraction).
- Nesting findings were judged only where depth changed; the 130 pre-existing depth-6+ functions were not re-triaged.
- The `*_inner` family (`npc_walk_animation_system_inner`, `eat_sleep_system_inner`, `escort_system_inner`, `combat_feedback_system_inner` 208 at depth 8) was not read for a split axis; they were flat in the window.

### Dimension 2 — Logic Duplication

**Carried**

None of the prior TD2-2026-12-09 issues is still open; all nine are closed and their fixes are verified below.

##### Prior TD2-2026-12-09-01..09, re-verified at 77087f049
| ID / issue | Home that landed | Copies gone? |
|---|---|---|
| 01 / #7972 SplitMix64 | `crates/core/src/hash.rs` (`splitmix64`, `splitmix64_finalize`, `SPLITMIX64_GAMMA`) | Yes: the finaliser constant occurs once in the tree; `world_setup.rs::mix` is a one-line wrapper. Separate xorshift64 generators remain (`scripting/dialogue.rs:527`, `alpha_cutout.rs:129`, test seeds); a different algorithm, not this finding |
| 02 / #7973 FNV-1a | `core::hash` | Production copies gone; two test copies survive (TD2-...-08) |
| 03 / #7974 comment blanker | `source_scan::blank_comments_and_literals` + `skip_literal_or_comment` | Yes (`water.rs` test helper is a wrapper; no other `strip_comments_and_*` fn left) |
| 04 / #7975 DXGI | `crates/bsa/src/dds_format.rs::dxgi_block_geometry`, called from `ba2.rs:1355` | Yes |
| 05 / #7976 half-float | one decoder per crate: `nif/import/mesh/decode.rs::half_to_f32` (Inf/NaN fixed, edge-class test) and `half::f16` in the renderer | Yes (`np_ragdoll.rs::half` is the Havok upper-16-bits format, unrelated) |
| 06 / #7977 cloud noise | `volumetrics/noise.rs` `BASE_BILLOW_SEED`, `fill_volume`; guard at `noise.rs:546` | Yes |
| 07 / #7978 leveled lists | `LeveledList::effective_chance_none` used by the walks | Yes (289e03563) |
| 08 / #7979 SpeedTree examples | `examples/common/corpus.rs` (`texture_exists`, `definition`) | Yes; one `format!("textures\\{}")` for a decode path remains at `spt_compare.rs:107` (a different operation) |
| 09 / #7980 scalar lerp | `helpers.rs::lerp_f32` | Yes (`lerp1` gone; `fog.rs` has only a method) |

**Measurements**

- Delta scanned: 23.6 k diff lines of production Rust. Added lines that bypass a named home: `from_le_bytes`/`from_ne_bytes` 0; `Children` walks 0; `find_by_form_id` 0; `fs::rename` 0; `WriteDescriptorSet::default` / `DescriptorSetLayoutBinding::default` 0; barrier chains 0; `SamplerCreateInfo::default` 0; BinaryHeap A* 0; `meshes\` prepending 0 (two `meshes\...` literals are whole fixed paths, not prefixing).
- Thread / pool: the two added hits are a `#[cfg(test)]` `thread::spawn` (`streaming/pre_parse.rs:1105`) and `rayon::par_iter` over the global rayon pool in `water.rs::distant_water_cells` (#7960; the bin already uses rayon in `load_order.rs` and `render/mod.rs`), so no new pool outside `worker_pool/`.
- Insert-default: 10 added `insert_resource(X::default())` lines, all in test modules or unconditional boot inserts (`boot/world.rs:443,447`); the guard `no_source_spells_insert_default_if_absent_by_hand` is not bypassed.
- Whole-tree identical-function-body scan (production, >= 7 lines, in a file changed since 12-09): 2 groups (alpha compare, spt `carriers`), both filed. Near-duplicate scan (>= 60 % shared lines, >= 9 lines): 6 pairs; 3 filed (slider format, spt `carriers`, `CachedNifImport` literals); the rest dismissed (`core::animation::heap_bytes` vs `nif::heap_bytes` are different types' accounting; `Default` impls for the two `water.rs` records mirror different structs).
- Considered, not filed: DirectInput scancode tables in `byroredux/src/input_actions.rs::papyrus_keycode` (101 codes, winit keys) and `crates/native-ui/src/mcm.rs::scancode` (74 codes, egui keys): every native-UI code is also in the bin table, and the two key enums cannot share one `match`, so a merge would need a name-keyed table for a modest gain. Leaf crates (`bsa`, `facegen`, `sfmaterial`, `hkx`) each carry a private overflow-checked `read_u32*` and do not depend on core, so `core::bytes` is not reachable there.
- Net: 8 findings (2 MEDIUM, 6 LOW). Prior Dim 2 report had 9 LOW; all 9 verified fixed except the one partial in -08.

**Not covered**

- Orphan files, outside this dimension (for Dim 1/5): `byroredux/src/systems/rnd2.rs` and `crates/core/src/ecs/components/treetype.rs` are not named by any `mod` (`systems.rs` and `components/mod.rs` do not declare them; no other reference to `fix_tree_rnd2_system` or `TreeType` exists; `rnd2.rs` uses a `once_lock::sync::OnceLock` crate that is not a dependency), though `save_io/registry_completeness_tests.rs:1109` lists a "TreeType" component. `rnd2.rs::classify_tree_type` would also be a second tree classifier next to the spt generator's bark/foliage split if it were wired.
- The other sibling families were read for the delta only, not exhaustively: `crates/nif/src/blocks/*` (no commit in the window added a block parser with new scaffolding beyond what the shared-line scan saw), `crates/plugin/src/esm/records/*` (new `misc/furniture.rs` SNAM decode, `cell/placed_decode.rs`; not compared line-by-line with siblings), `byroredux/src/systems/*` AI procedures (`sandbox.rs`, `find_package.rs`, `travel.rs`, `eat_sleep.rs`: scanned by the near-duplicate pass, no pair above threshold), `crates/sdk/src/virtual_legacy_index.rs` (772 lines, not compared).
- No build or test was run (brief); every "identical" claim is a text or normalized-text comparison and the two behavioural claims (-01 unbounded precision, -02 INI directory) are from reading.

### Dimension 3 — Stale Documentation & Comments

**Carried**

- TD3-2026-12-09-06 / #7985 (OPEN): **no longer true.** `docs/engine/animation.md:7` now reads "(the runtime — clip registry, players, blending, interpolation)" with no KFM state machine (fixed by 54d675f7d, 2026-12-12). The issue can be closed.
- TD3-2026-12-09-07 / #7986 (OPEN): still true. `radiance-cache.md:35` links `shader-pipeline.md#gpumaterial--444-bytes-ssbo-set-1-binding-13` (heading is now "448 bytes", `shader-pipeline.md:698`); `shader-pipeline.md:938` still lists `lodFragments`, `reflectionTraced` ... for `rtLodFragments`, `rtReflectionTraced` ... (`bindings.glsl:425`). See also TD3-2026-12-23-03 for the same row.
- TD3-2026-12-09-08 / #7987 (OPEN): still true. `sneak-detection.md:376-382,416-423` still name `actor_detects`, `actor_sees_corpse`, `in_sight`, `actor_has_line_of_sight` as the current state (none exist).
- TD3-2026-12-09-10 / #7988 (OPEN): still true. `index.md` has no row for `locomotion-baseline.md`, `radiance-cache.md`, `xwma-phase0-findings.md`; `stream-boundary-state-continuity.md:3` and its index row (`:18`) say PROPOSED; `worker-pool.md:3` says "DRAFT (2026-12-07)" against `index.md:73` "DRAFT (2026-12-06)". Extension: `radiance-cache.md:3` is "PROPOSED" although its cache update and resolve passes are built (`radiance_cache.rs`, commits 8f2fc9ac4, 35ad5fa2d, 5568b771c).
- TD3-2026-12-09-11 / #7989 (OPEN): still true, 13 gate rows plus `feedback_format_translation.md` named as a file in `architecture.md:191`, `exal.md:28`, `watal.md:48`, `nifal.md:21`, `physal.md:32`, `material-abstraction.md:40`, `per-game-translation-survey.md:19`, `nif-engine-translation-layer.md:15`.

Closed prior Dim 3 findings, spot-checked:
- #7968 (ReSTIR row): holds. `memory-budget.md:2458` says 48 B/px, ~199 / ~796 MB; totals re-summed to ~2.45 / ~5.66 GB; `RESERVOIR_STRIDE` 36 + `CLAIM_STRIDE` 4 + `UNSHADOWED_STRIDE` 8 = 48 in `restir.rs`.
- #7981 (XATO / XTXR comments): holds. `apply_slot_swap`, `merge_from_texture_set`, `TXST_FLAG_MODEL_SPACE_NORMALS` appear nowhere in `crates` / `byroredux`; remaining XATO / XTXR mentions say they were dropped.
- #7982 (`populate_archetype_idles`): holds. `scripting.md:1671` and `memory-budget.md:766` say "formerly" / "used to"; no live naming.
- #7984 (`game-loop.md` / `pipeline-overview.md` layout): holds. `game-loop.md:4` calls `main.rs` a thin dispatcher; `pipeline-overview.md:131-135` names `boot::run()` and `boot/schedule/`.
- #7990 (history comments): partial, see TD3-2026-12-23-06.
- #7983 (`session_plugin_list` splice): the named splice is gone; a new one is TD3-2026-12-23-05.

**Measurements**

- README.md 600 / 600 lines and ROADMAP.md 800 / 800: **both exactly at the `readme_and_roadmap_hold_their_line_ceilings` cap** (same as at b83efe25f); the next added line to either fails the test. The fix for TD3-2026-12-23-02 must be line-neutral. HISTORY.md 5 370 lines (no ceiling), CLAUDE.md 116.
- ROADMAP Project Stats are dated Session 127 (2026-12-10); measured now: 2 181 tracked `.rs` (stated 2 146), 1 121 630 `src/` lines (stated 1 107 791, +1.2 %), 1 195 576 total (stated 1 181 337, +1.2 %), 7 715 `.claude/issues/` dirs (stated 7 669), 40 workspace members (stated 40). All inside 20 %.
- GPU struct sizes: every `size_of::<Gpu*>()` / `Vertex` assertion in `crates/renderer/src/` (30 structs, including `GpuWaterParams` 400, `GpuRayBudget` 80, `GpuSelectedRayProbe` 144, `Vertex` 104, `UiVertex` 20, `GpuFogVolume` 96, `GpuGroundCoverCell` 208) swept against prose in `docs/engine`, the status docs and `crates` by regex: **0 stale size claims** (hits were false positives: `memory-budget.md` row byte totals and a `GpuGroundCoverChunk` safety comment). `memory-budget.md:1609` says vertex stride 104 B, matching `vertex.rs`. `MAX_INSTANCES` 262 144, `MAX_MATERIALS` 16 384, `MAX_TOTAL_BONES` 196 608 (-> 1 364 slots), `MAX_LIGHTS` 1 023, cloud noise 8 519 680 B (128^3 + 32^3 RGBA8), radiance cache 2^20 x 64 B = 64 MiB: all agree with docs.
- `shader-pipeline.md` set 0/1 binding rows vs `bindings.glsl` layout declarations: the set-1 binding numbers agree (11, 12, 18, 19 verified by hand; a first regex pass missed `coherent buffer`).
- `game-loop.md:142` stage order (Early, Update, PostUpdate, PrePhysics, Physics, Late) matches `enum Stage` discriminants 0 to 5.
- Symbols removed from Rust declarations since b83efe25f: 29 names (set difference); only `CLOUD_SHEET_BREAK` survives in docs (`skyal.md:1004-1355`, narrated as removed at `:1355`, accepted), and `condition_factor` / `FnvHasher` in audit skills (Dim 4's).
- ROADMAP Known Issues: 22 issue numbers, 16 of them closed, every one cited as history or as a shipped item, none as open work (the `#6387` checklist item is closed by recording the list in ROADMAP itself, 57a387835). The Active Roadmap section's one closed-but-"in progress" item is the crafting row (TD3-2026-12-23-02).
- Gate STALE rows in my area: 3 (all TD3-2026-12-23-01); advisory rows in `docs/engine`: 51 (TD3-2026-12-23-07).
- Fresh doc pages sampled and found current: `skyal.md` cloud-style constants (17 `CLOUD_*` names all resolve), `radiance-cache.md` (entry 64 B, level band 0.0125-0.05 from 350 BU, stride table [7,5,4,3], stale age 8), `locomotion*.md`, `hand-equipment.md`.

**Not covered**

- `docs/engine/game-compatibility.md` vs the ROADMAP compat matrix, and every `docs/feature-matrix.md` row except the combat one.
- `ecs.md` lock-order claims beyond the stage order; `memory-budget.md` rows other than those quoted above; HISTORY.md entries naming reverted work.
- Symbol drift for non-Rust names (GLSL functions, console commands, test names in docs) and in-range line references outside `triangle.frag`.
- The 207 files with history-narrating matches were ranked by count, not read; only `dispatch.rs`'s lines and the four #7990 files were inspected individually.
- `docs/prd/` pages: only the two that name the deleted `combat.rs` were looked at.

### Dimension 4 — Audit-Finding Rot

**Carried**

- None. `prior_status.txt` has no Dim 4 entry matching the above (the 2026-12-09 Dim 4 findings are all closed; none of this class recurred except the combat-split refs, which are new to c1b44da3d).

**Measurements**

- Gate (`validate.txt`): 13 STALE refs (10 in my area, 3 docs/engine - Dim 3), 1 owner-row STALE, 53 advisory basenames (2 mine: `inspect.rs` audit-esm:775, `boot.toml` audit-mods:74), 2 failing symbols (both mine).
  - `inspect.rs` (audit-esm:775) and `boot.toml` (audit-mods:74): advisories only; `crates/core` `inspect` is a cargo feature and `boot.toml` a runtime file name, so italicise them - not filed (the gate itself classes them as "not a path").
- Numeric sample (re-measured, 77087f049): markers 43 (claim 43) ok; `allow(dead_code)` 64 (52) **+23%**; `unimplemented!/todo!` 0 (0) ok; `#[ignore]` 610 (588) +3.7%; prod>2000 1 (2) **false**;
  total>2000 bucket 102 (100) ok; `shader_constants_data.rs` 3925 (3832) +2.4%; 21 XXXX / 18 HACK composition ok; README 600 / ROADMAP 800 line ceilings ok;
  `upload.rs` 1164 prod ok, `texture_registry/mod.rs` 1402 ok, `app_frame.rs` 1381 (1375) ok, `resources/mod.rs` 206-line hub ok, `telemetry.rs` 1555 ok, `streaming.rs` 983 / `descriptors.rs` 645 ok,
  `save_io/live_load.rs` ~2021 total (~1960) +3%, `ai_package.rs` 1817 prod ok; 8 watch-list rows within 3%; crate dirs 35 ok, unnamed-by-last-report 23 (claim 16) **+44%**.
- `_audit-common.md` sample: 26 `MaterialTextureSet` roles + `decals[4]` ok (26 fields), `cxx-bridge` 26-line `lib.rs` + 9-line C++ stub ok (`.h` 8), `platform` 60 LOC ok, `detection.rs` 24-line hub ok,
  "six `charal-*-ruleset.md`" ok (6 files), `save_io.rs` hub 133 / `fragment/vm.rs` 138 / `effects.rs` 177 / `condition.rs` 299 / `cell/mod.rs` 208 consistent with "~130-300-line hubs".
- Cross-skill `/audit-x Dim N` refs: 141 refs across 35 skills, 0 name a dimension that does not exist; headings read against the citing sentence for all but two (`audit-fnv:119,:129` -> `audit-gameplay` Dim 2 for dialogue / installed-menu mutation; Dim 2 is "Interaction, Locks, Containers & Loot Persistence" - plausible, not verified).
- Issue-state sweep: 68 distinct callout numbers (31 OPEN, 37 CLOSED); 8 stale-open callouts (TD4-05); 0 stale-closed.
- Old reports (< 2026-09-24): 444 CRITICAL/HIGH-labelled blocks, 164 carry no `#N` inside the block (many are section headings like `### HIGH`). Post-/audit-publish era (>= 2026-06-07) sample of 25 named findings searched on GitHub by ID/keyword:
  22 trace to an issue (all CLOSED), 3 do not carry their report ID but trace under another title: `ESM-2026-08-20-D5-01/-02` = WATR-ARB-01..06 (#3104-#3109, closed; `water.rs` `// #3104` / `// #3108` comments present),
  `RT-2026-08-30` RT-1 = #7223 (OPEN, Starfield CityCydonia), RT-3 = #3549 (closed); `ECS-2026-06-23-01` (`fragment.rs` missing `mod tests` file) is fixed in code (`crates/scripting/src/fragment/tests.rs` exists, `fragment.rs:199`).
  No untraced CRITICAL/HIGH finding found; the pre-06-07 reports were not sampled.
- Deleted-symbol sweep (`git log --since=2026-12-09 -p`): 579 removed item names, 152 appear in skill backticks, 2 are absent from the tree (`condition_factor`, `FnvHasher`) = TD4-03. 8 files deleted and absent, all `byroredux/src/combat.rs` (TD4-01).

**Not covered**

- `_audit-owners.md` was checked only for the one gate-flagged row; its 494 lines of path -> owner rows were not each re-measured against the tree (the gate's "owner row matches no path" check is the cover).
- `audit-gameplay` Dim 2's dialogue/menu coverage (the two refs above) and any LOC figure in skills other than audit-tech-debt, `_audit-common.md` and the three I sampled were not re-measured.
- Reports dated before 2026-06-07 were not checked (not evidence either way, per #3875).
- The `inspect.rs` / `boot.toml` advisories and `audit-runtime:46`'s bare `combat.rs` were judged by reading the line only.

### Dimension 5 — Stale Markers

**Carried**

None.

**Measurements**

- markers: 43 (43 at 2026-12-09). No marker was added or removed in the 255 commits since b83efe25f (diff of added/removed lines is empty).
- Real TODO/FIXME/KLUDGE/WIP in production code: 0. Shader tree (`crates/renderer/shaders/`): 0 hits with the same token list.
- `unimplemented!` / `todo!()`: 0 (Dim 6 recipe).
- Must-not-delete: the GLSL-PathTracer MIT notice and Burley citation in `crates/renderer/shaders/triangle.frag` are present at 77087f049 (checked by grep after five commits touched the file since 2026-12-09).

**Not covered**

- git blame ages were not computed because nothing needed triage.

### Dimension 6 — Stub & Placeholder Implementations

**Carried**

- TD6-2026-12-09-01 / #7993 (CLOSED) `derived_motion` + MOT-DATA types: **fixed as asked** (the field doc now says "Not yet built; the field costs an Option slot ..." at `crates/core/src/animation/types.rs:402-407`; the phantom `build_derived_motion_record` name is gone). The data model is still never written (`derived_motion` is only ever `None`; the sole reader is `systems/transition.rs:162-163`), but `gait.rs` / `transition.rs` are now compiled and scheduled (`boot/schedule/pre_physics.rs:158-165`), so the remaining gap is **superseded** by TD8-2026-12-23-02 / open #7438 (nothing inserts `LocomotionSet` / `TransitionConfig`). Not re-filed.
- TD6-2026-12-09-02 / #7994 (CLOSED) `ScriptRegistry`: **fixed in docs** (`docs/engine/scripting.md:2319` now says the resource "ships empty"); the decision to keep it as an extension point held (empty `ScriptRegistry::new()` at `boot/world.rs:615-620`, only test callers of `.register(`). Residual: the comment at `boot/world.rs:610-616` still says "simply empty until the M47.2 `SCTX` Obscript recognizer lands" although M47.2/M47.3 shipped (stale prose, Dim 3 not Dim 6; not a regression).
- TD6-2026-12-09-03 / #7995 (CLOSED) surface footstep/impact maps: **fixed as option B**. `impact_audio_system` (`systems/audio.rs:389-460`) now returns before draining when `ImpactConfig` has no sound (and unsubscribes the contact-force events via `sync_contact_force_subscription(world, false)`), and ROADMAP.md:393 now says "both maps wait on IPDS/IPCT decode, so production stays a no-op until content data exists". The maps are still never filled (`ImpactConfig::default()` at `boot/world.rs:278`; `surface_sounds` has no non-test writer) and `IpdsRecord` / `IpctRecord` are still stub parsers (`effects.rs:604-660`: EDID, MODL and `material_pair_count` only). That is the accepted documented state, not a regression.
- Known by design, not findings: `affliction_tick_system` / `AfflictionStatus` / `AfflictionTable` in `crates/core/src/character/affliction.rs` have no production caller; the module doc (lines 36-44), `ROADMAP.md:634` and the `registry_completeness_tests.rs:423` allowlist row all say so (waits on PENDING per-game data).
- Orphan `byroredux/src/systems/rnd2.rs` (`fix_tree_rnd2_system`, `register_rnd2_system`) and `crates/core/src/ecs/components/treetype.rs` (`TreeType`): already TD8-2026-12-23-01 (and noted by Dim 2). Not re-filed.
- `make_gait_selection_system` and `make_transition_system` (the only `*_system` fns with no scheduler reference; the non-`make_` forms are what `pre_physics.rs` registers): `#[allow(dead_code)]` dead wrappers, covered by TD8-2026-12-23-02.

**Measurements**

- Recipe grep 1 (`unimplemented!|todo!()|panic!("not `): 0 production hits. 6 hits, all `panic!("not a string/int/array/...")` inside test helpers or `#[cfg(test)]` code (`skse_util.rs:236-245`, `vm/tests.rs`, `spt/generate/tests.rs`, `music/controller.rs:1630`): not stubs. Prior report: 0.
- Recipe grep 2 (`// *(stub|TODO: real|placeholder|not yet)`): 71 hits over `*.rs`; every one is prose about a real placeholder texture/billboard/IPDS stub, a test comment, or a "not yet" state note. None is a function returning `None` / `Vec::new()` / `Default::default()` under a stub comment, and none sits on a CLI-flag or smoke-test path. 0 MEDIUM.
- `fn *_system` in `byroredux/src` (non-test files): 163. Not named under `boot/`: 14; of these 9 are test fn names or are registered through `make_*_system` factories (`combat_feedback`, `conversation_hold`, `forcegreet`, `npc_dialogue_selection`), `held_torch_light_system` is called from `app_events.rs:974` (event loop, not the scheduler), and 4 are real (the two `make_*` dead wrappers and the two orphan `rnd2` fns). Prior report: 2 of 221 unreferenced.
- New pub items since b83efe25f with no non-test, non-definition reference: 31 of 433. After triage: 11 `adapt_papyrus_game_*_virtual` / `get_source` in `crates/sdk/src/virtual_legacy_index.rs` (ten are TD8-2026-12-23-03; `get_source` at line 324 has exactly one hit in the tree, its definition, and was not in my read of TD8-03: merger should check it is covered), 4 CPU reference mirrors of the radiance-cache shader in `crates/renderer/src/radiance_cache.rs` (by design: `vulkan/radiance_cache.rs:10` names them "its CPU reference"), `parse_workbench_starfield` family (TD6-01), `register_rnd2_system` / `default_tree_type` (TD8-01), the rest are examples/test-support (`esm_dim8_bench.rs`, `spawn_fixed_trimesh_box`, `production_sources`, `source_scan` helpers, `MAIN_PASS_SOURCE`).
- Components/resources with no constructor-like production site: heuristic produced 15 components + 127 resources, almost all false positives (resources built via `Default`/`init_resource`, components inserted through paths the regex misses); the verified real ones are `AfflictionStatus` (by design, above) and the orphan `TreeType`. `FactionReputation`, `HitShots`, `HitParts`, `ScenePackagePlayback`, `ScriptTimer`, `LightFlicker`, `AuthoredRagdollPose` all have a production writer.
- Console commands: 210 `impl ConsoleCommand`, all 210 registered (the 178 literal `registry.register(X)` lines in `commands/mod.rs` plus module-path and submodule registrations; 0 impls with no registration); 0 handlers ignoring both `world` and `args`; 0 handlers printing TODO / "not implemented". Prior report: not measured.
- ESM records, 8 newest parsers traced to a reader outside the parser: `SGST` (`items.rs`, read as `index.sigil_stones` via the item path), `CMPO` (`component_records` read by `byroredux/src/crafting.rs:289`), `FURN` markers (`furniture_markers` read by the placement path in `records/index.rs:990,998`, consumed in `cell_loader/references/attach.rs`), `FURN` WBDT Skyrim/FO4 (`workbenches` read by `crafting.rs`), FO4 `NVNM`, Oblivion script-effect FULL, FO4 NPC faction SNAM, FNV IMOD/CCRD/CMNY quest-item flag: all consumed. Two have no reader: `RSPJ` and the Starfield `WBDT` variant (TD6-2026-12-23-01). `IPDS`/`IPCT` stay stub parsers (documented).

**Not covered**

- Per-game compat-matrix cross-check was limited to the 8 newest parsers as instructed; the older 100+ record types were not re-walked against ROADMAP rows.
- The resource half of "init_resource with no reader" was not completed: my heuristic is too noisy for resources (default-built, `try_resource` readers in other crates) and I did not hand-verify the 127 candidates.
- `get_source` in `crates/sdk/src/virtual_legacy_index.rs:324` (zero references anywhere) was not diffed against the exact wording of TD8-2026-12-23-03.
- The 71 recipe-grep-2 hits were triaged by line context, not each by a full read of the surrounding function; none looked like a stub body.
- No runtime or smoke-test execution (static audit by brief).

### Dimension 7 — Magic Numbers & Hardcoded Constants

**Carried**

- TD7-2026-12-09-01 / #7996 (far-sun tunables): FIXED in code, issue still OPEN. 955019e8c (2026-12-12) added `FAR_SUN_REACH`, `FAR_SUN_MAX_TAPS`, `FAR_SUN_RAMP_WIDTH`, `FAR_SUN_TAP_MIN/MAX`, `FAR_SUN_BIAS_FRAC`, `FAR_SUN_THICKNESS_FRAC` with const-asserts, and `far_sun_shadow.comp` and `triangle.frag:3818` use them. Residue: the clamp bounds `4/80` and `60/420` and the edge fade `6.0` stay inline, in one shader with no counterpart, so no lockstep. The data-file comment (shader_constants_data.rs:1452-1471, "bare literals that the shaders currently embed", "lines 59-60") is now stale (Dim 5 doc rot). Recommend closing #7996.
- TD7-2026-12-09-02 / #7997 (Worley-fBm weights): still true. `0.625, 0.25, 0.125` at `clouds.glsl:374,391,448` (lines moved from 356/373/425) and `generate.rs:31` `* 0.625`; no shared define, no pin.
- TD7-2026-12-09-03 / #7998 (radiance-cache workgroup/slice sizes): effectively fixed, issue still OPEN. 35ad5fa2d (2026-12-17) made resolve one thread per entry (the `256u` slice is gone), and the host names `UPDATE_WORKGROUP_SIZE = 8` / `RESOLVE_WORKGROUP_SIZE = 256` (`vulkan/radiance_cache.rs:56,59`). The tests `update_dispatch_covers_every_block` and `resolve_dispatch_covers_every_entry` pin each shader's `local_size` text to those names, so drift now fails a test. The two shaders remain the only `local_size_x = <literal>` sites (the other compute shaders use `WORKGROUP_X/Y`); that is a convention gap, not a silent risk. Recommend closing, or re-scoping to "move the two names into `shader_constants_data.rs`".
- TD7-2026-12-09-04 / #7999 (window-pane `4.0`): still true. `triangle.frag:1983` `4.0 * WINDOW_CARD_PANE_DEPTH_BU`, no `WINDOW_CARD_RAY_REACH_BU` define.
- Closed fixes re-checked and holding: #7524 (`triangle_frag_compares_material_kinds_by_name`, `static_mesh_pack_compares_material_kinds_by_name` both present), #7926 (the CPU mirror in `crates/renderer/src/radiance_cache.rs` imports `RADIANCE_CACHE_SCENE_SCALE/LOGARITHM_BASE/LEVEL_BIAS/STALE_FRAMES/HISTORY_CAP` from the shared data file), #8000 / TD7-05 (SOUN `SDSC`; not re-read, the issue is closed).

**Measurements**

- Shader delta since b83efe25f: 0 new bare `#define`; the only added literals in `composite.frag`, `triangle.frag`, `sky.glsl`, `pbr.glsl`, `water.vert` are cache debug-view colours. New loop bounds all use generated names (`FAR_SUN_MAX_TAPS`, `MAX_PATH_SEGMENTS`, `CLOUD_*`, `WORKGROUP_X/Y`). `MAX_DIFFUSE_BOUNCES = 2` in `path_walk.glsl` is shader-only and pinned by `shader_contract_tests.rs:5496,5529`.
- `local_size_x = <numeric literal>` in `shaders/`: 2 files (radiance-cache update and resolve), both text-pinned by host tests. Prior report: the same 2 files, unpinned.
- Item 2 (Vulkan `MAX_*` / `MIN_*` inline): 0 new inline limits in the renderer delta. All 20 host `MAX_*`/`MIN_*` consts outside the data file are named; the delta's only new numeric host consts are `FAR_SUN_MAX_TAPS`, `RESOLVE_WORKGROUP_SIZE`, `SECTION: [u32; 2] = [1024, 192]` and `SHEET_EDGE_MIN_M`, all named and local.
- Item 3 (`crates/nif/src/blocks`): 0 bare numeric version-code comparisons, in the delta and in the whole tree (regex on `version`/`bsver`/`user_version` against 5+ digit or `0x` literals).
- Item 4 (ESM records): 28 commits since the last report. The new sub-record gates (`SNAM >= 5`, `DATA >= 9`, `>= 12`, `PRCB >= 4`, `SCRI == 4`) all decode through `SubReader` / `u32_or_default`, so none repeats the #6188 pattern; the `len >= N` literals are minimal-width gates, not hand-indexed. One new finding (TD7-03, navigation.rs).
- Item 5 (gameplay/AI/character delta): repeated-literal scan over production code before `#[cfg(test)]` gave no cross-file repeated tuning distances or times; every repeat was a test fixture or a CHARAL per-game ruleset table, which are literal by design.
- Net: 3 new LOW findings (TD7-01..03); 4 carried issues, of which #7996 and #7998 are fixed and should be closed, #7997 and #7999 still true.

**Not covered**

- Per-game numeric tables duplicated across `crates/plugin/src/esm/records/` (item 4, second clause): not scanned; no cheap discovery recipe was found within the budget.
- `crates/renderer/shaders/include/*.glsl` outside the delta were not re-swept for old literals; only the delta plus the four carried items and the radiance-cache pair were read.
- `systems/audio.rs` repeats `Attenuation { 1.0, 24.0 }` three times (plus `combat_anim.rs:429`). Not filed: it is from 2026-08/10, outside the delta, and the water site carries an explicit "uncited, revisit" comment after #4147 (closed).
- Closed finding #6526 (underwater god-ray literals in `composite.frag`) was not re-verified line by line.

### Dimension 8 — Dead Code & Backwards-Compat Cruft

**Carried**

- TD8-2026-12-09-06 / #8006 (OPEN): "pub accessors called only from tests" is still true for all ten rows (re-checked 2026-12-23): `World::find_by_form_id`, `MeshRegistry::deferred_destroy_count`, `FsrTemporalState::sequence_index`, `DismemberRecord::mark_gone`, `QuestStageState::is_failed`, `ReferenceFlags::no_favor_allowed`, `GameProfileEntry::is_usable`, `SptScene::frond_entries`, `ModInstance::fuel_remaining`, `legacy_mod_event_callback` have no production caller. Rows to add since the report: `WorkbenchData::is_starfield_research_bench` + the four `WorkbenchData::STARFIELD_*` constants (`crates/plugin/src/esm/records/misc/equipment.rs:382-395`, tests at `:789-794` only; the doc names CRFT-DATA-009's research menu as the future consumer) and `PhysicsWorld::spawn_fixed_trimesh_box` (`crates/physics/src/world/mod.rs:621`, called only by `byroredux/src/systems/locomotion.rs` tests at `:1068,1141,1164`, so a test helper in a production `impl`). `blank_comments_and_literals` / `skip_literal_or_comment` (`crates/core/src/source_scan.rs`) are test infrastructure used by guard tests: not debt.
- #7438 (OPEN): the producers for `LocomotionSet` / `TransitionConfig` / `AnimationClip::derived_motion` (see TD8-2026-12-23-02).

**Measurements**

- `allow(dead_code)`: 64 now vs 52 at b83efe25f (+12, all new sites listed in TD8-2026-12-23-02: 4 in `components/ai_anim.rs`, 4 in `systems/gait.rs`, 4 in `systems/transition.rs`; no site removed). Everything else is unchanged and falls in the skill's "Not debt" list or was triaged on 12-09.
- Unreached `.rs` files: 4 of 2180 (2 real: `rnd2.rs`, `treetype.rs`; 2 `include!`d by `build.rs`). Prior report: 3 uncompiled files.
- `#[deprecated]`: 0. `// removed:` breadcrumbs: 0. `pub use ... for compatibility` re-exports: 0. `_unused`/`let _unused` hits are parser byte skips, not dead code. `_dt` params on `fn(&World, f32)` systems are the scheduler signature, not debt. Surviving `_`-param findings: `_skeleton_root` and `_heading` (TD8-2026-12-23-02) only.
- Zero-caller-`pub` scan of 189 `pub` items added since b83efe25f: 29 raw hits, 3 survive (`default_tree_type` inside TD8-2026-12-23-01, the sdk family of TD8-2026-12-23-03, the #8006 additions); the rest are used by the bin, by examples (`locator_parity`, `release_cell_references` have `crates/plugin/examples/esm_dim8_bench.rs` as consumer) or are the renderer's documented CPU mirror of `radiance_cache.glsl` (`radiance_cache.rs`: `resolve_entry`, `update_hit`, `voxel_edge_per_distance_band`, `radiance_cache_hash`; module doc says it pins the GLSL contract for tests: not debt).
- `[dependencies]` scan: no entry without a reference; `Unused dependencies` job green at 725cd9ea8 and on 77087f049. Features: all 16 `[features]` entries have `cfg(feature)` references or are enabled by a dependent; no single-branch flag.
- CI at 77087f049 (run 51421316838, in progress when read): `Unused dependencies`, `Shader source/artifact parity`, `Issue/commit traceability`, `Vulkan validation layers`, `Playable smoke gate contracts`, `Miri`, `dhat` green; **failed**: `Text-source integrity` (step "Check Rust doc comment ownership in the change range": `crates/renderer/src/vulkan/cloud_noise/metrics.rs:621: opaque_follows_coverage picked up documentation from deck_table`, from the head commit's metrics.rs edit); `Clippy + feature gates` failed on step `cargo test -p byroredux-core --no-default-features --lib --tests` (not a lint): `character::profile::tests::furniture_ownership_follows_each_games_own_text` at `crates/core/src/character/profile.rs:1846` asserts Skyrim -> `HeldOnly`, gets `Open` (the test and `profile.rs` +97 lines are in `77087f049`); hand to Dim 9 / the orchestrator. `Test + lock-order detector` still running. The previous run (725cd9ea8) failed only `Test + lock-order detector`.

**Not covered**

- Per-site ages for the 19 non-blocking-lane lints (only the head commit's files were attributed).
- A rustc-grade unused-`pub` check inside library crates beyond the added-since-baseline delta (pre-existing zero-caller `pub` items were not re-swept; the 12-09 pass and #7522/#7930 covered them).
- Whether `byroredux/src/boot/mod.rs:127`-style `include_str!` source scans (`pre_physics_src`, `boot/schedule/mod.rs:722`) still name only compiled files; the reachability script does not look at `include_str!` targets.
- `#[cfg(test)]`-region detection in the zero-caller script is by first `#[cfg(test)]` marker, so a production item placed after an early test module could be missed.

### Dimension 9 — Test Hygiene

**Carried**

- TD9-2026-12-09-03 / #8012 (OPEN): still true. `crates/plugin/tests/ai_package_census.rs` still has one `assert` (grep -c = 1; touched again by 74bd961c3 on 12-22 without adding one), and `window_daylight_card_census` (`byroredux/src/cell_loader/nif_import_registry_tests.rs:1228-1286`) still says "Asserts nothing" with 0 asserts in its body.
- TD9-2026-12-09-04 / #8013 (OPEN): still true and grown. Since the 35 counted on 12-09, six more source scans landed with no `.claude/issues/*/CLASSIFICATION.md` row (the #6686 record's last edit is 0f4254eb6, 2026-11-28) and none with a "why no runtime form" sentence: `cell_loader/load_order.rs:2317 every_cell_loader_reads_through_references_of` (#8035), `memory_report/other.rs:162 a_report_takes_the_other_parts_once` (#7965), `ownership_sample_tests.rs:194 the_cadence_sample_skips_the_collider_walk_and_the_live_readers_take_it` (#7961), `renderer/src/shader_constants.rs:1644 the_pane_through_ray_runs_only_in_a_scene_with_a_daylight_backdrop` (#7963; GLSL text, the device/data class), `renderer/src/vulkan/radiance_cache.rs:935 the_header_carries_the_named_stale_limit`, `renderer/src/vulkan/volumetrics/noise.rs:538 the_cloud_generator_shares_the_base_recipe_and_volume_fill` (#7977). The first three read like candidates for a runtime form (count the storage walks, run the cadence sample over a world with a collider); the pass-8 table #8013 asks for should take them. (`incoming_references_decode_off_the_frame_thread`, `streaming/pre_parse.rs:1078`, is a runtime test, not a scan.)

**Measurements**

- **CI**: last green `main` CI run bbec28bfb (2026-12-15 21:33Z). Since then 72 runs: 66 failed, 5 cancelled, 0 passed. First red = e7ae0d915 (TD9-01). At 725cd9ea8 (run 51363075769) three tests fail: sdk `virtual_index_papyrus_get_mod_by_name_light` (both steps), debug-server `every_inspectable_component_is_registered` (both steps), scripting `a_seat_holding_a_pose_pauses_the_graph_until_it_lets_go` (lock-order step only). At 77087f049 (run 51421316838, still running for `Test + lock-order detector`): `Clippy + feature gates` red on core's `furniture_ownership_follows_each_games_own_text` (TD9-04), `Text-source integrity` red on the doc splice (TD9-05); the first three are not yet verified fixed (no commit touched them after 725cd9ea8). Clippy and the other jobs passed. Same class as TD9-01/02 of the 12-09 report (#8010/#8011, closed): a commit verified with the bin's tests only (CLAUDE.md §Toolchain recipe is `-p byroredux --bin byroredux`).
- **`#[ignore]`**: 610 (591 at the prior report, +19). Non-gate-reason grep: 53 lines; all 53 read as data, archive, install, timing (`a timing measurement`, `reads the process's peak RSS`) or fixture-dir gates, plus one `#6644/#6645 captures pending` (`crates/core/src/character/vats.rs:636`, both issues OPEN, enhancements). Bare `#[ignore]` without reason: 0.
- **The 19 new ignores** (b83efe25f..HEAD): 6 `cloud_deck_*` Vulkan-device harnesses, 13 game-data tests (mostly Fallout 4, then Oblivion, Skyrim, Starfield). None cites a closed CRITICAL/HIGH issue: the four with an issue number in the doc are #7739 (OPEN, low), #6668 (OPEN), #6677 (OPEN bug), #5367 (CLOSED, labels legacy-compat/gameplay/dialogue, no priority label). No new pin row is owed; `.github/real-data-pins.txt` has 111 lines.
- **Silent real-data skips in the delta**: 0. Eight `require_or_skip` call sites were added; the three new `eprintln!("skipping")` lines (`parse_real_esm.rs`, FURN and Sleep-template tests, 74bd961c3 / e2b78f79e) sit in the `else` of `data_dir(...)`, which already calls `require_game_data` first, so the strict lane still fails there.
- **Assertion quality, 419 new `#[test]` fns in 104 files** (names absent at b83efe25f): 0 commented-out assertions; 7 with no assertion keyword, all false positives (the six `cloud_deck_*` tables gate with `ensure!`; the ragdoll test delegates to an asserting helper); 4 with a lone `is_some()`/`is_none()` assert, each the actual property (`combat/tests.rs:1879`, `material_translate/*_tests.rs`). No new `println!`-only test.
- **Features vs lanes**: no `[features]` table changed since b83efe25f (only `memmap2`/`ahash` deps). 16 feature entries (including the three `default`s) and the nine `required-features = ["recon"]` spt examples each have a lane in `ci.yml` (`cargo check -p byroredux-spt --features recon --examples`, spt recon lib tests, bin `--no-default-features` / `tracing-tracy` / `dhat-heap`, core `--no-default-features`, nif `dhat-heap`; `inspect` / `save` / `test-support` by unification and dev-dependencies). A scan of `feature = "x"` against declared features found three hits, all in comments or string fixtures.
- **Guards alive and not ignored** (`workspace_hygiene_tests.rs`): `every_ignore_attribute_carries_a_reason` :274, `no_tmp_scratch_examples_are_committed` :398, `no_committed_example_self_describes_as_disposable` :425, `no_test_attribute_is_stacked_on_another` :248, `example_targets_hold_their_per_crate_ceilings` :1754, `every_real_data_pin_names_an_ignored_test_in_its_lane` :2070, `the_real_data_workflow_runs_the_xwma_audio_and_decode_table_gates` :2136; `the_real_data_tests_fixed_for_7532_do_not_skip_silently` (`asset_provider/tests/archive_precedence.rs:37`), renderer `a_new_self_scan_goes_through_production_text_or_is_reviewed_into_the_baseline` (`source_scan.rs:214`), `hot_path_maps_are_fx_hashed` (`context/mod.rs:2099`).
- **Cited regression names**: 574 identifiers on "must not regress / regression test / guard test" lines of the audit skills; 37 are not `fn` definitions (symbols, per `validate.txt`), 43 are `#[ignore]`d real-data tests (expected: they run through `--ignored` lanes and pins), 0 missing.
- **Goldens** (`byroredux/tests/golden/`): cube_demo png 2026-09-21, combustion_lab 2026-10-22, shaft_lab 2026-12-14. The only lane is the manual `rt-correctness.yml` (`gate: golden`); its last scheduled runs (2026-10-18..20) were all cancelled for want of a runner. 20 shader commits since 12-09.

**Not covered**

- Whether the in-progress `Test + lock-order detector` job of 77087f049 shows further failures: its logs were not available (`--log-failed` refuses an in-progress run); only the two completed failed jobs were read.
- Whether TD9-01's expected value (0xFFFF vs 255) is the right contract: not decided from SKSE documentation; the finding names both sides.
- Golden image staleness against the 20 shader commits: not decidable without a Vulkan run.
- Source-scan "stated reason has gone stale" re-read of the pass 2-4 rows (#6686 standing limit): not re-done; only the delta was classed.
- The 37 cited non-`fn` names were not individually re-checked beyond `validate.txt`.
