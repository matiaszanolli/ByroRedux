**HEAD**: 286d4574f · **Baseline**: [2026-12-07](AUDIT_NIFAL_2026-12-07.md) (`325a9f05f`) · **Audited**: 1, 3 (light producers), 4, 6, 7, 8, 9 · **Unchanged since baseline (skimmed)**: 2, 3 (skin and NIF light extractors), 5

# NIFAL translation audit — 2026-12-30

## Executive summary

**Five new findings — 0 CRITICAL, 1 HIGH, 0 MEDIUM, 4 LOW.** The highest priority is a stale roughness value when a legacy material gains an environment mask and keeps its diffuse path. A direct call to the production translator returned **0.80** where the classifier on the final roles returned **0.55**. This crosses the 0.60 reflection threshold. The discrepancy is reproducible at the translation boundary. Its frequency in shipped content remains unknown.

The other findings cover a second ESM light constructor, two outdated descriptions of live behavior and a Fallout 4 coverage check that accepts every possible upward change. **New findings by invariant** total two `single-boundary`, zero `no-fabrication`, zero `no-leak` and zero `no-render-time-fallback`. The three `harness-gap` items include two documentation discrepancies. Counts exclude findings owned by other suite reports.

| Category in [NIFAL §2](../engine/nifal.md#2-per-category-leak-inventory-2026-05-28) | Status | Result |
|---|---|---|
| Materials | Pending | 01 affects canonical output. 02 affects the documented post-translation mask rule. |
| Mesh water | Triaged | Shared attachment checked. Exterior owns water semantics. |
| Participating media | Converged | Seven beam converters match the declared list. Fog-token tests passed. |
| Geometry / transform | Converged | Placed-root policy shared across sync and streaming. |
| Skinning | Converged | Both paths reach the same binding helper. Real SSE indices checked. |
| Lights | Pending | 03 duplicates a producer with equivalent arguments today. |
| Nodes and mesh passthroughs | Triaged | Loose hierarchy and flat placement retain different structures by design. |
| Particles | Converged | Shared authored overlay. Curve limitations remain. |
| Collision | Converged | Dispatched shape types covered. Unsupported physics remains explicit. |
| Animation / controllers | Converged | NIF and HKX conversion guards passed. 04 corrects the consumer inventory. |
| Shader flags / texture roles / effects | Pending | Renderer owns the repeated conductor tint. Alternate roles also feed 01. |
| Completeness | Triaged | All eight rows passed. 05 limits what the FO4 row proves. |

## Per-category tier matrix

A pass refers to the paths checked in this delta. Failures attributed to another report appear for accuracy and carry no additional NIFAL ID. N/A indicates a structural exception, a check outside this audit or a test-only row.

| Category and boundary | single-boundary | no-fabrication | no-leak | no-render-time-fallback |
|---|---|---|---|---|
| Material — `translate_material` / `translate_material_with_provenance` | **Fail 01** | Pass | Pass | Pass |
| Mesh water — `attach_mesh_water` | Pass | N/A | N/A | N/A |
| Media — `CachedNifImport::beam_volumes`, `fog_volume_from_mesh` | Pass | N/A | Pass | Pass |
| Geometry — `prepare_placed_model_scene`, `sanitize_rotation`, `compose_transforms` | Pass | Pass | Pass | Pass |
| Skinning — `attach_nif_skin_binding` | Pass | Pass | Pass | Pass |
| Lights — `spawn_nif_lights`, `esm_light_source` | **Fail 03** | Pass | Pass | Pass |
| Nodes — loose hierarchy / flat `attach_mesh_components` | N/A | Pass | Pass | Pass |
| Particles — `apply_emitter_overlays` | Pass | Pass | Pass | Pass |
| Collision — `resolve_shape_inner`, `extract_ragdoll`, `havok_motion_type` | Pass | Pass | Pass | Pass |
| Animation — `convert_nif_clip`, `convert_hkx_clip` | Pass | Pass | Pass | Pass |
| Flags / effects — `slot_to_role`, `merge_external_material`, `merge_bgsm_arm`, `apply_cdb_material` | **Fail REN-2026-12-30-D6-01** | Pass | Pass | Pass |
| Completeness — `cross_game_translation_completeness` | N/A | N/A | N/A | N/A |

## Findings

### NIFAL-2026-12-30-01: Adding an environment mask without changing the diffuse path leaves stale roughness

- **Severity**: HIGH
- **Dimension**: Material
- **Tier Violated**: `single-boundary`
- **Game Affected**: Legacy kind-0, keyword-classified materials, including the FO3/FNV alternate-texture route. Shipped occurrence unverified.
- **Location**: `byroredux/src/material_translate/core.rs:90-108,257-268`, `byroredux/src/cell_loader/spawn/mesh_instance.rs:252-308,330-336,455-460,1250-1255`
- **Status**: NEW
- **Description**: The canonical translator trusts both import-time PBR overrides unless the original diffuse path was present and changed. The classifier also depends on mask presence. Commit `c1422be1a` added another way to change that input independently. The same resolved roles can now produce different canonical roughness depending on when the mask became available.
- **Evidence**: `crates/nif/src/import/material/mod.rs:1420-1445,1564-1575` classifies the original paths and records finite overrides. `crates/plugin/src/esm/cell/support.rs:787-805` maps TX00 and legacy TX02 independently. For a matched shape, `resolve_effective` can retain the diffuse path while adding the TXST mask. The guard at `byroredux/src/material_translate/core.rs:90-94` skips recomputation. `crates/core/src/ecs/components/material.rs:1382-1401,1529-1571` caps masked roughness but only replaces NaNs in `resolve_pbr`. The normal-alpha adjustment at `byroredux/src/material_translate/normal_alpha_spec.rs:124-135` requires environment scale ≤ 0.3 for its roughness change.
- **Reproduction**: Call the production `translate_material` with an unmasked typewriter base, normal map, kind 0, scale 1, glossiness 70, unauthored specular, classifier-derived overrides and no authored BGSM or database scalars. Keep `source_base_color` equal to the resolved base. With no mask, both outputs are 0.80. Add only `textures.environment_mask` in `ResolvedPaths` and the output stays 0.80, while `classify_pbr_keyword` on those final inputs returns 0.55. The changed-base masked control returned 0.55. The existing test at `byroredux/src/material_translate/overlay_pbr_divergence_tests.rs:62-107` always changes metal-wall diffuse to typewriter diffuse. See `/tmp/audit/nifal/mask-probe.md` and `mask-proof.log`.
- **Impact**: A masked surface that otherwise qualifies for traced reflections can miss the roughness gate in `crates/renderer/shaders/triangle.frag:3301-3312`. The shader also checks metalness or an explicit environment. An exterior sky probe can still contribute. The HIGH floor applies to the wrong canonical `Material` value.
- **Confidence**: High for the synthetic boundary result. The probe starts with an imported material and resolved roles. In a separate sample, all 100 FO3 and 757 FNV TX02 entries also supplied TX00. Equality with each original base was not established. The suite also found an upstream MODS decoding problem. No vanilla affected count or rendered artifact is claimed.
- **Related**: #4229 covered diffuse divergence and #6816 covered mask forwarding once recomputation runs. ESM-2026-12-30-D2-01 owns decoding. ECS-2026-12-30-D8-01 owns the No Specular flag.
- **Suggested Fix**: Include a change in effective legacy mask presence in the recomputation decision and retain the existing scalar-provenance exclusions. Add same-base masked and unmasked fixtures alongside the current changed-base case.

### NIFAL-2026-12-30-02: The legacy mask documentation still excludes a separate height map

- **Severity**: LOW
- **Dimension**: Material
- **Tier Violated**: `harness-gap` (documentation)
- **Game Affected**: FO3, FNV
- **Location**: `docs/engine/nifal.md:1036-1041`, `docs/engine/material-abstraction.md:242-248`, `crates/nif/examples/env_mask_census.rs:221-222`
- **Status**: NEW
- **Description**: All three references still describe the old height-map exclusion. The current rule reserves normal alpha only when that channel itself stores height.
- **Evidence**: `216e62224` changed `byroredux/src/legacy_mask.rs:330-345`. At lines 769-787 the test sets height handle 9, asserts eligibility, then sets `parallax_height_in_alpha` and asserts rejection. It passed. [Reference lighting, rev 79](../prd/reference-lighting.md) lines 1055-1072 records the decision and the earlier 63 FNV / 60 FO3 census. Those counts are historical.
- **Impact**: A maintainer following the checklist could restore an obsolete exclusion or misinterpret the census.
- **Confidence**: High for the mismatch. No new census of height-mapped shapes.
- **Related**: #6595, RLT-IBL-012. The December 7 report predates the change to eligibility.
- **Suggested Fix**: Describe the distinction between a separate height texture and height stored in normal alpha in both guides and the census comment.

### NIFAL-2026-12-30-03: Meshed LIGH fallback builds the same canonical light a second way

- **Severity**: LOW
- **Dimension**: Skinning/Lights
- **Tier Violated**: `single-boundary`
- **Game Affected**: All games using an ESM lamp model with no spawned NIF light
- **Location**: `byroredux/src/light_translate.rs:130-146`, `byroredux/src/cell_loader/references/synth_child.rs:939-977`, `byroredux/src/cell_loader/spawn/mesh_instance.rs:1403-1450,1839-1845`
- **Status**: NEW
- **Description**: The held torch and model-free or FX light use `esm_light_source`. The first mesh fallback still assembles the same eight constructor arguments across two files.
- **Evidence**: After `9e2b0f7d4`, `held_torch.rs:95` and `cell_loader/references/synth_child.rs:334` call the helper. For the meshed route, `synth_child` derives cone, shadow flags and falloff separately. When `spawned_nif_lights == 0 && count == 0`, `mesh_instance` adds radius, colour and flags and calls `LightSource::from_legacy_world_units` directly. The passing falloff guard requires exactly one such local call. Choosing the AttachLight entity is a separate placement decision.
- **Impact**: A future field or policy change can affect torches and unmeshed lights while missing lamps. The current values agree.
- **Confidence**: High for duplicate construction. No divergent lighting output observed.
- **Related**: #5740, #7907 and #4514. The actual NiLight producer in `byroredux/src/cell_loader/spawn.rs:1449` has a different input.
- **Suggested Fix**: Supply the helper-built ESM light to the fallback. Keep the anchor and animation companion local and pin the resulting light fields in the guard.

### NIFAL-2026-12-30-04: The animation inventory still says morph weights have no GPU consumer

- **Severity**: LOW
- **Dimension**: Animation
- **Tier Violated**: `harness-gap` (documentation)
- **Game Affected**: Any supported title with a skinned entity carrying matching morph targets and animated weights
- **Location**: `docs/engine/nifal.md:610-615`, `.claude/commands/audit-nifal/SKILL.md:166,199`
- **Status**: NEW
- **Description**: The spec acknowledges the ECS sink but ends the path there. The audit checklist still groups morph weights with parked ambient channels.
- **Evidence**: `byroredux/src/systems/animation.rs:370-391` writes indexed weights. `byroredux/src/app_frame.rs:369-374` calls `update_morph_weights`. In `byroredux/src/render/skinned.rs:323-332` a matching entity stages weights on its slot. `crates/renderer/src/vulkan/context/draw.rs:23` calls the flush in `crates/renderer/src/vulkan/morph_compute.rs:246-260`. `crates/renderer/shaders/skin_vertices.comp:131-139` reads each weight and adds its scaled vertex delta. Four focused tests passed, including the indexed-write and slot-creation cases.
- **Impact**: Following the inventory would omit the render-side consumer from future change reviews.
- **Confidence**: High for presence of the consumer. Slot eligibility is conditional. No GPU frame was captured.
- **Related**: #2303 documented the ECS sink. #4399 addressed slot placement. The ambient no-op remains at `byroredux/src/systems/animation.rs:258-261`.
- **Suggested Fix**: Trace the conditional morph path through staging, upload and vertex blending in the spec and checklist. Keep per-light ambient separately parked.

### NIFAL-2026-12-30-05: The Fallout 4 PBR ceiling accepts every possible fill rate

- **Severity**: LOW
- **Dimension**: Completeness
- **Tier Violated**: `harness-gap`
- **Game Affected**: FO4
- **Location**: `crates/nif/tests/translation_completeness.rs:163-185,220-225,268-281,699-726`
- **Status**: NEW
- **Description**: FO4 passes 100.0 to the inclusive ceiling check for metalness and roughness. Both counters increment at most once per imported mesh. This ceiling can never flag an extra override.
- **Evidence**: The installed sample printed 99.4% for each field over 633 meshes. The only numerator rounding to that percentage is 629. All 634 possible counts satisfy the upper bound. Moving either field to 633/633 would still meet both the 85% floor and the ceiling. The separate consistency check compares vertex-buffer lengths. See `/tmp/audit/nifal/fo4-ceiling.log`.
- **Impact**: A placeholder could change an unauthored signal into a classifier input without the FO4 check failing. The aggregate is already close to saturation and can also hide changes in individual signals.
- **Confidence**: High for the assertion gap. The observed 99.4% alone gives no evidence of fabricated values.
- **Related**: #4566 added the call with 100.0 in `57b852717`. That call is intact. #4965 added individual signal checks for Oblivion at lines 538-554.
- **Suggested Fix**: Pin measured signal classes or a known no-signal FO4 fixture and exercise the guard with a synthetic increase. Keep the aggregate as a diagnostic.

## Delta and verification record

The review covered all nine dimensions sequentially across 618 commits. Each dimension used path history since December 7 and the exact baseline diff. Source and assertions were checked after graph discovery, including both halves of split modules. The shared 208-issue open snapshot, closed-issue searches, prior reports and suite findings were used for deduplication. Scratch, commands, results and the nine dimension notes remain in `/tmp/audit/nifal/`. Counts below are per invocation. Filters overlap.

| Dimension | Passing runs | Evidence and limits |
|---|---|---|
| 1 | 85 material guards, 67 focused, 1 installed FNV bike | `cargo test -p byroredux-nif -p byroredux material_translate` passed. The shared mesh attachment and phase-two tests at `byroredux/src/scene/mesh_entity.rs:153-209,329-399,772-828` cover roughness and mirror protection. The field scan at `byroredux/src/material_translate/completeness_tests.rs:509-595` only recognizes source-derived fields. A constant such as `no_specular: false` can evade it. The process peak-RSS test stayed ignored. |
| 2 | 117 NIF, 2 binary | Extractors unchanged, guard spot-checked. Binary16, tangent handedness, unit conversion and placement tests passed. `cell_loader/references/import.rs:124-135` and `streaming/pre_parse.rs:246-256` share `prepare_placed_model_scene`. Packed FO4 CSG placements have their own baked transforms. |
| 3 | 24 NIF, 19 binary, 1 falloff, 1 installed SSE | Unchanged skin and light extractors spot-checked. `scene/nif_loader.rs:1348` and `cell_loader/skinned_placement.rs:93` share the binding. The real SSE test checked 19,606 weighted lanes with zero changed indices. The light guard at `crates/nif/src/import/walk/lights.rs:325-346` checks nonempty dispatch and coverage. |
| 4 | 10 NIF | No consumer reads for the six deferred fields below. Hierarchical nodes at `scene/nif_loader.rs:1439-1483`, flat mesh flags and billboards at `scene/mesh_entity.rs:295-303`, root flags at `cell_loader/spawn.rs:1339`. |
| 5 | 28 binary, 22 NIF | Unchanged, guard spot-checked. The only production overlay calls are `cell_loader/spawn.rs:1543` and `scene/nif_loader.rs:1556`. `byroredux/src/systems/particle.rs:788-815,1383` checks scaled size, rate, budget and force-axis values. |
| 6 | 5 dispatch, 93 NIF, 14 binary, 1 installed FO4 | Fresh comparison found 16 distinct dispatched shape types and 16 matching downcasts inside `resolve_shape_inner`. This is structural. `import/collision/shape.rs:1143-1148,1182-1187` pins material ordering. `import/collision/ragdoll.rs:27-40,141,449,855-869` checks classic inertia axis swap and squared scale, including [49, 147, 98]. Body forwarding was read in source. FO4 cutout test measured 0% discarded on floors and 93.4% on maple. |
| 7 | 5 converter, 93 NIF, 11 binary, 8 installed animation, 4 morph | `869d93f9f` and `374607963` add FO4 bed and chair routes. Installed tests checked clip travel, clamp, height and reuse. `anim_convert.rs:675` and `asset_provider/animation.rs:850` leave `derived_motion` empty as documented in `crates/core/src/animation/types.rs:404-408`. No playback capture. |
| 8 | 274 NIF, 210 binary, 1 installed Starfield prefetch | Checked actual post-split functions, role order, per-layout slot confinement, BGEM enables, LUT precedence, tint alpha, decal flags and flip profiles. `asset_provider/texture.rs:1054-1116,1666-1709,1721-1765` checks both directions of the role table and dead handles. No literal `if game` in triangle.frag or its GLSL includes. Full Starfield property reach and an unrelated sound archive test stayed ignored. |
| 9 | 19 default, 2 installed, 46 fog / boundary | The only direct change, `9428e4335`, added separate-height census output. The spawner scan at `material_translate/translate_tests.rs:1128-1280` counts calls per function and requires seven file paths. It cannot prove which entity receives which result. `cell_loader/nif_import_registry.rs:1209-1274` compares beam names in both directions. |

### Cross-game signal

`cargo test -p byroredux-nif --test translation_completeness -- --ignored --nocapture --test-threads=1` passed under the shared data lock with required data enabled. Every row ran. The stratified sample covered **5,311 imported meshes**, all with consistent vertex-buffer lengths. These percentages describe raw `ImportedMaterial` before BGSM, BGEM, CDB or placement overrides. Metalness and roughness fill were equal in every row.

| Game | Meshes | Diffuse % | Normal % | Material path % | Each PBR override % |
|---|---:|---:|---:|---:|---:|
| Oblivion | 567 | 91.4 | 0.0 | 0.0 | 100.0 |
| FO3 | 682 | 93.3 | 79.8 | 0.0 | 94.3 |
| FNV | 801 | 95.9 | 79.4 | 0.0 | 96.6 |
| Skyrim LE | 529 | 92.1 | 67.5 | 0.0 | 92.1 |
| Skyrim SE | 515 | 93.8 | 76.1 | 0.0 | 93.8 |
| FO4 | 633 | 91.8 | 82.9 | 56.7 | 99.4 |
| FO76 | 773 | 11.3 | 8.8 | 83.8 | 15.8 |
| Starfield | 811 | 0.0 | 0.0 | 94.9 | 5.1 |

Oblivion pins universal specular authorship and ceilings on the other signals. FO76 and Starfield obtain most texture identity from external material records. Their low inline rates are expected at this stage. The separate dark-role census found eight populated meshes in Oblivion and zero in each other game.

### Other suite owners and limits

- `0a0bab8d3` moved the sidecar code under `byroredux/src/asset_provider/material/merge/`. The two tint applications in `byroredux/src/asset_provider/material/merge/bgsm.rs:651-657,870-871` and 18 removed tests are **REN-2026-12-30-D6-01** and **REN-2026-12-30-D6-03**. The near-mirror fallback still checks specular enable at lines 905-906. **TD9-2026-12-30-01** owns the misleading CDB call count. **TD1-2026-12-30-02** owns the duplicated positional maps.
- The repeated `UpperBody` entries on ARMO 000C09D4 have different alternate indices. Resolution matches a name first, but placed armor selects a different ground model. This did not establish a wrong placed texture. The samples and model dump are in `mods_sample.log` and `model-identity.log`.
- No GPU, full engine, frame comparison or exhaustive sidecar census was used. Cargo used the shared repository target. The diagnostic executable in scratch links existing libraries. No private Cargo target was created.
- **Validation failed**. `SKIP_ISSUE_STATE_CHECK=1 .claude/commands/_audit-validate.sh` exited 1 after checking 6,166 references. It flagged 15 stale paths to the former merge file and 10 absent symbols across skills. The NIFAL skill cites `cdb_blend_mode_tests`, `alpha_test_requires_an_authored_has_opacity_true` and `unsourced_modes_stay_opaque`. None was counted as a passing guard. The shared snapshot and targeted closed searches covered issue state separately. See `validator.log`, **TD3-2026-12-30-01** and **TD4-2026-12-30-01**.

## Documented-limitation ledger

- **Nodes and meshes.** `bs_value_node`, `bs_ordered_node`, `tree_bones`, `range_kind`, `lod_group` and `bs_lod_cutoffs` have no active consumer in the audited binary, renderer or core. The walk takes the active switch child and the first LOD child. Switch identity, dynamic LOD, texture-effect projection and inventory markers remain deferred. BSBound serves loose NIFs. Furniture markers are consumed. Skin hiding uses `bs_sub_index` and triangle body parts before translation. Gore caps remain suppressed pending dismemberment.
- **Lights.** Affected-node scope remains unresolved for all NiLight kinds, including NiAmbientLight. The named default-light exclusion and rejection of black ambient placeholders cover known cases. They do not implement subtree lighting.
- **Particles.** Initial size is radius × base scale. A full grow/hold/fade curve cannot be represented by the two linear endpoints. The colour curve owns colour and `initial_color` stays unused. The legacy controller retains the preset rate. Unresolvable budget references still use the scene fallback.
- **Collision.** Plane shapes count without producing a collider. Classic models with no authored body remain walk-through. An opaque FO4+ NP collision blob still lacks a decoded mesh shape. FO4 skeleton ragdolls have their own decoder and body-property path, with no authored inertia tensor. FO76/Starfield tagfiles remain unsupported there. Phantoms need triggers. Ball-and-socket, spring and chain constraints remain outside the import path. Surface IDs stay in the loaded game's space and align with emitted leaves. No canonical surface-ID migration was assumed.
- **Animation.** Ambient channels remain parked. Morph weights have a conditional GPU consumer (04). Path interpolation composes percent with position. Follow-axis, banking, constant velocity and closed wrapping remain deferred. Standalone controllers and named sequences retain separate players. Original-engine evidence for corpse heading remains outstanding (#7458). Live checks under #7457 were outside this run.
- **Material roles.** The 26 named roles plus four decals yield 30 values and 29 secondary roles. Lighting and wrinkle remain unbound. Flow needs mesh water and the LUT needs palette flags. Environment and emissive can change later and stay resolvable. Synthetic height is opt-in. The legacy mask is a separate default-on pass (02). Hair-mask family selection and FO4 slot-2 glow routing retain their documented limits.
- **Starfield.** Colour and normal forward. Opacity, roughness, metalness and occlusion have dedicated paths. Layer-blend height, transmissive, emissive slot 7, physical emittance and unsourced subsurface colour remain parked. The older Phase 2 wording at `nifal.md:775-781` predates the current rule at lines 826-831 and `asset_provider/material/merge/cdb.rs:90-108,226-245`. AlphaBlend, Additive and Multiply have explicit arms. Soft variants and TakeSmaller remain under existing #5509.
- **Drawn-surface exemptions.** Cornell fixtures, save reconstructions, ground-cover blades, cell-only conversion of beam/fog cards to media, and the four material-free demo primitives remain the five exceptions. Authored ground-cover models still translate. The LOD-water plane reinsert and test-only NPC mocks only exempt the source scan.

The report is unpublished. The separate publication command is `/audit-publish docs/audits/AUDIT_NIFAL_2026-12-30.md` (domain `nifal`).
