# #7458: FO3/FNV authored corpse poses: the heading about the vertical has never been verified

https://github.com/matiaszanolli/ByroRedux/issues/7458
Labels: bug, game:fnv, game:fo3, low, physics, test-gap

Follow-up to #7444. HEAD `c20472e48`. The heading is unverified, not known to be wrong.

## Description
An FO3/FNV authored corpse pose (`XRGD`) applies entry 0 to `Bip01 NonAccum`. Since #7444, skeleton setup moves the root's bind turn off `Bip01`, and `authored_root_rotation` composes it back (`bind * authored`), so posed corpses lie as they did before. Whether that was ever the heading the plugin authored is not established. The comment on `AccumRootBind` (`byroredux/src/ragdoll_pose.rs`) says so.

## Why the existing checks do not settle it
- The rotation convention was chosen by lying extent, which cannot see a turn about the vertical.
- The offset checks compare bone lengths. Entry positions are parent-relative offsets (entry 0's is zero), so they give no heading.

## Suggested check
The two candidates, `bind * authored` and `authored` alone, should differ by the bind's quarter turn about the vertical (confirm this first). Pick several FO3 and FNV posed corpses where heading is constrained, such as lying on a bed or bench or in a narrow space, and see which candidate fits the geometry. A comparison with the original game at the same references would also settle it. Use more than one corpse per game.

## Related
#6252 (admitted the FO3/FNV humanoid rig, closed), #6677 (tilted FO4 corpses, a separate composition question).

## Acceptance Criteria
- [ ] The heading is established for FO3 and for FNV from evidence that can see a turn about the vertical
- [ ] `authored_root_rotation` and the `AccumRootBind` comment match the result
- [ ] **SIBLING**: Whether the Skyrim and FO4 pose paths rest on the same unverified heading is noted
- [ ] **TESTS**: The established heading is pinned by a test
