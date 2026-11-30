# #7551: SYNC-2026-11-30-06: Sneak speed accepts a non-finite or negative fMoveSneakMult

**Labels**: low,character,bug
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7551

**Severity**: LOW
**Location**: `crates/core/src/character/stance.rs` (`resolve`, `SneakSpeed::Setting` arm)

## Description
The authored `fMoveSneakMult` is used as is. `EsmIndex::game_setting_float` does no filtering. The `MovementTypes` arm of the same function does check its input, and #7484 added shared helpers in `character/gmst.rs` that are not used here.

## Impact
A negative, infinite or NaN setting from a mod would become the player's sneak walk and run multiplier.

## Suggested Fix
Filter with `gmst::non_negative` and report the executable default as the source when the authored value is rejected.

_Found during the 2026-11-30 audit-skill sync. Confirmed by reading the code at `76c1dd816`; not reproduced in a running engine, and no tests were run for this finding._

## Completeness Checks
- [ ] **TESTS**: a regression test pins this specific fix
- [ ] **SIBLING**: the same pattern checked in related code
