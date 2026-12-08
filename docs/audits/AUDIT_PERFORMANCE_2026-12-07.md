**HEAD**: 325a9f05f · **Baseline**: `docs/audits/AUDIT_PERFORMANCE_2026-11-09.md` (HEAD `dbc815c26`; 1,830 commits since) · **Audited**: Dims 1-8 (all have commits since the baseline) · **Unchanged since baseline (skimmed)**: none

# Performance Audit - 2026-12-07

**Mode**: static reading of the delta, plus one run of the existing `texture_read_cost` example on the Fallout: New Vegas texture BSAs. The engine was not launched (suite rules), so no GPU or frame time was measured here. Every figure below is labelled *measured* (by the probe), *recorded* (from a checked-in doc) or *derived*.

**Depth of coverage**: the delta is too large to read line by line. Dims 1, 5 and 7 were traced through the new code. Dims 2, 3, 4, 6 and 8 got a guard-name check, a scan of added lines for new per-frame allocations, hashing or dispatches, and the renderer audit's test log. Treat those five as lightly covered.

## Executive Summary

| Severity | NEW |
|---|---:|
| CRITICAL | 0 |
| HIGH | 0 |
| MEDIUM | 2 |
| LOW | 1 |

- **Fallout 3 / New Vegas cell loads read and inflate each specular-mask normal map a second time on the main thread** (D7-01). The derivation moved to the worker pool; the archive read that feeds it did not.
- **The radiance cache scaffold costs GPU time on every frame and can return no hit after session frame 5** (D5-01).
- **Guards**: every guard name spot-checked across the eight dimensions still resolves. Renderer `--lib`: 1,784 passed, 0 failed, 1 ignored (the renderer audit's run at the same HEAD, not re-run here). The `byroredux` bin lane was not built by this audit.
- **Observed vs ROADMAP**: no delta can be stated because no bench was run. `scripts/check-bench-harness-provenance.sh 6805b264b` reads **byte-stable** against the live record. R6a-regress-24 and R6a-stale-23 are still open and cannot be attributed statically.

## Hot Path Analysis

RT quality tier: not applicable, since nothing was rendered.

| Site | Cost shape | Cadence | Figure |
|---|---|---|---|
| `bind_legacy_mask_maps` archive read | one whole-DDS read + inflate per source normal map, main thread | cell load / streaming apply, FO3 and FNV | *measured* 1.377 ms per texture (735 samples above 256 px, warm cache, 376 MiB/s); *recorded* 69 and 115 jobs per run |
| radiance cache update | one invocation per render pixel | every frame | unmeasured |
| radiance cache resolve | reads a 2^20-entry, 64 MiB table | every frame | unmeasured |
| `detection_tick_system` player inputs | O(lights) copy plus several small allocations | every frame with a load order | *derived*, microseconds |

## Findings

### Eroded guards
None found.

### New issues

### PERF-2026-12-07-D7-01: the legacy specular-mask spawn hook reads and inflates each source normal map on the main thread
- **Severity**: MEDIUM
- **Dimension**: Streaming & Cells
- **Location**: `byroredux/src/legacy_mask.rs:271-279` (`bind_legacy_mask_maps`); callers through `byroredux/src/scene/mesh_entity.rs:204` (`spawn_mesh_entity`), reached from `byroredux/src/cell_loader/spawn/mesh_instance.rs:1226`
- **Status**: NEW
- **Description**: For each normal map whose derived pair is neither resident nor already queued, the hook calls `tex_provider.extract(normal)` before it submits the `legacy_mask` job. `extract` goes straight to the archives. It does not consult the prefetch store, and the texture resolve a few lines earlier has already read the same file (or taken the prefetched bytes). So the load pays a second whole-file read and inflate, on the thread that records frames. This is the cost that `texture_prefetch` exists to keep off that thread.
- **Evidence**:
  ```rust
  if !pool.holds(LEGACY_MASK, &keys[0]) {
      let Some(bytes) = tex_provider.extract(normal) else { ... };
      ctx.texture_registry.expect_whole_bytes(&keys[0], derived_bytes(&bytes));
      submit_derivation(&pool, keys[0].clone(), bytes);
  }
  ```
  `submit_derivation` has no other production caller, so every `legacy_mask` job counted in `docs/engine/worker-pool.md` is one main-thread read: 69 on the Goodsprings bike pose (§15) and 115 on the FNV `grid-cross` run (§16), where `texture_prefetch` ran 81 jobs. At the probed 1.377 ms per texture that is about 0.1-0.16 s of main-thread work per run (*derived*; a large DXT5 normal map costs several times the average, which includes DXT1 files).
- **Impact**: Longer cell loads and apply slices that overrun their budget by one read each, on FO3 and FNV. Not measured inside the engine.
- **Related**: #7787 (closed), the Worker Pool PRD. A source evicted with its cell is read again on the next visit.
- **Suggested Fix**: Move the read into the job with `TextureProvider::texture_archive_snapshot()`, as terrain height generation already does, and take the job footprint and `expect_whole_bytes` figure from the declared entry size.

### PERF-2026-12-07-D5-01: the radiance cache scaffold runs every frame and cannot produce a hit after session frame 5
- **Severity**: MEDIUM
- **Dimension**: GPU Pipeline
- **Location**: `crates/renderer/src/vulkan/context/draw.rs:205-221` (unconditional `rc.dispatch`), `crates/renderer/shaders/radiance_cache_update.comp`, `crates/renderer/shaders/radiance_cache_resolve.comp`, `crates/renderer/shaders/triangle.frag:5156-5165`, `crates/renderer/src/vulkan/radiance_cache.rs` (`stale_frames: u32 = 4` in `write_header`)
- **Status**: NEW
- **Description**: The update pass runs one invocation per render pixel and writes a test pattern with `age = 0`. The resolve pass then reads all 2^20 entries. A written entry gets `age = 1`, and as soon as `cacheFrame - 1 > 4` it is evicted in the same frame, before the main pass reads it. From then on every `radianceCacheQuery` misses. Interiors, exteriors and ray tier 0 all pay the two dispatches. Pixels that trace GI also pay the lookup and an `atomicAdd` on the host-visible ray budget buffer that is not gated on the telemetry flag.
- **Evidence**: update shader `radianceCache.entries[slot].age = 0;`; resolve shader `uint newAge = e.age + 1u; ... if (radianceCache.cacheFrame - newAge > radianceCache.cacheStaleFrames) { radianceCache.entries[base + i].key = 0u;`. No gate surrounds the call in `draw.rs`.
- **Impact**: Fixed GPU work and memory traffic on every frame with no benefit, growing with render resolution (0.9 M invocations at 1280x720, 3.7 M at 2560x1440). Cost **unmeasured**: `cache_update_ms` and `cache_resolve_ms` exist, and one bench line would settle it. It is a candidate contributor to any HEAD delta taken after `65abea8bd`; the live record predates it.
- **Related**: #7069 / #7072. The renderer audit running in this suite records the same scaffold's correctness defects (its D2-02) and the stale `memory-budget.md` row; publish should merge the two.
- **Suggested Fix**: Skip both dispatches and the fragment lookup until the traced update pass lands, behind one flag. Gate the two counters on `rtLodTelemetryEnabled`.

### PERF-2026-12-07-D1-01: the detection tick rebuilds the player's inputs every frame, ahead of knowing whether any detector is due
- **Severity**: LOW
- **Dimension**: CPU Hot Paths
- **Location**: `byroredux/src/detection/tick.rs:172` (`player_inputs`), `byroredux/src/detection/light.rs:42-50` (`light_level_at`)
- **Status**: NEW
- **Description**: Detectors re-evaluate on their own timers (about 0.3 s on FNV, 1-2 s on FO4), but `player_inputs` runs every frame, even with no actor in range. It calls `light_level_at`, which copies every `LightSource` and its position into a fresh `Vec` and then walks it, and it also allocates for the two equipped-weight sums and runs a perk composition.
- **Evidence**: `let target = player_inputs(world, player, player_at);` sits above the detector loop; `light_level_at` does `let lights: Vec<(LightSource, Vec3)> = ... .collect();` and consumes it immediately.
- **Impact**: Small. Per-frame heap churn proportional to the light count. No quantitative guard exists for this site.
- **Related**: M65.
- **Suggested Fix**: Build the inputs lazily on the first detector that is due (the other per-frame consumer needs only `target_sneaking`), and accumulate the light level inside the query loop instead of collecting first.

## Prioritized Fix Order

1. D5-01: one gate, removes work from every frame.
2. D7-01: move one archive read into the job that already exists.
3. D1-01: scratch and laziness cleanup.

## Checked, not filed

- Door, seat, bed, stance, bow, cast, VATS, dialogue-face and ObScript item systems added since the baseline: gated on events or key presses, or trivially small.
- `TextureRegistry::apply_wanted` / `spend_budget` rebuilds and sorts one row per streamed texture every frame. The recorded scenes hold under a thousand textures; no number justifies a finding.
- `skinned_placement::node_tree_for` imports the scene again, on the main thread, for each distinct skinned model it has to classify. Such models are few; unmeasured.
- Worker pool queue and apply paths, memory-report collection points: no per-frame world walk.

## Measurement owed

- `cache_update_ms` / `cache_resolve_ms` on any bench scene (D5-01), at a pinned ray tier.
- Main-thread time inside `bind_legacy_mask_maps` across an FNV `grid-cross` run (D7-01).
- `quest_script_init_system` and `check_quest_own_scripts` on a Skyrim load order.
- `compute_wanted` after the #7421 widening to the supplemental texture lanes.
- Skinned BLAS refit load from looping cell-placed skinned props (#7741).

## Stale skill premises

- Dim 1 says texture streaming is "off by default" and Dim 3 ends "so the default stays off". `TEXTURE_STREAMING_DEFAULT` is `Auto` (`crates/core/src/settings/builtin.rs:156`).
- Dim 5's radiance cache row does not say that written entries are evicted the same frame after frame 5.
- Dim 7 calls the legacy-mask main-thread read "unmeasured"; see D7-01.
