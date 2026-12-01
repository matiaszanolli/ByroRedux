# #7703 AI-3-09: The registration-order guard cannot see `sandbox_seat_system`; two kill-switch reads and a stale comment sit outside the guards

**Labels**: low,ai,tech-debt,test-gap,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 3 (registration guards)
- **Location**: `byroredux/src/boot/schedule/mod.rs:636-658`; `byroredux/src/boot/schedule/update/quest_scene/story_manager.rs:58`; `crates/debug-server/src/registration.rs:229-235`
- **Status**: NEW
- **Trigger**: none today (order is correct).
- **Description**: `walk_animation_registers_after_all_seven_movers` lists nine movers (its name is stale, as the skill says) and omits `make_sandbox_seat_system`, which writes `Transform` (`sandbox.rs:213`, the seat snap) and is registered first in `ambient_ai.rs:51-54`; moving it after `make_npc_walk_animation_system` would pass every guard. Separately `story_manager.rs:58` re-reads `std::env::var_os("BYRO_NO_AI_LOCOMOTION")` instead of `super::ai_locomotion_enabled()` (same variable, a second definition the kill-switch scans do not see), and `registration.rs:229-235` still says the per-procedure env gates "exist to be debugged through" (they were removed in M42.10).
- **Impact**: guard coverage and doc rot only.
- **Suggested Fix**: add `make_sandbox_seat_system` to the order test (rename it, e.g. `walk_animation_registers_after_every_mover`), route `story_manager.rs` through `ai_locomotion_enabled`, fix the comment.

---

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
