# #7863 — AI-2026-12-07-D2-01: A restrained actor still walks a force-greet and a `ForceFlee`

Labels: low, ai, gameplay, bug

**Source**: `docs/audits/AUDIT_AI_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 2 (procedures and NPC-initiated interaction)
- **Location**: `byroredux/src/systems/forcegreet.rs:296`; `byroredux/src/systems/flee.rs:84` (`held_by_another`)
- **History**: NEW (incomplete fix of #7690)
- **Trigger**: `SetRestrained 1` on an actor that then receives a force-greet directive (a script, a crime alarm, or the wanted-player guard rush) or a `ForceFlee`.
- **Description**: #7690 cites the GECK rule that a restrained actor "will not move from their current position". The package pass, hostility and combat AI honour it. The force-greet walk is gated only by `npc_refuses_dialogue`, which has no restraint test (correctly, since a restrained actor may talk), and the flight gate tests only knockdown, unconsciousness and `SetActorsAI 0`.
- **Evidence**: neither file calls `collect_restrained` or reads `ActorControlState::restrained`. `raise_alarm` and `rush_wanted_player` do not filter restrained guards either.
- **Impact**: A restrained actor can walk to the player or run away. Vanilla exposure looks small: the New Vegas case examined (`FistoFXSCRIPT`) releases the restraint in the same frame as `StartConversation`.
- **Related**: #7690, #7705.
- **Suggested Fix**: Let a restrained force-greeter open the conversation only from where it stands (no walk step), and add restraint to `held_by_another`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
