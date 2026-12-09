# #7982: TD3-2026-12-09-03: `populate_archetype_idles` is named as the live idle-clip builder in two places after #7720 made clips lazy

Labels: low, animation, ai, tech-debt, documentation, doc-rot

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/scripting.md:1651-1652`; `byroredux/src/systems/archetype_idle.rs:3` (module doc)
- **Status**: NEW
- **Age**: 3c9951abe (#7720, 2026-12-09) deleted the function and updated `memory-budget.md` and the PRD only
- **Effort**: trivial
- **Description**: Both say `populate_archetype_idles` resolves every third-person `MT` entry once per world into
  `ArchetypeIdleClips` ("50 of the 556 entries"). `memory-budget.md:745-752` records the replacement: `prepare_archetype_idles`
  only readies the resource and `archetype_idle_system` plus the frame's actor-graph step build one entry on first need.
  No `fn populate_archetype_idles` exists.
- **Evidence**: `grep -rn "fn populate_archetype_idles" crates byroredux` is empty.
- **Impact**: The scripting doc describes an eager once-per-world build the engine no longer does.
- **Suggested Fix**: Point both at `asset_provider::prepare_archetype_idles` and the on-first-need build; keep the
  "50 of 556 resolve" figure only if it is still true of the lazy path.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: If a guard can see this class, extend it in the same commit
