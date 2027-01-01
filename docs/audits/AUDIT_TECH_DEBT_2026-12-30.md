# Tech-Debt Audit — 2026-12-30

**HEAD**: 286d4574f · **Baseline**: [2026-12-23](AUDIT_TECH_DEBT_2026-12-23.md) (77087f049) · **Audited**: all nine dimensions, delta-first, deep · **Unchanged since baseline (skimmed)**: none

## Executive Summary

**16 LOW findings, 15 new and one regression in the guard from #5284.** No CRITICAL, HIGH or MEDIUM findings. The previous report had 36 findings (2 MEDIUM and 34 LOW). Each count describes its own review window. The difference does not measure fixes.

1. **Restore the blocking checks first.** Pinned workspace Clippy failed with 12 diagnostics. A separate run on the six packages it missed found 13 more in the binary. TD8-01 through TD8-03 cover 23 of those 25 diagnostics. The renderer audit owns the other two. The Rust doc ownership and audit reference checks also failed.
2. **Two passing tests give false confidence.** The CDB test counts definitions outside the directory where calls live. A package test selects the first leaf and never tries the second. TD9-01 and TD9-02 describe how to make each assertion sensitive to the intended change.
3. **The item parser crossed 2,000 production lines.** It is the only non-table file over the threshold. The mesh resolver and perk hook map also grew substantially. The two new blast callers repeat target selection, with no evidence of a divergent fix.

| Dimension | Commits in scope¹ | LOW |
|---|---:|---:|
| 1 Complexity | 93 | 3 |
| 2 Duplication | 46 | 1 |
| 3 Stale documentation | 144 | 3 |
| 4 Audit rot | 22 | 2 |
| 5 Stale markers | 94 | 0 |
| 6 Stubs and placeholders | 94 | 0 |
| 7 Magic numbers | 42 | 2 |
| 8 Dead code and cruft | 94 | 3 |
| 9 Test hygiene | 94 | 2 |

¹ Overlapping path histories in `77087f049..286d4574f`. The exact range includes 150 commits overall, with 315 changed paths under the code roots, 287 of them Rust. Date-filtered logs omit some boundary commits, so both histories are retained. No new workspace crate or manifest change surfaced. The previous report omitted 23 crate directories by path, including UI, where TD8-01 arose.

## Baseline Snapshot

| Measure | Dec 23 | Dec 30 | Change |
|---|---:|---:|---:|
| Marker lines | 43 | 44 | +1 |
| `allow(dead_code)` text matches | 64 | 64 | 0 |
| `unimplemented!` or `todo!()` | 0 | 0 | 0 |
| Rust ignore attributes | 610 | 635 | +25 |
| Files over 2,000 production lines | 1 | 2 | +1 |
| Files over 2,000 total lines, including the production bucket | 102 | 103 | +1 |

The checked-in `prod_loc_self_test` passed before measuring 2,194 Rust paths across `crates/`, `byroredux/` and `tools/`, excluding vendored NifSkope. The production counter removes test items using its maintained gates. Function budgets separately exclude blank and comment-only lines. The shared constants table `crates/renderer/src/shader_constants_data.rs` grew from 3,925 to 3,935 lines and has 684 public constant matches. Keep that data together. The largest production children under material merge and combat are 910 and 572 lines.

**Watch list, 1,900–1,999 production lines**

| File | Lines |
|---|---:|
| `byroredux/src/systems/character.rs` | 1,970 |
| `byroredux/src/app_step.rs` | 1,968 |
| `crates/renderer/src/vulkan/context/build_and_upload_instances.rs` | 1,943 |
| `crates/scripting/src/scene/quest_alias.rs` | 1,933 |
| `crates/renderer/src/vulkan/buffer.rs` | 1,933 |
| `crates/physics/src/world/mod.rs` | 1,906 |

## Top 10 Quick Wins

Short IDs below omit the common date. Effort is per finding.

