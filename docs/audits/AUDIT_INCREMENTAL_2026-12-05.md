# Incremental audit — working tree, 2026-12-05

**HEAD**: 789f9465b · **Baseline**: AUDIT_INCREMENTAL_2026-11-28 · **Scope**: `git diff HEAD` as of 16:40 (9 files) · **Audited**: speedtree D2/D3, exterior D6, performance D7, ecs D7, per-game (Oblivion / FO3 / FNV), tech-debt (doc rot)

## 1. Change summary

Two uncommitted pieces of work.

- **Interior trees grow off the main thread** (TREE-GEN-014): `InteriorCellApplyJob`
  now reads the cell's `.spt` definitions in `begin`, grows them on an `spt-grow`
  thread, and stages them before the reference pass. `grow_cell_variants` is split
  into `variant_jobs` + `grow_jobs`; `byroredux_spt::grow_prepared` is new.
  `docs/engine/exal-trees.md` records this and the TREE-GEN-025 soak.
- **Texture streaming wording** (`docs/engine/texture-streaming.md`,
  `docs/prd/texture-streaming.md`, revisions 21 and 22). The auditor wrote these,
  so their check below is a self-review.

**Not audited**: `crates/plugin/src/esm/cell/{cell_data,index}.rs` and
`cell/tests/merge.rs` were first modified at 16:41, after the scope was taken, and
were still being edited by another session. Commits since the last report are also
outside a working-tree audit.

## 2. Routing map

| File | Route risk | Dimensions run |
|---|---|---|
| `byroredux/src/cell_loader/load.rs` | HIGH | ecs D7, performance D7, per-game |
| `byroredux/src/cell_loader/references/tree_geometry.rs` | MEDIUM | speedtree D3, exterior D6, performance D7, per-game |
| `byroredux/src/cell_loader/references/mod.rs` | MEDIUM | re-export only |
| `crates/spt/src/{lib.rs,import/mod.rs,import/generated.rs}` | MEDIUM | speedtree D2/D3 |
| `docs/engine/exal-trees.md`, `docs/engine/texture-streaming.md`, `docs/prd/texture-streaming.md` | LOW | tech-debt (doc rot) |

No unrouted paths. No `unsafe`, GPU struct, Vulkan, serialized type or scheduler
registration changed.

## 3. Findings

No correctness defect was found on the success path. One finding is about the
failure path, two are comment drift.

### INC-01: A growth-thread panic is "recovered" by rerunning the same growth on the main thread
- **Severity**: MEDIUM (route floor; the auditor would otherwise rate it LOW)
- **Dimension**: speedtree D3
- **Location**: `byroredux/src/cell_loader/references/tree_geometry.rs`, `GrowingTrees::stage` and `grow_jobs`
- **Changed in**: that file (working tree)
- **Status**: NEW
- **Description**: When the thread panics, `stage` stages nothing and logs
  "growing inline". Each placement then misses `take_staged` and
  `import_spt_placement` grows the same definition and seed on the main thread,
  with no `catch_unwind`. Growth is deterministic (TREE-GEN-015), so a panic
  would repeat there. One panicking variant also discards every other variant
  grown in the batch.
- **Evidence**: `Err(_) => log::warn!("SPT: the growth thread panicked, growing inline")`;
  release builds use `panic = "unwind"` (`Cargo.toml`), so the join does return `Err`.
- **Impact**: Only if the generator panics. TREE-GEN-012 forbids that and no such
  input is known. HEAD also grew inline, so a panicking definition crashed before
  this change too; this is not a regression. The fallback just cannot do what its
  message says.
- **Suggested Fix**: `catch_unwind` around each job in `grow_jobs` and stage that
  key as `Err`, which keeps the placeholder (TREE-GEN-010). That also stops the
  exterior worker losing a whole cell payload to one variant.

