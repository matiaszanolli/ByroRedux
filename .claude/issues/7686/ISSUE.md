# #7686 AI-3-01: A save taken while a traveler is Routing restores `TravelState` without `CrossSpaceHop`; the hop is never re-chosen (the #6925 fix rests on a false premise)

**Labels**: medium,ai,gameplay,save-load,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM
- **Dimension**: 3 (cross-cell travel × save)
- **Location**: `byroredux/src/systems/travel.rs:305-311, 323, 400-401, 452-453, 522-527`; `byroredux/src/save_io/registry.rs:131-132, 369-370`; `byroredux/src/save_io/registry_completeness_tests.rs:587`; `byroredux/src/cell_loader/relocated.rs:477-487`
- **Status**: NEW (the premise of closed #6925's fix does not hold; same symptom as #6925)
- **Trigger**: any game with persistent Travel actors whose destination is in another space (FNV Goodsprings Sunny/VCG02-style, FO3, Skyrim). Player saves (or autosaves) while such an actor is walking to its load door, or while it is fading at the door. Load the save (cold boot or in-process).
- **Description**: `CrossSpaceHop` is `NOT_SAVED_BY_DESIGN` on the stated ground that the route "is chosen again from its package after a load". But `TravelState` is a saved delta column (`registry.rs:131`), and `travel_system_inner` only calls `route_toward` when the actor has **no** `TravelState` (`travel.rs:306-323`: `Some(s) => s.destination`, `None => route_toward(..)`). A Routing actor has already stored its door approach in `TravelState.destination` on its first tick, so after the load it has `TravelState` (door approach), no `CrossSpaceHop`, no `Traveled`. `route_toward` is never asked again, `door_hop` is false (reach 8 instead of 64, `travel.rs:400,452`), the actor walks to the approach point and is stamped `Traveled` by the ordinary arrival branch (`travel.rs:522-527`: `d.state.is_none() && !passed.contains`) with no hop and no relocation. #6925 removed the `Traveled`-while-fading shape, but the mid-fade save still restores `TravelState` (a fade tick leaves the previous `TravelState` in place, `travel.rs:513-519` only inserts `Some` states), so the symptom #6925 describes is reproduced through `TravelState` instead of `Traveled`.
- **Evidence**: `reseat_ambient_packages_after_restore` (`ai_package.rs:1335`) re-runs selection, which preserves runtime state when the winner is unchanged (`same_winner_preserves_runtime_state`), so nothing clears `TravelState`. The only tests are `relocated.rs:1377` / `travel.rs:951`, which pin "not Traveled while fading", not "after a load the actor still passes".
- **Impact**: the actor stands at the door with its Travel package marked done (`report_package_end` fires the package's End fragment, `travel.rs:536-547`), never reaching the destination space; it stays until the package window ends. Quest-driven cross-space Travel actors (the PRD's headline scenario) are the population.
- **Related**: closed #6925; `docs/engine/cross-cell-travel.md` §7 repeats the claim.
- **Suggested Fix**: after a load, if an actor has `TravelState` but no `CrossSpaceHop` and the package's destination is not resident, drop its `TravelState` (or let `route_toward` run whenever `TravelBehavior.target_form_id` is set and no hop exists), and add a save-mid-route unit test.
- **Merge check**: Verified at merge: `travel_system` takes a saved `TravelState.destination` as-is and calls `route_toward` only in the `None` arm (`travel.rs` ~306–323), so nothing re-chooses the `CrossSpaceHop` its NOT_SAVED reason promises.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
