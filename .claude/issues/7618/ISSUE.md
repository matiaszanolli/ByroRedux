# #7618: MODS-D3-03: Localised string tables are read only from the owning plugin's own directory, so mod-root and cross-mod string overrides are dropped

Labels: medium, legacy-compat, bug, game:skyrim, game:fo4, game:starfield

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

StringTableSet::load_with_archive probes only <plugin_dir>/Strings, and ArchiveStringSource::discover read_dirs only the plugin's own directory; neither consults loose_dirs or other roots' archives, and `strings` is not a loose root. Catalog R7 is D1; PRD LMC-AST-005 lists `strings` only as pending a move to the shared provider.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Checked in code: the loader looks only in the owning plugin's `Strings/` directory. No engine run.
- **Dimension**: Handoffs (mod roots -> record strings)
- **Location**: `crates/plugin/src/esm/strings_table.rs:395-470`; `byroredux/src/cell_loader/load_order.rs:690-757`
- **Status**: NEW (#7336 covered UI only; #4176/#6797/#7112 covered casing in the same directory)
- **Mechanism**: R7 (D1, `paths = ["strings/*.strings", ...]`), A1
- **Game**: Skyrim, FO4, Starfield
- **Confidence**: CONFIRMED from code
- **Description**: `load_with_archive` probes only `<plugin_dir>/Strings`, and `ArchiveStringSource::discover` runs `read_dir` on that same directory. Neither sees `loose_dirs(args)` or the profile's paired archives (`strings` is not a loose asset root either; PRD LMC-AST-005 lists it as still to move to the shared provider).
- **Evidence**: with `--master <Data>/Skyrim.esm --mod-root <Translation>`, a root shipping `Strings/Skyrim_english.STRINGS` or `Strings/OtherMod_english.STRINGS` is never opened. The same holds for a loose `Data/Strings` file overriding a plugin that lives in another mod root, and for a strings table in another mod's archive. A table beside its own plugin works.
- **Impact**: translation and text-fix mods with no replacement plugin beside them have no effect and no diagnostic. Catalog R7 reports D1 ("String tables are read per plugin") and preflight counts the files as working.
- **Related**: LMC-AST-005, LMC-AST-010, LMC-CLS-003.
- **Suggested Fix**: resolve `strings\<name>` through the same ordered chain (loose roots, then paired and listed archives in precedence order), keeping today's per-directory discovery as the lowest tier. Until built, R7 should state the same-directory limit.

#### Same defect, also reported as MODS-D2-17: Localised string tables in a mod root other than the plugin's directory are never read

- **Dimension**: Preflight & Catalog Honesty
- **Location**: `crates/plugin/src/esm/strings_table.rs:386-460`; `byroredux/src/cell_loader/load_order.rs:675-757`; `asset_provider/archive.rs:70-73`
- **Mechanism**: R7 (also A1)
- **Game**: skyrim, fo4, starfield
- **Status**: NEW (CONFIRMED)
- **Description**: Loose tables are probed only at `<plugin_dir>/Strings/`. `ArchiveStringSource::discover` lists only the plugin's own directory, by stem or shared suffix. Neither consults the mod roots or the layered providers, and `strings` is not in `LOOSE_ASSET_ROOTS`. So a translation or text-fix root that ships `Strings/skyrim_english.strings`, or translations for another root's plugin, has no effect. Preflight prints **R7 D1** for it. With two such roots it also names a winner (`strings/*` enters `sources`).
- **Impact**: Translation mods are silently ignored, against LMC-AST-010.
- **Suggested Fix**: Resolve string tables through the layered mod-root and archive order.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
