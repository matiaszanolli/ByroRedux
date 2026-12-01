# #7698 AI-1-05: `pack.ambient` cannot say why a flagged package won or lost, and its doc comment names a `kept` field that does not exist

**Labels**: low,ai,tech-debt,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 1 (diagnostics, AIP-DX-001 / AIP-G-001)
- **Location**: `byroredux/src/npc_spawn/ai_package.rs:1095` (field doc), `:1089-1103` (`PackageExplanation`), `byroredux/src/commands/pack_ambient.rs`
- **Status**: NEW (follow-up to GAMEPLAY-01's suggestion "show the ignored flag in `pack.ambient`", which was closed with #7224 without the display)
- **Trigger**: any actor with a Once Per Day, Must Complete or Continue If PC Near package (FNV 141 / 964 / 364 packages) inspected with `pack.ambient`.
- **Description**: `PackageExplanation::schedule_open` is documented "(a flag-extended window is reported by `kept`)" but the struct has no `kept` and `pack_ambient.rs` prints nothing about the three flags. A Must Complete winner past its window prints `schedule_open=false, winner=true`; a package blocked by Once Per Day prints `schedule_open=true, conditions_pass=true, installs` and not the winner, with no reason. The tool the AIP-DX work built to explain selection cannot explain the three selection flags, which is how AI-1-02/-03/-04 stay invisible.
- **Impact**: diagnosis cost only.
- **Related**: AIP-DX-001, #7224, #7243.
- **Suggested Fix**: add `kept` (Must Complete / Continue If PC Near extension) and `blocked_until` (Once Per Day) to `PackageExplanation` from `package_flags`, print them, and fix the stale comment.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
