# #7483: TD2-2026-11-28-01: `mcm_files::write_atomically` is a new hand-rolled atomic writer with none of the hardening in `core::atomic_file`

https://github.com/matiaszanolli/ByroRedux/issues/7483
labels: medium, scripting, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: MEDIUM
- **Dimension**: 2
- **Location**: copy `byroredux/src/mcm_files.rs:73-82` (callers `:53`, `:66`, `JsonFiles::write` at `:159-162`); home `crates/core/src/atomic_file.rs:19` (`atomic_temp_path`), `:58` (`atomic_write`), `:93` (`assert_no_clobber_fallback`)
- **Description**: The copy does `create_dir_all`, `fs::write` to `<name>.<ext>.partial`, then `fs::rename`. Against the shared writer it has:
  - no `sync_all` before the rename, and no parent-directory fsync (the #3472 defect, `fs::write` + `fs::rename`);
  - no read-back compare;
  - a fixed temp name, so two engines on one profile share the staging file (the drift #5143 removed);
  - no temp removal on failure (#5163).
  Its doc says "a crash never leaves half a file". Without the fsync that does not hold on power loss.
- **Evidence**:
  ```rust
  let partial = path.with_extension(format!("{extension}.partial"));
  std::fs::write(&partial, text)?;
  std::fs::rename(&partial, path)
  ```
  It is the only production `fs::rename` outside `atomic_file.rs` found by grep over `byroredux/src`, `crates/*/src` and `tools/*/src`. It carries the profile's MCM `<mod>.ini`, `keybinds.json`, and every PapyrusUtil `JsonUtil` and JContainers file (`json_util.rs:462`, `fragment/vm/natives/jcontainers.rs:447`). `JsonUtil` flushes when the game saves (`save_io/commands.rs:399`).
- **Divergent history**: #3472, #5143, #5144, #5163, #5164, #5247, #7192 (2026-11-21) and #7355 hardened or pinned the other durable writers. This one landed two days after #7192 and has none of it.
- **Impact**: a power cut or full disk around a save can leave a zero-length or truncated mod-data or MCM settings file, or a stranded `.partial`.
- **Related**: the guard `assert_no_clobber_fallback` is opted into per writer, so nothing notices a new writer.
- **Suggested Fix**: keep `create_dir_all`, then call `atomic_temp_path` and `atomic_write`; pin with `assert_no_clobber_fallback(include_str!("mcm_files.rs"))`. Add a `workspace_hygiene_tests` scan rejecting production `fs::rename(` outside `core/src/atomic_file.rs`.
- **Age**: e6b3615ad (2026-11-23), temp suffix edited in 7e152fe9b. **Effort**: trivial.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
