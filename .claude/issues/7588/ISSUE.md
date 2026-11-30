# #7588 — EXT-D7-2026-11-30-07: `m-exteriors.sh all cycle` carries Skyrim's forced-weather FormID into the FO4 profile

**Labels**: low,terrain-exterior,test-gap,bug,game:fo4

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW
- **Dimension**: Acceptance gates and harness
- **Location**: `docs/smoke-tests/m-exteriors.sh:1354` (set in `skyrim_run`, not `local`), `:576` (used), `:1435-1436` (`skyrim_run` then `fo4_run` in one shell); `byroredux/src/commands/quest.rs:1448-1464`
- **Status**: NEW (e6851f95d)
- **Description**: `CYCLE_FORCE_WEATHER=0x0000081A` stays set after `skyrim_run`, so in `all cycle` the FO4 session sends `weather.force 0x0000081A lock` where a standalone `fo4 cycle` sends `weather.force none lock`. If Fallout4.esm has no WTHR with that ID, the command errors and nothing changes (the script ignores command errors); if it has one, FO4 is silently measured under an unintended locked weather. Which one applies was not checked (needs game data). A caller's environment value also leaks into every profile.
- **Evidence**: shell scoping; `run_selected` calls the functions in the current shell.
- **Impact**: `all cycle` and `fo4 cycle` do not issue the same script.
- **Related**: VLM-REG.
- **Suggested Fix**: declare `local CYCLE_FORCE_WEATHER=none` per profile, or pass it as a `run_profile` input.
- **Tier Violated**: n/a
- **Game Affected**: FO4
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. `CYCLE_FORCE_WEATHER` is assigned in `skyrim_run` without `local` and `all` runs `fo4_run` after it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
