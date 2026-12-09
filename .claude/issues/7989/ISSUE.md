# #7989: TD3-2026-12-09-11: Repository docs cite user-global memory notes as if they were repo files

Labels: low, tech-debt, documentation, doc-rot

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/{nifal,watal,exal,physal,nif-engine-translation-layer}.md` (`format_abstraction.md`), `docs/engine/material-abstraction.md:40`
  (`feedback_format_translation.md`), `docs/engine/lighting-from-cells.md:564` (`cell_record_structure.md`), `docs/engine/scripting.md:3505`
  (`papyrus_reference.md`, `papyrus_events_catalog.md`, `scripting_as_ecs.md`), `docs/engine/packal.md:119,200` (`ai_packages_procedures.md`),
  `docs/engine/charal-skyrim-ruleset.md:79` (`perk_entry_points.md`)
- **Status**: NEW
- **Effort**: small
- **Description**: These are `~/.claude` memory files; they are not in the tree (the gate lists each as an unresolved basename).
  A contributor or CI reader cannot open them, and the design rules they carry (GameVariant pattern, no per-game shader branches)
  are not stated where the docs cite them.
- **Evidence**: gate "ADVISORY (deleted-file refs)" output; `git ls-files | grep format_abstraction` is empty.
- **Impact**: Dangling references; some are the only citation of a rule the architecture relies on.
- **Suggested Fix**: Replace each with the in-repo owner (`docs/engine/architecture.md`, the PRD or `CLAUDE.md`), or italicise as "(private note)".

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: If a guard can see this class, extend it in the same commit
