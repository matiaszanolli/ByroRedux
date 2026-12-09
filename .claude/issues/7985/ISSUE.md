# #7985: TD3-2026-12-09-06: `animation.md` intro still lists "the KFM-driven state machine" as part of the runtime

Labels: low, animation, tech-debt, documentation, doc-rot

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/animation.md:7`
- **Status**: NEW (#7884 fixed only `:256-262`; #7924 closed the status docs)
- **Age**: 621f56e3f deleted `crates/nif/src/kfm.rs` and `AnimationController` (#3886)
- **Effort**: trivial
- **Description**: The intro lists "players, blending, interpolation, the KFM-driven state machine" under
  `byroredux-core::animation`. The same file's status table (`:27`) says the state machine is **None**, and `:256-262` says no
  KFM parser or controller is kept.
- **Evidence**: `sed -n 7p docs/engine/animation.md` vs `:27`.
- **Impact**: The first paragraph contradicts the table a few lines below.
- **Suggested Fix**: Drop the clause.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: If a guard can see this class, extend it in the same commit
