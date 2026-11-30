# #7556: SYNC-2026-11-30-11: Library functions with no production caller: local-fire composite leftovers and play_oneshot_following

**Labels**: low,tech-debt,renderer,audio,bug
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7556

**Severity**: LOW
**Location**: `crates/renderer/src/vulkan/{volumetrics.rs,composite.rs}`, `crates/audio/src/world.rs`

## Description
- `VolumetricsPipeline::local_fire_sunlit` has no callers.
- `CompositePipeline::dispatch(.., local_fire_sunlit)`: I found no caller; production records through `dispatch_local_fire` and `dispatch_far_sun` (`context/post_passes.rs`). Left over from `94574cd4a` (#6838).
- `AudioWorld::play_oneshot_following` is called only from `crates/audio/src/tests.rs`, while doc comments in `world.rs` still describe it as a live path.

## Impact
Unused public surface that reads as if it were live. #7522 removed this kind of function.

## Suggested Fix
Confirm with a build after removal, delete them (moving any tests still worth keeping) and update the doc comments.

_Found during the 2026-11-30 audit-skill sync. Confirmed by reading the code at `76c1dd816`; not reproduced in a running engine, and no tests were run for this finding._

## Completeness Checks
- [ ] **SIBLING**: the same pattern checked in related code