| Rank | ID | Effort | Action |
|---|---|---|---|
| 1 | TD8-01 | trivial | Remove the first, shadowed AVM2 pool construction. |
| 2 | TD8-02 | trivial | Spell out the explosion flag branch. |
| 3 | TD8-03 | small | Fix the 13 binary diagnostics and lint the binary independently. |
| 4 | TD3-03 | trivial | Return the fog and recipe comments to their tests. |
| 5 | TD4-01 | small | Repair the material paths and reconcile guard names with the renderer fix. |
| 6 | TD9-01 | small | Count CDB calls across the merge children. |
| 7 | TD9-02 | trivial | Exercise a standalone casting leaf. |
| 8 | TD4-02 | trivial | Route item wear before the ECS fallback. |
| 9 | TD3-02 | trivial | Document the accepted idle marker targets. |
| 10 | TD3-01 | small | Update engine links, comments and diagnostics after the merge split. |

## Top 5 Medium Investments

Three findings warrant medium effort. The remaining consolidations fit within small changes.

1. **TD1-01** — isolate object modifications and their tests from the item parser.
2. **TD1-02** — give the nine texture roles one named representation and preserve precedence.
3. **TD1-03** — make hook coverage explicit for each calculation and dialect.

## Findings

Confidence is high for the measured changes, diagnostics, and control flow below. Potential future failures describe maintenance risk. No runtime defect or elapsed-time penalty is inferred from a size, duplication or coverage finding.

### TD1-2026-12-30-01: The item record parser crossed 2,000 production lines
- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `crates/plugin/src/esm/records/items.rs:525–874,1338–1510`
- **Status**: NEW
- **Age**: 82d2f72d1, 2026-12-30
- **Effort**: medium
- **Confidence**: High
- **Description**: Six changes took the parent from 1,943 to 2,029 production lines. It combines the common item model with a distinct object modification model, its property decoder and per-game layouts.
- **Evidence**: The last change took the count from 1,990 to 2,029. `parse_weap` alone has 222 code lines. `parse_omod` returns `ObjectModRecord` and uses `omod_data_tail`, `starfield_omod_head`, `SummedEdit` and local property constants. Its tests cluster at lines 2848–2991. All five OMOD tests passed.
- **Impact**: Weapon and crafting changes require review in the same 3,920-line file.
- **Related**: #8142, #8062 as split precedent
- **Suggested Fix**: Move the OMOD model, decoders and tests into an `items/omod.rs` child. Re-export the existing public names and keep common item parsing in the parent.

### TD1-2026-12-30-02: Mesh path resolution now maintains two positional maps for nine texture roles
- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `byroredux/src/cell_loader/spawn/mesh_instance.rs:76–516`
- **Status**: NEW
- **Age**: c1422be1a, 2026-12-29
- **Effort**: medium
- **Confidence**: High
- **Description**: The resolver grew from 221 to 276 code lines across the window. Shape lookup, interning and the policy for choosing between three sources now share the per-mesh closure.
- **Evidence**: Lines 252–292 build an ordered array from diffuse through wrinkle and use a second match to translate roles to indices 0–8. Lines 293–315 and 331–490 choose overlay, alternate texture or original material. The adjacent code already uses named texture fields.
- **Impact**: Reordering one list can silently assign paths to other roles. No present swap was established.
- **Related**: #8106. ESM-2026-12-30-D2-01 covers decoding before this step.
- **Suggested Fix**: Extract the shape lookup and interning into a helper returning named optional texture roles. Keep the precedence and provenance decisions together, with tests for a missing role and an overlay conflict.

### TD1-2026-12-30-03: The perk hook map doubled and still defaults every omitted pair to None
- **Severity**: LOW
- **Dimension**: 1 Complexity
- **Location**: `crates/scripting/src/perk_entry_points.rs:397–469`
- **Status**: NEW
- **Age**: b4248f653 through 9e6d634d7, 2026-12-28 to 2026-12-30
- **Effort**: medium
- **Confidence**: High
- **Description**: `PerkCalculation::hook` grew from 33 to 68 match arms including the fallback. The dialect catalog separately maps indices to hook metadata.
- **Evidence**: The 67 positive cases return constants. The wildcard returns `None`, which makes `compose_calculation` return its base. `perk_entry_points/tests.rs:1458–1516` checks catalog constants, names and composer sites. Those checks do not enumerate all calculation-to-dialect pairs.
- **Impact**: A new calculation can compile without a mapping and behave like an unsupported dialect. No missing shipped mapping was established.
- **Related**: #6657, #8139, #8142
- **Suggested Fix**: Use an exhaustive calculation match returning a row with one optional hook per dialect. Check supported pairs against the catalog and keep deliberate absences explicit.

