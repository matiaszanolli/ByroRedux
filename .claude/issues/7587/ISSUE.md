# #7587 — EXT-D7-2026-11-30-06: The exterior matrix and the ground-cover reference captures read the developer's persisted settings

**Labels**: low,terrain-exterior,test-gap,bug

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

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
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. None of the five named scripts sets `BYROREDUX_SETTINGS_PATH`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
