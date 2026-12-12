# #7763: Memory residency Phase 8: texture streaming budget

Part of #7715. PRD [§9 Phase 8](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/memory-residency.md#9-delivery-sequence).

Configure texture streaming budgets to bring Starfield `citycydoniamainlevel` within 4,096 MiB process VRAM.

## Acceptance Criteria
- [ ] MRS-TEX-003: Texture streaming must not upload more than `MAX_UPLOAD_BATCH_BYTES` plus one texture in a single frame, whether or not the load yields
- [ ] MRS-TEX-004: The `mem:` line must report the session's peak queued bytes that decrease monotonically over the soak cycles with streaming on
- [ ] MRS-G-008: Starfield `citycydoniamainlevel` reaches `bench-hold` within 4,096 MiB process VRAM with texture streaming enabled

**Exit (PRD §9):** A10 and A16's Starfield scene are run and their numbers published, passing or not.

## Related
- #7715 (parent)
- #7723 (Phase 7: Starfield wave 2)
- #7724 (Phase 5: bindless texture slot fix)

## Notes
Phase 7 work established the locator and FormID stability. Phase 8 configures the texture streaming budgets that were previously left at default-on in the superseded draft.
