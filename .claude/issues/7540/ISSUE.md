# #7540: FO4-2026-11-29-D3-01: Equip-time hiding removes nothing from FO4 BSSubIndexTriShape meshes (wrong per-segment entry read)

Labels: medium,nif,gameplay,legacy-compat,game:fo4,bug

From the Fallout 4 audit of 2026-11-29 (`docs/audits/AUDIT_FO4_2026-11-29.md`, not committed yet). Audited at 042bdf374.

- **Severity**: MEDIUM (arguably HIGH under the decision tree's "rendering correctness" line; the on-screen effect was not observed because the engine was not launched)
- **Dimension**: 3
- **Location**: `crates/nif/src/import/types/mesh.rs` `ImportedMesh::hide_skin_partitions` (fn at line 526; `shared_bit` closure and segment loop at about 545-585); fixture test `fo4_subindex_ranges_hide_body_but_preserve_nested_hand_segment` in the same file. Callers: `byroredux/src/npc_spawn/resumable/mod.rs` (`hide_skin_partitions`, armour and race-skin pieces), `resumable/prebaked.rs` (FaceGen and head parts, `facegen_hidden_mask`).
- **Status**: NEW. No open issue in the open-issue list. Closed #404 and #1206 (decode and carry the segmentation), #6129 (ledger wording) and #3409 (wired the FaceGen mask, Skyrim) do not cover it.
- **Description**: There are two layered defects.
  1. The code looks up a sub-segment's shared data at `per_segment_data[sub.parent_array_index]`. On real files that field is the index of the PARENT segment's entry (nif.xml names it "Parent Array Index"). That entry has `bone_id == 0xFFFFFFFF`, which the code rejects. The sub-segment's own entry is at `segment_starts[i] + 1 + j`. Top-level segments all carry `parent_array_index == 0xFFFFFFFF`, so their lookup also returns None. FO4 `BSSkin` skins have no `triangle_body_parts` either, so nothing is ever hidden.
  2. The value mapping behind it is also wrong. `user_index < 32` is used directly as the mask bit. Real slot values are 30-based: in vanilla FaceGen, hair sub-segments carry 30 and 31, eyes and mouth 32, and the neck-rear piece 33. These line up with the FO4 slots Hair Top, Hair Long, FaceGen Head and BODY (BODY = bit 3, `main_body_mask`). The current rule would reject 32 and 33, and would map 30 and 31 to bits 30 and 31.
- **Evidence**: A probe ran production `import_nif_scene` plus `hide_skin_partitions(0xFFFF_FFFF)` over all of `Fallout4 - Meshes.ba2` (34,995 NIFs, 0 failures; DLC archives not scanned). It removed **0 triangles from 0 meshes**, out of 15,271 skinned sub-index meshes (17,487,858 triangles).
  - In shapes with shared data, 38,331 of 38,331 top segments have parent == MAX.
  - For sub-segments, 27,993 of 27,993 have `parent_array_index == segment_starts[own parent]`, and every one of those entries has `bone_id == MAX`.
  - `psd[segment_starts[i]+1+j]` has a real bone_id in 27,777 of 27,993. The user_index histogram at that position is identical to the histogram of all `bone_id != MAX` entries.
  - Example, FaceGen `facegeom\fallout4.esm\001cfb5a.nif`, shape `HairMale01`: seg 1 has subs with parent=1, and `starts=[0,1]`. psd[1] = (user 1, bone MAX). psd[2] = (user 31, bone 0x86b72980). psd[3] = (user 30, same bone).
  - The unit test passes only because it builds a layout vanilla never ships (top segment parent `Some(0)`, sub parent `1`, with parent value used as the sub's own index). It also assumes `user_index: 3` means BODY and 4 means L Hand. The guard is therefore vacuous against real data.
- **Impact**: On FO4 NPCs, no partial hiding happens on the race skin, FaceGen head, head parts or armour pieces. The expected visible result is hair and head regions drawing through hats and helmets, and skin that is only partly covered not being trimmed (not confirmed on screen). Dropping a whole mesh through `armor_to_spawn.retain` is unaffected. FO76 shares the layout path but was not measured.
- **Related**: #3409, #3357, #7536 (separate: cell-placed skinned meshes).
- **Suggested Fix**: Read each sub-segment's own entry (`segment_starts[i] + 1 + j`), and map `user_index` 30..=61 to bit `user_index - 30`, as `dismember_body_part_to_biped_bit` already does. Do both together: fixing only the index would make `malebody.nif`'s ordinals 1..5 (limb sub-sections with bone hashes) hide unrelated limb slices. The meanings of 0..25 and of values of 100 and above are not established here and should stay unmapped until sourced. nif.xml only says "Biped Object", and the sampled body `.ssf` files hold bone delta lists with no slot meaning. Replace the fixture with the real layout and add a real-data pin.

**Checked before filing (042bdf374):** Re-read against nif.xml and the parser, and the census was run a second time: 0 triangles removed from 0 of 15,271 skinned sub-index meshes (17,487,858 triangles), base mesh archive only.

**Settle before changing the code.** That nothing is hidden is measured. Two parts of the suggested fix are inferences: that a sub-segment's own entry sits at `segment_starts[i] + 1 + j` (nif.xml does not state it; 27,777 of 27,993 such entries carry a real bone ID), and that slot bit = `user_index - 30` (nif.xml says only that the value is a "Biped Object", like the body part types in Skyrim and earlier; vanilla FaceGen values line up). The meanings of values 0-25 and of 100 and above are not established. The on-screen effect has not been observed.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
