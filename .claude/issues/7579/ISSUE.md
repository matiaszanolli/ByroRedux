# #7579 — EXT-D4-2026-11-30-03: Two exterior capture harnesses do not pin the new random cloud seed

**Labels**: low,terrain-exterior,test-gap,bug

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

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
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. Neither script mentions `BYRO_CLOUD_SEED`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
