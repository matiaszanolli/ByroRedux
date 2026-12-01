# #7706 AI-4-08: A knockdown forgets the fight imperfectly: a second push drops the target, and an ambient fight comes back as a scripted one

**Labels**: low,ai,gameplay,combat,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 4 (scripted vs ambient combat marker handling, #5046; `release_actor_for_ragdoll` ordering)
- **Location**: `byroredux/src/systems/knockdown.rs:102` (`fighting` read from `AiCombatState`), `:117` (`down.insert(actor, KnockedDown { rested: 0.0, fighting })` replaces any earlier row), `:186-193` (get-up restores `AiCombatState` with no `AmbientEngagement`)
- **Status**: NEW (ordering itself verified correct, see Invariants)
- **Trigger**: FNV / FO3 / Oblivion, a hostile actor already in an ambient fight with the player: (1) `PushActorAway` twice within the actor's down time (a trap or script firing again): the second push reads `fighting` after the first already removed `AiCombatState`, so `fighting = None` overwrites `Some(target)`, and the actor gets up passive; (2) one push: the actor gets up with a fresh `AiCombatState` and no `AmbientEngagement` (hostility dropped the marker while it was down, `faction_hostility.rs:652-655`), so the restored fight has the scripted semantics and never disengages on lost contact.
- **Description**: `KnockedDown.fighting` is `Option<EntityId>`; the restore path cannot tell an ambient engagement from a scripted one and cannot keep an older value across a re-push.
- **Evidence**: `knock_down` always writes the row from the live `AiCombatState`; `get_up_system` inserts the state and calls `release`; nothing writes `AmbientEngagement` outside `faction_hostility.rs` and `Effect::StartCombat`'s remover.
- **Impact**: a pushed enemy either loses its fight or fights forever (until the target dies or the cell unloads). Rare.
- **Related**: #4816, #5046, #6230.
- **Suggested Fix**: keep the existing `fighting` when a `KnockedDown` row already exists, and store a `was_ambient: bool` beside it so the get-up re-stamps `AmbientEngagement`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
