# #8078: TD4-2026-12-23-01: Eleven `byroredux/src/combat.rs` refs in audit skills name a file that became the `combat/` directory (c1b44da3d, #7969)

Labels: low, documentation, doc-rot, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW (the gate fails on them, so CI-adjacent; no audit shown misled yet)
- **Dimension**: 4 Audit-Finding Rot
- **Location**: `.claude/commands/audit-character/SKILL.md:35,41,72,113,158` (and `:161` bare `combat.rs` = a different file, see -03),
  `audit-oblivion/SKILL.md:120`, `audit-tech-debt/SKILL.md:107,253`, `_audit-owners.md:286` (owner row matches no path),
  `audit-runtime/SKILL.md:46` (bare `combat.rs`, the "shared hit path")
- **Status**: NEW
- **Description**: c1b44da3d (2026-12-13) split `byroredux/src/combat.rs` (4657 lines) into `byroredux/src/combat/{common,damage,death,defense,experience,input}.rs`
  plus tests; `byroredux/src/combat.rs` no longer exists. Each citation must follow the symbol to its child:
  - `install_{armor_rating,block,fall}_model` (audit-character:35, audit-oblivion:120's `installer_doc_source_tests`) -> `combat/common.rs:414-440`; the
    doc-splice test `every_rule_row_installer_documents_its_own_model` (audit-tech-debt:253) -> `combat/installer_doc_source_tests.rs`.
  - `melee_damage_charal_bonus` (audit-character:41) -> `combat/common.rs:137`; `grant_experience` (audit-character:41,72) -> `combat/experience.rs:208`.
  - `the_player_rule_row_installers_follow_the_profile_not_the_game` (audit-character:113) -> `combat/tests.rs:1026`.
  - "Consumers in `byroredux/src/combat.rs`" (audit-character:158) -> `byroredux/src/combat/` (`common.rs`, `damage.rs`, `defense.rs`).
  - `_audit-owners.md:286` row -> `byroredux/src/combat` (same shape as the `byroredux/src/inventory` / `crafting` rows beside it); the audit-gameplay Paths line already says `byroredux/src/combat/`.
  - audit-tech-debt:107 is the live-finding paragraph for `combat.rs` 2044 prod LOC; see -02.
- **Evidence**: `git ls-files byroredux/src/combat*` -> only `combat/`; `git grep -nw` of each symbol above resolves to the child cited.
- **Related**: `crates/core/src/combat.rs` (`OblivionDamageSettings`) is a different, live file; `_audit-owners.md:51` and the `crates/core/src/combat.rs` refs are correct.
- **Suggested Fix**: replace each path with the child above; make the owners row the directory. Effort: trivial. Age: c1b44da3d, 2026-12-13.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
