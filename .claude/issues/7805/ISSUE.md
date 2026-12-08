# #7805 — CHAR-2026-12-07-D4-01: Fallout 3 and New Vegas player skills never follow SPECIAL

Labels: high, character, game:fo3, game:fnv, bug

**Source**: `docs/audits/AUDIT_CHARACTER_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: Population Boundary
- **Game**: FO3, FNV
- **Source**: `docs/engine/charal-fnv-fo3-ruleset.md:63` ("Base (chargen): `2 + 2·governing + ceil(Luck/2)` from SPECIAL")
- **Location**: `byroredux/src/chargen.rs:338-353`; `byroredux/src/inventory/catalog.rs:405`; `crates/plugin/src/esm/records/actor_value_derive.rs:665`
- **Description**: `base_skill` has one production caller, `derive_autocalc_actor_values`. For the player it runs once, when `build_player_character_template` derives from the Player `NPC_` record, and writes each skill as an authored base. Chargen then calls `set_base` on SPECIAL codes 5..=11 only. `player_derived_stats_system` refreshes `PlayerOnly` derived rows, and no ruleset row produces a skill.
- **Evidence**: The Player record in both `FalloutNV.esm` and `Fallout3.esm` has auto-calc clear and `DATA` SPECIAL `[5,5,5,5,5,5,5]`, so every skill is seeded at 2 + 10 + 3 = 15. After the Vit-o-matic raises Charisma to 8, Barter and Speech still read 15 instead of 21. `CharacterRuleset::actor_value` returns the authored base, so conditions see the stale value. The `fnv-new-game.sh` gate answers the SPECIAL screen with the values it was shown, so it cannot see this.
- **Impact**: Every FO3/FNV new game that moves a SPECIAL point has wrong skills: dialogue and quest skill checks, barter prices, the VATS skill term and detection. The same holds for any later SPECIAL change (an ability, a chem, `modav`). The Health and AP rows do follow, which hides it. There is no in-game workaround.
- **Related**: #1663 (NPC auto-calc population); `level_up::increase_skill` writes spent points into the same `base`.
- **Suggested Fix**: Treat the SPECIAL term of a player skill as a refreshed base, as the player pools are, and move level-up spends out of `base` (the saved `stored` layer already exists) so a refresh cannot erase them. Add a test that changes SPECIAL through `chargen::apply` and reads a skill.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
