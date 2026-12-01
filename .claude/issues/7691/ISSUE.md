# #7691 AI-4-04: Crime witnesses, alarm responders, the guard rush and the detection fold ignore `collect_unconscious`, so a downed, bleeding-out or AI-disabled actor reports crimes and is sent to arrest

**Labels**: medium,ai,gameplay,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM
- **Dimension**: 4 ("a new AI consumer that skips `collect_unconscious` is the finding"); extends AI-2-04 from the Dim 2 report
- **Location**: `byroredux/src/crime.rs:72-82` (`witnesses`), `:156-166` (`raise_alarm` guard list), `:841-851` (`rush_wanted_player`), `byroredux/src/detection/tick.rs:183` (`detection_tick_system` evaluates every `living_actors` detector), all through `byroredux/src/systems/faction_hostility.rs:195-201` (`living_actors`, filters `Dead` only)
- **Status**: NEW (the witness / alarm / rush half; the `dead_body` and `attraction` half is AI-2-04 in this report)
- **Trigger**: Oblivion (`BountyScope::Player`): the player steals or strikes in sight of an NPC under `SetUnconscious 1` (quest-staged knock-outs) or `SetActorsAI 0`; the unconscious NPC faces the player inside `fSneakMaxDistance`, `evaluate` gives it level Seen (no incapacity input exists: `evaluate`'s inputs read `SleepBehavior` only), `witnesses()` counts it, a bounty is charged. Skyrim (`BountyScope::CrimeFaction`): an essential NPC in bleedout (`Bleedout`, in the set) in sight of a theft adds to its hold's bounty. Oblivion guards: `rush_wanted_player` and the `iNumberGuardsCrimeResponse` nearest guards include an unconscious guard, whose `ForceGreetDirective` `forcegreet_system` then consumes as a refusal (`forcegreet.rs:191`), which also burns the 30 s `waiting` slot (`crime.rs:857`) and one of the N alarm responders.
- **Description**: The CK *SetUnconscious* page (quoted in `ActorControlState`) says an unconscious actor "does not react to what it detects" and cannot yell alarms. Every AI-side consumer in the skill's list honours that; the crime reporting set does not, because it is built from `living_actors`. AI-2-04's suggested fix ("fold it into `living_actors`") is wrong for two callers: `systems/mines.rs:195` (`live_actors`) must still blast the downed, and `interaction.rs:538` (`add_perk_choice_actors`: Robotics Expert deactivates robots, including `AiSuspended` ones) must still see them. Filter at the decision consumers instead.
- **Evidence**: `grep -rn 'unconscious\|incapac\|Bleedout\|AiSuspended' byroredux/src/crime.rs byroredux/src/detection/` finds nothing; `living_actors` body is `filter(|actor| world.get::<Dead>(*actor).is_none())`; `living_actors` call sites: `crime.rs:74,159,841`, `detection/tick.rs:183`, `dead_body.rs:69`, `mines.rs:195`, `interaction.rs:538`.
- **Impact**: wrong crime consequences (bounty, alarm, flags) from actors that cannot see or speak; the stealth indicator also counts a sleeping-knocked-out NPC as a detector. Moderate, scene-dependent.
- **Related**: AI-2-04, #5017, #6287 (the scalar/bulk refusal split); `/audit-gameplay` owns the witness/jail rules, this owns who is in the roster.
- **Suggested Fix**: add `incapacitated_actors(world) -> Vec<EntityId>` (one `collect_unconscious` call) and have `witnesses`, `raise_alarm`, `rush_wanted_player`, the detection fold, `dead_body` and `attraction` subtract it; keep `living_actors` as the "alive" roster for mines and perk choices.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
