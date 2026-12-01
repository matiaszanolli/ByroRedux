**HEAD**: 0c93644fd · **Baseline**: [AUDIT_EXTERIOR_2026-11-07.md](AUDIT_EXTERIOR_2026-11-07.md) (HEAD `cb9faca7d`) · **Audited**: Dim 1 (EXAL boundary), Dim 2 (terrain), Dim 3 (ground cover), Dim 4 (sky / weather / sun), Dim 5 (water), Dim 6 (distant LOD / trees), Dim 7 (gates, static) · **Unchanged since baseline (skimmed)**: none (all seven had commits)

# Exterior Audit (EXAL / SKYAL / WATAL / Ground Cover / LOD) — 2026-11-30

**Method.** Delta-first against `cb9faca7d` (1,457 commits to HEAD in the whole repo; 17 to 58 per dimension on its paths). One agent per dimension, three at a time. The orchestrator re-checked the findings whose "Orchestrator check" line says so; the others rest on the dimension agent's reading. Nothing was launched and **no GPU output was observed**; no gate that needs Vulkan or game data was run. Some agents ran read-only scripts over the shipped masters and archives; those censuses were not re-run.

**Tests run** (pinned toolchain 1.100.0, all passing, 0 failures): the `terrain`, `groundcover`, `water`, `lod`, `weather`, `env_` and `fog` filters on the binary; `byroredux-terrain-height`; the renderer's `terrain`, `groundcover`, `sky_` and `cloud` filters; core `groundcover` and `water` (`--features inspect`); `check-playable-smoke-contracts.sh`; `m-exteriors.sh --self-test`; `check-shader-artifacts.sh`; `bash -n` on the gates. The two lock-order guards were also run with `BYRO_LOCK_ORDER_CHECK=1` (without it they assert no ordering) and passed. `#[ignore]` tests were not run.

**Working tree.** Other work was active in the checkout. The guard build included then-uncommitted `crates/scripting` edits, which were committed during the audit as `e51568cde` (scripting and one doc only, no exterior path). Uncommitted edits to some `.claude/commands/` and `docs/` files also appeared; this audit changed none of them.

## Executive Summary

| Severity | Count |
|---|---|
| CRITICAL | 1 |
| HIGH | 3 |
| MEDIUM | 6 |
| LOW | 17 |

All 27 are NEW (open issues, closed-issue searches and earlier reports checked). No finding violates a tier invariant: the translation boundaries hold. The serious problems are in resource residency, time math, resource ownership, untrusted-name parsing and the gate scripts.

**Fix first**
1. **EXT-D2-2026-11-30-01 (CRITICAL)** — the terrain-patch compute and ground-cover scatter read terrain vertices that are not yet in the bound geometry buffer, mainly just after an exterior arrival. The patch path also builds BLAS from the result. Found on the code path; not yet reproduced on a GPU.
2. **EXT-D5-2026-11-30-01 (HIGH)** — in any windy exterior, the water pattern's speed swings by an amount that grows with session length (about ±500 BU/s after 10 minutes at Skyrim's median wind, against an intended 4.5).
3. **EXT-D6-2026-11-30-02 (HIGH)** — a mod or corrupt archive with a level-0 `.dtl` name panics the engine at a reduced streaming radius.
4. **EXT-D6-2026-11-30-01 (HIGH)** — one refused Oblivion tree-card upload frees the atlas every tree card uses (reduced radius only).

**MEDIUM**: rain overlay multiplies session time by live wind (D4-01); `wave_frequency` breaks the water speed contract on the textured path (D5-02); DCworld09 draws 158 distant trees twice (D6-03); the FO3 seam exemption passes unrelated seams (D7-01); the W2 hold phase passes when bodies leave the water (D7-02); a failed screenshot can leave two harnesses passing on no or stale pixels (D7-03).

**Shared pattern.** D5-01 and D4-01 are the same defect as closed #6939: a rate that changes over time is multiplied by total session time. #6939 fixed only the cloud deck, by integrating drift on the host. Fix the water scroll and rain overlay the same way, and test the offset at two late times with a non-zero gust (current scroll guards use zero gust or one time sample).

### Verdict per tier invariant