### INC-02: Two comments still say only a streaming worker stages variants
- **Severity**: LOW (below the route's MEDIUM floor on purpose: comment text only)
- **Dimension**: tech-debt (doc rot)
- **Location**: `byroredux/src/cell_loader/references/tree_geometry.rs` (doc of `import_spt_placement`); `byroredux/src/save_io/registry_completeness_tests.rs` (`GrownTreeVariants` row)
- **Changed in**: working tree (the first file is in the diff; the second was made stale by it)
- **Status**: NEW
- **Description**: The diff corrected the `GrownTreeVariants` doc to "a worker"
  but left these two saying "a streaming worker". Interior loads now stage too.
- **Evidence**: "else one grown here … variant a streaming worker staged"; "the .spt variants a streaming worker grew".
- **Impact**: Misleads the next reader about who fills the resource.
- **Suggested Fix**: Say "a worker thread" in both.

### INC-03: Counter doc comments are broader than the texture-streaming docs now state
- **Severity**: LOW
- **Dimension**: tech-debt (doc rot)
- **Location**: `crates/renderer/src/texture_registry/mod.rs` (`StreamCounters::dx10_records_resolved`); `crates/core/src/ecs/resources/mod.rs` (`TextureResidencyTelemetry::dx10_records_resolved`)
- **Changed in**: the docs half is in the working tree; the comments are from 4e39043bc
- **Status**: NEW
- **Description**: PRD revision 22 and design §9 say "resolved" counts first
  uploads queued by the texture resolve path, and that the sun sprite and
  loading-screen art are not counted. Both comments still say every first upload
  read from a DX10 record.
- **Evidence**: only `asset_provider/texture.rs` calls `mark_queued_dx10_record`;
  `loading_screen.rs` and `scene/world_setup.rs` upload through `load_dds*`.
- **Impact**: A reader of the code gets a different denominator from a reader of
  the docs. The fallback count is unaffected.
- **Suggested Fix**: Name the resolve path in both comments.

## 4. Checked and cleared

- **Same keys as before**: `variant_jobs` keeps the old record, seed and cache-key
  derivation and dedup; a `Prepared::new` error still stages as `Err`, as
  `grow_variant` did. The exterior worker's output is unchanged.
- **Unbudgeted loads never defer**: `load_cell_with_masters` and the replay path in
  `app_step.rs` pass `FrameTimeBudget::unlimited()`, so `stage` joins in the call.
- **Cell-root stamping** (ecs D7): `GrowingTrees::start` spawns no entities, and the
  deferral returns before `first_entity` is read.
- **Cancel**: dropping the job detaches the thread; nothing it produces reaches the
  world. Entries staged by an earlier slice stay until the next payload, as before.
- **Locks**: the `NifImportRegistry` read guard held in `start` covers only archive
  calls, which take no ECS lock.
- **Per-game**: no per-game branch added.
- **Front-loaded main-thread work**: definition reads and texture resolution moved
  into the unbudgeted `begin`. Not measured; not filed (the live cells recorded in
  `exal-trees.md` have 1 to 7 variants).
- **Docs**: the cited test `a_tree_upload_past_the_cap_is_refused_without_closing_the_tier`
  exists. The strict PRD gate passed on `texture-streaming.md`. The live-cell and
  soak figures in `exal-trees.md` were **not** re-measured.

## 5. Missing tests

- Nothing pins the wiring in `InteriorCellApplyJob::advance`: that it defers, and
  that `stage` runs before `load_references_budgeted`. Moving `stage` after the
  reference pass would silently regrow every variant inline while the "grown off
  the main thread" log line still printed.
- No test cancels a job whose growth thread is still running.
- No test covers `stage` receiving a panicked thread.

## 6. Test runs

Working tree, pinned 1.100.0 toolchain: `byroredux-spt` 95 passed (3 ignored),
`byroredux` 4599 passed, 0 failed (205 ignored) across its test targets, clippy
`--all-targets` on both with no warnings. These ran after the unaudited plugin
edits had begun, so they include them as they stood.
