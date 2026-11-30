# #7552: SYNC-2026-11-30-07: ItemInstance.condition was added to saves without a FORMAT_MAJOR bump

**Labels**: low,save-load,bug,game:fnv,game:fo3
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7552

**Severity**: LOW
**Location**: `crates/core/src/ecs/resources/mod.rs` (`ItemInstance`), `byroredux/src/save_io/serde_default_guard_tests.rs` (fingerprint refresh note)

## Description
`648b5935e` added `condition: Option<f32>` to the saved `ItemInstance`; `FORMAT_MAJOR` stayed at 153. The fingerprint was refreshed on purpose, with a comment that old snapshots omit the member and decode as full condition.

That covers old save to new build. It does not cover the reverse: no `deny_unknown_fields` is set, so by serde's default a v153 build from before the change would accept a newer save and ignore `condition`; saving again would then drop it (not tested). The `/audit-save` skill states that a new `Option` in a saved type needs a bump.

## Impact
Silent loss of item condition when a save moves to an older build with the same format number.

## Suggested Fix
Either bump `FORMAT_MAJOR`, or close this as intended and record the exception in the rule.

_Found during the 2026-11-30 audit-skill sync. Confirmed by reading the code at `76c1dd816`; not reproduced in a running engine, and no tests were run for this finding._

## Completeness Checks
- [ ] **SIBLING**: the same pattern checked in related code
