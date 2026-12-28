# Realtime Radiance Cache — Design

**Status**: PROPOSED (drafted for Radiance Cache and GI Coverage PRD rev 18).
**Owner**: same owner as [Radiance Cache and GI Coverage PRD](../prd/radiance-cache-gi-coverage.md).
**Implements**: RCG-CACHE-001 to -006, RCG-LOD-001 to -006, RCG-UPD-001 to -005, RCG-MEM-001 to -003, RCG-DBG-001 to -003, RCG-VAL-005 (the receding-plane lab builds on the cache's resolve).

This document states the *how* for the realtime hash-grid radiance cache. The *promise* lives in
the PRD; this design owns the layout, the hash, the level function, the update and resolve
passes, and the contract with `triangle.frag`'s path walk. Nothing here contradicts
`CLAUDE.md`'s architecture invariants — no per-game renderer branch, no game-aware shader.

---

## 1. Purpose and thesis

The footprint gate (`rtLOD < RT_LOD_GI`, `triangle.frag` L1140/L4912) and the distance fade
(`giFade`, L4906/L5153) cut traced GI from pixels by footprint and by camera distance. Phase 2
of the PRD removes both. In their place, every eligible pixel gets one bounce ray whose path
ends at a **hash-grid radiance cache** lookup at the first bounce hit. The cache is world-space:
a pixel's GI cost is independent of where it is and of what game authored the content.

The cache is deliberately **not** the SHaRC render path — that excludes the primary hit and
needs RTX-native types. This engine's cache looks up at the *first bounce hit* (not the primary
surface), reads outgoing radiance accumulated by an update pass, and applies `pathHitRadiance`
(including emission) so a path may end at any hit.

---

## 2. Related designs

