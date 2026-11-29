# #7476: ECS-2026-11-28-D7-02: The same load path replaces `McmHelperStore` while `McmHost` persists, so MCM hotkeys stop working

**Labels**: medium,ecs,scripting,bug

Audit finding **ECS-D7-02** from `docs/audits/AUDIT_ECS_2026-11-28.md`, audited at `a8ee65d44`.

- **Severity**: MEDIUM
- **Dimension**: 7 (two coupled resources with different lifetimes)
- **Location**: `byroredux/src/mcm_files.rs` `install` (`insert_resource` at line 137); `crates/scripting/src/mcm/helper.rs` `note_config_quest`, `register_config_menus`, `hotkey_events`; `crates/scripting/src/mcm.rs` `mcm_registration_system`.
- **Status**: NEW (`e6b3615ad`, 11-23)
- **Confirmation**: read; not reproduced at runtime.
- **Description**: `McmHelperStore.keybinds` and `.config_quests` fill only at config registration. `McmHost` survives a cell load, so it still lists everything as registered. On Skyrim, `OnGameReload` (whose `configname` read is the only caller of `note_config_quest`) is raised only for quests not in `host.reloaded`. On Fallout 4, `register_config_menus` skips every mod already in `host.mods`. `hotkey_events` then finds no entry in `store.keybinds` and ignores the press without a message. The store's pending actions and open page are dropped too.
- **Impact**: after the first cell transition that follows registration, bound MCM hotkeys do nothing until a save is loaded.
- **Suggested Fix**: install the store once per session. If a load-order change requires a rebuild, reset `McmHost` with it. Test: register, run `populate_scene_runtime` again, press a hotkey.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (other dispatchers, gathers, resources or access rows)
- [ ] **TESTS**: A regression test pins this specific fix
