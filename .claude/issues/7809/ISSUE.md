# #7809 — FNV-2026-12-07-01: An actor's death item (`INAM`) is parsed and never given to the corpse

Labels: high, gameplay, inventory, legacy-compat, game:fnv, game:skyrim, game:fo4, game:oblivion, bug

**Source**: `docs/audits/AUDIT_FNV_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: 2 (ESM slice) feeding 5 (loot). **Mechanism owner**: `/audit-gameplay`.
- **Location**: `crates/plugin/src/esm/records/actor/npc.rs:906-909` (parse into `death_item_form_id`); `byroredux/src/combat.rs:886-888` (the death path adds only the killer's perk lists).
- **History**: NEW (no open or closed issue found for "death item").
- **Description**: `NpcRecord::death_item_form_id` has no reader outside the parser and the list-merge field table. `rg death_item` over `byroredux/src`, `crates/scripting` and `crates/core` returns only a test literal. Nothing adds the item at spawn, at death, or for a corpse that loads already dead.
- **Evidence** (probe through `parse_esm`, `resolve_inherited_traits` and `expand_leveled_loot` on `FalloutNV.esm`):
  - 977 of 1,578 `CREA` and 658 of 3,816 `NPC_` records author `INAM`.
  - Of the directly placed references, 2,712 of 2,999 creatures and 479 of 3,386 NPCs have one.
  - Examples: `CrBrahmin` gives `BrahminMeat`; `LvlRadscorpion` gives two `RadscorpionPoisonGland`.
  - Five items have no other source in the master (no container, actor inventory, placement, recipe output or script `AddItem`): `BarkScorpionPoisonGland`, `CazadorPoisonGland`, `ShakesVendorKey`, `DoctorBarrowsVendorKey`, `VMS11AndersonNote`.
- **Impact**: Creature corpses yield none of their meat, glands or hides. The two glands are unobtainable, so five of 105 `RCPE` recipes cannot be crafted from play, and two vendor keys and one quest-named note do not exist in the world. `docs/feature-matrix.md` records corpse loot as closed. The field is shared, so the other titles are affected too; only FNV was measured.
- **Related**: `add_death_leveled_lists` (PERK-HOOK-006) is the existing death-time inventory write.
- **Suggested Fix**: Expand `INAM` once into the victim's inventory on the shared death reconciliation, including actors that spawn dead, with a saved once-only guard. Confirm which template flag supplies it for templated shells before choosing the record to read.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
