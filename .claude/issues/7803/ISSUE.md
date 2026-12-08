# #7803 — AI-2026-12-07-D4-01: Killing an innocent with two or more blows is no longer murder

Labels: high, ai, combat, gameplay, bug

**Source**: `docs/audits/AUDIT_AI_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: 4 (perception, hostility, combat)
- **Location**: `byroredux/src/crime.rs:248` (`player_strike_is_crime`); `byroredux/src/combat.rs:823` and `:891`
- **History**: NEW (introduced by the fix for #7678, 36f96b474)
- **Trigger**: Oblivion or Skyrim, any cell. Strike a neutral NPC that is neither Cowardly nor a Friend or Ally of the player, let a frame pass, and kill it with a later blow.
- **Description**: The first blow is judged before the victim reacts and is charged as assault. `provocation_system` then arms `AiCombatState` against the player. Every later strike sees `fighting_player == true` and is not a crime, so `report_strike(.., killed = true)` never runs. The engine does not remember that the player started the fight.
- **Evidence**:
  - `player_strike_is_crime` returns `!fighting_player && !actor_would_attack(..)`.
  - The test `a_struck_bystander_fights_back_after_the_first_blow_is_charged` (`byroredux/src/combat.rs:2680`) pins this: after the second blow kills, the bounty is still only `attack_gold`. The commit message states the same outcome.
  - The sources the code rests on say something narrower. UESP *Oblivion:Crime* says self-defence is legal and "If your assault kills the NPC in one hit, you will only receive a bounty for murder". UESP *Skyrim:Crime* says "Self-defense against an **unprovoked** assault is legal". A victim that the player attacked first is not making an unprovoked assault.
- **Impact**:
  - No murder bounty and no infamy.
  - `FactionFlag::Murder` is never set, so `IsPCAMurderer` and `GetPCFactionMurder` stay false. A raw `SCTX` scan of `Oblivion.esm` finds `DarkBrotherhoodScript` testing `IsPCAMurderer == 1`, and the Fighters, Mages, Thieves Guild and Dark Brotherhood expulsion or follow-up scripts reading `GetPCFactionMurder`. Only a one-blow kill (or a kill after the victim has lost contact) satisfies them.
  - No `Murder` crime knowledge is recorded, on any game.
- **Related**: #7678.
- **Suggested Fix**: Keep the first blow's judgment for the length of that fight: if the player started it (`AssaultedByPlayer`, or a mark set by `provoke` that is cleared when the fight ends), a kill is still murder. The mark must exist on games with no `CrimeModel` and must not apply to a fight the NPC started. Update the test that pins the current outcome, and the module doc at `crime.rs:16-20`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
