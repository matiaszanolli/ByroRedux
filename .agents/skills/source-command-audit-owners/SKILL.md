---
name: "source-command-audit-owners"
description: "Migrated source command `_audit-owners`"
---

# source-command-audit-owners

Use this skill when the user asks to run the migrated source command `_audit-owners`.

## Command Template

# Audit Ownership Map — ByroRedux

Single source of truth for **path → owning audit → risk floor**. Read by `/audit-incremental` (routing), `/audit-suite` (coverage) and `_audit-validate.sh` (flags any crate, tool or sizeable `byroredux/src` module with no owner, and any row whose path no longer exists). Not a slash command.

Rules: rows are **path prefixes**; the FIRST matching row routes a changed file, and every owner listed on it applies. Specific rows precede general ones — keep that order. `Dim N` narrows an owner to one dimension. **Risk** is the floor severity for an un-disproven finding there. Per-game audits (`<game>`) own only *their title's data through the shared mechanism*. Adding a crate or a >300-LOC module means adding a row here (the validator will say so).

| Path prefix | Owner audit(s) | Risk |
|---|---|---|
| `crates/renderer/src/vulkan/groundcover` | exterior, renderer | HIGH |
| `crates/renderer/shaders/groundcover_` | exterior, renderer | HIGH |
| `crates/renderer/shaders/include/groundcover_` | exterior, renderer | HIGH |
| `crates/renderer/src/vulkan/sky_` | exterior, renderer | HIGH |
| `crates/renderer/shaders/include/sky.glsl` | exterior, renderer | HIGH |
| `crates/renderer/shaders/cloud_shadow.comp` | exterior, renderer, performance | HIGH |
| `crates/renderer/shaders/include/cloud_shadow.glsl` | exterior, renderer, performance | HIGH |
| `crates/renderer/shaders/sky_cube.comp` | exterior, renderer, performance | HIGH |
| `crates/renderer/shaders/include/sky_` | exterior, renderer, performance | HIGH |
| `crates/renderer/shaders/include/terrain_sample.glsl` | exterior, renderer, performance | HIGH |
| `crates/renderer/shaders/include/terrain_tile.glsl` | exterior Dim 2, renderer, performance | HIGH |
| `crates/renderer/shaders/terrain_patch.comp` | exterior Dim 2, renderer, performance | HIGH |
| `crates/renderer/src/vulkan/terrain_patch.rs` | exterior Dim 2, renderer, safety, concurrency, performance | HIGH |
| `crates/renderer/src/vulkan/acceleration/blas_terrain_patch.rs` | exterior Dim 2, renderer, safety, concurrency, performance | HIGH |
| `crates/renderer/src/vulkan/cloud_noise` | exterior, renderer, safety, concurrency, performance | HIGH |
| `crates/renderer/shaders/include/interior_sky.glsl` | renderer, exterior | HIGH |
| `crates/renderer/shaders/include/clouds.glsl` | exterior, renderer | HIGH |
| `crates/renderer/{src/radiance_cache.rs,shaders/radiance_cache_,shaders/include/radiance_cache.glsl}` | renderer Dim 2, safety, concurrency, performance | HIGH |
| `crates/renderer/src/vulkan/water` | renderer Dim 8, exterior | HIGH |
| `crates/renderer/shaders/include/path_walk.glsl` | renderer Dim 2, safety, concurrency, performance | HIGH |
| `crates/renderer/shaders/water.` | renderer Dim 8, exterior | HIGH |
| `crates/renderer/src/vulkan/acceleration/` | renderer, safety, concurrency | HIGH |
| `crates/renderer/src/vulkan/scene_buffer/terrain_height_blend_tests.rs` | exterior Dim 2, renderer | HIGH |
| `crates/renderer/src/vulkan/scene_buffer/ray_budget.rs` | renderer Dim 2, performance | HIGH |
| `crates/renderer/src/vulkan/scene_buffer/` | renderer, nifal | HIGH |
| `crates/renderer/src/vulkan/material` | renderer, nifal | HIGH |
| `crates/renderer/src/vulkan/descriptors.rs` | renderer, safety, concurrency, performance, tech-debt Dim 2 | HIGH |
| `crates/renderer/src/vulkan/frame_upscaler.rs` | renderer Dim 11, safety Dim 1 | HIGH |
| `crates/renderer/src/vulkan/upscaling.rs` | renderer Dim 11, safety Dim 1 | HIGH |
| `crates/renderer/src/vulkan/presentation.rs` | renderer Dim 11, ui Dim 5 | HIGH |
| `crates/renderer/src/vulkan/exposure` | renderer Dim 11 | HIGH |
| `crates/renderer/src/vulkan/egui_pass.rs` | renderer, concurrency | MEDIUM |
| `crates/renderer/src/vulkan/dds.rs` | renderer, parsers, safety, performance; per-game | HIGH |
| `crates/renderer/src/vulkan/` | renderer, safety, concurrency, performance | HIGH |
| `crates/renderer/src/texture_registry/dynamic_rgba.rs` | renderer, ui Dim 5, concurrency Dim 1 | HIGH |
| `crates/renderer/src/texture_registry` | renderer, performance, parsers Dim 6 | MEDIUM |
| `crates/renderer/src/source_scan.rs` | renderer, tech-debt | LOW |
| `crates/renderer/src/mesh/pool_limits.rs` | renderer, performance, exterior, speedtree | HIGH |
| `crates/renderer/src/{mesh/geometry_ssbo,vertex}.rs` | renderer, performance, safety | HIGH |
| `crates/renderer/` | renderer, performance | HIGH |
| `crates/fsr3-sys/` | renderer Dim 11, safety Dim 1 | HIGH |
| `crates/core/src/character/{spell_cast,bow,block,fall,armor_rating}.rs` | character, gameplay; oblivion, skyrim | HIGH |
| `crates/core/src/character/` | character | HIGH |
| `crates/core/src/combat.rs` | character | MEDIUM |
| `crates/core/src/stealth.rs` | character | MEDIUM |
| `crates/core/src/stealth/` | character, ecs | MEDIUM |
| `crates/core/src/stable_form_id` | ecs, concurrency, save, scripting | HIGH |
| `crates/core/src/ui_labels.rs` | ui, ecs | MEDIUM |
| `crates/core/src/ecs/resources/menu_registry` | ui, ecs, concurrency, scripting Dim 5 | HIGH |
| `crates/core/src/ecs/resources/{telemetry,capture}.rs` | ecs, concurrency, performance, tooling | HIGH |
| `crates/core/src/animation/` | ecs Dim 9, nif, nifal | MEDIUM |
| `crates/core/src/ecs/components/groundcover` | exterior | MEDIUM |
| `crates/core/src/ecs/components/water` | exterior, physics | MEDIUM |
| `crates/core/src/ecs/components/restoration.rs` | gameplay | MEDIUM |
| `crates/core/src/ecs/components/inventory.rs` | gameplay | MEDIUM |
| `crates/core/src/ecs/components/lock.rs` | gameplay | MEDIUM |
| `crates/core/src/ecs/components/{sandbox,furniture,wander,travel,follow,escort,guard,patrol,eat_sleep,ambush,find_package,flee_package,use_weapon_package,creature_attack}.rs` | ai, gameplay | MEDIUM |
| `crates/core/src/ecs/components/{actor_values,faction_ranks}.rs` | character, ecs, save, concurrency | HIGH |
| `crates/core/src/lighting.rs` | renderer, nifal | MEDIUM |
| `crates/core/src/atomic_file.rs` | save, tooling, parsers, audio, concurrency Dim 7 (temp-file lifetime) | MEDIUM |
| `crates/core/src/paths.rs` | tooling, ecs, parsers, nif | MEDIUM |
| `crates/core/src/bytes.rs` | parsers, ecs | HIGH |
| `crates/core/src/source_scan.rs` | tech-debt, tooling | LOW |
| `crates/core/src/ini.rs` | parsers, ecs, concurrency, esm, tooling Dim 4, scripting | HIGH |
| `crates/core/src/form_id.rs` | mods Dim 1, ecs, save Dim 2, esm, concurrency | HIGH |
| `crates/core/tests/stale_line_references.rs` | tech-debt, ecs | LOW |
| `crates/core/src/ecs/components/hair.rs` | nifal, renderer, ecs, concurrency | MEDIUM |
| `crates/core/` | ecs, concurrency | HIGH |
| `crates/nif/src/import/attach_light.rs` | nif, nifal; per-game | HIGH |
| `crates/nif/src/import/material/` | nifal, nif | HIGH |
| `crates/nif/src/import/collision/` | physics, nif | HIGH |
| `crates/nif/src/import/units.rs` | nifal, nif | HIGH |
| `crates/nif/src/anim/camera_path.rs` | gameplay, nif Dim 6, nifal Dim 7; fnv, fo3 | HIGH |
| `crates/nif/src/anim/` | nif Dim 6, nifal Dim 7; per-game | HIGH |
| `crates/nif/src/import/walk/` | nif Dim 4, nifal; per-game | HIGH |
| `crates/nif/src/blocks/collision/np_ragdoll.rs` | nif Dim 5, physics, nifal Dim 6; fo4 | HIGH |
| `crates/nif/tests/np_ragdoll_corpus.rs` | nif Dim 5, physics; fo4 | LOW |
| `crates/nif/` | nif; per-game | HIGH |
| `crates/plugin/src/esm/records/{weather,weather_settings,weather_settings_instance}.rs` | esm, exterior; per-game | HIGH |
| `crates/plugin/src/esm/cell/wrld.rs` | esm, exterior; per-game | HIGH |
| `crates/plugin/src/esm/records/misc/{location,relationship}.rs` | esm, scripting, performance Dim 7; per-game | HIGH |
| `crates/plugin/src/esm/records/misc/challenge.rs` | esm, scripting, performance Dim 7; fnv | MEDIUM |
| `crates/plugin/src/esm/records/misc/{music,media_set,media_location}.rs` | esm, audio Dim 3, performance Dim 7; per-game | MEDIUM |
| `crates/plugin/src/esm/cell/index.rs` | esm, exterior, performance Dim 7; per-game | HIGH |
| `crates/plugin/src/esm/cell/spaces.rs` | esm, ai Dim 3, performance Dim 7; per-game | MEDIUM |
| `crates/plugin/src/esm/records/lmsw.rs` | esm, nifal, performance Dim 7; starfield, fo4 | MEDIUM |
| `crates/plugin/src/esm/records/{oblivion_actor_values,oblivion_population}.rs` | esm, character Dim 4, performance Dim 7; oblivion | HIGH |
| `crates/plugin/src/esm/records/actor/npc.rs` | esm, character Dim 4, performance Dim 7; per-game | HIGH |
| `crates/plugin/src/esm/cell/support.rs` | esm, physics, performance Dim 7; per-game | HIGH |
| `crates/plugin/tests/lod_family_census.rs` | esm, exterior; oblivion, fo3, fnv | MEDIUM |
| `crates/plugin/tests/ai_package_census.rs` | esm, ai Dim 1, performance Dim 7; per-game | HIGH |
| `crates/plugin/src/esm/records/god_rays.rs` | esm, exterior, renderer, performance Dim 7; skyrim, fo4 | MEDIUM |
| `crates/plugin/src/esm/records/calendar.rs` | esm, ai Dim 1, scripting, performance Dim 7; per-game | MEDIUM |
| `crates/plugin/src/{activation,archive_pairing}` | mods Dim 1, tooling Dim 4, performance Dim 7; per-game | HIGH |
| `crates/plugin/src/esm/{raw_record.rs,records/provenance.rs,records/list_merge}` | esm, performance Dim 7; per-game | HIGH |
| `crates/plugin/src/esm/records/misc/world/keyword.rs` | esm, gameplay, performance Dim 7; per-game | HIGH |
| `crates/plugin/src/esm/records/misc/pack.rs` | esm, ai Dim 1, performance Dim 7; per-game | HIGH |
| `crates/plugin/src/load_order_import` | mods Dim 1, tooling Dim 4, performance Dim 7; per-game | HIGH |
| `crates/plugin/src/mod_catalog` | mods Dim 2, performance Dim 7; per-game | HIGH |
| `crates/plugin/src/esm/records/vats_camera.rs` | esm, gameplay, character, performance Dim 7; per-game | HIGH |
| `crates/plugin/src/esm/records/misc/recipe.rs` | esm, gameplay, performance Dim 7; per-game | HIGH |
| `crates/plugin/src/esm/records/{items,misc/equipment}.rs` | esm, gameplay, performance Dim 7; per-game | HIGH |
| `crates/plugin/` | esm, performance Dim 7; per-game | HIGH |
| `crates/bsa/src/lod_family.rs` | parsers, exterior; oblivion, fo3, fnv | MEDIUM |
| `crates/bsa/src/read_at.rs` | parsers, concurrency Dim 7 | MEDIUM |
| `crates/bsa/` | parsers; per-game | HIGH |
| `crates/bgsm/` | parsers, nifal; fo4 | MEDIUM |
| `crates/sfmaterial/` | parsers, nifal, performance Dim 3; starfield | MEDIUM |
| `crates/hkx/src/container.rs` | parsers, nif; scripting Dim 5 | MEDIUM |
| `crates/hkx/` | parsers; scripting Dim 5 | MEDIUM |
| `crates/facegen/src/lip.rs` | parsers, gameplay Dim 2, audio; fnv, fo3, skyrim | MEDIUM |
| `crates/facegen/` | parsers; skyrim | MEDIUM |
| `crates/game-detect/` | parsers, tooling | MEDIUM |
| `crates/menuxml/src/tex.rs` | parsers, ui, exterior Dim 2 | MEDIUM |
| `crates/menuxml/` | ui, parsers | MEDIUM |
| `crates/spt/` | speedtree | MEDIUM |
| `crates/terrain-height/` | exterior Dim 2, performance | MEDIUM |
| `crates/physics/src/world/shape_cache.rs` | physics, safety, performance | HIGH |
| `crates/physics/` | physics, safety | HIGH |
| `crates/scripting/src/fragment/{vm,budget.rs,reference.rs}` | scripting, concurrency, performance Dim 1, tech-debt Dim 1 | HIGH |
| `crates/scripting/src/magic.rs` | scripting, gameplay, character | MEDIUM |
| `crates/scripting/src/player_cast.rs` | scripting, gameplay, character, save Dims 1-2; oblivion | MEDIUM |
| `crates/scripting/src/load_order.rs` | scripting, save | MEDIUM |
| `crates/scripting/src/guards.rs` | scripting, gameplay, ai Dim 4, save Dims 1-2 | MEDIUM |
| `crates/scripting/src/{crime_faction,crime_gold,crime_knowledge,guards,jail,ownership}.rs` | scripting, gameplay, save Dims 1-2 | MEDIUM |
| `crates/scripting/src/bleedout.rs` | scripting, gameplay, character | MEDIUM |
| `crates/scripting/src/destruction.rs` | scripting, gameplay, save Dims 1-2, performance Dim 1 | MEDIUM |
| `crates/scripting/src/{speechcraft,destruction}.rs` | scripting, gameplay, save Dims 1-2 | MEDIUM |
| `crates/scripting/src/{bribe,detection_events,followers,map_markers,encounter_level}.rs` | scripting, gameplay | MEDIUM |
| `crates/scripting/src/oblivion_skill_use.rs` | scripting, character, save Dims 1-2; oblivion | MEDIUM |
| `crates/scripting/src/actor_value_save.rs` | scripting, save, character | MEDIUM |
| `crates/scripting/src/loc_ref_types.rs` | scripting, save Dims 1-2 | MEDIUM |
| `crates/scripting/src/{challenges,magic_effects}.rs` | scripting, save Dims 1-2 | MEDIUM |
| `crates/scripting/src/{obscript_state,obscript_ledger}.rs` | scripting, save Dims 1-2; fnv, fo3, oblivion | MEDIUM |
| `crates/scripting/src/obscript_schematics` | scripting, gameplay; fo3, fnv, oblivion | MEDIUM |
| `crates/scripting/src/obscript` | scripting; fnv, fo3, oblivion | MEDIUM |
| `crates/scripting/src/skills.rs` | scripting, character, save Dims 1-2 | MEDIUM |
| `crates/scripting/src/perk_entry_points/` | scripting, character, gameplay | MEDIUM |
| `crates/scripting/src/{perk_entry_points,relationships}.rs` | scripting, character | MEDIUM |
| `crates/scripting/src/faction_changes.rs` | scripting, character, save | MEDIUM |
| `crates/scripting/src/trap_hit_requests.rs` | scripting, gameplay | MEDIUM |
| `crates/scripting/src/{projectile_requests,havok_impulse}.rs` | scripting, gameplay, physics | MEDIUM |
| `crates/scripting/src/sound_requests.rs` | scripting, audio | MEDIUM |
| `crates/scripting/src/music_requests.rs` | scripting, audio | MEDIUM |
| `crates/scripting/src/weather_state.rs` | scripting, exterior | MEDIUM |
| `crates/scripting/src/{menus,messages}.rs` | scripting, ui, gameplay | MEDIUM |
| `crates/scripting/src/{animation_graph,animation_modifiers,anim_subgraph}.rs` | scripting, gameplay, ecs Dim 9 | MEDIUM |
| `crates/scripting/src/created_references.rs` | scripting, gameplay, ai Dim 3, save | MEDIUM |
| `crates/scripting/src/hands.rs` | scripting, gameplay Dim 1+4, save Dims 1-2; skyrim | MEDIUM |
| `crates/scripting/src/{json_util,jcontainers}.rs` | scripting, save Dims 1-2, safety | HIGH |
| `crates/scripting/src/mcm` | scripting, ui, performance Dim 1 | MEDIUM |
| `crates/scripting/src/player_control.rs` | scripting, ai Dim 4 | MEDIUM |
| `crates/scripting/src/vats_context.rs` | scripting Dim 3, gameplay, character | MEDIUM |
| `crates/scripting/src/modded_item.rs` | scripting, gameplay; fo4 | MEDIUM |
| `crates/scripting/src/research.rs` | scripting, gameplay Dim 1, save Dims 1-2; starfield | MEDIUM |
| `crates/scripting/` | scripting | MEDIUM |
| `crates/pex/` | papyrus | MEDIUM |
| `crates/papyrus/` | papyrus | MEDIUM |
| `crates/save/` | save | MEDIUM |
| `crates/xwma/` | parsers, audio, safety, concurrency Dim 7; skyrim, fo4 | HIGH |
| `crates/audio/src/stream_decoder.rs` | audio, parsers | MEDIUM |
| `crates/audio/src/fuz.rs` | audio, parsers; skyrim | MEDIUM |
| `crates/audio/src/cache.rs` | audio, parsers | MEDIUM |
| `crates/audio/` | audio | MEDIUM |
| `crates/bink2/` | parsers, safety, performance, concurrency Dim 7 (`thread::scope` workers) | HIGH |
| `crates/binkaudio/` | parsers, audio, safety | HIGH |
| `crates/video/` | parsers, ui, audio, concurrency, performance Dim 7 | MEDIUM |
| `crates/ui/` | ui, safety | MEDIUM |
| `crates/mod-runtime/` | mods Dim 5, safety Dim 8 | MEDIUM |
| `crates/sdk/` | tooling, mods Dim 5 | MEDIUM |
| `crates/debug-server/` | tooling, concurrency Dim 7 | MEDIUM |
| `crates/debug-protocol/` | tooling | MEDIUM |
| `crates/debug-ui/src/panels/` | tooling, performance | LOW |
| `crates/debug-ui/` | tooling | LOW |
| `crates/native-ui/` | ui, tooling, performance | MEDIUM |
| `crates/boot-request/` | tooling, mods Dim 1 | MEDIUM |
| `crates/settings-io/` | tooling | MEDIUM |
| `crates/cxx-bridge/` | tech-debt (placeholder) | LOW |
| `crates/platform/` | tech-debt (placeholder) | LOW |
| `tools/` | tooling | LOW |
| `third_party/ruffle/` | ui, safety Dim 1, tech-debt (vendored Ruffle patch) | LOW |
| `third_party/ffmpeg/` | parsers, audio, safety Dim 1, tech-debt (vendored FFmpeg `wmav2` patch + licence file inventory) | HIGH |
| `third_party/` | renderer Dim 11, safety Dim 1 | LOW |
| `byroredux/src/env_translate` | exterior, nifal (mirror); per-game | HIGH |
| `byroredux/src/groundcover_translate` | exterior | MEDIUM |
| `byroredux/src/fog.rs` | exterior, renderer, nifal Dim 9 | MEDIUM |
| `byroredux/src/terrain_height.rs` | exterior Dim 2, performance Dim 7, concurrency Dim 7 | MEDIUM |
| `byroredux/src/terrain_patches.rs` | exterior Dim 2, ecs, performance Dim 7 | MEDIUM |
| `byroredux/src/cell_loader/terrain` | exterior, physics; per-game | MEDIUM |
| `byroredux/src/cell_loader/water.rs` | exterior, physics Dim 5, performance Dim 7; per-game | MEDIUM |
| `byroredux/src/cell_loader/lod_bands.rs` | exterior, performance; fo3, fnv | MEDIUM |
| `byroredux/src/cell_loader/lod` | exterior, performance | MEDIUM |
| `byroredux/src/cell_loader/object_lod.rs` | exterior, performance | MEDIUM |
| `byroredux/src/cell_loader/placement_lod.rs` | exterior, performance; oblivion | MEDIUM |
| `byroredux/src/cell_loader/legacy_lod_index` | exterior, performance; fo3, fnv | MEDIUM |
| `byroredux/src/cell_loader/{fold_conformance_tests,load_order_deletion_tests}.rs` | esm Dim 4; per-game | MEDIUM |
| `byroredux/src/cell_loader/reference_state.rs` | gameplay, ai Dim 5, save, scripting, concurrency Dim 5, performance Dim 7; fnv, fo3 | MEDIUM |
| `byroredux/src/cell_loader/stream_snapshot.rs` | save, ai Dim 5, performance | MEDIUM |
| `byroredux/src/cell_loader/interior_spawn.rs` | gameplay; per-game | MEDIUM |
| `byroredux/src/cell_loader/load_order.rs` | esm, save Dim 1-2, concurrency Dim 7, performance Dim 7; per-game | HIGH |
| `byroredux/src/plugin_activation` | mods Dim 1+3, tooling Dim 4, ecs; per-game | MEDIUM |
| `byroredux/src/load_order_import.rs` | mods Dim 1, tooling Dim 4 | MEDIUM |
| `byroredux/src/preflight` | mods Dim 2, tooling Dim 4 (LMC headless preflight: classifies a mod's files by the mechanism catalog) | MEDIUM |
| `byroredux/src/mod_roots.rs` | mods Dim 1+3, tooling Dim 4, parsers (loose-tier layering); per-game | MEDIUM |
| `byroredux/src/profile_fingerprint.rs` | save, esm | MEDIUM |
| `byroredux/src/cell_loader/precombined` | fo4; performance | HIGH |
| `byroredux/src/cell_loader/spawn/alpha_cutout` | physics Dim 1, performance; per-game | MEDIUM |
| `byroredux/src/cell_loader/spawn.rs` | physics, per-game, performance | MEDIUM |
| `byroredux/src/cell_loader/spawn/precombined.rs` | fo4, performance | MEDIUM |
| `byroredux/src/cell_loader/spawn/authored_cover` | exterior | MEDIUM |
| `byroredux/src/cell_loader/transition.rs` | audio Dim 3, gameplay, save; per-game, performance | MEDIUM |
| `byroredux/src/cell_loader/unload.rs` | ecs Dim 7, save Dim 5, concurrency Dim 5, performance; per-game | HIGH |
| `byroredux/src/cell_loader/exterior` | exterior, ecs Dim 7, performance; per-game | HIGH |
| `byroredux/src/cell_loader/load.rs` | ecs Dim 7, performance; per-game | HIGH |
| `byroredux/src/cell_loader/tree_lod.rs` | exterior, performance; skyrim | MEDIUM |
| `byroredux/src/cell_loader/tree_lod_legacy` | exterior, performance, speedtree; oblivion, fo3 | MEDIUM |
| `byroredux/src/cell_loader/references/tree_geometry.rs` | speedtree, exterior, performance; oblivion, fo3, fnv | MEDIUM |
| `byroredux/src/cell_loader/{created,graph_nodes}.rs` | scripting, gameplay, performance; per-game | MEDIUM |
| `byroredux/src/cell_loader/relocated.rs` | ai Dim 3+5, scripting Dim 4, save, ecs Dim 7, performance Dim 7, concurrency; per-game | HIGH |
| `byroredux/src/cell_loader/enabled.rs` | scripting Dim 4, gameplay Dim 2, save, ecs Dim 7, performance Dim 7; per-game | HIGH |
| `byroredux/src/cell_loader/load_order_hand_catalog_tests.rs` | esm Dim 3-4, gameplay, performance; per-game | MEDIUM |
| `byroredux/src/cell_loader/load_order_scale_tests.rs` | esm Dim 3-4, performance; per-game | MEDIUM |
| `byroredux/src/cell_loader/skinned_` | nifal, renderer, ecs Dim 9, performance; per-game | MEDIUM |
| `byroredux/src/cell_loader/leveled_actor.rs` | gameplay, save, esm Dim 4, scripting, character Dim 4; per-game; performance | MEDIUM |
| `byroredux/src/cell_loader` | per-game; performance | MEDIUM |
| `byroredux/src/legacy_mask.rs` | nifal, renderer, performance Dim 7, concurrency Dim 7; fo3, fnv | MEDIUM |
| `byroredux/src/worker_pool/` | concurrency Dim 7, performance Dim 7, ecs, tooling | HIGH |
| `byroredux/src/material_translate/` | nifal | HIGH |
| `byroredux/src/material_flags.rs` | nifal, starfield; per-game, performance | MEDIUM |
| `byroredux/src/ragdoll_installed_tests.rs` | physics, nif Dim 5; skyrim, fo4, starfield | MEDIUM |
| `byroredux/src/ragdoll` | physics; skyrim, fo4, starfield, fo3, fnv | HIGH |
| `byroredux/src/npc_spawn/seam_blend` | nifal, gameplay; oblivion, fo3, fnv | MEDIUM |
| `byroredux/src/npc_spawn/loot_appearance.rs` | gameplay, save Dim 1, nifal; skyrim | MEDIUM |
| `byroredux/src/npc_spawn/package_flags.rs` | ai Dim 1+5, scripting Dim 3, character Dim 4, performance Dim 7, concurrency Dim 7; per-game | MEDIUM |
| `byroredux/src/npc_spawn/ai_package` | ai, scripting Dim 5, performance Dim 7, concurrency Dim 7; per-game | MEDIUM |
| `byroredux/src/npc_spawn/{anim_clips.rs,resumable}` | gameplay, ai Dim 3, character Dim 4, performance Dim 7, concurrency Dim 7; per-game | MEDIUM |
| `byroredux/src/npc_spawn` | gameplay, character Dim 4, performance Dim 7, concurrency Dim 7; per-game | MEDIUM |
| `byroredux/src/systems/request_drain_tests.rs` | scripting, gameplay, ecs, performance | MEDIUM |
| `byroredux/src/systems/water.rs` | exterior, physics | MEDIUM |
| `byroredux/src/systems/weather.rs` | exterior | MEDIUM |
| `byroredux/src/systems/character.rs` | physics Dim 4+5; gameplay, character; oblivion | MEDIUM |
| `byroredux/src/systems/audio.rs` | audio, physics Dim 2+6 | MEDIUM |
| `byroredux/src/systems/eat_sleep.rs` | ai Dim 2, physics Dim 4, ecs Dim 6, concurrency Dim 5; fnv, fo3 | MEDIUM |
| `byroredux/src/systems/astar.rs` | ai Dim 3, physics Dim 4, ecs, performance | MEDIUM |
| `byroredux/src/systems/pathgrid_path.rs` | ai Dim 3, physics Dim 4, ecs, performance; oblivion | MEDIUM |
| `byroredux/src/systems/door.rs` | gameplay Dim 2, physics Dim 2, scripting, ecs, performance | MEDIUM |
| `byroredux/src/systems/navmesh_path.rs` | ai Dim 3, physics Dim 4, performance | MEDIUM |
| `byroredux/src/systems/restoration.rs` | gameplay; oblivion, fnv, fo3 | MEDIUM |
| `byroredux/src/systems/faction_hostility.rs` | ai, gameplay Dim 4; oblivion, fnv, fo3 | MEDIUM |
| `byroredux/src/systems/{sandbox,wander,travel,follow,escort,guard,patrol,walk_anim,combat_ai,faction_hostility,locomotion,find_package,flee_package,use_weapon_package}.rs` | ai; oblivion, fnv, fo3 | MEDIUM |
| `byroredux/src/systems/combat_anim.rs` | gameplay, ecs Dim 9, audio | MEDIUM |
| `byroredux/src/systems/npc_dialogue.rs` | scripting Dim 5, gameplay Dim 2, concurrency Dim 3 | MEDIUM |
| `byroredux/src/systems/cinematic.rs` | scripting, ecs Dim 7, save Dim 5 | MEDIUM |
| `byroredux/src/systems/loading_model.rs` | gameplay Dim 5, renderer; skyrim, fo4 | LOW |
| `byroredux/src/systems/story_events.rs` | scripting Dim 5, gameplay, concurrency Dim 3; skyrim | MEDIUM |
| `byroredux/src/systems/forcegreet.rs` | ai Dim 2, scripting Dim 5, physics Dim 4, concurrency Dim 5; fnv, fo3, skyrim | MEDIUM |
| `byroredux/src/systems/dialogue_face.rs` | gameplay Dim 2, audio, parsers, ecs, performance; fnv, fo3, skyrim | MEDIUM |
| `byroredux/src/systems/dialogue_voice.rs` | gameplay Dim 2, audio; fnv, fo3, oblivion | MEDIUM |
| `byroredux/src/systems/{projectiles,trap_hits}.rs` | gameplay Dim 4, scripting Dim 5, ecs, performance | MEDIUM |
| `byroredux/src/systems/scripted_sound.rs` | audio, scripting Dim 5, ecs, performance | MEDIUM |
| `byroredux/src/systems/{graph_locomotion,archetype_idle}.rs` | ai Dim 3, ecs Dim 9, performance; fo4 | MEDIUM |
| `byroredux/src/systems/script_requests.rs` | scripting Dim 6, gameplay, audio Dim 3+5, ecs, performance | MEDIUM |
| `byroredux/src/systems/{flee,head_look,knockdown}.rs` | ai Dim 4, scripting Dim 6, ecs, performance | MEDIUM |
| `byroredux/src/systems/{revive,magic_shader,script_queries}.rs` | scripting Dim 6, gameplay, ecs, performance | MEDIUM |
| `byroredux/src/systems/{vats,vats_anim,vats_camera,vats_view}.rs` | character, gameplay, ecs, performance; fnv, fo3 | MEDIUM |
| `byroredux/src/systems/{attraction,dead_body,random_conversation}.rs` | ai Dim 2, scripting Dim 5, ecs, performance | MEDIUM |
| `byroredux/src/systems/{mines,iron_sights}.rs` | gameplay, scripting Dim 5, ecs, performance | MEDIUM |
| `byroredux/src/systems/stance.rs` | character, gameplay, ecs, performance | MEDIUM |
| `byroredux/src/systems/animation.rs` | ecs, performance, ai Dim 3, nifal Dim 7; fnv, fo3 | MEDIUM |
| `byroredux/src/systems/{gait,transition}.rs` | ai Dim 3, ecs, performance | MEDIUM |
| `byroredux/src/systems/` | ecs, performance | MEDIUM |
| `byroredux/src/render/{sky,water,groundcover}.rs` | exterior, renderer, performance, concurrency Dim 7 | MEDIUM |
| `byroredux/src/render/` | renderer, performance, concurrency Dim 7 | MEDIUM |
| `byroredux/src/boot/schedule/pre_physics.rs` | concurrency Dim 4, ecs Dim 5, tooling, physics Dim 2+4 | HIGH |
| `byroredux/src/boot/` | concurrency Dim 4, ecs Dim 5, tooling | HIGH |
| `byroredux/src/scheduler_access_tests.rs` | concurrency, ecs | HIGH |
| `byroredux/src/acquisition_scan.rs` | concurrency, ecs; tech-debt (test-only `syn` scanner) | HIGH |
| `byroredux/src/save_io/live_load.rs` | save, scripting, gameplay Dim 6, ai Dim 5 | MEDIUM |
| `byroredux/src/save_io` | save | MEDIUM |
| `byroredux/src/{barter,encumbrance}` | gameplay Dim 1, scripting Dim 5, character Dim 1, ecs | MEDIUM |
| `byroredux/src/crime.rs` | gameplay, ai Dim 4, character, scripting Dim 5, save Dims 1-2; oblivion, skyrim | MEDIUM |
| `byroredux/src/combat/` | gameplay, character, physics Dim 6 | MEDIUM |
| `byroredux/src/inventory` | gameplay, character Dim 4 | MEDIUM |
| `byroredux/src/crafting` | gameplay, scripting Dim 6, save Dim 1; fnv, fo3, fo4, skyrim, starfield | MEDIUM |
| `byroredux/src/{bow,player_cast}.rs` | gameplay, character, scripting Dim 5, save Dims 1-2, ecs; oblivion, skyrim | MEDIUM |
| `byroredux/src/{oblivion_rest,menuxml_rest}.rs` | ui, gameplay, character, ecs; oblivion, fo3, fnv | MEDIUM |
| `byroredux/src/{smithing,lockpick}.rs` | gameplay, scripting Dim 5, save Dim 1 | MEDIUM |
| `byroredux/src/limbs.rs` | character, gameplay, ecs; fo3, fnv | MEDIUM |
| `byroredux/src/static_height.rs` | exterior Dim 2, nifal, renderer, performance Dim 7, ecs | MEDIUM |
| `byroredux/src/armor.rs` | gameplay, character, ecs | MEDIUM |
| `byroredux/src/interaction.rs` | gameplay, ui, scripting Dim 5, save Dim 4 | MEDIUM |
| `byroredux/src/input_actions.rs` | gameplay, ui, scripting Dim 5, save Dim 4 | MEDIUM |
| `byroredux/src/input_actions/` | gameplay, physics Dim 4, tooling, ui, ecs | MEDIUM |
| `byroredux/src/fixed_simulation.rs` | physics Dim 4, gameplay, renderer, ecs Dim 5, performance, concurrency Dim 4 | MEDIUM |
| `byroredux/src/memory_report/` | performance, tooling, ecs, concurrency Dim 3, safety Dim 1, runtime | MEDIUM |
| `byroredux/src/app_events/` | performance, runtime, ecs | MEDIUM |
| `byroredux/src/settings_io.rs` | tooling, gameplay | LOW |
| `byroredux/src/loading_screen.rs` | gameplay, esm, renderer Dim 1+5; skyrim, fo4 | LOW |
| `byroredux/src/notifications.rs` | gameplay | LOW |
| `byroredux/src/hud.rs` | ui, gameplay; oblivion, fo3, fnv | MEDIUM |
| `byroredux/src/objectives.rs` | gameplay Dim 5, ui, scripting | MEDIUM |
| `byroredux/src/player_body.rs` | gameplay Dim 1, ecs Dim 9, save, physics Dim 4, concurrency Dim 4 | MEDIUM |
| `byroredux/src/detection` | character, gameplay, ai Dim 4, ecs, performance; oblivion | MEDIUM |
| `byroredux/src/skill_use_emit` | character, gameplay, ecs; oblivion | MEDIUM |
| `byroredux/src/scaleform_hud.rs` | ui | MEDIUM |
| `byroredux/src/{menu_stack,menu_drivers,menu_xml_input,menuxml_document,menuxml_dialogue,menuxml_message,scaleform_dialogue,scaleform_messagebox}` | ui, gameplay Dim 2, ecs | MEDIUM |
| `byroredux/src/{level_up,menuxml_level_up}.rs` | ui, gameplay, character, ecs; fo3, fnv | MEDIUM |
| `byroredux/src/menuxml_vats.rs` | ui, gameplay, character, ecs; fo3, fnv | MEDIUM |
| `byroredux/src/{menuxml_oblivion_items,oblivion_dialogue_ui}.rs` | ui, gameplay Dim 2, ecs; oblivion | MEDIUM |
| `byroredux/src/scaleform_rest.rs` | ui, gameplay Dim 2, audio Dim 5, ecs | MEDIUM |
| `byroredux/src/{book_menu,menuxml_barter,menuxml_container,menuxml_inventory,menuxml_loading,menuxml_pause,menuxml_quantity,scaleform_console,scaleform_fo4_container,scaleform_items,scaleform_loading}` | ui, gameplay Dim 2, ecs | MEDIUM |
| `byroredux/src/menuxml_recipe.rs` | ui, gameplay Dim 1, ecs; fnv | MEDIUM |
| `byroredux/src/mcm_page.rs` | ui, scripting | MEDIUM |
| `byroredux/src/mcm_hotkeys.rs` | scripting, ui Dim 6, ecs, performance Dim 1 | MEDIUM |
| `byroredux/src/mcm_files.rs` | scripting, mods Dim 3, tooling Dim 4, parsers (loose-tier reads), ecs, save | MEDIUM |
| `byroredux/src/ui_translate.rs` | ui, ecs | MEDIUM |
| `byroredux/src/movie_readiness.rs` | ui, gameplay Dim 2, ecs | MEDIUM |
| `byroredux/src/held_torch.rs` | gameplay, ecs, save; skyrim | MEDIUM |
| `byroredux/src/commands/mcm.rs` | scripting, ui, ecs, tooling | MEDIUM |
| `byroredux/src/music/` | audio Dim 3+4+5, scripting Dim 6, save, performance Dim 1; fnv, fo3, oblivion, skyrim, fo4 | MEDIUM |
| `byroredux/src/video.rs` | ui, audio, scripting, performance Dim 7 | MEDIUM |
| `byroredux/src/chargen.rs` | character, gameplay, ui, scripting; fnv | MEDIUM |
| `byroredux/src/player_seat.rs` | gameplay, scripting | MEDIUM |
| `byroredux/src/game_ini.rs` | audio, ui, tooling | LOW |
| `byroredux/src/perk_activate.rs` | character, gameplay, scripting Dim 6 | MEDIUM |
| `byroredux/src/ui_input.rs` | ui | MEDIUM |
| `byroredux/src/streaming/pre_parse.rs` | nif Dim 6, performance Dim 7, concurrency Dim 7, exterior; fo4 | MEDIUM |
| `byroredux/src/streaming` | performance Dim 7, concurrency Dim 7, exterior; fo4 | MEDIUM |
| `byroredux/src/extensions/` | mods Dim 5, safety Dim 8, tooling | MEDIUM |
| `byroredux/src/studio_host.rs` | tooling | MEDIUM |
| `byroredux/src/commands/plugins.rs` | mods Dim 1, esm, ecs, tooling | MEDIUM |
| `byroredux/src/commands/hud.rs` | ui, tooling | MEDIUM |
| `byroredux/src/commands/music.rs` | audio, ecs, tooling | MEDIUM |
| `byroredux/src/commands/video.rs` | ui, audio, ecs, tooling | MEDIUM |
| `byroredux/src/commands/env_health` | exterior, tooling | MEDIUM |
| `byroredux/src/commands/actor_value.rs` | character Dim 4, ecs, tooling | MEDIUM |
| `byroredux/src/commands/{quest,condition}.rs` | scripting, ecs, tooling | MEDIUM |
| `byroredux/src/commands/{anim_archetype,anim_event,bribe_info,cndf,script_var}.rs` | scripting, ecs, tooling | MEDIUM |
| `byroredux/src/commands/{bow,spell}.rs` | gameplay, character, ecs, tooling | MEDIUM |
| `byroredux/src/commands/door.rs` | gameplay Dim 2, physics Dim 2, ecs, tooling | MEDIUM |
| `byroredux/src/commands/terrain.rs` | exterior Dim 2, ecs, tooling | MEDIUM |
| `byroredux/src/commands/gameplay.rs` | gameplay, character Dims 3-4, ecs, tooling | MEDIUM |
| `byroredux/src/commands/vats.rs` | character, gameplay, ecs, tooling | MEDIUM |
| `byroredux/src/commands/story_actions.rs` | scripting Dim 5, gameplay, ecs, tooling | MEDIUM |
| `byroredux/src/commands/pack_ambient.rs` | ai, scripting Dim 5, ecs, tooling | MEDIUM |
| `byroredux/src/commands/perk.rs` | scripting, character, ecs, tooling | MEDIUM |
| `byroredux/src/commands/memory.rs` | performance, ecs, tooling | MEDIUM |
| `byroredux/src/commands/{motion_trace,pose_probe}.rs` | physics Dim 4, performance, ecs, tooling | MEDIUM |
| `byroredux/src/commands/workers.rs` | concurrency Dim 7, ecs, tooling, performance Dim 8 | MEDIUM |
| `byroredux/src/commands` | ecs, tooling | MEDIUM |
| `byroredux/src/asset_provider/{actor_graph,archetype_idle,object_graph}.rs` | ai Dim 3, scripting Dim 5, parsers; fo4 | MEDIUM |
| `byroredux/src/asset_provider/animation.rs` | scripting Dim 5, parsers | MEDIUM |
| `byroredux/src/asset_provider/audio.rs` | audio, parsers | MEDIUM |
| `byroredux/src/asset_provider/script.rs` | scripting, papyrus, performance Dim 1 | MEDIUM |
| `byroredux/src/asset_provider/texture_prefetch.rs` | performance Dim 7, concurrency Dim 7 | MEDIUM |
| `byroredux/src/texture_streamer.rs` | renderer, performance Dim 7, concurrency Dim 7 | MEDIUM |
| `byroredux/src/asset_provider/material/cdb.rs` | nifal Dim 8, parsers, renderer Dim 6, performance Dim 3, concurrency Dim 7; fo4, starfield | HIGH |
| `byroredux/src/asset_provider/material/` | nifal Dim 8, parsers, renderer Dim 6, performance Dim 3; fo4, starfield | HIGH |
| `byroredux/src/asset_provider/layered.rs` | ui Dim 4, parsers; per-game | MEDIUM |
| `byroredux/src/asset_provider/terrain_height.rs` | exterior Dim 2, parsers | MEDIUM |
| `byroredux/src/asset_provider/archive_set.rs` | parsers, performance Dim 3; per-game | MEDIUM |
| `byroredux/src/asset_provider/constant_texture.rs` | parsers, nifal Dim 8; per-game, starfield | MEDIUM |
| `byroredux/src/asset_provider/` | parsers; per-game | MEDIUM |
| `byroredux/src/scene/scene_runtime.rs` | scripting, gameplay, character (`chargen_quest_default`); per-game | MEDIUM |
| `byroredux/src/scene/mesh_entity.rs` | nifal, speedtree, renderer; per-game | MEDIUM |
| `byroredux/src/scene/character_spawn.rs` | gameplay, physics Dim 4; per-game | MEDIUM |
| `byroredux/src/scene/world_setup.rs` | exterior, performance Dim 7; per-game | MEDIUM |
| `byroredux/src/scene.rs` | per-game, ui Dim 6 | MEDIUM |
| `byroredux/src/scene` | per-game | MEDIUM |
| `byroredux/src/cornell` | renderer Dim 12 | LOW |
| `byroredux/src/linear_capture.rs` | renderer Dim 12, runtime | LOW |
| `byroredux/src/bench` | performance, runtime | LOW |
| `byroredux/src/debug_load.rs` | tooling | MEDIUM |
| `byroredux/src/list_cells.rs` | tooling, esm | LOW |
| `byroredux/src/ownership_sample` | performance Dim 8 | LOW |
| `byroredux/src/sf_smoke.rs` | starfield | LOW |
| `byroredux/src/game_profiles.rs` | tooling; per-game | MEDIUM |
| `byroredux/src/cli_args.rs` | tooling | MEDIUM |
| `byroredux/src/scene_import_cache.rs` | performance, nifal | MEDIUM |
| `byroredux/src/parsed_nif_cache.rs` | performance, nif | MEDIUM |
| `byroredux/src/anim_convert.rs` | nifal Dim 7, ecs Dim 9 | MEDIUM |
| `byroredux/src/zup_yup.rs` | nifal, ecs; per-game | MEDIUM |
| `byroredux/src/light_translate.rs` | nifal, renderer; per-game | MEDIUM |
| `byroredux/src/material_dump.rs` | renderer Dim 12, nifal | LOW |
| `byroredux/src/ui_state.rs` | ui, ecs | MEDIUM |
| `byroredux/src/groundcover_state.rs` | exterior, ecs | MEDIUM |
| `byroredux/src/capture_state.rs` | ecs, tooling | LOW |
| `byroredux/src/workspace_hygiene_tests.rs` | tech-debt | LOW |
| `byroredux/src/app_events.rs` | ui, ecs | MEDIUM |
| `byroredux/src/app_frame.rs` | renderer, performance, concurrency, ui Dim 5+6 | HIGH |
| `byroredux/src/app_frame/ui_overlay.rs` | ui Dim 5+6, performance, ecs | MEDIUM |
| `byroredux/src/app_frame/groundcover.rs` | exterior, renderer, performance, ecs | MEDIUM |
| `byroredux/src/app_step.rs` | save, performance, exterior | MEDIUM |
| `byroredux/src/app_step/` | save, performance, exterior, concurrency Dim 7, ecs | MEDIUM |
| `byroredux/src/components/door.rs` | gameplay Dim 2, scripting, ecs | MEDIUM |
| `byroredux/src/components/{terrain,environment}.rs` | ecs, exterior | MEDIUM |
| `byroredux/src/components/audio.rs` | ecs, audio | MEDIUM |
| `byroredux/src/components/render.rs` | ecs, renderer | MEDIUM |
| `byroredux/src/components/navmesh.rs` | ecs, ai, physics Dim 4; oblivion | MEDIUM |
| `byroredux/src/components/ai_anim.rs` | ecs, ai; oblivion | MEDIUM |
| `byroredux/src/components/indices.rs` | ecs, performance | MEDIUM |
| `byroredux/src/components/vats.rs` | character, gameplay, ecs | MEDIUM |
| `byroredux/src/components` | ecs | MEDIUM |
| `byroredux/src/helpers.rs` | ecs | LOW |
| `byroredux/src/main.rs` | ecs, tooling, ui Dim 6 | MEDIUM |
| `byroredux/src/` | ecs | MEDIUM |
| `byroredux/tests/m_light_gates.rs` | renderer Dim 2+7+12, runtime, regression | LOW |
| `byroredux/tests/load_order_cli.rs` | mods Dim 1, tooling Dim 4, regression, runtime | LOW |
| `byroredux/tests/` | regression, runtime | LOW |
| `byroredux/examples/door_motion_census.rs` | gameplay, tooling | LOW |
| `byroredux/examples/hair_` | nifal, renderer, tooling | LOW |
| `byroredux/examples/` | tooling | LOW |
| `scripts/m-light` | renderer Dim 2+7+12, runtime, performance | LOW |
| `scripts/renderer-eval-groundcover.sh` | exterior, runtime | LOW |
| `scripts/check-byro-dbg-harness-contracts.sh` | runtime, tooling | LOW |
| `scripts/package-release.sh` | tooling, tech-debt (release packaging) | LOW |
| `scripts/bink-corpus.sh` | parsers, runtime | LOW |
| `scripts/{prune-target-cache,target-size-guard}.sh` | tech-debt (dev tooling), tooling | LOW |
| `scripts/game-ui-data/` | ui, runtime | LOW |
| `scripts/sdp-fog-term.py` | renderer Dim 12, exterior, runtime | LOW |
| `scripts/{lmc-conformance,check-lmc-catalog}.py` | mods Dim 4, tooling Dim 4 (legacy-mod-compat conformance + catalog) | LOW |
| `scripts/lmc-fold-oracle.py` | esm, mods Dim 4, tooling Dim 4, runtime (legacy-mod-compat fold oracle) | LOW |
| `scripts/gen_env_brdf_lut.py` | renderer Dim 10 (env BRDF LUT generator for binding 26), performance | LOW |
| `scripts/extender-catalog.py` | scripting Dim 7, tooling Dim 4 (generates `docs/data/extenders/`) | LOW |
| `scripts/starfield-material-` | starfield, nifal Dim 8, runtime | LOW |
| `scripts/check-rust-doc-owners.py` | tech-debt (CI source-integrity doc-ownership lint) | LOW |
| `scripts/bench_gpu_modes.py` | runtime, performance; oblivion | LOW |
| `scripts/hair-` | renderer, nifal, runtime | LOW |
| `scripts/byro_debug.py` | tooling, runtime | LOW |
| `scripts/worker-pool-` | performance, concurrency Dim 7, runtime | LOW |
| `scripts/check-fnv-data-view.sh` | runtime, performance, fnv | LOW |
| `scripts/` | runtime, performance | LOW |
| `screenshots/` | runtime, tooling | LOW |
| `assets/debug_profiles.toml` | tooling; per-game | MEDIUM |
| `packaging/` | tooling, tech-debt (release packaging) | LOW |
| `assets/fonts/` | ui, tech-debt (bundled Noto Sans OFL fonts) | LOW |
| `assets/legacy_mod_compat/` | mods Dim 2+4, tooling Dim 4 (LMC corpus + mechanisms catalog); fnv, skyrim | LOW |
| `assets/` | tooling | LOW |
| `docs/smoke-tests/sm1-story-manager.sh` | runtime, scripting | LOW |
| `docs/smoke-tests/dt1-dialogue-layers.sh` | runtime, gameplay, scripting; fnv, fo3 | LOW |
| `docs/smoke-tests/dt2-skyrim-forcegreet.sh` | runtime, ai, scripting; skyrim | LOW |
| `docs/smoke-tests/m47-2-bleedout.sh` | runtime, gameplay; skyrim | LOW |
| `docs/smoke-tests/m42-` | runtime, ai; fnv, oblivion, skyrim | LOW |
| `docs/smoke-tests/m-trees.sh` | runtime, speedtree; fnv, fo3 | LOW |
| `docs/smoke-tests/fo4-ragdoll.sh` | runtime, physics; fo4 | LOW |
| `docs/smoke-tests/{vats-targeting,vats-playback,vats-menu}.sh` | runtime, gameplay, character, ui; fnv, fo3 | LOW |
| `docs/smoke-tests/w2-dynamic-water.sh` | runtime, physics, exterior | LOW |
| `docs/smoke-tests/water-caustics.sh` | runtime, renderer, exterior; fo4 | LOW |
| `docs/smoke-tests/{exterior,interior}-shafts` | runtime, renderer, exterior | LOW |
| `docs/smoke-tests/fog-grid-seam.sh` | runtime, renderer, exterior | LOW |
| `docs/smoke-tests/perk-entry-points.sh` | runtime, scripting, character | LOW |
| `docs/smoke-tests/bik-` | runtime, parsers, ui, audio | LOW |
| `docs/smoke-tests/music-` | runtime, audio, esm; fnv, fo3, oblivion | LOW |
| `docs/smoke-tests/xct-` | runtime, ai, scripting | LOW |
| `docs/smoke-tests/fnv-` | runtime, gameplay, character, scripting; fnv | LOW |
| `docs/smoke-tests/{oblivion-spellcasting,oblivion-archery,oblivion-block,oblivion-fall,oblivion-armor,oblivion-ghost}.sh` | runtime, gameplay, character; oblivion | LOW |
| `docs/smoke-tests/{skyrim-archery.sh,lib/archery.sh}` | runtime, gameplay, character; skyrim, oblivion | LOW |
| `docs/smoke-tests/door-runtime.sh` | runtime, gameplay Dim 2; oblivion, fnv | LOW |
| `docs/smoke-tests/lmc-` | runtime, mods, esm, tooling Dim 4; fnv | LOW |
| `docs/smoke-tests/xwma-` | runtime, audio, parsers; skyrim, fo4 | LOW |
| `docs/smoke-tests/{skyrim-block,skyrim-oil-pool}.sh` | runtime, gameplay, character; skyrim | LOW |
| `docs/smoke-tests/m48-` | runtime, ui | LOW |
| `docs/smoke-tests/lib/fnv_data.sh` | runtime, fnv, exterior | LOW |
| `docs/smoke-tests/{crafting-,lib/crafting.sh}` | runtime, gameplay, scripting; fnv, fo3, fo4, starfield | LOW |
| `docs/smoke-tests/mot-locomotion.sh` | runtime, physics, gameplay | LOW |
| `docs/smoke-tests/mem-residency.sh` | runtime, performance | LOW |
| `docs/smoke-tests/cell-skinned-statics.sh` | runtime, nifal, renderer; per-game | LOW |
| `docs/smoke-tests/` | runtime | LOW |
| `docs/releasing.md` | tooling, tech-debt (release packaging) | LOW |
| `docs/data/game-ui/` | ui, tooling, tech-debt (generated census data) | LOW |
| `docs/data/extenders/` | scripting Dim 7, tooling Dim 4, tech-debt (generated census data) | LOW |
| `docs/` | tech-debt (doc rot) | LOW |
| `.Codex/agents/` | tech-debt (audit infrastructure) | LOW |
| `.codex/agents/` | tech-debt (audit infrastructure mirror) | LOW |
| `.Codex/commands/` | tech-debt (audit infrastructure) | LOW |
| `.zcode/` | tech-debt (audit infrastructure mirror) | LOW |
| `.Codex/issues/` | regression | LOW |
| `.Codex/audit-baselines/` | runtime | LOW |
| `.Codex/settings.json` | tech-debt (agent permissions and hooks) | LOW |
| `.agents/` | tech-debt (audit infrastructure mirror) | LOW |
| `.github/workflows/release.yml` | tooling, tech-debt (release packaging — gates nothing) | LOW |
| `.github/` | tech-debt, runtime (CI lanes) | LOW |
| `Cargo.` | tech-debt, safety (dependency drift) | LOW |
| `byroredux/Cargo.toml` | tech-debt | LOW |
| `rust-toolchain.toml` | tech-debt | LOW |
| `.git{attributes,ignore}` | tech-debt (repo config) | LOW |
| `LICENSE` | tech-debt (repo config) | LOW |
| `RENDERING-PLAN.md` | tech-debt (doc rot) | LOW |
| `THIRD_PARTY_NOTICES.md` | tech-debt (doc rot) | LOW |
| `README.md` | tech-debt (doc rot) | LOW |
| `ROADMAP.md` | tech-debt (doc rot) | LOW |
| `HISTORY.md` | tech-debt (doc rot) | LOW |
| `AGENTS.md` | tech-debt (doc rot) | LOW |
| `AGENTS.md` | tech-debt (doc rot) | LOW |
