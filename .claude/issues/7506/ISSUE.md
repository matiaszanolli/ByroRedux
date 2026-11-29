# #7506: TD3-2026-11-28-08: ROADMAP.md: stale M-LIGHT phase, two crates missing from the Crate Map, one item now tracked

https://github.com/matiaszanolli/ByroRedux/issues/7506
labels: low, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `ROADMAP.md:327`, `:652`, `:760` onward
- **Age**: M-LIGHT row a2f3e9b69f (11-20); `crates/xwma` 04c6eef82 (11-24). **Effort**: trivial
- **Evidence**:
  - `:327` "Phases 0–3 closed." The same file's Lighting fidelity section says "L3 sky IBL S3 (Phase 4 exit, A6 and A17, rev 50)"; README says "Phases 0–4"; the PRD says "Phase 4 closed in rev 50".
  - Crate Map has no row for `byroredux-xwma` or `byroredux-terrain-height` (checked every `crates/*` and the four member tools; only these two are absent). Project Stats counts 35 crates.
  - `:650-652` ends "a disabled actor still waits for a load (*tracked here only*)". #7465 (open) now tracks the enable half.
  - Note: the line-ceiling guard leaves no headroom (799 of 800), so two new rows need a trim.
- **Suggested Fix**: "Phases 0–4"; add the two rows; cite #7465 for the actor half.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
