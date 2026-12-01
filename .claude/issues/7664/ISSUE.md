# #7664 — Crafting Phase 0 verify: Fallout 4 material sources, junk breakdown and surplus

State: OPEN
Labels: enhancement, gameplay, inventory, game:fo4

Part of #7655 (crafting Phase 0 verify register, [corpus §7](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting-corpus.md#7-verify-register)); tracking #7654.

**Partly settled.** The Fallout 4 CK says a recipe's required items "will be consumed from the workbench first, then the player inventory" ([CK *Constructible Object*](https://falloutck.uesp.net/wiki/Constructible_Object)). Still open for CRFT-TXN-005:

- **Exclusions:** which items a recipe never draws from either source.
- **Junk breakdown:** when a component is short, how the game picks which junk items to break down, and from which source first.
- **Attribution and surplus:** where the extra components from a broken-down junk item go.
- **Linked settlements:** whether "the workbench" includes workbenches linked by supply lines.

Settle it from a source of the kind named below: a retail trace, the CK / GECK wikis, UESP, xEdit, or the shipped data. This repository and its issues are not a source for original behavior, and game executables are not decoded to settle it. If no source settles it, say so here and the requirement keeps its interim rule. A retail trace with controlled inventories is the expected source.

## Acceptance Criteria
- [ ] CRFT-TXN-005: a retail trace records, for one component recipe, the before and after counts of loose components and junk in the workbench and the player inventory, with the workbench short, the player short, and both
- [ ] The trace records where the surplus components land
- [ ] The corpus verify register records the precedence, exclusions, attribution and surplus, and the [design](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/crafting.md#7-the-transaction)'s material-source order follows it

