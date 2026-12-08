# #7852 — RT-4: Sunny Smiles never force-greets at Ghost Town Gunfight stage 65

Labels: medium, ai, quests, dialogue, game:fnv, bug

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing. `d20818e7c` has since changed gait and system-schedule code, so reproduce first.

- **Severity**: MEDIUM
- **Dimension**: Smoke gate (quest route)
- **Location**: cross-cell travel / force-greet; gate `docs/smoke-tests/fnv-ghost-town-gunfight.sh`
- **Game / Cell**: FNV, `GSGasStation`
- **Baseline / Current**: route to stage 100 (`1ffe8a959`, 11-30) / waits 60 s for topic 0x105CFF, 3 of 3
- **Description**: With "Join up with Sunny" shown, no NPC offers the topic.
- **Evidence**: The log shows `actor 00104E85 -> Interior GSGasStation`; `actor.where` then reports her offscreen, travelling back to the saloon, where she arrives 90 s later.
- **Impact**: The quest cannot be continued by the gate's route.
- **Related**: Candidate, not proven: `bd301fadd` (#7688, a relocated actor travels home), one of several 12-01 AI changes. Not bisected.
- **Suggested Fix**: Check which package she selects on arrival at the gas station.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
