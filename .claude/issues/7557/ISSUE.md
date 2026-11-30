# #7557: SYNC-2026-11-30-12: Misplaced #[inline] and two out-of-date comments after the 2026-11 fix waves

**Labels**: low,tech-debt,doc-rot,documentation
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7557

**Severity**: LOW
**Location**: `byroredux/src/cell_loader/spawn.rs`, `byroredux/src/boot/schedule/update/interaction_and_crime/interaction.rs`, `crates/plugin/src/esm/records/list_merge.rs`

## Description
1. `spawn.rs`: an `#[inline]` sits above the doc comment of `placement_is_disabled`; `light_radius_or_default`, further down, has none. It appears to have been left behind when doc blocks were moved.
2. `interaction.rs`: the access-declaration comment says a bed is offered for sleep where the ruleset levels by skill use (`supports_rest`). `supports_rest` is now true for any installed `CharacterRuleset`.
3. `list_merge.rs` module doc: it says the `COED` owner and condition are not decoded and take no part in the comparison. The condition is now decoded and compared. Check what remains true of the owner.

## Impact
Misleading to readers; the attribute applies to a different function than intended.

## Suggested Fix
Move the attribute and rewrite both comments.

_Found during the 2026-11-30 audit-skill sync. Confirmed by reading the code at `76c1dd816`; not reproduced in a running engine, and no tests were run for this finding._

## Completeness Checks
- [ ] **SIBLING**: the same pattern checked in related code
