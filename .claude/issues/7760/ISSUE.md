# #7760: Crafting retail trace: New Vegas crafting reward and what raises Items Crafted

Labels: enhancement, gameplay, game:fnv

Part of #7654. Retail trace owed by a PRD §6.1 interim rule (wave 1): no experience and no skill advance; each commit raises `Items Crafted` once.

**Question.** Does crafting at a New Vegas recipe menu grant experience or a skill advance, and what raises the `Items Crafted` misc stat (corpus §6)?

## Acceptance Criteria
- [ ] CRFT-TXN-007: a retail trace records experience, skill progress and `Items Crafted` before and after one single craft and one craft of more than one, if the menu offers a quantity
- [ ] The corpus §6 New Vegas row records the observed rule, with the trace as its source
