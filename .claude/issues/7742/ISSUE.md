# #7742: Cell-skinned statics Phase 2: driven placements move

**State**: OPEN
**Labels**: enhancement, animation, renderer, game:fnv, game:fo3, game:fo4, game:skyrim, game:oblivion, nifal

Part of #7536. PRD [§9 Phase 2](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/cell-skinned-statics.md#9-delivery-sequence). Blocked by Phase 1's exit.

The placement players and behavior-graph clips move the bone entities Phase 1 spawns.

## Acceptance Criteria
- [ ] CSS-ANIM-001: on a sequence-driven reference that plays from spawn, zero bone channel targets are unresolved
- [ ] CSS-ANIM-002: on the same model a skinned vertex moves between two frames
- [ ] CSS-ANIM-003: on a graph-driven reference, a bone the graph's clip moves moves its weighted vertices

**Exit (PRD §9):** acceptance items 6 and 10 of §7.2 pass on every in-scope game with such a reference; added skin slots are published per §8.