### TD2-2026-12-30-01: Meltdown and projectiles duplicate blast target selection and hit queuing
- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/combat/damage.rs:72–110`, `byroredux/src/systems/projectiles.rs:671–707`
- **Status**: NEW
- **Age**: d41280b3f and f486d4b33, 2026-12-30
- **Effort**: small
- **Confidence**: High
- **Description**: Both paths independently add the player to living actors, skip dead or unpositioned targets, calculate positive hits and construct the same trap event.
- **Evidence**: The inbound trace for `mines::blast_damage` reaches both paths and the mine detonation. Both new callers collect hits before taking `PendingTrapHits`, then set `physical` to `None` and the same three flags to false. Meltdown additionally excludes the victim. The mine at `systems/mines.rs:339–348` uses a separate queue.
- **Impact**: An eligibility or event-field change needs two edits. The differences in excluded victims and radius policy are intentional.
- **Related**: #8141, #8143
- **Suggested Fix**: Add a shared blast-hit helper beside `blast_damage` taking center, radii, damage, source and an optional excluded victim. Leave perk composition and mine story handling at their respective callers.

### TD3-2026-12-30-01: Engine references still direct readers to the retired material merge file
- **Severity**: LOW
- **Dimension**: 3 Stale documentation
- **Location**: `docs/engine/nifal.md:100,778,935,1111`, `docs/engine/pipeline-overview.md:107`, `docs/engine/asset-pipeline.md:275`
- **Status**: NEW
- **Age**: 0a0bab8d3, 2026-12-29
- **Effort**: small
- **Confidence**: High
- **Kind**: doc-rot
- **Description**: The split left six references across three engine documents, including a broken link. The validator reported four, missing the qualified name and the Markdown link.
- **Evidence**: `merge_external_material` is in `byroredux/src/asset_provider/material/merge/mod.rs:308`. The other entry points are in `bgsm.rs:449`, `bgem.rs:20` and `cdb.rs:43` in that directory. Seven Rust lines also carry the old path in `crates/sfmaterial/src/lib.rs:52`, `crates/core/src/ecs/components/material.rs:932` and under `byroredux/src/` in `asset_provider/texture.rs:1719`, `asset_provider/tests/bgsm_merge.rs:3344`, `memory_report/dead_textures.rs:34`, `material_translate/core.rs:294` and `material_flags.rs:288`.
- **Impact**: Readers following the link or a diagnostic cannot find the merge policy. The skill references below are a separate set of files.
- **Related**: #8062, TD4-2026-12-30-01
- **Suggested Fix**: Point each citation at the relevant child or the directory for multi-file descriptions. Verify links and qualified names alongside the validator.

### TD3-2026-12-30-02: The NPC package guide still classifies UseIdleMarker as unavailable
- **Severity**: LOW
- **Dimension**: 3 Stale documentation
- **Location**: `docs/engine/npc-spawn-ai-packages.md:194–198`, `.claude/commands/audit-ai/SKILL.md:32`
- **Status**: NEW
- **Age**: 56e077c85, 2026-12-30
- **Effort**: trivial
- **Confidence**: High
- **Kind**: doc-rot
- **Description**: The guide calls the leaf `no-runtime` and the AI checklist describes it as unbuilt.
- **Evidence**: `byroredux/src/npc_spawn/ai_package/tree.rs:407–415` constructs `AmbientBehavior::Eat` for a specific or linked reference. Other target types return `UnresolvedInput`. The test at lines 889–898 selects the specific-reference case.
- **Impact**: The guide predicts the wrong decision for a supported input. This is a claim about leaf selection only.
- **Related**: AIP-TREE-004
- **Suggested Fix**: Document the accepted targets, the Eat behavior and the decline case in both places. Keep animation and live-game acceptance separate.

### TD3-2026-12-30-03: Two new tests inherited the preceding contracts for different assertions
- **Severity**: LOW
- **Dimension**: 3 Stale documentation
- **Location**: `byroredux/src/fog.rs:2867–2876`, `byroredux/src/menuxml_recipe.rs:444–459`
- **Status**: NEW
- **Age**: 7f192a94b, 2026-12-27 and 915d3b077, 2026-12-28
- **Effort**: trivial
- **Confidence**: High
- **Kind**: doc-rot
- **Description**: The power-one equivalence comment labels a toggle test using 0.25. The blocked-recipe detail comment labels a quantity stepping test.
- **Evidence**: `python3 scripts/check-rust-doc-owners.py 77087f049 HEAD` exited 1. The first intended owner is `unit_fog_power_keeps_the_linear_fit`, the other is `a_blocked_recipe_shows_its_reason_materials_and_result`. The narrower workspace doc-splice guard passed.
- **Impact**: The audited range fails the ownership check and the comments misstate both tests' coverage.
- **Related**: The third diagnostic in `crafting.rs:806` is already #8127. #7501 introduced the range check.
- **Suggested Fix**: Move each block back above its original test. Run the same range check and track the independent crafting diagnostic separately.

### TD4-2026-12-30-01: Five audit skills cite the removed material file and four still name missing guards
- **Severity**: LOW
- **Dimension**: 4 Audit rot
- **Location**: `.claude/commands/audit-fo4/SKILL.md:56–60`, `audit-nifal/SKILL.md:90,171,180`, `audit-parsers/SKILL.md:15–16,95–98`, `audit-starfield/SKILL.md:57–66,102–104`, `audit-tech-debt/SKILL.md:108` under `.claude/commands/`
- **Status**: NEW
- **Age**: 0a0bab8d3, 2026-12-29
- **Effort**: small
- **Confidence**: High
- **Kind**: doc-rot
- **Description**: Eleven skill paths point to the former file, including brace expansions. The tech-debt watch list still points at the 1,983-line parent.
- **Evidence**: `_audit-validate.sh` exited 1. Its ten unresolved names all appear in the baseline file at lines 1975, 2013, 2146, 2171, 2232, 2336, 2362, 2539, 2549 and 2586. Nine are test functions and one is a test module. `merge_bgsm_arm_stays_within_its_size_pin` is one of the lost citations.
- **Impact**: Path-scoped deltas miss the new children. A missing guard can be mistaken for current coverage.
- **Related**: #8062, TD3-2026-12-30-01. REN-2026-12-30-D6-03 owns restoration of the deleted tests.
- **Suggested Fix**: Scope the skills to `byroredux/src/asset_provider/material/merge/` or the relevant child. Reconcile names with the restored tests and rerun the validator.

### TD4-2026-12-30-02: The item wear module routes only to the ECS catch-all
- **Severity**: LOW
- **Dimension**: 4 Audit rot
- **Location**: `.claude/commands/_audit-owners.md:5,290–292,414`, `byroredux/src/item_condition.rs:1–11,54–82,258–332`
- **Status**: NEW
- **Age**: 202f47e7b, 2026-12-30
- **Effort**: trivial
- **Confidence**: High
- **Kind**: doc-rot
- **Description**: The map requires a routing entry for new modules over 300 lines. The 713-line item-condition module has none.
- **Evidence**: The validator explicitly listed `byroredux/src/item_condition`. Its first matching prefix is `byroredux/src/` at line 414. The sibling inventory entry names gameplay and character. This module handles item wear, perk effects, donor consumption and field repair.
- **Impact**: An incremental review using the map can miss the gameplay and character owners.
- **Related**: #8147, #8157. CONC-2026-12-30-D3-01 covers a separate lock-order issue.
- **Suggested Fix**: Add a specific row before the fallback using the inventory owners and the Fallout title coverage as appropriate. Verify the routing advisory clears.

### TD7-2026-12-30-01: Skill books repeat the Fallout skill form range
- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/plugin/src/esm/records/items.rs:1955–1961`, `crates/plugin/src/esm/records/index.rs:1395–1418`
- **Status**: NEW
- **Age**: 46bd3bcf5, 2026-12-30
- **Effort**: small
- **Confidence**: High
- **Description**: The book parser independently defines the extent and base of the skill block already used in actor-value resolution.
- **Evidence**: The book maps 0 through 13 to `0x4B0 + skill`. Actor-value indices 32 through 45 map to the same base after subtracting 32. Only the resolver checks that the form exists in the loaded index. The book test covers skill 9 and the sentinel.
- **Impact**: A layout correction needs two edits. The current arithmetic agrees.
- **Related**: #8146
- **Suggested Fix**: Share a pure skill-offset conversion or block constants in the records module. Keep the existence check in the resolver and test both endpoints plus the sentinel.

