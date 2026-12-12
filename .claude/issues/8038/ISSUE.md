# #8038: INC-11: the "doc-rot" edits made comments state old bugs as current

Labels: high, doc-rot, tech-debt, documentation

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-11.

- **Severity**: HIGH (floor; by impact LOW, comments and docs only)
- **Dimension**: tech-debt
- **Location**: `records/misc/water.rs`, `records/weather.rs`, `crates/nif/src/blocks/dispatch.rs`, `crates/renderer/src/mesh/geometry_ssbo.rs`, `docs/engine/scripting.md:2306-2312`
- **Status**: NEW
- **Changed in**: 54d675f7d, 0e778651a
- **Description**: "Pre-fix" and "used to" were removed from history notes without rewriting them.
- **Evidence**: "Every Starfield mesh now falls into NiUnknown"; "The FNAM arm body is empty as a fallback"; "The parser reads byte 13 — a padding byte". `scripting.md` has a paragraph spliced into itself.
- **Impact**: a reader could reintroduce the bugs these describe.
- **Suggested Fix**: revert these hunks and redo #7990 file by file, as its own text asks.

## Notes
- Introduced by the work that closed #7990.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
