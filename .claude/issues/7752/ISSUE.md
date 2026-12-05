# #7752 TOOL-D4-04: Argument diagnostics raised before the logger exists are discarded, including the `--flag=value` warning

Labels: low,tech-debt,bug

From the tooling audit of 2026-12-05 (`docs/audits/AUDIT_TOOLING_2026-12-05.md`), audited at 456c9647a. Found by reading the code; not reproduced at run time.

- **Severity**: LOW
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: developer or capture-script author
- **Location**: `byroredux/src/boot/mod.rs` (`run`: argument parsing precedes `env_logger` init); `byroredux/src/cli_args.rs` (`parse_string_arg`, `parse_vec3_arg`)
- **Status**: NEW (sibling of #7185)
- **Description**: The warnings use `log::warn!`, and the flags are parsed before any logger is installed, so the records are dropped.
- **Evidence**: `--boot`, `--game`, `--esm`, `--bench-frames`, `--camera-pos` and others are read above the `env_logger … .init()` call. `the_equals_form_is_reported_rather_than_silently_dropped` tests the message builder, not that anything prints.
- **Impact**: `--bench-frames=300` silently opens an interactive run and `--game=fnv` boots the default scene.
- **Suggested Fix**: Install the logger before argv expansion, or use `eprintln!` for these messages.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
