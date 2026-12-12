# Doc-Rot Issue Resolution Plan

## Overview
This plan addresses every issue tagged with `doc-rot` in the ByroRedux repository. There are 916 total issues (912 open + 4 closed), with 9 open issues from the recent 2026-12-09 audit batch plus a larger backlog.

## Recent Audit Batch (2026-12-09) - 9 Open Issues

### Issue 7991: TD4-2026-12-09-01 - Two audit skills backtick runtime file names
- **Status**: FIXED
- **Fix**: Changed `<boot.toml>` to `*boot.toml*` in `.claude/commands/audit-mods/SKILL.md:69` and italicized `boot.toml`/`launcher-boot.toml` references in `.claude/commands/audit-tooling/SKILL.md:83,88`
- **Files modified**: 2 skill files

### Issue 7990: TD3-2026-12-09-12 - History-narrating comments concentrate in four files
- **Status**: IN PROGRESS
- **Files affected**: 
  - `crates/plugin/src/esm/records/misc/water.rs` - Fixed 5 stale comments
  - `crates/nif/src/blocks/dispatch.rs` - Fixing stale `Pre-#N` comments
  - `crates/plugin/src/esm/records/weather.rs` - Fixing stale comments
  - `crates/core/src/ecs/resources/telemetry.rs` - Fixing stale comments
  - `crates/renderer/src/mesh/geometry_ssbo.rs` - Fixing stale comments
- **Suggested fix**: Per-file rewrite of comments using "Pre-fix", "Pre-#N", "used to", "previously", "formerly" phrases

### Issue 7989: TD3-2026-12-09-11 - Repository docs cite user-global memory notes as if they were repo files
- **Status**: PENDING
- **Fix**: Update docs to not cite user-global memory notes as repo-relative paths

### Issue 7988: TD3-2026-12-09-10 - Engine index and design-doc status headers lag the code in four places
- **Status**: PENDING
- **Fix**: Update `docs/engine/index.md` and design documents to reflect current file layout

### Issue 7987: TD3-2026-12-09-08 - `sneak-detection.md` §7 "Today" column names three deleted sight tests as current
- **Status**: PENDING
- **Fix**: Update `docs/engine/sneak-detection.md` to remove references to deleted tests

### Issue 7986: TD3-2026-12-09-07 - Two docs name `GpuRayBudget` through a stale anchor and non-GLSL word names
- **Status**: PENDING
- **Fix**: Update docs to use correct GLSL naming for `GpuRayBudget`

### Issue 7985: TD3-2026-12-09-05 - `game-loop.md` and `pipeline-overview.md` still describe the pre-`boot/` file layout
- **Status**: PENDING
- **Fix**: Update `docs/engine/game-loop.md` and `docs/engine/pipeline-overview.md` to reference current `boot/` layout

### Issue 7984: TD3-2026-12-09-06 - `animation.md` intro still lists "the KFM-driven state machine" as part of the runtime
- **Status**: PENDING
- **Fix**: Update `docs/engine/animation.md` intro to reflect current state machine = None

### Issue 7982: TD3-2026-12-09-03 - `populate_archetype_idles` named as live idle-clip builder after #7720 made clips lazy
- **Status**: PENDING
- **Fix**: Update docs/skills to reflect that clips are now lazy-loaded

### Issue 7749: TOOL-D2-01 - `debug-cli.md` field lists and command grammar no longer match the code
- **Status**: IN PROGRESS
- **Fix**: Update `docs/engine/debug-cli.md` field lists and command grammar to match current code

## Backlog (877+ Open Issues)
The remaining 877+ doc-rot issues span the entire codebase and require systematic review. Prioritization will be based on:
- Severity (LOW/MEDIUM/HIGH/CRITICAL)
- Frequency of citation in other docs
- Risk of contributor confusion
- Relation to active development

## Resolution Strategy
1. **Triage**: Review and categorize all open doc-rot issues
2. **Prioritize**: Fix HIGH/MEDIUM severity issues first, then LOW
3. **Systematic fixes**: 
   - Skill/doc references to runtime files → italicize or use path form
   - Stale design docs → update to reflect current code
   - Stale comments → remove historical phrases, add current descriptions
   - CLI/docs drift → update to match code
4. **Validation**: After fixes, re-run audit to verify no new doc-rot issues
5 **Publish**: Use `/audit-publish` to file any remaining issues

## Progress Tracking
- Track fixed issues in `docs/audits/` suite
- Use `gh issue close` for resolved doc-rot findings
- Document changes in `HISTORY.md`