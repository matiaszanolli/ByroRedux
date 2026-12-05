# #7723: Memory residency Phase 7: Starfield (wave 2)

Labels: enhancement, memory, performance, game:starfield

Part of #7715. PRD [§9 Phase 7](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/memory-residency.md#9-delivery-sequence).

Bring `citycydoniamainlevel` within 8,192 MiB peak RSS and 4,096 MiB process VRAM with texture streaming on. Follows Phases 4 and 6. Runs only when the owner asks (Q7).

## Acceptance Criteria
- [ ] MRS-G-005: `citycydoniamainlevel` reaches `bench-hold` within the RAM and VRAM budgets
- [ ] MRS-TEX-002: a Starfield interior load uploads no emissive map while the emissive colour is parked
- [ ] A16: on `aaaMarkers`, RSS after load drops by at least the Phase 0 share (MRS-G-007)

**Exit (PRD §9):** A10 and A16's Starfield scene are run and their numbers published, passing or not.

