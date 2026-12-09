# #7983: TD3-2026-12-09-04: `session_plugin_list` was inserted under `reassert_session_plugins`'s doc block

Labels: low, save-load, tech-debt, documentation, doc-rot

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `byroredux/src/save_io/live_load.rs:1277-1297` (`reassert_session_plugins`, `session_plugin_list`)
- **Status**: NEW (the CI range check covers only each push; this one is found by `python3 scripts/check-rust-doc-owners.py 325a9f05f HEAD`)
- **Age**: e439f8f9a (#7856), 2026-12-09
- **Effort**: trivial
- **Description**: The block "The plugins the running session loaded ... `None` before any cell or worldspace loaded"
  describes `session_plugin_list` (the fn that returns `Option<(Vec<String>, String)>`), yet it sits above
  `reassert_session_plugins`, whose own doc ("The restore put the save's own cell context back ...") follows it. The
  fn at `:1293` has no doc.
- **Evidence**: the script's one line: "`reassert_session_plugins` picked up documentation from `session_plugin_list`".
  It reports nothing else over the range.
- **Impact**: Two contracts concatenated on the wrong fn; the one that matters for the load path is on the reader-facing helper.
- **Suggested Fix**: Move the first paragraph down to `session_plugin_list`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: If a guard can see this class, extend it in the same commit
