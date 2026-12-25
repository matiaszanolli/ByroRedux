# #8109 FNV-D4-2026-12-25-01: A package handover in the pause between volleys leaves the NPC in the crouched reload pose

Labels: medium, animation, ai, gameplay, bug, game:fnv, legacy-compat

- **Severity**: MEDIUM
- **Dimension**: 4 (mechanism owner `/audit-ai`)
- **Location**: `byroredux/src/npc_spawn/ai_package.rs:993-995`; `byroredux/src/systems/script_requests.rs:257-322`
- **Description**: A `Crouch To Reload` actor has its `AnimationPlayer` replaced by the sneak reload clip, and the previous clip is remembered only in `UseWeaponRun::crouch`, which `end_run` restores. `clear_ambient_behavior` removes the component without that step. Schedule handovers and `suspend_ambient_behavior_for_combat` both go through it.
- **Evidence**:
  ```rust
  if world.has::<UseWeaponPackageStarted>(actor) {
      remove_component::<crate::systems::script_requests::UseWeaponRun>(world, actor);
  }
  ```
  By reading, the record is also lost when `runs.insert` overwrites a run with `crouch: None` (`script_requests.rs:66`), and when a combat take holds the player as the pause ends. 13 of 84 `PKW3` packages in `FalloutNV.esm` set Crouch To Reload, among them `HVInitiateTargetPractice` (8 bases), `MisfitsRiflePractice` (4 bases) and six Ranger sniper-lane packages.
- **Impact**: The actor can stay crouched after the package ends, until something replaces its idle or a cell reload rebuilds it. Not reproduced in a running engine.
- **Related**: AIP-UW-006, #6467
- **Suggested Fix**: Have `clear_ambient_behavior` call the same restore as `end_run`, carry `crouch` across a run replacement, and add a handover-during-pause test.

From `docs/audits/AUDIT_FNV_2026-12-25.md` (HEAD `43035208a`).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
