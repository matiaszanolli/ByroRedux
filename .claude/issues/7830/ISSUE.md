# #7830 — FNV-2026-12-07-02: `LVLI` `LVLG` (chance-none global) is not decoded, so perk-gated loot is inverted

Labels: medium, esm-plugin, inventory, legacy-compat, game:fnv, game:skyrim, game:fo4, bug

**Source**: `docs/audits/AUDIT_FNV_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: 2 feeding 1 (container fill). **Mechanism owner**: `/audit-esm` (decode), `/audit-gameplay` (expansion).
- **Location**: `crates/plugin/src/esm/records/container.rs:240-245` (`LVLD` and `LVLF` arms, no `LVLG`); `crates/plugin/src/equip.rs:1321` (`list.chance_none >= 100` is the only gate).
- **History**: NEW. `AUDIT_FNV_2026-08-26.md` noted the 37 records and filed nothing, for want of a random model. The walker now honours a chance of 100 without one, and every global involved ships at 0 or 100.
- **Description**: 37 shipped lists name a global that replaces their `LVLD`. The Scrounger and Fortune Finder perks work only through these globals: stage 70 of the `Generic` quest runs `Set ScroungerOdds to 25`, stage 60 `Set FortuneFinderOdds to 90`. The globals ship at 100 (never).
- **Evidence** (probe through `expand_leveled_loot`):
  - Nine Scrounger lists (`Ammo10mmScrounger`, `Ammo556mmScrounger`, `Ammo44magnumScrounger` and six more) author `LVLD` 0. They yield ammo with no perk.
  - 1,800 of 6,906 placed containers (135 bases) receive that ammo at player level 1. Three are in `GSDocMitchellHouse`: `Footlocker01HouseholdNV` ref `001062C1` gets 62 rounds of 5.56 mm where the gated expansion gives 32.
  - The other 14 Scrounger lists and both Fortune Finder lists author `LVLD` 100, so they yield nothing even after the perk sets the global.
  - `Fallout3.esm` has the same shape: 12 lists with a global of 100 and an `LVLD` below 100.
- **Impact**: Ammunition is inflated across the game without the perk, and two perks have little or no effect when taken. Cell containers, NPC inventories, vendor stock and script `AddItem` share the walker.
- **Related**: The walker also treats any chance from 1 to 99 as 0. That is a stated choice in its doc comment and is not re-filed here, though it limits what a global of 25 or 90 can mean until a roll exists.
- **Suggested Fix**: Decode and remap `LVLG`, and give the walker a global lookup so the live value replaces `chance_none`. Pin `Ammo10mmScrounger` as empty at the shipped value on real data.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