| Invariant | Verdict |
|---|---|
| single-boundary | **holds.** `translate_sky` / `translate_weather` / `translate_exterior_cell_lighting` are called only from `apply_environment_with_sources`; no production `SkyParamsRes {` / `WeatherDataRes {` literal outside the boundary; the only production `WaterMaterial {` literal is `water_material_from_mesh`; terrain, ground cover and LOD keep one translate site each. D1-02 is two callers feeding one rule different inputs. |
| no-fabrication | **holds.** New constants (sky ground albedo, cloud drift floor and ceiling, root tilt, patch tuning, LOD cutoffs and tree reaches, default-water bit patterns) are cited or recorded as engine choices. The 11-07 soft spot is fixed (#6734). |
| no-leak | **holds.** No game token or `GameKind` found in the sky, cloud, ground-cover, terrain-patch or water GLSL, or in `crates/physics`; `GameKind` in the LOD modules is table-shaped. |
| no-render-time-fallback | **holds.** The new render-side switches depend on data presence, settings or a harness marker, not on the game. |

Dim 7 holds no translation boundary (n/a).

## Per-Category Matrix

| Category | Boundary fn | single-boundary | no-fabrication | no-leak | no-render-time-fallback | Findings |
|---|---|---|---|---|---|---|
| Terrain | `spawn_terrain_mesh` / `build_cell_splat_layers` | ok | ok | ok | ok | D2-01, D2-02 |
| Sky | `translate_sky`, `pack_sky_dome` | ok | ok | ok | ok | D4-04 |
| Weather / sun | `translate_weather`, `resolve_cell_weather`, `lightning_frequency`, `FogMedium::from_authored_fog` | ok | ok | ok | ok | D1-01..03, D4-01, D4-02 |
| Water | `resolve_water_material`, `water_material_from_mesh`, `resolve_distant_water` | ok | ok | ok | ok | D5-01..03 |
| Ground cover | `groundcover_translate.rs`, `resolve_authored_cover` | ok | ok | ok | ok | D2-01 (second site), D3-01, D3-02 |
| Distant LOD / trees | `terrain_lod_layout`, `object_lod_scheme`, `legacy_tree_family`, `translate_terrain_lod_textures` | ok | ok | ok | ok | D6-01..06 |

## Findings

Ordered by severity. Finding IDs in the summary and matrix are shortened (`D2-01` is `EXT-D2-2026-11-30-01`).

### EXT-D2-2026-11-30-01: The terrain-patch compute and the ground-cover scatter read a cell's terrain vertices before they are in the bound geometry buffer
- **Severity**: CRITICAL. This is the "BLAS built with wrong geometry" floor plus an out-of-bounds storage-buffer read, the same class as #5187 (closed, labelled critical). **The GPU outcome has not been observed.**
- **Dimension**: Terrain, splatting, LTEX/GNAM (second site: Ground-cover pipeline)
- **Location**: patches: `crates/renderer/src/vulkan/terrain_patch.rs:695-714`, `byroredux/src/terrain_patches.rs` (`nearby_cells`, `emit_patch_draws`, `push_terrain_patches`), `byroredux/src/app_frame.rs:473` and `:532-546`, `crates/renderer/src/vulkan/context/dispatch_skin_and_cluster.rs:594-624`. Ground cover: `byroredux/src/render/groundcover.rs:466-480`, `crates/renderer/src/vulkan/context/resources.rs:788-808` (`prepare_groundcover`), `crates/renderer/shaders/include/terrain_sample.glsl:74-133`
- **Status**: NEW. Searched the open issues, closed issues and `docs/audits/`. #5187 (skin chain) and #3372 (compaction latecomers) are closed, and neither gate covers these two passes. The 11-22 incremental and 11-23 concurrency audits of the patch code do not mention residency.
- **Tier Violated**: n/a
- **Game Affected**: every game with LAND (Oblivion, FO3, FNV, Skyrim, FO4). Patches and ground cover are on by default on RT devices (the Low preset turns patches off).
- **Description**: Streaming appends a new cell's terrain mesh to the CPU geometry pool at once. The bound `global_vertex_buffer` is allocated at exactly the size it was last built with (`mesh/geometry_ssbo.rs:329-358`, no slack) and is rebuilt later: deferred while `geometry_batch_in_progress()` (`pending` cells, an active or persistent apply, or `lod_reconcile_pending`) for up to 15 s, then possibly copied in chunks over several frames. Until then `MeshRegistry::is_geometry_resident` is false and the cell's `global_vertex_offset` lies past the end of the bound buffer. Two compute paths never ask:
  1. **Terrain patches.** `nearby_cells` takes every entity with `TerrainCellOrigin`, `MeshHandle` and `TerrainTileSlot`. `push_terrain_patches` stages every assigned slot, whether or not a draw was emitted for it. `TerrainPatchPass::record` resolves `base.global_vertex_offset` and checks only `vertex_count`; `record_terrain_patches` checks only that a vertex buffer exists. `terrain_patch.comp` then reads `vertexData[]` at that offset, with `robustBufferAccess` off (no robustness feature is enabled in `device.rs`). The `app_frame.rs` residency mask tests `command.mesh_handle`, which for a patch draw is the reserved **patch** mesh, resident since the first build. So the base cell's own draw is masked while its patch clones stay in raster and TLAS, and the patch BLAS is built the same frame from the vertices computed from that read.
  2. **Ground cover.** `collect_groundcover_frame` copies `gpu_mesh.global_vertex_offset` into each cell record with no residency or dirty test, and `prepare_groundcover` binds the same global vertex buffer. `byroSampleTerrain` reads `vertexData[]` at that offset from the scatter, LOD and model passes. Its reach is the view wedge out to 8,000 units, far wider than the patches' few metres, so any non-resident cell in the wedge is sampled. No BLAS is built from it.
- **Trigger conditions**: an exterior cell that is applied but not yet resident, near the camera (patches: within about 7 m; ground cover: in the wedge). The main case is a mid-session exterior arrival (door transition or `debug_load`): `ExteriorBootstrapMode::ForegroundFirst` applies the arrival cell and returns with peripheral cells pending and `lod_reconcile_pending = true`, and the only in-session rebuild call is `app_frame.rs:521`, which is deferred while that batch is open. The camera therefore stands on a non-resident cell. Chunked rebuild windows are also exposed. Ordinary walking at a normal load radius should not reach it. A loading-stage cover turns ground cover off (#6608) but not the patches: it filters patch draws after the compute has been staged.
- **Evidence**:
  ```rust
  // terrain_patch.rs: no residency test on either handle
  if base.vertex_count != LAND_GRID_VERTS.pow(2) || patch.vertex_count != slot.vertex_count() { continue; }
  pushes.push((TerrainPatchPush::new(&params, slot, patch.global_vertex_offset, base.global_vertex_offset), ..));
  // app_frame.rs: the mask is keyed on the draw's own mesh
  if !ctx.mesh_registry.is_geometry_resident(command.mesh_handle) { command.in_raster = false; command.in_tlas = false; }
  ```
  The only production callers of `is_geometry_resident` are `context/resources.rs:589`, `context/skinned_blas_refit.rs:424` and `app_frame.rs:539,545`.
- **Impact**: undefined behaviour on the graphics queue (an MMU fault or device loss is possible; #6608 is a precedent for exterior compute reading a stale geometry buffer). Garbage or zero patch vertices under the camera can be drawn and built into TLAS-resident BLAS, so shadow, GI and reflection rays can hit them, until the rebuild lands. Ground cover can place blades and authored plants from garbage heights. On the #3372 compaction path the offset can instead land inside the old buffer and read another mesh's vertices.
- **Related**: #5187, #3372, #6608. EXT-D6 checked the distant-LOD paths and found no similar gap there.
- **Suggested Fix**: apply one residency predicate to both staging paths, after the rebuild step in `app_frame.rs` (residency can change there): drop patch slots whose `base_mesh` is not resident from the staged compute **and** mask their patch draws (gating `record()` alone would leave the draw showing stale vertices), and skip non-resident cells in ground-cover collection. Add pins beside `skin_dispatch_collection_skips_non_resident_geometry`.
- **Orchestrator check**: Traced independently, including the exact buffer sizing, the absence of any robustness feature, the rebuild callers, the staged-frame path and the whole ground-cover site (Dim 3 did not report it; Dim 2 had checked only its CPU side). Not reproduced on a GPU. An interior-to-exterior door transition under `BYRO_VALIDATION=1` with GPU-assisted validation would settle it.

### EXT-D5-2026-11-30-01: The time-varying wind gust is multiplied by session time in the water scroll, so the surface pattern sloshes faster the longer the session runs
- **Severity**: HIGH
- **Dimension**: Water translation (WATAL)
- **Location**: `crates/physics/src/water.rs:631-657` (`weather_wave_adjustment`); `crates/core/src/ecs/components/water.rs:572-581` (`weather_wind`) and `:818-902` (`wave_scrolls`); `crates/renderer/shaders/water.frag:257` and `:301` (`... - scroll * time`); `crates/renderer/shaders/water.vert:145-158`
- **Status**: NEW. The mechanism predates the window; `63630335a` rescaled it inside the window without removing it.
- **Description**: `weather_wave_adjustment` folds `speed + gust_amplitude * sin(2*pi*f*t)` into the weather scroll. `weather_wind` decodes strength from that vector's instantaneous length (`len / K / MAX_WIND_SPEED`, clamped), so the gust survives intact. `wave_scrolls` turns it into a per-layer UV velocity `S(t)`: the wind-driven arm uses `drift = 2.1 + 24.15*wind(t)`; the authored/flowing arm adds `24.15*wind(t)` of the damped scroll. The host uploads `S(t)` with `timing[0] = TotalTime`, and the shader treats it as a constant velocity: `offset = S(t) * t`. The real pattern velocity is `S(t) + t * S'(t)`, and the second term grows linearly with uptime. `TotalTime` only accumulates (`byroredux/src/app_events.rs:1693`). `WindField::from_weather_byte` gives a non-zero gust for every non-zero WTHR wind byte (`amplitude = speed*(0.25+0.55n)`, 0.15-0.6 Hz; `crates/core/src/ecs/components/groundcover.rs:662-670`), so steady weather is affected.
- **Evidence**: The audit re-implemented the four HEAD formulas in a throwaway script (not kept) and differentiated `drift(t)*t` over one gust period. The layer UV scale cancels in world units. Calm water, wind byte 25 (the Skyrim.esm WTHR median):

  | Uptime | Intended mean | Actual pattern velocity range |
  |---|---|---|
  | 0 s | 4.5 BU/s | +2 to +9 BU/s |
  | 60 s | 4.5 BU/s | -52 to +59 BU/s |
  | 600 s | 4.5 BU/s | -522 to +533 BU/s |
  | 3600 s | 4.5 BU/s | -3158 to +3165 BU/s |

  At byte 50 (FNV median) and 600 s the range is about +/-1520 BU/s; at byte 115 (FO4 median), about +/-7230 BU/s. Damped rivers at byte 25 and 600 s: +/-185 BU/s against an intended 0.8. These figures use freqScale 1; EXT-D5-2026-11-30-02 rescales the textured path by `0.6 / wave_frequency`. WTHR wind byte > 0: 65/84 Skyrim.esm, 59/63 FalloutNV.esm, 58/71 Fallout4.esm.

  The same `t` factor applies to any other change of wind. In a WTHR cross-fade the wind is lerped and truncated to a `u8` (`byroredux/src/systems/weather.rs:962-971`, applied at `:1019-1020`). Each one-byte step moves a calm pattern by about 0.095 BU/s * t, roughly 57 BU in one frame at 10 minutes.

  The vertex ripple has the same shape: `phase = k*x - t * frequency * waveRate(t) * 2*pi`, where `waveRate = |S(t)| / default`. It applies only while the rate sits inside its 0.25-4 clamp, e.g. calm water on the default 1/256 scale; on Skyrim's much finer scales the rate is usually pinned at the minimum. The CPU crest sampler (`crates/physics/src/water.rs:597-624`) reads the same `wave_scrolls`, so it shares this. The swell does not: its angular frequency is constant and only its amplitude follows the gust.
- **Why guards miss it**: every WindField in `byroredux/src/render/water_wave_params_tests.rs` that checks scroll values has `gust_amplitude: 0.0` (`:377`, `:428`, `:667`), and the core tests call `wave_scrolls(.., 0.0)` with a fixed weather scroll. All check `S` and never `S*t` across two times.
- **Impact**: in any exterior with non-zero WTHR wind, on every game, the water normal pattern swings back and forth at the gust period (about 2-6 s), with an amplitude that grows without bound with session length. After a few minutes it is far above the authored or intended drift. Weather transitions add jumps. Whether this reads on screen as sliding, strobing or noise was not verified on GPU.
- **Related**: #6939 (same `speed(t) * session time` pattern, fixed for the cloud deck by host integration); #4930 and `04983e906` (bounded phases for flow maps and per-fragment river current; the uniform scroll was deliberately left on the unbounded term as "it shears nothing", which holds spatially but not when `S` varies in time). `AUDIT_RENDERER_2026-09-27.md:1043` notes only the unbounded wave time term, not a time-varying rate. No recorded decision in `watal.md`; closed-issue searches (gust / water scroll / uptime) returned #5354, #4729 and #3207, none about this.
- **Age**: the gust entered the uploaded water scroll with `73896726f` (2026-08-19; it added `mat.scroll_a + weather_scroll`, later consolidated by `373590380`). `4f2596bf6` (2026-10-26) built the calm arm on the instantaneous wind magnitude. `63630335a` (2026-11-16) kept both and converted the authored/flowing arm to world units. That lowers the swing on fine-scale layers compared with the raw-UV addition, but leaves the mechanism.
- **Suggested Fix**: integrate wind drift distance on the host (`D += drift(t)*dt`, one undamped and one damped, per heading) and upload per-layer UV offsets, as #6939 did for clouds. Keep only the time-constant authored/flow scroll on `scroll * time`, and treat the vertex ripple rate the same way. Add a guard that compares the effective offset at two nearby late times with a non-zero gust. Removing only the gust from the scroll would still leave the transition jumps.
- **Tier Violated**: n/a
- **Game Affected**: all (Oblivion, FO3, FNV, Skyrim, FO4, FO76, Starfield wherever a WTHR wind byte is non-zero)
- **Orchestrator check**: Traced `weather_wave_adjustment` -> `wave_scrolls` -> `GpuWaterParams { timing, scroll }` -> `water.frag` `- scroll * time`. Recomputed the byte-25 case from the HEAD constants: mean 4.47 BU/s, gust 0.194 Hz, about -521 to +531 BU/s at 600 s, which matches the table. Not seen on screen.

### EXT-D6-2026-11-30-01: A refused Oblivion tree-card upload releases the billboard atlas that the whole ring owns
- **Severity**: HIGH (rubric: GPU resource lifetime affecting rendering correctness; the trigger is narrow, see below)
- **Dimension**: Distant LOD and trees
- **Location**: `byroredux/src/cell_loader/tree_lod.rs:686-696` (`spawn_tree_lod_mesh` error arm);
  `byroredux/src/cell_loader/tree_lod_legacy.rs:643-648` (caller), `:345-349` and `:683-688` (ring ownership and release)
- **Status**: NEW (introduced by 510e7dc4d; no match in open issues, closed-issue search, or docs/audits)
- **Tier Violated**: n/a
- **Game Affected**: Oblivion
- **Description**: `spawn_tree_lod_mesh` was made `pub(super)` and shared. On a failed upload it releases `atlas`, on
  the contract that "the atlas refcount taken by the caller is released". The Skyrim caller takes one reference per
  quad (`resolve_texture`, tree_lod.rs:656). The Oblivion caller takes none: it passes the ring's single
  `register_rgba` handle (`ref_count: 1`) and zeroes `block.texture_handle` only on success.
- **Evidence**:
  ```rust
  // tree_lod.rs, Err arm
  let textures: Vec<u32> = (atlas != 0).then_some(atlas).into_iter().collect();
  release_lod_gpu_resources(ctx, &[], &textures);
  // tree_lod_legacy.rs, Oblivion arm: no acquire before this call
  let mut block = spawn_tree_lod_mesh(world, ctx, &mesh, atlas_handle, Some(name), &path, 0)?;
  block.texture_handle = 0;
  ```
  `drop_textures` takes the count from 1 to 0, frees the image and redirects the bindless slot to the fallback
  (release.rs:35-82). `ring.atlas` stays `Some(Some(..))` and is only rebuilt after `drain()`.
- **Trigger conditions**: any `Err` from `upload_scene_mesh_global_only` on this path. That is the prop-tier pool
  refusal (the case LodLoadGate exists for: `gate.admit` sees admission open, this upload crosses the ceiling) or
  mesh-slot overflow. The ring only draws when its 7-cell reach exceeds what is resident (reduced `--radius`). The audit did
  not measure whether vanilla Oblivion can fill the pool at such a radius.
- **Impact**: every resident Oblivion tree card, and every one built after the pool reopens, samples the fallback
  texture until the worldspace is torn down. A second refusal and the final `release_legacy_tree_atlas` release a
  dead handle (warning only; slots are never recycled, so no other texture is hit).
- **Related**: #6092 / #6955 (starvation retry assumes a refusal has no side effect).
- **Suggested Fix**: do not release textures inside `spawn_tree_lod_mesh`; have the Skyrim caller release its own
  per-quad reference on `None`. Add a guard that the legacy path never releases the ring's handle.
- **Orchestrator check**: Confirmed the error arm of `spawn_tree_lod_mesh` and that the Oblivion caller takes no reference of its own. Not reproduced.

### EXT-D6-2026-11-30-02: A `.dtl` file name with level 0 or a negative level panics the engine
- **Severity**: HIGH (rubric: untrusted-input reader that panics)
- **Dimension**: Distant LOD and trees
- **Location**: `byroredux/src/cell_loader/tree_lod_legacy.rs:274-285` (`parse_dtl_name`), `:332-334`
  (`wanted_dtl_quads`); `byroredux/src/cell_loader/lod_bands.rs:277-281` (`quad_min_chebyshev`)
- **Status**: NEW
- **Tier Violated**: n/a
- **Game Affected**: FO3 and FNV (shared `GameKind::Fallout3NV`), with mod or corrupt archives
- **Description**: `parse_dtl_name` accepts any `i32` level from an archive name table. `quad_min_chebyshev` calls
  `player.0.clamp(qx, qx + level - 1)`. `Ord::clamp` asserts `min <= max` in every build profile, so `level <= 0`
  panics. The sibling parsers restrict the level: `parse_legacy_lod_quad_name` to `4|8|16|32`
  (legacy_lod_index.rs), `parse_tree_quad_name` to 4.
- **Evidence**: `let level = parts.next()?.strip_prefix("level")?.parse::<i32>().ok()?;` with no range check, then
  `.filter(|&&(level, qx, qy, _)| quad_min_chebyshev(qx, qy, level, player) <= range)`.
  An archive with `meshes\landscape\lod\wasteland\trees\wasteland.level0.x0.y0.dtl` reaches it when
  `range (10) > radius_unload`. At the default radius the early return at `:329` hides it.
- **Impact**: process panic on the main thread during exterior streaming. A very large level also overflows
  `qx + level` (panic in dev; in release it wraps and can trip the same assert).
- **Related**: #6678 (the bounds work covered the payload parsers, not the name).
- **Suggested Fix**: accept only 4, 8, 16 and 32 in `parse_dtl_name`, and bound the coordinates; add the rejected
  names to `dtl_file_names_parse_with_negative_coordinates`. A unit test calling
  `wanted_dtl_quads(&[(0, 0, 0, String::new())], (0, 0), 10, 3, &HashSet::new())` settles it.
- **Orchestrator check**: Confirmed: `parse_dtl_name` has no range check and `quad_min_chebyshev` calls `clamp(qx, qx + level - 1)`.

### EXT-D4-2026-11-30-01: The rain overlay multiplies session time by the live wind, so rain runs backwards or races during a weather cross-fade
- **Severity**: MEDIUM (visual artifact)
- **Dimension**: Sky, weather, sun
- **Location**: `crates/renderer/shaders/composite.frag:691-702` (rain), `:720-721` (snow, X only), `:737-738` (lightning, same form); time source `byroredux/src/render/sky.rs:268`
- **Status**: NEW (no open or closed issue found for rain overlay, precipitation + session time; no earlier report in `docs/audits/`)
- **Tier Violated**: n/a
- **Game Affected**: all games with rain weathers
- **Description**: `rain_grid` is offset by `time * (0.42 + wind_speed * 0.8)` vertically and `wind.x * time * (0.11 + wind_speed * 0.23)` horizontally. `time` is `TotalTime`, seconds since the session started. `wind_speed` is lerped every frame through a WTHR cross-fade (`lerp_weather_sky`, `byroredux/src/systems/weather.rs`). The apparent fall speed is therefore `v(speed) + time * 0.8 * dspeed/dt`. This is the #6939 defect (current wind times session time), fixed for the deck but present here. `d9d11dc34` introduced the vertical form: before it, the vertical term went into `rain_y`, which nothing read (`git show d9d11dc34^:crates/renderer/shaders/composite.frag`), and only a horizontal term inside `fract` carried the product. That commit moved the whole grid.
- **Evidence**:
  ```glsl
  float time = params.weather_params.w;
  float wind_speed = params.weather_wind.y;
  vec2 rain_grid = uv * vec2(150.0, 90.0)
      - vec2(wind.x * time * (0.11 + wind_speed * 0.23),
             time * (0.42 + wind_speed * 0.8));
  ```
  Worked case: 8 s fade, normalised wind falling by 0.2, 30 minutes into the session. The extra term is 1800 x 0.8 x (-0.2/8) = -36 cells/s against a steady speed of about 0.6. `fragUV` (0,0) is top-left (`composite.vert`), so the streaks move up the 90-row grid at about 35 cells/s while precipitation is still fading. A rising wind makes them race down at the same rate. For a change of 0.2, any session longer than a few tens of seconds is enough to reverse the direction.
  Lightning: `burst_id = floor(time * burst_rate)` with `burst_rate` from the lerped thunder value sweeps hundreds of burst ids per second during a late-session fade into a storm. Flashes then become per-frame picks instead of timed bursts. How visible that is was not judged.
- **Impact**: while it rains, every cross-fade that changes wind speed (weather or region change, #6725 re-applies with the 8 s fade) shows rain at a speed and direction set by session length. A forced snap only reshuffles one frame.
- **Related**: #6939 (CLOSED, the deck). Separate observation, not part of this finding: the steady speed is only 0.42-1.22 cells/s on a 90-row grid, about 74-214 s to cross the screen. Worth a look when this is fixed; it was not judged on screen.
- **Suggested Fix**: integrate the rain, snow and burst phases on the host (next to `advance_deck_drift`) and pass the accumulated phase to the shader. Add a source pin that rejects `time * (...wind_speed...)` in `weather_precipitation`.
- **Orchestrator check**: Confirmed the shader expression in `composite.frag`. The speed figures are the agent's arithmetic. Not seen on screen.

### EXT-D5-2026-11-30-02: `wave_frequency` scales only the position term of the textured normal sample, so the world-unit scroll contract holds only at 0.6, and 0.0 collapses the sample
- **Severity**: MEDIUM
- **Dimension**: Water translation (WATAL)
- **Location**: `crates/renderer/shaders/water.frag:667` (`freqScale = push.misc.y / DEFAULT_WATER_WAVE_FREQUENCY`, no floor) and `:300-301` (`uv = uvBase * scale * freqScale - o + uvOffset - scroll * time`); `byroredux/src/env_translate/water.rs:243` (copied verbatim); decode `crates/plugin/src/esm/records/misc/water.rs:890` (Skyrim) and `:1115` (FO4), both offset 80; `:454-455` (FO3/FNV, `decode_legacy_head` offset 12, not overwritten by `apply_fo3nv_tail`)
- **Status**: NEW. The shader line dates from #2240 / #2496. The contract it breaks was introduced in the window by `16444d675` and `63630335a`. Shared with /audit-renderer.
- **Description**: the new rule is "every layer rides the current at the current's own world speed" (`compose_flow_scrolls`), and wind drift is likewise converted as `BU/s * |uv_scale|`. On the textured path the spatial frequency is `scale * freqScale` while the time term is unscaled, so world speed is `intended * 0.6 / wave_frequency`. The procedural path is unaffected (it applies `freqScale` after `- scroll*time`). At `wave_frequency == 0` the textured UV has no position term at all, so every fragment samples the same texel. The procedural path also collapses to one constant value.
- **Evidence** (audit census of WATR DNAM/DATA at the offset each decoder uses: 80 for Skyrim and FO4, 12 for FO3/FNV):
  - Skyrim.esm: 15 of 34 records at 0.85 (patterns at 71% of intended, including `DefaultWater` and the `RiverWaterFlow*` records, the White River fixture's family), 13 at 0.0, 6 at 0.6. Fallout4.esm: 36 of 42 at 0.85.
  - FalloutNV.esm: 55 of 78 at 1.0 (60% of intended), 21 at 0.25 (2.4x faster), 2 at 0.5; 72 records both name an `NNAM` texture and differ from 0.6. Fallout3.esm: 46 of 53 at 1.0, 6 at 0.25 (including `Potomac` and `DefaultWater`), 1 at 0.5; 48 textured and off 0.6.
  - Of the 13 Skyrim zeros, `DefaultCreekWater` has force 1.0 (`wave_amplitude` 1.0, so `ampScale` is at least 20). It is therefore one strongly scaled normal over the whole surface. `Skyrim.esm` uses it through 5 CELL `XCWT` and 35 placed-activator references. The other zero records inspected have force 0, which makes `ampScale` 0, so the textured normal is flat whatever `freqScale` is.
  - The guard that pins per-layer conversion divides the CPU scroll by `uv_scale` and never includes `freqScale`.
- **Impact**: flow and wind pattern speeds on the textured path differ from the intended world speed (and from the physics current) on most Skyrim, FO4, FO3 and FNV water types. `DefaultCreekWater` loses all spatial ripple detail and can show one tilted mirror normal that changes over time. The arithmetic is certain; the visual result was not captured.
- **Related**: #2240, #2496, #2872; EXT-D5-2026-11-30-01. `AUDIT_RENDERER_2026-08-07` REN-D10-NEW-01 said it had not checked what vanilla authors for `wave_frequency`. #6844 (FO4 shallow creeks) has a different symptom and was not linked.
- **Suggested Fix**: apply the same factor to the time term (or divide it out of the contract), and treat a non-positive authored velocity as "no temporal motion" rather than a zero spatial tiling multiplier (floor `freqScale`, or keep spatial density separate from the displacement velocity).
- **Tier Violated**: n/a
- **Game Affected**: Skyrim, FO4, FO3, FNV
- **Orchestrator check**: Confirmed the textured-path UV expression in `water.frag`. The WATR census is the agent's.

### EXT-D6-2026-11-30-03: DCworld09's level-4 and level-8 `.dtl` files are both drawn, doubling 158 trees
- **Severity**: MEDIUM
- **Dimension**: Distant LOD and trees
- **Location**: `byroredux/src/cell_loader/tree_lod_legacy.rs:322-341` (`wanted_dtl_quads`), `:244-261`
  (`dtl_placement_groups`)
- **Status**: NEW (AUDIT_FO3_2026-10-03 noted the L4/L8 overlap for DCworld09's object blocks, not its trees)
- **Tier Violated**: n/a
- **Game Affected**: FO3
- **Description**: the `.dtl` ring wants every file in range that is not wholly resident. It has no level partition,
  leftover prune or REFR de-duplication, unlike the object and terrain rings (`select_authored_lod_quads_refining`).
- **Evidence** (census of the shipped FO3 archives): 108 unique `.dtl` quads; only `dcworld09` mixes levels (4 at
  level 4, 4 at level 8) and has 6 overlapping footprint pairs; every other worldspace has 0. All 163 level-4 records
  name a REFR that also appears in a level-8 file; 158 of those are within 1 unit of the same position (the other 5
  differ). 183 of the 184 resolved DCworld09 REFRs sit on `Landscape\Trees\TreeDead02/03/04.NIF` STATs, so they
  draw. DCworld09's PNAM is 0xFFC4 (LOD-inherit bit 0x02 clear), so it uses its own files.
- **Trigger conditions**: DCworld09 with `radius_unload < 10` (about `--radius` 8 or less). Nothing at the default.
- **Impact**: 158 coincident `_lod_flat.nif` instances (z-fighting, double alpha coverage, double pool use).
  `find_overlaps(&tree_keys)` would report them, but no gate profile visits DCworld09. Not visually confirmed.
- **Related**: #5387 (same leftover-generation class on `blocks\`), #7431, #6638.
- **Suggested Fix**: partition the `.dtl` file set by footprint at the EXAL step (for this data, drop a finer file
  that a coarser one covers), or de-duplicate by REFR FormID across the wanted units. Which level the original
  loads is not established, so record the choice.
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D7-2026-11-30-01: The FO3 MegatonWorld seam exemption passes any number of dirty pairs that sort after the Megaton pair
- **Severity**: MEDIUM
- **Dimension**: Acceptance gates and harness
- **Location**: `docs/smoke-tests/m-exteriors.sh:76-90` (`fo3_known_megaton_seams`), self-test `:218-234`; producer `byroredux/src/streaming_helpers.rs:571-609`, `byroredux/src/cell_loader/terrain_seam.rs:158-178`
- **Status**: NEW (introduced by 2225fb19a, Fix #6500, after the baseline; #6500 is closed)
- **Description**: The exemption checks only that `first_dirty_pair` lies in x -2..1, y -8..-5, that `pairs_dirty >= 1`, and that `height_mismatch_vertices <= 33 * pairs_dirty`. The last condition is always true for engine output: each dirty pair adds at most 33 mismatches (`check_seam` loops over `0..GRID`) and the total is the sum over dirty pairs. So the only real test is the position of the lexicographically smallest pair. The measured run has `first_dirty_pair=0,-8/0,-7`, which is present every run because it is authored data. Any new dirty pair that sorts after it (every pair with ax >= 1, which includes Wasteland-inherited ground to the east, the direction the boundary run travels per AUDIT_RUNTIME_2026-10-27 RT-4, and the ax = 0 pairs above it) is exempted with it. The function comment says "A seam anywhere else in FO3 (a Wasteland pair, a cell outside the footprint), a mismatch count no whole edges can explain ... still hard-fails"; that is false. The self-test's reject rows all put the foreign pair first, so they cannot see this. The #6500 investigation comment itself said a per-pair exemption for several pairs "would need the full pair list".
- **Evidence**: the function extracted from the script and called directly: `fo3 5 160 0,-8/0,-7` -> exempt; `fo3 9 292 0,-8/0,-7` -> exempt; `fo3 40 1320 0,-8/0,-7` -> exempt. The FO4 twin pins `pairs_dirty == 1`, 3 vertices and the pair, so it has no such hole.
- **Impact**: the `fo3 boundary` terrain-seam gate cannot fail on a new loader or Use-Land-Data seam regression in most of the traversal, while printing `PASS terrain seams (MegatonWorld's authored own-LAND seams, #6500)`.
- **Related**: #6500, #6458, #3306.
- **Suggested Fix**: have `terrain-seams:` print every dirty pair (or a count of dirty pairs outside a given rectangle) and require all of them inside the footprint. As a stopgap, pin the measured tuple as FO4 does (5 pairs, 160 vertices, `0,-8/0,-7`) and add a self-test reject row with that first pair and extra pairs.
- **Tier Violated**: n/a
- **Game Affected**: FO3
- **Orchestrator check**: Reproduced under bash with the extracted function: `fo3 40 1320 0,-8/0,-7` returns exempt.

### EXT-D7-2026-11-30-02: `w2-dynamic-water.sh` hold phase passes when the floating bodies leave the water
- **Severity**: MEDIUM
- **Dimension**: Acceptance gates and harness
- **Location**: `docs/smoke-tests/w2-dynamic-water.sh:156-166` (`in_band`), `:177-196` (observe loop), `:106-107` (sample filter); `crates/physics/src/water.rs:1456-1486`, `byroredux/src/commands/water.rs:293-305`
- **Status**: NEW
- **Description**: `SAMPLE_BODIES` keeps only rows whose `material=` is the fixture WATR. When a wet body leaves every volume (or goes dry inside the hysteresis band), physics writes `WaterContact::default()`, so `water.contacts` prints `material=none` and the row drops out of the sample; a despawned body drops out too. The observe loop calls `in_band` but never re-checks `count >= W2_MIN_BODIES` (the settle loop at :167 does). `in_band` on an empty list returns success: the here-string yields one blank line, which is skipped, and `ok` stays 1. The remaining check, `SAMPLE_AWAKE <= wet`, passes when the lost body has gone to sleep (or, with both lost, when nothing is awake).
- **Evidence**: `in_band` extracted from the script with `SAMPLE_BODIES=""` under `set -euo pipefail` reports "in band".
- **Impact**: after the first settle, a body that is launched out, falls through the bed out of the volume, or loses its contact still yields "PASS the bodies held the equilibrium across N samples over 60s", which is the "no sinking, no launch" claim the section is named for. A body that sinks while keeping its contact is still caught by the depth bound.
- **Related**: WATAL dynamic-body gate.
- **Suggested Fix**: in the observe loop require `wet >= W2_MIN_BODIES` (better: the same entity ids that passed the settle) on every sample.
- **Tier Violated**: n/a
- **Game Affected**: FNV (the only W2 fixture)
- **Orchestrator check**: Confirmed by reading: the hold loop never rechecks `W2_MIN_BODIES`.

### EXT-D7-2026-11-30-03: A failed `--screenshot` exits 0; `fog-grid-seam.sh` then passes without comparing, and the ground-cover eval accepts the previous run's PNG
- **Severity**: MEDIUM
- **Dimension**: Acceptance gates and harness
- **Location**: `byroredux/src/app_events.rs:555-591` (bridge claimed / write failed / timeout are `eprintln!` only); `docs/smoke-tests/fog-grid-seam.sh:46-62` and `:130-153`; `scripts/renderer-eval-groundcover.sh:121-147`
- **Status**: NEW
- **Description**: The engine finishes the bench and exits normally when the CLI screenshot is skipped, times out, or cannot be written (`advance_screenshot_request` returns `false`; no exit code is set on those paths in that function or its caller). Two harnesses do not fully defend against that:
  1. `fog-grid-seam.sh` `capture()` checks only the exit status (`exterior-shafts.sh` also checks `[[ -s png ]]`). The analysis does `if not (out / f"{label}_far.png").exists(): continue` with `worst = 0.0`, so if the `far` capture produces no PNG for a title, that title is silently dropped; if that happens for every title run, the script prints "worst distant-region delta ... 0.00 levels" and exits 0. This is the "0.00 pass" the contract checker names, closed there only for the no-data path. (A missing `a` or `b` PNG does fail, in `load`.)
  2. `renderer-eval-groundcover.sh` writes to a persistent default directory (`target/renderer-eval-groundcover`), never removes `${png}` before launching, and only checks `[[ ! -s "${png}" ]]`. A run whose screenshot fails keeps the earlier PNG, hashes it into the new manifest row beside the new `bench:` / `groundcover:` telemetry (both printed before the screenshot step), and runs the washout check on the old pixels. A self-hosted CI checkout normally cleans untracked files, so the exposure is mainly local re-runs.
- **Evidence**: code paths above. Not reproduced at runtime (needs a GPU run with a failed capture).
- **Impact**: a gate verdict, or a reference manifest row, that was not measured from this run's pixels.
- **Related**: #4482, #4509 (telemetry half already hardened). The skill calls fog verdicts renderer-owned; this is capture handling, so it is filed here.
- **Suggested Fix**: `rm -f` the target PNG before each capture and require `-s` after it in both scripts; make a missing `far` frame a failure. Optionally exit non-zero when a requested `--screenshot` is not written.
- **Tier Violated**: n/a
- **Game Affected**: FNV, Skyrim SE
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D1-2026-11-30-01: Releasing a forced weather indoors leaves `weather.source=forced weather=none`
- **Severity**: LOW
- **Dimension**: EXAL boundary discipline
- **Location**: `byroredux/src/scene/world_setup.rs:315-330` (`install_environment`), `:459-497` (`apply_forced_weather_in_interior`); `byroredux/src/commands/env_health.rs:516-519` (`weather_source_line`)
- **Status**: NEW
- **Tier Violated**: n/a (diagnostic record only; nothing canonical or rendered is wrong)
- **Game Affected**: all
- **Description**: `install_environment` overwrites the recorded source with class `Forced` while a force is in effect. The non-Show-Sky interior re-apply passes `installed.source` back in as the record chain's source. When the force is later released, `forced_in_effect` is false, so the funnel stores that passed-in value, which is still the `Forced` record written by the earlier forced install. The original class, region, priority and override bit are lost.
- **Evidence**: Sequence in an interior. (1) Force: `source = if forced_in_effect { class: Forced, .. } else { source }` stores `Forced`. (2) Release: `:459` reads `installed`, `:492` passes `installed.source` (class `Forced`); `forced_in_effect` is false, so `Forced` is stored with `forced_weather: None`. (3) `weather_source_line` selects `Class::Forced => installed.forced_weather`, so it prints `env: weather.source=forced weather=none ...` while the installed weather is `installed.default_weather`. The same happens when the force began outdoors and is released after walking in, and on the Show-Sky fallback when `apply_show_sky_interior_climate` returns false. The exterior path is correct because it takes `AppliedWeather.source`, which is never overwritten with `Forced`. The only other writer of `.source` is the exterior diagnostic branch (`:953-958`). `weather_source_line_names_the_deciding_record` builds records by hand and never runs the release sequence.
- **Impact**: VLM-REG-011 (`env.health` names the weather in effect) is broken until the next exterior or region-pick install. A capture or an A3/A4-style gate reading the line would report a force that no longer holds.
- **Related**: #6309, #6406 (closed; the interior re-apply path), #6725.
- **Suggested Fix**: Keep the record chain's own `WeatherSource` in `InstalledOutdoorEnvironment` and derive the `Forced` class at print time from `forced_weather` (when it resolves). Add a force-then-release interior test of the recorded source.
- **Orchestrator check**: Confirmed by reading `install_environment`, `apply_forced_weather_in_interior` and `weather_source_line`.

### EXT-D1-2026-11-30-02: The exterior bootstrap resolves region weather with authored GLOB values even when live globals exist
- **Severity**: LOW
- **Dimension**: EXAL boundary discipline
- **Location**: `byroredux/src/cell_loader/exterior/worldspace.rs:329-347`; compare `byroredux/src/scene/world_setup.rs:908-933` (`apply_cell_weather`); caller `byroredux/src/app_step.rs:1582` (door walk), also `byroredux/src/save_io/live_load.rs:296`
- **Status**: NEW
- **Tier Violated**: n/a (one boundary function, but its two call sites feed it different inputs)
- **Game Affected**: FNV and FO3 vanilla data; any mod using region-row globals
- **Description**: `build_exterior_world_context` calls `resolve_cell_weather` with `record_index.globals` and `None` for the cell's `XCCM`. The comment says "the scripting `Globals` table is not seeded yet at this point". That holds only for the first boot. On an interior to exterior door walk the `Globals` resource already exists with runtime values (`ensure_globals_resource` inserts it once and keeps mutations). The first `step_streaming` then re-resolves with the live table. If a covering row's global differs from its authored value, the two choices differ.
- **Evidence**: A read-only scan of the vanilla masters (throwaway script, not kept; `RDWT` rows with a non-zero global): FalloutNV.esm has 4 of 35 (`VStoryEventHooverDamBattleStarted` authored 0, `VNight` authored 0, `MegatonNormalWeatherChance` 100, `MegatonDestroyedWeatherChance` 0); Fallout3.esm has 2 of 15 (the Megaton pair); Skyrim.esm 0 of 175; Fallout4.esm 0 of 66. ObScript can write globals (`crates/scripting/src/obscript_quests.rs`, `CMD_SET_GLOBAL`). Path: bootstrap installs the authored-global pick (a cross-fade is armed, because a `WeatherDataRes` already exists), then the next `apply_cell_weather` sees a different `next.weather` and calls `apply_environment`. That calls `collapse_weather_transition`, which promotes the unseen authored target at once, and starts a new 8 s fade to the live-global pick.
- **Impact**: By the code path, a door exit in an affected region after the global has changed jumps to the authored weather and then fades back over 8 s. It corrects itself and happens once per exterior session start. Not observed at runtime, and the audit did not check which vanilla scripts write these four globals. The omitted `XCCM` has the same shape (the bootstrap installs the climate or region pick, then fades), but the PRD census found no exterior `XCCM` on Oblivion / FO3 / FNV, so that half is mod-only.
- **Related**: VLM-REG-005, VLM-REG-007; #6725.
- **Suggested Fix**: Resolve the bootstrap weather where the `World` is available (or pass the live `Globals` snapshot into `build_exterior_world_context`), falling back to authored values only when the resource is absent. Pass the centre cell's `climate_override` too, and correct the comment.
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D1-2026-11-30-03: The save-registry reason for `CloudSimState` still says it is seeded at [0,0]
- **Severity**: LOW (doc rot)
- **Dimension**: EXAL boundary discipline
- **Location**: `byroredux/src/save_io/registry_completeness_tests.rs:982`; code `byroredux/src/scene/world_setup.rs:39-65`
- **Status**: NEW
- **Tier Violated**: n/a
- **Game Affected**: all
- **Description**: `d9d11dc34` replaced `init_resource::<CloudSimState>()` with `init_cloud_sim`, which seeds `deck_drift_m` from a random per-session seed (or `BYRO_CLOUD_SEED`). The allowlist justification still says "seeded at [0,0] only when absent" and that a fresh session or save/load round trip "resets it to [0,0]". The `scroll` lanes start at zero; the deck drift does not.
- **Evidence**: the allowlist string at `:982` against `cloud_sim_from_seed` (`deck_drift_m: [coordinate(seed), coordinate(seed + 0x9e37...)]`). `docs/engine/skyal.md` (about line 426) does document the seed.
- **Impact**: The recorded reason for not saving the resource describes behaviour that no longer exists. A save load in a fresh process shows a different cloud field; a load within one process keeps the field, since the resource survives.
- **Related**: #3618 (closed: the same justification string was wrong before).
- **Suggested Fix**: Reword the entry: scroll lanes start at zero, the deck drift starts at a per-session seed, and neither is saved.
- **Orchestrator check**: Confirmed: the allowlist string at `registry_completeness_tests.rs:982` still says "seeded at [0,0]".

### EXT-D2-2026-11-30-02: A patch due for its periodic rebuild is removed from the TLAS instead of refit when the build budget is spent
- **Severity**: LOW
- **Dimension**: Terrain, splatting, LTEX/GNAM
- **Tier Violated**: n/a
- **Game Affected**: every game with LAND
- **Location**: `crates/renderer/src/vulkan/acceleration/blas_terrain_patch.rs:97-115` (module doc `:11-17`); admission at `acceleration/tlas.rs:555-560`
- **Status**: NEW
- **Description**: In `plan_patch_blas_ops`, an entry whose content still matches but has reached `refits >= 600` skips the `Refit` arm and competes for the 2-build budget. If the budget is already taken (by reassigned squares in earlier slots, or by other entries coming due), it becomes `Defer`. It then leaves `ready` and the TLAS for that frame, although its BLAS describes the same square at the same addresses and a refit would still be valid. The module doc says every deferred BLAS "still describes another square", which is not true for this case.
- **Evidence**: `Some((built, refits)) if built == now && refits < rebuild_after => Refit, _ if builds < build_budget => Build, _ => Defer`. `a_moved_pool_or_the_refit_limit_forces_a_build` uses a budget of 4, so the over-budget case is untested.
- **Impact**: while moving, a patch's relief (at most about 3 cm) can drop out of RT for a frame or a few. The instance-count change also affects the TLAS update-or-rebuild choice. Any visual effect is probably negligible (not measured).
- **Suggested Fix**: when the content matches and only the refit limit is exceeded, fall back to `Refit` if no build budget remains (assign budget to content mismatches first), and add an over-budget planner case.
- **Orchestrator check**: Confirmed by reading `plan_patch_blas_ops`.

### EXT-D3-2026-11-30-01: Comments and one doc still say a BTXT-only LAND cell has no terrain tile (false since #7149)
- **Severity**: LOW (doc rot)
- **Dimension**: Ground-cover pipeline
- **Location**: `crates/renderer/shaders/groundcover_blade.frag:162-165,227-228`; `crates/renderer/shaders/groundcover_blade.vert:183-184`; `crates/renderer/shaders/include/groundcover_scene.glsl:45-47`; `crates/renderer/src/vulkan/groundcover.rs:102,111`; `byroredux/src/render/groundcover.rs:604-607,768`; `byroredux/src/components/terrain.rs:102-110`; `crates/renderer/src/vulkan/scene_buffer/shader_contract_tests.rs:8426`; `docs/engine/exal-groundcover.md:687-689`
- **Tier Violated**: n/a
- **Game Affected**: n/a (all)
- **Status**: NEW (open issues searched; the only related closed one is #5174, which these comments describe)
- **Description**: `60f92630d` (#7149) made every drawn LAND cell request a terrain tile, BTXT-only cells included (`cell_loader/terrain.rs:1531-1541`). It updated the first `groundcover_scene.glsl` field comment, `terrain-displacement.md` and one place in `exal-groundcover.md`, but left the sites above saying such a cell has no tile, so the `vTerrainBaseIndex` path serves it. The same struct in `groundcover_scene.glsl` now contradicts itself between line 38 and line 47.
- **Evidence**: `groundcover_blade.frag:162-165` "A cell with a base and no ATXT paint has no terrain tile; its blades couple to the base alone"; against `cell_loader/terrain.rs:1531` "#7149 — every drawn LAND cell gets a terrain tile slot, splat layers or not". The commit message states that a tile is now missing only when the table is full, and that the resident set tops out at 729 cells against `MAX_TERRAIN_TILES` = 1024 (`scene_buffer/constants.rs:275`).
- **Impact**: No runtime effect: a BTXT-only tile takes the `baseDiffuseIndex` arm and composes to the base colour. A reader will believe the no-tile arm is the normal BTXT-only path, when it is now a table-full fallback, and could tune or test the wrong arm. `blade_ground_colour_uses_the_shared_terrain_splat_chain` still pins that arm with the old reason.
- **Related**: #7149, #5174; #7486 (open, separate stale `GpuTerrainTile` size text).
- **Suggested Fix**: Restate these sites as "no tile only when the tile table is full"; keep the fallback arm.
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D3-2026-11-30-02: The Bezier bend-carry docs still say the blade rises vertically from the root
- **Severity**: LOW (doc rot)
- **Dimension**: Ground-cover pipeline
- **Location**: `crates/renderer/src/shader_constants_data.rs:679-688` (`GROUNDCOVER_BEZIER_BEND_CARRY_MIN/MAX`); `docs/engine/exal-groundcover.md:1965-1970` (section 12.15, "Geometry (the spikes)")
- **Tier Violated**: n/a
- **Game Affected**: n/a (all)
- **Status**: NEW
- **Description**: `0392c0d1e` gives the control point the root lean at the chord-midpoint share (`rootLean * (leanScale * (CONTROL_FRACTION - bendCarry))`, `groundcover_blade.vert:379-381`), so an undisturbed blade now leaves the ground 4-38 degrees off the up axis. The constant's doc still says a smaller carry "keeps the blade vertical at the root" and gives the offset at parameter t as `t² · bend` at carry 0. Section 12.15 still says the control point "stays over the root along the up axis ... so the blade rises vertically". The commit added a "Root angles" note in section 12.9 only and corrected neither site.
- **Evidence**: the new shader comment says "The control point sets the direction the blade leaves the ground in. It takes the root lean at the chord midpoint's share" (`groundcover_blade.vert:373-378`).
- **Impact**: Someone retuning the carry range from the constant's doc would expect vertical roots. No runtime effect.
- **Related**: skill Dim 3 "Look" bullet (already correct); EXAL section 12.9.
- **Suggested Fix**: Say the carry applies to droop, wind and trampling only, with the root lean always at the midpoint share; add a "superseded by section 12.9 Root angles" pointer at section 12.15.
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D4-2026-11-30-02: The precipitation cross-fade compounds on its own output, finishing in about 1 s of 8 s and depending on frame rate
- **Severity**: LOW. The end value is right and one consumer is affected, only during the fade. It is rated below the "visual artifact" MEDIUM floor for that reason.
- **Dimension**: Sky, weather, sun
- **Location**: `byroredux/src/systems/weather.rs:972-1002`; consumer `byroredux/src/render/water.rs:94-98`
- **Status**: NEW (present since before the baseline: `da21b8de7`, `eb2e2445f`, August; no issue found)
- **Tier Violated**: n/a
- **Game Affected**: all
- **Description**: `weather_precipitation = wd.precipitation + (target - wd.precipitation) * transition_t` is written back into `wd.precipitation` each frame, so the next frame lerps from the previous result, not from the source weather. The remaining gap is the product of `(1 - t_k)` over all frames so far. The sibling fields (`wind_speed`, `grass_dimmer`) are not written back and stay linear.
- **Evidence**:
  ```rust
  wd.precipitation + (tr.target.precipitation - wd.precipitation) * transition_t
  ...
  wd.precipitation = weather_precipitation.clamp(0.0, 1.0);
  ```
  At 60 fps with an 8 s fade, `t_k = k/480`. About half the change is done after 26 frames (0.43 s) and about 98 % after 60 frames (1 s). At 144 fps it is faster in wall time.
- **Impact**: water rain-ripple strength steps in about half a second while the sky, clouds and screen rain ease over 8 s (those read `sky.weather.precipitation`, which is linear).
- **Related**: EXT-D4-2026-11-30-01; the #4481 cross-fade class.
- **Suggested Fix**: do not write the blended value into the source snapshot. Publish it from `SkyParamsRes.weather.precipitation`, or keep a separate live field. Add a mid-fade test (t = 0.5 gives the midpoint at any step count).
- **Orchestrator check**: Confirmed the write-back into `wd.precipitation` in `weather_system`.

### EXT-D4-2026-11-30-03: Two exterior capture harnesses do not pin the new random cloud seed
- **Severity**: LOW (test-gap)
- **Dimension**: Sky, weather, sun
- **Location**: `scripts/renderer-eval-groundcover.sh:129-141` (and the `png_sha256` manifest column, `:108`); `docs/smoke-tests/m-exteriors.sh:488-513`; seed `byroredux/src/scene/world_setup.rs` (`init_cloud_sim`)
- **Status**: NEW
- **Tier Violated**: n/a
- **Game Affected**: all
- **Description**: since `d9d11dc34` each launch starts the cloud deck at a random position unless `BYRO_CLOUD_SEED` is set. `exterior-shafts.sh`, `exterior-shafts-content.sh`, `fog-grid-seam.sh`, `interior-shafts-content.sh`, `scripts/m-light/gates.py` and `baselines.py` set it to 0. These two do not. The ground-cover eval freezes the hour and records a PNG hash, luminance deviation and washed-out verdict per case, but the visible sky and cloud shadows now differ on every run.
- **Evidence**: `rg BYRO_CLOUD_SEED docs/smoke-tests scripts` has no hit in either file. `world_setup.rs` falls back to `RandomState::new().build_hasher().finish()`.
- **Impact**: frames from these two cannot be compared across runs. The `m-exteriors` gates read are thresholds, so a false verdict is possible but none was shown. It was not checked whether the ground-cover PNG hash was stable before the seed change.
- **Related**: `byroredux/tests/golden/shaft_lab_60f.capture` mentions seed 0, but the lab builds its sky through `install_cornell_lighting`, which creates no `CloudSimState`, so that golden is not affected.
- **Suggested Fix**: `export BYRO_CLOUD_SEED="${BYRO_CLOUD_SEED:-0}"` in both and record it with the artifacts.
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D4-2026-11-30-04: Comments say the deck drifts along the dome's `weather_wind.xz`; for weathers with no authored direction it does not
- **Severity**: LOW (doc rot)
- **Dimension**: Sky, weather, sun
- **Location**: `byroredux/src/systems/weather.rs:1107`; `crates/renderer/shaders/include/clouds.glsl:190-193`
- **Status**: NEW
- **Tier Violated**: n/a
- **Game Affected**: Oblivion, FO3, FNV, and any weather with `wind_direction_authored == false`
- **Description**: `d9d11dc34` changed `advance_deck_drift` to take the resolved `wind_direction` (the `WindField` worldspace fallback when unauthored, `weather.rs:1008-1017`). `sky.weather = WeatherSkyState { sunlight_color, ..weather }` (`:1046-1049`) still carries the raw direction, which is `[cos 0, sin 0]` for a zero byte (`env_translate/sky_weather.rs`). So "along the same wind the dome is handed" and "each frame adds the wind direction (`weather_wind.xz`)" are false for those weathers. The only shader reader of `weather_wind.xz` is the rain and snow overlay (`composite.frag:693`), which is screen-space, so no separate visual defect is claimed. `skyal.md` section 2.4 already says it correctly.
- **Evidence**: the lines above.
- **Impact**: misleads the next change to wind packing or to the overlay.
- **Related**: #4729, #6939, EXT-D4-2026-11-30-01.
- **Suggested Fix**: correct both comments (a comment-only GLSL edit still needs the SPIR-V gate), or write the resolved direction into `sky.weather` so all of them agree.
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D5-2026-11-30-03: Distant water ignores the WRLD "No LOD Water" flag, and the default-height change now gives flagged worldspaces wet cells to draw
- **Severity**: LOW
- **Dimension**: Water translation (WATAL)
- **Location**: `byroredux/src/streaming/mod.rs:662-707` (`spawn_lod_water`, no flag check); `byroredux/src/env_translate/lod.rs` (`resolve_distant_water`); `crates/plugin/src/esm/cell/worldspace.rs:26` / `:39` (`NO_LOD_WATER` constants, no consumer; the docblock says no engine code reads `flags`)
- **Status**: NEW as an issue. `AUDIT_FNV_2026-10-09.md:106,318` saw the unread bit and did not file it because "the per-cell builder emits 0 quads ... terrain occludes them or the cells are dry". `8cd684e10` removes the "dry" half of that premise.
- **Description**: the bit is TES4/FO3/FNV `0x10` and TES5/FO4 `0x08`. Distant quads are emitted for every non-resident wet cell, and LAND-less cells always keep their quad.
- **Evidence** (audit census; cells with a placeholder XCLW that now inherit a height, on flagged worlds): FO3 `WashMonTop` 300 (of 832 cells; only 3 author an explicit height), `FFEncounterWorld` 87, `TranquilityLane` 71, `MonumentWorld` 41, `CitadelWorld` 9, `tLandscape` 6; FNV `FFEncounterWorld` 87, `Lucky38World` 1, `WastelandNVmini` 1; FO4 `DiamondCity` 161 (flags 0xD9). These do not set "Use Land Data", so an own-LAND census matches what the loader sees. (`MegatonWorld`, `ParadiseFalls` and Skyrim `WhiterunWorld` are also flagged but inherit parent LAND, which the census did not apply, so no count is given for them.) At the default load radius the small worlds are mostly or wholly resident; `WashMonTop` (832 cells) is the large playable case.
- **Impact**: an authored-off distant water layer is built and drawn. In the sampled worlds the inherited height lies far below the REFR geometry, so visible impact is probably small. Whether `WashMonTop`'s vista shows a sheet at height 0 was not verified. Full-detail water in resident cells is not governed by this bit.
- **Related**: #5243, #5335, #3506, #6046.
- **Suggested Fix**: decode the bit per game at the translate boundary and return `None` from `resolve_distant_water` when set (resolve it up the same `PNAM` chain as `NAM3`/`NAM4` only if the data supports that).
- **Tier Violated**: n/a
- **Game Affected**: FO3, FNV, FO4, Skyrim
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D6-2026-11-30-04: The object moat metric treats a cell as unauthored when any coarser ancestor quad is missing
- **Severity**: LOW (diagnostic / gate blind spot; drawing is correct)
- **Dimension**: Distant LOD and trees
- **Location**: `byroredux/src/streaming_helpers.rs:449-464`; `byroredux/src/cell_loader/lod_bands.rs:436` (the probe)
- **Status**: NEW
- **Tier Violated**: n/a
- **Game Affected**: FO4 (vanilla data shows the gap); FO76 and modded Skyrim by construction
- **Description**: the `unauthored` predicate takes every `false` entry of `lod_object_available`, at any level, and
  excludes its whole footprint. A `false` at level 8, 16 or 32 says only that this level has no file. The object ring
  probes `available(level)` for too-near coarse quads (the coarsen escape), and `false` is cached even though the
  descent then draws authored finer children.
- **Evidence**: `missing.iter().any(|&(level, qx, qy)| cx >= qx && cx < qx + level && ...)`. FO4 Commonwealth: 77 of
  344 level-4 `.bto` have no level-16 `.bto` over them and 97 have no level-32 one (nearest examples (16,-16)..(16,-4)
  and the y=32 row). Skyrim SE Tamriel: 0 of 517 at levels 8 and 16.
- **Impact**: `object_moat_cells`, which `m-exteriors.sh fo4 boundary` hard-fails when nonzero, can read 0 over a
  real gap wherever such an ancestor was probed. By file coverage, the ancestors at the pinned (0,0) pose exist, so I
  do not claim today's pinned run is blind there.
- **Related**: #6637 / #6639 (the gate), #3502.
- **Suggested Fix**: mark a cell unauthored only when no quad at any ladder level covering it is available (or test
  the level-4 key against the archive names, as the `.btt` arm does).
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D6-2026-11-30-05: The `.dlodsettings` lattice origin cannot change any production selection
- **Severity**: LOW (dead path; a test pins an input production cannot produce)
- **Dimension**: Distant LOD and trees
- **Location**: `byroredux/src/cell_loader/legacy_lod_index.rs:79-84` and `:197-201`;
  `byroredux/src/cell_loader/lod_bands.rs:554-564`; `byroredux/src/streaming_helpers.rs:191-206`
- **Status**: NEW
- **Tier Violated**: n/a
- **Game Affected**: FO3, FNV
- **Description**: `lattice_origin` returns `Some` only if every authored object and terrain quad of the worldspace
  satisfies `(q - sw) % level == 0`. The selector's input is one of those two sets, so each level then has exactly
  one residue class. `prune_same_level_overlaps` would pick that class without the origin. When quads do not tile,
  the origin is `None`. So the descriptor read, the field and the extra parameter have no behavioural effect.
- **Evidence**: `the_descriptor_origin_picks_the_lattice_class_the_majority_would_not` passes `Some((0, 0))` for
  `[(8,0,0), (8,4,16), (8,12,16)]`; `tiles()` is false for that set, so `lattice_origin` would return `None`.
  The 0419437ab message ("FNV and FO3 boundary counts are unchanged") fits this.
- **Impact**: none on screen. DLOD-BAND-004 is met only vacuously; the code and skill read as though the descriptor
  picks the lattice.
- **Related**: #6640, #5387, #5520; PRD distant-lod-completion DLOD-BAND-003/-004.
- **Suggested Fix**: either record that the descriptor is a cross-check only and drop the selector parameter, or make
  a PRD decision to use it where the set does not tile (a behaviour change for the seven FO3 worldspaces).
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D6-2026-11-30-06: The billboard packer decodes every TREE billboard at full size before applying the atlas limit
- **Severity**: LOW (hardening; each image is capped, the sum is not)
- **Dimension**: Distant LOD and trees
- **Location**: `byroredux/src/cell_loader/tree_lod_legacy.rs:191-213` (`gather_billboards`), `:150-159`
- **Status**: NEW
- **Tier Violated**: n/a
- **Game Affected**: Oblivion (mod content)
- **Description**: all decoded `Rgba8` images are held in one `Vec` and only then downsampled to 128x128 tiles.
  `Rgba8::decode_dds` caps one image at 8192x8192 (256 MiB, menuxml/src/tex.rs:99-107). Neither the TREE count nor the
  total is capped; the 1,024-species limit is checked after every decode. Records sharing one path decode it again.
- **Impact**: a load order with many large billboards can allocate gigabytes on the main thread. Vanilla sizes were
  not measured.
- **Suggested Fix**: resample each image into its tile (or cap its dimensions via `Rgba8::decoded_len`) as it is
  decoded, and stop at the atlas capacity.
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D7-2026-11-30-04: `m-exteriors.sh` still reads several kinds of missing telemetry as a pass
- **Severity**: LOW
- **Dimension**: Acceptance gates and harness
- **Location**: `docs/smoke-tests/m-exteriors.sh` :1017-1018 (no `lod-coverage:` line), :1044-1045 (`sampled=0`), seam twins around :1099-1103, :1143 (no `spawn-probe:`), :1165 (no `r.health`), :1194 (no `env.health`), :719 with :1265 (`missing_textures=unknown`)
- **Status**: NEW
- **Description**: Each of these is a WARN or INFO that leaves `hard_fail=0`. The excuses ("pre-#2371 binary", "pre-#2736 binary?") cannot apply: the script builds the release engine itself. In boundary mode a missing or unsampled `lod.coverage` also skips the nested absent-family and moat rules. In `static` mode `tex.missing`, `r.health` and `lod.coverage` come after `light.dump` and `water.dump` (the hard-required replies) in one byro-dbg heredoc run with `|| true`, so a session that drops after those passes without them, and the #4508 2x missing-texture gate silently does not run. `spawn-probe:` absent is labelled "FlyCam profile", but `static` and `cycle` pass no `--fly` and load an ESM, so `plan_character_spawn` runs and logs the line (`scene.rs:1088-1102`); its absence (e.g. a `BYROREDUX_EXTERIOR_RUST_LOG` override or a renamed message) disables the EX-04 ground gate. `cycle` and `water` already hard-fail their own health sample counts, and the ground-cover eval fails on missing rows (#4509).
- **Evidence**: branches above. All line formats match the engine today, so nothing is currently vacuous on a complete session.
- **Impact**: a rename or a truncated debug session turns hard gates into warnings under a final "PASS - every installed selected profile passed".
- **Related**: #4509, #4508.
- **Suggested Fix**: make an absent line a HARD FAIL in every mode that issues the command (keeping the INFO only for modes that pass `--fly`).
- **Tier Violated**: n/a
- **Game Affected**: all five profiles
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D7-2026-11-30-05: The smoke README's `m-exteriors.sh` row contradicts the script
- **Severity**: LOW
- **Dimension**: Acceptance gates and harness
- **Location**: `docs/smoke-tests/README.md:418` against `docs/smoke-tests/m-exteriors.sh` (`water` fixtures around :405-480, `all)` arm :1431-1437, seam exemptions :53-90)
- **Status**: NEW (the water sentences predate the baseline, b15b05270; the exemption sentence went stale with 2225fb19a)
- **Description**: The row says (a) `water` mode freezes "W0's two real-data profiles" and "`all water` intentionally runs only those two"; the script has frozen water fixtures for all five games and `all` runs all five (its header says so). (b) The Skyrim water fixture is described as `(2,-10)` RiverWater; the script uses grid `4,-11` and WATR `0x000E717C` at the (5,-10) RiverWaterFlowNE tile. (c) "The one exemption is FO4's known stock crack ... zero tolerance by design"; the FO3 MegatonWorld exemption (#6500) is missing. (d) The row omits the `water_refl` reflection floor (#4543) and the boundary mode's absent-family and moat failures.
- **Evidence**: the cited lines.
- **Impact**: an operator reading the one smoke index expects a two-profile water run and a gate with one exemption.
- **Related**: EXT-D7-2026-11-30-01.
- **Suggested Fix**: rewrite the row's water and seam sentences from the script.
- **Tier Violated**: n/a
- **Game Affected**: FO3, FO4, Oblivion, Skyrim SE
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D7-2026-11-30-06: The exterior matrix and the ground-cover reference captures read the developer's persisted settings
- **Severity**: LOW
- **Dimension**: Acceptance gates and harness
- **Location**: `scripts/renderer-eval-groundcover.sh:131-138`; `docs/smoke-tests/m-exteriors.sh` launch (`env BYRO_DEBUG_PORT=... "$ENGINE_BIN"`); the same omission in `w1`, `w2`, `m34`. Isolation exists in `tsd1-height-census.sh:136` and the three volumetric gates. `byroredux/src/boot/mod.rs:189-232, 471-473`
- **Status**: NEW
- **Description**: None of these sets `BYROREDUX_SETTINGS_PATH`, so the user's settings file applies to bench runs. The ground-cover eval passes no `--upscaler`, and the engine documents that a persisted `render.upscaler` replaces the no-flag default (#4947). `m-exteriors.sh` pins the upscaler (except with `BYROREDUX_EXTERIOR_UPSCALER=default`, whose meaning "the engine's own default (fsr3)" is then not guaranteed), but other persisted `render.*` values still apply to its image, population and cycle-pixel gates. The ground-cover manifest records the bench line (so the upscaler is visible there) but no other setting.
- **Evidence**: grep for `BYROREDUX_SETTINGS_PATH` over these scripts and `lib/fixture.sh` finds only tsd1. Which persisted `render.*` keys change each capture was not enumerated.
- **Impact**: reference captures and gate results can differ between machines or sessions with no code change.
- **Related**: #4947; EXT-D4-2026-11-30-03 (cloud seed, same reproducibility class).
- **Suggested Fix**: export a per-run empty `BYROREDUX_SETTINGS_PATH` under the artifact directory, as tsd1 does.
- **Tier Violated**: n/a
- **Game Affected**: all
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

### EXT-D7-2026-11-30-07: `m-exteriors.sh all cycle` carries Skyrim's forced-weather FormID into the FO4 profile
- **Severity**: LOW
- **Dimension**: Acceptance gates and harness
- **Location**: `docs/smoke-tests/m-exteriors.sh:1354` (set in `skyrim_run`, not `local`), `:576` (used), `:1435-1436` (`skyrim_run` then `fo4_run` in one shell); `byroredux/src/commands/quest.rs:1448-1464`
- **Status**: NEW (e6851f95d)
- **Description**: `CYCLE_FORCE_WEATHER=0x0000081A` stays set after `skyrim_run`, so in `all cycle` the FO4 session sends `weather.force 0x0000081A lock` where a standalone `fo4 cycle` sends `weather.force none lock`. If Fallout4.esm has no WTHR with that ID, the command errors and nothing changes (the script ignores command errors); if it has one, FO4 is silently measured under an unintended locked weather. Which one applies was not checked (needs game data). A caller's environment value also leaks into every profile.
- **Evidence**: shell scoping; `run_selected` calls the functions in the current shell.
- **Impact**: `all cycle` and `fo4 cycle` do not issue the same script.
- **Related**: VLM-REG.
- **Suggested Fix**: declare `local CYCLE_FORCE_WEATHER=none` per profile, or pass it as a `run_profile` input.
- **Tier Violated**: n/a
- **Game Affected**: FO4
- **Orchestrator check**: Not re-checked by the orchestrator; rests on the dimension agent's reading.

## Known-Open Register (what this pass changed)

| Item | Owner doc / issue | This pass |
|---|---|---|
| 11-07 EXT-D3-02 / -03 / -04 (inline literals, unpinned mirrors, width doc) | #6734, #6735, #6736 | **closed**, verified in code |
| Per-fragment root ground colour | #6248 | closed 2026-11-21 after measurement with no shader change; a recorded decision |
| Terrain collider LTEX Havok friction / restitution | #6048 | open, unchanged |
| Full-detail pool refusal retry | #6106 | closed; the retry (`92d72f117`) covers water planes; the pool-too-small-with-resident-LOD limit remains |
| Terrain patches: cost | #7221 | open; TLAS membership shipped; cost not re-measured |
| Stale 224 B `GpuTerrainTile` text | #7486 | open, not re-checked |
| VWD full-model culling | #3307 | open, unchanged |
| REGN incidental spatial emitters | #3301 | open, out of scope |
| FO4 shallow creeks read dry | #6844 | open; nothing read in this window targets it |
| Region-weather ordering rules | #6772, #7425, #7426 | open; `env.health` names the engine choices. The PRD records progress on #7425 / #7426 while both stay open |
| Fog power / height-fog follow-ups | #7428, #6771, #6776, #7148 | open, not changed by anything reviewed here |
| Distant-LOD completion fixes | #6637–#6640, #7431, #7433, #7434, #7491 | present at HEAD; D6-01..03 are defects in the #6638 work, not regressions of a fixed symptom |
| Cloud deck wind × session time | #6939 | fix holds; the same pattern survives in water (D5-01) and rain (D4-01) |
| WATAL open items (water-walking, freezing, Skyrim DNAM tail, FO76 / Starfield scope, wind-angle frames) | watal.md | no change seen |
| Cloud-type taxonomy, noise frequencies, atmosphere LUT; upper plane casts no shadow | skyal.md §2.3–§3 | documented, unchanged |
| Ground-cover Phase 4 RT proxy | exal-groundcover.md §5 | still gated on need |

## Verification notes

- **To settle EXT-D2-2026-11-30-01**: an interior-to-exterior door transition (or `debug load` of an exterior) with `BYRO_VALIDATION=1` plus GPU-assisted validation, expecting an out-of-bounds storage access from `terrain_patch.comp` and the ground-cover scatter. A cheaper check is a temporary log at each staging site for a non-resident base mesh.
- **Cargo checks that would settle others** (not run): EXT-D6-2026-11-30-02 with `wanted_dtl_quads(&[(0, 0, 0, String::new())], (0, 0), 10, 3, &HashSet::new())`; EXT-D2-2026-11-30-02 with a zero-build-budget planner case; EXT-D5-2026-11-30-01 by evaluating `scroll * t` at t = 600 and 600 + dt with `gust_amplitude > 0`.
- **Needs eyes on a frame**: D4-01, D5-01, D5-02, D6-03. D6-03 also needs a DCworld09 run at about `--radius 8` or less; no gate profile visits it.
- **Not ignored, not exercised**: the ignored GPU sky-filter test (including the new grounded-sky case, `cargo test -p byroredux-renderer gpu_filter_preserves_constant_radiance --lib -- --ignored`) was not run.
- **Seen, not filed**: `emit_patch_draws` does a linear search of all draw commands for up to 24 patch slots each exterior frame (cost not measured → `/audit-performance`). A blade whose root faces against a footstep is flattened less since the root tilt (art direction, not judged on screen). Skyrim `MossMotherCavernWorld` authors a 9,999,999 default water height that now spawns planes (no visible effect shown). A partial-form CELL override cannot reset an explicit water height back to default (recorded as intended; none found in the add-on masters scanned). W2's sample filter may count actor contacts (unverified).

## Skill drift (for the next `/audit-sync`)

- **Paths missing**: Dim 1 `app_step/`; Dim 3 `groundcover_translate.rs`, `spawn/authored_cover_colour.rs`, `cell_loader/terrain.rs`; Dim 4 `composite.frag`, `context/frame_params.rs`, `scene/world_setup.rs`; Dim 5 `render/water.rs`, `render/water_wave_params_tests.rs`, `crates/physics/src/water.rs`, `esm/cell/{helpers,index}.rs`, `env_translate/lod.rs`; Dim 6 `streaming/refusal_retry.rs`, `mesh/pool_limits.rs`.
- **Dim 1**: caller list omits `cornell/reference.rs`; the default-weather source scan now also accepts `resolve_cell_weather`; `InstalledOutdoorEnvironment` also records `source`.
- **Dim 2**: `terrain-displacement.md` §7.1 is only the stage 4.1 as-built; §7.2 onward supersede it.
- **Dim 3**: `gcRootCovered` and its guard are described only under Dim 2.
- **Dim 4**: `BYRO_CLOUD_SEED` parses as `u64`, not `u32`; the First-step filters miss some named guards.
- **Dim 5**: `an_absent_xclw_stays_absent` does not pin the XCLW tri-state (the parse tests and `distant_water_honors_the_xclw_tri_state` do); the per-layer world-speed claim holds on the textured path only at `wave_frequency` 0.6.
- **Dim 6**: there are five LOD rings and the eviction guard lists four (`tree_lod_legacy.rs` is unpinned); two named tests are `#[ignore]` real-data tests without saying so; the `.dlodsettings` sentence describes a path with no effect (D6-05).
- **Dim 7**: "a Wasteland pair still fails" is false (D7-01); not every harness runs the shader-artifact check; the capture handling of the renderer-owned volumetric gates needs a named owner.

Next step: `/audit-publish docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (labels `terrain-exterior`, plus `water`, `shaders`, `renderer`, `sync`, `memory`, `safety`, `test-gap`, `doc-rot` as they apply; `game:*` where a finding is title-specific).
