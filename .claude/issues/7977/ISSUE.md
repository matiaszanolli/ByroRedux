# #7977: TD2-2026-12-09-06: The cloud deck's noise repeats the fog noise's Perlin recipe and its own thread-per-core loop

Labels: low, renderer, terrain-exterior, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/renderer/src/vulkan/cloud_noise/generate.rs:36-52` (`base_texel`), `:74-91` (`volume`); `crates/renderer/src/vulkan/volumetrics/noise.rs:143-170` (`generate_density_noise`)
- **Status**: NEW
- **Age**: 3592dd30c (2026-12-08)
- **Effort**: small
- **Description**: Two things. (a) The three-octave Perlin sum and the Worley "billow" seed are character-for-character the same in both generators: periods 4, 8, 16, seeds `0x243f_6a88`, `0x85a3_08d3`, `0x1319_8a2e`, weights `0.571_428_6 / 0.285_714_3 / 0.142_857_1`, billow seed `0xa409_3822`. The new module's doc says it is "built from that module's primitives", but only the primitives are shared, not the recipe. (b) `generate.rs::volume` is a second volume-filling loop: fog's `generate_density_noise` is the single-threaded triple loop, cloud's is `std::thread::scope` with `available_parallelism()` chunks. The fog volumes are the 10^7-hash boot stall the #2231 memo comment describes, and they would take the cloud loop.
- **Evidence**:
  ```rust
  // volumetrics/noise.rs:158  (fog base density)
  let perlin = tileable_perlin(uvw, 4, 0x243f_6a88) * 0.571_428_6
      + tileable_perlin(uvw, 8, 0x85a3_08d3) * 0.285_714_3
      + tileable_perlin(uvw, 16, 0x1319_8a2e) * 0.142_857_1;
  let billow = 1.0 - tileable_worley(uvw, 4, 0xa409_3822);
  // cloud_noise/generate.rs:37  (cloud base, R and the Perlin half of Perlin-Worley)
  let perlin = tileable_perlin(uvw, 4, 0x243f_6a88) * 0.571_428_6
      + tileable_perlin(uvw, 8, 0x85a3_08d3) * 0.285_714_3
      + tileable_perlin(uvw, 16, 0x1319_8a2e) * 0.142_857_1;
  let billows = billow_fbm(uvw, 4, 0xa409_3822);
  ```
  Secondary: `scenario_6_nothing_else_builds_a_pool_or_a_background_thread` (`byroredux/src/worker_pool/tests.rs:464`) looks for `ThreadPoolBuilder`, `thread::Builder` and `thread::spawn`; `thread::scope` plus `scope.spawn` is outside those needles, and the loop sizes itself by all cores where the pool's rule is "half the available parallelism". It blocks and joins in place, so it is not a leaked background thread, but the guard's stated property ("background CPU work has one home") is not what it checks.
- **Impact**: The fog volume bytes are pinned (`the_fog_volumes_are_byte_identical_to_the_pinned_ones`), so the shared octave sum cannot drift in fog alone, but nothing stops the cloud copy from being retuned and the two recipes parting silently. The fog generator stays serial.
- **Suggested Fix**: `pub(crate) fn perlin_fbm3(uvw) -> f32` (the exact weights above) in `volumetrics/noise.rs`, called from both; and move `volume()` there as `fill_volume(size, texel)` so `generate_density_noise` can use it (its output is pinned, so the byte test proves the move). If the thread use is meant to stay, add `thread::scope` to the guard's needle list with `cloud_noise/generate.rs` as the one stated exception.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
