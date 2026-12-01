# #7590: MODS-D1-01: A plugin's paired archives are searched only beside the winning plugin file, so a higher root that replaces just the plugin loses the original mod's archives

Labels: high, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

pair_archives (plugin_activation.rs) lists only Path::new(plugin).parent(); resolve_plugin picks the highest root's plugin; ModRoot.archives is read only by commands/plugins.rs and preflight, and the importer writes no archive list. plugin-loading.md item 5 describes own-directory pairing but PRD LMC-AST-002/T10.vfs require the archives the game would pair and no doc lists this as a gap.

## Finding

- **Severity**: HIGH
- **Verification (audit)**: **Reproduced** in the release engine with generated plugins: with one root, `Foo.esp pairs Foo.bsa`; adding a higher root that holds only `Foo.esp` gives `paired archives: none` and `Foo.bsa: no enabled plugin pairs with it, so it does not open`.
- **Dimension**: Mod profile / paired archives
- **Location**: `byroredux/src/plugin_activation.rs:259-287` (`pair_archives`), with `byroredux/src/mod_roots.rs:129-142` (`resolve_plugin`)
- **Status**: NEW (behaviour is described in `plugin-loading.md` item 5 and the PRD's "Built" note as "from its own directory", but it is not listed as a gap)
- **Mechanism**: A2, T10.vfs, T10.outputs
- **Game**: all
- **Description**: Mod roots stand in for a manager's virtual `Data`. A bare plugin name resolves to the highest root, but archive pairing lists only `Path::new(plugin).parent()`. `ModRoot.archives` is read only by the two reports. When root B ships only `Foo.esp` (patch, cleaned or translated replacer, ESL-flagged copy, MO2 overwrite after cleaning) over root A with `Foo.esp` + `Foo.bsa`, `Foo.bsa` is never opened. The game, seeing one merged Data, pairs it. The same gap covers an archive-only root: a higher root shipping a replacement `Foo.bsa` is never opened.
- **Evidence**: `pair_archives`: `let dir = Path::new(plugin).parent()...; listings.entry(dir).or_insert_with(|| ArchiveDirectory::new(list_dir(&dir))); names.paired(game, plugin)`. No other path opens a root's archives (grep `.archives`: only `commands/plugins.rs` counts and preflight).
- **Impact**: All of mod A's archived meshes, textures, sounds, scripts and materials are missing. Boot logs no warning. Preflight prints "no enabled plugin pairs with it, so it does not open", which names the wrong cause. The T10.vfs catalog reason ("as the virtual filesystem presents them") does not hold for archives. Workaround: pass every archive flag by hand.
- **Related**: #6670, LMC-AST-002, LMC-ID-012
- **Suggested Fix**: Build the pairing listing from the merged top level of the unmanaged root plus enabled roots (the higher root wins a file name), keeping the plugin's own directory for plugins outside every root.
- **Test to run**: temp roots A{Foo.esp (TES4 mastering FalloutNV.esm), Foo.bsa} and B{Foo.esp}; run `--master <Data>/FalloutNV.esm --mod-root A --mod-root B --esm Foo.esp --plugin-report`. Expected defect: `B/Foo.esp` is in the order and no paired line names `Foo.bsa`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
