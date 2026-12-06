## What

NPC spawn reads `EyesRecord::icon_path` (the EYES `ICON` texture) and applies it as an eye texture override, but never reads `HairRecord::icon_path` (the HAIR `ICON` texture), although the record parser fills it.

- Eyes: `byroredux/src/npc_spawn/resumable/runtime.rs:350-354` (`eye_texture_override`).
- Hair: the same function (`runtime.rs:337-341`) takes only `hair.model_path` and `hair_color_rgb`; `icon_path` has no reader outside the parser test (`crates/plugin/src/esm/records/misc/character.rs`, `parse_hair_picks_model_icon_flags`).

## Why it may matter

The hair-shading census (docs/engine/hair-shading.md, PRD #7773) found placeholder diffuse textures referenced from hair NIFs (Oblivion `textures\grey.dds`, Skyrim hairlongm/hairlong01, FO4 hairlong06_d). If the record's `ICON` texture is meant to replace the mesh's texture the way the eyes one does, those NPCs spawn with the wrong hair texture.

## Not established (verify first)

What HAIR `ICON` means in Oblivion / FO3 / FNV is **not documented** in the local UESP/CS/GECK wiki dumps (the Hair page lists only Name and the four flags). It may be the texture of the mesh, or only a menu icon. Phase 0: verify against a source (xEdit definitions for HAIR, or measured: do the record textures differ from the NIF's own texture on spawned NPCs?) before changing behaviour.

## Completeness Checks
- [ ] SIBLING: other records parsed with `icon_path` but unread (RACE, HDPT, EYES in FO4 paths)
- [ ] TESTS: a spawn test pins whichever behaviour is verified
