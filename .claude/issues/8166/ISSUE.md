# Enemy Health on the HUD — Phase 2: Perk composition

[GitHub issue #8166](https://github.com/matiaszanolli/ByroRedux/issues/8166) · enhancement, low, game:fnv, character

## Phase 2 — Perk composition

Child of parent issue #8156 — [Enemy Health on the HUD PRD](../prd/enemy-health-hud.md).

Composes entry-point 47 over the feed and moves catalog row 47 to Consumed.

Exit: the catalog row reports Consumed and a perk test shows LivingAnatomy gating the feed.

## Acceptance Criteria

- Entry-point 47 (*See Enemy Health*) gates the enemy-health feed (shown iff the hook resolves true) (`EHH-PERK-001`)
- Catalog row 47 moves from Blocked (#8149) to Consumed with a `site:` pointing at the HUD feed call site (`EHH-PERK-001`)

