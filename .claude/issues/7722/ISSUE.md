# #7722 — Memory residency Phase 6: records on demand

Part of #7715. PRD [§9 Phase 6](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/memory-residency.md#9-delivery-sequence).

Stop holding other cells' placed references; a locator loads them on demand (Q2).

## Acceptance Criteria
- [ ] MRS-G-007: on FO4 `MedTekResearch01`, RSS after load drops by at least the Phase 0 share for unloaded cells' references
- [ ] MRS-IDX-006: the index holds only loaded cells' and persistent references, pinned by `session_index_holds_no_unloaded_cells_references`
- [ ] MRS-IDX-007: an unloaded reference resolves through the one locator in at most 1 ms, pinned by `unloaded_cell_reference_resolves_through_the_locator`
- [ ] MRS-IDX-008: the parse's peak RSS minus RSS after it is at most a quarter of the file size, reported by `esm_dim8_bench`
- [ ] MRS-IDX-009: tables built by whole-index walkers come from the parse or the locator, not held references
- [ ] MRS-IDX-010: loading an incoming exterior cell's references does not run on the frame thread

**Exit (PRD §9):** A4, A5, A9, A12 and A16's wave 1 scene pass.

