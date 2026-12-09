# #7984: TD3-2026-12-09-05: `game-loop.md` and `pipeline-overview.md` still describe the pre-`boot/` file layout

Labels: low, ecs, tech-debt, documentation, doc-rot

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/game-loop.md:3,16,21` (intro, "Currency note", "CLI entry points"); `docs/engine/pipeline-overview.md:133-136`
- **Status**: NEW
- **Age**: game-loop.md currency note dated 2026-08-25; the layout moved with the `boot/` split
- **Effort**: small
- **Description**:
  - `game-loop.md` says the loop "lives in `byroredux/src/main.rs`", that CLI args are "parsed inline in `main.rs` (scanning
    `effective_args()`)", and that its names were "checked against `main.rs`". `main.rs` has zero `effective_args` references;
    `fn main` (`main.rs:214`) forwards to `boot::run()`, and the parsing is `boot/cli.rs` and `boot/mod.rs`. `pipeline-overview.md:176`
    already admits the doc "is due a refresh".
  - `pipeline-overview.md:133-136` lists the per-stage files as `early.rs`, `update.rs`, `post_update.rs`, `physics.rs`, `late.rs`.
    `update.rs` does not exist (`boot/schedule/update/mod.rs` plus a directory); `pre_physics.rs` is not listed.
- **Evidence**: `ls byroredux/src/boot/schedule`; `grep -c effective_args byroredux/src/main.rs` is 0.
- **Impact**: The schedule table the guard polices is right; the prose around it sends a reader to the wrong files.
- **Suggested Fix**: Re-point the three `main.rs` claims at `boot/cli.rs` / `boot/mod.rs`, refresh the currency date,
  and correct the stage-file list.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: If a guard can see this class, extend it in the same commit
