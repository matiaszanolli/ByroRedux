# #7619: MODS-D3-04: When the session plugin (`--esm`) lives in a mod root, the default INI and every movie are looked up inside that root

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

with_esm rewrites a bare --esm to the resolved <root>/Mod.esp; esm_discovery_root returns that parent, which movie_path uses as <dir>/Video and read_default_ini takes .parent() of. Neither falls back to the base master's directory as interface_archive and menu_archive_args do.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Partly checked in code: the INI and movie lookups both start from the `--esm` file's own directory. The activation rewrite that puts that file in a mod root is the agent's reading. No engine run.
- **Dimension**: Handoffs (activated profile -> game-directory consumers)
- **Location**: `byroredux/src/video.rs:394-408` (`movie_path`); `byroredux/src/game_ini.rs:24-30` (`read_default_ini`); `byroredux/src/cli_args.rs:99-108`; the rewrite `byroredux/src/plugin_activation.rs:314-321`
- **Status**: NEW (the same defect was fixed for Scaleform in LMC rev 60 and is handled in `hud.rs:464`, not here)
- **Mechanism**: T10.vfs / LMC-ID-012 (normal profile shape); A1 for `Video\`
- **Game**: all with a profile whose last plugin is a mod's
- **Confidence**: CONFIRMED from code
- **Description**: activation resolves a bare `--esm Mod.esp` to `<modroot>/Mod.esp` (`with_esm`). `esm_discovery_root` returns that parent. `movie_path` then uses `<modroot>/Video`, and `read_default_ini` searches the parent of the mod root. The last plugin of an imported load order is a mod's, so this is the ordinary mod session.
- **Evidence**: `read_default_ini` callers: `video.rs:184` (start sequence, new-game movie), `scene/scene_runtime.rs:359` (`sCharGenQuest`), `music/translate.rs` via `music/mod.rs:240` (transition time), `music/mod.rs:469-480` (`default_music_volume`, `bMusicEnabled`), `save_io/live_load.rs:1514` (`SSaveGameSafeCellID`). `interface_archive` (`scaleform_hud.rs:458-460`) and `menu_archive_args` (`hud.rs:464`) fall back to the base master's directory; these two do not.
- **Second half**: `movie_path` takes one directory, never `loose_dirs(args)`, so a `Video\` file in any other mod root never plays, and with the plugin in a root the game's own movies are lost too. (The catalog has no video mechanism, so preflight reports `.bik` unclassified.)
- **Impact**: vanilla `PlayBink` / intro movies fail to resolve; Fallout 3's intro (set only in the INI) is not queued; INI values fall back to compiled defaults (music level 1.0).
- **Related**: #7336, LMC rev 60.
- **Suggested Fix**: derive the game Data directory from the unmanaged root (activation already computes it) for both, and resolve `Video\` through the loose roots, highest first.
- **To confirm at runtime**: `--master <Data>/Skyrim.esm --esm Campfire.esm --mod-root <mod root>/Campfire`, then `music.status` and a vanilla movie request.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
