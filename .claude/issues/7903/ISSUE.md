# #7903 — RT-16: Sealed-interior shaft controls fail on animated geometry

Labels: low, renderer, game:fo4, game:fnv, bug, test-gap, tech-debt

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing.

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/interior-shafts-content.sh` (`sealed` rows)
- **History**: NEW for `Vault111Cryo`; `NCRPrisonBlockB` is recorded in `M55_LIGHTING_GATES_2026-11-15.md`
- **Game / Cell**: FO4 `Vault111Cryo`, FNV `NCRPrisonBlockB`
- **Baseline / Current**: Vault 0.0000 to 0.0010% / 0.44%, 0.48%; NCR 0.40%
- **Description**: A foreground object is in a different position in the midnight capture than in the two noon captures.
- **Evidence**: Cropped captures of the Vault pose; with `BYRO_BENCH_HOLD_FREEZE_SIM=1` it passes at 0.01%. The NCR cell was not re-run here.
- **Impact**: False light-leak failures. `TrinityTower01` also failed once and passed on re-run.
- **Related**: none
- **Suggested Fix**: Freeze the simulation for sealed rows.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
