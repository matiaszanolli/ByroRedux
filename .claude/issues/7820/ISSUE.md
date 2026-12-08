# #7820 — SCR-2026-12-07-D2-01: A quest's reset-on-start erases script variables written after `Start()`

Labels: high, scripting, quests, game:skyrim, bug

**Source**: `docs/audits/AUDIT_SCRIPTING_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: 2 — Fragment Dispatch, Quest Stages & Lock Nesting
- **Location**: `crates/scripting/src/fragment/reference.rs:997` (`reset_started_quests`), called from `crates/scripting/src/fragment/systems.rs:428` and `:438`; flush in `crates/scripting/src/fragment/effects/deferred.rs:1176`
- **History**: NEW (introduced by `ba9f1e304`, 2026-11-23)
- **Untrusted-Input**: No
- **Description**: `Start()` records the quest in `QuestStageState`'s started list. Script-variable writes later in the same fragment are deferred and flushed when the quest guards drop. The reset runs after that flush (before the next popped stage, or at the next dispatch) and removes every write for the quest and its aliases, including those the script made after `Start()`. The test `a_quest_resets_its_script_state_as_it_starts_unless_run_once` covers only writes made before `Start()`.
- **Evidence**: Probe over the public API: `B.Start(); B.Count = 7` reads `Some(7.0)` after the first dispatch and `None` after the second; without `Start()` it stays `Some(7.0)`. Vanilla Skyrim SE: quest `t02` (000211D5) stage 90, `qf_t02_000211d5.Fragment_21`, does `T02PostQuest.Start()`, then sets `FastredMoveToRiften` on it, then `SetStage(10)`. The static lowering declines this fragment and the VM accepts it. `T02PostQuest` (000CC794) is not Run Once, and `qf_t02postquest_000cc794.Fragment_2` reads the flag to move Fastred and swap her factions. A scan of 14,026 vanilla scripts found three same-function `Start()`-then-write shapes: this one, one on a Run Once quest (DA02, unaffected) and one false positive (a scene's `Start`).
- **Impact**: State a quest hands to the quest it starts is silently lost; the follow-up takes the default branch. The same shape is common in mod code.
- **Related**: —
- **Suggested Fix**: Order the reset with the deferred writes: apply it at the point of `Start()` in the deferred stream, so writes before it are dropped and writes after it survive. Add the write-after-`Start()` case to the test.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
