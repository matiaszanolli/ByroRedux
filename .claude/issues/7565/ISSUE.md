# #7565 — EXT-D6-2026-11-30-02: A `.dtl` file name with level 0 or a negative level panics the engine

**Labels**: high,terrain-exterior,safety,bug,game:fo3,game:fnv

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: HIGH (rubric: untrusted-input reader that panics)
- **Dimension**: Distant LOD and trees
- **Location**: `byroredux/src/cell_loader/tree_lod_legacy.rs:274-285` (`parse_dtl_name`), `:332-334`
  (`wanted_dtl_quads`); `byroredux/src/cell_loader/lod_bands.rs:277-281` (`quad_min_chebyshev`)
- **Status**: NEW
- **Tier Violated**: n/a
- **Game Affected**: FO3 and FNV (shared `GameKind::Fallout3NV`), with mod or corrupt archives
- **Description**: `parse_dtl_name` accepts any `i32` level from an archive name table. `quad_min_chebyshev` calls
  `player.0.clamp(qx, qx + level - 1)`. `Ord::clamp` asserts `min <= max` in every build profile, so `level <= 0`
  panics. The sibling parsers restrict the level: `parse_legacy_lod_quad_name` to `4|8|16|32`
  (legacy_lod_index.rs), `parse_tree_quad_name` to 4.
- **Evidence**: `let level = parts.next()?.strip_prefix("level")?.parse::<i32>().ok()?;` with no range check, then
  `.filter(|&&(level, qx, qy, _)| quad_min_chebyshev(qx, qy, level, player) <= range)`.
  An archive with `meshes\landscape\lod\wasteland\trees\wasteland.level0.x0.y0.dtl` reaches it when
  `range (10) > radius_unload`. At the default radius the early return at `:329` hides it.
- **Impact**: process panic on the main thread during exterior streaming. A very large level also overflows
  `qx + level` (panic in dev; in release it wraps and can trip the same assert).
- **Related**: #6678 (the bounds work covered the payload parsers, not the name).
- **Suggested Fix**: accept only 4, 8, 16 and 32 in `parse_dtl_name`, and bound the coordinates; add the rejected
  names to `dtl_file_names_parse_with_negative_coordinates`. A unit test calling
  `wanted_dtl_quads(&[(0, 0, 0, String::new())], (0, 0), 10, 3, &HashSet::new())` settles it.
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. `parse_dtl_name` has no range check and `quad_min_chebyshev` calls `clamp(qx, qx + level - 1)`. Not run as a test.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
