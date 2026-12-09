# #7964: PERF-2026-12-09-D5-02: `gi_sky_aperture_planes` collects one or two `Vec`s per interior frame, beside the allocation-free composite seam

**Labels**: low,performance,renderer,bug
**Report**: docs/audits/AUDIT_PERFORMANCE_2026-12-09.md

From `docs/audits/AUDIT_PERFORMANCE_2026-12-09.md` (audited HEAD `724642b5e`; code re-checked at `05c83883c`).

- **Severity**: LOW
- **Dimension**: CPU Hot Paths
- **Location**: `crates/renderer/src/vulkan/context/sky_apertures.rs:25-58`; called at `crates/renderer/src/vulkan/context/build_and_upload_instances.rs:1592`
- **Status**: NEW. The file is unchanged since `84104564e`; Dim 5 found this while checking the aperture guard.
- **Description**: #6841 / #6753 made the composite's aperture selection (`NearestApertures`) allocation-free. The sibling for the GI escape test (binding 27, RLT-IBL-006) still does the following:
  - `filter` / `filter_map` / `collect::<Vec<(f32, GpuSkyAperturePlane)>>()`;
  - `sort_by`, then `truncate`;
  - `into_iter().map(..).collect::<Vec<_>>()` again.
  - Since #7391 every loaded interior with sky params reads the bounded mode, so any interior with marked aperture volumes allocates on every frame.
- **Impact**: at most 256 × 96 B planes (24 KiB or less), one or two small heap allocations per frame. No dhat guard covers per-frame render paths.
- **Related**: #6841, #6753 (closed; the composite half of the same pattern).
- **Suggested Fix**: select into a kept array the way `NearestApertures` does, and write the planes straight into the mapped SSBO slice that `upload_sky_apertures` fills.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (the other per-frame collects in `build_and_upload_instances.rs` and `sky_apertures.rs`)
- [ ] **TESTS**: A regression test pins this specific fix
