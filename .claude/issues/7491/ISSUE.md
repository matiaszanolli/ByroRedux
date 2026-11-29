# #7491: TD1-2026-11-28-04: `App::step_streaming_session` grew from 278 to 327 code lines; the new geometry-pool admission handling is inline

https://github.com/matiaszanolli/ByroRedux/issues/7491
labels: low, terrain-exterior, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity (fn >200)
- **Location**: `byroredux/src/app_step.rs:90-532`
- **Age**: mainly 92d72f117 (2026-11-21, #6106 refused-cell retry).
- **Effort**: small
- **Description**: The body marks three phases (`// ── 1.` at `:98`, `2.` at `:376`, `3.` at `:441`), and phase 1 now also carries a separate job at `:170-261`: the LOD starvation re-arm, the refusal retry plan with its Unload and Reload arms, and the actor-tier open/closed edge. The boundary-crossing block is another `if grid_changed` body at `:263-374`.
- **Evidence**: scanner 327 code lines (278 at base). `app_step.rs` is also at 1981 production lines.
- **Impact**: Pool-admission policy, boundary diffing, the apply budget and LOD settle telemetry share one function with one early-return chain, in a file 19 lines under the limit.
- **Suggested Fix**: Extract, in the same order, `service_pool_admission(..)` (`:170-261`), `dispatch_boundary_crossing(..)` (`:263-374`) and `report_lod_settle(..)` (`:483-531`). Put them in `app_step/streaming.rs` so the file also drops away from 2000. Check the `include_str!("app_step.rs")` scans first.
- **Related**: #6092, #6106, #6527.

**Checked before filing:** Sizes and line ranges were re-measured at b6449ff48. The proposed split has not been compiled.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
