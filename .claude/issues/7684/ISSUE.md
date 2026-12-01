# #7684 AI-2-04: The M43 `DEAD` and `AOBJ` producers let an unconscious, bleeding-out, knocked-down or AI-disabled actor discover a body or react to an object

**Labels**: medium,ai,gameplay,quests,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM
- **Dimension**: 2 (M43 actor-side producers) with the Dim 4 rule "a new AI consumer that skips `collect_unconscious` is the finding"
- **Location**: `byroredux/src/systems/dead_body.rs:68-89` (observers from `faction_hostility::living_actors`, which filters only `Dead`), `byroredux/src/detection/sight.rs:94-106` (`sees_body`: `Dead` only), `byroredux/src/systems/attraction.rs:174-196` (actors filtered by `Dead` only)
- **Status**: NEW
- **Trigger**: Skyrim SE / LE (`DEAD` root) or Fallout 4 (`AOBJ` and `DEAD` roots), any fight that leaves a corpse near an essential NPC in bleedout, a `PushActorAway`/`ForceFlee` victim (`AiSuspended`) or an actor under `SetActorsAI 0`, or a restrained one inside `fSneakMaxDistance` and clear sight of the corpse.
- **Description**: `random_conversation` filters with `npc_refuses_dialogue` (dead, combat, unconscious, incapacitated) and the ambient system tears down the incapacitated. `dead_body_discovery_system` and `attraction_system` do not consult `collect_unconscious` / `is_incapacitated` at all. A bleeding-out actor is picked as the nearest "seeing" discoverer, raises `DEAD` with itself in `R1`, and `alert_on_discovery` turns a hostile downed actor Alert; an unconscious actor near an attraction object raises `AOBJ`.
- **Evidence**: grep of `unconscious|incapac|collect_unconscious` over `dead_body.rs`, `attraction.rs`, `sight.rs`: no hits. `living_actors` doc and body: `filter(|actor| world.get::<Dead>(*actor).is_none())`. Contrast `faction_hostility` and `ambient_ai_package_system` (`collect_unconscious`).
- **Impact**: Story-Manager quests that start on a discovery (guard investigations, comment quests) start with a downed actor as their alias and speak lines from it; the `discovered` set is spent on that body, so no capable actor reports it later.
- **Related**: #5017, #6287; Dim 4 owns `collect_unconscious` coverage of `faction_hostility` and the guard rush (`living_actors` has the same gap there).
- **Suggested Fix**: Collect `collect_unconscious` once per pass in both systems and drop those actors from `observers` / `actors`; better, fold it into `living_actors` so the guard rush and the mine blast inherit it (check each caller wants that).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
