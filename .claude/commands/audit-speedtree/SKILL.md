---
description: "Audit the SpeedTree (.spt) TLV walker (crates/spt), the placeholder-billboard import, the TREE→billboard/wind wiring, the tree generator and its preview-gated engine route, and the reference-billboard comparison for Oblivion / FO3 / FNV"
argument-hint: "--focus <dimensions> --depth shallow|deep"
---

# SpeedTree Subsystem Audit

Audit `crates/spt` (~13.9k LOC in `src/`, ~5.4k of it the feature-gated `recon` harness and ~4.3k
`generate/`, both counts with their tests; `.spt` is pre-Skyrim only — Skyrim+ trees are NIFs rooted
at `BSTreeNode`, `/audit-nif`). On the default engine path it does two things: (1) walks the `.spt`
parameter stream as tag-length-value data, and (2) emits a **placeholder billboard** `ImportedScene`
so TREE cells render *something* instead of failing or going treeless. It also holds a tree
**generator**, which the engine calls only with the `render.tree_geometry_preview` setting on (off by
default; Dim 3), and the offline tool that compares its output with the reference billboards (both
under Settled facts; Dim 7 covers the generator, no numbered dimension covers the tool itself).

**Settled facts** (verify against code, then treat as premises):
- `.spt` is a procedural tree *definition* (parameters, BezierSpline curves, texture names) —
  there is **no geometry tail to decode** (#3808, 2026-09-07; the largest of 159 corpus files is
  8,793 B). Layout notes: `crates/spt/docs/format-notes.md`; the earlier `0x4E25`/`0x4E21`
  "geometry-tail markers" were arithmetic slips (0 of 159 files).
