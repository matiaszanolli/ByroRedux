# AI-2026-12-31-D3-01: Standing up out of furniture can put the walker through an adjacent wall

[GitHub issue #8202](https://github.com/matiaszanolli/ByroRedux/issues/8202) · medium, ai, gameplay, bug

The blocked step substitutes the first clear standing position and clears blocked. The probe checks the destination column, leaving any partition between the two positions unchecked.

### Trigger
Any title, interior seat handover with walker embedded in a bed and moving toward the neighboring room across a thin wall. Any time, no save required.

### Location
`byroredux/src/systems/locomotion.rs:374-382,427-456` (`step_toward_detailed`, `stand_up_point`), `byroredux/src/scene/character_spawn.rs:121-147` (`probe_walkable_floor_in`)

### Evidence
`audit_probe_stand_up_through_wall` — The step ended at x=72 with blocked=false. Bed spans X/Z ±40, height 60. Wall spans X 45–48, height 400, Z ±500. Start at (0, OFFSET, 0) heading +X. At 72 BU the 20 BU radius capsule clears both colliders. The existing tests separate the embedded bed from the free-standing wall.

### Impact
A walker can cross a partition in one step even when its intended route is blocked.

### Suggested Fix
Reject candidates separated from the start by a second solid. Account for the initially embedded furniture and keep searching the ring for an exit on the actor's side. Add the combined geometry fixture.

### Related
cbef57d38. The choice of recovery point is NPC logic. No defect in the physics sweep is asserted.

## Audit source
AI-2026-12-31-D3-01 · 3 (locomotion) · `docs/audits/AUDIT_AI_2026-12-31.md` at `c8e3042f9` (audited code). The named probes ran in a disposable checkout. They are synthetic fixtures outside the repository test suite.

## Completeness Checks
- [ ] **SIBLING** — Check both embedded furniture and an adjacent independent collider.
- [ ] **LOCK_ORDER** — Preserve TypeId-sorted acquisition if lock scopes change.
- [ ] **TESTS** — Add a regression test for the trigger and expected outcome above.
