# #7818 — RT-2: A New Vegas new game stalls at VCG01 stage 80

Labels: high, ai, quests, game:fnv, bug

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing. `d20818e7c` has since changed gait and system-schedule code, so reproduce first.

- **Severity**: HIGH
- **Dimension**: Smoke gate (route)
- **Location**: Travel package movement; gate `docs/smoke-tests/fnv-new-game.sh`
- **Game / Cell**: FNV, `GSDocMitchellHouse`
- **Baseline / Current**: gate expects stage 200 and VCG02 / stalls at stage 80 in 4 of 4 runs
- **Description**: The player sits on the couch and Doc Mitchell never reaches the exam spot, so the quest does not advance.
- **Evidence**: `pack.ambient` shows `VCG01DocMitchellTravelToExamSpot` (001055BD), kept as must-complete, with `walk: straight line (no resident-tile path for the goal), 0 cached waypoints`. `actor.where 0x00104c0f` reads (1704, 7364, -1971) in two samples 5 s apart. No menu or dialogue is open.
- **Impact**: The documented new-game route of the reference title does not complete. Only run headless at about 30 fps; not tried on a display.
- **Related**: RT-3, RT-4, RT-17 (other NPC movement that does not complete; no shared cause established). The gate was last extended in `51b689545` (11-17). Not bisected.
- **Suggested Fix**: Find why no resident navmesh path exists to the exam-spot marker, and why the straight-line fallback stops. Bisect with the gate.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- RT-3: #7851
- RT-4: #7852
- RT-17: #7904
