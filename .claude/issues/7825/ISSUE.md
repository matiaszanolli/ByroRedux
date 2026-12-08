# #7825 — SF-2026-12-07-D4-01: Clothed Starfield humans lose their naked-hands mesh

Labels: high, gameplay, legacy-compat, game:starfield, bug

**Source**: `docs/audits/AUDIT_STARFIELD_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH (visible content missing on most clothed human NPCs)
- **Dimension**: 4 (NPC spawn / biped masks)
- **Location**: `byroredux/src/npc_spawn/equip.rs:287-296` (`own_slots` fallback), `:487-493` (retain)
- **History**: NEW. It started with 9405138e9 (#6778), which gave Starfield its first non-zero biped masks. 8b80f01e4 (per-addon skin slots, written for Fallout 4) kept the fallback that causes it.
- **Description**: Starfield's `HumanRace` skin ARMO `Skin_Naked` authors `BO64` = bit 3 (BODY) only. Its two addons are `AA_Naked_Body` (bit 3) and `AA_Naked_Hands` (bit 6). The hands addon's slots do not intersect the ARMO mask, so `own_slots` is 0 and the hands mesh takes the ARMO's mask, bit 3. Any outfit that occupies bit 3 then covers the hands mesh "entirely", and the retain drops it. Fallout 4's and Skyrim's skin ARMOs include the hand slots in their own mask, so they do not hit this.
- **Evidence**:
  ```rust
  let own_slots = addon_slots & biped_flags;           // 0x40 & 0x8 == 0
  ... authored_biped_mask: if own_slots != 0 { own_slots } else { biped_flags },   // 0x8
  ...
  None => armor.authored_biped_mask & !u64::from(armor.hidden_biped_mask) != 0,   // 0x8 & !0x8 == 0: dropped
  ```
  A probe over `Starfield.esm` through `parse_esm` and `resolve_armor_mesh_slots`:
  - `Hands_3rd_M.nif` / `Hands_3rd_F.nif`: addon `0x40`, resulting `authored_biped_mask` `0x8`.
  - Of 3,323 `HumanRace` NPC_ records with no worn-skin override, 1,932 wear a bit-3 piece. For **1,643** of those, nothing they wear claims a hand or glove slot (6 or 38) on the ARMO or any resolved addon. Examples: `Companion_SarahMorgan`, `Companion_SamCoe`, `Constellation_Noel`.
  - The sleeve NIFs of those outfits (`Outfit_Sarah_Sleeve_M`, `Outfit_Noel_Sleeves_M`, `Outfit_Miner_UtilitySuit_Sleeves_M_3rd`) name one cloth material each. `Hands_3rd_M.nif` carries `DefaultHandsM.mat`. So the sleeves do not supply the hands.
- **Limits of the evidence**: `build_npc_equip_state` is private to the binary, so the probe applied the quoted two-line rule itself. The count uses each record's own race, outfit and inventory at level 1, with no template resolution, so treat it as approximate. Nothing was rendered.
- **Impact**: floating sleeve cuffs with no hands on named companions and most civilians. The mesh stays in `restore_skin_paths`, so hands only return when the body piece is removed.
- **Related**: #6778, #3357, 8b80f01e4.
- **Suggested Fix**: give a skin addon its own slots whenever it declares any, and fold `displaced_mask` over the union of the skin ARMO mask and its addons' slots (so gloves on bit 6 still hide the hands). Add a Starfield fixture with a body-only ARMO mask and a hands addon, and re-run the Fallout 4 and Skyrim skin tests. Whether spacesuit gloves (bit 38) should hide the naked hands is a separate, unsourced question.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
