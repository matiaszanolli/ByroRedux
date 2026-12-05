# #7754 TOOL-D5-01: With a stale `[roots]` entry, the "data dir does not exist" remedies do nothing, `byro-detect --write` included

Labels: low,tech-debt,bug

From the tooling audit of 2026-12-05 (`docs/audits/AUDIT_TOOLING_2026-12-05.md`), audited at 456c9647a. Found by reading the code; not reproduced at run time.

- **Severity**: LOW
- **Dimension**: Install Detection
- **Exposure**: player or developer who moved a recorded game
- **Location**: `byroredux/src/boot/cli.rs` (the message); `crates/game-detect/src/lib.rs` (`detect_all`); `crates/game-detect/src/profiles.rs` (`resolve_profile_root`)
- **Status**: NEW (residual of #7189)
- **Description**: The message advises `byro-detect --write`, `--games-root`, `[defaults].games_root` or `BYROREDUX_GAMES_ROOT`.
- **Evidence**: `detect_all` takes the configured root and drops the Steam candidate, so `--write` re-offers the dead path and still prints "Recorded N path(s)". `resolve_profile_root` returns a non-empty `root` before any shared games root, so the other three remedies are ignored.
- **Impact**: Only editing the profiles file by hand (or the launcher's "Change folder") works.
- **Suggested Fix**: When the missing path came from the entry's `root`, say so and name the file; have `byro-detect` report the Steam path when the configured one does not exist.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
