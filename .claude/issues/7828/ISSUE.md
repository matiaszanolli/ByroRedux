# #7828 — CHAR-2026-12-07-D4-02: A race chosen in character creation changes no skills or racial abilities

Labels: medium, character, game:skyrim, game:oblivion, bug

**Source**: `docs/audits/AUDIT_CHARACTER_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: Population Boundary
- **Game**: Skyrim, Oblivion
- **Source**: the chosen race's `RACE` record (skill bonuses and `SPLO` list), which the engine already applies to NPCs
- **Location**: `byroredux/src/chargen.rs:330-337`; `byroredux/src/systems/character.rs` (`player_identity_sync_system`); `byroredux/src/inventory/catalog.rs:397-405`
- **Description**: `ChargenChoice::RaceSex` writes `CharacterIdentity`, syncs `Background.race_form_id` and rebuilds the body. `ActorValues`, `SpellList`, `RaceSpells` and the constant-spell modifiers were stamped by `attach_to_player` from the Player record's race and are not touched.
- **Evidence**: A probe through `ResolvedNpc` + `derive_resolved_actor_values` on `Skyrim.esm`: the Player record is `NordRace` (Illusion 15, Destruction 15, racial spells `000AA020`, `000E40C3`); the same record as `HighElfRace` gives Illusion 25, Destruction 20 and spells `000E40C8`, `00105F16`. A player who picks High Elf keeps the Nord column. `Game.ShowRaceMenu()` opens this page (GUI-PAGE-002); the PRD does not declare race stats out of scope. `AddRaceSpells` / `RemoveRaceSpells` also keep acting on the Nord list.
- **Impact**: Skyrim and Oblivion characters have the wrong starting skills and abilities for any race but the record's. Conditions on `GetIsRace` and actor values disagree about who the player is. FO3/FNV races carry no such stats.
- **Related**: D4-01; #5413 (`RaceSpells` stamp).
- **Suggested Fix**: On a race change, remove the old racial abilities and their modifiers, apply the new race's, and re-seed the race terms of the pools and skills; replay it after a load from the saved identity. If this is meant to wait for a later phase, state it in the chargen module doc and the PRD.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
