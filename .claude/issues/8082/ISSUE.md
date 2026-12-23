# #8082: TD4-2026-12-23-05: Eight "still open" callouts name issues GitHub has closed

Labels: low, documentation, doc-rot, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW (several skills contradict each other on the same issue, e.g. `#6048`)
- **Dimension**: 4
- **Location / state** (`gh issue view N --json state`; all checked live):
  - `#6048` terrain collider material - CLOSED 2026-12-13 (66a069357, "closed on that basis"), yet `audit-audio/SKILL.md:89` ("all part of open #6048"), `audit-exterior/SKILL.md:47` ("part of open #6048"),
    `audit-skyrim/SKILL.md:14` ("which stays open"), `audit-esm/SKILL.md:662` ("which stays OPEN") still call it open; `audit-physics:52` and `audit-fo3:71` already say closed.
  - `#7458` KF corpse heading - CLOSED 2026-12-12 (1859d9ada): `audit-ai/SKILL.md:17` "#7457 and #7458 stay open" (`audit-ecs:599` has it right; #7457 is still open).
  - `#7428` FogParam roles - CLOSED 2026-12-12: `audit-exterior/SKILL.md:37` "whether the original matches stays open, #7428".
  - `#7449` SpeedTree Phase 3 - CLOSED 2026-12-14: `audit-fo3/SKILL.md:100` ("#7449 is open") and `audit-speedtree/SKILL.md:95` ("3 (#7449, ...), 4 (#7450) and 5 (#7451) are open"); #7450/#7451 are open.
  - `#6662` M42 Phase 4 Wave 3 - CLOSED 2026-12-14: `audit-oblivion/SKILL.md:71` "#6662 stays open for the rest of that wave (CastMagic, the remaining Find classes)" (the skill's own `:120`/`:90` text treats CastMagic and object-type Find as done).
- **Description**: sampled all 68 distinct issue numbers within 100 characters of an open-state phrase ("still open", "stays open", "is open", "Known-open", "Existing", "open #") across `.claude/commands`
  and read the 37 CLOSED ones in context; the above are the ones where the skill genuinely calls the issue open. The reverse direction (207 "closed/fixed #N" claims) found none that are actually OPEN
  (the two regex hits, #6065 and #6350, are worded "open"/"part-shipped" and are correct). `audit-scripting:85`'s Known-open list was re-verified 2026-12-14 and is right.
- **Suggested Fix**: reword each to past tense with the closing commit; for #7428 and #6662 say what residue (if any) is tracked elsewhere. `_audit-validate.sh`'s closed-issue cue (#6383) missed these because the phrasing is "stays open" next to a hash, not "known open". Effort: small.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
