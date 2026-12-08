**HEAD**: 325a9f05f · **Baseline**: [AUDIT_EXTERIOR_2026-11-30.md](AUDIT_EXTERIOR_2026-11-30.md) (HEAD `0c93644fd`) · **Audited**: Dim 1 (EXAL boundary), Dim 2 (terrain), Dim 3 (ground cover), Dim 4 (sky / weather / sun), Dim 5 (water), Dim 6 (distant LOD / trees), Dim 7 (gates, static) · **Unchanged since baseline (skimmed)**: none (all seven had commits)

# Exterior Audit (EXAL / SKYAL / WATAL / Ground Cover / LOD) — 2026-12-07

**Method.** Delta-first against `0c93644fd`, read in the frozen worktree, one auditor, no sub-agents. Nothing was launched and **no GPU output was observed**. The fixes for the 11-30 findings were read at their diffs, not re-verified as a regression pass (that is `/audit-regression`). The commits on generated `.spt` tree geometry were not audited here (`/audit-speedtree` owns that route).

**Tests run** (toolchain 1.100.0, 0 failures): binary filters `terrain groundcover water lod weather env_ fog sky tree` (989 passed, 47 ignored); `byroredux-terrain-height` (13); renderer `terrain groundcover sky_ cloud water` (286 passed, 1 ignored); core `water groundcover` with `--features inspect` (47); `scripts/check-shader-artifacts.sh` (44 shaders match); `bash -n` on the changed gates. `#[ignore]` tests, smoke scripts and their `--self-test` modes were not run.

## Executive Summary

| Severity | Count |
|---|---|
| CRITICAL | 0 |
| HIGH | 2 |
| MEDIUM | 0 |
| LOW | 1 |

- **Water wave crests break up away from the world origin** wherever the crest heading varies, because the phase is `absolute position · heading`. It varies in space along shores (refraction) and in time during Skyrim weather cross-fades and on windy rivers.
- **The WTHR wind direction byte is read as degrees.** It is a 0..255 encoding of 0..360, so Skyrim's headings are wrong, and Fallout 4's authored heading is not used at all.
- The 11-30 findings' fixes reviewed this pass look sound in code: terrain-vertex residency gating (#7562), integrated water drift (#7563) and rain motion (#7566), LOD name bounds (#7565), the tree atlas release (#7564), and the gate fixes.

### Verdict per tier invariant

| Invariant | Verdict |
|---|---|
| single-boundary | Holds. No second `SkyParamsRes` / `WeatherDataRes` / `WaterMaterial` producer found. |
| no-fabrication | Holds for the new constants (the ground-cover colour shares and TAA reactive value are documented art direction). |
| no-leak | Holds. |
| no-render-time-fallback | Holds. No game token added to exterior GLSL. |

A boundary value is wrong without breaking any of the four: see EXT-D4-2026-12-07-01.

## Per-Category Matrix

| Category | Boundary function | single-boundary | no-fabrication | no-leak | no-render-time-fallback |
|---|---|---|---|---|---|
| Terrain | `spawn_terrain_mesh` / `build_cell_splat_layers` | ok | ok | ok | ok |
| Sky | `translate_sky` | ok | ok | ok | ok |
| Weather / sun | `translate_weather` | ok (wrong wind heading, D4-01) | ok | ok | ok |
| Water | `resolve_water_material`, `translate_distant_water` | ok (runtime wave defect, D5-01) | ok | ok | ok |
| Ground cover | `groundcover_translate.rs` | ok | ok | ok | ok |
| Distant LOD | `terrain_lod_layout`, `object_lod_scheme` | ok | ok | ok | ok |

## Findings

