# #7865 — AI-2026-12-07-D4-03: An actor knocked out after it saw the player keeps its old awareness

Labels: low, ai, gameplay, bug

**Source**: `docs/audits/AUDIT_AI_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 4 (perception, hostility, combat)
- **Location**: `byroredux/src/detection/tick.rs:184` (the `acting_actors` walk); `:124` (`detects`); `:139` (`unaware_of_player`)
- **History**: NEW (incomplete fix of #7691)
- **Trigger**: Oblivion or Skyrim. Be detected by an NPC, then have it made unconscious or knocked down, and strike it while sneaking or run a script that calls `GetDetected`.
- **Description**: The tick skips incapacitated detectors, so their stored `Awareness` is neither updated nor removed. `GetDetected` reads it, and on the games whose strike value is not recomputed, the sneak-attack check reads `awareness.terms.value` from before the knock-out.
- **Evidence**: the guard test `an_incapacitated_actor_is_no_detector` covers only an actor that was never evaluated (`Awareness` absent).
- **Impact**: An unconscious actor still "detects" the player, and a sneak attack on it can be refused.
- **Related**: #7691.
- **Suggested Fix**: Remove or reset `Awareness` for incapacitated detectors in the tick, and extend the test to knock out an already aware detector.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
