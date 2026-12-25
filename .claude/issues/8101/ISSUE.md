# #8101 — REN-2026-12-24-D2-03: `radiance-cache.md` §5 shows the old hash

**Labels**: low,renderer,doc-rot,documentation

- **Severity**: LOW
- **Dimension**: 2 (doc drift)
- **Location**: `docs/engine/radiance-cache.md` §5; the resolve stub comment in `radiance_cache.glsl`
- **Status**: NEW
- **Description**: The doc uses `0x9E3779B9u` and returns the slot index; the code uses `40503u` and returns the full key. The include still describes the removed `age++` eviction.
- **Impact**: A reader following the doc would restore a closed defect.
- **Suggested Fix**: Update the snippet; flag the include comment to its owner (the include is owner-authored).

From `docs/audits/AUDIT_RENDERER_2026-12-24.md`, audited at `54a74f89a`. Static reading only unless the evidence says otherwise.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (GLSL/Rust mirrors, sibling passes and parsers)
