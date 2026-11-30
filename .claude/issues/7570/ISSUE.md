# #7570 — EXT-D7-2026-11-30-02: `w2-dynamic-water.sh` hold phase passes when the floating bodies leave the water

**Labels**: medium,water,test-gap,bug,game:fnv

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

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
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The hold loop never rechecks `W2_MIN_BODIES`. Not reproduced live.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
