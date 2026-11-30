# #7582 — EXT-D6-2026-11-30-04: The object moat metric treats a cell as unauthored when any coarser ancestor quad is missing

**Labels**: low,terrain-exterior,test-gap,bug,game:fo4

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW (diagnostic / gate blind spot; drawing is correct)
- **Dimension**: Distant LOD and trees
- **Location**: `byroredux/src/streaming_helpers.rs:449-464`; `byroredux/src/cell_loader/lod_bands.rs:436` (the probe)
- **Status**: NEW
- **Tier Violated**: n/a
- **Game Affected**: FO4 (vanilla data shows the gap); FO76 and modded Skyrim by construction
- **Description**: the `unauthored` predicate takes every `false` entry of `lod_object_available`, at any level, and
  excludes its whole footprint. A `false` at level 8, 16 or 32 says only that this level has no file. The object ring
  probes `available(level)` for too-near coarse quads (the coarsen escape), and `false` is cached even though the
  descent then draws authored finer children.
- **Evidence**: `missing.iter().any(|&(level, qx, qy)| cx >= qx && cx < qx + level && ...)`. FO4 Commonwealth: 77 of
  344 level-4 `.bto` have no level-16 `.bto` over them and 97 have no level-32 one (nearest examples (16,-16)..(16,-4)
  and the y=32 row). Skyrim SE Tamriel: 0 of 517 at levels 8 and 16.
- **Impact**: `object_moat_cells`, which `m-exteriors.sh fo4 boundary` hard-fails when nonzero, can read 0 over a
  real gap wherever such an ancestor was probed. By file coverage, the ancestors at the pinned (0,0) pose exist, so I
  do not claim today's pinned run is blind there.
- **Related**: #6637 / #6639 (the gate), #3502.
- **Suggested Fix**: mark a cell unauthored only when no quad at any ladder level covering it is available (or test
  the level-4 key against the archive names, as the `.btt` arm does).
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The `missing` list takes unavailable keys of every level. The FO4 `.bto` coverage counts come from the audit census and were not re-run.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
