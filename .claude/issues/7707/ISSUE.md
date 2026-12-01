# #7707 AI-4-09: An attacker inside its reach never turns toward its target, so a target that circles it is struck from behind and (for an ambient NPC-vs-NPC fight) drops out of the sight test

**Labels**: low,ai,gameplay,combat,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 4 (combat pursuit v0; `detects` view cone)
- **Location**: `byroredux/src/systems/combat_ai.rs:203-235` (the strike and cooldown branches set `new_rotation: None`; only the chase branch calls `step_toward`)
- **Status**: NEW (the module doc lists "no animation" and "no path routing"; facing is not named)
- **Trigger**: any game, any cell: an NPC in melee reach of a target that moves behind it (the player strafing round a bandit, or one NPC in a cell with several enemies); in an ambient fight between two NPCs the target stays outside the attacker's `fDetectionViewCone` for `DISENGAGE_GRACE_SECS` (10 s) and `detects` (`sight::sees`, cone included) reports no contact, so the attacker disengages while still striking.
- **Description**: Rotation is written only in the chase branch. At reach the attacker keeps its heading and still emits a `HitEvent` every cooldown. The player-target path is shielded by the detection value's sound terms, but the NPC-vs-NPC path uses the sight test with the cone.
- **Evidence**: `combat_ai.rs:203-235`; `detection/sight.rs:100-106` `in_view_cone`.
- **Impact**: cosmetic plus a quiet ambient-disengage edge; no data corruption.
- **Related**: #4816 (disengage), `locomotion::facing` (the shared facing helper used by the package walkers).
- **Suggested Fix**: in the strike and cooldown branches set `new_rotation = Some(facing(dx, dz))` toward the target (the helper `script_requests::use_weapon_system` already uses).

---

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
