# #8071: TD3-2026-12-23-01: `byroredux/src/combat.rs` was deleted into `combat/`; 14 doc and comment sites, one generator and its data file still name the old path

Labels: low, gameplay, combat, documentation, doc-rot, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**:
  - gate STALE rows: `docs/engine/ecs.md:670`, `docs/engine/m47-2-design.md:379`, `docs/engine/skill-use.md:182`
  - gate-blind (the gate does not see `path::symbol`, `combat.rs::fn` or files outside `docs/engine`): `docs/engine/charal-oblivion-ruleset.md:485` (`combat.rs::attack_damage`), `docs/engine/sneak-detection.md:518` (`combat.rs::sneak_strike`), `docs/feature-matrix.md:257` ("Implementation: `byroredux/src/combat.rs` (melee vertical slice)"), `docs/prd/p2p-coop.md:360`, `docs/prd/sneak-and-detection.md:145`
  - source comments: `crates/core/src/combat.rs:6`, `crates/core/src/character/fallout.rs:208`, `byroredux/src/cell_loader/references/mod.rs:421` (all backticked `byroredux/src/combat.rs`); bare `combat.rs` in `crates/core/src/ecs/components/creature_attack.rs:16`, `byroredux/src/npc_spawn/tests.rs:445`, `byroredux/src/boot/schedule/update/interaction_and_crime/interaction.rs:24`
  - generator: `scripts/game-ui-data/generators/menu-inventory-and-strings/page_strings.py:241` (`CB = 'byroredux/src/combat.rs'`, five `R('hud message', CB, ...)` rows) and the five `byroredux/src/combat.rs:LINE` cells of `docs/data/game-ui/native-page-strings.tsv`
- **Status**: NEW (the file split is #7969, CLOSED, which fixed no references; the audit-skill rows of the same path are Dim 4's)
- **Age**: c1b44da3d (2026-12-13, "Implement combat death and experience systems") deleted `byroredux/src/combat.rs`; `combat/{common,damage,death,defense,experience,input}.rs` replaced it
- **Effort**: small (path swaps; the TSV needs a regenerate)
- **Description**: `attack_damage`, `sneak_strike`, `melee_damage_charal_bonus` and `resolve_actor_root` now live in `byroredux/src/combat/common.rs`; the XP / level-up notices live in `combat/experience.rs`. `PendingSkillAdvances` (named by `skill-use.md:182` as living in the old file) is defined in `byroredux_scripting`, not in `combat/`. The generator opens `ROOT + path` for every `R(...)` row (`locate()`, line 55), so it exits with `FileNotFoundError` at the first CB row; the checked-in TSV has five rows pointing at line numbers in a file that no longer exists.
- **Evidence**: `ls byroredux/src/combat/`; `git log --diff-filter=D -1 -- byroredux/src/combat.rs`; `grep -rn "fn attack_damage\|fn sneak_strike" byroredux/src`.
- **Impact**: An auditor following `feature-matrix.md` or the ruleset docs to the melee path lands on a missing file; the UI-string generator cannot be re-run.
- **Suggested Fix**: Point each at `byroredux/src/combat/common.rs` (or the `combat/` module) and the symbol; repoint `CB` in the script at `combat/experience.rs` and regenerate the TSV; one commit for the docs, one for the generator + TSV.
- **Merge note**: the eleven audit-skill sites that name the same deleted path are TD4-2026-12-23-01.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
