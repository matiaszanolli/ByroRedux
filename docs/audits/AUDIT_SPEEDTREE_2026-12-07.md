# SpeedTree Subsystem Audit — 2026-12-07

**HEAD**: 325a9f05f · **Baseline**: [AUDIT_SPEEDTREE_2026-11-18.md](AUDIT_SPEEDTREE_2026-11-18.md) (HEAD `f8e0bac1a`) · **Audited**: all six dimensions, plus the generator and comparison-tool "hold it to" rules · **Unchanged since baseline (skimmed)**: none

Since the baseline, TREE Phases 0, 1 and 2 landed: one reader with typed curves and levels, the generator, the comparison tool, and the preview-gated engine route (`render.tree_geometry_preview`, off by default). Every dimension had commits.

Depth `deep`, single pass, rustc 1.100.0, no engine launch. The live `m-trees.sh` gate was not run (`/audit-runtime`).

## Commands and checks

| Lane | Result |
|---|---|
| `cargo test -p byroredux-spt` | 95 unit + 3 synthetic pass |
| `cargo test -p byroredux-spt --features recon --lib` | 147 pass |
| `cargo check -p byroredux-spt --features recon --examples` | clean |
| Corpus `parse_real_spt -- --ignored`, strict data | 3/3: FNV 10, FO3 10, Oblivion 113 + Shivering Isles 26, 0 failures |
| `byroredux` bin: `tree_geometry`, `spt`, `billboard`, `speedtree`, `placeholder` | 14 / 12 / 21 / 7 / 14 pass |
| Vanilla gates (`vanilla_tree_*`, `vanilla_spt_*`), strict data | 3/3 |
| `byroredux-renderer` `tree` tests, `props_bound` | 3 and 1 pass |
| Regenerated `tag-census`, `coverage`, `comparison`, `readings`, `billboard-census`, `species-split`, `foliage-census` | identical to the checked-in files |
| Regenerated `tree-record-census` | **differs** (SPT-2026-12-07-D3-02) |
| Probe: 909 single-word extreme values and 150,000 random mutations of the synthetic definition through reader, placeholder import and generator | 0 panics, 0 non-finite vertices; one non-finite bound (SPT-2026-12-07-GEN-01) |

## Summary

| Severity | Count |
|---|---:|
| CRITICAL | 0 |
| HIGH | 0 |
| MEDIUM | 1 |
| LOW | 4 |

Verified with no finding:
- **Walker, tag table**: `read_item` advances by the shape `dispatch_tag` gives; only a missing magic is an error; there is one table.
- **Placeholder**: texture and size precedence, the non-finite clamp, winding and the Z-up bounds swap hold.
- **Route**: with the setting off no generator code runs; the loader and the streaming worker build the same cache key and seed; a generated model has no collider, sway or billboard mode and uploads in the tree tier.
- **Variants**: `detect_variant` is consumed only by a debug log; both load routes use `read_spt`.
- **Materials**: placeholder, bark and leaf meshes cross `translate_material` with the stated overrides.
- **Comparison tool**: its limits equal PRD §8.1 and it grows only tuning-set models.

---

## Findings

### SPT-2026-12-07-D3-01: The stream coordinator grows the same tree variant again for every cell of a dispatch
- **Severity**: MEDIUM
- **Dimension**: TREE→Billboard Wiring (generated route)
- **Location**: `byroredux/src/cell_loader/references/tree_geometry.rs:272-288` (`grow_cell_variants`), `byroredux/src/streaming/pre_parse.rs:915-925`
- **Status**: NEW
- **Description**: `grow_cell_variants` skips a variant only if its key is in the request's `cached_keys` snapshot. That snapshot is frozen when the request is queued, and `stream_initial_radius` queues the whole radius with one snapshot. Models avoid repeating work across a dispatch through the `batch_keys` memo (#3670); tree variants are never checked against it or added to it. So each cell reads, parses and grows every record and seed it places, even when an earlier cell of the same batch already did.
- **Evidence**:
  ```rust
  let jobs = variant_jobs(preview, index, references, archives, &|key| {
      cached_keys.contains(key)   // no batch_keys
  });
  ```
  Measured with the real parser, `placement_seed` and `grow_variant` on Oblivion `tamriel`, centre −8,6, radius 12 (the TREE-GEN-032 fixture, default radius):

  | | Once per variant | As dispatched |
  |---|---:|---:|
  | Variants grown | 160 | 7,724 |
  | Parse and growth CPU time | 78 ms | 4,070 ms |
  | Mesh bytes (32 B per vertex, 4 B per index) | 47 MiB | 2,566 MiB |

  The coordinator waits for each cell's `tree_growth` job, one job per cell and serial inside it, before it sends the payload. The main thread caches the first copy and drops each later one when the next payload replaces `GrownTreeVariants`.
- **Impact**: Preview on only. About 4 s of serial generation is added to an initial exterior load, against a PRD §8.1 limit of 500 ms (TREE-GEN-026; the CPU figure is not a live load-time measurement). The payload channel is unbounded (`streaming/mod.rs`), so duplicate geometry queues in host memory whenever the coordinator outruns the budgeted apply. 2,566 MiB is the ceiling if nothing is applied first; the live peak was not measured.
- **Related**: #3670, #862, #7448, #7450 (Phase 4, forests)
- **Suggested Fix**: Give `variant_jobs` the batch memo: skip a key the memo holds and record each key it grows. A cache miss caused by a dropped payload already has a fallback (`grow_waiting`).

