# #8158: Ammunition Case Recovery

Labels: enhancement, low, game:fnv, character

## Parent issue — Ammunition Case Recovery

Tracks the [Ammunition Case Recovery PRD](../prd/ammo-case-recovery.md) (ACTIVE). Implements case recovery on fire for Fallout: New Vegas, composing perk entry point 57 (*Modify Chance for Ammo Item*).

Phases:
- Phase 0 — Ammo survey and decisions (no engine code)
- Phase 1 — Base case-recovery roll
- Phase 2 — Perk composition

Requirement IDs: AMR-RECOVER-001/002, AMR-PERK-001.
Perk catalog row 57 moves from Blocked (#8148) to Consumed.

## Acceptance Criteria

- The §3 inventory table's "Today" column is dated and each verify item cites a source or a filed issue (AMR-RECOVER-001, AMR-RECOVER-002)
- A recovery test fires shots and asserts casings return only when the roll succeeds, using the deterministic RNG (AMR-RECOVER-001, AMR-RECOVER-002)
- The catalog row for hook 57 reports Consumed and a perk test shows HandLoader/VigilantRecycler shifting the observed recovery rate (AMR-PERK-001)

