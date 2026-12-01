# #7702 AI-3-08: `seat_arrived_travelers` walks the last steps to a seat without the crippled-leg multiplier; the `WalkSpeed` fallback is hand-rolled at three more sites

**Labels**: low,ai,gameplay,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 3 (locomotion speed)
- **Location**: `byroredux/src/systems/travel.rs:604`; `byroredux/src/limbs.rs:98`; `byroredux/src/systems/eat_sleep.rs:369`
- **Status**: NEW
- **Trigger**: FNV, a Travel-to-furniture actor (Doc Mitchell's chair pattern) with crippled legs at the moment it approaches the marker.
- **Description**: `limbs::actor_walk_speed` exists because "a mover that reads `WalkSpeed` itself has to remember the multiplier" (INC7-3); `seat_arrived_travelers` reads `WalkSpeed` with its own `map_or(LOCOMOTION_WALK_SPEED, ..)` and never multiplies. Every other mover applies `locomotion_mult` (`travel.rs:399`, `wander.rs:423`, `follow.rs:188`, `guard.rs:250`, `escort.rs:269`, `flee_package.rs:128`, `eat_sleep.rs:370`, `find_package.rs:377` via `actor_walk_speed`). The one-home guard `ai_package_defaults_have_one_home_each` scans only for `.map(|s| s.0)\n`, so the three `map_or`/`unwrap_or` spellings (`travel.rs:604`, `limbs.rs:98`, `eat_sleep.rs:369`) do not trip it.
- **Impact**: cosmetic speed on a short approach.
- **Suggested Fix**: call `limbs::actor_walk_speed` at `travel.rs:604`; make `limbs.rs:98` use `WalkSpeed::or_default`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
