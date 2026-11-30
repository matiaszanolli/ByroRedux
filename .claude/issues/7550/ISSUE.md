# #7550: SYNC-2026-11-30-05: Barter picks Fallout and Skyrim price rules by GameKind instead of the character profile row

**Labels**: low,character,gameplay,bug,game:fnv,game:fo3,game:skyrim
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7550

**Severity**: LOW
**Location**: `byroredux/src/barter.rs` (`BarterRules::from_index`)

## Description
The price model comes from the profile row (`index.character_rules.barter()`, #5921). But `FalloutTrade` is built when `index.game == GameKind::Fallout3NV`, and `buy_minimum` is `index.game == GameKind::Skyrim`.

`barter_rules_follow_the_profile_not_the_game` (`byroredux/src/barter/tests.rs`) does not catch this. Its first case is `GameKind::Fallout3NV` with the Skyrim profile and only asserts that the resource exists, so it passes even though `FalloutTrade` is also built from the game.

The game settings read in this function go through a closure with no finite or range filter, unlike the shared helpers in `crates/core/src/character/gmst.rs` (#7484).

## Impact
Per-game rules sit outside the CHARAL profile boundary, and the guard test's name promises more than it checks. A non-finite authored setting would reach pricing.

## Suggested Fix
Move the Fallout trade rules and the buy minimum onto the profile row, filter the settings with the `gmst` helpers, and make the test assert which price path is used.

_Found during the 2026-11-30 audit-skill sync. Confirmed by reading the code at `76c1dd816`; not reproduced in a running engine, and no tests were run for this finding._

## Completeness Checks
- [ ] **TESTS**: a regression test pins this specific fix
- [ ] **SIBLING**: the same pattern checked in related code
