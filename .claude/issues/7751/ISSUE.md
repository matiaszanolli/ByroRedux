# #7751 TOOL-D4-03: A profile mod-data file that does not parse or read is treated as empty, then overwritten

Labels: low,tech-debt,scripting,bug

From the tooling audit of 2026-12-05 (`docs/audits/AUDIT_TOOLING_2026-12-05.md`), audited at 456c9647a. Found by reading the code; not reproduced at run time.

- **Severity**: LOW (needs a hand-edited or unreadable file; engine writes are atomic)
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: player or modder who edits files under the per-profile `mcm` / `moddata` folders
- **Location**: `crates/scripting/src/json_util.rs` (`file`, `save`); `crates/scripting/src/mcm/helper/keybinds.rs` (`parse_registrations`); `byroredux/src/mcm_files.rs`
- **Status**: NEW
- **Description**: `settings-io` sets an unparseable file aside and refuses to write (#5144). The per-profile writers do not.
- **Evidence**: A JsonUtil parse error yields an empty document with `errors` set; natives still edit it and `save` never reads `errors`. A `keybinds.json` error returns an empty list, which the next `bind_key` writes back. Profile reads use `.ok()`, so any read error looks like "no file".
- **Impact**: One stray comma in `keybinds.json` followed by one rebind loses every other profile binding. A mod's stored JSON data can be replaced the same way. Shipped files are untouched.
- **Suggested Fix**: Distinguish not-found from failure; on failure refuse the write, or copy the file aside first.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
