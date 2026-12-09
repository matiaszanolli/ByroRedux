# #8013: TD9-2026-12-09-04: 35 source-scan tests added since the 2026-11-28 classification passes have no row in the #6686/#6687/#6688/#6689 records, and 14 carry no stated reason a runtime test cannot do the job

Labels: low, tech-debt, bug, test-gap

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 9 Test hygiene
- **Location**: `byroredux/src` (about 22 tests), `crates/renderer/src` (about 10), `crates/physics/src/water.rs:1674`, `crates/scripting/src/fragment/vm/tests.rs:7237`. The 14 without a reason: `asset_provider/script.rs:1407`, `cell_loader/references/attach_tests.rs:177`, `notifications.rs:289`, `scene/world_setup.rs:2484`, `cell_loader/tree_lod_legacy_tests.rs:421`, `cell_loader/stream_snapshot.rs:1261`, `render/groundcover.rs:2276`, `terrain_patches.rs:947`, `streaming_tests.rs:904` and `:998`, `systems/navmesh_path.rs:1115`, `crates/renderer/src/vulkan/radiance_cache.rs:828`, `crates/renderer/src/vulkan/descriptors.rs:1191`, `crates/renderer/src/vulkan/acceleration/tests/blas_static_tests.rs:39`
- **Age**: 2026-11-28 to 2026-12-09 (`#6686` record's last edit is 0f4254eb6, 11-28; #6687/#6688/#6689 closed by 11-15)
- **Status**: NEW (#6686 and the others are closed; the standing instruction is to add to the record, not open a new issue; precedent #6991 / dc775c530 did exactly this for four scans)
- **Effort**: small (add a pass-8 table to `.claude/issues/6686/CLASSIFICATION.md`, one doc sentence each; replace any that has a runtime form)
- **Description**: A test that includes or reads a `.rs` file and searches its text, matched over test fns present at HEAD and absent at 0f4254eb6, matched 40 tests; 35 remain after dropping five that guard guards or the workspace rather than a behaviour (`sources_cover_every_file_in_the_directory`, `the_real_data_tests_fixed_for_7532_do_not_skip_silently`, `production_file_replacement_uses_the_shared_atomic_writer`, `no_production_source_redeclares_the_player_reference_or_currency_form`, `scenario_6_nothing_else_builds_a_pool_or_a_background_thread`). Seven state why (needs a device, a window or a movie stack, e.g. `a_movie_canvas_takes_its_released_slot_back`, `a_timed_out_movie_hands_its_menu_to_the_fallback`). Three are size pins (`reference_scene_dispatch_stays_within_its_line_budget`, `actor_native_dispatch_stays_within_its_line_budget`, `event_translation_stays_within_its_size_budget`), which the record already classes "syntax, size pin". The 14 listed carry a doc that states the rule the scan pins and nothing about why it is a scan; several look reachable at runtime without a device (`the_install_funnel_never_records_the_forced_class` asserts `!production.contains("WeatherSourceClass::Forced")`; `a_script_the_vm_declines_is_reported` slices `script.rs` for `report_vm_decline(` positions).
- **Evidence**: Test name set diff `git show 0f4254eb6:<file>` vs HEAD for every changed `.rs` file; every one of the 35 names is absent from the tree at 0f4254eb6 (`git grep "fn <name>" 0f4254eb6`). The record's last pass (seventh, 2026-11-28) lists no one of them. `workspace_hygiene_tests` has no guard that counts scans against the record.
- **Impact**: The "no scan classed replaceable is left" standing statement of #6686 was true on 11-28 and is false of the tree now by construction; the next triage pass starts with 35 unread rows. Scans that assert statement order or token absence pass when the code is rewritten in an equivalent shape and fail on a rename.
- **Related**: #6686, #6687, #6688, #6689, #6991, #6685 (the `syn` walk precedent)
- **Suggested Fix**: Run an eighth pass: class each row, write the "why no runtime form" sentence on the 14, and replace those with a runtime form (the Forced-class and VM-decline ones first).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
