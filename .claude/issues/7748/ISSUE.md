# #7748 TOOL-D1-01: `mcm.accept` takes `nan` / `inf` for a slider and writes it into saved state or the profile's MCM settings

Labels: low,tech-debt,scripting,bug

From the tooling audit of 2026-12-05 (`docs/audits/AUDIT_TOOLING_2026-12-05.md`), audited at 456c9647a. Found by reading the code; not reproduced at run time.

- **Severity**: LOW
- **Dimension**: Debug Trust Boundary
- **Exposure**: any local process on a debug build, or a release launched with `BYRO_DEBUG_SERVER=1`; needs an open MCM slider dialog
- **Location**: `byroredux/src/commands/mcm.rs` (slider answer); `crates/scripting/src/mcm/helper.rs` (`write_number`)
- **Status**: NEW (sibling of #6575, which fixed `entity.move` / `place.at`)
- **Description**: The slider answer is `value.parse()` into `f32`, which accepts `nan` and `inf`, and nothing downstream filters it. For an MCM Helper control the value goes into `Globals` or `QuestScriptVariables` (both saved), or as text into the profile's `<mod>.ini`.
- **Evidence**: `McmDialog::Slider { .. } => McmAnswer::Slider(value.parse().map_err(..)?)`.
- **Impact**: A non-finite saved value makes every later save abort ("save ABORTED", `byroredux/src/save_io/commands.rs`) until it is overwritten. No unloadable save is produced. A non-finite ModSetting persists in the profile INI.
- **Suggested Fix**: Require `is_finite()` in the console arm (as `story_actions.rs` does), and optionally in `mcm::accept`; one test.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
