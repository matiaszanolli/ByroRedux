# AI-2026-12-31-D4-01: Knockdown erases assault attribution when the victim resumes combat

[GitHub issue #8205](https://github.com/matiaszanolli/ByroRedux/issues/8205) · high, ai, gameplay, bug, combat

Knockdown saves the fight target and whether the fight is ambient. The intervening cleanup discards AssaultedByPlayer because the victim is temporarily neither fighting nor fleeing.

### Trigger
Any hour in an Oblivion or Skyrim cell. Assault an innocent who fights back, successfully push them into a ragdoll for at least one provocation pass, then kill them after they get up and resume that fight.

### Location
`byroredux/src/systems/knockdown.rs:105–120, 143–166, 220` (`knock_down`, `release_actor_for_ragdoll`, `resume_fight`, `get_up_system`), `byroredux/src/crime.rs:255–291` (`in_fight_with`, `settle_assault_marks`, `player_started_fight`), `byroredux/src/combat/damage.rs:202–203, 274–275`

### Evidence
`audit_probe_assault_survives_knockdown` — After resumption AiCombatState existed but both `player_strike_is_crime` and `player_started_fight` returned false. `fight_to_resume` keeps the player in KnockedDown.fighting, then `release_actor_for_ragdoll` removes AiCombatState. `provocation_system` calls `settle_assault_marks` every frame, even with no hits. `in_fight_with` ignores the saved target. `resume_fight` reinstates the same combat, and now `player_strike_is_crime` rejects a retaliating victim while `player_started_fight` finds no mark. An isolated probe exercises the successful push branch's teardown and resumption directly, without simulating the physics.

### Impact
The lethal blow skips `report_strike`, so the player evades the murder charge and the engine does not record murder knowledge or the applicable murder faction flag.

### Suggested Fix
Keep attribution with a fight parked by a knockdown. Release it when no fight resumes or the target changes. Test interrupted player assaults alongside NPC-initiated fights.

### Related
#7803 fixed the uninterrupted fight. #7706 retained combat through pushes. Neither test combines both transitions.

## Audit source
AI-2026-12-31-D4-01 · 4 (combat decisions and knockdown) · `docs/audits/AUDIT_AI_2026-12-31.md` at `c8e3042f9` (audited code). The named probes ran in a disposable checkout. They are synthetic fixtures outside the repository test suite.

## Completeness Checks
- [ ] **SIBLING** — Check player-initiated and NPC-initiated fights through knockdown and recovery.
- [ ] **LOCK_ORDER** — Preserve TypeId-sorted acquisition if lock scopes change.
- [ ] **TESTS** — Add a regression test for the trigger and expected outcome above.
