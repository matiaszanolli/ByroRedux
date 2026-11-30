# #7568 — EXT-D6-2026-11-30-03: DCworld09's level-4 and level-8 `.dtl` files are both drawn, doubling 158 trees

**Labels**: medium,terrain-exterior,bug,game:fo3

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: MEDIUM
- **Dimension**: Distant LOD and trees
- **Location**: `byroredux/src/cell_loader/tree_lod_legacy.rs:322-341` (`wanted_dtl_quads`), `:244-261`
  (`dtl_placement_groups`)
- **Status**: NEW (AUDIT_FO3_2026-10-03 noted the L4/L8 overlap for DCworld09's object blocks, not its trees)
- **Tier Violated**: n/a
- **Game Affected**: FO3
- **Description**: the `.dtl` ring wants every file in range that is not wholly resident. It has no level partition,
  leftover prune or REFR de-duplication, unlike the object and terrain rings (`select_authored_lod_quads_refining`).
- **Evidence** (census of the shipped FO3 archives): 108 unique `.dtl` quads; only `dcworld09` mixes levels (4 at
  level 4, 4 at level 8) and has 6 overlapping footprint pairs; every other worldspace has 0. All 163 level-4 records
  name a REFR that also appears in a level-8 file; 158 of those are within 1 unit of the same position (the other 5
  differ). 183 of the 184 resolved DCworld09 REFRs sit on `Landscape\Trees\TreeDead02/03/04.NIF` STATs, so they
  draw. DCworld09's PNAM is 0xFFC4 (LOD-inherit bit 0x02 clear), so it uses its own files.
- **Trigger conditions**: DCworld09 with `radius_unload < 10` (about `--radius` 8 or less). Nothing at the default.
- **Impact**: 158 coincident `_lod_flat.nif` instances (z-fighting, double alpha coverage, double pool use).
  `find_overlaps(&tree_keys)` would report them, but no gate profile visits DCworld09. Not visually confirmed.
- **Related**: #5387 (same leftover-generation class on `blocks\`), #7431, #6638.
- **Suggested Fix**: partition the `.dtl` file set by footprint at the EXAL step (for this data, drop a finer file
  that a coarser one covers), or de-duplicate by REFR FormID across the wanted units. Which level the original
  loads is not established, so record the choice.
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. No level partition or de-duplication in the `.dtl` path. A second, separate read of the shipped FO3 archives reproduced the counts: 108 files, only `dcworld09` overlapping (6 pairs), 163 of 163 level-4 REFRs also in level 8, 158 within 1 unit. Not seen on screen.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
