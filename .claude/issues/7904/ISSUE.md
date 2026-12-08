# #7904 — RT-17: Sunny does not route through the saloon door on the VCG02 route

Labels: low, ai, quests, game:fnv, bug

**Source**: `docs/audits/AUDIT_RUNTIME_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Observed by running the engine at `325a9f05f`; the gate was not re-run at filing. `d20818e7c` has since changed gait and system-schedule code, so reproduce first.

- **Severity**: LOW
- **Dimension**: Smoke gate (route)
- **Location**: `docs/smoke-tests/fnv-vcg02-route.sh`
- **History**: NEW (seen 11-28, not filed)
- **Game / Cell**: FNV, `GSProspectorSaloonInterior`
- **Baseline / Current**: reaches the range / stays at (461, 3460, -337), 2 of 2
- **Description**: Fails after "Sunny agreed to teach the player".
- **Evidence**: The 11-28 observation traced part of it to the script never recording the meeting, and found a second stop at a door after fixing that. Not re-verified here.
- **Impact**: The outdoor half of the route is ungated.
- **Related**: RT-2, RT-3, RT-4
- **Suggested Fix**: Record the meeting in the script as `p5-fnv-quest-persistence.sh` does, then trace the door stop.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- RT-2: #7818
- RT-3: #7851
- RT-4: #7852
