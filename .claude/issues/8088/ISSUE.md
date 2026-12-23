# #8088: TD8-2026-12-23-02: Partial fix of #8002: gait and transition systems are compiled and scheduled every frame, but nothing produces their data, and 12 new `allow(dead_code)` sites hide the gap

Labels: low, animation, gameplay, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (`allow(dead_code)` 52 -> 64; also a Dim 6 stub)
- **Location**: `byroredux/src/systems/gait.rs:14,18,90,96`; `byroredux/src/systems/transition.rs:18,22,173,182`; `byroredux/src/components/ai_anim.rs:324,333,350,469`; scheduled at `byroredux/src/boot/schedule/pre_physics.rs:159,165`
- **Status**: Regression of #8002 (closed 2026-12-10 by wiring the modules; the wiring half landed, the data half did not). Producers belong to #7438 (OPEN, "Natural movement Phase 2: gaits and transitions"); the dead leftovers below are not tracked.
- **Age**: wired by `8f082597c` (2026-12-09) / `c477172c2` (Fix #8039, 2026-12-14); allows added in the same window. Every one of the 12 is a NEW site vs b83efe25f; the other 52 are unchanged.
- **Effort**: small (delete the dead leftovers), medium (the producers, #7438's job)
- **Description**: `gait_selection_system` and `transition_system` are now registered as `add_exclusive` in `Stage::PrePhysics`. Both iterate `world.query::<LocomotionSet>()`; no code ever inserts a `LocomotionSet` (`git grep -nw LocomotionSet` outside the two files and `ai_anim.rs`: one test-allowlist string), because `resolve_locomotion_set`, the only constructor, has zero callers. `transition_system` returns at its first line since no `TransitionConfig` resource is ever inserted. So both systems are per-frame no-ops, which #8039 ("INC-12: the newly registered gait system would panic once it had data (latent)") already assumed. Triage of the 12 new `allow(dead_code)` sites:
  - still dead, deletable now: `make_gait_selection_system`, `make_transition_system` (the schedule registers the bare `fn`; `git grep -nw` = definition only), `extract_clip_velocity` (no caller; its job, velocity carryover, is not implemented: `carried_velocity` is always `Vec3::ZERO`), the four constants `GAIT_MIN_SPEED`, `GAIT_HYSTERESIS`, `TRANSITION_DISCONTINUITY_BOUND`, `TRANSITION_VELOCITY_BOUND` (no reader; `LocomotionSet::select_gait` re-declares `8.0` and a local `const HYSTERESIS: f32 = 0.15` instead of reading `GAIT_MIN_SPEED`/`GAIT_HYSTERESIS`, so the two copies can drift);
  - dead only until #7438 lands its first producer: `resolve_locomotion_set` (also carries `_skeleton_root: EntityId`, never read), and the types `GaitClip`, `GaitType`, `LocomotionSet`, `TransitionState`, whose allows come off when it is called. `select_gait(.., _heading, ..)` is always passed `0.0` (gait.rs:76), the MOT-GAIT-001 heading placeholder.
  `match_step_phase` returns `true` without matching anything and says phase matching "is handled by gait_selection_system"; `gait_selection_system` has no phase code.
- **Evidence**: `git grep -nw` for each symbol (results above); `registry_completeness_tests.rs:1106-1107` say `LocomotionSet` is "resolved at actor spawn ... via resolve_locomotion_set" and `TransitionConfig` is "built at import from HKX transition effects": neither is true at HEAD.
- **Impact**: Two scheduled systems cost a query setup per frame for nothing and read as shipped MOT-GAIT/MOT-TRN behaviour; the `allow(dead_code)` attributes keep rustc from reporting what is genuinely unreferenced; the constants/literals pair is drift bait.
- **Related**: #8002, #8039, #7993 (derived_motion never written; `AnimationClip::derived_motion` is still always `None`), #7438, #7435.
- **Suggested Fix**: Delete the two `make_*` factories, `extract_clip_velocity` and the four constants (or have `select_gait` read the first two), drop `_skeleton_root`, and correct the two allowlist reasons to say "no producer yet (#7438)". Leave `resolve_locomotion_set` and the four types, each with a one-line `// dead until #7438` reason on its `allow`, so the allow carries a removal condition. Optionally gate the two `add_exclusive` lines on the producer landing.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
