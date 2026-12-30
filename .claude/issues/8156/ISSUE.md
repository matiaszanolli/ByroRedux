# #8156: Enemy Health on the HUD

Labels: enhancement, low, game:fnv, character

## Parent issue — Enemy Health on the HUD

Tracks the [Enemy Health on the HUD PRD](../prd/enemy-health-hud.md) (ACTIVE). Implements a targeted-actor Health feed on the HUD for Fallout: New Vegas, composing perk entry point 47 (*See Enemy Health*).

Phases:
- Phase 0 — HUD targeting survey and decisions (no engine code)
- Phase 1 — Targeted-actor Health feed
- Phase 2 — Perk composition

Requirement IDs: EHH-HUD-001/002, EHH-PERK-001.
Perk catalog row 47 moves from Blocked (#8149) to Consumed.

## Acceptance Criteria

- The §3 inventory table's "Today" column is dated and each verify item cites a source or a filed issue (EHH-HUD-001, EHH-HUD-002)
- An HUD test targets an actor and asserts the displayed Health equals the CHARAL-composed value, clearing when the target changes (EHH-HUD-001, EHH-HUD-002)
- The catalog row for hook 47 reports Consumed and a perk test shows LivingAnatomy gating the feed (EHH-PERK-001)

