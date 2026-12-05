# #7740: Cell-skinned statics verify: what is drawn at rest when node rest pose differs from bind pose? (Q6)

**State**: OPEN
**Labels**: documentation, renderer, low, game:fnv, game:fo3, game:fo4, game:skyrim, game:oblivion, nifal

Part of #7536. Phase 0 verify item of the [Cell-Placed Skinned Statics PRD](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/cell-skinned-statics.md); census [§5](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/cell-skinned-census.md#5-how-the-source-engine-moves-the-bones). Does not block Phase 1.

## Question
What does the source engine draw at rest for a model whose node rest pose differs from its bind pose?

## What is known
Census, in-scope models differing by 1e-3 BU or more: Oblivion 5, Fallout 3 13, Fallout New Vegas 7, Skyrim SE 81, Fallout 4 87. On `clutter\banners\genericbannerred01.nif` the root bone carries a 23.6° turn about Z that the rigid spawn never applies to the mesh.

## What would settle it
An original-game screenshot of the Skyrim reference banner (cell `abandonedprison01`) with its animation stopped, compared with the rigid and the skinned output.

## Affects
PRD §6 row 4 and Q6, decided as "draw the skinned output" pending this item. A contrary answer reopens Q6.

