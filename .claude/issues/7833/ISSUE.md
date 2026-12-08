# #7833 — FO3-D5-001: Sleeping in a bed restores no Health and heals no crippled limb

Labels: medium, gameplay, legacy-compat, game:fo3, game:fnv, game:oblivion, bug

**Source**: `docs/audits/AUDIT_FO3_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: 5 (gameplay data); mechanism `/audit-gameplay`
- **Location**: `byroredux/src/oblivion_rest.rs:139-171` (`step_request`), `byroredux/src/systems/script_requests.rs:304-318` (`finish_sleep`)
- **Description**: A confirmed bed sleep runs `finish_sleep`, which advances the game clock and pushes a `SleepCompleted`. Nothing else happens. The only consumer of `SleepCompletions` is `oblivion_level_system`, which acts only on Oblivion's pending skill-use levels. No restore runs on a clock jump either.
- **Evidence**: `byroredux_scripting::obscript_actor_values::reset_health` (Health plus the limb-condition values) is called only by `revive` and the ObScript `ResetHealth` command. FO3's own data states the rule: `LSCR` `GeneralLoadScreen02`, "Sleeping in any bed will fully restore your Health and heal any crippled body parts", and `MESG` `HelpHealingLimbs` / `CGTutorialCripple` tell a crippled player to sleep. The engine now draws these loading tips on the installed loading screen.
- **Impact**: A damaged or crippled FO3 player who sleeps wakes unchanged. Stimpaks still work. New Vegas shares the code (outside Hardcore); I measured the data on FO3 only.
- **Related**: `1ffe8a959`, `11f7b4210`; limb effects #6646 make a crippled leg slow the player.
- **Suggested Fix**: On a completed, uninterrupted bed sleep, take the restore from a `CharacterRulesProfile` row and apply `reset_health` for the Fallout 3 / New Vegas rows (New Vegas gated off in Hardcore). Waiting must not restore.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
