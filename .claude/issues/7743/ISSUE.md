# 7743: FNV flags draw untextured white helper boxes over the flag cloth

Labels: bug, nif-parser, medium, game:fnv

## What happens

The New Vegas flag on the Strip (`clutter\flags\nv_ncr_flag_s.nif`, `thestripworldnew 0,-2`) draws a cluster of untextured white boxes around the flag cloth.

The model holds 11 rigid `NiTriShape`s, one under each bone node (`TTail1:0` … `RootBone01:0`, `Bip01 Root:0`). The two sampled have 24 vertices each. Every shape has AV flags `0x8000e` (the hidden bit is clear, same value as the two cloth shapes), no shader property and one entry in its property list; on `TTail3:0` that entry is a `NiMaterialProperty` with alpha 1.

## History

Not new: builds from before #7741 draw the same boxes on the flat spawn. Since #7741 the boxes ride the bones they hang under, and the model's `Idle` sequence lets the cloth hang limp, so the boxes now cover most of it.

## To settle

**Phase 0: verify** what keeps the original game from drawing these shapes. One candidate, unverified, is that a FO3 / FNV shape with no `BSShader*Property` is not rendered. A fix should rest on a documented source or on a census of such shapes across the corpus, not on the shapes' names.

Not measured: `nv_ncr_flag.nif`, the other flag models, and other games.

Related: #7536, #7741.
