# #7664: FO4 material sources (junk breakdown and surplus)

State: OPEN
Labels: documentation, verification, gameplay, game:fo4

Part of #7654. PRD [§9 Phase 0](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/crafting-support.md#9-delivery-sequence).

## Problem Statement
Fallout 4's crafting system uses a two-stage material source: the workshop junk store (first), then the player's inventory (second). The interim rule (§6.1) specifies that loose components are spent first, then whole junk items are broken down, and surplus returns to the workshop (or player inventory outside a settlement). A retail trace is still owed for the precise breakdown order, exclusions, and surplus destination.

## Evidence Gaps
- No documented source specifying the exact order of component spend, junk breakdown, and surplus destination
- The §6.1 interim rule (PRD rev 18) is unconfirmed against retail data
- The CK's `RemoveComponents` function walks container items in stored order, but the exact order and return behavior is unverified
- Settlement workshop junk sharing between connected settlements is unclear

## Acceptance Criteria
- [ ] Source documentation: locate original-engine behavior for junk breakdown and surplus from CK, xEdit, or retail trace
- [ ] Breakdown order: confirm the stored-order walk for component extraction
- [ ] Surplus destination: confirm where surplus components return (workshop inventory vs. player inventory)
- [ ] Settlement sharing: confirm whether junk is shared between connected settlements and how totals are computed
- [ ] Retrace: document the source and update the verify register

## Related
- #7654 (parent — Crafting Support)
- #7661 (sibling — FO3 condition above 1.0)
- #7665 (sibling — FO4 modification link/swap/removal)
- #7655 (Phase 0 — design and census)

## Notes
The §6.1 interim rule was approved in PRD revision 18 based on community forum posts and the Fallout Wiki (not an accepted source). The exact breakdown order, surplus destination, and settlement sharing rules need retail trace confirmation.

## Reference Data Locations
- `/mnt/data/src/reference/falloutck-esp-wiki/` — Fallout CK (junk breakdown order)
- `/mnt/data/src/reference/uesp-wiki/` — UESP workshop documentation
- `/mnt/data/src/reference/Gibbed.Starfield/` — Starfield modification systems (comparative)
