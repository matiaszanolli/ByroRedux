# #7928 — TD7-2026-12-07-03: Two new copies of the player reference `0x14` landed the day #7527 closed (regression of #7527)

Labels: low, scripting, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `byroredux/src/crafting/transaction.rs` (`const PLAYER_REFERENCE: u32 = 0x14;`), `crates/scripting/src/obscript_schematics.rs` (`const PLAYER: u32 = 0x14;`)
- **History**: Regression of #7527
- **Age**: ebad143da and d2fc10dfc, 2026-12-05
- **Effort**: trivial
- **Description**: 881482a13 made `PLAYER_REFERENCE` the one definition. Both schematic commits declare it again; one reuses the shared name for a private copy.
- **Evidence**: The two lines above.
- **Impact**: The player-identity contract is again not findable by symbol, and nothing guards it.
- **Suggested Fix**: Import `byroredux_plugin::esm::records::actor::PLAYER_REFERENCE` in both.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
