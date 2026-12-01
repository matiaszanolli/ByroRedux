# #7690 AI-4-03: A restrained actor still arms hostility, chases and strikes; the skill's "still talks and fights" contradicts the GECK and CK pages it cites

**Labels**: medium,ai,gameplay,combat,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM
- **Dimension**: 4 (restrained vs unconscious; skill-text premise)
- **Location**: `byroredux/src/systems/faction_hostility.rs:511-535` (`collect_unconscious` is the only incapacity filter, and it does not include `restrained`), `byroredux/src/systems/combat_ai.rs:90-165` (same set; the chase step moves any actor in `AiCombatState`), `byroredux/src/npc_spawn/ai_package.rs:1419-1424` (the one place `restrained` is read for an NPC), `crates/scripting/src/player_control.rs:132-175`
- **Status**: NEW (d349856b2 chose "it still talks and fights"; no issue)
- **Trigger**: FNV or FO3: any actor with `SetRestrained 1` that the hostility rules make an enemy of something in sight (GECK *SetRestrained*: "will not move from their current position, or enter combat, but will continue to 'think' ... and go into dialogue"). Skyrim: the same actor still moves (CK *SetRestrained - Actor*: "will not move from their current position, but will continue to 'think' ... and go into dialogue"; the Skyrim page says nothing about combat). Oblivion's `Games::Any` registration applies the same flag.
- **Description**: The ambient pass stops a restrained actor's package, but `faction_hostility_system` arms it like any perceiver, and `npc_combat_ai_system` then runs `step_toward` on its `Transform` every frame and lands strikes. A tied-up prisoner whose faction is hostile to the player (or to a neighbour) walks to the target. Both wiki pages say the actor does not move; the GECK page also says it does not enter combat. The code comment and skill text ("restrained ... still talks and fights") are the opposite of the cited source, and the "restrained vs unconscious exclusivity" the skill asks about is correct (`set_restrained` / `set_unconscious` clear each other, `player_control.rs:160-175`).
- **Evidence**: `grep -rn 'restrained' byroredux/src --include='*.rs'` outside tests: `ai_package.rs:1422`, `systems/character.rs:204` (the player's own movement) and nothing in `faction_hostility.rs` or `combat_ai.rs`; `combat_ai.rs:90` calls `collect_unconscious`, whose body (`player_control.rs:245-285`) gathers `unconscious`, `AiSuspended`, `SetActorsAI 0` and bleedout, not `restrained`.
- **Impact**: scripted captives, bound NPCs and cutscene-restrained actors (a prisoner the player is meant to free) attack or walk off when anything hostile is near, breaking the scene the script set up.
- **Related**: #5017 (unconscious), d349856b2, `docs/engine/` has no restrained row.
- **Suggested Fix**: treat `restrained` as "will not move": drop the restrained actor's combat in `npc_combat_ai_system` (no chase; no strike on GECK games), and skip it as a perceiver in `faction_hostility_system` on Fallout; fold it into one `ai_may_move` helper with the unconscious set. Correct the skill sentence.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
