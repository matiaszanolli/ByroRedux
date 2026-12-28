# #8137 — MODS-2026-12-28-D3-02: A leveled list's chance-none global changed at runtime does not reach NPC spawn inventories

Labels: low,legacy-compat,gameplay,inventory,bug,game:fnv

- **Severity**: LOW
- **Dimension**: Handoffs (script global to leveled-list consumer)
- **Location**: `byroredux/src/npc_spawn/equip.rs` (`&|_| None` in the carry-list expansion)
- **Status**: Residual of #7830 (stated as a known limit in its closing comment; no follow-up found)
- **Mechanism**: leveled lists, `LVLG` · **Game**: FNV confirmed
- **Description**: Containers, death items and script `AddItem` pass the live globals. NPC carry-list expansion passes none and reads the shipped value. The comment says there is no world there, but the callers of `build_npc_equip_state` do have one.
- **Impact**: A mod that toggles a list from a script changes container loot but not the inventory of NPCs spawned afterwards, with no log line. A plugin that only overrides the GLOB record works.
- **Suggested Fix**: Pass a global lookup into `build_npc_equip_state`. Check whether outfit and worn-gear picks need it too.

Report: `docs/audits/AUDIT_MODS_2026-12-28.md` (audited at f73e48e36). Static finding, not reproduced at runtime.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
