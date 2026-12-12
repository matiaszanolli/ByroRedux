# #7665: FO4 modification station link, swap, and removal

State: OPEN
Labels: documentation, verification, gameplay, game:fo4

Part of #7654. PRD [§9 Phase 0](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/crafting-support.md#9-delivery-sequence).

## Problem Statement
Fallout 4 modification operations target a selected item instance, change its quality/condition/modifications, and can return the replaced modification as a loose item. The link between a modification recipe and the item it modifies is established through the item's `OMOD` target type, attach point, and mod-association keywords. A retail trace is still owed for swap/removal behavior and the bench-to-class rule.

## Evidence Gaps
- No documented source specifying the exact link establishment between modification recipes and item instances
- The swap/removal return behavior (returning the replaced modification's loose item vs. losing it) is unverified
- The bench-to-class rule (weapons vs. armor benches listing appropriate modifications) is unconfirmed
- Power-armor and robot benches are not built; no source names the rule for partition by attach point

## Acceptance Criteria
- [ ] Source documentation: locate original-engine behavior for modification linking, swap, and removal from CK, xEdit, or retail trace
- [ ] Link establishment: confirm how modification recipes are offered for item instances
- [ ] Swap/return behavior: confirm whether the replaced modification is returned as a loose item or lost
- [ ] Bench-to-class rule: confirm the partition of weapons/armor benches by attach point or editor ID
- [ ] Power-armor/robot benches: document why these are not built (data gap)
- [ ] Retrace: document the source and update the verify register

## Related
- #7654 (parent — Crafting Support)
- #7661 (sibling — FO3 condition above 1.0)
- #7664 (sibling — FO4 material sources)
- #7670 (later promotion — CRAFT framework, Q2)
- #7788 (modification stat effects beyond Attack Damage and Weight)

## Notes
The corpus §8 and design draft note that only Attack Damage (property 28) and Weight (property 4) are modelled for modification stat effects; all other property changes leave the authored value unchanged. Two stat effects are modelled: weapon Attack Damage and armor Weight, both using summed MUL+ADD rows with a community-level rule (not the Creation Kit or xEdit). Unmodelled: weapon weight, AP cost, armor rating, and the rest.

## Reference Data Locations
- `/mnt/data/src/reference/falloutck-esp-wiki/` — Fallout CK (modification linking and swap behavior)
- `/mnt/data/src/reference/Gibbed.Starfield/` — Starfield modification systems (comparative)
- `/mnt/data/src/reference/crates/plugin/src/esm/records/misc/recipe.rs` — RCCT/RCPE record structure
