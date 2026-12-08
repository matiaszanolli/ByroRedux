# #7838 — MODS-2026-12-07-D1-01: A mod root that ships the base master takes Data's place, and Data's loose files leave the session

Labels: medium, legacy-compat, bug

**Source**: `docs/audits/AUDIT_MODS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: Mod Profile — Activation, Identity, Roots & Import
- **Location**: `byroredux/src/plugin_activation.rs:169-174`, with `byroredux/src/mod_roots.rs` (`discover`, `resolve_plugin`)
- **History**: NEW (introduced by `ce4492fc2`, the #7638 fix)
- **Mechanism**: A1 (LMC-ID-012)
- **Game**: all
- **Description**: The unmanaged root is now the directory of the activated base master. A profile from an import or a boot request names plugins by file name, and `resolve_plugin` takes the highest-priority root that has that name. If a mod root holds a file named like the base master, that root's copy is activated and the root becomes "unmanaged". The real Data directory is then not a root at all.
- **Evidence** (static trace, not reproduced):
  1. `--boot` gives bare `--master FalloutNV.esm ...` and `--mod-root R1 R2`; `--game` appends `--esm <Data>/FalloutNV.esm`.
  2. `data_hint` is Data, so the roots are `[Data, R1, R2]` and `FalloutNV.esm` resolves to `R1/FalloutNV.esm`.
  3. `report.order.first()` is in R1, so `discover(R1, [R1, R2])` runs. R1 is reported "left out (it is one root)" and becomes the unmanaged, lowest-priority entry.
  4. `loose_root_paths` yields R1 and R2 only, and `--loose-root` replaces the Data fallback.

  Before `ce4492fc2` the unmanaged directory in this case was Data. The new test `hoisted_base_master_supplies_the_unmanaged_loose_root` covers only a path-qualified base master.
- **Impact**: Every loose file in the real Data directory stops loading, and so do loose strings and JSON looked up there. R1's priority also drops to the bottom. The trigger is narrow (a root carrying the base master itself; a root with only DLC or update masters does not trigger it).
- **Related**: #7638, #7590
- **Suggested Fix**: Keep `data_hint` as the unmanaged directory when it holds a plugin with the base master's name and the activated copy lies in a given mod root. Add that case to `load_order_cli.rs`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
