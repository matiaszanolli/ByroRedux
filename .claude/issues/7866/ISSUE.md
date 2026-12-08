# #7866 — AI-2026-12-07-D4-04: The hostility module doc still says detection is only a sight test

Labels: low, ai, documentation, doc-rot

**Source**: `docs/audits/AUDIT_AI_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 4 (perception, hostility, combat)
- **Location**: `byroredux/src/systems/faction_hostility.rs:41-43`
- **Trigger**: none (documentation).
- **Description**: The doc says the detection meter (sound, light, sneak skill, view cone) is not modelled. Contact with the player now goes through `detection::detects`, which uses those terms.
- **Impact**: A reader would treat shipped behavior as a declared gap.
- **Related**: A second stale sentence sits at `crates/scripting/src/obscript_more/tail.rs:560-561` ("no crime system flags a murder"), although `report_strike` sets that flag.
- **Suggested Fix**: Rewrite both comments to match the code.

## Completeness Checks
- [ ] **SIBLING**: Same stale statement checked in other docs and comments
