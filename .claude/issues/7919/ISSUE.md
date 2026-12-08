# #7919 — TD1-2026-12-07-05: `step_skyrim_items` arrived as a 366-line function with no size budget

Labels: low, ui, game:skyrim, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `byroredux/src/scaleform_items.rs` (`step_skyrim_items`)
- **Age**: c94298a83, 2026-11-30
- **Effort**: small
- **Description**: One function handles the open-state checks, the dispatch of every movie callback and the feed back to the movie.
- **Evidence**: 366 code lines, counted without blanks or comments. No `function_line_count` pin names it.
- **Impact**: The Skyrim inventory, container and barter behaviour can only be tested through the whole function.
- **Suggested Fix**: Extract the `request.method` match into a handler that returns an action, and the feed into its own function.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
