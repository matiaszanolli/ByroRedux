# #7923 — TD2-2026-12-07-04: The `GetVATSValue` "param_2 is a form" rule has a public copy that only its own test calls

Labels: low, scripting, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/scripting/src/vats_context.rs` (`query_param_is_form_id`), `crates/plugin/src/esm/records/condition.rs` (`vats_value_param_is_form_id`)
- **Effort**: trivial
- **Description**: The plugin remap uses raw indices `0..=3 | 9 | 10`. The scripting function spells the same set with named query constants and has no production caller. Both doc comments say the other mirrors it, and no test compares them.
- **Evidence**: The only call of `query_param_is_form_id` outside its definition is the test in the same file.
- **Impact**: Adding a form-valued query to the named list changes nothing at load time, and its test still passes.
- **Suggested Fix**: Delete the scripting function and its test, or add a test that asserts the two agree over every query index through the remap path.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
