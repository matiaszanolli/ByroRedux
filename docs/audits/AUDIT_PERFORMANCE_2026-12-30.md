**HEAD**: 286d4574f · **Baseline**: [AUDIT_PERFORMANCE_2026-12-09.md](AUDIT_PERFORMANCE_2026-12-09.md) (724642b5e) · **Audited**: Dims 1–8 · **Unchanged since baseline (skimmed)**: none by path, D6 skin logic unchanged

# Performance audit — 2026-12-30

## Executive Summary

**Four findings.** One MEDIUM and three LOW, including one gap in a guard’s coverage. No CRITICAL or HIGH findings.

| Severity | New issues | Eroded guard coverage |
|---|---:|---:|
| MEDIUM | 1 | 0 |
| LOW | 2 | 1 |

- **D7-01** has the largest measured cost. Looking up 1,459 trees in one Fallout 3 block took **7.152 ms after releasing placements, up from 0.093 ms** while held. A small streaming radius exposes this path. The default radius keeps that ring empty.
- **D1-01 and D1-02** concern per-actor hashing and reservation copies. **D2-01** concerns a missing hair pipeline distinction in the state-first draw key. Their cost in a rendered scene remains unmeasured.
- **No comparable desktop regression measurement.** Cornell matched the recorded pose and draw counts. At tier 1 the wall median was 38.85 ms versus 11.38 ms in ROADMAP (+27.47 ms). Xvfb submit/present time exceeded the entire historical desktop frame. The harness has also diverged.

I used the December 9 date logs and the exact 405-commit range from the prior report, including its same-day tail. The prior report also inspected `b83efe25f` separately. I checked the shared 208 open issues, older reports, closed issue searches and the suite ID ledger. Tests ran in the shared target with at most two build jobs. All selected test runs passed, including seven sequential NIF allocation checks. Ignored experiments are excluded. The scratch directory is `/tmp/audit/performance/`.

## Hot Path Analysis

The release build used Rust 1.100.0 and the shared repository target. I ran the RTX 4070 Ti under Xvfb with the suite GPU lock, fresh settings per process, TAA at 1280×720, explicit ray tiers, no screenshots, no fixed-simulation override and LOD telemetry off. The audio device was unavailable. Other suite CPU work continued. The harness reports a dirty checkout because other reports were present. The audited source files were clean.

**Observed versus ROADMAP.** The [live matrix](../../ROADMAP.md) is 1,068 commits behind this checkout. `scripts/check-bench-harness-provenance.sh 6805b264b` returned **“DIVERGED — 2 commit(s) to the harness pair since this record.”** The dispositions cover A20 scene additions (`a92cdcc74`) and the vanilla FNV data view (`6d740fb9c`). Neither changes matrix arithmetic. The latter can change content. No further unaccounted harness edit surfaced.

