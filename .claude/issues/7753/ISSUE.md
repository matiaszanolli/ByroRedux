# #7753 TOOL-D4-05: The imported profile's name comes from the raw source string, so it can be "Data" or empty

Labels: low,tech-debt,legacy-compat,bug

From the tooling audit of 2026-12-05 (`docs/audits/AUDIT_TOOLING_2026-12-05.md`), audited at 456c9647a. Found by reading the code; not reproduced at run time.

- **Severity**: LOW
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: modder using `--import-load-order --write`
- **Location**: `byroredux/src/load_order_import.rs` (`mods_spec`)
- **Status**: NEW (residual of #7637)
- **Description**: The name is the `file_name()` of the first source that is a directory, intended to be the MO2 profile folder.
- **Evidence**: A Vortex deployment given as its `Data` directory names the profile `Data`. An MO2 profile given as `.` has no `file_name()`, so the name is empty and data goes to `default`.
- **Impact**: MCM and JsonUtil data is keyed by how the path was typed; re-importing with another spelling makes settings seem to vanish.
- **Suggested Fix**: Take the name only from the detected MO2 profile path, which is already absolute.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
