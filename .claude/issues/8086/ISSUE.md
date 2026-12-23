# #8086: TD7-2026-12-23-03: The NVNM navmesh decoder spells its row strides as bare literals next to named flag offsets, and repeats them in the NAVM arms

Labels: low, esm-plugin, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 7 Magic numbers (ESM sub-record sizes)
- **Location**: `crates/plugin/src/esm/records/misc/world/navigation.rs:561-566,569,574,579,601-606,616` (NVNM body) and `:407-450` (NAVM arms)
- **Status**: NEW
- **Age**: 99963a70e, 2026-12-13 (#7797, the Fallout 4 body added the `(21, FALLOUT4_FLAGS_AT, 11)` tuple); the NAVM arms are older
- **Effort**: small
- **Description**: The file already names its layout facts: `NVNM_MAX_DIVISOR`, `NVNM_VERSION_FALLOUT4`, and `NVTR_FLAGS_AT = 12` / `FALLOUT4_FLAGS_AT = 17`, whose doc says they are offsets in "a 16-byte NVTR … and Fallout 4's 21-byte" row. The strides those offsets sit inside are bare: `(21, FALLOUT4_FLAGS_AT, 11)` and `(16, NVTR_FLAGS_AT, 10)` pair a named offset with an unnamed stride, `rows(cur.counted(12).ok()?, 12)` types the vertex stride twice, and the door rows use `rows(cur.counted(10).ok()?, 10)` with hand-indexed `u16::from_le_bytes([r[0], r[1]])` / `u32::from_le_bytes([r[2]..r[5]])` / `[r[6]..r[9]]`, while `decode_nvtr_row` in the same file already uses `le_u32_at`. The 12-byte vertex and 16-byte NVTR strides recur in the NAVM arms (`rows_exact(data, 12)` l.407, `rows_exact(data, 16)` l.424), which are the same rows from the older record.
- **Evidence**: `decode_nvtr_row(r, flags_at)` reads `le_u32_at(r, flags_at)` and `w(i)` as `r[i * 2]`, so the stride and `flags_at` have to move together.
- **Impact**: A stride edit without the matching flag offset or index list either panics on `r[9]` (a parse of untrusted plugin data) or reads the flag word from the wrong bytes. The census-backed layouts are well commented, so this is a drift risk only.
- **Suggested Fix**: Add `NVTR_BYTES = 16`, `FALLOUT4_NVTR_BYTES = 21`, `NVEX_BYTES = 10`, `FALLOUT4_NVEX_BYTES = 11`, `NAVM_VERTEX_BYTES = 12`, `NVDP_PACKED_BYTES = 10` beside `NVTR_FLAGS_AT`, derive the flag offsets' doc from them, and read the door row through `le_u16_at` / `le_u32_at`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
