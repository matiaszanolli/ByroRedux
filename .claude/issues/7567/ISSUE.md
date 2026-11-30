# #7567 — EXT-D5-2026-11-30-02: `wave_frequency` scales only the position term of the textured normal sample, so the world-unit scroll contract holds only at 0.6, and 0.0 collapses the sample

**Labels**: medium,water,shaders,renderer,bug,game:skyrim,game:fo4,game:fo3,game:fnv

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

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
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The textured-path UV expression is as described. The WATR record counts come from the audit census and were not re-run. Not seen on screen.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
