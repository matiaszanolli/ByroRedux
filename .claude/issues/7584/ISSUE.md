# #7584 — EXT-D6-2026-11-30-06: The billboard packer decodes every TREE billboard at full size before applying the atlas limit

**Labels**: low,terrain-exterior,safety,bug,game:oblivion

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW (hardening; each image is capped, the sum is not)
- **Dimension**: Distant LOD and trees
- **Location**: `byroredux/src/cell_loader/tree_lod_legacy.rs:191-213` (`gather_billboards`), `:150-159`
- **Status**: NEW
- **Tier Violated**: n/a
- **Game Affected**: Oblivion (mod content)
- **Description**: all decoded `Rgba8` images are held in one `Vec` and only then downsampled to 128x128 tiles.
  `Rgba8::decode_dds` caps one image at 8192x8192 (256 MiB, menuxml/src/tex.rs:99-107). Neither the TREE count nor the
  total is capped; the 1,024-species limit is checked after every decode. Records sharing one path decode it again.
- **Impact**: a load order with many large billboards can allocate gigabytes on the main thread. Vanilla sizes were
  not measured.
- **Suggested Fix**: resample each image into its tile (or cap its dimensions via `Rgba8::decoded_len`) as it is
  decoded, and stop at the atlas capacity.
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. `gather_billboards` collects every decoded image before `pack_billboards` resamples any.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