### TD7-2026-12-30-02: The ammunition reader hardcodes the end of the optional percentage
- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/plugin/src/esm/records/items.rs:1118,1193–1208`
- **Status**: NEW
- **Age**: efefaf67e, 2026-12-30
- **Effort**: trivial
- **Confidence**: High
- **Description**: The reader encodes the same layout in its cursor steps and in a total-length check of 20 bytes.
- **Evidence**: Four four-byte reads advance to the percentage. `casing_chance` starts at zero and `SubReader::f32_or_default` in `crates/plugin/src/esm/sub_reader.rs:353` already supplies zero for a missing word. The full-length casing test passed.
- **Impact**: A layout edit could leave a stale length gate. No incorrect value or overflow was observed.
- **Related**: #8148, #3715 covers remapping
- **Suggested Fix**: Assign only on a successful `r.f32()` read (see `sub_reader.rs:243`). This also preserves any earlier value if a second DAT2 is short. Add a short-body test confirming the initial zero fallback.

### TD8-2026-12-30-01: The AVM2 adapter builds its namespace and multiname pools twice
- **Severity**: LOW
- **Dimension**: 8 Dead code and cruft
- **Location**: `crates/ui/src/avm2_host.rs:1003–1022,1037–1056,1082–1108`
- **Status**: NEW
- **Age**: 7c895282a, 2026-12-29
- **Effort**: trivial
- **Confidence**: High
- **Description**: `build_adapter_pools` initializes two namespaces and nine multinames twice. The second set shadows all nine indices before any use.
- **Evidence**: Pinned Clippy reports unused variables at 1011 and 1015–1022 for `external_interface`, `call`, `apply`, `unshift`, `code_object`, `on_create`, `install_helper`, `add_callback` and `ready_helper`. The returned `AdapterPools` and `AdapterNames` use the second bindings.
- **Impact**: The workspace lint gate fails. The first construction contributes no entries to the result.
- **Related**: #6668. #6952 concerned the earlier builder split.
- **Suggested Fix**: Remove the first pool construction. Keep the intervening destroy and root strings, and retain the extension entries on the second pool. Run the generated-adapter tests.

### TD8-2026-12-30-02: Projectile flag selection fails the blocking Clippy lane
- **Severity**: LOW
- **Dimension**: 8 Dead code and cruft
- **Location**: `crates/plugin/src/esm/records/misc/effects.rs:190–195`
- **Status**: NEW
- **Age**: f486d4b33, 2026-12-30
- **Effort**: trivial
- **Confidence**: High
- **Description**: `explosion_form` expresses the flag branch as a boolean followed by `then_some` and `unwrap_or`.
- **Evidence**: Clippy 1.100 reports `clippy::obfuscated_if_else` at line 194 under `-D warnings`. Both workspace invocations reject the plugin library.
- **Impact**: The library failure prevents the workspace invocation from linting scripting, game detection and their dependants.
- **Related**: #8143
- **Suggested Fix**: Use an explicit branch returning the explosion form when bit 1 is set and zero otherwise. Retain the cases for stale links with the flag off.

### TD8-2026-12-30-03: Thirteen binary lint errors are hidden behind library failures
- **Severity**: LOW
- **Dimension**: 8 Dead code and cruft
- **Location**: `byroredux/src/asset_provider/material/merge/bgsm.rs:5`, `byroredux/src/asset_provider/material/merge/bgem.rs:5`, `byroredux/src/material_translate/mod.rs:149–150`, `byroredux/src/combat/weapon_handling.rs:40,200`, `byroredux/src/env_translate/zone_profile.rs:93`, `byroredux/src/env_translate/sky_weather.rs:400–402,620`, `byroredux/src/item_condition.rs:156,276`, `byroredux/src/scene/world_setup.rs:635`, `byroredux/src/systems/projectiles.rs:284`
- **Status**: NEW
- **Age**: 831c408b0, 2026-12-28, 0a0bab8d3, 2026-12-29, 202f47e7b, 82d2f72d1 and f486d4b33, 2026-12-30
- **Effort**: small
- **Confidence**: High
- **Description**: A targeted binary lint exposed additional diagnostics that the workspace invocation never reached. The merge modules mix `//!` and `///` in their headers. The BGSM arm imports the mirror constants directly, leaving their public imports in the parent translation module used only by tests.
- **Evidence**: `cargo clippy -p byroredux --no-deps -- -D warnings` exited 101. The two merge files each trigger `empty_line_after_doc_comments`. The translation module triggers `unused_imports`. Weapon handling triggers `dead_code` and `field_reassign_with_default`. The zone table triggers `redundant_static_lifetimes`. Sky weather triggers `manual_option_zip` and two `needless_borrow` errors. World setup adds a third `needless_borrow`. Item condition has two `explicit_auto_deref` errors. `thrown_shot` triggers `too_many_arguments` (8/7).
- **Impact**: Fixing the three failing libraries alone would still leave the default binary lint red. The dead spread conversion constant is checked only by a test at line 480. The gameplay model owns the conversion in `crates/core/src/character/gun_spread.rs:68`.
- **Related**: TD8-2026-12-30-01 and -02, REN-2026-12-30-D5-01. #8090 covers the advisory test lane.
- **Suggested Fix**: Finish the module docs with `//!`, scope mirror imports to tests and exercise the model's conversion directly. Apply the initialization, lifetime, zip and borrow simplifications. Group the throw origin and direction or document why the call boundary needs all eight parameters.

