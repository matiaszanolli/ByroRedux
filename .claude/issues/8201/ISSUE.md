# AI-2026-12-31-D2-03: Find alternates between a furniture pivot and its free seat

[GitHub issue #8201](https://github.com/matiaszanolli/ByroRedux/issues/8201) · medium, ai, gameplay, bug, game:fnv

Every tick tests the distance to the piece before considering its marker. The final approach is never recorded as a separate leg.

### Trigger
FNV-style type-11 Find, open floor, any active hour. Actor and chair pivot at x=0, sole free marker x=200, default speed 100, dt 0.5, no obstacles. Synthetic fixture based on a_furniture_search_leaves_the_actor_seated_on_a_marker_of_the_nearest_piece.

### Location
`byroredux/src/systems/find_package.rs:69, 363–395, 445–465, 489–493` (`drive_find_packages`, `classify_arrival`), `byroredux/src/systems/eat_sleep.rs:77, 630` (`seat_at_marker`)

### Evidence
`audit_probe_find_oscillation` — The last ten positions alternated between 50 and 100. Both done and seated remained false. Find needs to be within 80 of the pivot before seating runs. Seating needs to be within 64 of the marker. The two regions are disjoint. At x=50 the actor walks to x=100 toward the marker. At x=100 the pivot fails the first test and the actor walks back to x=50.

### Impact
A reachable free seat cannot complete the Find. Even if the held timer drops the piece the next search can select it again.

### Suggested Fix
Persist the selected marker approach or steer directly to a viable marker on the chosen piece. Keep reservation, ownership and blocked-path checks. Add the offset-marker case alongside the pivot and wall fixtures.

### Related
AIP-FIND-001. #8176 asks about the original games. #7851 covers a different navigation case.

## Audit source
AI-2026-12-31-D2-03 · 2 (procedures) · `docs/audits/AUDIT_AI_2026-12-31.md` at `c8e3042f9` (audited code). The named probes ran in a disposable checkout. They are synthetic fixtures outside the repository test suite.

## Completeness Checks
- [ ] **SIBLING** — Exercise near and offset markers with and without obstructions.
- [ ] **LOCK_ORDER** — Preserve TypeId-sorted acquisition if lock scopes change.
- [ ] **TESTS** — Add a regression test for the trigger and expected outcome above.
