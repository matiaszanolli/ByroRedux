# #7807 — EXT-D5-2026-12-07-01: Water wave phase is `absolute position · heading`, so any change of heading scrambles the crests away from the world origin

Labels: high, terrain-exterior, water, shaders, bug

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH (rubric: affects rendering correctness; the CPU crest sampler used by buoyancy and submersion has the same term). **Not observed on screen.**
- **Dimension**: Water translation (WATAL)
- **Tier Violated**: n/a
- **Game Affected**: all with exterior water; the cross-fade trigger is Skyrim only
- **Location**: `crates/renderer/shaders/water.vert` (`phaseA`, `phaseB`, `swellPhase`, and the `refraction` turns of `dirA` / `dirB` / `swellDir`); `crates/physics/src/water.rs:550-650` (`refract_swell`, `turn_toward`, the CPU phases); `crates/core/src/ecs/components/water.rs` (`WaterSwell::height`, `WaterMaterial::swell`)
- **History**: NEW. The refraction and swell code dates from `7dd294ee3` (2026-10-26). #7563 removed the gusting *rate* from `time × rate` and kept the live *heading* in the ripple; #6419 / #6420 were about constants and border parity.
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

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- EXT-D4-2026-12-07-01: #7808
