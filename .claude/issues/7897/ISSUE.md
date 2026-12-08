# #7897 — RT-10: lmc-activation expects fixed load-order indices

Labels: low, legacy-compat, game:fnv, bug, test-gap, tech-debt

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing.

- **Severity**: LOW
- **Dimension**: Harness
- **Location**: `docs/smoke-tests/lmc-activation.sh` (leg 8: `1  ModA.esp`, `2  ModB.esp`)
- **Game / Cell**: FNV with DLC
- **Baseline / Current**: ModA at index 1 / index 10
- **Description**: `2ad593586` (#7598) places masters ahead of plugins. DLC masters activated by their `.nam` files now come first.
- **Evidence**: A copy matching names without indices passes.
- **Impact**: Red on any install with the DLCs.
- **Related**: #7598
- **Suggested Fix**: Assert relative order.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
