# M-LIGHT Phase 4b: A20 setup, V14 and V15 detail

Moved verbatim from the [Reference-Quality Lighting PRD](../prd/reference-lighting.md)
in its revision 74 (2026-12-07), so its tables hold conclusions and links. The text
below was written between revisions 58 and 69; the last section moved in revision 75.

## A20 setup

**Command and controls.** FNV `Motorcycle01Static` at the Goodsprings Saloon: `BYRO_HOUR=14`, `--esm FalloutNV.esm --wrld WastelandNV --grid -17,0 --radius 1 --camera-pos -67920,8480,-2800 --camera-forward 0,-0.12,-1 --bench-mode renderer-stepped --bench-camera static --bench-frames 40 --upscaler taa --window-size 1280x720`: the `final`, `roughness` and `metalness` captures and `--material-dump`, HEAD against the rev 57 control. Control regions, named at Phase 4b's entry (rev 66, owner's choice of the in-frame set plus a second pose): in the same frame, the saloon and porch walls (route `legacy_no_signal` with no varying mask, unchanged in the rev 69 spike), the character GSEasyPete (REFR 00104C80), whose skin is route `legacy_keyword` (unchanged by design) and whose clothing is the `armor` rows of the dump (masks 0.05 to 0.08 where present). The door in that frame (`offdoorsm01`), the porch posts (`pipetruss01`) and the mobile home on the left (`mobilehome02nv`) carry masks and are part of the declared change, not controls (rev 69; rev 66 named a door as a control and was wrong for this frame); and a second pose in the interior `CraftsmanHomesInterior01`, `--cell CraftsmanHomesInterior01 --camera-pos 1408,7424,-1472 --camera-forward 1,0.2,-1`, where the plaster ceiling `nvcraftsmanintceiling` (mask mean 0.634, 60 instances, route `legacy_no_signal`) is the strict test that a high mask does not make a dielectric look plastic or metal, against the wainscot wood and floor beside it (no varying mask, unchanged). The anchor is [captured](MLIGHT_a20_anchor_7f7d97e67_final.png) at `7f7d97e67` (a clean worktree build, so another session's uncommitted shader edits are not in it) with `final`, `metalness`, `roughness` and the material dump for both poses (`MLIGHT_a20_anchor_7f7d97e67_*` in `docs/audits`); its route totals equal rev 58's (1,595 / 444 / 18 of 2,057)

**Data.** FNV; an FO3 pose named at the entry

## V14

Closed in rev 61 (#7784, [census](MLIGHT_v14_mask_census_2026-12-06.tsv)): FNV 31,464 of 42,316 classified shapes are in `legacy_no_signal`, 23,012 of them (73 %) with a varying normal alpha, 965 flat below 255 (a constant mask, no change) and none flat at 255; FO3 22,440 of 29,030, 16,195 (72 %) varying, none flat at 255; 3,844 FNV and 3,768 FO3 shapes have a normal with no alpha channel and are untouched. Of the varying FNV masks 1,798 (8 %) have a mean of 0.65 or more (1,532 of them in the `other` path category: looked at by base texture in rev 65, 1,526 are `textures\gore\` dismemberment pieces (1,415 of them one texture, `meatcapgore01`) and the other six a detonator and terminal buttons; FO3's 794 are 787 gore, the rest a detonator, [listing](MLIGHT_v14_other_high_2026-12-06.tsv)) and 12,848 have a mean below 0.15. The `clothing` category is 1,136 shapes, 974 of them below 0.15; `weapons` 1,057 and `vehicles` 766. The `skin` and `hair` categories are empty on FO3 and FNV, since a keyword arm resolves them first. Oblivion: 17,814 of 17,869 shapes have no normal map, so the route has no mask there. Skyrim SE: 52,516 shapes, 27,792 varying and 5,736 flat at 255, which would read as mask 1 over the whole surface

## V15

Closed in rev 62 (#7785): yes as an ordinary texture, with three gaps. **Holds:** a slot is keyed by string (`path_map`), reference-counted and released by `drop_textures`; the cell unload sweep (`collect_victim_gpu_handles`) already drops every role of `MaterialTextureHandles`, `roughness` and `metalness` included, so derived handles placed in those roles go with the cell. A whole texture's bytes are in `texture_image_bytes` and in the budget's whole-texture sum, and are never evicted. **Shares:** only through the DDS queue. `register_rgba_keyed` gives every holder a slot of its own while its key is held (it serves textures that are written to), so RLT-IBL-015's one-handle-per-source cannot ride on it; `enqueue_dds_from_generation` under a derived key returns the held handle with the count raised (`claim_key_slot`), batches the upload with the cell's flush (`register_rgba` uploads synchronously, #881), and `parse_dds` already reads a DX10 `R8_UNORM` header, so the derived map can be built as an in-memory DDS. Queued with `UNSTABLE_SOURCE_GENERATION` it is never installed as a streaming floor (`upload.rs`), so no promotion looks for it in an archive. **Gaps:** (1) *Corrected in rev 63:* the engine does have a CPU alpha decoder, `menuxml::tex::Rgba8::decode_dds` (DXT1, DXT3, DXT5, BC4, BC5, 8-bit and 32-bit uncompressed, mip 0), which `byroredux` already depends on; the renderer's `format_has_alpha` is only a header test. The census example's own decoder can be retired in its favour. (2) Under streaming the resolve path hands the registry the normal map's floor (`extract_for_resolve(path, floors)`), but only a multi-chunk BA2 DX10 record is read as a tail: a BSA, which Fallout 3 and Fallout: New Vegas use, reads whole (`extract_texture_floor_or_warn`), so the derivation sees mip 0 there. A later promotion does not refresh a derived map, which is moot for a whole file. (3) **RLT-IBL-015's byte cap is not met by two maps at the source's edge.** `applyMaterialPbrMaps` replaces the scalar with the map's red channel, so roughness and metalness need a map each. Two `R8_UNORM` maps with mips cost 2 bytes per texel against BC3's 1: 2.0× the source at any edge (174,763 B against 87,381 B at the 256 px floor); the existing `register_rgba_linear` path is RGBA8 with one mip, 8 bytes per texel, 6× the source. Half the edge is 0.5× (43,691 B at the 256 px floor); BC4 maps would equal the source but the engine has no BC4 encoder; one map plus a scale in the shader would equal it too but is a shader change (Phase 4b is declared "no shader changes"). The owner chose BC4 on 2026-12-06 (Q12)

Correction (revision 74): the statement that a queued derived map is never installed as
a streaming floor was not true of the batched upload until `716cb30cf` (2026-12-06).

## RLT-IBL-012 before Phase 4b

Moved verbatim from RLT-IBL-012 in the PRD's revision 75 (2026-12-09); written in
revision 58.

At HEAD on 2026-12-06 such a material is translated to the scalar pair roughness 0.85,
metalness 0 (`PbrMaterial::NO_SIGNAL_NEUTRAL`) and the mask changes neither value. FNV's
`Motorcycle01Static` outside the Goodsprings Saloon (cell −17, 0, three placements; its NIF
authors no environment map, glossiness 10 and a white specular colour) reads roughness 0.85
and metalness 0 in the `roughness` and `metalness` debug views, although the alpha of its
`motorcycle01_n.dds` averages 24 / 255 and is bright on the worn edges and bare-metal chips.
The `Motorcycle01Hulk*` wrecks share that normal map. In a 3 × 3-cell FNV ring around the
saloon 1,595 of 2,057 material instances (78 %, the dump's `instances` column) are in this
route at that pair ([dump](MLIGHT_legacy_mask_2026-12-06.tsv)); how many of them carry a mask
is V14, closed in rev 61: 73 % of the FNV route's shapes do.
