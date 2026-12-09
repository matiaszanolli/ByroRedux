# #8002: TD8-2026-12-09-02: Three schedule modules are committed but compiled nowhere, and two of them name types that do not exist

Labels: low, animation, gameplay, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (also a Dim 6 stub)
- **Location**: `byroredux/src/systems/gait.rs` (132 lines), `byroredux/src/systems/transition.rs` (183 lines), `byroredux/src/boot/schedule/pre_physics.rs` (12 lines)
- **Status**: NEW (also found by Dim 3 as TD3-2026-12-09-09 and by Dim 6; merged here. The movement phase is Existing: #7438 OPEN, which does not track the files)
- **Age**: `3a55822de` (2026-12-08, stubs), `7d3f5d179` (2026-12-08, full text of gait and transition restored from a snapshot store), `2d7c13c83` (2026-12-08, pre_physics put back to a stub)
- **Effort**: small (delete) or medium (finish the wiring, which is the movement PRD's job)
- **Description**: No `mod gait;` or `mod transition;` exists in `byroredux/src/systems.rs` or anywhere else (the
  `mod transition;` at `byroredux/src/cell_loader.rs:92` is a different file). `pre_physics.rs` has no `mod` line either (`boot/mod.rs:127`
  only `include_str!`s it for a source scan); its only function, `register_pre_physics_systems`, is an empty body marked "stub for in-progress feature" and has no
  caller. The doc comments of `gait.rs` and `transition.rs` say "Runs in Stage::PrePhysics"; `Stage` has no such variant
  (`crates/core/src/ecs/scheduler.rs:27-38`), and `docs/engine/` does not mention the files. The commit message of 7d3f5d179 says it: "Nothing on main builds them yet ... The wiring is still uncommitted work."
- **Evidence**: `grep -rn "LocomotionSet\|TransitionConfig\|TransitionState\|GaitClip\|GaitType" byroredux crates` finds the
  types only inside `gait.rs` and `transition.rs`; no `struct` or `enum` defines any of them. Both files `use crate::components::{LocomotionSet, TransitionConfig, TransitionState}`
  and `crate::components::WalkAnimation`. So the 315 lines would not compile if a `mod` line were added. Nothing outside the two
  files calls `make_gait_selection_system`, `make_transition_system`, `resolve_locomotion_set`, or `extract_clip_velocity`
  (the last is a private fn with no caller even inside its file). `resolve_locomotion_set` also carries `_skeleton_root: EntityId`
  that its body never reads, and `gait_selection_system` carries `_dt`. The bin is not clippy-linted in CI (TD8-01), and
  rustc only warns on files it parses, so nothing flags these.
- **Impact**: 315 lines of never-compiled code that reads like shipped movement systems (module docs cite MOT-GAIT / MOT-TRN
  requirement IDs). They rot with every rename of `WalkAnimation`, `AnimationStack` and `AnimationClipRegistry`, and a later
  `mod` line will fail to build rather than wire. `pre_physics.rs` is read by the boot source-scan list (`boot/mod.rs:127`).
- **Related**: PRD `docs/prd/character-movement.md`, tracking #7435. The main checkout's working tree carries uncommitted edits to
  `pre_physics.rs`, the scheduler and `components/ai_anim.rs`, so the owner may be mid-wiring; if so, close this by landing the
  wiring, not by deleting.
- **Suggested Fix**: Either land the components and the `mod` lines together with the wiring, or remove `gait.rs` and `transition.rs`
  (they stay in the commit history and the snapshot) and keep only the stub until the stage is wired.
- **Also**: `make_gait_selection_system` and `make_transition_system` are the only 2 of 221 `*_system` functions with no non-test reference (Dim 6). TD6-2026-12-09-01 is the compiled half of the same unfinished work.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
