# #8112 FNV-D1-2026-12-25-01: Released cell references are re-read from the plugin by path at stale offsets if the file is replaced mid-session

Labels: low, esm-plugin, bug, game:fnv, legacy-compat

- **Severity**: LOW
- **Dimension**: 1 (mechanism owner `/audit-esm` or `/audit-safety`)
- **Location**: `crates/plugin/src/esm/cell/placed_source.rs:60-69`; `crates/plugin/src/esm/cell/index.rs` (`references_of`); `crates/plugin/src/esm/plugin_file.rs` (SAFETY comment in `PluginFile::open`)
- **Description**: Since #8035 / #8040 a cell's temporary references are dropped after the parse and decoded again from `(plugin, offset)` when the cell loads. The decoder keeps the path, not the parse-time mapping or a fingerprint. The SAFETY comment's rename-over guarantee covers the mapping used by the walk, not this second open. The interior load path re-checks the fingerprint; the exterior streaming worker keeps the index it already holds.
- **Evidence**: `PluginSource::open` calls `File::open(path)` per cell. `references_of` accepts a record only when its FormID matches, otherwise it logs one "N placed references could not be read back" warning. Read only, not reproduced.
- **Impact**: After an xEdit save or plugin redeploy while the engine runs outdoors, newly streamed cells come up without their temporary placements. A restart clears it.
- **Related**: #8035, #8040
- **Suggested Fix**: Keep one open `File` per plugin, or compare the fingerprint on open and report the change. Correct the SAFETY comment.

From `docs/audits/AUDIT_FNV_2026-12-25.md` (HEAD `43035208a`).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **TESTS**: A regression test pins this specific fix
