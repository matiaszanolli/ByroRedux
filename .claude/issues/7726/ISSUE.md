# #7726: Memory residency Phase 0 verify: does the original share collision shapes between placements? (§6 row 5)

Labels: documentation, memory

Phase 0 verify item from the [Memory Residency PRD](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/memory-residency.md) §6 row 5 (revision 7). Parent: #7715. Phase 0: #7716.

**Question.** Does the original engine share one collision shape between placements of the same object, or does each placed reference get its own copy?

**Why it matters.** MRS-COL (Phase 4) replaces our one-shape-per-placement colliders with one shape per shape key. If the original shares shapes, that matches it. If it copies them, sharing is still allowed but becomes an engine choice. The PRD would then have to say so and keep the safeguards: shapes immutable after build, MRS-COL-002 and MRS-COL-005.

**What is known.** The Havok 2007-09-19 SDK offers sharing: `Physics/Utilities/Collide/ShapeUtils/ShapeSharing/hkpShapeSharingUtil.h` turns cloned shapes into instanced ones. That shows the SDK can share shapes. It does not show what the games do.

**What settles it.** Either of:
- an external source (UESP, CK / GECK wikis, extender sources, Havok documentation for the shipped integration) on how a placed object's collision is instanced;
- an observation of the original game, for example the memory or object count of many placements of one mesh against few.

The answer must not rest on mesh files alone, since they cannot show runtime instancing. Decoding the original executables is ruled out.

**Done when.** §6 row 5 states the answer with its source, in a PRD revision, or the row records that no source was found and sharing is an engine choice.