### EXT-D5-2026-12-07-01: Water wave phase is `absolute position · heading`, so any change of heading scrambles the crests away from the world origin
- **Severity**: HIGH (rubric: affects rendering correctness; the CPU crest sampler used by buoyancy and submersion has the same term). **Not observed on screen.**
- **Dimension**: Water translation (WATAL)
- **Tier Violated**: n/a
- **Game Affected**: all with exterior water; the cross-fade trigger is Skyrim only
- **Location**: `crates/renderer/shaders/water.vert` (`phaseA`, `phaseB`, `swellPhase`, and the `refraction` turns of `dirA` / `dirB` / `swellDir`); `crates/physics/src/water.rs:550-650` (`refract_swell`, `turn_toward`, the CPU phases); `crates/core/src/ecs/components/water.rs` (`WaterSwell::height`, `WaterMaterial::swell`)
- **Status**: NEW. The refraction and swell code dates from `7dd294ee3` (2026-10-26). #7563 removed the gusting *rate* from `time × rate` and kept the live *heading* in the ripple; #6419 / #6420 were about constants and border parity.
- **Description**: Each wave is `sin(k · dot(absolutePos.xz, dir) − ω t)` and `dir` is not constant. The local wave number is then `k · (dir + (∂dir/∂p)ᵀ · p)`, and the second term grows with the distance `p` from the world origin. The same holds in time: `∂phase/∂t` gains `k · dot(p, ∂dir/∂t)`.
- **Trigger Conditions**:
  1. **Shores, permanent.** Refraction turns the heading by an amount that depends on the bed depth and the shore direction under each vertex.
  2. **Skyrim weather cross-fades.** `weather_system` lerps the authored wind direction over 8 s and the swell heading is that direction.
  3. **Rivers and rapids with their own current, in wind.** The ripple heading is `normalize(authored scroll + wind drift)`, and the wind drift's magnitude gusts. With a 2.9 BU/s cross-wind current and wind byte 100 the heading swings about 28 degrees each gust (arithmetic from the constants; any other authored layer motion changes the figure).
- **Evidence**:
  ```glsl
  swellDir = normalize(mix(swellDir, shoreDir, refraction * toward));
  ...
  float swellPhase = dot(absolutePos.xz, swellDir) * swellK - water.timing.x * swellW;
  ```
  A replica of that block on a straight beach (bed slope 0.2, swell at 45 degrees to the shore, 128-unit vertex lattice) gives the largest phase step between neighbouring vertices as:

  | beach position (x, z) | cycles per vertex step |
  |---|---|
  | (0, 0) | 0.14 |
  | (0, 20 000) | 0.44 |
  | (20 000, −45 000) | 1.74 |
  | (−60 000, −100 000) | 2.24 |

  Without refraction it is 0.09. Above 0.5 the mesh cannot represent the wave. For trigger 2, a fade between Skyrim's two vanilla headings (byte 0 and byte 43) sweeps 36 to 52 swell cycles at the last two positions in 8 s, against the wave's own 0.33 Hz.
- **Impact**: Along shores, vertex heights and normals are effectively unrelated between neighbours, up to the breaking cap (`0.39 × depth`) and the swell amplitude (1.5 to 28 units). During a Skyrim cross-fade the whole swell flickers. Floating bodies and camera submersion sample the same field.
- **Related**: #7563, #7567; EXT-D4-2026-12-07-01 (correcting the heading scale widens the cross-fade sweep, and wiring Fallout 4 headings would extend trigger 2 to it).
- **Suggested Fix**: Never multiply an absolute position by a direction that varies. Keep each carrier's heading constant, express a heading change as a cross-fade of two fixed-heading waves, and express shore waves through a local quantity such as bed depth. Apply it to `water.vert` and the CPU sampler together, and pin it with a phase-gradient test at large coordinates.

