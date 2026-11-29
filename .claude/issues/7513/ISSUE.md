# #7513: TD4-2026-11-28-02: `audit-save`'s determinism bullet cites the deleted `PersistentReferenceStates::pair_rows` as emitting hash order; its replacement sorts

https://github.com/matiaszanolli/ByroRedux/issues/7513
labels: low, save-load, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 4
- **Location**: `.claude/commands/audit-save/SKILL.md:186-189`
- **Age**: text from ecd30d6d9 (2026-10-10). Sorted serialization arrived in 278886579 (2026-11-15); `pair_rows` was removed in 01d390583 (2026-11-17)
- **Effort**: trivial
- **Description**: The auditor is told that a type emits hash-iteration order through an adapter that no longer exists.
- **Evidence**: Skill: "`ReferenceLockState` and `PersistentReferenceStates::pair_rows` all emit hash-iteration order". Measured: `git grep pair_rows` finds one hit in code files, a comment at `byroredux/src/save_io/serde_default_guard_tests.rs:1357` saying the types "lost their dead `Serialize` / `Deserialize` derives and the `pair_rows` adapter". `save_parked` (`byroredux/src/cell_loader/reference_state.rs:234-251`) runs `rows.sort_by_key(|(pair, _)| (pair.plugin, pair.local.0))` and the same sort on `scripts`.
- **Impact**: The determinism checklist is wrong for the largest saved resource in the list. A reader could also accept an unsorted regression there as documented behaviour.
- **Suggested Fix**: Drop `pair_rows` from the list. State that the parked store is sorted by `(plugin, local)` in `save_parked`. I checked row order only, not maps nested inside a row, and not the other types in the bullet.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