### TD9-2026-12-30-01: The CDB single-call guard passes by counting two declarations
- **Severity**: LOW
- **Dimension**: 9 Test hygiene
- **Location**: `byroredux/src/asset_provider/tests/starfield_mat.rs:697–722`, `byroredux/src/asset_provider/material/cdb.rs:295,471`, `byroredux/src/asset_provider/material/merge/mod.rs:118–147`
- **Status**: Regression of #5284 (guard only)
- **Age**: 0a0bab8d3, 2026-12-29
- **Effort**: small
- **Confidence**: High
- **Kind**: test-gap
- **Description**: `the_cdb_resolve_tail_has_one_home` now scans `../material/cdb.rs`. After `strip_test_modules`, both remaining matches are function definitions. The merge callers are outside that input.
- **Evidence**: The test passed. The strings `lookup_cdb_material(` and `apply_cdb_pbr_fallback(material` match declarations at lines 295 and 471. The actual calls are at `merge/mod.rs:127,145`. The extra lookup at `cdb.rs:760` belongs to the test module starting at 512. The previous guard in c961653f4 scanned the then-current merge implementation.
- **Impact**: Adding a second resolve tail in a sidecar arm would leave both counts at one. The current production calls remain centralized.
- **Related**: Regression in the guard from #5284. `.claude/issues/6686/CLASSIFICATION.md:131` identifies the single-home property. This test survived the split. REN-2026-12-30-D6-03 covers the deleted tests.
- **Suggested Fix**: Scan production text across the merge directory and count call expressions only. Check that both occur inside `resolve_through_cdb`, and that a fixture with an extra call in another child fails.

