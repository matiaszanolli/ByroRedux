# #8051: INC-24: backup files and plan notes are committed

Labels: low, tech-debt, bug

From the incremental audit of `b83efe25f..c17604a3e` (2026-12-12), finding INC-24.

- **Severity**: LOW
- **Dimension**: tech-debt
- **Location**: `byroredux/src/crafting.rs.bak` (2,377 lines), `.claude/commands/audit-speedtree/SKILL.md.bak`, `DOC_ROT_PLAN.md`, `PLAN_7952_7953.md`
- **Status**: NEW
- **Changed in**: 54d675f7d, 28c0d70d4
- **Description**: the two root notes also have no row in `_audit-owners.md`.
- **Suggested Fix**: delete them.

## Notes
- The committed `.bak` also breaks the path gate: `.claude/commands/_audit-validate.sh` exits 1 with no message, because `crafting.rs.bak` matches no `.rs` path in the ownership advisory and the empty `grep` fails under `set -o pipefail`. With `pipefail` off the gate ends `OK: all path references valid.`

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
