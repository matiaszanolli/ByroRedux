# #7553: SYNC-2026-11-30-08: NIF real-data tests: single-archive helpers skip a missing archive even under BYROREDUX_REQUIRE_GAME_DATA

**Labels**: low,nif-parser,test-gap,bug
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7553

**Severity**: LOW
**Location**: `crates/nif/tests/common/mod.rs` (`open_mesh_archive`, `open_ba2_by_name`), `crates/nif/tests/parse_real_nifs.rs`

## Description
When the data directory resolves but the archive file is missing, both helpers print `skipping:` and return `None`. Neither consults `require_game_data` or the strict-lane variable, so a caller that returns early on `None` passes.

Note: `run_all_meshes_gate` skipping individual missing archives is deliberate (its doc comment, #3466) and it requires at least one to be present. Keep that decision in mind, in particular for optional DLC archives; under the strict lane it can still pass with only part of its list.

Related stale comment: the doc above `parse_rate_starfield_all_meshes` says it walks "all 5" mesh archives; it lists 13.

## Impact
A real-data gate can go green without measuring what it names. #7532 fixed this pattern elsewhere.

## Suggested Fix
Fail under the strict lane when a required archive is absent, with a separate path for optional archives. Fix the comment.

_Found during the 2026-11-30 audit-skill sync. Confirmed by reading the code at `76c1dd816`; not reproduced in a running engine, and no tests were run for this finding._

## Completeness Checks
- [ ] **TESTS**: a regression test pins this specific fix
- [ ] **SIBLING**: the same pattern checked in related code
