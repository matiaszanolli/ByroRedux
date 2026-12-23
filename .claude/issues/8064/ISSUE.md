# #8064: TD1-2026-12-23-03: `stable_form_id::from_repr` reached block nesting 6 when #7952 added the absent-reference listing

Labels: low, save-load, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 1 Complexity (nesting depth over 5)
- **Location**: `crates/core/src/stable_form_id.rs:165-196` (`from_repr`, 33 code lines)
- **Status**: NEW (the 12-09 `transfer_loot` nesting finding, #7971, is closed and its fix holds: `transfer_loot` is 148 lines at depth 4)
- **Age**: 2adf66d5e, 2026-12-21 (Fix #7952). At b83efe25f the innermost `if` sat five blocks down.
- **Effort**: trivial
- **Description**: The innermost `if scope.report.absent_references.len() < ABSENT_REFERENCES_LISTED` is six blocks below the body: `match repr` (1), the `SCOPE.with(|scope| {` closure (2), `match scope.translator.global(pair)` (3), the `None` arm (4), `if scope.listed_seen.insert(...)` (5), the length `if` (6), and the `AbsentReference { .. }` literal makes it seven.
- **Evidence**: `stable_form_id.rs:171-193` (read in the snapshot); b83efe25f's `from_repr` ended the `None` arm after one `if` (`:103-108`).
- **Impact**: It is a thread-local-scoped helper on the load path of every `#[serde(with = "stable_form_id")]` FormID; each further absent-plugin diagnostic nests it again.
- **Suggested Fix**: extract `fn note_absent(scope: &mut Scope, pair: FormIdPair)` holding the `absent_seen` count and the `listed_seen` / listing branch; the `None` arm becomes `{ note_absent(scope, pair); None }`, depth 4.
- **Related**: #7952, #7971 (precedent).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