| Mechanism | Owning design |
|-----------|---------------|
| Canonical `Material`, translate-once, no per-game branch | [NIFAL](nifal.md) |
| `GpuMaterial` layout, `material_kind`, `material_flags` | [Shader Pipeline](shader-pipeline.md) |
| `GpuRayBudget` struct, tier words, `cacheUpdateStride` | [Shader Pipeline § GpuRayBudget](shader-pipeline.md#gpuraybudget) |
| `pathHitRadiance`, `ray_hit.glsl` hit shading | [Physical Lighting Backbone](physical-lighting-backbone.md) |
| Visibility bits (6 TLAS/emitter classes) | [Physical Lighting Backbone](physical-lighting-backbone.md) |
| Adaptive ray budget, quality tiers, settled tier | [Physical Lighting Backbone](physical-lighting-backbone.md) |
| Memory ceiling, byte math, overflow rule | [Memory Budget](memory-budget.md) — section "Radiance Cache (RCG-MEM-001)" |
| Descriptor layout, shared GPU-struct headers | [Shader Pipeline](shader-pipeline.md) |
| RT debug views, Cornell oracle | [RT Lighting & Material Recovery](rt-lighting-material-recovery.md) |
| Interactive PT mode that consumes the cache | [Path Tracing Reference Mode PRD](prd/path-tracing-reference-mode.md) |
| Console commands, `gi.cache` | [Debug CLI](debug-cli.md) |
| Far-field shadow reach (out of scope) | [Shadow Pipeline Trade-offs](shadow-pipeline-tradeoffs.md) |
| Direct-light coverage (out of scope) | [Reference-Quality Lighting PRD](prd/reference-lighting.md) Phase 3 |

---

## 3. Buffer layout

The cache lives in one read-write SSBO bound at its own extra descriptor set (set 2, binding 0).
Scene set 0 holds the bindless textures; scene set 1 (`RayBudgetBuffer` at binding 11,
`GpuMaterial`, instances, TLAS, …) has no free binding left — all of bindings 0–27 are taken —
so the cache takes a new set 2. The update + resolve compute passes bind the same buffer at
their own pipeline's set 0 binding 12.

```glsl
// Radiance cache — one entry per slot, fixed table size set at renderer init.
layout(std430, set = 2, binding = 0) coherent buffer RadianceCacheBuffer {
    // Header words (word 0..5)
    uint cacheEntryCount;     // power of two, e.g. 2^20
    uint cacheFrame;          // monotonically incremented each resolve pass
    uint cacheLevelCount;     // number of logarithmic levels
    uint cacheStaleFrames;    // RCG-UPD-002: eviction age limit
    uint cacheOccupancy;      // live entries after this frame's resolve (debug)
    uint cacheEvictions;      // entries evicted this frame (debug)
    // Entries follow, stride = 64 B (two vec4 + key + age):
    //   vec4 radiance;        // accumulated outgoing radiance (RGB + padding)
    //   vec4 normalDir;       // surface normal direction (oct-encoded, xyz) + confidence (w)
    //   uint key;             // hashed (level, quantized position); 0 = empty
    //   uint age;             // last-resolve frame; stale when cacheFrame - age > staleFrames
    //   uint pad0, pad1;      // pad0: key of the resolved average (§8); pad1: this frame's update claim (§7)
    //   uvec4 pad2;           // spare, to the 64 B stride
} radianceCache;
```

The declaration above is the include's. The resolve pass (§8) keeps its running average in
`normalDir.xyz`, the sample count in `normalDir.w` and the key the average belongs to in `pad0`,
because the update pass overwrites `radiance` with the raw sample and writes none of those three.
No pass reads or writes a surface normal, so the include's "oct-encoded normal + confidence" comment
on `normalDir` is not what the field holds today; the comment is in the owner's include and is
left as is.

- **Entry size**: 64 B (two `vec4` = 32 B + key/age/pad = 32 B), in both shader copies of the struct (the include's and
  the resolve pass's own) since `ea7aee07e`; they had declared 48 B, and `radiance_cache_entry_glsl_is_the_host_stride`
  now fails if either copy leaves the host stride or the two differ. SHaRC's published figure is 40 B/entry;
  this engine's 64 B/entry is the clean-room choice (keeps std430 alignment trivial and leaves headroom
  for the normal/confidence the main pass's `pathHitRadiance` needs).
- **Fixed at renderer init**: entry count and level count do not change with framebuffer size, render
  scale, FSR quality mode, or exterior grid radius (RCG-MEM-001, RCG-LOD-005). The 1..=12 grid radius
  clamp changes *occupancy*, not *allocation*.
- **Coherent**: the update pass writes entries the resolve pass reads the same frame; the main pass
  samples resolved radiance from the same buffer. One copy (no double-buffering per frame in flight)
  keeps the byte math simple; a second copy per FIF is a later tuning option.

---

## 4. Level selection (RCG-LOD-001, -003, -004, -005)

The cache level for a surface point is a function of **distance from the camera alone**:

```glsl
// Three named constants (shader_constants.glsl), generated-header test pins them:
//   RADIANCE_CACHE_SCENE_SCALE   — voxel edge at level 0, world units: the minimum voxel (17.5 BU, 25 cm)
//   RADIANCE_CACHE_LOGARITHM_BASE — ratio of the voxel edges of consecutive levels (4)
//   RADIANCE_CACHE_LEVEL_BIAS    — distance from which the levels climb, world units (350 BU)
uint radianceCacheLevel(vec3 worldPos, vec3 cameraPos) {
    float dist = distance(worldPos, cameraPos);
    float levelF = log(max(dist / RADIANCE_CACHE_LEVEL_BIAS, 1.0)) /
                   log(RADIANCE_CACHE_LOGARITHM_BASE);
    return min(uint(floor(levelF)), cacheLevelCount - 1);
}
```

A logarithmic series: the voxel edge of level k is `SCENE_SCALE × BASE^k`, and level k starts at `BIAS × BASE^k`. From `BIAS`
outward the ratio of voxel edge to distance lies in `(SCENE_SCALE / (BIAS × BASE), SCENE_SCALE / BIAS]`, 0.0125 to 0.05 with the
constants above, and the 400,000 BU far plane is in level 5 of 8.

- **No screen derivative, no surface angle** as input (RCG-LOD-003): a grazing wall and a face-on
  surface at the same distance map to the same level — this is exactly what the old `rtLOD` gate got
  wrong.
- **Independent of render resolution and FSR** (RCG-LOD-005): `worldPos` and `cameraPos` are world-space;
  nothing here reads `gl_FragCoord`, screen derivatives, or the upscaler's quality mode.
- **Near clamp**: nearer than `RADIANCE_CACHE_LEVEL_BIAS` the minimum voxel, `RADIANCE_CACHE_SCENE_SCALE`, holds, so contact-scale
  GI stays sharp (RCG-LOD-004) and the ratio of voxel edge to distance rises above the band, to 3.5 at the 5 BU near plane. The band
  is published: 0.0125 to 0.05 from 350 BU outward ([level band](../audits/RCG_phase1_level_band_2026-12-17.md)).

---

## 5. Hash and quantization (RCG-CACHE-001, -004)

The entry key is a hash of `(level, quantizedPosition)`:

```glsl
// Quantize a world position to the level's voxel grid.
ivec3 radianceCacheQuantize(vec3 worldPos, uint level) {
    float voxelSize = float(RADIANCE_CACHE_SCENE_SCALE) *
                      pow(float(RADIANCE_CACHE_LOGARITHM_BASE), float(level));
    return ivec3(floor(worldPos / voxelSize));
}

// Hash (level, quantized position) -> full 32-bit key.
// The caller takes the slot as key & (cacheEntryCount - 1).
//
// #8096 — each component is run through a PCG-style shift-xor-multiply
// avalanche mix, chained so every input bit can flip any key bit. The old
// combine had a weak multiplier and no final avalanche: distinct voxels
// often shared a full key (~18 % of a 120×34×120 room's surface voxels),
// so the lookup hit and resolve folded unrelated voxels into one running
// average.
uint radianceCacheMix(uint v) {
    uint state = v * 747796405u + 2891336453u;
    uint word = (((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u);
    return (word >> 22u) ^ word;
}

uint radianceCacheHash(uint level, ivec3 qpos) {
    uint h = radianceCacheMix(uint(level));
    h = radianceCacheMix(h ^ radianceCacheMix(uint(qpos.x)));
    h = radianceCacheMix(h ^ radianceCacheMix(uint(qpos.y)));
    h = radianceCacheMix(h ^ radianceCacheMix(uint(qpos.z)));
    return h;
}
```

- **The function returns the key, not the slot**: the entry stores all 32 bits, and a lookup compares
  them, so a slot holding another voxel's entry is a miss (RCG-MEM-002). The comparison cannot tell
  apart two voxels whose 32-bit keys are equal (#8096, open).
- **Open addressing not used**: two voxels that map to one slot take it in turn. Within one frame the
  first to claim it keeps it (§7); in a later frame the other may overwrite it.
- **CPU reference**: `radiance_cache_level` and `radiance_cache_hash` have a Rust mirror in
  `crates/renderer/src/radiance_cache.rs`, whose tests run a fixed corpus of positions through it
  (RCG-CACHE-004). Nothing compares the mirror or this snippet with the GLSL, so a change to the hash
  has to be made in all three.

---

## 6. Entry points (RCG-CACHE-001)

All entry points live in `crates/renderer/shaders/include/radiance_cache.glsl` and are shared by the
main pass and the update pass.

### 6.1 `radianceCacheQuery` — look up a resolved entry

```glsl
// Call from the main pass at the first bounce hit (not at the primary surface).
// Returns true if a resolved entry exists for this point (hit), false on miss.
bool radianceCacheQuery(vec3 worldPos, vec3 cameraPos, out vec4 outRadiance);
```

### 6.2 `radianceCacheUpdateHit` / `radianceCacheUpdateMiss` — update from an update path

```glsl
// The update pass calls this after tracing an update path from a sparse surface point.
// `radiance` is pathHitRadiance at the hit (including emission, RCG-CACHE-002).
void radianceCacheUpdateHit(vec3 worldPos, vec3 cameraPos, vec4 radiance);
// Refreshes the age of this voxel's entry, if it has one. No shader calls it today.
void radianceCacheUpdateMiss(vec3 worldPos, vec3 cameraPos);
```

### 6.3 Resolve — `radiance_cache_resolve.comp`, one dispatch per frame

The resolve is its own compute shader, described in §8; it does not include
`radiance_cache.glsl`. The include still declares an empty `radianceCacheResolve()` that nothing
calls, and its comment describes an `age++` eviction the resolve pass does not do:
`age` is the frame of the last write, and eviction compares it with `cacheFrame` (§8). The include is
the owner's, so it is left as is.

---

## 7. Update pass (RCG-UPD-001, -004)

Each frame, the update pass traces paths from a **sparse subset** of visible surface points:

- **Subset fraction**: `cacheUpdateStride` from `GpuRayBudget` (word 8). One update path per
  `stride × stride` pixel block; `stride == 0` disables updates (tier 0 floor, cold start).
  SHaRC's published example is one pixel per 5×5 block (~4%); this engine's tier table is
  `CACHE_UPDATE_STRIDE_BY_TIER` = [7, 5, 4, 3] (it was [8, 6, 5, 4] until the miss-share measurement;
  PRD §5 RCG-UPD-001). The pixel stride sets a path count that grows with the resolution, so the share
  of lookups that miss falls as the window grows.
- **Launch order**: the block a thread traces is a per-frame pseudo-random bijection of the dispatch's
  thread grid (`updateBlockOfThread`), not the thread's own position. The include's update keeps
  the last sample written to a voxel, and the GPU launches threads in grid order, so a fixed
  mapping made the late rows of the screen the survivors; measured on the box rung, the survivor ran
  1.37 times the voxel's mean as built and 0.92 with this order ([order
  experiment](../audits/RCG_phase1_order_experiment_2026-12-17.md)). The order removes that bias,
  not the seed-to-seed spread, which one sample per voxel per frame leaves ([A7 on the built
  shader](../audits/RCG_phase1_launch_order_fix_2026-12-17.md)); it costs the update pass 0.005 to 0.029 ms on the box rung and an FNV
  exterior ([cost](../audits/RCG_phase1_launch_order_cost_2026-12-17.md)). A CPU mirror in
  `vulkan/radiance_cache.rs` pins that every block is still traced once.
- **One voxel per slot per frame**: before writing, the update swaps its key into the entry's
  `pad1` if the word is 0, and gives up if another key holds it, so two voxels hashing to one slot
  cannot leave one's key with the other's radiance (#8100). Writers for the same voxel all pass, so
  which of its samples survives is unchanged. The resolve pass resets the word. The atomic's cost
  has not been measured.
- **Same scene as the main pass**: the update shader includes the same hit and coverage code as
  `triangle.frag`'s path walk — same TLAS masks, same alpha-coverage test, same glass handling
  (RCG-UPD-004). A contract test pins this.
- **Update ray budget**: every update ray and cache query is bounded by `GpuRayBudget` fields so
  adaptive tiers can shed them (RCG-PERF-002).

---

## 8. Resolve pass (RCG-UPD-002, -005)

```glsl
// Per entry (one invocation each), every frame, after the update pass:
//   if entry is empty (key == 0): nothing.
//   if written this frame (age == cacheFrame):
//       if the sample is not finite: keep the average if the entry has one, else evict.
//       else: n = min(samples folded + 1, RADIANCE_CACHE_HISTORY_CAP)   (1 if the average is
//             another voxel's: pad0 != key)
//             average += (sample - average) / n
//             radiance = normalDir.xyz = average; normalDir.w = n; pad0 = key.
//   else if cacheFrame - age > cacheStaleFrames: evict (key = 0, all fields cleared).
```

- **Where the average lives**: `radiance` is what the main pass reads and what the update pass
  overwrites with the raw sample, so the previous average is kept in `normalDir.xyz`, its sample
  count in `normalDir.w` and its key in `pad0` (§3). A slot another voxel claimed since the last
  resolve (`key != pad0`) starts a new average; two voxels sharing a slot never mix.
- **Capped history**: `RADIANCE_CACHE_HISTORY_CAP` (`shader_constants_data.rs`, 16 as a starting
  value, not a measured one). Below the cap the average is the arithmetic mean of the samples; at the
  cap each new sample carries weight `1 / cap`.
- **Eviction**: an entry no update path wrote for more than `RADIANCE_CACHE_STALE_FRAMES` frames
  (8; it was 4, the value the header carried before it was named, until the miss-share measurement) is evicted. The header word
  `cacheStaleFrames` carries it to the shader.
- **Counters**: `cacheOccupancy` counts the entries still live after the resolve (written this
  frame or not yet stale); before, it counted only the ones written this frame. One workgroup sums
  its 256 entries in shared memory and adds once to the header.
- **CPU reference**: `radiance_cache::resolve_entry` mirrors the per-entry body; its tests pin the
  mean below the cap, the step response at the cap, the key-change reset, the eviction boundary and
  the non-finite guard.
- **Reconvergence**: after a sun-direction step or blocker move, the cache reaches within the Q6
  budget of its converged value within the frame count Phase 1 publishes (RCG-UPD-002).
- **Blocker staleness**: a moving blocker (actor, door) does not leave stale radiance on surfaces it
  un-occludes beyond the published frame count (RCG-UPD-003).
- **Determinism**: with the camera parked and a fixed seed, two runs of the same scene produce the
  same cache contents after the same frame count (RCG-UPD-005). The seed no longer advances every
  frame when parked (today's `giSeed` in `triangle.frag` advances; this design freezes it for the
  cache path).

---

## 9. Contract with the main pass (`triangle.frag`)

Phase 2 removes the footprint gate and distance fade; the main pass then:

1. Computes `giMaterialEligible` (unchanged material conditions: no glass/window/emissive,
   diffuse weight present — RCG-COV-005).
2. Traces one bounce ray (up to `MAX_PATH_SEGMENTS` segments, tier-controlled).
3. At the first bounce hit, calls `radianceCacheQuery(worldPos, cameraPos, outRadiance)`.
   - **Hit**: `tracedDiffuseWeight = outRadiance.rgb` (the path ends at the cache terminator).
   - **Miss**: `tracedDiffuseWeight = 0`, fall back to the untraced share for that frame only,
     and increment `rtCacheMisses` (RCG-COV-003).
4. `pathHitRadiance` is applied at the hit (including emission) — the cache stores outgoing
   radiance, not just sky ambient (RCG-CACHE-002).
5. `giLodFade` / `giFade` smoothing code (L5167–L5169) is removed with the gate (Phase 2).

A contract test pins that the update shader calls `pathHitRadiance` with the same arguments the
main pass's path walk passes (RCG-CACHE-002).

---

## 10. Memory budget (RCG-MEM-001 to -003)

| Row | Value (set in Phase 1) |
|-----|------------------------|
| Allocation | Fixed at renderer init; one SSBO, `cacheEntryCount × 64 B` + header |
| Entry count | Power of two; Phase 1 sets it against the VRAM ceiling |
| Byte math | Resident = entries × 64 B × copies (one copy unless double-buffered) |
| Ceiling | Inside the RT-minimum target's VRAM ceiling from [Memory Budget](memory-budget.md) |
| SHaRC scale reference | 40 B/entry × 2^22 = 160 MiB (published, not this engine's figure) |
| Overflow | Full table → misses, never wrong radiance or device fault |
| Reporting | occupancy, evictions, overflowed inserts via `gi.cache` (RCG-DBG-003) |
| Radius independence | cache size does not scale with the 1..=12 grid radius (RCG-MEM-003) |

---

## 11. Debug and telemetry (RCG-DBG-001 to -003)

| ID | Observable | Where |
|----|-----------|-------|
| RCG-DBG-001 | Render debug view mode 21 (`radiance_cache`): each pixel's cache level and hit/miss; hit = hue by level (blue to red), miss = grey by level, magenta = no lookup (not GI-traced, or no surface) | `triangle.frag` view branch (built, `a06cc54c2`) |
| RCG-DBG-002 | `rt-lod-telemetry:` line: `gi_traced`, `rtCacheResolved`, `rtCacheMisses`; `gi_lod_culled` reads 0 after Phase 2 | `scripts/rt-lod-sweep.sh`, `rt-lod-telemetry:` line |
| RCG-DBG-003 | `gi.cache` console command: occupancy, evictions, per-level voxel edge, update fraction, miss fraction, coverage per visibility class | Command registry + [Debug CLI](debug-cli.md) |

---

## 12. Requirement traceability

| PRD ID | Satisfied by |
|--------|--------------|
| RCG-CACHE-001 | §6 entry points in `radiance_cache.glsl` |
| RCG-CACHE-002 | §9 `pathHitRadiance` at hit (incl. emission); contract test |
| RCG-CACHE-003 | Clean-room from Binder et al. (2019) + SHaRC integration guide; header cites only those two |
| RCG-CACHE-004 | Rust mirror + unit test in `crates/renderer/src/radiance_cache.rs` |
| RCG-CACHE-005 | Phase 2: cache as terminator, A7 at tiers 1–3 on box rung |
| RCG-CACHE-006 | §3 buffer layout; descriptor binding; contract test; `shader-pipeline.md` row |
| RCG-LOD-001 | §4 level function; unit test over distances asserts voxel screen-size band |
| RCG-LOD-002 | Phase 3: receding-plane lab capture + script; adjacent-pixel difference threshold |
| RCG-LOD-003 | §4: level = f(position, cameraPos, constants) only; no derivative/angle input |
| RCG-LOD-004 | §4: three named constants; near bias bounds minimum voxel size |
| RCG-LOD-005 | §4: world-space, resolution/FSR independent |
| RCG-LOD-006 | §3/§9: out-of-TLAS classes looked up at own position, write no entries |
| RCG-UPD-001 | §7: sparse subset, `cacheUpdateStride` fraction |
| RCG-UPD-002 | §8: capped history, stale-frame eviction, reconvergence frame count |
| RCG-UPD-003 | §8: blocker staleness bound |
| RCG-UPD-004 | §7: same hit/coverage code as main pass; contract test |
| RCG-UPD-005 | §8: parked determinism |
| RCG-MEM-001 | §10: fixed size, row in memory-budget.md |
| RCG-MEM-002 | §5/§10: overflow → misses; overfill test |
| RCG-MEM-003 | §10: size independent of grid radius |
| RCG-DBG-001 | §11: view mode 21 |
| RCG-DBG-002 | §11: telemetry line; `gi_lod_culled = 0` post-Phase 2 |
| RCG-DBG-003 | §11: `gi.cache` command + docs |
| RCG-VAL-005 | Receding-plane lab (`--recede-lab`, with `--recede-lab-canopy` for RCG-LOD-002) uses the cache's resolve output |

---

## 13. Open questions / Phase 0 carry-overs

- **V1 (owner's Fallon's pose)**: acceptance scenario 1 runs on the owner's pose, not yet recorded
  in a manifest (#7083 carry-over). Phase 3's exit absorbs it.
- **V2 (coverage census)**: which of sun/local-lights/sky-ambient/traced-GI reach each visibility
  class on each acceptance scene — not yet published.
- **V6 (RT-minimum GPU features)**: `shaderInt64` required, `shaderFloat16` optional, 64-bit buffer
  atomics not requested; the RT-minimum GPU row is open. This design uses neither 64-bit atomics nor
  `float16`, so it is feature-gate clean on the dev GPU.
- **Descriptor slot**: set 2, binding 0 — scene sets 0 and 1 have no free binding (set 1
  bindings 0–27 are all taken); bound at set index 2 in `begin_main_render_pass`.
  [Shader Pipeline](shader-pipeline.md) `build_triangle_pipeline_layout` carries the third set.

---

## 14. Files to create or touch

| File | Action |
|------|--------|
| `docs/engine/radiance-cache.md` | This document (created) |
| `crates/renderer/shaders/include/radiance_cache.glsl` | New: hash, quantize, level, entry points |
| `crates/renderer/src/radiance_cache.rs` | New: Rust mirror + unit test (RCG-CACHE-004) |
| `crates/renderer/src/shader_constants_data.rs` | Add `RADIANCE_CACHE_SCENE_SCALE`, `_LOGARITHM_BASE`, `_LEVEL_BIAS` |
| `crates/renderer/shaders/include/shader_constants.glsl` | Regenerated from the above |
| `crates/renderer/shaders/triangle.frag` | Phase 2: remove gate/fade; add cache query at bounce hit |
| `docs/engine/memory-budget.md` | Replace "not allocated yet" row with figures (Phase 1) |
| `docs/engine/shader-pipeline.md` | Add cache binding row + contract test reference (RCG-CACHE-006) |
| `docs/engine/debug-cli.md` | Document `gi.cache` output fields (RCG-DBG-003) |

---

This design is the contract for the GLSL include. Once it is reviewed, the include (`radiance_cache.glsl`)
and its Rust mirror (`radiance_cache.rs`) follow directly, then Phase 2 removes the footprint gate and
distance fade from `triangle.frag`.
