# AI-2026-12-31-D4-02: A paralyzed actor can start or continue a forced flight

[GitHub issue #8206](https://github.com/matiaszanolli/ByroRedux/issues/8206) · medium, ai, gameplay, bug, combat, scripting, game:fo3, game:fnv

The shared incapacitation check added paralysis under #8140. The separate flight check excludes knockdown, unconsciousness, restraint and disabled AI but misses paralysis.

### Trigger
Fallout 3 or New Vegas, any hour, reachable marker outside arrival range. Issue ForceFlee with a resident marker while Paralysis is positive, or apply the effect during a flight.

### Location
`byroredux/src/systems/flee.rs:90–95, 145–167, 214–220, 242–263` (`held_by_another`, `start_flights`, `run_flights`), `crates/scripting/src/player_control.rs:203–230` (`is_paralyzed`, `is_incapacitated`)

### Evidence
`audit_probe_paralyzed_actor_cannot_flee` — Both paralysis and incapacitation checks returned true. In 0.1 seconds the actor advanced ten units toward a marker 400 units away. `held_by_another` deliberately ignores AiSuspended because a flight owns that marker. It also omits is_paralyzed. A marker needs no detected threat and `run_flights` writes the cached step through apply_walk_step. The downed-actor fixture covers push, unconsciousness and restraint only.

### Impact
An immobilized actor still moves. Starting the flight also removes combat and suspends the current package.

### Suggested Fix
Check `is_paralyzed` in `held_by_another` so the start and continuation paths agree. Cover a paralyzed actor before the request and during an active flight.

### Related
#8140, #7705, #7863.

## Audit source
AI-2026-12-31-D4-02 · 4 (flee and incapacitation) · `docs/audits/AUDIT_AI_2026-12-31.md` at `c8e3042f9` (audited code). The named probes ran in a disposable checkout. They are synthetic fixtures outside the repository test suite.

## Completeness Checks
- [ ] **SIBLING** — Check new and ongoing flights alongside restraint and knockdown.
- [ ] **LOCK_ORDER** — Preserve TypeId-sorted acquisition if lock scopes change.
- [ ] **TESTS** — Add a regression test for the trigger and expected outcome above.
