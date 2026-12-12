# #7764: Memory residency Phase 8: allocator return configuration

Part of #7715. PRD [§9 Phase 8](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/memory-residency.md#9-delivery-sequence).

Configure the allocator return behavior to balance between RSS reduction and frame time impact.

## Acceptance Criteria
- [ ] MRS-ALC-004: `BYROREDUX_ALLOC_RETURN=1` must return at least 1 MiB of freed memory after a 30-minute soak on FNV `WastelandNV` default radius
- [ ] MRS-ALC-005: Frame times with allocator return enabled must stay within 2 ms of the clean control range on at least three consecutive boot sequences
- [ ] MRS-ALC-006: The `mem:` line must report `allocator-held` bytes that decrease monotonically over the soak cycles

**Exit (PRD §9):** A17 and A18's wave 2 scene are run and their numbers published, passing or not.

## Related
- #7715 (parent)
- #7722 (Phase 6: records on demand)
- #7718 (Phase 3: cache growth fix)

## Notes
The allocator return was turned off by default in #7718 after A11 failed. This Phase 8 work re-enables it with proper configuration and measurement.
