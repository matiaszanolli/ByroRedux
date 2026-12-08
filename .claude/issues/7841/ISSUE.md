# #7841 — OBL-D2-2026-12-07-03: `INGR` value and weight are never decoded, so every ingredient is worthless and weightless

Labels: medium, esm-plugin, inventory, legacy-compat, game:oblivion, bug

**Source**: `docs/audits/AUDIT_OBLIVION_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: 2 (shared decoder; also reaches Skyrim, FO3 and FNV. Owner `/audit-esm`)
- **Location**: `crates/plugin/src/esm/records/items.rs:1606-1630` (`parse_ingr`)
- **Description**: `parse_ingr` reads the common named fields and `EFID` only. It reads neither `DATA` nor `ENIT`, and `CommonItemFields` leaves `value` / `weight` to the per-record parser.
- **Evidence**: Through `parse_esm`, `value` and `weight` are 0 on all 173 Oblivion, 94 Skyrim SE, 1 FNV and 1 FO3 ingredients. The raw `Oblivion.esm` records author a non-zero value on 168 (up to 300) in the 8-byte `ENIT` and a non-zero weight on 167 (up to 5.0) in the 4-byte `DATA`.
- **Impact**: The inventory shows 0 value and 0 weight, theft of an ingredient is priced at the 1-gold floor, and Skyrim merchants see worthless stock.
- **Suggested Fix**: Add per-game `DATA` / `ENIT` arms (Oblivion and Fallout: `DATA` weight, `ENIT` value; Skyrim: `DATA` value then weight) with a real-data pin.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
