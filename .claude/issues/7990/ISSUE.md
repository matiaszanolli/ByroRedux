# #7990: TD3-2026-12-09-12: History-narrating comments (#6719 rule) concentrate in four more files

Labels: low, esm-plugin, nif-parser, renderer, tech-debt, documentation, doc-rot

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `crates/plugin/src/esm/records/misc/water.rs` (40 lines), `crates/nif/src/blocks/dispatch.rs` (37),
  `crates/plugin/src/esm/records/weather.rs` (29), `crates/renderer/src/mesh/geometry_ssbo.rs` (11; touched by 44973ee6b, 2026-12-09)
- **Status**: NEW (the 11-15 batch #6974 and 11-28 batch #7511 named other files; none of these four)
- **Age**: older than the window except `geometry_ssbo.rs`
- **Effort**: small per file, comment-only diffs
- **Description**: A narrow match ("Pre-fix", "Pre-#N", "used to", "previously", "formerly", "the first fix") over comment lines
  gives the counts above. Examples: `water.rs:11` "Pre-fix every XCWT reference dangled at cell load", `:632` "These fields were
  previously discarded"; `dispatch.rs:55` "Previously aliased to plain NiNode, dropping...", `:205` "Pre-#838 BSLODTriShape was routed
  through...", `:296` "Pre-#717 these were in the PPLighting arm", `:441` "Pre-fix 625 vanilla instances"; `weather.rs:22`
  "Pre-fix the constants below were ...", `:841` "used to require touching ten ...";
  `geometry_ssbo.rs:254,405,598,1368,1458,1692` ("used to be inseparable", "the pre-#3372 behaviour", "Pre-fix this re-copied both").
  Also in the window: `crates/core/src/ecs/resources/telemetry.rs:285,913,1266` ("This doc previously ...", "used to surface only as a warn").
- **Evidence**: `grep -nE "Pre-fix|Pre-#[0-9]+|used to |previously" <file>`; counts at b83efe25f.
- **Impact**: Comments carry issue history `git log` already holds; the live rule is harder to find.
- **Suggested Fix**: Per file, rewrite to the current rule plus the issue number after searching for tests that pin comment text. Not a bulk sweep.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: If a guard can see this class, extend it in the same commit
