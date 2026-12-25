**HEAD**: 54a74f89a · **Baseline**: AUDIT_RENDERER_2026-12-07.md (`325a9f05f`) · **Audited**: 1, 2, 3, 4, 5, 6, 7, 8, 10 (delta) · **Skimmed only**: 9, 11, 12

# Renderer Audit, 2026-12-24

## Executive Summary

0 CRITICAL, 0 HIGH, 4 MEDIUM, 6 LOW.

- The radiance-cache key hash gives distinct voxels the same 32-bit key, so they share radiance (D2-01). The cache runs only under `--rt-test-lod-telemetry`; lifting that gate would make this HIGH-class.
- The SVGF memory figure bills the à-trous pair at half its size after the RGBA16F change, and the BLAS residency reservation is short by the same amount (D7-01).
- The FO3/FNV "No Specular" texture-set flag is read through a sub-record that no vanilla or DLC master contains, so the feature never runs (D6-01).
- A geometry read-back staging buffer is destroyed even when its copy may still be pending (D5-01).

Both findings of the 2026-12-07 audit that were in scope are fixed, except part of one (the key collisions, now D2-01).

Guards at HEAD: `cargo test -p byroredux-renderer` 1835 passed, 0 failed, 8 ignored; `scripts/check-shader-artifacts.sh` matched all 44 shaders and the early-test variant. The `byroredux` bin suite had 7 failures, none in renderer code: six AI furniture-ownership tests, and the plugin example-size ceiling, which an uncommitted working-tree change (not part of HEAD) trips. No engine run, no validation-layer run and no GPU capture were made.

## RT Pipeline Assessment

