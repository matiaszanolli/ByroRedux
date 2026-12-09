# #7991: TD4-2026-12-09-01: Two audit skills backtick runtime file names that no repo file carries (`boot.toml`, `launcher-boot.toml`)

Labels: low, tech-debt, documentation, doc-rot

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 4 Audit-finding rot
- **Location**: `.claude/commands/audit-mods/SKILL.md:74`; `.claude/commands/audit-tooling/SKILL.md:83` (twice `boot.toml`, once `launcher-boot.toml`)
- **Status**: NEW (handed over by Dim 3 from `_audit-validate.sh`'s deleted-basename advisory; no issue found by searching "boot.toml skill italic")
- **Age**: lines added by the 12-07 and 12-09 re-syncs (#7746 `3c2f86a63`, #7881 `ae38f67d2` prose); not a regression of an earlier finding
- **Effort**: trivial
- **Description**: `boot.toml` and `launcher-boot.toml` are files the launcher and `byroredux --import-load-order --write` create at run time, in the
  user's install. `git ls-files | grep -c boot.toml` is 0, so a backticked name asserts "a file exists in the tree right now" (Path-Reference Convention in
  `_audit-common.md`) and the gate lists all four as unresolved basenames. The same skills already italicise the same names elsewhere
  (`audit-mods/SKILL.md:74` has *launcher-boot.toml* in italics; `audit-mods/SKILL.md:69` and `audit-tooling/SKILL.md:88` use the bare name in plain text).
- **Evidence**: `_audit-validate.sh` output, `/tmp/audit/tech-debt/d3_validate_full.txt` lines 9-12; `grep -n 'boot\.toml' .claude/commands/*/SKILL.md`.
- **Impact**: Advisory noise on every validator run, which hides a real deleted-file reference when one appears (the gate prints 56 such refs across `docs/`).
- **Related**: Dim 3 `TD3-2026-12-09-11` (the same advisory class in `docs/engine`)
- **Suggested Fix**: Put the four names in italics (`*boot.toml*`, `*launcher-boot.toml*`), or write `` `<data dir>/boot.toml` `` if a path form is wanted.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: If a guard can see this class, extend it in the same commit
