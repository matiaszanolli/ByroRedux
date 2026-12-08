# #7902 — RT-15: The Skyrim HUD meter control band changes between captures

Labels: low, ui, game:skyrim, bug, test-gap, tech-debt

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing.

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/m48-skyrim-hud-meters.sh` (stamina band)
- **History**: NEW (known as intermittent since 11-17)
- **Game / Cell**: Skyrim, `BleakFallsBarrow01`
- **Baseline / Current**: 0 px / 1331, 1232, 1359 px in 3 runs
- **Description**: The full stamina bar is dimmer in the second capture; it appears to be fading.
- **Evidence**: `/tmp/audit/byro-1207/runtime/hudmeter_crop.png`. The health bar responds correctly.
- **Impact**: Now fails consistently on this host.
- **Related**: none
- **Suggested Fix**: Pin stamina below full for the control.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
