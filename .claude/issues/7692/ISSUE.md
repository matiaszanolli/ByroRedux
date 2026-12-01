# #7692 AI-4-05: `ForceFlee`'s threat search can never name the player, so the "toward the player at level Seen" branch (SNK-USE-009) is dead

**Labels**: medium,ai,gameplay,scripting,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM
- **Dimension**: 4 (flee threat search; one awareness question)
- **Location**: `byroredux/src/systems/flee.rs:66-86` (`nearest_threat`), `byroredux/src/systems/faction_hostility.rs:234-240` (`actor_would_attack` returns `false` for an actor without `CombatDisposition`), `byroredux/src/npc_spawn/stamps.rs:40` (the only production stamp; the player is never stamped)
- **Status**: NEW
- **Trigger**: FNV / FO3 / Oblivion: a script `ForceFlee` on an NPC when the only hostile party in range is the player (shot at, or hostile faction) and nobody else fights the NPC. Example shape: any quest script that sends an NPC running from the player. The log line is `ForceFlee: actor N found no threat and stays`.
- **Description**: `nearest_threat` chains the player into the candidates on purpose (comment: "the player at the fleeing actor's level Seen, anyone else by the sight test"), then admits a candidate only if it has an `AiCombatState` targeting the actor or `actor_would_attack(other, actor)` holds. For `other == player` neither can be true: the player has no `AiCombatState` (NPC combat never targets "from" the player) and no `CombatDisposition`, so `actor_would_attack` returns false at its first line. The `detects(actor, player)` call (`player_seen_by`) is therefore unreachable for the player. GECK *ForceFlee*: "the actor analyzes its surroundings for potential threats, and flees if one is found"; the same page's no-threat case ("stand still for a few moments and then resume") is what the engine does for the player case.
- **Evidence**: `flee.rs:76-82` filter; `faction_hostility.rs:235-237` `let Some(disposition) = world.get::<CombatDisposition>(perceiver)... else { return false }`; test list in `flee.rs` has only `the_flight_line_runs_directly_away...` and `a_flight_that_gets_nowhere_is_cornered`; no test names a player threat.
- **Impact**: an NPC told to flee from a hostile player stays put; only NPC-vs-NPC flight works. The skill's "flee threat search goes through `detects`" is true of the call but vacuous for its main case.
- **Related**: AI-4-06 (same command), SNK-USE-009, #6150.
- **Suggested Fix**: for `other == player`, decide hostility from the actor's own side (`actor_would_attack(actor, player)` or the actor's stored `Awareness.hostile` toward the player) instead of the player's non-existent disposition; add a flee test with the player as the only threat.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
