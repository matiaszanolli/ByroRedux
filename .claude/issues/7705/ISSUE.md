# #7705 AI-4-07: `AiSuspended` has three owners with no arbitration, and `ForceFlee` runs an incapacitated actor

**Labels**: low,ai,gameplay,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 4 (script-driven actor states; "restrained vs unconscious exclusivity" family)
- **Location**: `byroredux/src/systems/flee.rs:89-118` (`start_flights`: only `Dead` is checked; inserts `AiSuspended`), `:171-183` (`done` removes it unconditionally), `byroredux/src/systems/knockdown.rs:113-120` (inserts) and `:197-204` (`release` removes unconditionally), `byroredux/src/systems/flee.rs:123-170` (`run_flights` steps `Transform`, no incapacity check)
- **Status**: NEW
- **Trigger**: FNV / FO3 / Oblivion: (a) `ForceFlee` on an essential NPC already in bleedout, an actor under `SetUnconscious 1`, or an actor ragdolled by `PushActorAway`; (b) `PushActorAway` on an actor that is mid-flight; (c) either command's end while the other is still running.
- **Description**: `AiSuspended` is a bare marker, not a counted claim. `flee_system` never consults `collect_unconscious` (so a bleeding-out, unconscious or knocked-down actor gets a `FleeState` and walks `Transform` away from the threat; with `KnockedDown` it also fights the ragdoll write-back). A flight that ends while the actor is still down removes `AiSuspended`, so the ambient pass reinstalls a package under the ragdoll; a get-up that ends while a flight runs removes it from a fleeing actor, so the package is reinstalled and the flight and the package mover both step `Transform` (the double-movement shape the skill names).
- **Evidence**: `start_flights` only guards `world.has::<Dead>(actor)`; `done` and `release` call `AiSuspended` remove with no check for the other component; `grep -rn 'collect_unconscious' byroredux/src` lists `ai_package`, `faction_hostility`, `combat_ai`, `npc_dialogue`, `script_requests`, `use_weapon_package` and not `flee.rs` / `knockdown.rs`.
- **Impact**: low reach (needs two scripted states on one actor); the result is a sliding or doubled-movement actor until the flight is cornered (1 s) or the package changes.
- **Related**: #6230, #6467, #7464 (cornered clock), AI-2-03 (the same double-writer shape).
- **Suggested Fix**: `start_flights` returns early for `is_incapacitated(actor)` and for `KnockedDown`; make the two removers check the other owner (`!has::<FleeState>` / `!has::<KnockedDown>`) before removing `AiSuspended`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
