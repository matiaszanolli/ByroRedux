# #7494: TD1-2026-11-28-07: new `plugin::activation::activate` is a five-phase, deeply nested function with two inline graph walks

https://github.com/matiaszanolli/ByroRedux/issues/7494
labels: low, esm-plugin, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity (nesting >5)
- **Location**: `crates/plugin/src/activation.rs:206` onward (cycle walk in the middle block)
- **Age**: d497bc3e2 (2026-11-22), extended by bb60c628b (11-23).
- **Effort**: trivial to small
- **Description**: One function does identity and duplicate marking, master resolution, an iterative three-colour cycle walk, a transitive-disable fixed point, and a post-order hoist walk. The cycle block runs bare block, `for start`, `while let`, `if let`, `match`, `Mark::Open` arm, `for member`, `if`: eight control levels inside the function, with a local `enum Mark` declared in the block.
- **Evidence**: scanner 131 code lines, brace depth 10. It is the only new production function with depth 9 or more and over 80 code lines.
- **Impact**: This is the load-order authority. The cycle-reporting logic can only be tested through the whole activation.
- **Suggested Fix**: Extract `mark_master_cycles(&masters, &mut cause)`, `disable_dependents(&masters, &mut cause)` and `hoist_order(&masters, &cause) -> (order, hoists)`. The phases already communicate only through `masters` and `cause`.
- **Related**: #6670 (LMC-ID-003, -010, -011).

**Checked before filing:** Sizes and line ranges were re-measured at b6449ff48. The proposed split has not been compiled.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