### TD9-2026-12-30-02: The combined package test returns before it tries UseMagic
- **Severity**: LOW
- **Dimension**: 9 Test hygiene
- **Location**: `byroredux/src/npc_spawn/ai_package/tree.rs:75–106,407–465,889–898`
- **Status**: NEW
- **Age**: 56e077c85, 2026-12-30
- **Effort**: trivial
- **Confidence**: High
- **Kind**: test-gap
- **Description**: The test says both new leaves should install. Its valid `UseIdleMarker` comes first, and the final assertion requires the Eat behavior.
- **Evidence**: `leaf_order` preserves their order and `tree_decision` returns on the first success. The named `force_greet_needs_modelled_conditions_and_the_player_and_other_leaves_are_named` test passed. The only Rust test fixture containing the `UseMagic` leaf name puts it after that successful marker.
- **Impact**: Removing the `UseMagic` arm would leave this assertion green. No inference about the correctness of live casting is needed.
- **Related**: AIP-CAST-003. TD3-2026-12-30-02 concerns the documentation for the first leaf.
- **Suggested Fix**: Keep the ordering case. Add an isolated `UseMagic` leaf and assert the `Cast` variant and decoded inputs, plus a decline case with no target.

## Verification and limits

I reviewed each dimension synchronously in the shared checkout. Graph searches, call traces and snippets directed the code review. The counts, literal searches, history and source comparisons use the checkout at the recorded HEAD. The retained `/tmp/audit/tech-debt/` directory contains the nine dimension notes, date and revision logs, issue searches, measurements and test output.