- The [December record](BENCH_stepped-camera_6805b264b.tsv), its [same-machine control](CONTROL_stepped-camera_d9a201c71_under-e7d7af3c9.tsv) and both current Cornell orbit sets end at `3.135,2.750,9.447`, forward `-0.341593,-0.049938,-0.938520`. All have 32 draws, 11 batches and 2 calls. The record and both fresh sets have 39 entities. The old control has 37. The record and control reported tier 1 on all three TAA runs. The fresh stepped runs agree on state hash `0304ee7da8501af3`.
- At tier 1 the raw wall medians differ by **+27.47 ms** (38.85 ms here versus the recorded 11.38 ms). The current submit/present bucket alone is 37.61 ms. Desktop presentation, harness provenance and machine load differ. This is an observation across environments with **no attributable regression delta**. Both builds would have to run under the same harness and display conditions. No Oblivion timing-mode comparison or unclassified main-pass A/B is used.
- The [ROADMAP](../../ROADMAP.md) still tracks R6a-regress-24 (four scenes slower than the outgoing control), R6a-regress-22’s old-pose fence residual (#5365), and R6a-stale-25. This audit does not resolve them. The independent system-live variability run came first (Cornell, free camera, tier 2, 3 × 180 frames, wall median 47.22 ms, MAD 0.39 ms, peak-to-peak 2.6%). That noise estimate applies only to system-live.

### Timings in milliseconds per frame

Cornell columns give the median of three process summaries each, 300 frames per run in `renderer-stepped` orbit. Wall ranges were 38.50–39.21 and 44.86–45.00 ms respectively. Prospector is one independent 120-frame `renderer-static` sample with the vanilla FNV master and explicit vanilla archive paths. Its debug queries were issued after the summary. An earlier profile invocation spawned only 8 entities and was excluded. Values come from the engine’s `bench:` summaries, cross-checked against the periodic CPU and GPU lines. Parent rows include their children. A dash means inactive. Columns describe separate workloads.

| Timer | Cornell tier 1 | Cornell tier 2 | Prospector tier 2 |
|---|---:|---:|---:|
| Wall | 38.85 | 44.92 | 75.01 |
| CPU systems | 0.51 | 0.51 | 2.06 |
| CPU build render data | 0.11 | 0.14 | 0.32 |
| CPU fence wait | 0.00 | 0.00 | 0.00 |
| CPU TLAS | 0.05 | 0.05 | 0.11 |
| CPU SSBO build | 0.01 | 0.01 | 0.14 |
| CPU parameter upload | 0.08 | 0.08 | 0.15 |
| CPU command recording | 0.10 | 0.10 | 0.13 |
| CPU fog cluster | 0.01 | 0.01 | 0.00 |
| CPU pipeline compile | 0.00 | 0.00 | 1.15 |
| CPU submit/present | 37.61 | 43.67 | 72.18 |
| GPU skin dispatch / BLAS refit | — | — | 0.001 / 0.001 |
| GPU TLAS | 0.017 | 0.016 | 0.024 |
| GPU cluster cull | 0.248 | 0.194 | 0.183 |
| GPU sky cube | 0.385 | 0.379 | 0.386 |
| ↳ Cloud shadow | 0.061 | 0.061 | 0.062 |
| GPU main geometry | 13.554 | 18.646 | 47.791 |
| GPU SVGF | 1.365 | 1.860 | 2.304 |
| ↳ Shadow filter | 0.752 | 1.247 | 1.559 |
| GPU caustic splat | 0.015 | 0.015 | 0.027 |
| GPU volumetrics | 0.163 | 0.163 | 0.422 |
| ↳ Inject / integrate | 0.139 / 0.022 | 0.139 / 0.022 | 0.396 / 0.022 |
| GPU SSAO / composite | 0.069 / 0.053 | 0.069 / 0.054 | 0.078 / 0.069 |
| GPU bloom / exposure | 0.039 / 0.017 | 0.039 / 0.017 | 0.039 / 0.018 |
| GPU TAA / upscale / present | 0.047 / 0.013 / 0.014 | 0.048 / 0.013 / 0.015 | 0.062 / 0.012 / 0.015 |

Palette dispatch, depth history, terrain patches and their BLAS, ground-cover scatter and models, local simulation, far sun and both radiance-cache passes were inactive in all summaries. The five nested geometry splits and the development ground-cover bench are outside the 30 summary keys. The time for a GPU pass cannot be added to a CPU bucket that waited on it.

**Held Prospector snapshots.** The bench summary and debug session both reported 4,261 entities and 813 draws, of which 288 were raster commands, with 197 batches and 37 calls. `ctx.scratch` showed 153 unique materials from 813 intern calls (5.3× reuse), 813/814 instance slots in use, 813/1,024 draw-command slots and 197/256 batch slots. `rt.integrity` passed with 803/803 TLAS instances, 25/25 lights and 19/19 moved surfaces, no missing rigid, skinned or SSBO entries and no BLAS, scratch or texture destruction backlog. `gi.cache` reported tier 2, stride 4 and zero occupancy. These sampled states do not establish eviction behavior under pressure.

## Findings

**New issues**

### PERF-2026-12-30-D7-01: Fallout 3 reopens the master for every released distant-tree reference

- **Severity**: MEDIUM
- **Dimension**: Streaming & Cells
- **Location**: `byroredux/src/cell_loader/tree_lod_legacy.rs:283-291,651-656,735-750`, `crates/plugin/src/esm/cell/index.rs:1297-1315`, `crates/plugin/src/esm/cell/placed_source.rs:106-107,125-133`
- **Status**: NEW
- **Description**: The legacy tree builder needs just the base FormID of each surviving tree. Since unloaded cells started releasing placements, the reverse-index hit can open the plugin, read the record size and body, decode the placement and close the file. This repeats for each tree on the frame thread. The ordinary streamed-cell path instead reads placements on the worker and shares a reader per plugin within the cell.
- **Evidence**: `app_step.rs:256-289` → `streaming_helpers.rs:282` → `stream_legacy_tree_lod_blocks` → `spawn_legacy_tree_unit` → `dtl_placement_groups` → `locate_refr` → `PluginDecoder::decode`. A scratch probe compiled with Rust 1.100.0 at optimization level 3 against the repository’s release libraries passed the same vanilla Fallout 3 IDs through the repository locator before and after `release_unloaded_references()`. The largest of 75 vanilla blocks was selected by tree count. All 1,459 placements in `wasteland.level8.x-8.y24.dtl` went from borrowed to file-decoded. No misses, identical base-ID checksum. Seven warm timings per state after one warm-up gave medians **0.093 → 7.152 ms** for that block (released range 7.017–7.555 ms). Both states used the same build. See `fo3-probe.rs` and `fo3-times.log` in the retained scratch.
- **Impact**: The budget checks admission between blocks. One large block can add milliseconds of synchronous work before mesh loading. This applies when a block enters or its full-detail exclusion mask changes. The ring is empty at unload radius ≥10 (`tree_lod_legacy.rs:403-412`, `streaming_helpers.rs:218`, `streaming/mod.rs:638`), including the default radius 12. For example, at `--radius 3` the unload radius is 4. From grid (−4, 18), the nearest cell in the block is 6 cells away, within reach but outside a centered resident set. This is a geometric example. I did not drive that crossing. High confidence in the measured lookup cost, moderate in the size of any player-visible stall. The probe timed lookups only, with a warm file cache, no holes, no renderer and no DLC.
- **Related**: #8035 and #7722 changed reference residency. #6638 uses placed references to identify tree species. #8112 concerns file replacement, independent of this cost.
- **Suggested Fix**: Resolve the tree reference-to-base pairs in a batch during load or on a worker and reuse them while rebuilding the ring. Retain only the needed IDs, preserve override resolution and missing-reference behavior, and test that a second mask for the same block does no additional record reads.

### PERF-2026-12-30-D1-01: Travel hashes each pending actor twice for waypoint recovery

- **Severity**: LOW
- **Dimension**: CPU Hot Paths
- **Location**: `byroredux/src/systems/travel.rs:73,316,388,551-562,592-611,692-695`
- **Status**: NEW
- **Description**: The new recovery table uses the standard library’s default hash builder in an entity loop. The map keeps its capacity across ticks.
- **Evidence**: With locomotion enabled (the default), `byroredux/src/boot/schedule/pre_physics.rs:152-156` registers Travel. For every actor reaching the resolved movement branch, `entry(entity).or_default()` prepares the recovery state and the pending drain calls `get_mut(&p.entity)` again, even with no intermediate waypoints. Membership pruning and arrival removal still work.
- **Impact**: Two hash lookups per pending actor per simulation tick, plus removal on arrival. Actors already marked `Traveled` skip this work. High confidence in the count. No quantitative guard exists for this site and the frame-time effect is unknown.
- **Related**: `322ad7d14` (#7818), project hash convention #2923. This new field falls outside the skinning type guards.
- **Suggested Fix**: Use `FxHashMap<EntityId, WaypointRecovery>` for the recovery table and pin the type. Keep the pending drain and membership pruning.

### PERF-2026-12-30-D1-02: A seat search copies the whole reservation map for each candidate actor

- **Severity**: LOW
- **Dimension**: CPU Hot Paths
- **Location**: `byroredux/src/systems/eat_sleep.rs:101-134,402-429,585-608,639-641`, `byroredux/src/systems/travel.rs:762-764,780-816`
- **Status**: NEW
- **Description**: The lock-order fix in `43035208a` changed a borrowed map to `map(|r| r.0.clone())` inside `seat_at_marker`. The shared marker scratch does not reuse that copy.
- **Evidence**: With a clip, candidates and an actor transform, the helper clones every reservation before picking one seat. This includes Travel targeting a specific chair, where `access` is absent. If the chair stays reserved, the unseated traveler can return each tick. Eat/Sleep backs off after `Retry` and successful seats skip the next search.
- **Impact**: Each eligible attempt makes a copy with work proportional to the allocated table capacity when populated. With active reservations each copy needs fresh storage. High confidence in the copy, unknown prevalence and duration. No quantitative guard exists for this site.
- **Related**: #7700 covers the Sandbox search. Its separate pass already uses `clone_from` once at `byroredux/src/systems/sandbox.rs:437-440`. The earlier AI retry observation predates this copy.
- **Suggested Fix**: Take a lazy, reusable snapshot once per seating pass, reflecting each successful reservation in both maps. Keep resource guards out of owner lookups and test two actors competing for one marker.

**Eroded guard coverage**

### PERF-2026-12-30-D2-01: The state-first draw key cannot distinguish a hair fringe pipeline from a surface

- **Severity**: LOW
- **Dimension**: Draw & Instancing
- **Location**: `byroredux/src/render/mod.rs:569-581,898-911`, `byroredux/src/render/hair_edges.rs:54-74`, `crates/renderer/src/vulkan/context/build_and_upload_instances.rs:1125-1139,1169-1175`
- **Status**: NEW
- **Description**: The new `BlendGBuffer::HairFringe` pipeline adds a third choice to a sort slot that still distinguishes only refractive glass from everything else.
- **Evidence**: `static_meshes.rs:796-799,1128,1533` carries the authored `no_sorter` marker into the split. The fringe inherits it and uses blend 6/7. For otherwise equal non-glass states, a fringe, surface and fringe with mesh handles 1, 2 and 3 all have the value 7 in slot 7. The next differing field is mesh. Pipeline selection instead yields three runs across two variants. The glass-only case at `byroredux/src/render/draw_sort_key_tests.rs:166-200` still passes.
- **Impact**: High confidence in this conditional key collision. `group_state` still compares full keys so incompatible draws stay separate. No quantitative guard exists for this site. I did not measure an increase in binds or batches. The frequency of matching authored opt-outs is unknown. Ordinary depth-sorted transparency is outside this finding.
- **Related**: #4192 established the sort invariant for glass. `b0fa22961` (#7776) extended the pipeline without extending that guard. Distinct from the renderer audit’s fading case.
- **Suggested Fix**: Share the three-way G-buffer choice between pipeline selection and the state-first slot. Add a mixed fringe/surface test with `no_sorter` set, leaving depth-primary order intact.

## Scope and guard evidence

The two counts per dimension are commits in the prescribed first-step log from December 9 midnight and commits in the expanded paths strictly after `724642b5e`. The path sets overlap and the date log also includes work before the baseline that day. The last column counts successful test executions, including overlapping filters across runs.

| Dimension | First / expanded | Checks and boundaries | Passed |
|---|---:|---|---:|
| 1. CPU hot paths | 115 / 91 | Animation scratch reuse, unchanged camera skip, dirty transform propagation including the new second pass, seat retry, trap ownership, FormID, idle clips, wanted mip and hash guards. Gait lacks a runtime producer (#8088). No new VM cost attributed to #5764. | 93 |
| 2. Draw and instancing | 10 / 11 | `draw_sort_key` 27 passed, two manual experiments ignored. Group equality, glass split, hair edge and sorting checks passed. The five static TSVs have 20–2,104 raster commands, all below the 3,000 parallel threshold, and no batch count above its raster count. | 59 |
| 3. GPU memory pressure | 6 / 20 | Acceleration admission, budgeted recovery, tier reserves, generation-stamped texture promotion, hysteresis, archive memoization, deferred NIF eviction, weak shapes and sparse pages. `mesh/geometry_ssbo.rs:165-237,1338-1394` pairs buffer creation and packs device copies into bounded steps. Fallback readback reuses one buffer per invocation. No forced readback or saturation test. | 261 |
| 4. SSBO sizing and upload | 20 / 25 | `scene_buffer/upload.rs:370,1168,1323-1336,1391` hashes live slices including the light remap. Material hashing still writes the bytes once, the SVGF fold walks interned rows, and PBR resolution remains at import. Hair uses a flag in the existing word. Growth, layout, dirty region and warning latches passed. [Memory Budget](../engine/memory-budget.md#scene-buffers-per-frame-ssbos--ubos) gives ≈155 MB initially and ≈243 MB at the instance ceiling. | 277 |
| 5. GPU pipeline | 40 / 48 | Guarded terrain order, helper lanes, early-depth eligibility, shadow tier gate, fog memo, aperture selection, fire variants and cache dispatch. Soft depth copy remains gated at `context/draw.rs:317`. Blend pipeline persistence remains at `context/build_and_upload_instances.rs:1401`. No additional named pass found. | 237 |
| 6. Skinning and BLAS | 1 / 3 | A comment change and a separate radiance-cache method share the files. Dirty palette planning, slot reuse, refit gate, staggered rebuild limit, rollback and Fx guards hold. Descriptor keys still gate writes at `skin_compute.rs:791,1264`. | 125 |
| 7. Streaming and parsing | 107 / 94 | Worker scheduling, precombine fallback, tree staging, LOD exclusion, shared parse, ordered fold, provenance, frame budgets and unload tests. `streaming/pre_parse.rs:703,947` supplies placements to `streaming_helpers.rs:1345,1490`. The streamed apply fallback is lazy. Pack-in interior templates stay resident. `dhat-heap` passed all seven bounds. | 254 + 7 heap |
| 8. Telemetry and origin | 1 / 18 | 72 queries, 36 brackets, 30 bench keys. Timer order, overlay, wire parity, nested CPU spans and scratch coverage passed. `build_and_upload_instances.rs:437,447` rebases both models in one loop, with history correction at `assemble_camera_and_lights.rs:465`. Three previous-origin tests passed. | 87 |

**Skin and memory detail.** The later held Prospector frame reported full coverage, 18 visible skinned entities, 7 skipped and 11 successful refits out of 11. Dispatch processed 9,107 vertices and refit covered 14,867 triangles. GPU dispatch, palette and refit took 0.007, 0.008 and 0.138 ms on that snapshot. The earlier static summary ended at 216/2,592 live bone positions, zero spills and zero bytes copied. The ownership cadence excludes the collider census (`app_events/telemetry.rs:270-283`). The report takes one collision census and one `OtherParts` sample (`memory_report/mod.rs:302-320`). Prospector printed `handle_slot_tables_mib=?` before measurement.

**Deduplication and limits.** Default frames skipped the cache update and resolve passes. `triangle.frag:5052-5084` still traces first, looks up a surface if available and counts a hit or miss even without LOD telemetry. The prior report and #7849 cover that cost. No new claim about the GI gate, adaptive tier or GPU timing modes. The renderer audit owns the early hair telemetry flag, fading behavior and embedded cloud shader drift, NIF owns the payload guard gap, and safety owns the readback test’s blind spot. No full five-scene matrix, FSR run, extended soak, exterior traversal, crowd stress, shader rebuild, RenderDoc capture or multi-plugin real-order timing was performed. The renderer measurements used the embedded shader artifacts. The Prospector fold reported 0.08 s for one plugin, including 0.01 s for provenance and merge.

## Prioritized Fix Order

1. **D1-01 and D2-01.** Pin the waypoint table to the project’s fast hasher. Add a mixed fringe/surface test and share the G-buffer selector with the state-first key. Keep the glass and depth-order tests.
2. **D1-02.** Reuse one reservation snapshot per pass and update it on successful claims. Verify that two actors cannot take the same seat and that ownership checks keep the existing lock order.
3. **D7-01.** Batch reference resolution for the largest measured cost. Count record reads for a new block and a changed exclusion mask, then time live crossings at `--radius 3`. Track retained ID storage against the existing [memory budget](../engine/memory-budget.md).

## Stale skill premises

- **D1.** A visible game menu also triggers the UI snapshot (`byroredux/src/app_frame.rs:263-275`).
- **D5.** The inventory labels its rows as command-buffer order. In `crates/renderer/src/vulkan/context/draw.rs:194-266`, terrain uploads and patches precede the TLAS build. Instance upload follows, then ground-cover models, radiance cache and geometry. In `crates/renderer/src/vulkan/context/post_passes.rs:457-470`, exposure follows bloom and precedes TAA. The timer count still matches.
- **D6.** The skip predicate lives in `record_skinned_refits` at `crates/renderer/src/vulkan/context/skinned_blas_refit.rs:975-1014`. It skips newly built entities and clean populated slots with a resident BLAS.
