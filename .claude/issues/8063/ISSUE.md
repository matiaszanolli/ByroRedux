# #8063: TD1-2026-12-23-02: `systems/travel.rs::travel_system_inner` grew 241 to 295 code lines in two commits, has no size pin, and reaches brace depth 8

Labels: low, gameplay, ai, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 1 Complexity (function over 200 lines, growing; nesting)
- **Location**: `byroredux/src/systems/travel.rs:375-753`
- **Status**: NEW (searched `travel_system_inner`: only closed AI issues mention it)
- **Age**: 241 code lines at b83efe25f; 291 at 322ad7d14 (2026-12-16, #7818 furniture Travel goals + blocked-waypoint recovery, +50); 295 at 9c4394621 (2026-12-22, Near Linked Reference keyword, +4). It is the largest unpinned function that grew in the window.
- **Effort**: small
- **Description**: The function is three numbered passes already separated by scoped blocks and comments: Pass 1a resolves destinations (`:402-573`, one `for (entity, behavior) in behavior_q.iter()` over seven component queries), Pass 1b steps movement (`:584-684`, drains `scratch.pending` into `scratch.decisions`), Pass 2 applies the writes (`:689-753`: `write_back_walk`, hops, `reach_door`, `TravelState`). They communicate only through `TravelScratch` (`pending`, `decisions`, `hops`) plus two locals (`speaker`, `residency_generation`).
- **Evidence**: scanner: 241 -> 291 -> 295 code lines, max brace depth 8 at all three. The `*_inner` pattern next door (`npc_walk_animation_system_inner`, `eat_sleep_system_inner`, `escort_system_inner`) has the same shape and the same missing pin; those did not grow in the window.
- **Impact**: Both recent features landed in Pass 1a, which already holds the whole resolve decision tree at depth 8; the next Travel feature deepens it.
- **Suggested Fix**: three functions in `travel.rs`, `resolve_travel_destinations(world, scratch, &behavior_q, speaker, residency_generation)`, `step_pending_travelers(world, scratch)` and `apply_travel_decisions(world, scratch)`, each keeping its lock scope; leave `travel_system_inner` as the orchestrator (about 30 lines) and add pins for the four functions next to the `register_*` pins in `scheduler_access_tests.rs`, in the style of #6143. Read the lock order in the "Pass 1a" comment first: `PhysicsWorld` must not be acquired inside the Pass 1a scope (#2134); the split keeps that because the passes are already disjoint scopes.
- **Related**: #6143 (frame-driver pins), #7818.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
- [ ] **LOCK_ORDER**: Each extracted pass keeps its lock scope; `PhysicsWorld` is still not acquired inside the Pass 1a scope (#2134)
