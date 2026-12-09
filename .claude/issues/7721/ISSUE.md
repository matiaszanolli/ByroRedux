# Memory residency Phase 5: geometry pools and dead texture roles

Part of #7715. PRD [§9 Phase 5](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/memory-residency.md#9-delivery-sequence).

Drop the host copy of GPU geometry, reading ranges back only for a rebuild that cannot fit both generations (Q3), and stop uploading texture roles no shader reads (Q6).

## Acceptance Criteria
- [ ] MRS-G-001: each wave 1 scene's peak RSS and RSS after load are at or under their Q1 figures
- [ ] MRS-G-002: host geometry pool bytes are zero after a load on a device whose budget fits the rebuild
- [ ] MRS-G-004: record values, collision probes and images match the HEAD control
- [ ] MRS-GEO-001: no host copy of global geometry is kept for the session
- [ ] MRS-GEO-002: growth and compaction copy surviving ranges between device buffers where both generations fit
- [ ] MRS-GEO-003: where they do not fit, the rebuild follows Q3, reports any host bytes held and can be forced by a switch
- [ ] MRS-GEO-004: geometry sharing never aliases meshes whose bytes differ; the existing `geometry_sharing` tests pass
- [ ] MRS-GEO-005: p99 frame time on the exterior boundary route stays within the control's range
- [ ] MRS-GEO-006: `ownership_sample.rs` samples host geometry pool bytes
- [ ] MRS-GEO-007: the duplicate-geometry census reports the same counts without a session-long host copy
- [ ] MRS-TEX-001: no role is resolved or uploaded that no shader reads under the material's flags, pinned by `dead_roles_are_not_resolved`

**Exit (PRD §9):** A1, A2, A3, A7, A8, A13, A14 and A15 pass, or the shortfall per scene is published with the owner that holds it. FO4's existing `physics_bodies` soak failure is #6632.

