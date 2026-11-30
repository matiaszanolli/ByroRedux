# #7569 — EXT-D7-2026-11-30-01: The FO3 MegatonWorld seam exemption passes any number of dirty pairs that sort after the Megaton pair

**Labels**: medium,terrain-exterior,test-gap,bug,game:fo3

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: MEDIUM
- **Dimension**: Acceptance gates and harness
- **Location**: `docs/smoke-tests/m-exteriors.sh:76-90` (`fo3_known_megaton_seams`), self-test `:218-234`; producer `byroredux/src/streaming_helpers.rs:571-609`, `byroredux/src/cell_loader/terrain_seam.rs:158-178`
- **Status**: NEW (introduced by 2225fb19a, Fix #6500, after the baseline; #6500 is closed)
- **Description**: The exemption checks only that `first_dirty_pair` lies in x -2..1, y -8..-5, that `pairs_dirty >= 1`, and that `height_mismatch_vertices <= 33 * pairs_dirty`. The last condition is always true for engine output: each dirty pair adds at most 33 mismatches (`check_seam` loops over `0..GRID`) and the total is the sum over dirty pairs. So the only real test is the position of the lexicographically smallest pair. The measured run has `first_dirty_pair=0,-8/0,-7`, which is present every run because it is authored data. Any new dirty pair that sorts after it (every pair with ax >= 1, which includes Wasteland-inherited ground to the east, the direction the boundary run travels per AUDIT_RUNTIME_2026-10-27 RT-4, and the ax = 0 pairs above it) is exempted with it. The function comment says "A seam anywhere else in FO3 (a Wasteland pair, a cell outside the footprint), a mismatch count no whole edges can explain ... still hard-fails"; that is false. The self-test's reject rows all put the foreign pair first, so they cannot see this. The #6500 investigation comment itself said a per-pair exemption for several pairs "would need the full pair list".
- **Evidence**: the function extracted from the script and called directly: `fo3 5 160 0,-8/0,-7` -> exempt; `fo3 9 292 0,-8/0,-7` -> exempt; `fo3 40 1320 0,-8/0,-7` -> exempt. The FO4 twin pins `pairs_dirty == 1`, 3 vertices and the pair, so it has no such hole.
- **Impact**: the `fo3 boundary` terrain-seam gate cannot fail on a new loader or Use-Land-Data seam regression in most of the traversal, while printing `PASS terrain seams (MegatonWorld's authored own-LAND seams, #6500)`.
- **Related**: #6500, #6458, #3306.
- **Suggested Fix**: have `terrain-seams:` print every dirty pair (or a count of dirty pairs outside a given rectangle) and require all of them inside the footprint. As a stopgap, pin the measured tuple as FO4 does (5 pairs, 160 vertices, `0,-8/0,-7`) and add a self-test reject row with that first pair and extra pairs.
- **Tier Violated**: n/a
- **Game Affected**: FO3
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. Reproduced by calling the extracted function under bash: `fo3 40 1320 0,-8/0,-7` returns exempt.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
