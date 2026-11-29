# #7447: SpeedTree geometry Phase 1: decoding

State: OPEN
Labels: enhancement, import-pipeline, game:fnv, game:fo3, game:oblivion, speedtree

Part of #7445. [PRD §9](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/speedtree-geometry.md#9-delivery-sequence).

**Phase 1 — Decoding.** TREE-DEC-001, 003, 004, 005, 006, 007, 009 and 010. Exit: walk coverage is 100 % for each corpus, and tag counts by state are published from the TREE-DEC-005 report.

## Acceptance Criteria
- [ ] TREE-DEC-001: The walker MUST reach end of file on every `.spt` in the vanilla corpus of the three games and Shivering Isles, with no unknown tag. Today: it stops where the next word exceeds `TAG_MAX`.
- [ ] TREE-DEC-003: Repeated per-level blocks MUST be attributed to their level and component (branch, frond, leaf). spttools reports that the same tag numbers recur across those blocks and are told apart by position, that the generation first, last and frequency values for one level sit in the block of the level before it (for leaves, in the last branch level's block), and that the leaf block reuses some slots for other meanings. **Phase 0: verify** all three against the level-count parameter on every corpus file.
- [ ] TREE-DEC-004: Curve text MUST parse into typed control points. **Phase 0: verify** the meaning of the header numbers and of each point's five values; controlled comparison of definitions that differ in one curve would settle it.
- [ ] TREE-DEC-005: A command MUST print, for each corpus file, the number of each family's tags in each parameter state.
- [ ] TREE-DEC-006: `SNAM` MUST be decoded as SpeedTree seeds ([UESP TREE format](https://en.uesp.net/wiki/Oblivion_Mod:Mod_File_Format/TREE)). Today `crates/plugin/src/esm/records/tree.rs` describes it as a leaf index list. **Phase 0: verify** that Fallout 3 and New Vegas use the Oblivion layout.
- [ ] TREE-DEC-007: spttools source code MUST NOT be copied into the repository; its parameter names are leads only (§10 Q1).
- [ ] TREE-DEC-009: `CNAM` MUST be decoded into its named fields, with Shadow Radius read as an integer ([same page](https://en.uesp.net/wiki/Oblivion_Mod:Mod_File_Format/TREE)). Today all of it is read as floats. **Phase 0: verify** the layout on Fallout 3 and New Vegas.
- [ ] TREE-DEC-010: A definition containing a tag or section the walker does not know, including later-version sections a mod may carry, MUST end as Partial or Fallback naming the tag, never as a silently truncated parse. Today a fatal parse error discards the whole scene (`crates/spt/src/parser.rs`, `parse_spt`).
- [ ] Phase 1 exit (above) is met.