- **One reader, one tag table** (TREE Phase 1, #7447). `parser::walk` types every tag by
  `tag::dispatch_tag` and all 159 corpus files walk to exactly their last byte; the `recon` census
  uses the same walk, so there is no second table to disagree with. A walk that stops short keeps
  what it read and records a `WalkStop` (tag, offset, reason) in `SptScene::stop` (TREE-DEC-010).
  Curves parse in `curve.rs`; settings group into levels in `level.rs` (`SptScene::levels`), the
  generation values 6010–6012 coming from the block before each level.
- `parse_tree` decodes SNAM as SpeedTree seeds and CNAM as `TreeData` (TREE-DEC-006/-009). Only the
  generator route consumes them (`placement_seed` over the seeds; `leaf_shape` takes CNAM's leaf
  curvature and angles). `SpeedTreeWind` uses the neutral `(1, 0)` pair because no CNAM field is a
  response or stiffness (#3190).
- **Generator** (TREE Phase 2, #7448; `crates/spt/src/generate/`): `generate` grows a trunk,
  branches, leaf cards and fronds from a `Definition`, a seed, the record's `LeafShape` and which textures
  resolved (`TextureSources`; paths come from `crate::textures`, which the engine's ICON lookup
  also uses). Fronds (`generate/fronds.rs`, 86e4c7009, Refs #7449) are flat quads on their carrier
  branches, built only when `fronds_enabled` and a frond texture resolves, and charged to the leaf-card
  budget; with fronds off the texture names list no frond map. Their readings are Provisional, and
  no vanilla model builds any (the one that enables them ships no frond map). Leaf cards go on every branch above the trunk that has no branch
  of its own (`Carriers::Childless`; on the trunk when there is no level above it), which the owner
  chose by eye (f4dbde87b); `LastLevel` and `EveryBranch` are its rivals. A part with no texture source is left out and named, which is
  not Partial (TREE-GEN-031). A variant whose bark overruns the vertex or triangle budget has its wood
  thinned until it fits — end caps above the trunk, then ring sides and segments from the deepest level
  up, the trunk last — instead of ending as `Fallback::Budget` (325a9f05f, Refs #7449; a variant still over
  budget at the leanest bark, as *shrubhydrangeabluesu* is at 17,010 vertices, falls back as before); a size whose box round the bark and leaf vertices has a non-finite
  centre or radius ends as `Fallback::NotFinite` (e5c66a7d3, #7908; `generate/tests.rs`), so an
  astronomically large tree never reaches the mesh upload or a BLAS. The engine and the recon tool build a variant through the one
  `generate::Prepared` / `variant_seeds` pair (`generate/prepared.rs`); `import/generated.rs`
  (`grow_variant` on any thread, `GrownVariant::import` with the string pool, `import_variant` for
  both) turns it into at most three meshes, bark, leaf cards and fronds (c73493582, c8dc1d5ac, e933e8039).
  Hold it to: it reads the file only through the `Param` table in `params.rs`, whose Consumed
  entries a census check must back (TREE-DEC-002/-012); `TreeInputs` carries no name, path, ID or
  hash (TREE-GEN-023) and no reference-billboard value (TREE-GEN-022); randomness is keyed by branch
  path, never a running state (TREE-GEN-001, checked across threads and processes); counts are
  checked against `Limits` before allocation and output is finite (TREE-GEN-012/-020). Its curve
  readings and constants (`readings.rs`, each rival beside the one in use) are unverified (#7460):
  a wrong-looking shape is not by itself a finding. A default moves only through the search of
  `recon/fit.rs` (`spt_compare --readings`, `docs/readings.md`; tuning set only), which exits
  non-zero when `Choices::default()` is not where it ends — except the leaf carriers: the search
  starts from `Choices::SEARCH_START` (`FIRST_BUILT` plus the owner's rule), measures the two rival
  rules and never adopts them (`Verdict::Held`). Its measure does not prefer the owner's rule, so
  that is not a finding. The search chooses and verifies no name. Held-out species (`species-split.md`) must not be used to choose a reading or
  constant (TREE-VER-011/-013), so audit probes report per-model results for tuning-set files only.
  The coverage report names held-out variants only with `--name-held-out`; audits report them as
  counts. Guards: `generate/tests.rs` (`each_setting_moves_its_property_and_leaves_lower_levels_alone`,
  `each_leaf_setting_moves_its_property_and_leaves_the_bark_alone`,
  `outcomes_follow_what_is_enabled_and_what_resolves`,
  `each_carrier_reading_shares_the_cards_among_its_own_branches`,
  `hostile_values_never_panic_or_emit_a_non_finite_vertex`), `recon/fit/tests.rs`
  (`a_rival_is_adopted_only_past_the_margin_and_without_losing_models`) and the corpus test.
- **Comparison tool** (TREE Phase 2; `recon/compare.rs` over the CPU rasteriser `recon/raster.rs`,
  command `examples/spt_compare.rs`, design `exal-trees.md` §11): the per-tree checks, outline
  measures, recognition ranks and review sheets, and since #7449 the recognition score
  (`recon/score.rs`, `spt_compare --score tuning|held-out`: self-recognition over engine seeds 1-8
  ranked against a seed-9 tree of every non-exempt model, the default-on gate of TREE-VER-021 with
  the PRD §8.1 numbers; 5d6596734). The checked-in owner state lives in `review.rs` (always compiled)
  and its files: `review-ledger.tsv` (a verdict holds only while the output hash it judged still
  matches, TREE-VER-017/-018), `original-manifest.tsv` (TREE-VER-024) and `held-out-scores.tsv`,
  written by `spt_review` / `spt_compare`; no engine code reads them yet (TREE-GEN-016, -030 are
  unbuilt). Hold it to: its limits equal PRD §8.1; the frame
  comes from record data, never from the reference's opaque area (TREE-VER-001/-003); the generator
  takes nothing from it (TREE-GEN-022); and it generates and scores **only tuning-set models** —
  held-out references appear only as ranking candidates, except in a `--score held-out` run, which
  appends its result to `held-out-scores.tsv` (generator version, commit, passing or not) *before*
  printing it and prints the set's totals only. `spt_compare <dir> --held-out` (held-out review
  sheets) and `spt_review record` (a held-out verdict) refuse unless the current generator version's
  held-out score is recorded (f918198cf, b598694ad). A way to score a held-out model without
  recording the computation (TREE-VER-022/-023) is a finding. The first held-out run (9ac323587,
  generator 56cc959ad19b54c0) did not pass the gate (top five 12.5 % against a 48.2 % threshold), so
  the preview setting stays off by default; per-set approval rates come from `spt_review status`
  (f6370fb7f, TREE-VER-012). Sheets hold game images and are not
  checked in. A failing check or a poor rank is the report's result, not a defect in the tool.
  Guards: `recon/compare/tests.rs` and `recon/raster.rs`'s tests (CI's recon lane).

**Not here**: distant tree/object LOD (`/audit-exterior`). Drawing near trees as geometry is the
promise of `docs/prd/speedtree-geometry.md` (ACTIVE since 2026-11-28: ByroRedux builds its own
generator; tracking #7445, phases #7446-#7451). Phases 0 (#7446), 1 (#7447) and 2 (#7448, the owner's go recorded in PRD revision 29, 42dad6208)
are closed — Phase 2 left the generator, the comparison tool and the preview-gated engine route;
Phase 3 (#7449, foliage for every model, the held-out gate), 4 (#7450) and 5 (#7451) are open, as
are #7459 and #7460 — check the phase issues for current state. The owning design is `docs/engine/exal-trees.md`
(rewritten in Phase 0, still marked PROPOSED); §4.4, §4.5 and the §8.6 "as built in the engine" table
record what the route does and does not do (exterior and interior cell loads grow off the main
thread, the loose route inline; the resident cap, TREE-GEN-024, is built, fdd523661; return to
baseline, TREE-GEN-025, is shown only as no growth over a soak; no sway, no collider, no detail
levels or far tier, so TREE-GEN-035 does not apply yet). Do not file the default billboard, or an item recorded there as not built, as a gap.

**Architecture**: Single-pass — small enough to run all dimensions inline.

Read `.claude/commands/_audit-common.md` and `.claude/commands/_audit-severity.md` for shared protocol.

## Scope

**Crate**: `crates/spt/src/` — `parser.rs`, `tag.rs`, `curve.rs`, `level.rs`, `version.rs`,
`stream.rs`, `scene.rs`, `names.rs`, `textures.rs`, `review.rs` (ledger / manifest, no runtime caller), `generate/`, `import/{mod,generated}.rs`, feature-gated `recon/{mod,census,compare,coverage,fit,games,raster,score,silhouette,split,variants}.rs` (analysis only,
no runtime caller). The reports `crates/spt/docs/{tag-census,coverage}.md` are generated by
`examples/spt_census.rs`, `{billboard-census,species-split,foliage-census}.md` by
`examples/spt_billboard_census.rs`, `comparison.md` and `readings.md` by
`examples/spt_compare.rs` (all three examples read the games through `examples/common/corpus.rs`; `examples/spt_review.rs` writes `review-ledger.tsv` and `original-manifest.tsv`, and `spt_compare --score held-out` appends `held-out-scores.tsv`), and
`crates/spt/docs/tree-record-census.md` by `crates/plugin/examples/dump_tree_stats.rs` (do not
hand-edit them). Public surface in `lib.rs` (`parse_spt`,
`walk`, `import_spt_scene`, `SptImportParams`, `grow_variant`, `import_variant`, `import_generated`,
`GrownVariant`, `GeneratedVariant`, `SptScene`, `parse_curve`, `Level`, `detect_variant`,
`dispatch_tag`; `synthetic_definition` under the `test-support` feature).

**Wiring cross-cuts**:
- `byroredux/src/cell_loader/references/synth_child.rs` (`.spt` dispatch, `import_uncached_model`) →
  `references/tree_geometry.rs` (`import_spt_placement`: staged variant, inline variant, else
  placeholder; `placeholder_if_no_room`) → `references/import.rs` (`read_spt`, shared with the loose
  route; `parse_and_import_spt`, `spt_cached_import`, `resolve_spt_model_path`,
  `resolve_tree_icon_path`); `cell_loader/nif_import_registry.rs` (`spt_cache_key`,
  `spt_geometry_cache_key`, `CachedNifImport.speedtree_wind` / `generated_tree`);
  `cell_loader/spawn/mesh_instance.rs` (supplies `cached.speedtree_wind`
  and routes through `translate_material`) into the shared `scene/mesh_entity.rs::attach_mesh_components` (attaches `Billboard`
  from `mesh.billboard_mode` and `SpeedTreeWind`, ee2862cda #6690);
  `byroredux/src/streaming/pre_parse.rs` (skips `.spt` in prefetch via `is_spt_model_path`, a byte-level
  suffix test — a `&str` byte-index slice there panicked on a trailing U+FFFD, fixed in c83e4837a, #5137;
  with the preview on, `grow_cell_variants` reads the cell's definitions on the stream coordinator and
  grows them as a `tree_growth` worker-pool job, 96f3af106 #7795); `cell_loader/load.rs` does the same
  for interiors through `GrowingTrees`.
- Generated-geometry plumbing: `byroredux/src/streaming_helpers.rs` (stages `GrownTreeVariants`;
  `prop_bound_per_cell`), `crates/renderer/src/mesh.rs` + `mesh/pool_limits.rs`
  (`GeometryAdmissionClass::Tree`, below props; `TREE_RESIDENT_{VERTEX,BYTE}_CAP`), `crates/core/src/settings/builtin.rs`
  (`TREE_GEOMETRY_PREVIEW_SETTING_ID`).
- `byroredux/src/scene/nif_loader.rs` — the `--tree` loose route: a **parallel** path calling
  `import_spt_scene` with `SptImportParams::default()` (no TREE metadata), or, with the preview on,
  `import_loose_spt` (the definition's main seed; `--tree-icon` names the foliage).
- `crates/plugin/src/esm/records/tree.rs` (`parse_tree` → `TreeRecord`: OBND/ICON/MODB/SNAM/CNAM/
  BNAM/PFIG; `has_speedtree_binary`); `byroredux/src/systems/billboard.rs` (rotation + shared-wind
  bend); `crates/core/src/ecs/components/billboard.rs` (`SpeedTreeWind`).

**Acceptance**: every file reads whole in `crates/spt/tests/parse_real_spt.rs`
(`parse_rate_{fnv,fo3,oblivion}_spt`; `#[ignore]`, env `BYROREDUX_{FNV,FO3,OBL}_DATA`; 10 + 10 +
113 Oblivion + 26 Shivering Isles): walked to the last byte, every curve parsed, every level
attributed, with each archive's file count pinned, and every file decodes for the generator
with no panic or non-finite vertex; un-decoded trees render a billboard, never an
`Err` out of the cell loader.

## Parameters (from $ARGUMENTS)

- `--focus <dimensions>`: comma-separated numbers. Default: all 7.
- `--depth shallow|deep`: `shallow` = walker contract + wiring from source; `deep` = also run the
  corpus harness. Default `deep`.

## Extra Per-Finding Fields

- **Dimension**: Walker Byte-Accounting | Placeholder Fallback | TREE→Billboard Wiring | Per-Game Variants | Tag Dictionary | NIFAL Material Translation | Generator

## Phase 1: Setup

1. `mkdir -p /tmp/audit/speedtree`.
2. `gh issue list --repo matiaszanolli/ByroRedux --limit 200 --json number,title,state,labels --search "speedtree OR spt OR TREE" > /tmp/audit/speedtree/issues.json`.
3. Read the most recent `docs/audits/AUDIT_SPEEDTREE_*.md` (sort by date). Findings it lists as
   closed are regression guards — `gh issue view` before treating any list as current.
4. `cargo test -p byroredux-spt` (default lane). CI also compiles the feature-gated recon
   examples and unit tests (`cargo check -p byroredux-spt --features recon --examples`,
   `cargo test -p byroredux-spt --features recon --lib`).
5. `deep` only — corpus: `BYROREDUX_FNV_DATA=… cargo test -p byroredux-spt --release --test parse_real_spt -- --ignored --nocapture`
   (and `_FO3_DATA` / `_OBL_DATA`); per-file dumps via the recon examples
   (`cargo run -p byroredux-spt --features recon --example spt_walk`; also `spt_tagmap`, …).
   Regenerate `tag-census.md` with `spt_census` and diff it: it must not change on its own.
   Likewise `coverage.md` (`spt_census --coverage`, `recon/coverage.rs`, TREE-DEC-005): a tag
   moves out of Raw only when the reader gives it a type, and is Consumed or Provisional only
   when `Definition::read` takes that entry. `--coverage` takes no archive paths (it reads the
   masters and archives of `recon/games.rs`) and ends with every variant's outcome (TREE-DEC-008).
   The ROADMAP §SpeedTree trees table copies its totals.
   And `comparison.md` (`spt_compare <directory-outside-the-repo> > comparison.md`) and
   `readings.md` (`spt_compare --readings`, several minutes): they change only with the generator,
   the tool or the game data. Do not run `--tuning` to look for one model to fix
   unless the work is tuning.

## Phase 2: Dimensions

Ordered by risk.

### Dimension 1: Walker Byte-Accounting
Paths: `crates/spt/src/{parser,stream}.rs`
First step: `cargo test -p byroredux-spt` then diff `read_item` payload sizes against `tag.rs`
**Highest risk**: most tags have no length framing — the walker advances by the payload kind's
fixed size, so one wrong size desyncs everything after it.
**Guards**: `parser.rs` unit tests (`every_shape_walks_to_the_last_byte_and_decodes`,
`a_walk_that_stops_names_the_tag_and_keeps_what_it_read`,
`tag_13005_is_a_counted_string_whether_empty_or_not`), `tests/parse_synthetic_spt.rs`
(`generator_output_matches_pinned_bytes`, `parser_decodes_every_dispatch_arm_against_pinned_fixture`),
`tests/parse_real_spt.rs` (opt-in; the whole-corpus gate).
**Checklist**:
- Each `SptTagKind` advances exactly its size: `U8`=1, `U32`=4, `Vec3`=12, `FixedBytes(n)`=n,
  `String`=4+len, `ArrayBytes{stride}`=4+count×stride, `Bare`=0.
- `parse_spt` errs only on a missing magic header. Every other failure (unknown tag, truncated
  count, count over the 64 KiB **byte** cap on count × stride, payload past the end, trailing
  bytes) is a `WalkStop` that keeps the entries before it; both load routes warn with the tag and
  offset (`read_spt`). A path that returns an empty or silently shortened scene is a finding.
- Little-endian, unconditional (every `.spt` is `__IdvSpt_02_`); flag any host-endian read.
- A walk to the last byte does not prove every size: two wrong sizes can cancel. The census checks
  (`tag-census.md` "Checks") are the second line.
**Output**: `/tmp/audit/speedtree/dim_1.md`

### Dimension 2: Placeholder Fallback Correctness
Paths: `crates/spt/src/import/mod.rs`, `byroredux/src/systems/billboard.rs`
First step: `cargo test -p byroredux-spt placeholder`
**Guards**: `import/mod.rs` tests: `placeholder_normals_point_negative_z_for_billboard_arc`,
`placeholder_index_winding_produces_negative_z_geometric_normal`, `placeholder_uses_obnd_bounds_when_present`, `billboard_texture_wins_over_both_leaf_sources`,
`billboard_texture_shapes_the_quad_to_bnam_at_obnd_height`, `leaf_sheet_quad_keeps_the_obnd_precedence`,
`non_finite_bnam_falls_through_instead_of_producing_a_nan_quad`, `leaf_texture_override_wins_over_spt_tag`,
`empty_texture_leaves_path_unset_for_renderer_placeholder`.
**Checklist**:
- `import_spt_scene` **always** returns a one-node / one-mesh `ImportedScene`, and a `parse_spt`
  `Err` still reaches it: `parse_and_import_spt` and the `--tree` route both warn and pass
  `SptScene::default()` (#3078 — TREE metadata is enough for the placeholder). Skipping the REFR on
  a parse error is the regression (`malformed_spt_still_produces_placeholder`,
  `malformed_loose_spt_still_imports_placeholder`).
- Quad-texture precedence: `SptImportParams::billboard_texture` → TREE.ICON override → `.spt` tag
  4003 (first wins, relative paths only) → unset (renderer placeholder). `billboard_texture` is the
  tree's own whole-plant image `textures\trees\billboards\<stem>.dds`
  (`tree_lod_legacy::billboard_texture_path`), supplied by `parse_and_import_spt` whenever the archives
  hold it. ICON is a sheet of detached leaves or twigs: ranked first it drew Oblivion crowns with no
  trunk and FO3/FNV wasteland shrubs as twig sprays. Every vanilla `.spt` TREE has the image
  (`vanilla_spt_trees_all_have_a_billboard_texture`), including the 6 Oblivion records with no ICON.
- With the whole-plant image the quad takes BNAM's ratio at the OBND height (BNAM's own height
  without OBND; `image_framed_size`): the image is framed to BNAM. Sizing it from OBND's width
  squeezes FO3 `OasisElm02` to 56 %. Which height the original gives `Pine01` / `WhiteOak01` (OBND
  far taller than BNAM) is unverified.
- Otherwise, size precedence in `compute_billboard_size`: **OBND → BNAM → MODB → 256×512 default**, each
  through `clamp_billboard_extent` (returns `Option`, so a non-finite field falls through to the
  next tier; a bare `f32::clamp` is NaN-transparent and lets a NaN BNAM reach the quad, bounds and
  BLAS build, #3529). OBND beats BNAM on purpose (BNAM clamps tall trees). Measured: vanilla
  Oblivion has BNAM on 142/142 TREE records and no OBND, so the MODB tier is reached by 0 vanilla
  records. Which size fixes a tree's world height (the definition's own, BNAM, OBND or MODB, which
  takes in whether Oblivion should size from BNAM or MODB) is still open, tracked by #7459
  (TREE-GEN-008; #3740 closed 2026-08-31 for its comment half only). #7459 reports that Oblivion's
  MODB follows from BNAM in 132 of 142 records, so it is not independent evidence. Add new evidence
  there instead of filing again — a finding needs a source.
- Winding: front-face normal is `-Z`, indices `[0, 3, 2, 2, 1, 0]`, because the billboard system
  rotates via `Quat::from_rotation_arc(-Z, look_dir)`; `bs_bound` Z-up→Y-up swap uses
  `zup_to_yup_pos` with half-extents `(hx, hz, hy)`.
- Billboard mode `BsRotateAboutUp` in `compute_billboard_rotation` is a world-up yaw lock (no
  local frame available) — confirm it never drifts into pitch, which would tilt every tree.
**Output**: `/tmp/audit/speedtree/dim_2.md`

### Dimension 3: TREE → Billboard Wiring (highest report yield)
Paths: `byroredux/src/cell_loader/references/{synth_child,import,tree_geometry}.rs`, `byroredux/src/cell_loader/{nif_import_registry,spawn/mesh_instance}.rs`, `byroredux/src/streaming/pre_parse.rs`, `byroredux/src/scene/mesh_entity.rs`, `byroredux/src/systems/billboard.rs`, `crates/plugin/src/esm/records/tree.rs`
First step: `cargo test -p byroredux parse_and_import_spt` and, with data, `cargo test -p byroredux vanilla_tree` (the corpus gates are env-gated, not `#[ignore]`: `-- --ignored` runs 0 tests and reports success)
**Guards**: `references/import_tests.rs` — `vanilla_tree_models_all_resolve` and
`vanilla_tree_icons_all_resolve` (env-gated corpus gates), the pure-closure resolver tests
(`tree_model_resolves_leading_separator_bare_names_under_the_measured_directory`,
`tree_icon_resolves_bare_filenames_under_the_measured_directory`),
`parse_and_import_spt_surfaces_billboard_mode_on_mesh`, `malformed_spt_still_produces_placeholder`;
`systems/water.rs` pins the billboard system's `SpeedTreeWind` query shape by source text.
Live end-to-end gate: `docs/smoke-tests/m-trees.sh [fnv|fo3|obl|all]` (per-game entity + `Billboard`
floors; byro-dbg's `(no entities)` reads as a real zero so a broken `.spt` route is not blamed on
the attach, 811499b65, #5360; exits 0 on SKIP without data — run and reported via `/audit-runtime`).
**Checklist**:
- The `.spt` route fires when the TREE base's MODL ends in `.spt`; the TREE record comes from
  `record_index.trees`; mixed `.nif` + `.spt` REFRs coexist.
- **Model path**: every vanilla `.spt` MODL is a leading-separator bare filename (154/154) and the
  binaries live under a top-level `trees\` folder, outside `meshes\`. `resolve_spt_model_path` probes
  verbatim → `meshes\`-rooted → bare name under `SPT_CANDIDATE_DIRS` via exact-key lookup
  (`has_mesh_exact` / `extract_mesh_exact`), for `.spt` only; the streaming prefetch skips `.spt`
  (a miss there would write a negative registry entry that masks the sync-side resolve). Pre-fix
  0/154 records resolved. Hoisting `trees\` prefixing into the shared normaliser is the regression.
- **Icon path**: every vanilla `TREE.ICON` is a bare filename; `resolve_tree_icon_path` probes
  verbatim, then `textures\trees\leaves\` (93/93 measured), then `…\billboards\`; a miss warns
  naming the ICON. Same scoping rule — never in the shared `normalize_texture_path`.
- **Cache key** is per-(model path, TREE record) via `spt_cache_key` (records sharing one `.spt`
  carry different ICON/OBND/BNAM); a generated variant adds the seed
  (`spt_geometry_cache_key`, TREE-GEN-021). NIF keying unchanged.
- `parse_and_import_spt` and the generated route share `spt_cached_import`, which returns the same
  `CachedNifImport` shape as any model with synthetic defaults the spawn path must not mis-read as NIF-rooted (`bsx_flags = 0`, `root_flags = 0`,
  `attach_light_offset = None`).
- **Billboard attach is at mesh level**: `import_spt_scene` sets
  `mesh.billboard_mode = Some(BILLBOARD_MODE_BS_ROTATE_ABOUT_UP)` and the functional insert is
  `scene/mesh_entity.rs::attach_mesh_components`'s `if let Some(raw) = mesh.billboard_mode` (shared by both spawn paths since ee2862cda, #6690) (without it the quad spawns
  static). `placement_root_billboard` is a dead seam for SpeedTree (`spt_cached_import` reads it from
  the root node, which neither the placeholder nor the generated scene marks; the `spawn.rs` consumer
  is unreachable) — target findings at the mesh-level insert.
- **Wind**: placeholders carry `SpeedTreeWind::new(1.0, 0.0)` (neutral; cached as
  `CachedNifImport.speedtree_wind`, attached in `attach_mesh_components` — fed by `mesh_instance.rs` and the `nif_loader.rs` mesh route — and by the node-level
  `NiBillboardNode` insert in `nif_loader.rs`). `apply_speedtree_wind` in `billboard.rs` bends the canopy from the shared
  `WindField`: gust is clamped to a finite non-negative value before use (#3194), response/stiffness
  clamped, keyed off the `SpeedTreeWind` marker rather than one billboard enum.
  `WindField.direction` is engine-xz "blows toward" (#4729): the bend axis tips the crown
  **downwind** (same sense as the grass beneath it) and the gust wave travels with the wind —
  pinned in `speedtree_billboard_bends_with_shared_weather_wind` / `reversing_wind_reverses_mean_lean`. The billboard
  system's scheduler access declares `reads::<SpeedTreeWind>()` (`boot/schedule/late/camera.rs` — the Late-stage registrations moved into `late/` in 22e0f71fc, #6703 (closed); `late.rs` is only the hub, so scope `grep` / `git log` to the directory).
  `SpeedTreeWind` is rebuilt on import, not saved (`save_io/registry_completeness_tests.rs`).
  Do not project TREE.CNAM into it (no field of it is a response or stiffness, #3190).
- `TreeRecord` capture is lossless for what the importer reads (OBND→`bounds`, ICON→`leaf_texture`,
  MODB→`bound_radius`, BNAM→`billboard_size`). SNAM→`seeds` only when MODL is a `.spt` (in
  Skyrim it is the harvest sound), and CNAM→`tree_data` only at exactly 32 bytes (Skyrim's is
  12 floats); `shadow_radius` is a signed integer kept as authored, filler included. Flag
  mis-parses, not SNAM/CNAM going unused on the placeholder route; `tree-record-census.md` must not
  change on its own.
- Cell unload despawns the placeholders; no leaked BLAS entries for the quad.
- **Generated route** (f7e819506, 900b7b313, e2bc837d8; `tree_geometry.rs`): with the setting off
  every placement is the placeholder (TREE-GEN-027). With it on, the seed comes from the placement's
  plugin and local object ID, never the load-order FormID (TREE-GEN-015; no `LoadOrderIdentity`, no
  variant); a Fallback keeps the placeholder and is not regrown (TREE-GEN-010). Each variant
  key is grown once per dispatch: `grow_cell_variants` skips a key in the request's `cached_keys` or in
  the dispatch's `batch_keys` memo (as models are, #3670) and records each key it grows — before
  3d924405a (#7859) every cell of one `stream_initial_radius` batch regrew its variants (7,724 growths
  for 160 variants on Oblivion tamriel); a placement whose payload was dropped still grows its own
  (`grow_waiting`). A panic while a
  worker-pool job grows is staged as that key's failure, never regrown on the main thread (a309daf61,
  #7756); since `cb7775da3` the inline and loose routes grow through `grow_jobs` too, so every route
  has the `catch_unwind` guard (`exal-trees.md` §4.4). A budgeted interior load defers its
  reference pass until the job ends, an unbudgeted one waits. The streaming worker
  must derive the same record, seed and cache key as the cell loader, or the staged variant is
  silently regrown inline (SCOL children are, by design). The cached model is marked classic-dialect
  with no collisions, so no stand-in collider is synthesized (TREE-COL-003), and carries no
  `SpeedTreeWind` or `billboard_mode`. It uploads in the geometry pool's tree tier; one that does not
  fit (`tree_upload_fit`) draws its placeholder under the placeholder key and is counted, never a
  refused scene upload (TREE-GEN-032). One that would pass the resident cap (1 500 000 vertices or
  256 MiB, BLAS charged in advance) does the same, counted apart in `tree_cap_refusals`, and does not
  latch the tier (TREE-GEN-024). Guards: `tree_geometry.rs` tests (`the_setting_is_off_by_default_and_gates_the_whole_route`,
  `a_generated_import_is_two_meshes_with_no_collider_and_no_sway`,
  `the_worker_stages_each_placements_variant_under_the_loaders_key`,
  `a_staged_variant_is_taken_once_and_a_fallback_keeps_the_placeholder`,
  `a_panicking_variant_is_staged_as_failed_and_the_rest_still_grow`,
  `an_interior_loads_job_stages_what_the_worker_would`,
  `only_a_budgeted_load_defers_for_an_unfinished_job`,
  `a_variant_with_no_room_draws_its_placeholder`),
  `trees_never_take_the_room_the_props_bound_holds` and
  `a_tree_upload_past_the_cap_is_refused_without_closing_the_tier` (`crates/renderer/src/mesh.rs`),
  `the_pick_does_not_move_between_builds` (`generate/prepared.rs`).
**Output**: `/tmp/audit/speedtree/dim_3.md`

### Dimension 4: Per-Game Variants & Route Divergence
Paths: `crates/spt/src/version.rs`, `byroredux/src/scene/nif_loader.rs`
First step: `grep -rn 'detect_variant' byroredux/src crates/spt/src`
**Checklist**:
- `detect_variant` recognises any `__IdvSpt_02_`-prefixed file but cannot separate Oblivion (4.x)
  from FO3/FNV (5.x) at the magic level — it defaults to `V5Fnv`. It is a logged sanity check
  today; a consumer that *branches* on it is a real bug (the placeholder path is
  variant-agnostic). Guards: `detect_variant_recognises_idvspt_magic`,
  `detect_variant_unknown_for_non_speedtree_inputs`.
- `MAGIC_HEAD` is the exact 20 bytes (`u32 1000`, `u32 12`, `"__IdvSpt_02_"`); a flip or short input rejects.
- **Route divergence**: the cell route threads TREE metadata; the `--tree` route uses defaults
  (256×512, no ICON override). Both must go through `read_spt` (`parse_spt` plus the shared
  warnings) + `import_spt_scene`; flag drift in that call, and any sizing bug the default route
  would mask for the cell route.
- Oblivion vs FO3/FNV share one walker (same magic, same table); that a tag means the same in
  both is unverified.
**Output**: `/tmp/audit/speedtree/dim_4.md`

### Dimension 5: Tag Dictionary
Paths: `crates/spt/src/tag.rs`, `crates/spt/docs/format-notes.md`
First step: `cargo test -p byroredux-spt tag::`
Lower risk, but a wrong size is the Dim 1 desync trigger — spot-check.
**Guards**: `tag.rs` tests (`each_fixed_size_shape`, `counted_shapes`,
`tags_outside_the_table_are_unknown`).
- `dispatch_tag` is the only shape table: anything absent → `Unknown` → the walker stops and names
  it. A second table anywhere is a finding.
- A size is supported by the whole-corpus walk, not by a name. Name leads live in
  `recon/census.rs` `NAMES` and stay unverified unless a census `Check` tests them; do not treat a
  lead as fact.
- Clean room (TREE-DEC-007): spttools is GPL; its names are leads only and no code is copied.
- Values an earlier analysis took for tags (`104`, `4096`, `5376`, `5644`) and later-version
  bands (23000 and up) must stay `Unknown`.
**Output**: `/tmp/audit/speedtree/dim_5.md`

### Dimension 6: NIFAL Material Translation for Placeholders
Paths: `crates/spt/src/import/mod.rs` (`placeholder_billboard_mesh`), `byroredux/src/material_translate/`
First step: `cargo test -p byroredux-spt placeholder_billboard_sets_foliage_pbr_overrides`
The placeholder flows through the single NIFAL boundary; single-boundary / no-fabrication
findings belong to `/audit-nifal`, not here.
- Both routes (`scene/nif_loader.rs`, `spawn/mesh_instance.rs`) reach `translate_material`; no
  parallel "spt material" path.
- Import-side non-PBR defaults hold: `is_pbr` / `from_bgsm` / `external_material_resolved` all
  `false` (via `Default` — the last is the glass-promotion provenance, #4283), explicit foliage
  overrides `metalness_override: Some(0.0)` / `roughness_override: Some(0.85)` (a `None`
  re-opens the keyword-classifier substring collision — Boxwood→wood, Elderberry→glass);
  `emissive_source: EmissiveSource::None`; two-sided alpha-test cutout (`alpha_test`, threshold
  0.5, func 6 GREATEREQUAL, `has_alpha: false`) survives translation with the silhouette
  preserved. SpeedTree never resolves a BGSM/BGEM.
- Generated meshes (`import/generated.rs`) cross the same boundary: bark opaque, single-sided,
  metalness 0 / roughness 0.95; leaf cards and fronds (`frond_material`) alpha-tested (0.5, func 6),
  two-sided, roughness 0.85.
  Guard: `a_variant_is_an_opaque_bark_mesh_and_alpha_tested_leaf_cards`.
**Output**: `/tmp/audit/speedtree/dim_6.md`

### Dimension 7: Generator
Paths: `crates/spt/src/generate/`, `crates/spt/src/import/generated.rs`
First step: `cargo test -p byroredux-spt generate::`
The premises and the finding bar are the **Generator** item under Settled facts; a wrong-looking shape
is not by itself a finding.
**Guards** (`generate/tests.rs` unless named): `every_parameter_in_the_table_is_read_and_nothing_else`,
`a_variant_over_budget_loses_wood_detail_from_the_thinnest_level_up`,
`passing_a_budget_is_a_fallback_naming_it`, `a_walk_that_stopped_is_a_fallback_naming_the_tag`,
`hostile_values_never_panic_or_emit_a_non_finite_vertex`, `damaged_files_never_panic`,
`the_same_inputs_give_the_same_bytes_on_any_thread`,
`the_same_inputs_give_the_same_bytes_in_another_process`, `the_pick_does_not_move_between_builds`
(`generate/prepared.rs`).
**Checklist**:
- The file is read only through the `Param` table (`params.rs`); a Consumed entry has a census check behind it.
- Counts are checked against `Limits` (`Limits::FULL` carries the TREE PRD §8.1 values) before
  allocation; output is finite or the variant is a named `Fallback`.
- One definition, record inputs and seed give the same bytes on any thread and in any process.
- The generator builds no detail levels and no wind data (see **Not here** above); their absence is not a gap.
**Output**: `/tmp/audit/speedtree/dim_7.md`

## Phase 3: Output

Write findings to `docs/audits/AUDIT_SPEEDTREE_<TODAY>.md` in the base finding format. Suggest
`/audit-publish` (labels speedtree + terrain-exterior; add `game:*` when specific to one
title's `.spt` corpus).
