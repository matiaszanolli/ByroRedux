# #7683 AI-2-03: A `ForceGreetDirective` stamped by the guard rush, the witness alarm or `StartConversation` is walked on top of the actor's running package mover (and a seated actor slides in its sit pose)

**Labels**: medium,ai,gameplay,dialogue,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM
- **Dimension**: 2 (Force-greet; one behavior per actor; "a package mover still running" = double-moving actor)
- **Location**: `byroredux/src/crime.rs:173-178` (`raise_alarm`) and `:852-856` (`rush_wanted_player`), `byroredux/src/systems/forcegreet.rs:92-97` (`scripted_conversation_system`), `byroredux/src/systems/forcegreet.rs:187-263` (the walk; no `Seated`, package or mover check)
- **Status**: NEW
- **Trigger**: Oblivion, FO3 or FNV with a `CrimeModel` (player scope): a witnessed crime (alarm: `iNumberGuardsCrimeResponse` nearest guards) or a bounty at `rush_bounty` with a guard that sees the player, where the guard is running Patrol / Wander / Guard / Travel / Eat / Sandbox (every Oblivion town guard has a package) or sits Seated; or an ObScript `StartConversation player` on an actor that is Sandbox-seated. Game hour any.
- **Description**: Only the ambient `Dialogue` arm and the console door make the directive the actor's behavior. The three other installers insert it on an actor that still carries its package components. `forcegreet_system` (Update) steps `Transform` toward the player; the package mover (PostUpdate) then steps the same `Transform` toward its own goal from where the greeter left it; both rewrite the shared `NavPath` with different goals each frame. Nothing in `forcegreet.rs`, `wander.rs`/`patrol.rs`/`guard.rs`/`travel.rs` reads the other (grep: no mover references `ForceGreetDirective`; `forcegreet` has no `Seated` or package check). The net step is the vector sum of two walks: a Guard-procedure guard is pulled back within its leash every frame, an opposed Patrol/Wander leg stalls the approach, and a held-stuck greeter then opens "in place" up to `STUCK_GREET_GRID_REACH` (2 cells) from the player. A `Seated` actor slides across the room in its parked sit pose and keeps `Seated` and its seat reservation.
- **Evidence**: `crime.rs:175-177` `directives.insert(guard, ForceGreetDirective { .. })` with no `clear_ambient_behavior` / `suspend_ambient_behavior_for_combat`; `forcegreet.rs:237-259` `cached_walk_step(.. player_pos ..)` then `Step::Walk`; compare `find_package.rs:406-415`, which stamps the directive but also sets `progress.done = true` so its own mover stops, and `begin_conversation` (`random_conversation.rs:491`), which suspends first.
- **Impact**: The guard response (the core consequence of a crime on Oblivion/FO3/FNV) arrives late, from the wrong place, or as an arrest greeting from up to ~8,000 units away; a quest NPC addressed by `StartConversation` while seated glides in its sit pose.
- **Related**: #5367, #5392, #5452, #5373; `/audit-gameplay` Dim 2 owns the dialogue it opens.
- **Suggested Fix**: Make the three installers go through one `install_force_greet(world, actor, directive)` that first calls `suspend_ambient_behavior_for_combat` (un-seats, clears movers and `NavPath`), as `begin_conversation` does; the package reselects on its next tick once the directive is consumed.
- **Also traced as**: AI-3-03 (Dim 3), kept verbatim under "Merged duplicates".

## Also traced as AI-3-03

Independently traced by another dimension of the same audit:

- **Severity**: MEDIUM
- **Dimension**: 3 (one mover per actor)
- **Location**: `byroredux/src/crime.rs:175-178` (guard rush stamp); `byroredux/src/systems/forcegreet.rs:223-285`; nothing in the `byroredux/src/systems/` movers (wander, guard, patrol, travel, follow, escort, eat_sleep, sandbox, find_package) reads `ForceGreetDirective`
- **Status**: NEW
- **Trigger**: FNV/FO3/Oblivion, any town with guards running Wander, Patrol or Guard packages (e.g. an NCR trooper / Primm-class guard), player commits a witnessed crime with a bounty at or past the rush threshold; or ObScript `StartConversation` / `dialogue.forcegreet` on an actor that is mid-package.
- **Description**: `raise_alarm` and the other stampers only insert the directive; they do not suspend the actor's ambient behavior (contrast `random_conversation.rs:489-493`, which calls `suspend_ambient_behavior_for_combat` for exactly this reason, and the combat start). `forcegreet_system` (Update) walks the carrier to the player and writes `Transform`; later in the same frame the PostUpdate mover for the actor's installed procedure steps it toward its own target and writes `Transform` again. For Wander/Patrol that is a vector sum of two strides per frame; for Guard (leash) the greet step is undone by the walk-back at the leash edge. Either way the greeter stalls or arrives late; with the leash case the stall is "resolved" by the stuck clock in `forcegreet` (`advance_stuck_repick`, `forcegreet.rs:250`), which opens the greeting in place wherever it stopped when that is within `STUCK_GREET_GRID_REACH` (2 exterior cells) of the player.
- **Evidence**: `ambient_ai_package_system` only skips re-selection for held actors (`ai_package.rs:1503-1506` covers `ConversationHold`, nothing covers the directive); `forcegreet_system_inner` does not call `clear_ambient_behavior`/suspend. The Skyrim Dialogue arm avoids it by construction (one behavior per actor), the external stampers do not.
- **Impact**: guard-rush and scripted force-greets approach at the wrong speed/path or from the wrong place; a guard behind a leash greets from afar.
- **Related**: `/audit-ai` Dim 4 (guard rush rules) owns the trigger; this is the mover side.
- **Suggested Fix**: have the movers (or `ambient_package_may_run`'s gate) skip an actor carrying a `ForceGreetDirective`, or suspend the ambient behavior when the directive is stamped by a non-package source.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
