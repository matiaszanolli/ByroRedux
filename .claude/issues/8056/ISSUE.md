# #8056: TOOL-2026-12-14-D4-03: A JsonUtil path with no leading member erases the whole document

Labels: low, scripting, bug

From the tooling audit of 2026-12-14 (`docs/audits/AUDIT_TOOLING_2026-12-14.md`), finding TOOL-2026-12-14-D4-03, audited at 3b37cac28. Run against `ValueDoc::set_path` in a throwaway worktree.

- **Severity**: LOW (a script has to pass a path that makes no sense for an object root)
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: modder
- **Location**: `crates/scripting/src/json_util.rs:298-335`
- **Origin**: present since 1caa60008, not introduced in this window
- **Description**: For `[0]` the `Index` arm replaces the root object with an array; for `.` the value replaces the root outright. The closing `if !self.root.is_object()` then sets the root to `{}`.
- **Evidence**: Probe on `{"keep":1}` with the value `5`: `[0]`, `.[0]` and `.` each returned `true` and left no `keep`.
- **Impact**: The document is marked dirty, so the next save writes `{}` to the profile copy and what it held is lost.
- **Suggested Fix**: Return `false` before touching the document when the first segment is an index, or when there are no segments and the value is not an object.

## Completeness Checks
- [ ] **SIBLING**: `SetRawPathValue` and `SetPathArray` reach the same `set_path`
- [ ] **TESTS**: A regression test pins this specific fix