### Blocking and advisory checks

- **Blocking Clippy failed, exit 101.** Rust 1.100.0, offline, `cargo clippy --workspace --keep-going -- -D warnings`. Nine UI and one plugin diagnostic are above. The two undocumented unsafe blocks in `crates/renderer/src/vulkan/context/init_stages.rs:568` and `crates/renderer/src/vulkan/context/resize.rs:526` also failed the renderer-only lint. REN-2026-12-30-D5-01 owns them.
- **Six packages missed by the workspace run** were checked individually with `cargo clippy -p <package> --no-deps -- -D warnings`. The scripting, debug-server and game-detect libraries, `byro-detect` and `byro-launcher` passed. The binary produced TD8-03. The total of 25 combines the 12 from the workspace command and these 13 distinct diagnostics.
- **Advisory Clippy also failed.** The workspace `--all-targets --keep-going` run exposed at least two more sites in the lane tracked by #8090. They are `manual_range_contains` at `crates/renderer/src/vulkan/cloud_noise/generate.rs:282` and `approx_constant` at `crates/core/src/format.rs:76`. Library failures limit downstream visibility. The nightly cognitive-complexity pass stopped at the renderer. The function and nesting review used a heuristic screen of changed code with individual body checks. It was not a complete complexity census.
- **Unused dependencies passed.** `cargo machete --with-metadata` reported none. Its generated, previously absent `third_party/ruffle/Cargo.lock` was moved to scratch as `machete-generated-ruffle.lock`. No tracked lockfile or manifest changed. Neither the 64 dead-code allowance text matches nor the broader cruft search showed a line added or removed in this range. Unchanged public APIs were sampled.
- **Two documentation checks failed, exit 1 each.** The range-based Rust doc check found the two TD3-03 cases plus #8127. `SKIP_ISSUE_STATE_CHECK=1 .claude/commands/_audit-validate.sh` checked 6,166 references across 161 files, reported 15 stale paths (11 skill, four engine), 41 basename advisories and one ownership advisory, then failed on ten absent skill symbols. It stopped before later advisory passes on engine symbols and guard locations. I separately checked the issue cues against the shared snapshot and GitHub. The #7449 callouts overlap #8082. The same update should include #7459 and #7460 at `.claude/commands/audit-speedtree/SKILL.md:98–99,247–248`. Both closed on Dec 29. I found no evidence that these references misled a completed audit.
- **Historical trace check.** Of 44 reports crossing the 90-day threshold since the baseline (Sep 24–30), 27 standard HIGH or CRITICAL rows traced to 26 distinct issues. FO3-D2-01 cross-references FNV-2026-09-29-D2-01 (#5005), and RT-2 matches #5123. Older vintages and nonstandard layouts were not exhaustively reconciled. No issue state was inferred from an absent pre-publication record.

### Selected test runs

Counts are per invocation and may overlap. All executed tests in these selections passed. Cargo used the repository `target/` with two build jobs. No private target, full workspace test run, engine, GPU capture or ignored game-data run was used.

| Log in scratch | Passed | Coverage and exclusions |
|---|---:|---|
| `guard-bin.log` | 75 | Workspace hygiene, compiled sources, reason and ignore guards, examples, dependencies, docs, schedule, live load and size pins. README and ROADMAP at their 600 and 800 line caps. |
| `guard-extra.log` | 54 | Scripted locks, system access, stable form ID catalog, sidecar field ledger and item condition. |
| `guard-renderer.log` | 95 | Descriptor and barrier helpers, shared BLAS construction, layout, shader constants and function budgets. |
| `layout-pins.log`, `static-pins.log` | 8, 1 | Material size claims and kinds, water and static mesh packing. |
| `lines.log` | 6 | Core stale line references with `inspect`. |
| `guard-items.log`, `projectile-tests.log` | 69, 8 | Plugin item readers and projectile cases. One installed-master case ignored. |
| `perk.log`, `ui-tests.log` | 83, 3 | Perk entry points and generated adapters. |
| `guard-new.log`, `guard-skips.log` | 4, 1 | Both blast paths, both TD9 guards and the #7532 strict-skip check. |
| `golden.log` | 5 | Current invocation and manifest checks. Three image comparisons ignored. Cube and combustion baselines changed in 7a215c85f. Pixel accuracy remains unverified. |

### Other checks and deduplication

- **Markers and stubs.** 21 XXXX, 18 HACK, three upstream FIXME and one documented TBD account for 43 lines. The new TODO about `place` at `byroredux/src/npc_spawn/ai_package/tree.rs:465` is from 56e077c85 on Dec 30 and cites no closed issue. It falls within the 30-day grace period. The shader search was empty and the triangle shader retained its MIT notice and Burley credit. All six matching “not …” panics are test-only. The 66 stub-comment hits added one AO placeholder. The native greeting and platform import retain their single purposes. Sampled command and record wiring yielded no new shipped stub.
- **Constants and duplication.** I compared siblings in the changed parser, loader, systems and Vulkan families. The NIF block delta introduced no executable version gate. All eight added shader defines are generated. The six-iteration water fallback uses local tables with loop and amplitude pins. `Vertex` and `GpuWaterParams` still assert 104 and 400 bytes respectively. No new shader lockstep mismatch was established. REN-2026-12-30-D4-01 and SCR-2026-12-30-D5-02 cover the separate SSAO and dialogue behavior.
- **Ignores and features.** All 25 additions were accounted for, with no removals. Sixteen cover real perk data, six other game-data cases, two UI cases and one Cornell rendering case. The reason filter left 53 rows for review. The two HUD guards for closed HIGH #8107 are listed at `.github/real-data-pins.txt:112–113`. No new unlisted closed HIGH or CRITICAL guard was established. I compared manifests, feature unification via `cargo tree` and CI lanes including `inspect`, `save`, `test-support`, `recon`, profiling and no-default builds. This was a configuration check. I did not run the full feature matrix.
- **Deduplication.** I checked previous reports, the suite snapshot of 208 open issues, 500 closed tech-debt issues, 92 recent closures, targeted closed-title searches and the shared suite IDs. The renderer owns the 18 lost merge tests. TD3-01, TD4-01 and TD9-01 respectively cover engine references, audit instructions and a surviving test. ESM owns wire decoding and record status, and concurrency owns the item wear lock order. The coverage conclusions are limited to the inspected changes and cited guards.

## Deferred

- **VATS Phases 0 and 1** — `crates/core/src/character/vats.rs:636` explicitly awaits Fallout 3 and New Vegas reference captures under open #6644 and #6645.
- **Natural movement Phase 2** — #7438 tracks gait and transition producers. The twelve existing allowances are already covered by #8088.

Neither item is counted again. No issue was created. The optional publication command is `/audit-publish docs/audits/AUDIT_TECH_DEBT_2026-12-30.md`.
