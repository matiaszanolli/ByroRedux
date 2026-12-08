# #7858 — SCR-2026-12-07-D2-02: The Papyrus VM stores non-finite floats, after which saving fails

Labels: medium, scripting, save-load, bug

**Source**: `docs/audits/AUDIT_SCRIPTING_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: 2 — Fragment Dispatch, Quest Stages & Lock Nesting
- **Location**: `crates/scripting/src/fragment/vm/value.rs:383`; `fragment/vm/natives/game_utility.rs:30-31` (`sqrt`, `pow`); `fragment/vm/natives/skse_util.rs` (`log`, `exp`); sink `quest_variables.rs:70`
- **History**: NEW (#7748, closed, fixed the console and MCM slider path only)
- **Untrusted-Input**: No
- **Description**: Integer division by zero stops the script, but float division returns `a / b` unchecked, and the math natives pass through NaN and infinity. The values reach saved state (quest variables, globals, the JContainers heap) with no finite check. The ObScript VM returns 0 for division by zero.
- **Evidence**: Code path read end to end, not run: no `is_finite` check between the operator and `QuestScriptVariables::set`, and `byroredux/src/save_io/commands.rs` aborts a save whose snapshot does not load back, naming a non-finite float as the usual cause.
- **Impact**: One bad computation by a script blocks every later save until the value is overwritten, and the player cannot tell which script did it.
- **Related**: #7748
- **Suggested Fix**: Reject or zero non-finite results where the VM writes persistent state (one shared check), and log the script that produced them.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
