# #7755 TOOL-D5-02: `~/` in `[roots]` is expanded by the engine but not by the launcher or `byro-detect`

Labels: low,tech-debt,bug

From the tooling audit of 2026-12-05 (`docs/audits/AUDIT_TOOLING_2026-12-05.md`), audited at 456c9647a. Found by reading the code; not reproduced at run time.

- **Severity**: LOW
- **Dimension**: Install Detection
- **Exposure**: launcher or `byro-detect` user with a hand-written root
- **Location**: `crates/game-detect/src/lib.rs` (`configured`); `crates/game-detect/src/profiles.rs` (`~/` expansion)
- **Status**: NEW
- **Description**: Two readers of the same table disagree.
- **Evidence**: `configured()` builds `PathBuf::from(root)` with no expansion and validates the literal `~` directory.
- **Impact**: A root that works with `--game` shows in the launcher as needing attention, with no Play button, because configured entries beat Steam.
- **Suggested Fix**: One home-expansion helper used by both readers, with a test on `configured`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
