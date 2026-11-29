# #7531: TD8-2026-11-28-03: `RENDER_DEBUG_MODES` has had no reader since the shader-header rewrite, and new debug views still add rows to it

https://github.com/matiaszanolli/ByroRedux/issues/7531
labels: low, renderer, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 8
- **Location**: `crates/renderer/src/shader_constants_data.rs:2411-2442`; `crates/renderer/src/shader_constants.rs:1012,1027`
- **Age**: the table dates from 8e7582ed4 (2026-08-16); dead since 3516618b9 (2026-10-06, Fix #5097). **Effort**: trivial
- **Labels**: tech-debt
- **Description**: `build.rs` used to loop over this `(name, value)` catalog to write the GLSL `#define` lines. #5097 replaced the loop with one `shader_define!` row per mode in `SHADER_DEFINES` and left the catalog. The only other mention is its name in the completeness test's exclusion list, with a comment saying its contents are "emitted entry by entry". Nothing checks the catalog against the `shader_define!` rows. Its sibling `DBG_BITS` stays because `shader_constants.rs:80-110` pins it against the declared constants.
- **Evidence**: `grep -rnw RENDER_DEBUG_MODES crates byroredux scripts docs` (outside `docs/audits`) returns the definition, the doc comment and the exclusion-list string. `git grep -n RENDER_DEBUG_MODES 3516618b9^` shows the former loop at `build.rs:1403` (and the pin loop at `shader_constants.rs:1144`). The table holds 28 rows, including modes added in this window (radiance cache, GI eligibility, material opacity, roughness, metalness).
- **Impact**: each new debug view is entered in one more list that has no effect, and the list can drift without any failure. The test comment tells a reader it is load-bearing.
- **Related**: #5097.
- **Suggested Fix**: delete the table, its `NOT_EMITTED` entry and its mention in the comment.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
