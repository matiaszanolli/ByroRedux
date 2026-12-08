# #7886 — OBL-D2-2026-12-07-05: `CONT` `DATA` is read as weight then flags, but is authored as flags then weight on every game

Labels: low, esm-plugin, legacy-compat, game:oblivion, game:fo3, game:fnv, bug

**Source**: `docs/audits/AUDIT_OBLIVION_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 2 (shared decoder, owner `/audit-esm`)
- **Location**: `crates/plugin/src/esm/records/container.rs:77` (`CONT_FLAG_RESPAWNS`), `:146-160`, and the tests at `:349-400`
- **History**: NEW. The fix for #376 (closed) added the flags byte at the wrong offset.
- **Description**: xEdit and UESP give `u8` flags (bit `0x02` = Respawns) followed by `f32` weight. The parser reads the float at offset 0 and the byte at offset 4, and names the respawn bit `0x01`. Its comment says Oblivion's `DATA` is 4 bytes; all 873 are 5. The unit tests build their bytes in the same wrong order, so they pass.
- **Evidence**: Raw `Oblivion.esm`: 436 records are `02 00 00 00 00` (respawns, weight 0). Parsed: 447 containers have a non-zero (denormal or garbage) weight where 12 author one, and `flags` is `{0, 64, 66, 68}`, which are the top bytes of 2.0, 50.0 / 100.0 and 1000.0. FNV, FO3, Skyrim and FO4 bytes have the same shape.
- **Impact**: Container weight is wrong for the script form facts that read it, and no future respawn system can trust the flag. Nothing reads the flag today.
- **Suggested Fix**: Read flags at 0 and weight at 1, set the constant to `0x02`, and rebuild the test bytes from a vanilla record.

Other Dim 2 checks, no finding: BSA v103 sweep, TES4 `BOOK` / `LIGH` / `KEYM` values against raw bytes, the legacy `PKDT` / `PTDT` pin, and the declined-INFO pin. The furniture-marker change `35d5f4d65` (refs 19, 20, 22 no longer seats) was sourced from FO3/FNV `IDLE` records but also applies to Oblivion; Oblivion's own `IDLE` records select chair clips for 11-14 only, so it takes nothing away.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
