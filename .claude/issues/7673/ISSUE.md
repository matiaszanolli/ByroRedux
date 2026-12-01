# #7673 Bone-palette packing Phase 0: bound-bone distribution, size classes, GPU skinning design

Part of #7672. PRD [§9 Phase 0](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/bone-palette-packing.md#9-delivery-sequence). No engine code.

Run `r6_bone_count_survey` (`crates/nif/examples/`) over every installed game's mesh archives and check in the per-game bound-bone distribution under `docs/engine/` as a table. From it, choose the size-class lengths (Q1: the largest class is 144), and compute the padding fraction they would leave and the skinned capacity they would give at the 196 608-bone budget (Q2). Then write the GPU skinning section of `docs/engine/renderer.md`. `renderer.md:127` already links `#gpu-skinning`, but the section does not exist at HEAD. It takes over the PRD §3 inventory: slot pool, palette arrays, the three palette readers, the palette compute and the pre-skin dispatch.

## Acceptance Criteria
- [ ] Q1: the distribution table covers every installed game; games without installed data are listed as not measured
- [ ] Q1: the table names the chosen size-class lengths, largest = 144
- [ ] BPP-G-003: the table gives the padding fraction those classes predict, per game
- [ ] BPP-G-004 / BPP-ALLOC-007: the table gives the skinned capacity those classes predict at 196 608 bones; this is the value `MAX_SKIN_SLOTS` takes in Phase 3
- [ ] The GPU skinning section is merged in `renderer.md`, and the `#gpu-skinning` link resolves

**Exit (PRD §9):** the distribution table covers every installed game, missing ones listed as not measured; the size-class lengths, their predicted padding fraction and the predicted capacity are in the table; the GPU skinning section is merged.

