# #7594: MODS-D1-03: `MAST` names are decoded as lossy UTF-8, so a master with a Windows-1252 byte never matches its file

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

EsmReader::read_file_header pushes String::from_utf8_lossy(MAST) (reader.rs:1465); activate() matches masters by plugin_key against the on-disk name, so a lone 0xE9 becomes U+FFFD and yields MissingMaster. The importer uses decode_entry (UTF-8, else cp1252).

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Mod profile / identity
- **Location**: `crates/plugin/src/esm/reader.rs:1462-1465`
- **Status**: NEW (sibling of closed #4170, which fixed the same decode for `.STRINGS`)
- **Mechanism**: R1 / load order (LMC-ID-009, -011)
- **Game**: all
- **Description**: `masters.push(String::from_utf8_lossy(name).to_string())`. A cp1252 `é` (0xE9) becomes U+FFFD, so `plugin_key(master)` cannot equal the key of the on-disk `Café.esm`. Activation then disables the dependent as `MissingMaster` and cascades. If it is the `--esm`, boot is refused. The importer decodes `plugins.txt` through `decode_entry` (UTF-8, else cp1252; test `Café.esp`), so the two readers disagree about the same name. `build_remap_for_plugin` consumes the same strings.
- **Impact**: Any mod pair whose master's name is non-ASCII cannot load. The refusal suggests `--master M\u{fffd}...`, which cannot work.
- **Suggested Fix**: Decode `MAST` with `decode_entry`. Other legacy codepages (cp1250, cp1251) remain an LMC-ID-009 decision.
- **Test to run**: TES4 with `MAST` bytes `b"Caf\xe9.esm\0"`, profile [`Café.esm`, `Dep.esp`] through `read_profile_plugin` + `activate`. Expected defect: `Dep.esp` disabled, missing master.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
