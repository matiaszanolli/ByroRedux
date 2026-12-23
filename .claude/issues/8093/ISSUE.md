# #8093: TD9-2026-12-23-03: `a_seat_holding_a_pose_pauses_the_graph_until_it_lets_go` holds an `AnimationPlayer` guard while reading `AnimationStack`, which the lock-order detector aborts

Labels: low, concurrency, animation, test-gap, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 9 Test hygiene
- **Location**: `crates/scripting/src/animation_graph.rs:2102-2108` (the `player = world.get::<AnimationPlayer>(3)` block; `world.get::<AnimationStack>(3)` at `:2105`)
- **Age**: 374607963 (2026-12-22, "seat Fallout 4 actors on a decoded sit-enter clip and pause their behaviour graph")
- **Status**: NEW (same class as closed TD9-2026-12-09-02 / #8011: a test's hoisted guard inverting an order the process already settled)
- **Effort**: trivial
- **Description**: Inside the second-to-last block the test binds `player` and, with it still alive, calls `world.get::<AnimationStack>(3)`. Earlier steps of the same process observed `AnimationStack` -> `AnimationPlayer`, so the second step's graph closes a cycle. Single-threaded this cannot deadlock; it is the test's own guard scope.
- **Evidence**: run 51363075769, lock-order step: `attempted acquisition of AnimationStack while holding AnimationPlayer ... cycle AnimationStack -> AnimationPlayer -> AnimationStack`, frame 9 `./src/animation_graph.rs:2105:27`; `test result: FAILED. 1648 passed; 1 failed` for `byroredux-scripting`. It passes in the first step.
- **Impact**: Red second step; the wrapper prints "a real lock-order cycle" for a test-ordering slip (#4603).
- **Related**: #8011 (closed, same shape), #4982, #313 / #2675
- **Suggested Fix**: Read the tuple into a local (`let held = { let p = world.get::<AnimationPlayer>(3)...; (p.clip_handle, p.local_time, p.playing) };`) before the `AnimationStack` read, or drop `player` first. Run `BYRO_LOCK_ORDER_CHECK=1 cargo test -p byroredux-scripting animation_graph::` before pushing a test that holds two ECS guards.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
- [ ] **LOCK_ORDER**: The reordered test no longer closes an `AnimationStack` / `AnimationPlayer` cycle under `BYRO_LOCK_ORDER_CHECK=1`
