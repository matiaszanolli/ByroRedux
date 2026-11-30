# #7575 — EXT-D2-2026-11-30-02: A patch due for its periodic rebuild is removed from the TLAS instead of refit when the build budget is spent

**Labels**: low,terrain-exterior,renderer,bug

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW
- **Dimension**: Terrain, splatting, LTEX/GNAM
- **Tier Violated**: n/a
- **Game Affected**: every game with LAND
- **Location**: `crates/renderer/src/vulkan/acceleration/blas_terrain_patch.rs:97-115` (module doc `:11-17`); admission at `acceleration/tlas.rs:555-560`
- **Status**: NEW
- **Description**: In `plan_patch_blas_ops`, an entry whose content still matches but has reached `refits >= 600` skips the `Refit` arm and competes for the 2-build budget. If the budget is already taken (by reassigned squares in earlier slots, or by other entries coming due), it becomes `Defer`. It then leaves `ready` and the TLAS for that frame, although its BLAS describes the same square at the same addresses and a refit would still be valid. The module doc says every deferred BLAS "still describes another square", which is not true for this case.
- **Evidence**: `Some((built, refits)) if built == now && refits < rebuild_after => Refit, _ if builds < build_budget => Build, _ => Defer`. `a_moved_pool_or_the_refit_limit_forces_a_build` uses a budget of 4, so the over-budget case is untested.
- **Impact**: while moving, a patch's relief (at most about 3 cm) can drop out of RT for a frame or a few. The instance-count change also affects the TLAS update-or-rebuild choice. Any visual effect is probably negligible (not measured).
- **Suggested Fix**: when the content matches and only the refit limit is exceeded, fall back to `Refit` if no build budget remains (assign budget to content mismatches first), and add an over-budget planner case.
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. Read `plan_patch_blas_ops`: a matching entry at the refit limit falls through to the build-budget arm.

## Completeness Checks
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
