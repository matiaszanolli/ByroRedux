# #7899 — RT-12: fo4-ragdoll targets a reference that is correctly not spawned

Labels: low, physics, game:fo4, bug, test-gap, tech-debt

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing.

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/fo4-ragdoll.sh`
- **History**: NEW (same stale reference #7801 notes for the P2 fixture)
- **Game / Cell**: FO4, `MedTekResearch01`
- **Baseline / Current**: pass / `lvlferalghoul 0x084CEC not found`
- **Description**: ACHR 00084CEC has enable parent 00100D0A, which is Initially Disabled, so `bf0c70bfb` withholds it.
- **Evidence**: Read from the master's record headers and XESP.
- **Impact**: The FO4 ragdoll chain is not verified.
- **Related**: #7801
- **Suggested Fix**: Pick a reference without a disabled parent (000860BE has none).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
