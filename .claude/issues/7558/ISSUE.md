# #7558: SYNC-2026-11-30-13: obscript_stage_result_system is registered twice with add_exclusive, which logs a duplicate-name warning

**Labels**: low,ecs,scripting,bug
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7558

**Severity**: LOW
**Location**: `byroredux/src/boot/schedule/update/quest_scene/obscript_quests.rs`, `crates/core/src/ecs/scheduler.rs` (`add_exclusive`)

## Description
The system is registered before and after the quest ticks. The double run is **intentional** (#7457; pinned by `stage_results_run_before_and_after_the_quest_ticks`). `add_exclusive` logs `Scheduler: duplicate exclusive system name` whenever `has_system(name)` is already true, and both registrations pass the same function.

## Impact
By the code, every boot logs a warning for a deliberate registration, which weakens a warning meant to catch mistakes (not checked against a boot log). The double run itself is not a bug.

## Suggested Fix
Give one registration its own name, or add an explicit way to register a deliberate repeat.

_Found during the 2026-11-30 audit-skill sync. Confirmed by reading the code at `76c1dd816`; not reproduced in a running engine, and no tests were run for this finding._

## Completeness Checks
- [ ] **SIBLING**: the same pattern checked in related code
