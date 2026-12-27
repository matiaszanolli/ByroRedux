# Regression Verification Audit, 2026-12-27

**HEAD**: 37779e405 · **Baseline**: AUDIT_REGRESSION_2026-12-07 · **Audited**: the 20 most recently closed `bug` fixes (#8093 to #8117) plus the Step 4 fragile-area guards · **Unchanged since baseline (skimmed)**: n/a

Selection: most recently closed first (`--limit 20`), not churn-weighted. #1576 (closed today as not planned) and documentation-only issues are excluded.

## Result

No fix has regressed: **18 PASS, 2 PARTIAL, 0 FAIL, 0 UNVERIFIABLE**. One new LOW finding surfaced while running the guard for #8095.

## Method

- Presence: `git show <fix> | git apply --reverse --check` (code and shaders, docs excluded). It applies cleanly for every fix commit except 15dd5aaac (`hud.rs` later edited by 86e4967ce) and 3ab9f462f (later edits to `placed_ref.rs` / `placed_decode.rs`). Both were checked by symbol and test instead.
- Guards run at HEAD with rustc 1.100.0 into the repo `target/`: full `byroredux` bin suite with `BYRO_LOCK_ORDER_CHECK=1` (4877 passed, 0 failed, 200 ignored), `byroredux-renderer --lib` (1840 passed, 0 failed, 8 ignored), `byroredux-core --features inspect`, and filtered `byroredux-scripting`, `byroredux-plugin`, `byroredux-nif` runs.
- Guards were not mutation-tested (the audit is read-only on source).

## Summary table

| Issue | Title (short) | Status | Fix present | Guard |
|---|---|---|---|---|
| #8117 | Late graph install overwrites a held seat pose | PASS | Yes | `a_held_pose_survives_a_late_graph_and_a_script_event` |
| #8116 | Loading screen holds `CharacterLevel` across the ruleset | PASS | Yes | `player_info_and_the_xp_condition_share_the_lock_order` |
| #8115 | Seat check takes `Seated` before `AnimationPlayer` | PASS | Yes | `walk_animation_and_the_seat_check_share_the_lock_order` |
| #8114 | Aborted load empties evicted-actor snapshots | PASS | Yes | `save_reload_does_not_capture_or_consume_outgoing_rows` |
| #8087 | `.rs` files compiled by no target | PASS | Yes | `every_rust_source_file_is_compiled` |
| #8110 | FNV gates read a modded install | PASS | Yes | `scripts/check-fnv-data-view.sh` (CI), `loose_file_count_counts_what_the_loose_tiers_hold` |
| #8109 | Handover leaves NPC in reload pose | PASS | Yes | two tests in `systems::script_requests` |
| #8108 | Templated leveled actor picked at shell level | PASS | Yes | `a_templated_shell_rolls_its_list_at_the_placements_level`, plus the ignored FNV corpus test (run, passed) |
| #8061 | HUD tint reads the INI by hand | PASS | Yes | `each_fallout_profile_reads_its_own_hud_colour_key` |
| #8111 | FNV HUD colour from FO3 keys | PASS | Yes | same test |
| #8107 | HUD tint on 0..1 scale | PASS | Yes | two real-data pins (run, passed), `the_assembled_hud_art_reads_the_colour_on_the_menu_scale` |
| #8103 | Half-failed geometry build leaves RT on | PASS | Yes | `a_pair_is_made_whole_or_released`, `the_build_publishes_after_both_buffers_exist` |
| #8102 | Set 1 stage flags with no reflection test | PASS | Yes | `scene_layout_is_compute_visible_where_the_cache_update_pass_binds_it` |
| #8100 | Two writers mix key and radiance | PASS | Yes (SPIR-V matches source) | `a_second_voxel_cannot_write_a_claimed_slot_until_resolve`, `the_radiance_cache_update_claims_a_slot_and_resolve_releases_it` |
| #8099 | SVGF memory under-billed | PASS | Yes | `bytes_per_pixel_matches_documented_memory_budget` |
| #8094 | Skyrim furniture rule left `Open` | PASS | Yes | `character::profile` table test, bin furniture tests |
| #8104 | `texsetNoSpecular` reads the wrong channel | PARTIAL | Yes (removed) | none specific |
| #8098 | XATR "No Specular" never reaches content | PARTIAL | Yes (removed) | none specific |
| #8095 | Doc splice fails Text-source integrity | PASS | Yes | CI `check-rust-doc-owners.py` (see REG-01) |
| #8093 | Test aborts the lock-order detector | PASS | Yes | the test itself, run under the detector |

## Per-issue notes

Fix commit, fix site and caveats. All closed 2026-12-23 to 2026-12-27.

- **#8117** `61429a120`, `crates/scripting/src/animation_graph.rs`, `byroredux/src/asset_provider/actor_graph.rs`.
- **#8116** `f91fb19b6`, `byroredux/src/scaleform_loading.rs` (`player_info`). The guard can only fail under `BYRO_LOCK_ORDER_CHECK`; CI's lock-order step sets it.
- **#8115** `4450e8ec1`, `animation_graph.rs` (`owners_held_by_a_seat`). Same detector dependency; the helper is called unconditionally by `object_graph_step_system`, so the test reaches it.
- **#8114** `08b716bc7`, `byroredux/src/cell_loader/reference_state.rs` (`without_parked_state`).
- **#8087** `789870fd5` and `919c99ac5`, `byroredux/src/workspace_hygiene_tests.rs`.
- **#8110** `6d740fb9c`, `docs/smoke-tests/lib/fnv_data.sh`, `asset_provider::loose_file_count`. The install on this machine still holds loose meshes, so the view matters here. No gate was run against the engine.
- **#8109** `2742e62bf`, `byroredux/src/systems/script_requests.rs`, `npc_spawn/ai_package.rs`.
- **#8108** `a0fac06c2`, `byroredux/src/cell_loader/leveled_actor.rs`. The corpus test is not listed in `.github/real-data-pins.txt`; the issue is MEDIUM, so the pin rule does not require it.
- **#8061 / #8111** `86e4967ce`, `byroredux/src/hud.rs`. The player's `FalloutPrefs.ini` is still not read (stated in the closing comment).
- **#8107** `15dd5aaac`, `byroredux/src/hud.rs`. The updated m48-5 smoke gates have not been run in the engine (stated at closing).
- **#8103** `938e10c0b`, `crates/renderer/src/mesh/geometry_ssbo.rs`. No real allocation failure was forced on a GPU.
- **#8102** `89ebde6cb`, `crates/renderer/src/vulkan/reflect.rs`.
- **#8100** `f38c59782`, `radiance_cache.glsl`, `radiance_cache_resolve.comp`. Recompiled update, resolve and `triangle.frag` SPIR-V are byte-identical to the checked-in files. Not run on a GPU.
- **#8099** `ba9a6a257`, `crates/renderer/src/vulkan/svgf.rs`.
- **#8094** `9f5ef495f`, `crates/core/src/character/profile.rs`.
- **#8098 / #8104** `3ab9f462f`. `texture_set_ref` on `PlacedRefExtra` and the shader branch are gone. PARTIAL only because a removal left nothing to pin; texture-set delivery through MODS is tracked in #8106.
- **#8095** `35d9cd477`, `cloud_noise/metrics.rs`, `env_translate/sky_weather.rs`.
- **#8093** `12044dac2`, `crates/scripting/src/animation_graph.rs`.

## Step 4: fragile-area guards

| Area | Result |
|---|---|
| GPU struct sizes (`gpu_`) | 84 passed, 1 ignored |
| NIFAL single boundary | `resolve_pbr` 7 passed; `both_spawn_paths_attach_through_the_shared_step` passed |
| Typed particle emitters | passed (bin suite) |
| Collision coverage | `byroredux-nif collision` 196 passed |
| ReSTIR reservoir | `resRadiance` appears only in the two retirement comments |
| Scheduler access, save shape | passed (bin suite) |
| Real-data pin hygiene | `every_real_data_pin_names_an_ignored_test_in_its_lane` passed |
| Real-data pins, full run | `scripts/run-real-data-pins.sh`: all 80 closed-HIGH pins green, exit 0 |

## Findings

### REG-01: A new doc splice in `crafting.rs` left `skill_met`'s doc on `perks_met`
- **Severity**: LOW
- **Dimension**: Text-source integrity (class of #8095, different function)
- **Location**: `byroredux/src/crafting.rs:801-815`
- **Status**: NEW (not a regression of #8095, whose two sites are still correct)
- **Description**: `45fc6fc3a` inserted `perks_met` between `skill_met`'s doc block and its `fn`. `perks_met` now carries "Whether the player's skill meets a recipe's requirement ..." and `skill_met` has no doc. CI caught it on that push (run for `45fc6fc3a`: "Text-source integrity / Check Rust doc comment ownership" failed), but the check covers only each push's change range, so later runs went green with the splice still in place.
- **Evidence**: `python3 scripts/check-rust-doc-owners.py 35d9cd477~1 HEAD` prints ``byroredux/src/crafting.rs:801: `perks_met` picked up documentation from `skill_met` `` (reproduced).
- **Impact**: Wrong documentation on two functions; no runtime effect.
- **Suggested Fix**: Move the three doc lines above `fn skill_met` and give `perks_met` its own one-line doc.

## Not covered

- Older closed fixes (no churn-weighted pass).
- Engine, GPU and smoke-gate runs: runtime confirmation of #8100, #8103, #8107, #8110, #8117.
- `--workspace` test run; only the crates and filters listed above.

Suggested next step: `/audit-publish docs/audits/AUDIT_REGRESSION_2026-12-27.md`
