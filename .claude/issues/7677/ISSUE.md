# #7677 FO76: six waving-flag meshes bind 153 bones, above MAX_BONES_PER_MESH = 144, and draw in bind pose

## Problem

Six vanilla Fallout 76 meshes bind **153 bones**, above `MAX_BONES_PER_MESH` = 144 (`crates/core/src/ecs/components/skinned_mesh.rs`). For a skin above the ceiling, `attach_nif_skin_binding` (`byroredux/src/scene/nif_loader.rs:1735`) logs a warning and attaches no `SkinnedMesh`, so these meshes draw in bind pose: the flags never wave.

Found by the bone-palette Phase 0 survey (#7673, `docs/engine/bone-palette-distribution.md`), over `SeventySix - Meshes.ba2` + `SeventySix - MeshesExtra.ba2`:

- `meshes\animobjects\animobjectflagwaving.nif`
- `meshes\animobjects\animobj_emote_wavingflag02.nif`
- `meshes\props\w05_mqs_203p_flagwaving\w05_mqs_203p_flagwaving.nif`
- `meshes\atx\setdressing\atx_flagwaving\atx_camp_flagwaving.nif`
- `meshes\atx\setdressing\atx_flagwaving\atx_camp_flagwaving_ncr.nif`
- `meshes\atx\setdressing\atx_flagwaving\atx_flag_pioneerscouts\atx_flag_pioneerscouts.nif`

The ceiling was sized by #1135 against a survey that recorded 133 as the FO76 maximum (the table beside `MAX_BONES_PER_MESH`). That survey did not see these meshes; the next-largest FO76 skins are 142 (a Halloween costume) and 138. No other installed game exceeds 141 (Fallout 4).

Repro:
```bash
cargo run --release -p byroredux-nif --example r6_bone_count_survey -- \
  ".../Fallout76/Data/SeventySix - Meshes.ba2" ".../Fallout76/Data/SeventySix - MeshesExtra.ba2"
```

## Options (needs a decision)

- **Raise the ceiling to 160** (next multiple of 16 above 153). Under today's fixed stride every skinned entity pays for it: `MAX_SKIN_SLOTS` falls from 1 364 to 1 227 at the same `MAX_TOTAL_BONES`, or the bone budget grows ~11 %. Under the bone-palette packing PRD's size classes (#7672, Phase 3 #7676) only meshes above 96 bones would pay, by adding 160 as the largest class. The PRD's BPP-NG-001 keeps the ceiling out of its own scope, so this would be a separate change sequenced with Phase 3.
- **Keep 144** and record the six flags as a known FO76 limitation, with the #1135 table corrected.

## Acceptance Criteria
- [ ] The six meshes above animate with their skin, or the limitation is recorded with a reason
- [ ] The survey table beside `MAX_BONES_PER_MESH` matches `docs/engine/bone-palette-distribution.md` (FO76 max 153)

