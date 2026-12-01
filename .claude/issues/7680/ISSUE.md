# #7680 AI-1-02: *Continue If PC Near* (AIP-FLG-003) can never hold in a running game: the player entity has no `CellRoot`/`CellFormId`

**Labels**: medium,ai,gameplay,test-gap,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM
- **Dimension**: 1 (Selection flags)
- **Location**: `byroredux/src/npc_spawn/package_flags.rs:188-198` (`player_in_actors_cell`), used at `:216` (`kept_past_window`)
- **Status**: NEW
- **Trigger**: FNV (49 windowed packages carry the flag; 364 in total), FO3 (7 windowed of 89), Skyrim (4: `LucanValeriusTraderServices7x13`, `LucanBreakfast6x1`, ...). Any hour at which such a package's window closes while the player is in the same cell, e.g. FNV `MedicalClinicUsanagiFrontDesk13x11`, `FortEatDinner18x1`, `NellisBoomerTeacher*`.
- **Description**: the hold keeps the running package winning past its window "while the player is in the actor's cell". `player_in_actors_cell` resolves each side as `world.get::<CellRoot>(e).map_or(e, |r| r.0)` then `world.get::<CellFormId>(root)`. An NPC resolves to its cell root, which carries `CellFormId`. The player does not: the player is not cell-owned (`crates/scripting/src/cell_kind.rs` module doc: "The player is not cell-owned"; `player_body.rs:74`; `npc_dialogue`-era comments in `systems/story_events.rs:120` and `npc_spawn/loot_appearance.rs:1007`: "the player has no `CellRoot`"; `systems/cinematic.rs:2925` asserts nothing may stamp one). So `cell_of(player)` is `None` and `matches!((Some(a), Some(b)) ...)` is never true. Both unit tests (`continue_if_pc_near_holds_while_the_player_is_in_the_actors_cell`, `an_explicit_evaluate_package_releases_only_the_must_complete_hold`) insert a hand-made `CellRoot` on the player, which production never does: the dormant-gate shape (a guard green on a fixture the live path cannot produce).
- **Evidence**: `grep -rn "CellRoot(" byroredux/src` non-test hits stamp NPC/cell entities only (`cell_loader/load.rs:294,325`, `enabled.rs`, `created.rs`, `cinematic.rs` cart/horse); none stamps the player, and `stamp_cell_root_range(first..last)` covers only entities spawned inside one cell load, never the player (spawned at boot, `scene.rs:1266`).
- **Impact**: the flag's own purpose ("keep shops open while the PC is nearby") never happens: a shopkeeper/vendor package ends at its window edge while the player is browsing or in dialogue, and the actor walks off to the next package. Not a crash, and bounded to packages that carry both a closing window and the flag.
- **Related**: AIP-FLG-003 / #6656 (PRD says "shipped"; the "radius of nearby" verify item is separate). `/audit-gameplay` dedup: not in 11-22/11-23 reports.
- **Suggested Fix**: resolve the player's cell from the session contexts the engine already publishes (`CurrentCellRoot` for interiors, `CurrentExteriorContext` for exteriors, the way `story_events::player_cell_kind` does) instead of the player entity's own `CellRoot`; make the test insert no `CellRoot` on the player.
- **Merge check**: Verified at merge: no production code inserts `CellRoot` or `CellFormId` on the player; the only inserts are the tests in `package_flags.rs`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
