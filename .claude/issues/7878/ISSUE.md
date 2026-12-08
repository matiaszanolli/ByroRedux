# #7878 — FNV-2026-12-07-05: `RemoveReputation` is not hosted, on a premise the shipped data contradicts

Labels: low, scripting, character, legacy-compat, game:fnv, bug

**Source**: `docs/audits/AUDIT_FNV_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 5. **Mechanism owner**: `/audit-character`, `/audit-scripting`.
- **Location**: `crates/scripting/src/obscript_effects/mod.rs:376` (`AddReputation` row; no row for `0x123a`); `docs/engine/charal-fnv-fo3-ruleset.md:720-722`.
- **Description**: The capture says `removereputation` and `setreputation` are console-only and that gameplay accrual is monotonic. `SetReputation` has a handler; `RemoveReputation` has none.
- **Evidence**: 11 statements in shipped `INFO` result scripts: ten `removereputation repnvfreeside 0 5` (infamy) and one `RemoveReputation REPNVFreeside 1 1` (fame).
- **Impact**: The player's Freeside infamy is never forgiven by those lines.
- **Suggested Fix**: Add the command beside `AddReputation` and correct the capture paragraph.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
