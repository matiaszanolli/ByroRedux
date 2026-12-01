# #7688 AI-3-05: A relocated actor's `EditorPlacement` and `EditorLocation` are re-stamped as its ledger arrival pose, not its authored placement

**Labels**: medium,ai,gameplay,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM
- **Dimension**: 3 (cross-cell travel × Near Editor Location)
- **Location**: `byroredux/src/cell_loader/relocated.rs:681-709` (`relocated_in` rewrites `placed.position/rotation`); `byroredux/src/npc_spawn/resumable/mod.rs:389-395` (`EditorPlacement { translation: ref_pos }`); `byroredux/src/cell_loader/references/synth_child.rs:73-82` (`EditorLocation` from the spawn `Transform`); `byroredux/src/save_io/registry_completeness_tests.rs:708`; `crates/core/src/ecs/components/eat_sleep.rs:57-61`
- **Status**: NEW
- **Trigger**: FNV/FO3/Skyrim persistent actor that crosses a load door (Travel hop, follower, scripted `MoveTo`) and is then given a Near Editor Location package (424 FNV / 72 FO3 Sandbox, Travel `HorseGoHome`/`SE45zReturnHome` style, Guard, Wander, Eat/Sleep), or a script calls `MoveToMyEditorLocation` / `GetStartingPos` on it.
- **Description**: `spawn_relocated` feeds the reference loader a `PlacedRef` whose position is the ledger pose, and `spawn_placement_root` stamps `EditorPlacement.translation = ref_pos`, `stamp_quest_reference` stamps `EditorLocation` from the spawned `Transform`. For a relocated actor both are therefore the arrival pose (the far side of the door), while the component docs and the save allowlist say "the actor's authored ACHR/ACRE position, never moved". The "Near Editor Location" packages (#5391, #7225, #7254, #7262) and `MoveToMyEditorLocation` anchor on them, so the actor treats the foreign door as home. `route_toward` takes only a destination reference (`target: Option<u32>`), so a Near Editor Location Travel is never routed home through the doors either.
- **Impact**: an actor that has left its home cell never walks home on a "return to editor location" package; its sandbox/guard/wander anchor is the door it arrived through.
- **Suggested Fix**: stamp both from `index.cells.locate_refr(actor)` (the load-order placement) when the spawn is a ledger spawn (`RelocatedSpawning`), and let `route_toward` take the editor placement as a destination for a Near Editor Location Travel.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
