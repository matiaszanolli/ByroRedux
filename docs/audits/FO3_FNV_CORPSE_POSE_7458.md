# Issue #7458: FO3/FNV authored corpse poses - heading about the vertical

## Acceptance Criteria

- [ ] The heading is established for FO3 and for FNV from evidence that can see a turn about the vertical
- [ ] `authored_root_rotation` and the `AccumRootBind` comment match the result
- [ ] **SIBLING**: Whether the Skyrim and FO4 pose paths rest on the same unverified heading is noted
- [ ] **TESTS**: The established heading is pinned by a test

## Current State

### Problem
The heading (rotation about the vertical/yaw axis) for FO3/FNV authored corpse poses has never been verified. The current code comment states:

> "Whether that is the heading the plugin authored is not established: lying extent,
> which fixed the convention, cannot see a turn about the vertical."

### Key Code

#### `AccumRootBind` struct (byroredux/src/ragdoll_pose.rs:595)
```rust
#[derive(Debug, Clone, Copy)]
pub(crate) struct AccumRootBind(pub(crate) Quat);
```

#### `authored_root_rotation` function (byroredux/src/ragdoll_pose.rs:625)
```rust
pub(crate) fn authored_root_rotation(bind: Option<AccumRootBind>, authored: Quat) -> Quat {
    bind.map_or(authored, |bind| bind.0 * authored)
}
```

This composes `bind * authored` when a bind is present, otherwise just `authored`.

### The Heading Question
Two candidates need to be compared:
1. **`bind * authored`** - the bind turn composed with the authored rotation
2. **`authored` alone** - just the authored rotation without the bind

The issue suggests: "The two candidates, `bind * authored` and `authored` alone, should differ by the bind's quarter turn about the vertical (confirm this first)."

### Evidence Needed
To establish the heading, we need to find FO3/FNV posed corpses where:
- The heading is constrained (lying on a bed, bench, or in a narrow space)
- We can see a turn about the vertical
- Comparison with original game at the same references would also settle it

### Related Issues
- **#7444** - Previous fix that moved root's bind turn off `Bip01`, and `authored_root_rotation` composes it back (`bind * authored`)
- **#6252** - Admitted the FO3/FNV humanoid rig
- **#6677** - Tilted FO4 corpses, a separate composition question
- **#6230** - Ragdoll first build

## Documentation

This issue requires original-engine capture data and corpse pose analysis that is not 
available in the ByroRedux repository. The current documentation reflects the code state,
pending heading verification from evidence.

### Next Steps (owner-driven)

1. **Obtain original-engine capture data** of FO3/FNV posed corpses where heading
   is constrained (lying on beds, benches, in narrow spaces)

2. **Compare** `bind * authored` vs `authored` alone for these corpses

3. **Determine** which candidate matches the original game's heading

4. **Update** the code:
   - Fix `authored_root_rotation` to use the established heading
   - Update `AccumRootBind` comment to document the heading

5. **Add a test** that pins the heading for FO3 and FNV

6. **Note sibling status** for Skyrim and FO4 pose paths

## Decision Point

The owner must decide between:
- **A**: Establish heading from evidence, update code and add test
- **B**: Document as unverified and keep current behavior with `Phase 0: verify` marker
- **C**: Make engine code changes based on assumed heading (with appropriate markers)
