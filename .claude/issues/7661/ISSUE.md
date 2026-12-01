# #7661 — Crafting Phase 0 verify: Fallout 3 crafted-weapon condition above 1.0

State: OPEN
Labels: enhancement, gameplay, game:fo3

Part of #7655 (crafting Phase 0 verify register, [corpus §7](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting-corpus.md#7-verify-register)); tracking #7654.

**Question.** Fallout 3's schematic workbench adds a crafted weapon with `player.AddItemHealthPercent <weapon> 1 weaponCondition`, where `weaponCondition = player.getav Repair / 100` times the schematic's bonus (1 for a `…Note10` copy, 1.25 for `…Note20`), then `if weaponCondition > 100, set to 100` ([corpus §4](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting-corpus.md#4-fallout-3-the-workbench-is-a-script)). The GECK documents the argument as a fraction (`0.85` is 85% health; [GECK *AddItemHealthPercent*](https://geckwiki.com/index.php?title=AddItemHealthPercent)), so the clamp never fires: a `…Note20` copy at Repair 100 passes 1.25, and the Bottlecap Mine and Nuka Cocktail branches pass 100.

What does the retail game do with a value above 1.0: clamp to 100% condition, store more than 100%, or something else?

Settle it from a source of the kind named below: a retail trace, the CK / GECK wikis, UESP, xEdit, or the shipped data. This repository and its issues are not a source for original behavior, and game executables are not decoded to settle it. If no source settles it, say so here and the requirement keeps its interim rule.

## Acceptance Criteria
- [ ] CRFT-SAVE-001 / PRD §7.2 FO3 row: a retail trace records the condition of a weapon created from a `…Note20` schematic at Repair 100, and of a weapon created at Repair 50 with a base schematic
- [ ] The corpus §4 and the verify register record the observed rule, with the trace as its source