### SPT-2026-12-07-GEN-01: A huge but finite tree size passes the generator and yields an infinite bound radius
- **Severity**: LOW
- **Dimension**: TREE→Billboard Wiring (generated route; the generator has no dimension of its own, #7799)
- **Location**: `crates/spt/src/generate/skeleton.rs:255` (the only check on size), `crates/spt/src/import/generated.rs:231` (`local_bound_radius`)
- **Status**: NEW
- **Description**: The size (tag 2006) only has to be finite and positive. `Limits` bounds counts, not extent. With coordinates past about 1.8e19 every vertex is still finite, but squaring the half extents overflows `f32`, so `local_bound_radius` is infinite. The placeholder clamps its quad to 16–8192 units for this class of input (#3529); the generated route has no equivalent.
- **Evidence**: Synthetic definition with tag 2006 patched, through `import_variant`: size 1e12 builds with a finite bound; 1e19, 1e22 and 1e30 build with finite vertices and a non-finite bound; 3e38 ends as a Fallback.
- **Impact**: Corrupt or hostile mod definitions only, with the preview on. The infinite radius reaches the mesh's `LocalBound` and the bounds folded from it, and a tree of astronomical size is uploaded and put in a BLAS. No vanilla file is affected.
- **Related**: #3529, TREE-GEN-012
- **Suggested Fix**: End a variant whose extent or bound radius is not finite, or is past a stated size limit, as a Fallback that names it.

### SPT-2026-12-07-D3-02: Published SpeedTree figures and status lines lag the code
- **Severity**: LOW
- **Dimension**: TREE→Billboard Wiring
- **Location**: `crates/spt/docs/tree-record-census.md:31-41`, `ROADMAP.md:229-237` (§SpeedTree trees), `docs/engine/index.md:47`
- **Status**: NEW
- **Description**:
  - `tree-record-census.md` was generated before `ff7af190c` (#7452) recovered Oblivion cells without XCLC. It reports 90 tree references the cell walker drops; regeneration reports 0, direct references 141,612 (not 141,522), and a different densest 3×3 block.
  - ROADMAP §SpeedTree trees (dated 2026-11-29) says "nothing in the engine calls" the generator, which has had an engine route since `f7e819506`. Its generation coverage (Oblivion 60 of 77 · 48 of 62; FO3 3 of 6; NV 2 of 3) is behind `coverage.md` (76 of 77 · 58 of 62; 6 of 6; 3 of 3), and its "2 of 6 pass the per-tree checks" is 4 of 6 in `comparison.md`.
  - `index.md` still says of `exal-trees.md`: "no generator code yet".
- **Evidence**: Regenerate-and-diff above; the checked-in `coverage.md` and `comparison.md` regenerate identically, so they are the current figures.
- **Impact**: The roadmap, which the PRD publishes its measures through, understates the state, and the record census overstates a parser gap that is fixed.
- **Related**: #7452, #7448
- **Suggested Fix**: Regenerate the record census with `dump_tree_stats`, copy the current totals into ROADMAP and update the index row.

### SPT-2026-12-07-D3-03: Source comments predate the generator and the single reader
- **Severity**: LOW
- **Dimension**: TREE→Billboard Wiring / Per-Game Variants
- **Location**: see below
- **Status**: NEW
- **Description**:
  - `crates/plugin/src/esm/records/tree.rs:175-176`: `tree_data` "No importer reads it yet". The generated route reads it (`leaf_shape`).
  - `byroredux/src/cell_loader/references/import.rs:461` on: says real branch and leaf meshes would come from a future direction. `import_generated` builds them now.
  - `byroredux/src/cell_loader/references/tree_geometry.rs:434`: "`Ok(None)` is a definition that does not parse". `parse_and_import_spt` always returns `Some` (#3078); a bad definition draws the placeholder.
  - `crates/spt/src/version.rs:6` and `:27`: Oblivion "likely needs its own parser" with a "distinct header layout". One walker and one magic read all 159 files.
  - `crates/spt/src/import/mod.rs:114`: sends the open size-source question to #3740, which is closed; #7459 tracks it.
- **Evidence**: The lines named, against `leaf_shape`, `spt_cached_import` and the corpus gate.
- **Impact**: A reader could re-add a negative-cache path or a per-game parser that the code has ruled out.
- **Suggested Fix**: Correct the five comments.

### SPT-2026-12-07-D3-04: The audit-speedtree skill has a first step that runs no tests and a stale panic-guard statement
- **Severity**: LOW
- **Dimension**: TREE→Billboard Wiring (audit infrastructure)
- **Location**: `.claude/commands/audit-speedtree/SKILL.md:237` and `:294`
- **Status**: NEW
- **Description**: Dim 3's first step is `cargo test -p byroredux vanilla_tree -- --ignored`. The two gates are not `#[ignore]`, so it runs 0 tests and reports success. Line 294 says "the inline and loose routes have no such guard"; since `cb7775da3` `grow_waiting` goes through `grow_jobs`, so every route has the `catch_unwind` guard (`exal-trees.md` §4.4 says so).
- **Evidence**: With `--ignored`: `0 passed; 4873 filtered out`. Without it: 3 passed.
- **Impact**: An audit following the skill can report the corpus resolvers green without running them.
- **Related**: #7799
- **Suggested Fix**: Drop `-- --ignored` and update the guard sentence.

---

## Dedup and baseline carry-over

The 2026-11-18 report had no findings. Closed since then and checked in place: #7756 (panic staged as failure), #7757, #7617 (loose `trees\*.spt` overrides), #6518. #7799 (no audit dimension covers the generator) is open and not re-filed. The size-source question stays with #7459 and the curve readings with #7460.

Carried, not a finding: the per-frame cost of bending every placeholder's `SpeedTreeWind` is still unmeasured (`/audit-performance`).

Next step: `/audit-publish docs/audits/AUDIT_SPEEDTREE_2026-12-07.md` (labels `speedtree` + `terrain-exterior`).
