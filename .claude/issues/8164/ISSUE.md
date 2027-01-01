# #8164: Ammunition Case Recovery — Phase 2: Perk composition

[GitHub issue](https://github.com/matiaszanolli/ByroRedux/issues/8164) · State at fetch: open · Labels: enhancement, low, game:fnv, character

## Phase 2 — Perk composition

Child of parent issue #8158 — [Ammunition Case Recovery PRD](../prd/ammo-case-recovery.md).

Composes entry-point 57 over the recovery chance and moves catalog row 57 to Consumed.

Exit: the catalog row reports Consumed and a perk test shows HandLoader/VigilantRecycler shifting the observed recovery rate.

## Acceptance Criteria

- Entry-point 57 (*Modify Chance for Ammo Item*) composes over the base recovery chance for HandLoader/VigilantRecycler perks (`AMR-PERK-001`)
- Catalog row 57 moves from Blocked (#8148) to Consumed with a `site:` pointing at the recovery call site (`AMR-PERK-001`)
