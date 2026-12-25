# #8108 FNV-D2-2026-12-25-01: A templated leveled actor is picked at its shell's level, never the player's, and its `XLCM` modifier is ignored

Labels: medium, esm-plugin, gameplay, bug, game:fnv, legacy-compat

- **Severity**: MEDIUM
- **Dimension**: 2 (mechanism owner `/audit-character` / `/audit-esm`)
- **Location**: `crates/plugin/src/equip.rs:820-821` (`ResolvedNpc::resolve`), `walk_inherited_records`, `equip.rs:915` (`with_player_level`); `crates/plugin/src/esm/cell/placed_decode.rs:315`
- **Description**: Most New Vegas levelled enemies are an `NPC_` / `CREA` shell whose `TPLT` chain runs through an `LVLN` / `LVLC`. The walk is given the shell's level, usually 1, so it can only choose level-1 entries. `with_player_level` changes only the reported level. `XLCM` is read for Oblivion only. A reference whose base is the list itself does use the player's level (#7811), so the two routes disagree.
- **Evidence**: A walk of `FalloutNV.esm` mirroring the resolver finds 939 `ACHR` and 178 `ACRE` placements (1,117) crossing a list with entries above the shell level; 1,098 of them have shell level 1. Example: `ACHR 0017B592`, base `VHDLegionPowerPlant01Legionary`, list `EncVHDCLLegionary` with entry levels 1, 13, 16, 19, 21, 24, 27, 30, 33. 275 list-resolved placements author `XLCM`.
- **Impact**: At any player level these placements give the lowest-tier actor, with its stats, gear, model and death item.
- **Related**: #7811, #7935; `crates/scripting/src/encounter_level.rs`
- **Suggested Fix**: Pass the spawn level (player level, clamped by the encounter zone, times the `XLCM` multiplier) into the template walk, and persist the pick as `LeveledActorPicks` does. The code documents highest-eligible selection as deliberate, and the GECK rule was not re-fetched: confirm it before implementing.

From `docs/audits/AUDIT_FNV_2026-12-25.md` (HEAD `43035208a`).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
