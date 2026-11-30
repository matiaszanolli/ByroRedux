# #7555: SYNC-2026-11-30-10: XYZ-Euler key densification is capped per call only, with no aggregate budget

**Labels**: low,nif-parser,animation,test-gap,bug
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7555

**Severity**: LOW
**Location**: `crates/nif/src/anim/keys.rs` (`convert_xyz_euler_keys`)

## Description
`11f7b4210` made the conversion insert intermediate samples: up to 64 segments per authored span and 4096 added keys per call (`let mut remaining = 4096`). Nothing bounds the total across one import.

I found no test under `crates/nif/src/anim/tests/` that asserts the inserted samples.

## Impact
By analogy with #5486 (B-spline sampling capped per channel but not in aggregate), many controlled blocks sharing one high-travel `NiTransformData` could multiply allocations. This is inferred from the code; no crafted file was tried and memory use was not measured.

## Suggested Fix
Charge the added keys to a per-import budget (see how #5486 was fixed), and add a test for the densified output and the cap.

_Found during the 2026-11-30 audit-skill sync. Confirmed by reading the code at `76c1dd816`; not reproduced in a running engine, and no tests were run for this finding._

## Completeness Checks
- [ ] **TESTS**: a regression test pins this specific fix
- [ ] **SIBLING**: the same pattern checked in related code