### EXT-D4-2026-12-07-01: The WTHR wind direction byte is treated as degrees, and Fallout 4's authored direction is discarded
- **Severity**: HIGH (this skill's floor for a wrong canonical value out of an EXAL `translate_*`). The visible effect on vanilla Skyrim is a heading error of about 17 degrees, so it is low-urgency within that level.
- **Dimension**: Sky, weather, sun
- **Tier Violated**: n/a (wrong decode at the boundary)
- **Game Affected**: Skyrim (SE and LE), Fallout 4
- **Location**: `byroredux/src/env_translate/sky_weather.rs:351` and its test around `:1186` (`wind_direction = 90` expected to mean +Z); `crates/plugin/src/esm/records/weather.rs:938-941` and `:1292-1295`
- **Status**: NEW (no open or closed issue found; #3144 was the separate WATR float field)
- **Description**: `let angle = (wthr.wind_direction as f32).to_radians();` treats the `u8` as degrees, so no heading above 255 degrees can be expressed and every value is compressed by 256/360. xEdit defines the field as "scaled 0..360" for both TES5 and FO4 (`wbDefinitionsTES5.pas:10603`, `wbDefinitionsFO4.pas:13084`). Separately, the parser sets `wind_direction_authored = skyrim`, so Fallout 4 reads the byte and then falls back to the worldspace-name hash heading.
- **Evidence**: A raw read of `DATA[17]` / `DATA[18]`, the parser's own offsets:
  - `Skyrim.esm`, 84 WTHR: direction is 0 (17 records) or 43 (67). 43 is 60 degrees on the 0..360 scale, and the range byte 43 is 30 degrees on 0..180. The engine uses 43 degrees.
  - `Fallout4.esm`, 71 WTHR: many distinct headings, including byte 64 (12 records, 90 degrees) and byte 191 (10 records, 269 degrees). None reaches `WindField`.
- **Impact**: Grass, trees, water drift, swell heading, cloud scroll and rain slant follow the wrong heading. Which axis 0 degrees names is a separate question that this finding does not settle.
- **Related**: EXT-D5-2026-12-07-01 trigger 2; #4729 (closed, the `WindField` frame)
- **Suggested Fix**: Scale the byte by `TAU / 256` at the boundary and update the test. Decide whether FO4 sets `wind_direction_authored`; if it stays off, record why in `skyal.md`.

### EXT-D3-2026-12-07-01: `taa.comp` still describes the removed ground-cover reactive value
- **Severity**: LOW (doc rot)
- **Dimension**: Ground-cover pipeline
- **Tier Violated**: n/a
- **Game Affected**: all
- **Location**: `crates/renderer/shaders/taa.comp` (comment above the velocity-adaptive weight: "ground-cover blend transitions write 0.9")
- **Status**: NEW
- **Description**: The blend transitions were removed by `af8323881`. Since `0800e7534`, every blade pixel writes `BLADE_TAA_REACTIVE` (0.8) while TAA resolves the frame, and 0 under FSR.
- **Evidence**: `crates/renderer/src/vulkan/groundcover.rs` `blade_temporal_reactive`.
- **Impact**: A reader tuning TAA would look for a transition mask that no longer exists.
- **Suggested Fix**: Name the blade value and its FSR exception in the comment.

## Known-Open Register (what this pass changed)

| Item | Owner doc / issue | This pass |
|---|---|---|
| Terrain collider LTEX Havok data | #6048 | open; FO4 material now resolves (`216260424`), friction / restitution still unapplied |
| Terrain patch cost | #7221 | open, not re-measured |
| Terrain height maps missing from the texture budget | #7798 | open, not re-checked |
| Region-weather ordering rules | #7425, #7426 | open, unchanged |
| Fog power haze floor | #6776 | open, unchanged (`27cdf4f50` only names the curve) |
| FO4 shallow creeks read dry | #6844 | open; nothing in this window targets it |
| Which `.dtl` level the original draws | `exal.md` | open; the engine keeps the coarser (#7568) |
| Distant water "No LOD Water" | #7581 | fixed, bits checked per layout |

## Verification notes

- **To settle EXT-D5-2026-12-07-01 on screen**: a fixed camera on an exterior shore far from cell (0, 0) with a wind-heavy weather forced, `--render-debug-mode water_normal`; compare with a shore near the origin.
- **Seen, not filed**: the blade fragment push block hard-codes `layout(offset = 64)` while the host uses `size_of::<BladePush>()`; they agree today and nothing pins the two.

## Skill drift (for the next `/audit-sync`)

- **Dim 3**: the blade colour is now a mix of the floor texture and the listed GRAS colour (`GROUNDCOVER_FLOOR_COLOUR_ROOT_SHARE` / `_TIP_SHARE`), not the GRAS colour "instead". The FSR sentence should say blades write a TAA-only reactive value.
- **Dim 5**: the skill lists the ripple heading and swell as wind-following without noting that heading changes multiply absolute position (D5-01).
- **Dim 6**: the eviction guard names four rings and `tree_lod_legacy.rs` is a fifth.

Next step: `/audit-publish docs/audits/AUDIT_EXTERIOR_2026-12-07.md` (labels `terrain-exterior`, plus `water`, `shaders`, `physics` for D5-01; `game:skyrim`, `game:fo4` for D4-01; `doc-rot` for D3-01).
