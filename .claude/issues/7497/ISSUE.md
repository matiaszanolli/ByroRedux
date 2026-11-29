# #7497: TD2-2026-11-28-06: case-insensitive directory lookup is written three times in production, and "plugin/archive files at the top of a directory" three more

https://github.com/matiaszanolli/ByroRedux/issues/7497
labels: low, esm-plugin, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 2
- **Location**: lookup: `crates/plugin/src/load_order_import.rs:379-384` (`find_ci`), `byroredux/src/systems/script_requests.rs:328-344` (`find_case_insensitive`, also used by `game_ini.rs:27` and `video.rs:407`), `crates/plugin/src/esm/strings_table.rs:402-416` and `:432-442`. Test copies: `byroredux/src/commands/plugins.rs:733,784,830,922`, `crates/plugin/src/esm/opaque.rs:312`. Listing: `load_order_import.rs:564-576` (`plugin_files`), `byroredux/src/mod_roots.rs:63-77` (`top_level_files`), `byroredux/src/plugin_activation.rs:243-255` (`list_archives_in`)
- **Description**: the correct, bounded resolver sits in a script-request system module, which the plugin crate cannot reach, so the crate wrote its own. The copies differ: `find_case_insensitive` and `strings_table` try the exact spelling first (#6797, #4176); `find_ci` takes the first `read_dir` match, so with two case variants the pick depends on the filesystem. `find_case_insensitive` alone refuses `..` and drive prefixes (#7142), which matters only for untrusted input; `find_ci`'s inputs are fixed names. `list_archives_in` accepts any symlink, while the other two require `path.is_file()`.
- **Divergent history**: the exact-first fix (#6797/#4176) and the confinement fix (#7142) each live in some copies only. No reachable defect was shown for the copies without them, so LOW.
- **Suggested Fix**: add `byroredux_core::paths::{find_entry_ci(dir, name), find_path_ci(root, relative), files_with_extensions(dir, exts)}` beside `is_bare_component`; migrate the six production sites and let tests use the first.
- **Age**: `find_ci` 7a1eb8c64 (2026-11-23); `mod_roots` affaa0b8d and `plugin_activation` d497bc3e2 (2026-11-22). **Effort**: small.

**Checked before filing:** Five of the production sites were found again at b6449ff48. The `strings_table.rs` copies were not re-read.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
