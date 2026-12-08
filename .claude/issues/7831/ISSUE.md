# #7831 — FNV-2026-12-07-03: Intense Training, Tag!, Here and Now and Explorer do nothing when taken

Labels: medium, scripting, character, legacy-compat, game:fnv, bug

**Source**: `docs/audits/AUDIT_FNV_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: 5. **Mechanism owner**: `/audit-scripting` (VM commands), `/audit-character`.
- **Location**: ObScript command table (`crates/scripting/src/obscript_cmd.rs`, `command_is_modeled` in `crates/scripting/src/obscript_quests.rs:112-136`): no row for `0x1219`, `0x121b`, `0x1215` or `0x11f8`.
- **Description**: These perks are quest-stage perks. The perk runtime sets the `Generic` quest stage (`perk_body_system`), and the stage's result script calls a command with no handler.
- **Evidence** (probe joining `index.perks` Quest entries to the stage result scripts, then `command_is_modeled`):

  | Perk (playable) | `Generic` stage | Statement not hosted |
  |---|---|---|
  | Intense Training, 10 ranks | 101-110 | `AddSpecialPoints 1` |
  | Tag! | 40 | `AddTagSkills 1` |
  | Here and Now | 10 | `GetXPForNextLevel` (then `RewardXP`) |
  | Explorer | 50 | `ShowAllMapMarkers 1 0 0` |

  The non-playable `PowerArmorTraining` (`SetPCCanUsePowerArmor`) is in the same state.
- **Impact**: The level-up spends a perk slot and changes nothing. Intense Training is the only way the CHARAL capture documents to raise a SPECIAL at level-up (`docs/engine/charal-fnv-fo3-ruleset.md`).
- **Suggested Fix**: Host `AddSpecialPoints`, `AddTagSkills` and `GetXPForNextLevel` against the chargen and level state. Until a command is hosted, consider not offering the perk. Add the result scripts to the VM coverage census: `obscript_tools ids` reads `SCPT` records only, which report 0 of 23,535 uses unmodeled while stage and `INFO` result scripts hold 116 of 17,139.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
