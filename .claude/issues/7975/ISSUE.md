# #7975: TD2-2026-12-09-04: Two DXGI block-geometry tables in `crates/bsa`; each was fixed for header-controlled overflow separately

Labels: low, import-pipeline, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/bsa/src/archive/extract.rs:367-390` (`fourcc_block`, `dxgi_block`) and `:308-364` (`dds_floor`); `crates/bsa/src/ba2.rs:1347-1410` (`pitch_or_linear_size_for`)
- **Status**: NEW
- **Age**: `dds_floor` dd50745c1 (2026-12-08), overflow fix ec5747bd0 (2026-12-09, #7955); `pitch_or_linear_size_for` overflow fix is #4656
- **Effort**: small
- **Description**: The BA2 DX10 reader synthesises a DDS header from a DXGI format and needs bytes per block; the BSA floor read parses a DDS header and needs bytes per block. Each wrote its own table, and the tables cover different formats.
- **Evidence**:
  ```rust
  // ba2.rs:1355  (block size only, no typeless)
  71 | 72 => Some(8), 74 | 75 => Some(16), 77 | 78 => Some(16), 80 | 81 => Some(8),
  83 | 84 => Some(16), 95 | 96 => Some(16), 98 | 99 => Some(16), _ => None
  // ba2.rs:1396  (bpp) 28|29|87|88|91 => 4, 56 => 2, 61 => 1, 10|11 => 8, 31 => 4
  // extract.rs:379  (edge, bytes)
  70..=72 | 79..=81 => (4, 8), 73..=78 | 82..=84 | 94..=99 => (4, 16),
  27..=29 | 87 | 88 | 90..=93 => (1, 4)        // no 56, 61, 10, 11, 31
  ```
  Both needed the same fix, a file-controlled size that overflows: #4656 widened the multiply in `pitch_or_linear_size_for`; #7955 added `checked_mul` to `dds_floor`. The renderer's `map_dxgi_format` (`vulkan/dds.rs:1097`) is a third table, but it also yields a Vulkan format and lives in another crate, so it is left out.
- **Impact**: A new DXGI format (a Starfield or Fallout 4 mod texture) has to be added to two tables, and the floor read silently reads such a file whole when only the BA2 table knows it, or the reverse for a header synthesis. The next overflow bug has two places to hide.
- **Suggested Fix**: one `dxgi_block_geometry(format: u32) -> Option<(u32 edge, u32 bytes)>` in a new `crates/bsa/src/dds_format.rs` covering the union (typeless included, plus 56/61/10/11/31 as `(1, n)`), used by `dds_floor` and `pitch_or_linear_size_for`; keep `fourcc_block` beside it. Both existing overflow tests keep passing against the shared table.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
