# #7836 — FO4-2026-12-07-D4-01: FO4's per-entry leveled-list "Chance None" is not decoded

Labels: medium, esm-plugin, inventory, legacy-compat, game:fo4, bug

**Source**: `docs/audits/AUDIT_FO4_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: ESM records / cell expansion
- **Location**: `crates/plugin/src/esm/records/container.rs:287-303` (`LVLO` arm of `parse_leveled_list_for_game`); `crates/plugin/src/equip.rs:1328-1351` (`walk_leveled_items`)
- **History**: NEW (no open or closed issue found). This is a stated interim, not a regression: `expand_leveled_loot` says partial chance-none is not rolled yet, and `docs/engine/playable-vertical-slice.md` lists per-entry chance-none as unsupported in its Fallout 76 paragraph. Neither says how far it reaches on FO4, and no issue tracks it.
- **Description**: In FO4 each `LVLO` entry carries its own Chance None byte at offset 10 (xEdit `wbLeveledListEntry`, `IsFO4Plus`). `LeveledEntry` has no field for it, so no consumer can apply it. In a "Use All" list every entry is therefore granted.
- **Evidence**: `Fallout4.esm`, records at form version 69 or higher: 331 `LVLI` entries in 91 lists have a non-zero byte (maximum 99), 316 of them in Use All lists. The DLC masters add 44. 203 of the 471 `CONT` bases in `Fallout4.esm` reach a non-zero entry.

  `Container_Loot_Trunk` (Use All, 9 entries) run through the real `expand_leveled_loot` at level 10 returns all 9 stacks, including fusion cores and missiles from entries authored with 75% and 99% chance none. From the authored chances the expected result is about 2.4 stacks.
- **Impact**: Containers, actor carry lists and anything else expanded through this walk hold far more loot than authored, with the rare tiers always present.
- **Related**: FNV-2026-12-07-02 (`LVLG`), #4696.
- **Suggested Fix**: Decode the byte for FO4 and Starfield, and roll it when list chance-none is rolled. **Gate it on record form version 69 or higher**: xEdit zeroes it below that (`wbLLEAfterLoad`), and the older vanilla records hold values such as 155 and 182 there, which would empty those lists.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- FNV-2026-12-07-02: #7830
