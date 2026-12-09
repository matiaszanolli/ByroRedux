# #7956 — Plugin test paths: the Skyrim LE default names a missing directory, so the AI package census skips Skyrim LE

Labels: low, bug, test-gap, esm-plugin, game:skyrim

**Severity**: LOW. Real-data coverage gap; no engine impact.

Found during the 2026-12-09 `/audit-sync` (f4dbde87b..4d8be3be9).

`SKYRIM_LE_DEFAULT` in `crates/plugin/src/esm/test_paths.rs` (added in d20818e7c) is `/mnt/data/SteamLibrary/steamapps/common/Skyrim/Data`. That directory does not exist on the development machine: the 2011 Skyrim is installed in a Wine prefix (`.claude/commands/_audit-common.md`, game data paths). Every other Skyrim LE real-data helper falls back to that Wine prefix:
- `crates/nif/tests/common/mod.rs`
- `crates/bsa/tests/bsa_real.rs`
- `crates/hkx/src/animation.rs`
- `crates/plugin/tests/lod_family_census.rs`

Only the plugin crate's accessor points somewhere else.

The accessor's only caller is `crates/plugin/tests/ai_package_census.rs` (`skyrim_le_esm()`). If `BYROREDUX_SKYRIMLE_DATA` is not set, `census_master` finds no master and goes through `require_or_skip`, so the census quietly drops its Skyrim LE leg.

## Suggested fix
- Point `SKYRIM_LE_DEFAULT` at the same Wine prefix the other crates use, or share one constant with them.
- Update `data_dir_accessors_fall_back_to_their_documented_default_when_unset` in the same file if it pins the value.

## Completeness
- [ ] **TESTS**: `cargo test -p byroredux-plugin --lib test_paths` stays green
