# #7501: TD3-2026-11-28-02/03: 71 doc blocks sit on the wrong item (21 moved since the last audit, 50 older), past the shared splice guard

https://github.com/matiaszanolli/ByroRedux/issues/7501
labels: low, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW (core review value: this class has recurred as #5809, #6064, #6136, #6268, #6373, #6454, #6585, #7236)
- **Dimension**: 3
- **Location**: table below
- **Age**: 2026-11-16 to 11-26 (commit per row). The 11-15 report said no spliced block existed among its window's items. **Effort**: small (comment-only moves)
- **Description**: An item inserted between a `///` block and its owner took the block. In each row the original item now has no doc comment at all, and its text sits on the new neighbour (often merged with the neighbour's own doc).
- **Evidence**: Method: for each changed `.rs` file, compare every uniquely named item's doc block at base and HEAD; list items that lost all of it while another item now holds its first line. I then read each pair. A rename (`select_authored_lod_quads`) and a deliberate doc deletion (`AudioWorld::queue_oneshot`) are excluded.

| Orphaned item (HEAD) | Its doc now sits on | Introduced |
|---|---|---|
| `byroredux/src/cli_args.rs:396` `the_equals_form_is_reported_rather_than_silently_dropped` | `a_renderer_option_in_the_equals_form_is_refused` :386 | 40e36a300 |
| `byroredux/src/hud.rs:551` `launch_hud` | `session_menu_assets` :536 | ad7bde431 |
| `byroredux/src/main.rs:1437` `leave_dialogue_page` | `leave_open_dialogue` :1420 | c6145732e |
| `byroredux/src/scaleform_hud.rs:621` `ScaleformHudDriver::tick` | `menu` :615 | 3ef0a2cb2 |
| `byroredux/src/scene.rs:86` `cornell_sun_mode` (12 lines) | `start_intent` :80 | 3244f79df |
| `byroredux/src/systems/script_requests.rs:423` `script_ui_request_system` | `script_menu_report` :409 | 1d003808d |
| `byroredux/src/texture_streamer.rs:360` `compute_wanted` (14 lines) | `material_map_handles` :339 | 0703305f4 |
| `crates/core/src/character/profile.rs:1017` `per_game_rule_rows_are_stated_on_every_profile` | `player_and_stealth_rule_rows_are_stated_on_every_profile` :980 | afaacfba1 |
| `crates/debug-server/src/registration.rs:672` `every_inspectable_component_is_registered` | `every_saved_scripting_and_physics_component_is_registered_or_excused` :601 | 27d9d768e |
| `crates/plugin/src/esm/cell/tests/cell.rs:490` `parse_cell_xcri_pairs_remap_and_keep_their_bake_hash` | `parse_cell_fo76_xcri_reads_its_wide_entries` :450 | 2a311b378 |
| `crates/plugin/src/esm/records/actor/mod.rs:99` `decode_ai_data` | `const OBLIVION_AIDT_LEN` :78 | 2a311b378 |
| `crates/plugin/src/esm/records/items.rs:1290` `parse_alch_for_game` | `const OBLIVION_ENIT_LEN` :1285 | 2a311b378 |
| `crates/plugin/src/esm/records/misc/magic.rs:846` `decode_efit` | `efit_min_len` :842 | 2a311b378 |
| `crates/plugin/src/esm/records/misc/magic.rs:2448` `parse_mgef_associated_item_sentinel_bypasses_the_remap` | `oblivion_mgef_assoc_item_is_remapped_only_when_it_names_a_form` :2409 | 2a311b378 |
| `crates/renderer/src/mesh.rs:2452` `rough_budget_geometry_rows_match_the_pool_caps` | `spaced` :2360 | 97284dbe6 |
| `crates/renderer/src/vulkan/context/build_and_upload_instances.rs:240` `BuildInstancesOutput` | `RigidHistory` :222 | b35f2881e |
| `crates/renderer/src/vulkan/context/resources.rs:1160` `fill_reuses_scratch_capacity_across_dirty_refills` | `a_tile_copy_that_never_reached_the_queue_re_arms_the_dirty_flag` :1082 | 2d691b1da |
| `crates/renderer/src/vulkan/texture.rs:49` `pub struct Texture` | `DdsRecording` :36 | 81e8e7f23 |
| `crates/sfmaterial/src/index.rs:1950` `mutable_chunks` | `at_the_index` :1943 | 91fd8ae70 |
| `crates/ui/src/player.rs:124` `shared_descriptors` (23 lines) | `static SHARED_DESCRIPTORS` :122 | 3ef0a2cb2 |
| `crates/ui/src/player.rs:768` `invoke_callback` | `path_op` :763 | 6b02f75d0 |

- **Impact**: Rustdoc states the wrong contract on both items, and regression-test rationale is attached to the wrong test.
- **Related**: TD3-2026-11-28-03; `no_doc_block_is_spliced_onto_the_wrong_item`. I did not run it. Its two rules (`spliced_doc_blocks`: a block that leads with a sibling's name, or the `fuses_two_docs` shape) are heuristics, so I infer from its being a committed gate that it passes on these.
- **Suggested Fix**: Move each block back, then add a diff-based gate (an item that loses its whole doc while a newly added item holds its first line). That is the check used here and it needs no prose heuristics.

## Also: TD3-2026-11-28-03: 50 older doc blocks are still on the wrong item, including `Material`, `MeshRegistry`, `AudioWorld` and `CellLoadResult`

- **Severity**: LOW
- **Dimension**: 3
- **Location**: tables below (`orphan` <- `item now holding its doc`, HEAD line numbers)
- **Age**: three introduction ranges below. The oldest range sampled starts 2026-06-01; I did not look earlier. **Effort**: medium (one comment-only commit per file)
- **Description**: Same defect and method as TD3-02. I read every pair; each orphan has no doc comment at HEAD. 50 is a lower bound: items that kept part of their doc, or did not exist at a sampled base, are not detected.
- **Evidence**:

Landed 2026-10-27 to 11-15 (18):
`byroredux/src/app_step.rs:2010` `the_save_drain_publishes_the_transition_flag_before_draining` <- `a_save_load_forgets_the_respawn_step_keys`;
`byroredux/src/cell_loader/lod_bands.rs:132` `tree_load_cells` <- `object_ring_cells`;
`byroredux/src/cell_loader/object_lod.rs:1515` `object_lod_scheme_table` <- `holed_triangles_are_dropped_by_the_cell_their_centroid_is_in`;
`byroredux/src/commands/scene.rs:466` `ExposureCommand` <- `FogHazeCommand`;
`byroredux/src/commands/scene.rs:1077` `ScriptActivateCommand` <- `ActorWhereCommand` (22 lines);
`byroredux/src/save_io/commands.rs:629` `execute_pending_player_save_actions` <- `MAX_SAVE_DEFERRALS`;
`byroredux/src/systems/navmesh_path.rs:238` `triangle_edge_index_pairs` <- `EDGE_LINK_FLAGS`;
`byroredux/src/systems/projectiles.rs:609` `resolve_actor` <- `scripted_hit_target`;
`crates/audio/src/world.rs:203` `AudioWorld` <- `MovieHold`;
`crates/plugin/src/esm/records/index.rs:1853` `batched_info_fold_matches_the_one_at_a_time_fold` <- `the_first_established_weekday_origin_survives_a_merge`;
`crates/renderer/src/mesh.rs:278` `MeshRegistry` <- `uv_texel_density`;
`crates/renderer/src/mesh.rs:1282` `drop_mesh` <- `local_bound`;
`crates/renderer/src/texture_registry/mod.rs:36` `mod lookup` <- `mod budget`;
`crates/renderer/src/vulkan/context/draw.rs:845` `draw_frame_body` <- `draw_source`;
`crates/renderer/src/vulkan/context/frame_params.rs:89` `is_camera_cut` <- `RT_SEED_STRIDE`;
`crates/renderer/src/vulkan/scene_buffer/shader_contract_tests.rs:8248` `groundcover_affinity_composes_the_base_in_diffuse_loop_order` <- `groundcover_grass_colour_composes_in_splat_lane_order`;
`crates/scripting/src/form_lists.rs:92` `forms_of` <- `base_is_in_list`;
`crates/scripting/src/obscript_quests.rs:1188` `mod host_tests` <- `register_saved`.

Landed 2026-09-01 to 10-27 (16):
`byroredux/src/cell_loader/load.rs:200` `apply_interior_cell_lighting` <- `cell_image_space`;
`byroredux/src/render/lights.rs:818` `collect_lights_sorts_point_lights_brightest_first` <- `light_history_identity_survives_animated_priority_reordering`;
`byroredux/src/systems/particle.rs:937` `apply_emitter_overlays_applies_color_rate_size_and_force_fields` <- `every_overlay_parameter_reaches_the_preset`;
`crates/bsa/src/archive/tests.rs:692` `malicious_bsa_folder_count_u32_max_rejected` <- `declared_file_count_without_folder_records_reserves_nothing`;
`crates/bsa/src/ba2.rs:2608` `malicious_file_count_u32_max_rejected_before_allocation` <- `truncated_record_table_names_the_record_and_declared_count`;
`crates/nif/src/import/mesh/skin.rs:491` `extract_skin_bs_geometry` <- `skin_attach_bone_names`;
`crates/pex/src/decompile/lower.rs:560` `decompile_script` <- `is_auto_state`;
`crates/plugin/src/esm/cell/support.rs:556` `parse_ltex_group` <- `LtexTables`;
`crates/plugin/src/esm/records/index.rs:1624` `merge_from` <- `prune_deleted_records`;
`crates/renderer/src/vulkan/acceleration/blas_skinned.rs:701` `should_rebuild_skinned_blas` <- `reset_skinned_blas_refit_count`;
`crates/renderer/src/vulkan/bloom.rs:128` `BLOOM_MIP_COUNT` <- `BLOOM_BYTES_PER_PIXEL_X1024`;
`crates/renderer/src/vulkan/context/helpers.rs:147` `find_depth_format` <- `DEPTH_BYTES_PER_PIXEL`;
`crates/renderer/src/vulkan/gbuffer.rs:52` `NORMAL_FORMAT` <- `GBUFFER_BYTES_PER_PIXEL`;
`crates/renderer/src/vulkan/scene_buffer/shader_contract_tests.rs:3198` `normalize_ident` <- `the_specular_aa_filter_is_evaluated_outside_the_per_light_loop`;
`crates/renderer/src/vulkan/skin_compute.rs:1556` `should_evict_keeps_active_slot` <- `live_slots_are_refreshed_and_despawned_slots_age_out`;
`crates/renderer/src/vulkan/taa.rs:87` `HISTORY_FORMAT` <- `TAA_BYTES_PER_PIXEL`.

Landed 2026-06-01 to 09-01 (16; several from the 32ec26bf4 parameter-struct clippy pass):
`byroredux/src/anim_convert.rs:557` `convert_nif_clip` <- `sanitized_clip_frequency`;
`byroredux/src/cell_loader/load.rs:96` `CellLoadResult` <- `CellLoadPhaseTimings`;
`byroredux/src/cell_loader/load.rs:401` `load_cell_with_masters` <- `validate_cell_loadable`;
`byroredux/src/cell_loader/spawn.rs:629` `light_radius_or_default` <- `placement_is_disabled`;
`byroredux/src/cell_loader/spawn.rs:681` `spawn_placed_instances` <- `stamp_attach_components`;
`byroredux/src/systems/character.rs:1212` `toggle_player_mode` <- `snap_character_body_to_camera`;
`byroredux/tests/skinning_e2e.rs:221` `run_skinning_invariant` <- `SKINNING_BIND_POSE_EPSILON`;
`crates/core/src/ecs/components/material.rs:90` `struct Material` <- `DEFAULT_GLASS_REFRACTION_SCALE`;
`crates/nif/src/anim/channel.rs:183` `resolve_color_keys_at` <- `static_color_pose`;
`crates/physics/src/components.rs:191` `HUMAN` <- `MAX_FRAME_DT`;
`crates/plugin/src/esm/records/common.rs:323` `find_sub` <- `remap_fid`;
`crates/renderer/src/vulkan/context/helpers.rs:510` `create_main_framebuffers` <- `GBufferViews`;
`crates/renderer/src/vulkan/pipeline.rs:818` `create_blend_pipeline` <- `BlendPipelineCtx`;
`crates/renderer/src/vulkan/skin_compute.rs:411` `SkinComputePipeline` <- `SkinDispatchBuffers`;
`crates/renderer/src/vulkan/skin_compute.rs:1072` `SkinPaletteComputePipeline` <- `PaletteDispatchBuffers`;
`crates/renderer/src/vulkan/swapchain.rs:38` `create_swapchain` <- `SwapchainSurfaceCtx`.

- **Impact**: Core types (`Material`, `MeshRegistry`, `AudioWorld`, `CellLoadResult`, both skin pipelines) render no doc, and an unrelated helper renders theirs.
- **Related**: TD3-2026-11-28-02
- **Suggested Fix**: Publish together with TD3-02 as one issue with a checklist; move blocks only, one file per commit.

**Checked before filing:** Spot-checked at b6449ff48: 8 rows of the first table, and the `AudioWorld`, `MeshRegistry` and `CellLoadResult` rows of the older one. The other rows were not re-read.

**Correction:** 'the original item now has no doc comment at all' is wrong for `ScaleformHudDriver::tick`. It has since gained a short comment of its own; its original block still sits on `menu`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
