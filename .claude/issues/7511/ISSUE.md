# #7511: TD3-2026-11-28-13: History-narrating comments (#6719 rule) are concentrated in two more files

https://github.com/matiaszanolli/ByroRedux/issues/7511
labels: low, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `byroredux/src/systems/weather.rs`, `crates/nif/src/import/material/mod.rs`
- **Age**: older than the window, in files touched during it. **Effort**: small per file, comment-only diffs
- **Evidence**: A narrow phrase match ("Pre-#N", "Pre-fix", "used to" plus a verb, "before #N / the fix", "the first fix", "was replaced") hits 48 comment lines in `weather.rs` and 27 in `material/mod.rs`, test modules included. Examples: `weather.rs:45` "Pre-#1012 the arc was hardcoded", `:97` "This doc used to *assert* the coupling", `:736` "Pre-#463 the breakpoints were hardcoded"; `material/mod.rs:294` "Pre-#441 we tested `flags_1 & 0x1000`".
- **Suggested Fix**: Rewrite per file to the current rule plus the issue number, after checking for tests that pin comment text. No bulk sweep.

**Checked before filing:** A similar phrase match at b6449ff48 gives about 53 and 28 comment lines.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
