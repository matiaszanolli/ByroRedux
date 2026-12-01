# #7700 AI-2-06: The Sandbox seat pass re-gathers every marker each frame while any sandboxer cannot seat (creatures never seat, actors with no chair in reach), and has no retry clock

**Labels**: low,ai,performance,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 2 (Sandbox seat; #3354 early-out; creatures-never-seat side effect)
- **Location**: `byroredux/src/systems/sandbox.rs:305-323` (`any_unseated` early-out, then `collect_marker_seats`), `:343-367` (per-actor `pick_nearest_seat` over all seats)
- **Status**: NEW (related: #3354 introduced the early-out, #5449 gave Eat/Sleep its `SEAT_RETRY_SECS` clock for the same shape)
- **Trigger**: any cell (FNV/FO3/Oblivion interiors and exteriors, Skyrim) with at least one Sandbox actor that never seats: a creature (#5495 gate, e.g. Vault 11a's mantises), an actor with no sit marker inside its radius, or all markers reserved. `SandboxBehavior` is never removed on a failed attempt, so `any_unseated` stays true for the cell's life.
- **Description**: #3354's early-out only fires when every sandboxer is seated. With one that cannot seat, every frame composes the world transform of every sit marker in the loaded set, and each unseated actor scans the whole seat list. Eat/Sleep and the Travel seat pass (`seat_arrived_travelers`, `travel.rs:575-611`, also un-clocked) already learned this (#5449).
- **Evidence**: `sandbox.rs:322` `collect_marker_seats(..)` runs after `any_unseated` returns true and before the creature skip at `:347`.
- **Impact**: CPU cost grows with furniture x unseated sandboxers each frame, in the populated cells the engine spends most time in. Not a correctness bug; flagged because the creature gate guarantees the early-out cannot hold in any cell that has a sandboxing creature.
- **Related**: #3354, #5449, #5495; `/audit-performance` may want the number.
- **Suggested Fix**: Give the Sandbox pass the same per-actor retry clock Eat/Sleep has (skip an actor for `SEAT_RETRY_SECS` after a failed pick) and drop creatures from the "needs a seat" scan before the early-out.

---

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
