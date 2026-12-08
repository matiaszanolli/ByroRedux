# #7873 — ESM-2026-12-07-D2-01: Starfield `OMOD DATA` is decoded with the Fallout 4 offsets, so every attach point is four bytes of a class name

Labels: low, esm-plugin, game:starfield, bug

**Source**: `docs/audits/AUDIT_ESM_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Sub-Record Byte Accounting
- **Record / Sub-record**: `OMOD` / `DATA`
- **Location**: `crates/plugin/src/esm/records/items.rs:1379-1388` (`parse_omod`), dispatched without a game gate at `records/dispatch_items.rs:22-26`
- **History**: NEW (the fields were added by ee21ba7d2, #7658)
- **Description**: on Fallout 4 the form type is a 4-byte signature at offset 10 and the attach point is at offset 16. Starfield puts a length-prefixed, zero-terminated string at offset 10 (`TESObjectWEAP_InstanceData` and similar), then two bytes, then the attach point (xEdit `wbDefinitionsSF1.pas:15429`). The decoder therefore stores the string length as `form_type` and string characters as `attach_point`, and passes the latter through `remap_fid` as a FormID.
- **Evidence**: all 2,682 `OMOD`s of `Starfield.esm` have an "attach point" that is no `KYWD` (`TESObject...` gives `0x6A624F53`, the bytes `SObj`). Reading at `14 + len + 2` gives 1,993 keywords and 689 nulls, so 100% consistent. `Fallout4.esm` with the current offsets: 2,334 keywords, 75 nulls. The remap probe shows 2,674 Starfield entries rewritten.
- **Impact**: none today. Crafting gates modifications to `GameKind::Fallout4` (`byroredux/src/crafting.rs:258-259`), and `omod_data_tail`'s length check rejects the Starfield body, so no slots or keywords are invented. `MNAM` and `LNAM` are unaffected. A later Starfield crafting phase would consume the wrong values.
- **Related**: crafting-support PRD (Starfield is a later phase)
- **Suggested Fix**: branch on the game in `parse_omod`: read the Starfield string (derive the item class from it) and take the attach point after it, or leave both fields empty for Starfield until a consumer exists. Pin with a Starfield-shaped fixture.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