- **Acceleration structures.** The only change in `acceleration/` is a read-only memory getter.
- **SSBO indexing and ray queries.** No instance-indexing change. The radiance cache is now real (update and resolve passes, 64 B entries, logarithmic levels, lookup at the path's surface). Its findings are D2-01 to D2-03.
- **Denoiser.** The history format moved to RGBA16F. Shader qualifiers and consumers agree; the billing does not (D7-01).

## GPU-Struct & Memory Assessment

- No `GpuMaterial` (448 B) or cache-entry layout drift; `RadianceCacheEntry` is now guarded.
- The geometry-pool rewrite (host keeps only the unflushed tail) checked out on offsets, compaction runs, deferred destroy and teardown, apart from D5-01 and D5-02.
- The `texture_registry` split moved function bodies unchanged.

## Findings

### MEDIUM

### REN-2026-12-24-D2-01: The radiance-cache key hash gives different voxels the same 32-bit key
- **Severity**: MEDIUM (gated behind `--rt-test-lod-telemetry`; HIGH-class once that gate is lifted)
- **Dimension**: 2 (Ray queries)
- **Location**: `crates/renderer/shaders/include/radiance_cache.glsl` (`radianceCacheHash`); `crates/renderer/src/radiance_cache.rs` (`radiance_cache_hash`)
- **Status**: NEW (related: #7893, closed)
- **Description**: #7893 made the stored key the full hash so that a collision would degrade to a miss. That only covers two different keys sharing a slot. The hash is a `hash_combine` over small integers with a weak multiplier and no final avalanche, so distinct voxels often produce an identical key. The query then hits, the update overwrites, and resolve folds both voxels into one running average.
- **Evidence**:
  ```glsl
  uint h = level * 40503u;
  h ^= uint(qpos.x) + 40503u + (h << 6u) + (h >> 2u);   // same for y, z
  return h;
  ```
  A standalone re-implementation gives about 18 % of the surface voxels of a 120×34×120 voxel room sharing a full key, at three origins, against under 0.2 % for 40×17×40. Changing only the multiplier to `0x9E3779B9` did not help; a nested PCG mix gave none.
- **Impact**: With the cache on, surfaces read and average radiance from unrelated places. The published Phase 1 miss-share and occupancy figures count aliased lookups as hits. RCG-MEM-002 says a collision is a miss by construction; it is not. The effect on the image was not measured.
- **Suggested Fix**: Avalanche-mix each component, or derive slot and stored checksum from two independent hashes, in GLSL and the mirror. Add a test that counts duplicate keys over a surface-voxel corpus.

### REN-2026-12-24-D5-01: Geometry read-back destroys its staging buffer even when the copy may still be pending
- **Severity**: MEDIUM (by impact alone higher; rated down for the narrow trigger, as #4882 and #7905 were)
- **Dimension**: 5 (lifecycle)
- **Location**: `crates/renderer/src/mesh/geometry_ssbo.rs` (`read_runs_back`)
- **Status**: NEW
- **Description**: `read_range_to_host` submits a one-time copy into `readback`. A failed submit or fence wait is "may be in flight", and the closure's `?` still reaches the unconditional destroy. The siblings `copy_bytes_range` and `create_device_local_buffer` check `may_be_in_flight` and `mem::forget`.
- **Evidence**:
  ```rust
  })();
  readback.destroy(ctx.device, ctx.allocator);
  result.map(|()| total)
  ```
- **Impact**: The buffer and its allocation can be freed and reused while the GPU still writes them. Reachable only on the read-back rebuild path (low budget or `BYROREDUX_GEOMETRY_REBUILD_READBACK=1`) plus a failing wait.
- **Suggested Fix**: Forget the buffer when `may_be_in_flight`, otherwise destroy it (or use `release_after_failed_submit`). The #7905 source scan lists init walks only.

### REN-2026-12-24-D6-01: The FO3/FNV "No Specular" texture-set flag never reaches any content
- **Severity**: MEDIUM
- **Dimension**: 6 (Material translation consumption)
- **Location**: `crates/plugin/src/esm/cell/placed_decode.rs` (`b"XATR"` arm); `byroredux/src/cell_loader/refr.rs` (`build_refr_texture_overlay_over`); `byroredux/src/material_translate/core.rs` (`TEXSET_NO_SPECULAR`)
- **Status**: NEW (related: #7786, open)
- **Description**: The texture-set link is read from a REFR `XATR` sub-record. That sub-record does not occur in the data.
- **Evidence**: A record walk of every REFR / ACHR / ACRE / PGRE / PMIS in `FalloutNV.esm`, `Fallout3.esm`, the five FNV DLC masters scanned and the five FO3 DLC masters found zero `XATR` sub-records (none of those records is compressed). The reviewer also reports that the local xEdit FNV and FO3 definitions have no `XATR`.
- **Impact**: `texture_set_flags` is always 0, so the shader branch added for #7786 (`d271e8fb6`) is inert, and the comments assert a sub-record meaning with no source.
- **Suggested Fix**: Establish from xEdit how a TXST with DNAM bit 0 reaches a shape in FO3/FNV, and wire that or remove the `XATR` path. Fix D6-02 first or together.

### REN-2026-12-24-D7-01: SVGF memory is billed at 48 B/px; the images take 64 B/px
- **Severity**: MEDIUM
- **Dimension**: 7 (also 5)
- **Location**: `crates/renderer/src/vulkan/svgf.rs` (`SVGF_BYTES_PER_PIXEL`); `docs/engine/memory-budget.md` § SVGF
- **Status**: NEW (side effect of the #8014 fix commits)
- **Description**: `svgf_atrous_{i}_{pp}` is created with `INDIRECT_HIST_FORMAT`, now `R16G16B16A16_SFLOAT`. The constant still counts it at 4 B.
- **Evidence**: `(8 + 8 + ATROUS_PING_PONG_IMAGES * 4) * MAX_FRAMES_IN_FLIGHT` = 48; actual (8+8+2×8)×2 = 64. `bytes_per_pixel_matches_documented_memory_budget` asserts 48, and the doc table lists the pair as B10G11R11.
- **Impact**: Under-billed by 16 B/px (about 33 MB at 1080p, 133 MB at 4K), and the BLAS residency reservation is short by the same amount. Real totals are about 133 / 236 / 531 MB, not 99.5 / 177 / 398.
- **Suggested Fix**: Count 8 B for the pair (better, derive from the format) and update the test, the doc table, the roll-up row and totals. Keeping the pair at B10G11R11 instead needs its own shader qualifier and a check against #8014.

### LOW

### REN-2026-12-24-D2-02: Two same-frame writers can pair one voxel's key with another's radiance
- **Severity**: LOW
- **Dimension**: 2
- **Location**: `crates/renderer/shaders/include/radiance_cache.glsl` (`radianceCacheUpdateHit`)
- **Status**: NEW
- **Description**: `radiance`, `key` and `age` are plain stores with no claim, so two invocations hitting one slot in a dispatch can interleave.
- **Impact**: An occasional wrong sample under a valid key. Frequency unmeasured; occupancy under 4 % suggests rare.
- **Suggested Fix**: Claim the slot per frame with an `atomicExchange` on a frame-stamp word.

### REN-2026-12-24-D2-03: `radiance-cache.md` §5 shows the old hash
- **Severity**: LOW
- **Dimension**: 2 (doc drift)
- **Location**: `docs/engine/radiance-cache.md` §5; the resolve stub comment in `radiance_cache.glsl`
- **Status**: NEW
- **Description**: The doc uses `0x9E3779B9u` and returns the slot index; the code uses `40503u` and returns the full key. The include still describes the removed `age++` eviction.
- **Impact**: A reader following the doc would restore a closed defect.
- **Suggested Fix**: Update the snippet; flag the include comment to its owner (the include is owner-authored).

### REN-2026-12-24-D3-01: The update pass's set 1 stage flags are a hand list with no reflection test
- **Severity**: LOW (test gap; correct today)
- **Dimension**: 3
- **Location**: `crates/renderer/src/vulkan/scene_buffer/buffers.rs` (`PATH_WALK_BINDINGS`)
- **Status**: NEW
- **Description**: Set 2 and the resolve set are reflected against SPIR-V; set 1 is not checked against `radiance_cache_update.comp.spv`.
- **Impact**: A new binding reached by the shared walk fails only at pipeline creation or validation.
- **Suggested Fix**: Reflect the update SPIR-V and assert each used set 1 binding has `COMPUTE`.

### REN-2026-12-24-D5-02: A half-failed geometry build leaves RT on with scene sets naming retired buffers
- **Severity**: LOW (needs an allocation failure)
- **Dimension**: 5 / 4
- **Location**: `crates/renderer/src/mesh/geometry_ssbo.rs` (`build_geometry_ssbo`); `crates/renderer/src/vulkan/context/dispatch_skin_and_cluster.rs` (`geometry_dead`)
- **Status**: NEW (predates the delta)
- **Description**: The vertex buffer is published before the index buffer is created, and `geometry_dead` tests only the vertex buffer.
- **Impact**: If the index allocation fails in the reclaim arm, set bindings 8/9 keep destroyed handles. Scene meshes leave the TLAS then, so a fetch is unlikely.
- **Suggested Fix**: Test both buffers, or publish both only after both exist.

### REN-2026-12-24-D6-02: `texsetNoSpecular` reads the normal map's red channel as gloss
- **Severity**: LOW while D6-01 holds (latent); MEDIUM once the flag is wired
- **Dimension**: 6
- **Location**: `crates/renderer/shaders/triangle.frag` (gloss-map block)
- **Status**: NEW
- **Description**: With `normalAlphaSpec && texsetNoSpecular` the `else` arm runs, and `glossIdx` is the normal map.
- **Evidence**:
  ```glsl
  if (normalAlphaSpec && !texsetNoSpecular) { ... specStrength *= normalAlphaSpecMask; }
  else if (mat.roughnessMapIndex == 0u) { roughness = mix(1.0, roughness, glossTexel.r); }
  ```
- **Impact**: Slope-dependent roughness noise, and the surface gets more specular, not less.
- **Suggested Fix**: Guard the `else` arm with `!normalAlphaSpec`, or do not set `NORMAL_ALPHA_SPEC_BIT` on the CPU when the flag is set. What No Specular should do to `specStrength` needs a source.

### REN-2026-12-24-D7-02: `svgf.rs` comments still describe the R11G11B10 history
- **Severity**: LOW
- **Dimension**: 7 (doc drift)
- **Location**: `crates/renderer/src/vulkan/svgf.rs` (module doc, binding table, `INDIRECT_HIST_FORMAT` doc)
- **Status**: NEW
- **Description**: The comments name `B10G11R11` / `r11f_g11f_b10f` above an RGBA16F constant.
- **Impact**: The next reader may revert the format.
- **Suggested Fix**: Update with D7-01.

## Prioritized Fix Order

1. D7-01 with D7-02 (wrong budget figure, test pins it).
2. D5-01 (use-after-free class, small fix).
3. D2-01, before the radiance cache leaves its telemetry gate; then D2-02.
4. D6-02, then D6-01.
5. D5-02, D3-01, D2-03.

## Needs-RenderDoc

- Radiance-cache barriers and frames-in-flight sharing (sync validation).
- Cross-submission visibility of the one-time geometry copies.

## Coverage gaps

Static reading only. Not audited: `water.frag`, `restir.rs`, `light_history.rs`, camera code, `triangle.frag` outside the changed blocks, shadow filter, SSAO, caustics, the `fog.rs` daylight-card heuristics, most of the `material_translate` module split, the CPU swell/shore-wave mirror, and ground cover / sky / clouds (`/audit-exterior`). Dimensions 9, 11 and 12 had near-empty diffs and were skimmed.

## Stale skill premises

- Dimension 2 still calls the radiance cache a scaffold whose update pass writes a test pattern; it is real, gated on `rt_test_lod_telemetry`, and uses `include/path_walk.glsl` (missing from Paths).
- Dimension 3 lists `RadianceCacheEntry` as `MirroredPendingGuard`; it is guarded. The `render_debug.z` bit list lacks bit 3 (daylight backdrop).
- Dimension 5 says `same_geometry` confirms sharing by SHA-256; that is now `GeometryRecord::same_content`.
