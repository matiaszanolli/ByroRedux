# Tech-Debt Audit — 2026-12-07

**HEAD**: 325a9f05f · **Baseline**: `docs/audits/AUDIT_TECH_DEBT_2026-11-28.md` (HEAD a8ee65d44; 696 commits since) · **Audited**: all 9 dimensions, delta-first, `--depth deep` · **Unchanged since baseline (skimmed)**: none (every dimension's paths have commits; Dims 4, 5 and 6 came out clean)

Run solo against the frozen worktree. No Cargo, engine or smoke script was run. The Clippy, unused-dependency and test state comes from CI run 47968612788, which built 325a9f05f and passed. Findings already reported by earlier audits in this run are not repeated.

## Executive Summary

**17 findings: 0 CRITICAL, 0 HIGH, 0 MEDIUM, 17 LOW.** One (TD7-03) is a regression of #7527. The rest are new.

| Dimension | LOW |
|---|---:|
| 1 Complexity | 5 |
| 2 Duplication | 4 |
| 3 Stale docs and comments | 2 |
| 4 Audit-finding rot | 0 |
| 5 Stale markers | 0 |
| 6 Stubs and placeholders | 0 |
| 7 Magic numbers | 4 |
| 8 Dead code | 1 |
| 9 Test hygiene | 1 |

The main movement is size: four files crossed 2000 production lines in this window. The largest source of new duplication is the new set of MenuXml menu drivers.

**Not part of the audit snapshot, but urgent:** CI for `main` at 656a3d804 (the merge after the audit commit, run 47971121773) is red. `byroredux-core` does not compile (`crates/core/src/animation/motion.rs`: unresolved `TransformChannel` and `TranslationKey`; missing `derived_motion` field in several `AnimationClip` initializers), and the PRD conformance step fails too. No finding is filed because the audit commit is green.

## Baseline Snapshot

| Count | 2026-11-28 | 2026-12-07 |
|---|---:|---:|
| markers (TODO/FIXME/HACK/XXX/TBD/WIP/KLUDGE), all false positives | 43 | 43 |
| `allow(dead_code)` | 45 | 52 |
| `unimplemented!` / `todo!()` | 0 | 0 |
| `#[ignore]` tests | 520 | 569 |
| files over 2000 production lines | 3 | 5 |
| files over 2000 total lines | 100 | 102 |
| functions over 200 code lines (all / excluding examples) | 113 / 95 | 112 / 93 |
| functions over 300 code lines | 23 | 23 |
| functions over 500 code lines | 0 | 0 |

The function counts use this run's own scanner on both revisions, so they are not comparable with the 2026-11-28 report's table.

Over 2000 production lines: `shader_constants_data.rs` (3673, a data table, not filed) and the four files in TD1-01 to TD1-04. Next closest: `asset_provider/material/merge.rs` (1982), `combat.rs` (1969), `app_step.rs` (1968), `systems/character.rs` (1943).

## Top 10 Quick Wins

1. **TD9-01** (trivial): add the three missing files to `texture_registry::SOURCES`.
2. **TD7-01** (trivial): make the radiance-cache CPU mirror use the shader's constants.
3. **TD7-03** (trivial): use `PLAYER_REFERENCE` at the two new `0x14` copies.
4. **TD7-02** (trivial): use `guards::CURRENCY_FORM` for the currency form.
5. **TD3-01** (trivial): stop advertising the deleted KFM parser and Gamebryo 2.3 document.
6. **TD3-02** (trivial): move the `OBLIVION_DIALECT` doc block back.
7. **TD8-01** (trivial): delete two unused `MeshRegistry` methods.
8. **TD2-04** (trivial): delete the test-only VATS query rule or make it the one rule.
9. **TD2-03** (small): one take-or-build helper for the actor clip provider.
10. **TD7-04** (small): dispatch menu canvases on a game key, not the log label.

## Top 5 Medium Investments

1. **TD2-02:** replace the ten `Option` fields on `MenuDocument` with one enum.
2. **TD2-01:** one list cursor for the paged MenuXml menus. Best done with TD2-02.
3. **TD1-01 + TD1-02:** split the two `texture_registry` files together.
4. **TD1-03:** move the ground-cover and UI overlay helpers out of `app_frame.rs`.
5. **TD1-04:** move the telemetry resources out of `core/src/ecs/resources/mod.rs`.

## Findings

### Dimension 1: Complexity

### TD1-2026-12-07-01: `texture_registry/upload.rs` crossed 2000 production lines (1993 to 2135)
- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `crates/renderer/src/texture_registry/upload.rs`
- **Status**: NEW
- **Effort**: medium
- **Description**: The file holds two jobs. One is DDS enqueue and batch recording (`enqueue_dds_*`, `flush_upload_batch`, `record_queued_upload`, `install_staged`). The other is streaming and budget policy (`BudgetRow`, `EvictionCursor`, `FundingPool`, `apply_wanted`, `spend_budget`, promotion and demotion, `fill_residency_telemetry`).
- **Evidence**: `prod_loc` gives 2135; 1993 at a8ee65d44.
- **Impact**: Every streaming-policy change and every upload change edits the same file.
- **Related**: TD1-02, TD9-01, closed #6948
- **Suggested Fix**: Move the policy half into the existing `budget.rs` / `residency.rs` siblings (or a `streaming.rs`). Update `texture_registry::SOURCES`, `texture_registry_tests.rs` and `function_size_pin_tests.rs`, which read this file as text.

### TD1-2026-12-07-02: `texture_registry/mod.rs` crossed 2000 production lines (1939 to 2032)
- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `crates/renderer/src/texture_registry/mod.rs`
- **Status**: NEW
- **Effort**: small
- **Description**: Besides the types and constructor, the module owns the whole bindless descriptor layer: layout and pool builders, pending set writes, the first-level table writes and `recreate_descriptor_sets`.
- **Evidence**: `prod_loc` gives 2032; 1939 at a8ee65d44.
- **Impact**: Descriptor-write changes and registry changes collide.
- **Related**: TD1-01
- **Suggested Fix**: Move the descriptor layer to `texture_registry/descriptors.rs`. The descriptor guard's `texture_registry/mod.rs` exemptions (`vulkan/descriptors.rs`) move with it.

### TD1-2026-12-07-03: `byroredux/src/app_frame.rs` crossed 2000 production lines (1966 to 2072)
- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `byroredux/src/app_frame.rs`
- **Status**: NEW
- **Effort**: medium
- **Description**: `render_one_frame` sits beside three separable groups of helpers: ground-cover preparation (`prepare_groundcover_models`, `collect_and_prepare_groundcover`, the bench drivers), UI overlay ticking (`tick_ui_overlay`, `tick_hud_overlay`), and menu presentation (`present_*`).
- **Evidence**: `prod_loc` gives 2072; 1966 at a8ee65d44.
- **Impact**: Each new menu edits the frame driver file.
- **Suggested Fix**: Create `app_frame/groundcover.rs` and `app_frame/ui_overlay.rs`. Several source-scan tests `include_str!` this file and must follow the moved code.

### TD1-2026-12-07-04: `core/src/ecs/resources/mod.rs` crossed 2000 production lines (1881 to 2007)
- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `crates/core/src/ecs/resources/mod.rs`
- **Status**: NEW
- **Effort**: small
- **Description**: Most of the file is diagnostic payloads (`DebugStats` through `TerrainSeamStats`, `GiCacheStats`, `ShadowMaskCensus`), plus the screenshot and depth capture bridges, next to the few engine resources (`DeltaTime`, `EngineConfig`, `ItemInstancePool`).
- **Evidence**: `prod_loc` gives 2007; 1881 at a8ee65d44.
- **Impact**: Each new telemetry counter grows the file every ECS user opens.
- **Suggested Fix**: Split into `resources/telemetry.rs` and `resources/capture.rs` and re-export from `mod.rs`, so no caller changes.

### TD1-2026-12-07-05: `step_skyrim_items` arrived as a 366-line function with no size budget
- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `byroredux/src/scaleform_items.rs` (`step_skyrim_items`)
- **Status**: NEW
- **Age**: c94298a83, 2026-11-30
- **Effort**: small
- **Description**: One function handles the open-state checks, the dispatch of every movie callback and the feed back to the movie.
- **Evidence**: 366 code lines, counted without blanks or comments. No `function_line_count` pin names it.
- **Impact**: The Skyrim inventory, container and barter behaviour can only be tested through the whole function.
- **Suggested Fix**: Extract the `request.method` match into a handler that returns an action, and the feed into its own function.

### Dimension 2: Duplication

### TD2-2026-12-07-01: Five paged MenuXml menus each write their own list cursor, and they already disagree
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/menuxml_barter.rs` (`Pane::scroll_to_selection`), `menuxml_container.rs` (`ensure_visible`), `menuxml_inventory.rs` (`feed`), `menuxml_oblivion_items.rs` (`feed`), `menuxml_recipe.rs` (`feed`)
- **Status**: NEW
- **Effort**: small
- **Description**: Each menu clamps `selected` and `offset` itself, steps the selection itself and maps the mouse wheel to a step itself. Four clamp `offset` to `count - ROWS`; the Oblivion items menu does not.
- **Evidence**: Oblivion: `state.offset.min(state.selected).max(state.selected.saturating_sub(ROWS - 1))`. With 20 items, offset 14 and the last item selected, removing it leaves offset 14 and a blank sixth row. The other four would scroll back to 13. By reading; not checked on screen. The wheel `Lines | Pixels` destructuring and sign test are repeated in nine menu files.
- **Impact**: A paging fix has to be made five times; one copy already differs.
- **Related**: TD2-02
- **Suggested Fix**: One `ListCursor { selected, offset }` with `step`, `clamp(count, rows)` and a wheel helper, beside `menu_xml_input`.

### TD2-2026-12-07-02: `MenuDocument` carries ten mutually exclusive `Option` menu states
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/menuxml_document.rs` (`MenuDocument`), `byroredux/src/main.rs` (input routing chain), `byroredux/src/app_frame.rs` (`document_items_open` and the message-box guard)
- **Status**: NEW
- **Effort**: medium
- **Description**: `oblivion_dialogue`, `oblivion_items`, `fallout_inventory`, `fallout_container`, `item_quantity`, `fallout_barter`, `fallout_recipe`, `fallout_level_up`, `fallout_vats` and `loading_spinner` are separate `Option` fields. Adding a menu edits the struct, its one-line constructor, an `else if let` chain in `main.rs` and hand-written `is_some()` lists elsewhere.
- **Evidence**: `document.oblivion_items.is_some() || document.fallout_inventory.is_some() || … || document.fallout_vats.is_some()` in `app_frame.rs`.
- **Impact**: A forgotten list compiles silently and leaves a menu outside HUD hiding or input routing.
- **Suggested Fix**: One `enum MenuState` with `route`, `is_items_menu` and `blocks_message_box`, so the compiler asks for each new menu.

### TD2-2026-12-07-03: "Take or build the actor clip provider" is written four times
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/app_step.rs` (`step_vats_playback`, `step_interior_forced_weather`, `step_actor_graphs`, `step_kf_idles`)
- **Status**: NEW
- **Age**: fourth copy 5d7ca28e0, 2026-12-04
- **Effort**: small
- **Description**: Each function removes `ActorClipProvider` from the world, builds it from `effective_args()` when absent, uses it and reinserts it, in two different spellings.
- **Evidence**: `.remove_resource::<ActorClipProvider>().unwrap_or_else(|| …build_texture_provider(&args)…)` twice; `try_resource().is_none()` then `insert_resource` then `remove_resource` twice.
- **Impact**: A change to when the provider is rebuilt (for example after an archive is replaced on disk, as the texture streamer does) must be made four times.
- **Suggested Fix**: `fn with_actor_clip_provider(&mut self, f: impl FnOnce(&mut World, &TextureProvider))`.

### TD2-2026-12-07-04: The `GetVATSValue` "param_2 is a form" rule has a public copy that only its own test calls
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/scripting/src/vats_context.rs` (`query_param_is_form_id`), `crates/plugin/src/esm/records/condition.rs` (`vats_value_param_is_form_id`)
- **Status**: NEW
- **Effort**: trivial
- **Description**: The plugin remap uses raw indices `0..=3 | 9 | 10`. The scripting function spells the same set with named query constants and has no production caller. Both doc comments say the other mirrors it, and no test compares them.
- **Evidence**: The only call of `query_param_is_form_id` outside its definition is the test in the same file.
- **Impact**: Adding a form-valued query to the named list changes nothing at load time, and its test still passes.
- **Suggested Fix**: Delete the scripting function and its test, or add a test that asserts the two agree over every query index through the remap path.

### Dimension 3: Stale docs and comments

### TD3-2026-12-07-01: Status docs still advertise the deleted KFM parser and Gamebryo 2.3 reference
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `ROADMAP.md` (Animation and actors: "KFM binary parser"), `docs/COMPATIBILITY.md` (row "`.kf` / `.kfm` animation containers", marked done), `README.md` ("docs/legacy/ — Gamebryo 2.3 architecture reference, …")
- **Status**: NEW (the `animation.md` copy of the KFM claim is NIF-D4-2026-12-07-01)
- **Age**: 621f56e3f
- **Effort**: trivial
- **Description**: 621f56e3f deleted `crates/nif/src/kfm.rs` and the SDK-derived documents. `docs/legacy/` now holds only `nif.xml`, its licence, the Papyrus API reference and the Creation Engine UI note.
- **Evidence**: `ls docs/legacy`; no `parse_kfm` in any `.rs` file.
- **Impact**: The public compatibility table claims a format the engine does not read.
- **Suggested Fix**: Drop `.kfm` from the two status rows and the Gamebryo 2.3 entry from README.

### TD3-2026-12-07-02: `VATS_SIDE_INDICES` was inserted under `OBLIVION_DIALECT`'s doc block
- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `crates/scripting/src/condition/catalog.rs` (`VATS_SIDE_INDICES`, `OBLIVION_DIALECT`)
- **Status**: NEW
- **Age**: d46924740, 2026-12-04
- **Effort**: trivial
- **Description**: The Oblivion dialect documentation now heads the FO3 / FNV VATS index array, and `OBLIVION_DIALECT`, which several doc links point at, has none.
- **Evidence**: `scripts/check-rust-doc-owners.py a8ee65d44 HEAD` reports "`VATS_SIDE_INDICES` picked up documentation from `OBLIVION_DIALECT`". CI checks only each push's own range, so a later green run does not revisit it. The same local run also reports `mesh.rs` (already REN-2026-12-07-D5-01), `limbs.rs` (a false positive: the text is on the function it describes) and a group heading in `records/items.rs` that names only 4 of the 11 `WEAP_DNAM_*` offsets below it.
- **Impact**: The dialect's rule is read as the VATS array's.
- **Suggested Fix**: Move the first block down to `OBLIVION_DIALECT`.

### Dimension 7: Magic numbers

### TD7-2026-12-07-01: The radiance-cache CPU mirror keeps its own copy of the three LOD constants
- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/src/radiance_cache.rs` (`RADIANCE_CACHE_SCENE_SCALE`, `RADIANCE_CACHE_LOGARITHM_BASE`, `RADIANCE_CACHE_LEVEL_BIAS`), `crates/renderer/src/shader_constants_data.rs`
- **Status**: NEW
- **Age**: 2797edd13, 2026-12-07
- **Effort**: trivial
- **Description**: The constants were promoted into `shader_constants_data.rs`, which the shader header is generated from. The mirror module still defines its own three, and its module doc still says it will re-export them "at which point" they are promoted. Its tests exercise only the Rust copy, and its functions have no production caller.
- **Evidence**: Both files declare `16.0`, `2.0` and `1.0`. No test compares them.
- **Impact**: Refitting the level scheme (which REN-2026-12-07-D2-02 asks for) changes the shader and leaves the mirror's tests green on the old values.
- **Related**: REN-2026-12-07-D2-02
- **Suggested Fix**: Replace the three definitions with `pub use crate::shader_constants::…` and correct the module doc.

### TD7-2026-12-07-02: The currency form `0x0F` is re-declared beside `guards::CURRENCY_FORM`
- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `byroredux/src/barter.rs` (`CURRENCY`), `byroredux/src/menuxml_oblivion_items.rs` (`GOLD`), `byroredux/src/scaleform_fo4_container.rs` (`CAPS`), `byroredux/src/scaleform_items.rs` (bare `0xF`), `crates/scripting/src/fragment/effects/player_stats.rs` (local `CAPS`), `crates/scripting/src/fragment/vm.rs` (`FO4_CAPS`, `SKYRIM_GOLD`, `STARFIELD_CREDITS`)
- **Status**: NEW
- **Effort**: trivial
- **Description**: `byroredux_scripting::guards::CURRENCY_FORM` is public and documented as the currency form of every master that has one. Three of the copies above came with the new item menus.
- **Evidence**: `pub const CURRENCY_FORM: u32 = 0x0000_000F;` in `crates/scripting/src/guards.rs`.
- **Impact**: Currency handling cannot be found by symbol.
- **Suggested Fix**: Use `CURRENCY_FORM`; where a per-game name reads better, alias it.

### TD7-2026-12-07-03: Two new copies of the player reference `0x14` landed the day #7527 closed
- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `byroredux/src/crafting/transaction.rs` (`const PLAYER_REFERENCE: u32 = 0x14;`), `crates/scripting/src/obscript_schematics.rs` (`const PLAYER: u32 = 0x14;`)
- **Status**: Regression of #7527
- **Age**: ebad143da and d2fc10dfc, 2026-12-05
- **Effort**: trivial
- **Description**: 881482a13 made `PLAYER_REFERENCE` the one definition. Both schematic commits declare it again; one reuses the shared name for a private copy.
- **Evidence**: The two lines above.
- **Impact**: The player-identity contract is again not findable by symbol, and nothing guards it.
- **Suggested Fix**: Import `byroredux_plugin::esm::records::actor::PLAYER_REFERENCE` in both.

### TD7-2026-12-07-04: Menu canvas sizes are chosen by comparing the profile's log label
- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `byroredux/src/menuxml_document.rs` (`MenuDocument::open`)
- **Status**: NEW
- **Effort**: small
- **Description**: Three match guards compare `assets.profile.menu.label` with `"Oblivion"`, `"Fallout 3"` and `"Fallout: New Vegas"`. `MenuProfile::label` is documented as "Human label for logs".
- **Evidence**: `if assets.profile.menu.label != "Oblivion" =>`.
- **Impact**: Renaming a log label silently changes menu canvas sizes, and any other label takes the Fallout branch for level-up.
- **Suggested Fix**: Give `MenuProfile` a family enum, or per-menu canvas fields, and match on that.

### Dimension 8: Dead code

### TD8-2026-12-07-01: Two `MeshRegistry` methods have no production caller
- **Severity**: LOW
- **Dimension**: 8 Dead code
- **Location**: `crates/renderer/src/mesh.rs` (`admit_uncached_prop_upload`, `tree_resident_vertices`)
- **Status**: NEW
- **Effort**: trivial
- **Description**: `admit_uncached_prop_upload` is a prop-only wrapper that only this file's tests call; production calls `admit_uncached_upload`, whose doc still defers to the wrapper. `tree_resident_vertices` has no caller at all.
- **Evidence**: `grep -rnw` over `crates` and `byroredux`.
- **Impact**: rustc does not report unused `pub` items in a library, so they stay.
- **Suggested Fix**: Delete both, moving the #7539 sentence onto `admit_uncached_upload`.

### Dimension 9: Test hygiene

### TD9-2026-12-07-01: `texture_registry::SOURCES` says it holds every production file and omits three of seven
- **Severity**: LOW
- **Dimension**: 9 Test hygiene
- **Location**: `crates/renderer/src/texture_registry/mod.rs` (`SOURCES`); consumer `texture_alpha_and_avg_rgb_are_not_hashed_by_texture_handle` in `crates/renderer/src/vulkan/context/mod.rs`
- **Status**: NEW
- **Effort**: trivial
- **Description**: The constant concatenates `lookup.rs`, `release.rs`, `upload.rs` and `mod.rs`. `budget.rs`, `residency.rs` and `dynamic_rgba.rs` (about 1100 lines) are not in it. Its own doc names the failure: a negative assertion over a shrunken corpus passes by not looking.
- **Evidence**: The `concat!` list against `ls crates/renderer/src/texture_registry/`.
- **Impact**: The forbidden per-handle hash maps could return in any of the three files with the guard green. TD1-01 proposes moving more code into two of them.
- **Suggested Fix**: Add the three files (keeping `mod.rs` last), or walk the directory at test time.

## Dimensions with no findings

- **4 Audit-finding rot:** `_audit-validate.sh` fails at 325a9f05f on two skill symbols (`engine_defaults`, `lock_order_job_propagates_cargo_status_through_tee`). Both are already fixed on `main` by 863d104e2, so nothing is filed. Skill-content rot found elsewhere in this run (SPT-2026-12-07-D3-04) is not repeated.
- **5 Stale markers:** 43 hits, the same false-positive classes; none in the shaders. The attribution block in `triangle.frag` is present.
- **6 Stubs:** zero `unimplemented!` / `todo!()`; every `panic!("not …")` hit is in a test module. The radiance-cache scaffold is already covered by PERF-2026-12-07-D5-01 and REN-2026-12-07-D2-02.

## Deferred and publishing notes

- The new radiance-cache pass adds one more hand-written compute-pass teardown; it belongs on open #6371.
- The worker pool's five `allow(dead_code)` items are the cancel and `wanted` API the shipped PRD requires (WKP-PRIO-004, WKP-DEL-005). Not filed.
- TD1-01, TD1-02 and TD9-01 touch the same directory; publish or fix them together.

## Not verified

- No local Clippy, machete or test run. Gate state is CI's at 325a9f05f.
- The dead-code and duplication searches are text scans of items added since a8ee65d44; older unused `pub` items were not re-swept.
- TD2-01's blank row was derived from the code, not seen on screen.

Suggest: `/audit-publish docs/audits/AUDIT_TECH_DEBT_2026-12-07.md`
