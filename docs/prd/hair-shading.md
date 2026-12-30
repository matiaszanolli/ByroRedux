# Hair and Fur Shading — Product Requirements

**Status**: ACTIVE (2026-12-29). Revision 15 corrects P5 and §6 row 5 after the
ray half of #7767 landed (`87cd4ce46`) and hair cards took that coverage branch
(`11f76d6a5`). Revision 14 records the owner's approval of revision 13, which folds in review round 2 and
records Phase 1 as built (#7775); where each phase stands is its tracking
issue's (the **Tracking** line), and the history of every revision is in §12.
Statements about how the original games author hair, about file formats,
about published hair models and about other engines cite external sources
(niftools `nif.xml`, UESP and the Creation Kit / GECK wikis, the Material
Editor source, the REDmodding wiki, the papers and posts in §11.1); a claim
that could not be verified is marked **Phase 0: verify** instead of being
stated as fact.

**Scope**: M57 in [ROADMAP Tier 8](../../ROADMAP.md#tier-8--visual-fidelity-stretch-post-tier-4-horizon).
One modern hair system for the hair the seven target games already ship
(alpha cards and shells skinned to actors' heads), with the card-based hair
of Cyberpunk 2077 as the reference (§3.5). In: classifying hair once at the
translation boundary from data each game authors; preparing the inputs that
data lacks (strand direction, root-to-tip, strand variation, layer depth),
from authored maps, from the game's own textures and meshes, or as a stated
default; a fibre scattering model with multiple scattering; a solid core and
soft fringe in raster; fractional ray-traced hair shadows; cheaper hair at
distance; and the observability to measure all of it. Out: strand geometry,
hair motion and simulation (a separate plan), matching the original games'
hair look, keyword guessing, changing a character's authored hair colour,
skin and eyes (M56), anisotropic specular on non-hair surfaces (M59), and
Fallout 76 (§7.1). Ray-traced hair shadows are an RT-path promise; the core
and fringe apply with or without ray tracing.

**Tracking**: #7773 (parent). Phases: #7774 (0), #7775 (1), #7776 (2),
#7777 (3), #7778 (4), #7779 (5). Phase 0's verify items are listed in #7774.

**Related**: this document states the *promise*; the designs below own the
*how*. The hair design, [hair-shading.md](../engine/hair-shading.md#design-2026-12-06-proposed),
was written in Phase 0 and owns the fibre BSDF, the strand frame, the derived
inputs, the edges and the shadow coverage.

| Mechanism | Owning design |
|---|---|
| Canonical `Material`, translate-once rule, no per-game renderer branch | [NIFAL](../engine/nifal.md#1-the-three-tier-model), [NIFAL § Materials](../engine/nifal.md#3-materials--the-reference-realisation) |
| Convergence history of the material classifier (glass precedent) | [Canonical Material Abstraction](../engine/material-abstraction.md) |
| `GpuMaterial` layout, `material_kind`, `material_flags` | [Shader Pipeline § GpuMaterial](../engine/shader-pipeline.md#gpumaterial--448-bytes-ssbo-set-1-binding-13) |
| Existing Disney diffuse, sheen and anisotropic GGX lobes | [Vulkan Renderer § Disney BSDF](../engine/renderer.md#disney-bsdf) |
| Shadow visibility buckets, alpha-aware blockers, ray allocation | [Physical Lighting Backbone](../engine/physical-lighting-backbone.md#runtime-contract) |
| RT noise seed, TAA variance clamp | [Shadow Pipeline Trade-offs](../engine/shadow-pipeline-tradeoffs.md) |
| TAA history rules, FSR reactive and composition masks | [Vulkan Renderer § TAA](../engine/renderer.md#taa-m375), [FSR 3.1 plan §1.4](../engine/fsr3-upscaler-integration-plan.md#14-fsr-input-contracts) |
| Deterministic captures, Cornell oracle, A/B workflow | [Renderer Evaluation](../engine/renderer-evaluation.md) |
| Per-game engine tiers | [Game Compatibility](../engine/game-compatibility.md#per-game-support-detail) |
| Sibling canonical material class (skin, eye) and its `mat.dump` provenance format | [Subsurface Scattering PRD § SSS-CLS](subsurface-scattering.md#51-classification-at-the-translation-boundary-sss-cls) (M56) |
| Anisotropic GGX on non-hair content; the hair/anisotropy boundary | [Material & Decal Layering PRD § MDL-ANI](material-decal-layering.md#56-anisotropic-specular-mdl-ani) (M59, its Q5) |
| Offline reference renderer for the fibre model | [Path Tracing Reference Mode PRD](path-tracing-reference-mode.md) (M51) |
| Precedent for deriving a missing map from a game's textures: authored map wins, off-thread generation, per-machine cache | [EXAL § Terrain height maps, disk cache](../engine/exal-terrain-height.md#disk-cache) |
| Fibre BSDF, strand frame, derived inputs, hair edges and shadow coverage | [Hair shading § Design](../engine/hair-shading.md#design-2026-12-06-proposed); what Phase 1 built: [§ Phase 1](../engine/hair-shading.md#phase-1-class-and-views-2026-12-07) |

Normative terms **MUST**, **SHOULD** and **MAY** have their RFC 2119
meanings, as in the related designs. Requirement IDs use the `HAIR-` prefix.

---

## 1. Product thesis

The owner's framing, 2026-12-05: "planning a modern, universal hair system
for all games. Use the one in Cyberpunk 2077 as a reference." The ROADMAP
row says the same from the problem's side: Bethesda-vintage hair plate
meshes look like clay under standard PBR, and correct hair shading is the
difference between "T-pose mannequin" and "T-pose person". M41 spawns NPCs
with skeleton, body, FaceGen head and outfit
([ROADMAP § Status](../../ROADMAP.md#status)), and both spawn arms mount
their hair at HEAD on 2026-12-05: the runtime-FaceGen arm loads the `HAIR`
record's model for Oblivion, FO3 and FNV (`RuntimePhase::Hair` in
`byroredux/src/npc_spawn/resumable/runtime.rs`), and the pre-baked arm for
Skyrim and later loads the per-NPC FaceGen head mesh, falling back to the
`HDPT` head-part meshes when it is missing (`PrebakedPhase::HeadParts`,
`byroredux/src/npc_spawn/resumable/prebaked.rs`, #5408). Every dialogue
close-up puts a hair card in the middle of the frame, lit by a surface model
that was built for walls and bottles.

Hair is not a surface. A fibre reflects a white highlight shifted toward
the root, transmits a coloured glow when back-lit, and returns a second,
coloured highlight from its far wall: the R, TT and TRT lobes of
Marschner et al. 2003, the factorisation every later model (d'Eon et al.
2011, Chiang et al. 2016, Karis 2016) keeps. None of the three is
reachable by a GGX lobe, isotropic or anisotropic.

A lighting model alone is not the whole gap. The reference's card assets
also tell the shader which strand each texel belongs to, which way it runs,
where its root is and how deep it sits (§3.5). No such data is confirmed in
the seven games' hair (§3.4), so the engine has to find it or make it. And a card of hair is neither opaque nor uniformly see-through: it needs
a solid body that holds still from frame to frame and a soft edge around it,
in the picture and in its shadows.

The feature is for the player looking at an NPC, and for the renderer's
RT-first promise ([keep list](../../ROADMAP.md#the-keep-list--what-not-to-change-despite-temptation)):
hair shadows are traced, not mapped.

The corollary that shapes every requirement: **one pipeline, no guessed
class, no unlabelled input.** A surface is shaded as hair only when its own
game data says it is hair. Everything the fibre model needs beyond what the
game authored is computed by a stated rule, reported as `authored`,
`derived` or `default`, and falls back to the default rather than to a
half-trusted result. After the translate step no stage knows which game a
surface came from. After this section a reader can say what the engine will
not do: generate strands, simulate hair, match the original hair shader's
look, recolour a character, or call a texture "hair" because its path says
so.

---

## 2. Terminology

| Term | Meaning |
|---|---|
| **Hair class** | The canonical, game-agnostic classification of a translated material as fibre. Set once in the translate step (§5.1); read by the renderer. Fur is the same class on a creature. |
| **Hair signal** | An *authored signal* in the sense of [subsurface-scattering.md §2](subsurface-scattering.md#2-terminology) that marks a mesh or material as hair: a row of §3.1 whose family is not "not a signal". A hair signal is the only input that sets the hair class. A shader signal that HAIR-CLS-011 overrules is not a hair signal. |
| **Signal source** | Which family set the hair class on a material: `shader` (NIF shader type or flag), `material` (BGSM flag), `record` (a Fallout 4 hair or beard head part, HAIR-CLS-005 and -013), or `none`; reported together with the §3.1 row number (`S1`, `S6`, …) as the class's provenance, the same convention as SSS-CLS-002. |
| **Hair card** | An authored polygon strip or shell carrying a hair texture with alpha coverage; what Bethesda games ship instead of strands. The ROADMAP's "hair plate". |
| **Prepare step** | The game-agnostic stage between translation and rendering that gives a hair-class material its inputs (§3.4). |
| **Derived input** | A hair input the engine computes from the game's own textures or meshes because no data states it. |
| **Input provenance** | Where a prepared input came from: `authored` (a map or value in game or mod data), `derived`, or `default`. |
| **Strand direction** | The per-texel direction of the strand on a card, oriented from root to tip, expressed in the card's tangent basis. |
| **Root-to-tip** | A scalar along a strand: 0 at the root, 1 at the tip. |
| **Strand variation** | A value that is constant along one strand and differs between strands; it breaks up uniform highlights. |
| **Layer depth** | How far inside the hair volume a piece of card sits: 0 outermost, 1 against the scalp. |
| **Hair core** | The part of a hair card whose coverage is at or above the core threshold: drawn solid, with depth. |
| **Hair fringe** | The part below the core threshold and above the discard cut-off: blended over what is behind it. |
| **Fibre BSDF** | The scattering function evaluated for hair-class surfaces, factored into lobes. |
| **R / TT / TRT** | The three lobes of the Marschner factorisation: reflection off the cuticle; transmission through the fibre; transmission, internal reflection, transmission (Marschner et al. 2003; Karis 2016, slides 7-12). |
| **Longitudinal / azimuthal** | The two factors `M` and `N` of each lobe: scattering along the fibre axis and around it (Chiang et al. 2016, §3.1, Eq. 2). |
| **Strand tangent** | The per-vertex unit tangent basis of a hair card, in which strand direction is expressed. |
| **Coverage** | The alpha a hair card resolves at a ray hit (texture alpha × material alpha × vertex alpha, decal-composited), as `rayHitHasCoverage` (`include/ray_hit.glsl`) computes it before its binary test (P5). |
| **Fractional shadow coverage** | A ray that crosses hair keeps `1 − coverage` of its light, with no random accept or reject. |
| **Fibre fallback** | A hair-class fragment that cannot form a strand frame (degenerate tangent) and is shaded by the surface lobe instead. Counted, never silent. |
| **Wave** | A group of games delivered together (§7.1). |

---

## 3. Core model

### 3.1 Hair signals per game

Every hair signal the original data authors, cited, with what the engine
does with it today. The inventory below is the state at HEAD on 2026-12-09; Phase 1
(`654b75a9c`) changed rows S1, S5 and S6.
Counts come from the Phase 0 census
([hair shading design](../engine/hair-shading.md#signal-census-2026-12-05),
`hair_signal_census`), run over base game and official DLC files.

| # | Game | Hair signal (external source) | Family | Today |
|---|---|---|---|---|
| S1 | Skyrim LE / SE, FO4 | `BSLightingShaderProperty` shader type 6, "Hair Tint", carrying `Hair Tint Color` (nif.xml `BSLightingShaderType`, `BSLightingShaderProperty`) | shader | Sets the hair class with source `shader` since Phase 1 (HAIR-CLS-002; `ImportedMaterial::hair_class`, `crates/nif/src/import/types/material.rs`), withheld where HAIR-CLS-011 or -016 applies. Census: it also marks Fallout 4 architecture, crate and power-armour shapes whose material file has `bHair` off (HAIR-CLS-011). Forwarded as `material_kind` 6 by `normalize_shader_type` (`crates/nif/src/import/material/dedicated_shader.rs`); the `materialKind == 6u` branch in `triangle.frag` multiplies albedo by the tint and nothing else. The surface is lit by the same GGX lobe as every other surface. |
| S2 | Fallout 76 | `BSShaderType155` value 5, "Hair Tint"; `BSShaderCRC32` flag `HAIRTINT` (nif.xml) | shader | Type normalised to kind 6 (`fo76_hair_tint_remaps_material_kind_to_skyrim_constant`, `crates/nif/src/import/material/shader_type_data_tests.rs`); the CRC32 constant is defined (`bs_shader_crc32::HAIRTINT`, `crates/nif/src/shader_flags.rs`) with no reader. FO76 is out of scope (§7.1). |
| S3 | Skyrim LE / SE | `SkyrimShaderPropertyFlags1` bit 18 `Hair_Soft_Lighting`, "keeps from going too bright under lights (hair shader only)" (nif.xml) | shader | Not decoded: `skyrim_slsf1` in `crates/nif/src/shader_flags.rs` defines no constant for bit 18. |
| S4 | Skyrim LE / SE, FO4 | `SLSF2` / `F4SF2` bit 21 `Anisotropic_Lighting` (nif.xml; Skyrim's entry is annotated "Hair only?") | shader | Constants defined (`skyrim_slsf2::ANISOTROPIC_LIGHTING`, `fo4_slsf2::ANISOTROPIC_LIGHTING`); not consumed. `translate_material` writes `anisotropic: 0.0` (`byroredux/src/material_translate/core.rs`, #3613). |
| S5 | Fallout 4 | BGSM `bHair` + `cHairTintColor`; `bAnisoLighting` (Material Editor: fields in `MaterialLib/BGSM.cs`; tooltips "Toggle hair rendering." and "Toggle anisotropic lighting." in `Main.cs`) | material | Parsed as `BgsmFile::hair`, `hair_tint_color`, `aniso_lighting` (`crates/bgsm/src/bgsm.rs`). Since Phase 1, `hair` reaches the material as `material_file_hair` (`byroredux/src/asset_provider/material/merge.rs`) and only withholds S1 (HAIR-CLS-011); it does not set the class yet (HAIR-CLS-003, Phase 5). `aniso_lighting` is listed in the decoded-but-unsunk ledger in `byroredux/src/asset_provider/material/merge.rs` (#2704). Census: it does not agree with S1: hair assets mostly carry S5 alone, and FaceGen shapes name no material file. |
| S6 | Fallout 3, FNV | `BSShaderPPLightingProperty` flags-1 bit 18 `Hair` (nif.xml `BSShaderFlags`) | shader | Surfaced as `ImportedMaterial::fallout_hair` (#6130; `fo3nv_hair_bit_is_surfaced_on_the_material`). Since Phase 1 it sets the hair class on the canonical `Material` with source `shader` (HAIR-CLS-004; `fo3nv_hair_bit_sets_hair_class`). `bake_fallout_hair_tint` (`byroredux/src/npc_spawn/resumable/runtime.rs`) still turns the tint mask into vertex colour at spawn. |
| S7 | Skyrim, FO4 | `HDPT` `PNAM` part type: 3 Hair, 4 Facial Hair, 6 Eyebrows (UESP `Skyrim Mod:Mod File Format/HDPT`; the SKSE function page CK wiki `GetType - HeadPart` gives the same values as Hair, Beard, Brows). FO4: the FO4 CK wiki `HeadPart` says only "a facial feature such as hair, a beard, or a scar"; xEdit's `wbDefinitionsFO4.pas` numbers FO4's the same way (checked in Phase 0). | record (FO4 only, rev 7) | Census: on Skyrim every hair-part model without S1 is Argonian horns or brows, so the record is not used there; on FO4 24 of 91 hair and 39 of 42 facial-hair models carry no shader or material signal. Decoded as `HdptRecord::part_type` (`crates/plugin/src/esm/records/misc/character.rs`, #5408). Used only to assemble the head on the pre-baked arm's FaceGen-miss fallback (`prebaked.rs`, `HEAD_PART_TYPE_FACE`); on the common path the hair arrives inside the per-NPC FaceGen head mesh, where no record is attached to the hair shape. Not used for material classification. |
| S8 | Oblivion, FO3, FNV | The `HAIR` record's model (`MODL`): UESP `Oblivion Mod:Mod File Format/HAIR` (`MelModel()`); GECK wiki `Hair` ("Art file: Filename of 3D model (.NIF) used for hair") | not a signal (rev 7) | Census: the records also name Argonian horns and fins, a blindfold and headbands, and their flags do not separate them; on FO3 / FNV all 61 models already carry S6. Parsed as `HairRecord`; the runtime arm resolves the FaceGen recipe's hair form through `index.hair` and loads its `model_path` in `RuntimePhase::Hair` (`runtime.rs`). Not used for material classification. |
| S9 | Oblivion | `HairShaderProperty`, a base-only `BSShaderProperty` subclass (nif.xml, `versions="#BETHESDA#"`) | shader | Parsed as `BSShaderPropertyBaseOnly`; only `env_map_scale` is read (`apply_base_only_shader_property`, `crates/nif/src/import/material/legacy_properties.rs`). Census: no `HairShaderProperty` block in any vanilla mesh of any censused game. |
| S10 | Starfield | `BSMaterial::HairSettingsComponent`, a class the game's own component database declares, with 26 fields (`Enabled`, `Roughness`, the transmission scales, the edge-mask and dither ranges, `Tangent`, `TangentBend`, the backscatter terms …). The class and field names are read from `materialsbeta.cdb` (format: gibbed `Gibbed.Starfield` `ComponentDatabaseFile.cs`); what the fields do in the game's shader is not documented anywhere this PRD cites. | material (rev 9) | Census ([engine design § Starfield](../engine/hair-shading.md#starfield-hair-signal-s10-2026-12-06)): 11 hair and beard materials carry it and none of 19,797 other mesh-named materials, so it has no false positive among what the meshes name. `Enabled` is authored on 2 of its 15 instances. Not read by the engine; no hair classification today. |
| S11 | Fallout 4 | `Fallout4ShaderPropertyFlags1` bit 18 `Hair` (nif.xml `F4SF1`) | shader | Constant defined (`fo4_slsf1::HAIR`, `crates/nif/src/shader_flags.rs`); no engine reader (the census example reads it). Census: set on hair, including 1,030 FaceGen shapes without S1; overruled by HAIR-CLS-011 where a material file says otherwise. |
| S12 | Oblivion | `NiMaterialProperty` named `Hair`, which selects the game's hair shader (CS wiki, *Working With Nifs 301: Properties Breakdown*, § MaterialProperty; local dump `cs-uesp-wiki`) | shader | Not captured: `apply_material_property` (`crates/nif/src/import/material/legacy_properties.rs`) reads the property's values, not its name. Census: 52 shapes in 51 models, 45 of the 57 `HAIR` models among them; on no Argonian horn model. |
| — | all | A texture path containing `hair` | not a signal (keyword) | `classify_pbr_keyword` (`crates/core/src/ecs/components/material.rs`) returns roughness 0.6, metalness 0 for it. This sets PBR scalars only and is not a hair signal under this PRD (HAIR-CLS-006). |
| — | Skyrim | Dismember partition `SBP_31_HAIR` / `SBP_131_HAIR` / `SBP_141_LONGHAIR` (nif.xml `BSDismemberBodyPartType`) | not a signal (partition) | A visibility slot, not a material: nif.xml lists slot 31 as also "Far(Dragon), Mask2(Dragonpriest)" and slot 131 "use on hoods", so it does not identify a hair surface. |

### 3.2 Rendering path at HEAD

The paths a hair card takes today, at HEAD on 2026-12-09; Phase 1 changed none of
them (hair-class surfaces are still shaded by the surface lobe). Each row is what
a requirement in §5 changes, or deliberately keeps.

| # | Path | Today | Requirement |
|---|---|---|---|
| P1 | Direct specular | Isotropic GGX. The anisotropic GGX lobe (`distributionGGXAniso` in `include/pbr.glsl`, branch in `include/lighting.glsl`) runs only when `mat.anisotropic > 0`, which no translated content sets (`material_translate/core.rs`, #3613); reachable by `mat.set` only. | HAIR-BSDF |
| P2 | Strand frame | `Vertex` carries a tangent; legacy meshes take it from the `NiBinaryExtraData` "Tangent space" blob or synthesise it from UVs (`crates/nif/src/import/mesh/tangent.rs`, nifly `CalcTangentSpace`). Phase 0 found V the better strand axis, by a small margin (HAIR-TAN-002); nothing uses it yet. | HAIR-TAN |
| P3 | Raster coverage | `alphaComparePass` discard for alpha-tested materials (`triangle.frag`). An alpha-blended fragment outputs the coverage value (texture or opacity-map alpha × material alpha × vertex alpha) for every material except glass, so blended hair on every game blends by its texture alpha (#7767; before it, only kind 6 did, and the rest blended at material alpha). | HAIR-EDGE-002 |
| P4 | Shadow rays | Mesh BLAS geometry is built `GeometryFlagsKHR::OPAQUE` (`triangle_geometry`, `crates/renderer/src/vulkan/acceleration/predicates.rs`) and every shadow-transport ray query uses `gl_RayFlagsOpaqueEXT` (`include/shadow_transport.glsl`; the `gl_RayFlagsNoOpaqueEXT` queries in the tree are the volumetric window-glass portal test and the ground-cover cover probe). Alpha is handled by re-tracing past uncovered hits up to `MAX_ALPHA_SKIP_LAYERS` (8) layers in `traceShadowTransmittanceDetailed`; the opaque walk then ends and the segment proceeds as unoccluded by opaque geometry. | HAIR-SHD-004 |
| P5 | Shadow coverage | `rayHitHasCoverage` (`include/ray_hit.glsl`) returns the coverage share a lit blended surface blocks (`blocked = alpha`, #7767, `87cd4ce46`): visibility walks multiply the rest through (`include/shadow_transport.glsl`, including the froxel sun trace `sunRayVisibilityAlphaAware` in `volumetrics_inject.comp`), the path tracer accepts the hit with that probability, and sharp rays stop at half coverage (`rayHitStopsSharpRay`). Alpha-tested cut-outs stay binary; glass transmits on its own terms; effect and fire-refraction cards keep binary coverage. A hair-class surface takes the coverage branch whatever its alpha test (HAIR-SHD-009, `11f76d6a5`). | HAIR-SHD-009 |
| P6 | Shadow bucket | Blended actor draws keep `VISIBILITY_LAYER_DYNAMIC_ACTOR` (`shadow_mask_for_instance`, `crates/renderer/src/vulkan/acceleration/predicates.rs`), so hair stays a shadow caster. | HAIR-SHD-005 keeps it |
| P7 | Transmission lobe visibility | The transmission-lobe shadow ray skips the receiver's own instance (#5249, `MAX_TRANSMISSION_SELF_SKIPS`, `shadow_transport.glsl`). | HAIR-SHD-006 |
| P8 | Upscaler masks | Alpha-blended fragments write `min(finalAlpha, 0.9)` to the FSR reactive mask (`outFsrReactive` at the end of `triangle.frag`), where `finalAlpha` is the P3 blend output, the coverage value. Fragments of the opaque pipeline (alpha-tested cutouts) write 0. TAA rejects history on mesh-ID mismatch ([§ TAA](../engine/renderer.md#taa-m375)). | HAIR-TMP-002, HAIR-TMP-003 |
| P9 | Blend and test together | A mesh authored with both alpha test and alpha blend is imported as a depth-writing cut-out: the blend is dropped unless the mesh or texture name marks it glass (`effective_alpha_blend`, `crates/nif/src/import/material/mod.rs`; `crates/nif/src/import/material/alpha_flag_tests.rs`). Such hair has no soft edge. | HAIR-EDGE-002 |
| P10 | Depth under a blend | A blend-only fragment is discarded below alpha 1/255 (`triangle.frag`) and writes depth when the material's z-write is on, which is the default; only blended decals are forced off (`byroredux/src/render/static_meshes.rs`, `crates/renderer/src/vulkan/context/geometry_pass.rs`). Draws are sorted back to front; triangles inside one draw are not. | HAIR-EDGE-001, HAIR-EDGE-006 |
| P11 | History under a blend | A blended fragment overwrites normal, motion and mesh ID and sets the no-history bit (`blend_gbuffer_attachments`, `crates/renderer/src/vulkan/pipeline.rs`; `triangle.frag`), so TAA outputs the current frame there (`taa.comp`). A fringe gets no temporal anti-aliasing and takes it away from what it covers. | HAIR-EDGE-005 |

### 3.3 Classification outcomes

Every material ends the translate step in exactly one outcome, reported by
`mat.dump` (HAIR-OBS-001). The outcome is independent of, and reported
beside, the subsurface class of
[subsurface-scattering.md §3.1](subsurface-scattering.md#31-the-subsurface-classes)
(HAIR-CLS-010):

| Outcome | Meaning | Shaded by |
|---|---|---|
| `fibre` | Hair class set from a signal of §3.1 | Fibre BSDF, fed by the inputs of §3.4 |
| `fibre-fallback` | Hair class set, but the fragment has no usable strand tangent | Surface lobe; counted (HAIR-TAN-003) |
| `surface` | No hair signal | Unchanged surface path |

### 3.4 One pipeline

Three stages. Only the first knows which game it is reading.

| Stage | Does | Per game |
|---|---|---|
| Classify | Sets the hair class from a signal of §3.1 (§5.1) | Yes: the translate step |
| Prepare | Gives the material its inputs, each with a provenance (§5.2) | No |
| Render | One fibre model, one edge method, one shadow rule (§5.3–§5.8) | No |

The prepared inputs. "Authored source" is what the seven games are known to
carry; the derivation is a candidate until Phase 0 measures it.

| Input | Authored source in the seven games | Candidate derivation | Default |
|---|---|---|---|
| Strand direction | None: all 481 vanilla FO4 hair BGSMs read are version 2, which has no `flow_texture` (rev 10) | Orientation of the strand pattern in the card texture, signed by root-to-tip | The tangent-basis axis of HAIR-TAN-002 |
| Root-to-tip | None known: no vertex colour channel follows the strands (rev 10) | The card's UV layout and the way coverage thins toward one end | Constant: no variation along the strand |
| Strand variation | None known | Separation of neighbouring strands in the card texture | Zero |
| Layer depth | None known: no vertex colour channel was found to carry depth (rev 10; FO3 / FNV use vertex green as a tint mask, #6130) | Position of the card relative to the head mesh and the other cards | Outermost |

### 3.5 Reference: card hair in Cyberpunk 2077

What the reference's hair material takes, as the modding community documents
it. These are community descriptions, not checked against the game's files
and not statements by the developer. They say what a modern card asset
carries, which is what §3.4 tries to supply; they are not a specification to
reproduce.

| Reference input (REDmodding wiki, §11.1) | What it is | Our input |
|---|---|---|
| Stacks of hair cards plus a cap mesh | Card geometry | The games' own cards (Q7) |
| `Strand_Alpha` | Opacity | The card's coverage |
| `Strand_ID` | Greyscale, one value per strand | Strand variation |
| `Strand_Gradient` | Black-to-white gradient from root to tip | Root-to-tip |
| `HairProfile` `gradientEntriesID`, `gradientEntriesRootToTip` | Colour gradients looked up by the two maps | Colour variation around the authored colour (HAIR-BSDF-013) |
| `Flow` | Anisotropic rotation (tangent) map | Strand direction |
| Vertex colour, red channel | Red on the cap and innermost cards, black outside; darkens the inside | Layer depth |

For edges, B. Wronski describes a technique used while prototyping at CD
Projekt Red: draw the nearly opaque part alpha-tested, light it in the
deferred pass, add its specular in a forward pass, then blend the
transparent remainder with a depth test. The post does not say the method
shipped. NVIDIA's strand primitive (linear swept spheres) has hardware
support on GeForce RTX 50, with software or triangle-based alternatives on
older cards; Q7 does not depend on it.

---

## 4. Goals and non-goals

### 4.1 Goals

- **HAIR-G-001 — Every authored hair surface is fibre.** In each in-scope
  game of the current wave, the share of hair-signal meshes in the Phase 0
  census that translate to the hair class is 100 %, and no mesh without a
  signal does.
- **HAIR-G-002 — Hair has the three lobes.** On the Cornell hair probe and
  on the Wave 1 close-up captures, a back-lit hair card shows a TT
  contribution and a front-lit card shows separated R and TRT highlights;
  each is measurable by toggling it off.
- **HAIR-G-003 — Hair shadows are fractional.** Shadow transmittance
  through a stack of hair cards equals the analytic product of their
  uncovered fractions.
- **HAIR-G-004 — No new shimmer.** Hair-pixel temporal noise under TAA and
  FSR on a still camera is no worse than the Phase 0 baseline.
- **HAIR-G-005 — Bounded cost.** The GPU cost delta of the feature on the
  Wave 1 close-up bench is published and within the budget the design sets
  ([§ A8](../engine/hair-shading.md#a8-cost-hair-g-005)).
- **HAIR-G-006 — One pipeline.** No stage after classification takes the
  source game as an input.
- **HAIR-G-007 — Hair reads as strands.** On the labelled sample of Q11,
  derived strand direction and root-to-tip meet the accuracy Q11 sets, and
  the share of hair materials on each input provenance is published.
- **HAIR-G-008 — Soft edges without noise.** Hair silhouettes show a solid
  core and a blended fringe, and no coverage depends on a random or
  per-frame value.

### 4.2 Non-goals

- **HAIR-NG-001.** Strand geometry, grooms or card-to-strand conversion.
  The games ship cards, the reference ships cards (§3.5), and no hair data
  exists to build strands from (Q7).
- **HAIR-NG-002.** Hair motion or simulation. Hair bones animate as
  authored; motion is a separate plan alongside the physics work
  ([PHYSAL](../engine/physal.md), Q9).
- **HAIR-NG-003.** Reproducing the original games' hair shaders. Per-pixel
  parity with Bethesda's look is anti-scope
  ([ROADMAP](../../ROADMAP.md#what-we-are-not-doing-anti-scope)); the
  original shaders are reference, not target.
- **HAIR-NG-004.** Classifying hair from texture, mesh or node names. The
  no-guessing rule; the `classify_pbr_keyword` hair arm keeps its current
  role (PBR scalars) and is not a hair signal.
- **HAIR-NG-005.** Anisotropic specular for non-hair surfaces (brushed
  metal, satin, vinyl). M59 owns it through the sibling
  [material-decal-layering.md](material-decal-layering.md#56-anisotropic-specular-mdl-ani),
  whose Q5 recommends that M59 drive only non-hair materials; this PRD
  states that hair-class surfaces do not use that lobe (HAIR-BSDF-009, Q1).
  The ROADMAP M59 row still lists "hair" among its anisotropic targets; the
  two PRDs move it here.
- **HAIR-NG-006.** Skin subsurface scattering and eyes. M56, through the
  sibling [subsurface-scattering.md](subsurface-scattering.md).
- **HAIR-NG-007.** (withdrawn, rev 4) — replaced by HAIR-NG-009.
- **HAIR-NG-008.** Order-independent transparency for the raster pass.
  That is M38.2's, filed "if/when a real workload demands it" in the
  retired M38 row
  ([roadmap history](../archive/roadmap-history.md)); Q4 decided hair does
  not wait for it.
- **HAIR-NG-009.** Changing a character's authored hair colour. The colour
  the translate step resolves today (kind 6's albedo multiply, #2602's
  identity default, FO3 / FNV's tint-mask bake #6130) stays the mean colour
  of the hair; only variation around it is added (HAIR-BSDF-014).
- **HAIR-NG-010.** Dithered or stochastic alpha for hair in raster (Q4).
- **HAIR-NG-011.** Distributing derived hair data. It is computed on the
  player's machine from the player's own files; nothing derived from a game
  asset is checked in or shipped ([LEGAL § Contributors](../../LEGAL.md#contributors)).

---

## 5. Requirements by area

### 5.1 Classification (`HAIR-CLS`)

- **HAIR-CLS-001.** The translate step MUST set the hair class on the
  canonical `Material` for every mesh that carries a hair signal of §3.1,
  and the renderer MUST select the fibre BSDF from that class alone. Built
  in Phase 1 (#7775): the class is a field of the canonical `Material`,
  carried to the GPU as `MAT_FLAG_HAIR` (Q2), and hair is still shaded with
  the surface lobe. The carrier MUST NOT be `material_kind` 6 for non-Skyrim
  sources (HAIR-CLS-008).
- **HAIR-CLS-002.** A Skyrim or FO4 `BSLightingShaderProperty` of shader
  type 6 (S1) MUST translate to the hair class with source `shader`, except
  where HAIR-CLS-011 or HAIR-CLS-016 overrules it.
- **HAIR-CLS-003.** A Fallout 4 material whose BGSM sets `bHair` (S5) MUST
  translate to the hair class with source `material`, whether or not the
  NIF also authors S1.
- **HAIR-CLS-004.** A FO3 or FNV `BSShaderPPLightingProperty` with
  flags-1 bit 18 (S6) MUST translate to the hair class with source
  `shader`. The existing tint-mask bake MUST keep running before the
  colour reaches the fibre absorption (HAIR-BSDF-003).
- **HAIR-CLS-005.** On Fallout 4 only, a mesh loaded through a head part of
  `PNAM` type 3 or 4 (S7), or through a head part such a part lists in
  `HNAM`, that carries no shader or material signal SHOULD translate to the
  hair class with source `record`, applied in the NPC spawn's translate
  step, not in the renderer. It applies even where the mesh's material file
  has `bHair` off, as the vanilla beard materials do. On Skyrim, Oblivion,
  FO3 and FNV a record MUST NOT set the class.
- **HAIR-CLS-006.** What a path, texture name, node name or editor ID says
  MUST NOT set the hair class. The one use of a name to set it is the exact
  identity link of HAIR-CLS-013, and the one use to withhold it is the folder
  rule of HAIR-CLS-016. A census test MUST pin that a mesh whose texture
  path contains `hair` but carries no signal translates to `surface`.
- **HAIR-CLS-007.** Creature fur MAY take the hair class only through a
  signal of §3.1 on the creature's own mesh or material (Q5). The census
  finds such signals on Oblivion only (S12: zombie hair and the land
  dreugh's tail fin); no creature mesh of another game carries S1, S5 or S6.
- **HAIR-CLS-008.** A per-game difference in how a signal is read (bit
  position, record type, BGSM version) MUST live in the translate step;
  the GLSL MUST NOT gain a branch on the source game or on the signal
  source.
- **HAIR-CLS-009.** A Fallout 4 `BSLightingShaderProperty` with `F4SF1`
  bit 18 `Hair` set (S11) MUST translate to the hair class with source
  `shader`, except where HAIR-CLS-011 overrules it.
- **HAIR-CLS-010.** The hair class MUST be its own field on the canonical
  `Material`, independent of the subsurface class of SSS-CLS-001, and the
  Phase 0 census MUST report the count of materials that carry both a hair
  signal and a subsurface signal (expected 0); neither class MAY be
  derived from the other.
- **HAIR-CLS-011.** Where the translate step reads a material file for a
  mesh and that file has `bHair` off, S1 and S11 MUST NOT set the hair
  class. They set it only where no material file is read.
- **HAIR-CLS-012.** A `NiMaterialProperty` named `Hair`, compared without
  case, (S12) MUST translate to the hair class with source `shader`.
- **HAIR-CLS-013.** On a Fallout 4 pre-baked head, a shape whose name equals
  the editor ID of one of that NPC's head parts that HAIR-CLS-005 covers,
  and that carries no shader or material signal, MUST translate to the hair
  class with source `record`. The part list is the NPC's own `PNAM` head parts
  and the parts they list in `HNAM`, resolved across the load order. Phase 0
  measured that it covers the hair- and beard-named FaceGen shapes that carry
  no shader or material signal
  ([engine design § FaceGen](../engine/hair-shading.md#facegen-link-per-npc-hair-cls-013-2026-12-06)).
  An NPC whose record has no part list of its own gets no class from this
  rule.
- **HAIR-CLS-014.** On Starfield, a material whose database entry carries
  `BSMaterial::HairSettingsComponent` (S10), found through the `Parent` and
  layer links the material index already follows, MUST translate to the hair
  class with source `material`, except where the component authors `Enabled`
  as false. Where the component
  does not author `Enabled`, the class is set; **Phase 5: verify** that a
  hair material without `Enabled` renders as hair in the game's own data
  (the census found `Enabled` authored on 2 of 15 instances, and on 19 of
  19,768 translucency components that are live without it).
- **HAIR-CLS-015.** For a Starfield material classed by HAIR-CLS-014, the
  component's authored values MUST be carried through the translate step onto
  the canonical `Material`, and MUST feed the fibre model where the design
  names a counterpart: `Roughness` is the Starfield roughness carrier of
  HAIR-BSDF-004, and the transmission scales, the edge-mask and dither ranges,
  `MaxDepthOffset` and `Tangent` / `TangentBend` are candidates for
  HAIR-BSDF, HAIR-EDGE and HAIR-TAN inputs. A field absent from the component
  takes the engine's own default for the class, not a Starfield-only constant
  in the GLSL (HAIR-CLS-008). **Phase 5: verify** what each field does in the
  game's shader before it is mapped: no source this PRD cites documents them,
  and a mapping that cannot be tied to a source MUST be a stated engine
  choice. The per-field mapping is written into the design before Phase 5
  starts.
- **HAIR-CLS-016.** On Skyrim LE and SE, a shape whose base-colour texture
  is inside a folder named `armor` (compared without case) MUST NOT take the
  hair class from its shader (S1, with or without S3 and S4). It is a stated
  exception for an authoring slip in the game's data: on Skyrim SE it matches
  the three Falmer cuirass shapes of §6 row 12 and no other shape the census
  finds with these signals
  ([engine design § cuirass shapes](../engine/hair-shading.md#skyrim-cuirass-shapes-with-hair-tint-prd-6-row-12-2026-12-06)).

### 5.2 Prepared inputs (`HAIR-DER`)

- **HAIR-DER-001.** The prepare step MUST give every hair-class material the
  four inputs of §3.4, each taken from the first source that yields it, in
  the order authored, derived, default.
- **HAIR-DER-002.** A strand direction that is not the default MUST be
  stored per texel, in the card's tangent basis, oriented from root to tip.
- **HAIR-DER-003.** A root-to-tip input that is not the default MUST be a
  scalar that is 0 at the root and 1 at the tip.
- **HAIR-DER-004.** A strand variation input that is not the default MUST be
  constant along a strand within the tolerance the design sets.
- **HAIR-DER-005.** A layer depth input that is not the default MUST be 0 on
  the outermost cards and increase toward the scalp.
- **HAIR-DER-006.** A derivation that fails the design's confidence rule
  MUST yield the default for that input on that material; a partly trusted
  map MUST NOT be used. The design sets the rule per input
  ([§ Derived inputs](../engine/hair-shading.md#derived-inputs)).
- **HAIR-DER-007.** With all four inputs at default, the fibre model MUST
  produce the same image as a build that never ran the prepare step.
- **HAIR-DER-008.** `mat.dump` MUST print each input's provenance
  (`authored`, `derived` or `default`) beside the classification of
  HAIR-OBS-001.
- **HAIR-DER-009.** The same source bytes and the same generator version
  MUST produce byte-identical derived data, pinned by a test.
- **HAIR-DER-010.** Derivation MUST NOT run on the main thread; a material
  renders with defaults until its inputs are ready, as terrain height lanes
  start at "no height" and are patched when the map lands.
- **HAIR-DER-011.** Derived data MUST be cached per machine under the engine
  cache directory, keyed by the generator version and the bytes of every
  source it read, and written atomically, the rules the terrain-height cache
  follows.
- **HAIR-DER-012.** The derivation code MUST NOT take the game as an input;
  which texture and channel hold coverage MUST be resolved by the translate
  step.
- **HAIR-DER-013.** An authored map supplied for a hair material MUST be
  used in place of any derivation for that input. A mod supplies one
  through the descriptor file of Q10.
- **HAIR-DER-014.** The time to prepare a material and the bytes it holds in
  memory and in the cache MUST be reported. The bytes MUST stay within the
  budget the design sets ([§ Derived-data budget](../engine/hair-shading.md#derived-data-budget-hair-der-014-2026-12-06)), and the time within a budget Phase 3 sets from the
  first derivation that runs in the engine.

### 5.3 Fibre BSDF (`HAIR-BSDF`)

- **HAIR-BSDF-001.** For direct light, a `fibre` fragment MUST evaluate a
  BSDF factored into R, TT and TRT lobes, each a product of a
  longitudinal and an azimuthal term (Marschner et al. 2003; Chiang et al.
  2016 Eq. 1-2), in place of the surface GGX lobe. At HEAD hair-class
  surfaces exist (Phase 1) and are lit by the surface GGX lobe (P1). The
  model family is Q1.
- **HAIR-BSDF-002.** The fibre's index of refraction MUST default to 1.55,
  the value Karis 2016 (slide 26) gives for human hair, and MUST be a
  named constant in the generated Rust→GLSL constants contract, not a
  literal.
- **HAIR-BSDF-003.** Fibre absorption MUST be derived from the material's
  resolved colour (albedo × the tint the translate step already applies)
  through a published mapping, and MUST NOT require any new authored field.
  The real-time model takes Karis 2016's absorption, a power of the colour
  whose exponent depends on the angles (slides 28 and 32). Chiang et al.
  2016 §4.2, Eq. 9, is for the offline reference only: it was fitted to a
  path-traced hair volume, and on one fibre without the bounces between
  fibres it transmits far more than the colour, so dark hair washes out
  (`scripts/hair-fibre-check.py`). The input MUST be clamped into (0, 1];
  FO3/FNV's ×2 tint overlay can exceed 1 (§6, row 2).
- **HAIR-BSDF-004.** The longitudinal widths of the three lobes MUST come
  from the canonical `roughness` through one documented mapping (Karis 2016,
  slide 43); the azimuthal distributions are that model's fixed ones. No
  authored scalar of FNV, FO3, Oblivion, Skyrim SE or FO4 could be shown to describe
  hair (Phase 0: [design § Class and carriers](../engine/hair-shading.md#class-and-carriers);
  the FO4 smooth-spec maps were not read), so the translate step MUST set a
  hair-class material's roughness to one named constant, except where
  HAIR-CLS-015 supplies an authored value.
- **HAIR-BSDF-005.** The BSDF MUST NOT create energy: a Rust `f64` mirror
  of the GLSL MUST pass a white-furnace test (`hair_bsdf_white_furnace_never_exceeds_unity`,
  new, beside `anisotropic_ggx_reduces_to_the_isotropic_ndf_at_zero_anisotropy`
  in `crates/renderer/src/vulkan/scene_buffer/shader_contract_tests.rs`)
  over incident angles and the clamped absorption range of HAIR-BSDF-003.
- **HAIR-BSDF-006.** The BSDF MUST return finite, non-negative values for
  every input in its clamped domain, pinned by a mirror test
  (`hair_bsdf_is_finite_over_the_clamped_domain`, new).
- **HAIR-BSDF-007.** Light scattered between fibres (the volume of a hair
  style) MUST be approximated as the design chooses (Karis 2016 uses a
  wrapped diffuse term with absorption from the shadow path length, and
  calls it "a giant artistic hack"), and the design MUST say how, with its
  source.
- **HAIR-BSDF-008.** GI and reflection rays that hit a hair-class surface
  SHOULD shade it with the same BSDF or with a diffuse proxy, and the design
  MUST name which, with the mirror test that pins it.
- **HAIR-BSDF-009.** Hair-class fragments MUST NOT also evaluate the
  anisotropic GGX lobe or the Disney sheen lobe; the three lobes are the
  whole specular response.

- **HAIR-BSDF-010.** Strand variation SHOULD vary the highlight's shift or
  roughness between strands, observable as a non-zero A6 difference image
  with strand variation on and off, on a card whose strand variation input
  is not `default`.
- **HAIR-BSDF-011.** The longitudinal shift of the R, TT and TRT lobes MUST
  be a set of named constants citing the model they come from, applied
  toward the root as the strand direction orients it.
- **HAIR-BSDF-012.** Light reaching a fragment MUST be attenuated by a
  non-increasing function of its layer depth, so inner cards are never
  brighter than outer cards under the same light.
- **HAIR-BSDF-013.** The colour fed to absorption MAY vary along
  root-to-tip and between strands; the size of that variation MUST come from
  an authored map or from named constants labelled as engine choices.
- **HAIR-BSDF-014.** The coverage-weighted mean of the varied colour over a
  card MUST equal the colour the translate step resolved, within the
  tolerance the design sets, pinned by a test.

### 5.4 Strand frame (`HAIR-TAN`)

- **HAIR-TAN-001.** The fibre BSDF MUST read the strand direction in one
  canonical per-vertex tangent basis chosen in the translate step, rotated
  per texel where a strand direction input exists (HAIR-DER-002); the shader
  MUST NOT pick a UV axis per game.
- **HAIR-TAN-002.** The translate step MUST choose the strand tangent from
  authored data in this order: an authored tangent stream (`BSTriShape`
  tangents, the `NiBinaryExtraData` tangent blob), then a tangent
  synthesised from the UV axis the Phase 0 census finds the strands follow.
  Phase 0 found V the better axis on the labelled cards, by a small margin
  on most games, and no vanilla FO4 hair material able to name a
  `flow_texture` ([§ Strand frame](../engine/hair-shading.md#strand-frame)).
- **HAIR-TAN-003.** A `fibre` fragment whose tangent, projected onto the
  shading normal, is degenerate MUST shade as `fibre-fallback` (the surface
  lobe) rather than produce NaN, reusing the #3984 projection guard in
  `include/lighting.glsl`.
- **HAIR-TAN-004.** A `render.debug` view (new mode `hair_tangent`) MUST
  draw the strand direction the BSDF uses for hair-class fragments as colour
  and leave other fragments grey, so a wrong axis is visible in one capture.
- **HAIR-TAN-005.** A debug command MUST report the per-frame count of
  `fibre-fallback` fragments (HAIR-TAN-003), the numerator of the fibre
  fallback rate (§8).

### 5.5 Shadows through hair (`HAIR-SHD`)

- **HAIR-SHD-001.** (withdrawn, rev 4) — replaced by HAIR-SHD-009.
- **HAIR-SHD-002.** (withdrawn, rev 4) — HAIR-SHD-009 uses no random number.
- **HAIR-SHD-009.** A shadow ray that crosses a hair-class surface MUST keep
  `1 − coverage` of its light at that hit, with no random accept or reject,
  whether the card is authored alpha-tested or blended. The rule for
  non-hair surfaces is not set here (#7767 owns lit blends).
- **HAIR-SHD-003.** The visibility through a stack of `n` hair cards of
  coverage `αᵢ` MUST equal `Π(1 − αᵢ)` within the tolerance the Cornell rung
  (HAIR-OBS-002) declares, for `n` up to `MAX_ALPHA_SKIP_LAYERS`.
- **HAIR-SHD-004.** When the walk exhausts `MAX_ALPHA_SKIP_LAYERS` inside
  hair, the segment MUST NOT be reported fully lit by default; the design
  MUST choose the exhaustion value (for example, the transmittance
  accumulated so far). Phase 0 found the walk rarely reaches the shared
  budget on the Wave 1 close-ups, so hair gets no budget of its own
  ([§ Shadow-walk depth in hair](../engine/hair-shading.md#shadow-walk-depth-in-hair-hair-shd-004-2026-12-06)).
- **HAIR-SHD-005.** Hair MUST stay in its render layer's opaque visibility
  bucket (`VISIBILITY_LAYER_DYNAMIC_ACTOR` for actor draws, P6); the
  feature MUST NOT add a visibility bit.
- **HAIR-SHD-006.** The TT lobe's visibility MUST be attenuated by the
  hair cards of the same instance between the shading point and the light
  (other than the shaded triangle), which the own-instance skip of P7
  removes today for transmission rays. A Cornell rung MUST show a
  back-lit stack's TT radiance falling monotonically with layer count.
- **HAIR-SHD-007.** The shadow cost of HAIR-SHD-009 SHOULD be bounded by
  the existing `AdaptiveRayBudget` tiers, without a new budget class.
- **HAIR-SHD-008.** A debug command MUST report the per-frame count of
  shadow rays that exhaust `MAX_ALPHA_SKIP_LAYERS` inside hair
  (HAIR-SHD-004), the numerator of the shadow walk exhaustion metric (§8).
- **HAIR-SHD-010.** A hair card 0.03 units above skin MUST cast a shadow on
  the skin below it, shown by a Cornell rung. The value is an engine choice:
  Phase 0 found no smallest card-to-head gap, because cards cross the skin
  ([engine design § card-to-head gap](../engine/hair-shading.md#card-to-head-gap-hair-shd-010-2026-12-06)).
  **Phase 2: verify** it far from the render origin, where a shadow ray starts
  up to 0.125 units off the surface it leaves.

### 5.6 Core and fringe (`HAIR-EDGE`)

- **HAIR-EDGE-001.** Every hair-class draw MUST draw its core as solid
  geometry that writes depth and keeps a stable surface identity, whatever
  the authored alpha test and blend state (P9, P10).
- **HAIR-EDGE-002.** Every hair-class draw MUST draw its fringe blended by
  its coverage, depth-tested against the core, writing no depth.
- **HAIR-EDGE-003.** The core threshold MUST come from one documented rule
  over the authored alpha state, the rule of the design's
  [§ Core threshold](../engine/hair-shading.md#core-threshold-hair-edge-003-2026-12-06), and
  `mat.dump` MUST print the value with whether it was authored or an engine
  constant.
- **HAIR-EDGE-004.** Hair coverage in raster MUST NOT depend on a random
  value or the frame index.
- **HAIR-EDGE-005.** The design MUST name which G-buffer attachments the
  fringe writes, and a pipeline-state test MUST pin that choice (P11).
- **HAIR-EDGE-006.** Fringe order MUST stay what the renderer does today:
  draws sorted back to front, triangles inside a draw in index order, no
  order-independent transparency.
- **HAIR-EDGE-007.** A hair draw whose material alpha is below 1 (a fade or
  cloak effect) MUST NOT be drawn with a solid core; it keeps today's
  blended path, so a faded actor's hair fades with it.

### 5.7 Temporal stability (`HAIR-TMP`)

- **HAIR-TMP-001.** (withdrawn, rev 4) — replaced by HAIR-EDGE-001 and -002.
- **HAIR-TMP-002.** Hair-class fringe fragments MUST write
  `min(coverage, 0.9)` to the FSR reactive mask, as blended fragments do
  today (P8); a test MUST pin it for the hair class.
- **HAIR-TMP-003.** On a still camera over the Wave 1 close-ups, the
  frame-to-frame luminance variance of hair pixels (selected by the hair
  class, not by colour) under `--upscaler taa` and under FSR SHOULD NOT
  exceed the Phase 0 baseline by more than the tolerance rule of the design's
  [§ A7](../engine/hair-shading.md#a7-temporal-stability-hair-tmp-003). Phase 0 found that TAA's
  mesh-ID test is not the limit on hair and the blend opt-out is
  ([§ TAA history on hair](../engine/hair-shading.md#taa-history-on-hair-hair-tmp-003-2026-12-06)).
- **HAIR-TMP-004.** After a pinned camera pan over a Wave 1 close-up, hair
  edge pixels SHOULD match a still capture at the same pose within the
  tolerance the design sets ([§ HAIR-TMP-004](../engine/hair-shading.md#hair-tmp-004-pan)), so the fringe leaves no trail.

### 5.8 Detail at distance (`HAIR-LOD`)

- **HAIR-LOD-001.** Below the projected size the design sets
  ([§ Distance threshold](../engine/hair-shading.md#distance-threshold-hair-lod-001-2026-12-06)), hair SHOULD take a
  cheaper path, and the design MUST name what that path drops.
- **HAIR-LOD-002.** At the switching size, the two paths MUST differ in mean
  luminance on the hair probe by no more than the tolerance the design sets
  ([§ Distance](../engine/hair-shading.md#distance)).
- **HAIR-LOD-003.** A debug command MUST report the per-frame count of hair
  draws on each path.

### 5.9 Observability and evaluation (`HAIR-OBS`)

- **HAIR-OBS-001.** `mat.dump <entity>` MUST print the classification
  outcome (§3.3) with its signal source and §3.1 row (§2) for every
  material, in the `<field>: <value> (<signal>)` shape SSS-DX-001 uses.
- **HAIR-OBS-002.** The Cornell oracle MUST gain a hair rung: a hair-card
  probe with a known coverage stack, a front light and a back light, with
  analytic expectations for HAIR-SHD-003 and HAIR-SHD-006 and finite,
  non-zero R, TT and TRT terms (`cornell_hair_card_stack_matches_analytic_visibility`,
  `cornell_hair_fibre_lobes_are_finite_and_present`, new, in
  `byroredux/tests/cornell_rt_oracle.rs`).
- **HAIR-OBS-003.** Each fibre lobe MUST be switchable off at runtime for
  A/B (a debug flag or `render.debug` mode), so HAIR-G-002 is measured by
  difference images, not by eye.
- **HAIR-OBS-004.** `mat.set <entity> hair 0|1` MAY toggle the hair class
  on a live material for A/B; it MUST NOT be a way to classify content.
- **HAIR-OBS-005.** The paired close-up captures of
  `scripts/lighting-game-matrix.py` MUST be retained per wave as the
  before/after evidence, with the hair-class view of HAIR-TAN-004 beside
  each final image.
- **HAIR-OBS-006.** The `material_lobe` debug view
  (`crates/renderer/src/vulkan/render_debug.rs`) MUST show `fibre` and
  `fibre-fallback` primary fragments as two categories distinct from every
  existing lobe category.
- **HAIR-OBS-007.** `render.debug` MUST be able to draw root-to-tip, strand
  variation and layer depth for hair-class fragments, one view each, with
  `default` inputs shown in a colour no value uses.
- **HAIR-OBS-008.** A census command MUST report, per game and per input,
  how many hair materials ended `authored`, `derived` and `default`.

---

## 6. Deliberate deviations and risks

| # | Original behaviour | Redux behaviour | Becomes redundant | Risk and its requirement |
|---|---|---|---|---|
| 1 | Skyrim and FO4 hair is drawn by the games' own HairTint pixel shaders. Their lighting terms are not documented; nif.xml documents only the inputs (shader type 6, `Hair Tint Color`, `Hair_Soft_Lighting`, `Anisotropic_Lighting`). | A fibre BSDF from the published literature (HAIR-BSDF-001). | Texture mods that bake a highlight band into hair diffuse to fake an anisotropic look. | Baked highlights double up with the fibre R lobe and look over-shiny. HAIR-OBS-004 gives A/B; the Phase 0 baseline names the mods to watch. |
| 2 | FO3/FNV hair: the shipped HairTint pixel shader lerps from neutral 0.5 to the tint by vertex green and doubles the result. Source: the disassembly of the games' own shader packages (#6130), re-checked in Phase 0: all 240 HairTint pixel shaders in packages 003 to 019 of both games match ([engine design § hair tint](../engine/hair-shading.md#fo3--fnv-hair-tint-prd-6-row-2-2026-12-06)); no published documentation exists. | The same bake runs first, then the result feeds absorption (HAIR-CLS-004). | — | The ×2 overlay can push colour above 1, where a fibre would amplify the light passing through it. HAIR-BSDF-003 clamps the input. |
| 3 | `Hair_Soft_Lighting` "keeps [hair] from going too bright under lights" (nif.xml, S3). | Not honoured; energy is bounded by the BSDF itself (HAIR-BSDF-005). | — | Hair authored to rely on the clamp may read brighter under strong lights. Q6. |
| 4 | How the original engines treat hair alpha in their shadow passes is not documented in any source in the reference set; Redux does not depend on it. | Fractional shadow coverage (HAIR-SHD-009). | — | Rays walk through more cards, which costs time (HAIR-SHD-007) and can exhaust the walk (HAIR-SHD-004, -008). |
| 5 | Redux today: a hair-card texel blocks its coverage's share of a shadow ray (P5, `11f76d6a5`). | Fringe blocks by its coverage (HAIR-SHD-009). | — | Lighter shadows under hair and hats than the pre-M57 build showed. Expected; reviewed in the HAIR-OBS-005 captures. |
| 6 | Redux today: transmission-lobe shadow rays ignore the receiver's own instance (P7, #5249). | Hair TT is attenuated by its own cards (HAIR-SHD-006). | — | Changing a shared transport function can regress foliage and skin transmission. The change is gated to the hair class and the existing transmission tests MUST stay green. |
| 7 | Hair meshes author alpha test, blend or both; Redux today honours test or blend and drops the blend where both are set (P9). | Every hair draw is a solid core plus a blended fringe (HAIR-EDGE-001, -002). | The authored test-or-blend choice on hair. | Fringe triangles inside one mesh can blend in the wrong order (HAIR-EDGE-006). The fringe has no temporal anti-aliasing today (P11): HAIR-EDGE-005, HAIR-TMP-003. |
| 8 | The games' hair data states no strand direction, root, strand identity or depth that this PRD has confirmed (§3.4). | The engine derives them (HAIR-DER). | — | A wrong direction or root puts highlights and gradients in visibly wrong places. HAIR-DER-006 falls back to default, HAIR-OBS-007 shows it, Q11 sets the bar. Texture mods with baked highlights or dark roots can mislead the derivation. |
| 9 | One authored colour or tint per head of hair. | Colour may vary along and between strands (HAIR-BSDF-013). | — | A character's hair reads as a different colour. HAIR-BSDF-014 pins the mean; HAIR-NG-009. |

| 10 | Six Oblivion Khajiit mane styles name their material `skin`, not `Hair` (census). | They stay on the surface path, as the data authors them. | — | Khajiit manes do not shade like hair. Q3 records the alternative. |
| 11 | Fallout 4 shader flags can disagree with the material file the mesh names. | The material file decides (HAIR-CLS-011). | The NIF's shader type on such meshes. | Three hair shapes that no head-part record loads lose the class (two in `hairlong03` / `hairlong05`, one on a load screen). HAIR-OBS-001 shows why. |
| 12 | Skyrim marks Khajiit earrings, a Falmer cuirass fix and a load-screen model with Hair Tint (S1). | The earrings and the load screen are followed as authored (HAIR-CLS-002); the 3 cuirass shapes are not (HAIR-CLS-016). | The shader type on those 3 shapes, which are solid armour plate on screen. | A mod that ships hair, such as an equippable wig, with its texture inside an `armor` folder would lose the class. HAIR-OBS-001 shows why. |

---

## 7. Per-game scope and acceptance

### 7.1 Per-game scope

Waves follow the strength of each game's hair signal and the engine tiers
in [game-compatibility.md](../engine/game-compatibility.md#per-game-support-detail).
Every wave reuses the same BSDF and shadow path; only the translate rules
differ.

| Game | In scope | Why / wave |
|---|---|---|
| Oblivion | yes | Wave 3. The material name `Hair` (S12) is the signal; it covers 45 of the 57 `HAIR` models. No `HairShaderProperty` (S9) is authored. NPCs spawn with hair through the resumable runtime (`runtime.rs`). |
| Fallout 3 | yes | Wave 2. Same authored bit as FNV (S6) and the same runtime; adds no new translate rule. |
| Fallout: New Vegas | yes | Wave 1. Engine reference title; S6 is authored on the vanilla hair shaders and already crosses the import boundary (#6130). |
| Skyrim (LE / SE / AE) | yes | Wave 1 for SE (S1 is the most explicit hair signal of any title); LE and AE share the data and join in Wave 2 with no new rule. |
| Fallout 4 | yes | Wave 2. Needs the BGSM `bHair` sink (S5) and the S1/S5 agreement check. |
| Fallout 76 | no | No cell loader and no NPC spawn ([Game Compatibility](../engine/game-compatibility.md#per-game-support-detail)); the S2 normalisation already exists, so FO76 joins when its actors render. |
| Starfield | yes (Q12) | Wave 3. The signal is S10 (HAIR-CLS-014) and its authored values feed the fibre model (HAIR-CLS-015). Starfield actors must render before A2 and A6 can run there ([Game Compatibility](../engine/game-compatibility.md#per-game-support-detail)). |

### 7.2 Acceptance

A scenario passes when every listed observable holds. Game data is the
user's own installation; nothing is checked in.

| # | Scenario | Runs as | Data | Pass rule |
|---|---|---|---|---|
| A1 | Classification per signal | `cargo test -p byroredux --bin byroredux hair_class` (new, in `material_translate/hair_class_tests.rs`: `skyrim_hair_tint_sets_hair_class`, `fo3nv_hair_bit_sets_hair_class`, `fo4_hair_flag_sets_hair_class`, `hair_keyword_path_without_signal_has_no_hair_class`, `bgsm_hair_flag_sets_hair_class`, `fo4_material_file_overrules_shader_type`, `oblivion_hair_material_name_sets_hair_class`, `fo4_facegen_part_name_sets_hair_class`, `skyrim_hair_tint_on_armor_texture_has_no_hair_class`), run with the pinned toolchain per CLAUDE.md | Synthetic fixtures | All pass; HAIR-CLS-002, -003, -004, -006, -009, -011, -012, -013, -016 |
| A2 | Classification census | New example `hair_signal_census` in `byroredux/examples/` (it needs the BGSM merge for S5, beside `r5_check_bgsm.rs`), run per game | Vanilla archives | Hair-signal meshes classed = census count; keyword-only meshes classed = 0 (HAIR-G-001); hair-and-subsurface overlap reported (HAIR-CLS-010) |
| A3 | BSDF contract | `cargo test -p byroredux-renderer hair_bsdf` | None | HAIR-BSDF-005, -006 |
| A4 | Cornell hair rung | `cargo test --release -p byroredux --test cornell_rt_oracle -- --ignored --nocapture cornell_hair` | None (RT device) | HAIR-SHD-003, -006, -009, -010, HAIR-OBS-002, HAIR-LOD-002 |
| A5 | Live classification | `BYRO_DEBUG_SERVER=1` release build with `--bench-hold` on the game's `lighting-game-matrix.py` scene, then `byro-dbg`: `mat.dump <hair entity>`, `render.debug hair_tangent`, `screenshot hair_tangent.png` | Wave's games | Outcome `fibre` with the expected source; no grey hair pixels in the tangent view |
| A6 | Close-up pairs | `python3 scripts/lighting-game-matrix.py <game>` before and after, under `xvfb-run -a` when headless | Wave's games | Captures retained (HAIR-OBS-005); lobe-off difference images non-zero for R, TT, TRT (HAIR-G-002) |
| A7 | Temporal stability | Same scene, still camera, `--upscaler taa` then FSR, 64-frame captures at the pinned pose | Wave 1 | HAIR-TMP-003 |
| A8 | Cost | `cargo run --release -- --game <profile> --cell <scene> --bench-frames 300` with pinned `--camera-pos` / `--camera-forward`, against a same-machine control of the pre-feature commit ([How to run a bench](../../ROADMAP.md#how-to-run-a-bench)) | Wave 1 | Delta within the Phase 0 budget (HAIR-G-005) |
| A9 | Existing gates | `cargo test -p byroredux-renderer --lib`, the existing `cornell_rt_oracle` rungs, `scripts/check-shader-artifacts.sh` | None | Unchanged results; transmission and alpha-coverage tests green (§6 row 6) |
| A10 | Derived-input accuracy | `hair_input_census` (new example, beside `hair_signal_census`) against a hand-labelled sample: a few strand directions and the root end per card, stored as coordinates and angles keyed by asset path, no texture data | Vanilla archives, per wave | Q11's bar for direction and root; provenance shares reported (HAIR-G-007, HAIR-OBS-008) |
| A11 | Preparation contract | `cargo test` on the preparation code (`hair_derive`, new): determinism, cache key, default equivalence, colour mean, authored-map precedence | Synthetic fixtures | HAIR-DER-007, -009, -011, -013, HAIR-BSDF-014 |
| A12 | Edges | `cargo test -p byroredux-renderer hair_edge` (new, pipeline state) plus A6 close-ups with `mat.dump` | Wave 1 | HAIR-EDGE-001 to -007 |
| A13 | Mod-supplied map | A synthetic loose-file map over a vanilla hair material, then `mat.dump` | One Wave 1 hair mesh | Provenance `authored` (HAIR-DER-013) |
| A14 | Crowd cost | A8's method with the world frozen, on two many-actor scenes: `TOPSCasino` (FNV) and `Sovngarde01` (Skyrim SE), `hair-baseline.py cost <game> --views crowd` | Wave 1 | Cost and per-path draw counts published (HAIR-LOD-001, -003) |

---

## 8. Metrics

Definitions only; the numbers are published in the M57 row of the
[Tier 8 table](../../ROADMAP.md#tier-8--visual-fidelity-stretch-post-tier-4-horizon)
and, for cost, beside the bench of record.

| Metric | Definition | Granularity |
|---|---|---|
| Classification coverage | hair-signal meshes translated to the hair class ÷ hair-signal meshes in the census | Per game, per signal family |
| False classification | meshes with no signal translated to the hair class (must be 0) | Per game |
| Fibre fallback rate | `fibre-fallback` fragments ÷ hair-class fragments on the A5 scene | Per game, per scene |
| Shadow walk exhaustion | shadow rays ending at `MAX_ALPHA_SKIP_LAYERS` inside hair ÷ shadow rays hitting hair | Per scene |
| Hair temporal variance | mean frame-to-frame luminance variance over hair-class pixels, still camera | Per scene, per upscaler |
| GPU cost delta | main-render GPU ms with the feature − control, same machine and pose | Per Wave 1 scene |
| BSDF energy bound | maximum white-furnace albedo over the tested domain | Per release of the BSDF |
| Input provenance share | hair materials per provenance ÷ hair materials | Per game, per input |
| Derivation accuracy | median angular error of strand direction over labelled points; share of labelled cards with the root at the right end | Per game, on the labelled sample |
| Preparation cost | main-thread time (must be zero), worker time and bytes per prepared material | Per scene |

---

## 9. Delivery sequence

M41 (NPCs with hair) has shipped; nothing else blocks Phase 0. Phase 2
builds on the ray half of #7767. M51's path tracer
([path-tracing-reference-mode.md](path-tracing-reference-mode.md)), when it
exists, is the natural reference for the fibre model and is not a
dependency. M56's classification phase
([subsurface-scattering.md](subsurface-scattering.md)) adds its class field
to the same canonical `Material`; whichever lands first, the second extends
the same `mat.dump` line (HAIR-CLS-010, HAIR-OBS-001). M56 is the sibling
for face close-ups; the two share the A6 captures but not code. Every §10
item is decided before approval, so no phase decides one.

**Phase 0 — Census, proof of the derived inputs, baseline and design (no
engine code).** Tooling is examples and scripts only. Count, per game, every
signal of §3.1 on the vanilla hair, beard and creature meshes, with each
mesh's alpha test, blend, z-write and vertex colour (`dump_alpha`,
`material_dump`, `hair_signal_census`). Prototype the derivations of §3.4
offline on real cards from every in-scope game and score them on the
labelled sample (A10): this is the phase that can shrink the later ones.
Close the **Phase 0: verify** items: S1/S5 agreement on FO4 (S5), S9 and
Oblivion's signal (HAIR-CLS-005), creature fur signals (HAIR-CLS-007), the
authored roughness carrier (HAIR-BSDF-004), the strand axis and FO4 flow
maps (HAIR-TAN-002, §3.4), hair layer depth (HAIR-SHD-004), TAA rejection on
hair (HAIR-TMP-003), FO4's `F4SF1` `Hair` bit (S11) and `HDPT` numbering
(S7), the FO3 / FNV HairTint disassembly (§6 row 2), and Starfield (S10; closed in
revision 9: found). Revision 7 adds the FaceGen link against each NPC's
part list (HAIR-CLS-013, closed in revision 9: it holds) and the cuirass shapes of §6 row 12.
Capture the A6 and A7 baselines and the A8 control; set the cost budgets,
tolerances, core threshold rule and distance threshold. Write
`docs/engine/hair-shading.md` and register it. Exit: the census table with
counts per game, the A10 scores per input and game, and the design are
checked in, and the baselines are retained.

**Phase 1 — Classification and observability (Wave 1).** HAIR-CLS-001, -002,
-004, -006, -008, -010, -011, -016; HAIR-OBS-001, -004, -005, -006; the `hair_tangent` view
(HAIR-TAN-004). The renderer still shades the class with the surface lobe.
Exit: A1 passes for the requirements this phase lists; A2 reports 100 % coverage and 0 false classification on
Skyrim SE and FNV.

**Phase 2 — Edges and shadows (Wave 1).** HAIR-EDGE-001 to -007,
HAIR-SHD-003 to -005 and -007 to -010, HAIR-TMP-002 to -004, HAIR-OBS-002
(shadow half). Exit: A12 passes; the shadow half of A4 passes; the walk
exhaustion metric is published; A7 is within tolerance under TAA and FSR on
both Wave 1 games.

**Phase 3 — Fibre model and strand direction (Wave 1).** HAIR-BSDF-001 to
-009 and -011, HAIR-TAN-001 to -003 and -005, HAIR-SHD-006, HAIR-DER-001,
-002, -006 to -012 and -014, HAIR-OBS-002 (BSDF half), HAIR-OBS-003. Exit:
A3 passes; A4 passes except its distance case; A11's determinism, cache and
default tests pass; A6 lobe-off differences are non-zero on Skyrim SE and
FNV; A10 meets Q11's bar for direction and for root end, or the input that
misses is recorded as default (root end already is, on every game but
Oblivion); A8's delta is published and within budget; the preparation-time
budget of HAIR-DER-014 is set.

**Phase 4 — Remaining inputs, colour and distance (Wave 1).** HAIR-DER-003
to -005 and -013, HAIR-BSDF-010 and -012 to -014, HAIR-LOD-001 to -003,
HAIR-OBS-007, -008. Exit: A10 publishes a score or a recorded default for
every input; the rest of A11, A4's distance case and A13 pass; A14's numbers
are published.

**Phase 5 — Waves 2 and 3, beards, brows and fur.** HAIR-CLS-003 and -009
(FO4), HAIR-CLS-005 and -013 (record source, FO4, per Q3), HAIR-CLS-012
(Oblivion), FO3 and Skyrim LE / AE through
the Wave 1 rules, Oblivion, Starfield (HAIR-CLS-014, -015), beards and
brows per Q3, creature fur per Q5 (HAIR-CLS-007). Exit: A2 at 100 % coverage
and 0 false classification for every in-scope game, with A5 and A6 retained
and A10 published for each.

---

## 10. Decisions required

1. **Q1 — Which fibre model is the real-time default?** Recommended: a
   real-time approximation of the Marschner R/TT/TRT factorisation in the
   style of Karis 2016 (Gaussian longitudinal terms, single-lobe TRT, fixed
   IOR), parameterised by Chiang et al. 2016's colour (Eq. 9) and roughness
   (Eq. 7-8) mappings so existing albedo and tint drive it; Chiang's full
   model (near-field azimuthal integral, energy-conserving fourth lobe) is
   the offline reference the mirror tests and M51 compare against. Its
   consequence: one cheap direct-light evaluation per light, and a known,
   cited approximation error. Alternative A: Chiang's model in the raster
   pass, which is what the ROADMAP row's "Disney's hair shading model as
   the simpler default" names. Consequence: the row's premise is inverted,
   since Chiang et al. present it as a model "for production path tracing"
   (its title) built for many samples per pixel; its per-light cost is
   higher than the Karis approximation, not lower. Choosing it means
   re-wording the ROADMAP row and budgeting for that cost. With the
   recommendation the row also changes ("Disney's hair shading model as the
   simpler default" becomes "Karis-style approximation, Chiang as the
   reference"). Alternative B: drive the existing anisotropic GGX lobe from
   the S4/S5 enable bits. Consequence: cheapest and already written, but has
   no TT or TRT, so it does not meet HAIR-G-002, and it is the interim that
   [material-decal-layering.md Q5](material-decal-layering.md#10-decisions-required)
   lists as its own alternative; the two PRDs' answers must match. **Decided** (2026-12-05): the recommendation (owner).
   **Amended** (2026-12-06, revision 10, owner, after the Phase 0 design):
   the real-time model takes Karis 2016's own absorption and roughness
   mappings, not Chiang's Eq. 9 and Eq. 7-8 (HAIR-BSDF-003, -004). Chiang's
   mappings stay with the offline reference.

2. **Q2 — May M57 spend one of the last free `material_flags` bits?**
   `GpuMaterial.materialFlags` has bits 25–31 free at HEAD on 2026-12-05
   (`material_flag::EFFECT_LI_SHIFT` docs, `crates/renderer/src/vulkan/material.rs`);
   M56, M59 and M61 will each want material state in `GpuMaterial` too.
   Recommended: yes, one bit, set by the translate step from the hair class
   (HAIR-CLS-010), orthogonal to `material_kind` and to M56's subsurface
   class. Consequence: kind 6 keeps its Skyrim tint semantics, FO3/FNV and
   record-sourced hair need no fake kind, the flag joins the generated
   constants contract, and six bits remain for the sibling milestones.
   Alternative A: a new `GpuMaterial` shading-model field shared with M56
   (surface / fibre / the subsurface classes). Consequence: no flag spent,
   but a new `GpuMaterial` field, which under the M59 PRD's lane rule
   ([material-decal-layering](material-decal-layering.md) MDL-GPU-002/003,
   MDL-GPU-008) is one GLSL declaration plus its tests, not a lockstep
   change, and a
   revision of [subsurface-scattering.md](subsurface-scattering.md), whose
   class is a separate field today. Mapping every game's hair to
   `material_kind` 6 is not an alternative: kind 6's tint multiply would
   then run on FO3/FNV hair whose tint is already baked into vertex colour,
   which needs the per-source exception HAIR-CLS-008 forbids. **Decided** (2026-12-05): the recommendation (owner).

3. **Q3 — Which head parts count as hair for the `record` source?**
   Recommended: `HDPT` types 3 (Hair) and 4 (Beard), and every
   `HAIR` record; brows (type 6) only if the Phase 0 census shows they are
   alpha cards rather than painted face geometry. Consequence: beards and
   hair shade alike; brows wait for data. Alternative: type 3 and `HAIR`
   only. Consequence: beards keep the surface lobe beside fibre hair on
   the same face, the mismatch this milestone exists to remove. On Skyrim
   and FO4 the answer affects only the head-part fallback (HAIR-CLS-005),
   and FO4 waits for the S7 numbering check. **Decided** (2026-12-05): the recommendation (owner).
   **Narrowed** (2026-12-05, revision 7, owner), from the census: the record
   source applies to Fallout 4 only (types 3 and 4 and their `HNAM` extras),
   and no `HAIR` record sets the class. Alternative not taken: also class an
   Oblivion `HAIR` model whose material is named `skin`. Consequence: the
   six Khajiit manes shade as hair and the horns still do not, at the cost
   of a rule that reads a skin-shader name as hair.

4. **Q4 — How are hair edges drawn?** Recommended: a solid core drawn with
   depth, with a soft fringe blended over it (HAIR-EDGE). Consequence: soft
   silhouettes with no added noise; wrong blend order inside one mesh and
   an unsmoothed fringe are the risks (§6 row 7). Alternative A: dithered
   (stochastic) alpha resolved by TAA / FSR (Enderton et al. 2010).
   Consequence: order independence, but TAA rejects history exactly where
   the dither needs it. Alternative B: order-independent transparency
   (M38.2). Consequence: M57 depends on it. Alternative C: keep today's
   authored test or blend. Consequence: hard edges wherever both are
   authored (P9). **Decided** (2026-12-05): the recommendation (owner).

5. **Q5 — Is creature fur in M57?** Recommended: only where a creature's
   own mesh or material carries a §3.1 signal (HAIR-CLS-007), so fur ships
   when data supports it. Consequence: possibly no fur at all if the
   census finds none. Alternative: fur out of M57 entirely. Consequence: a
   simpler Phase 4, and a later milestone has to repeat the census. **Decided** (2026-12-05): the recommendation (owner).

6. **Q6 — Honour `Hair_Soft_Lighting` (S3)?** Recommended: no; record it
   as deviation 3 and rely on the BSDF's energy bound. Consequence: one
   less authored flag to interpret, at the risk of brighter Skyrim hair
   under strong lights. Alternative: map the flag to a reduced R-lobe
   weight. Consequence: an invented constant with no source for its value,
   which the no-guessing rule forbids unless Phase 0 finds one. **Decided** (2026-12-05): the recommendation (owner).

7. **Q7 — Cards or generated strands?** Recommended: shade the authored
   cards. Consequence: every game's hair works with its own geometry, on the
   hardware the engine targets. Alternative: generate strands from the
   cards. Consequence: geometry no game authored, with no data to build it
   from, and a much larger ray-tracing cost. **Decided** (2026-12-05): cards
   (owner).

8. **Q8 — May the engine derive hair data from the games' assets?**
   Recommended: yes, labelled by provenance, with a default fallback (§3.4).
   Consequence: the strand direction, root and depth cues the reference
   relies on become possible, and colour may vary around the authored value.
   Alternative: authored data only. Consequence: a lighting-model upgrade;
   hair keeps one direction guess and one flat colour. **Decided**
   (2026-12-05): yes (owner).

9. **Q9 — Is hair motion part of M57?** Recommended: no; plan it separately
   alongside the physics work. Consequence: hair still moves only as its
   bones are animated. Alternative: include it. Consequence: M57 depends on
   physics work with no hair data to drive it. **Decided** (2026-12-05):
   separate plan (owner).

10. **Q10 — How does a mod supply an authored hair map?** Recommended: an
    opt-in descriptor file the mod ships, naming the diffuse texture and its
    maps, read from the same archives and loose folders as textures, and
    specified in the Phase 0 design. Consequence: nothing binds by accident,
    and mod authors write one extra file. Alternative A: a fixed filename
    suffix beside the diffuse. Consequence: simpler to author, but a naming
    rule silently binds any file that matches. Alternative B: no mod channel
    in M57. Consequence: HAIR-DER-013 and A13 are withdrawn. **Decided** (2026-12-05): the recommendation (owner).

11. **Q11 — When is a derivation proven, and what if it is not?**
    Recommended, as engine choices with no external source: at least 20
    labelled cards per game, chosen before the prototype runs; a card passes
    direction when its median angular error is at most 15°, and at least
    80 % must pass; the root is at the right end on at least 90 %; an input that misses its bar
    ships as `default` for every card, and the requirements that depend on it
    are withdrawn in the next revision. Consequence: the bar is fixed before
    the results are seen. Alternative: set the bar after Phase 0's first
    measurements. Consequence: a bar that can be fitted to what was achieved. **Decided** (2026-12-05): the recommendation (owner).
    **Amended** (2026-12-06, revision 8, owner, after the labelling): the direction bar is a median angular error of at most 25°,
    not 15°, because the owner's own strokes on one card differ by 11–21°
    (`docs/engine/hair-shading.md`), so a 15° bar sat inside the labelling
    noise. The sample is the first 20 cards, in the dealing's rank order, that
    are hair: a card marked not hair, or that has no texture or no strands to
    follow, leaves the sample and the next rank takes its place, so the dealing
    reaches rank 100 (`hair_input_census` `RESERVE`, a prefix of the earlier
    dealing). The 80 % and 90 % shares and the `default` fallback are
    unchanged.
    **Amended** (2026-12-06, revision 10, owner): Oblivion's strand direction
    is derived under the same confidence rule as the other games, although
    with the cards the rule leaves at default counted as misses it reaches
    70 %, under the 80 % share. The rule keeps 14 of its 20 cards, all within
    the bar
    ([engine design § Derivation prototype](../engine/hair-shading.md#derivation-prototype-a10-2026-12-06));
    the cut was chosen on this sample. The exception is for Oblivion's
    direction only.
    **Decided** (2026-12-06, revision 9, owner, after the A10 prototype): the
    root-end bar counts the whole sample, as it was written: the root is at
    the right end on at least 90 % of the 20 cards, and a card on which no
    root end is derived counts as a miss. The prototype
    ([engine design § Derivation prototype](../engine/hair-shading.md#derivation-prototype-a10-2026-12-06))
    found no single cue at 90 %; the three-cue majority is right on 14 / 14 /
    19 / 15 / 12 of the 18 / 18 / 20 / 20 / 17 cards with a labelled root
    (FNV, FO3, Oblivion, Skyrim SE, FO4), so on this sample only Oblivion
    passes, on a UV convention FO4 does not share, and the root end ships as
    `default` for the other four games. The cards where all three cues agree
    are right on 100 / 100 / 100 / 80 / 82 % but are 7 / 7 / 14 / 10 / 11 of
    20; that reading was offered and not chosen. No second
    labelling set is required (owner, same day: over a hundred cards are
    labelled, and the strands do not need tagging one by one). Consequence:
    the first set is both what the rules were written against and what they
    are scored on, so a pass shows a rule is plausible on that sample, not
    that it generalises; the confidence rule (derive where the cues agree,
    else `default`) is what guards the rest.

12. **Q12 — Does Starfield join M57, and how far?** Phase 0 found a signal
    (S10), so the condition in §7.1 is met; whether to act on it is a scope
    question. Recommended: yes, Wave 3, classification only (HAIR-CLS-014).
    Consequence: Starfield hair takes the class where the game's materials
    say so, and renders with the shared fibre model and derived inputs; the
    authored parameters stay unread. Alternative A: also read the authored
    values (`Roughness`, the transmission scales, the edge mask, `Tangent`)
    as Starfield's inputs to HAIR-BSDF-004, HAIR-EDGE and HAIR-TAN.
    Consequence: the first game whose hair data is richer than the
    derivation, at the price of a per-field canonical mapping and a second
    reader; it needs its own requirements and the semantics of the fields
    confirmed first. Alternative B: out for now. Consequence: Starfield hair
    keeps the surface lobe until Starfield actors render well enough to judge
    it. **Decided** (2026-12-06, revision 9): Alternative A (owner). Wave 3,
    with the authored values read (HAIR-CLS-015); the per-field mapping and
    the confirmation of what each field does come before Phase 5, as
    HAIR-CLS-015 says.

---

## 11. Document map

| Need | Go to |
|---|---|
| Translate-once rule and canonical `Material` | [NIFAL](../engine/nifal.md#1-the-three-tier-model) |
| How a material class converged before (glass) | [Canonical Material Abstraction](../engine/material-abstraction.md) |
| `GpuMaterial` fields and flags the class lands in | [Shader Pipeline](../engine/shader-pipeline.md#gpumaterial--448-bytes-ssbo-set-1-binding-13) |
| Existing BSDF lobes | [Vulkan Renderer § Disney BSDF](../engine/renderer.md#disney-bsdf) |
| Shadow transport and visibility buckets | [Physical Lighting Backbone](../engine/physical-lighting-backbone.md#runtime-contract) |
| RT noise seed for stochastic coverage | [Shadow Pipeline Trade-offs](../engine/shadow-pipeline-tradeoffs.md#4-24-bit-masked-frame-counter-as-rt-noise-seed) |
| TAA and FSR mask contracts | [Vulkan Renderer § TAA](../engine/renderer.md#taa-m375), [FSR 3.1 plan §1.4](../engine/fsr3-upscaler-integration-plan.md#14-fsr-input-contracts) |
| Captures, Cornell oracle, A/B method | [Renderer Evaluation](../engine/renderer-evaluation.md) |
| Per-game tiers | [Game Compatibility](../engine/game-compatibility.md#per-game-support-detail) |
| Sibling skin / eye class and `mat.dump` provenance shape | [subsurface-scattering.md](subsurface-scattering.md#51-classification-at-the-translation-boundary-sss-cls) |
| Anisotropic lobe on non-hair content | [material-decal-layering.md](material-decal-layering.md#56-anisotropic-specular-mdl-ani) |
| Path-traced reference for the fibre model | [path-tracing-reference-mode.md](path-tracing-reference-mode.md) |
| M38.2 OIT deferral | [roadmap history](../archive/roadmap-history.md) |
| Derive-and-cache precedent for a missing map | [exal-terrain-height.md § Disk cache](../engine/exal-terrain-height.md#disk-cache) |
| What may not be committed | [LEGAL § Contributors](../../LEGAL.md#contributors) |
| Hair motion's neighbour | [PHYSAL](../engine/physal.md) |
| Fibre model, strand frame, derived inputs, thresholds | [hair-shading.md](../engine/hair-shading.md#design-2026-12-06-proposed) |
| Live milestone state and published metrics | [ROADMAP.md](../../ROADMAP.md) |

### 11.1 External sources

| Source | Used for |
|---|---|
| S. R. Marschner, H. W. Jensen, M. Cammarano, S. Worley, P. Hanrahan, "Light Scattering from Human Hair Fibers", ACM TOG 22(3), SIGGRAPH 2003. <https://doi.org/10.1145/882262.882345> | R / TT / TRT factorisation |
| E. d'Eon, G. Francois, M. Hill, J. Letteri, J.-M. Aubry, "An Energy-Conserving Hair Reflectance Model", Computer Graphics Forum 30(4), EGSR 2011. <https://doi.org/10.1111/j.1467-8659.2011.01976.x> | Energy-conserving longitudinal term, arbitrary lobe count |
| M. J.-Y. Chiang, B. Bitterli, C. Tappan, B. Burley, "A Practical and Controllable Hair and Fur Model for Production Path Tracing", Computer Graphics Forum 35(2), Eurographics 2016. <https://media.disneyanimation.com/uploads/production/publication_asset/152/asset/eurographics2016Fur_Smaller.pdf> | Eq. 1-2 factorisation, §3 fourth lobe, §4.1 roughness (Eq. 7-8), §4.2 colour → absorption (Eq. 9) |
| B. Karis, "Physically Based Hair Shading in Unreal", SIGGRAPH 2016 course *Physically Based Shading in Theory and Practice*. <https://blog.selfshadow.com/publications/s2016-shading-course/karis/s2016_pbs_epic_hair.pdf> | R / TT / TRT (slides 7-12), Gaussian longitudinal terms (slide 18), IOR 1.55 (slide 26), wrapped-diffuse multiple scattering, "a giant artistic hack" (slide 39) |
| E. Enderton, E. Sintorn, P. Shirley, D. Luebke, "Stochastic Transparency", I3D 2010. <https://www.cse.chalmers.se/~d00sint/StochasticTransparency_I3D2010.pdf> | Q4 alternative A |
| REDmodding wiki, "Hair and skin material properties". <https://wiki.redmodding.org/cyberpunk-2077-modding/for-mod-creators-theory/materials/configuring-materials/hair-and-skin-material-properties> | §3.5 maps, profile gradients, vertex colour |
| REDmodding wiki, "Hair: use Cyberpunk's materials". <https://wiki.redmodding.org/cyberpunk-2077-modding/modding-guides/npcs/guides-all-about-hair/hair-use-cyberpunks-materials> | §3.5 card stacks |
| REDmodding wiki, "Vertex color and hair". <https://wiki.redmodding.org/cyberpunk-2077-modding/for-mod-creators-theory/3d-modelling/hair-modeling-beginner-tutorial/vertex-color-and-hair.md> | §3.5 inner and outer layers, flow as tangent map |
| B. Wronski, "Hair rendering trick(s)", 2014. <https://bartwronski.com/2014/07/20/hair-rendering-tricks/> | §3.5 core-then-fringe prototype |
| NVIDIA Developer Blog, "Render Path-Traced Hair in Real Time with NVIDIA GeForce RTX 50 Series GPUs". <https://developer.nvidia.com/blog/render-path-traced-hair-in-real-time-with-nvidia-geforce-rtx-50-series-gpus> | §3.5 strand primitive hardware |
| niftools `nif.xml` (<https://github.com/niftools/nifxml>; local copy `/mnt/data/src/reference/nifxml/nif.xml`) | S1–S4, S6, S9 |
| ousnius, Material Editor, `MaterialLib/BGSM.cs` and `Main.cs` (<https://github.com/ousnius/Material-Editor>; local copy `/mnt/data/src/reference/Material-Editor/`) | S5 |
| UESP, `Skyrim Mod:Mod File Format/HDPT` and `Oblivion Mod:Mod File Format/HAIR` (local dump `/mnt/data/src/reference/uesp-wiki/`) | S7, S8 |
| Construction Set wiki, *Working With Nifs 301: Properties Breakdown* (local dump `/mnt/data/src/reference/cs-uesp-wiki/`) | S12 |
| Creation Kit wiki, `GetType - HeadPart` (SKSE); Fallout 4 CK wiki, `HeadPart`; GECK wiki, `Hair` (local dumps under `/mnt/data/src/reference/`) | S7, S8 |

---

## 12. Revision and review log

| Rev | Date | Change | Review |
|---|---|---|---|
| 1 | 2026-11-01 | First draft | — |
| 2 | 2026-11-01 | Review round 1 folded in: HEAD fixes (P3 blend rule, P4 ray flags, P8 FSR mask, Skyrim/FO4 hair spawn path); FO4 `F4SF1` Hair bit (S11, HAIR-CLS-009); record-signal citations (UESP HDPT/HAIR, GECK Hair); HairTint disassembly sourcing; split HAIR-TAN-005, HAIR-SHD-008, HAIR-OBS-006; HAIR-TMP-001/-002 rewritten; M56 class alignment (HAIR-CLS-010); Q2 reframed as the flag-budget call; sibling and archive links; coordinator cross-PRD sync (sibling links and citations) | claude: revise |
| 3 | 2026-12-05 | HEAD correction after #7767: lit blends output coverage alpha for every material but glass (P3, P8, HAIR-TMP-001, §6 row 7) | — |
| 4 | 2026-12-05 | Re-planned as one pipeline (classify, prepare, render) with Cyberpunk 2077 card hair as reference (§1, §3.4, §3.5): new HAIR-DER, HAIR-EDGE and HAIR-LOD areas, HAIR-BSDF-010..014, HAIR-SHD-009/-010, HAIR-EDGE-007 for fades, HAIR-TMP-004, HAIR-OBS-007/-008, goals G-006..008, NG-009..011; withdrawn HAIR-SHD-001/-002, HAIR-TMP-001, HAIR-NG-007; HAIR-BSDF-007 SHOULD → MUST; HAIR-TAN-001/-004, HAIR-SHD-003/-007, HAIR-TMP-002 reworded; HEAD rows re-checked, P9–P11 added; phases re-cut; Q4, Q7–Q9 decided by the owner, Q10–Q11 opened | — |
| 5 | 2026-12-05 | Approved; Q1–Q3, Q5, Q6, Q10 and Q11 decided as recommended | owner: approved |
| 6 | 2026-12-05 | Active: tracking #7773, phases #7774–#7779; Phase 0's verify items filed in #7774 | — |
| 7 | 2026-12-05 | From the Phase 0 census: the material file overrules FO4 shader signals (new HAIR-CLS-011); Oblivion's `Hair` material name (S12, new HAIR-CLS-012); HAIR-CLS-011 joins Phase 1; record source narrowed to FO4 and extended to FaceGen by exact editor ID (HAIR-CLS-005, -006, new -013; S7, S8, Q3); HAIR-CLS-002, -007, -009 reworded; S1, S5, S9, S11 verify items closed; §6 rows 10–12 | owner: approved |
| 8 | 2026-12-06 | Q11 amended after the labelling, at the owner's direction: direction bar 25° (was 15°; the owner's own strokes spread 11–21°), and the sample is the first 20 cards that are hair, the dealing reaching rank 100 | owner: approved |
| 9 | 2026-12-06 | From the rest of Phase 0: Starfield's signal found (S10, new HAIR-CLS-014, Q12, §7.1); HAIR-CLS-013 measured per NPC and its verify closed; Q11 root-end bar read as the whole sample, with no second labelling set (owner: enough labelled); Q12 decided: Starfield joins Wave 3 with its authored values (HAIR-CLS-015) | owner: approved |
| 10 | 2026-12-06 | From the Phase 0 design: real-time absorption and longitudinal widths follow Karis 2016, azimuthal widths are fixed, hair roughness is an engine constant (HAIR-BSDF-003, -004, §6 row 2, Q1); HAIR-BSDF-007 no longer cites Chiang's fourth lobe, which is bounces inside one fibre; Oblivion's strand direction is derived under the confidence rule (Q11); verify items closed: S7, §3.4 inputs, HAIR-BSDF-004, HAIR-TAN-002, HAIR-SHD-004, HAIR-TMP-003 | owner: approved |
| 11 | 2026-12-06 | From the last Phase 0 checks: Skyrim armour shapes marked Hair Tint stay out of the class (new HAIR-CLS-016, HAIR-CLS-002, -006, §6 row 12, A1, Phase 1); HAIR-SHD-010 names a 0.03-unit gap; §6 row 2 verify item closed; A14 names its scenes | owner: approved |
| 12 | 2026-12-06 | The preparation-time budget of HAIR-DER-014 is set in Phase 3, not Phase 0: nothing in the engine prepares hair data yet, so Phase 0 had no time to measure (HAIR-DER-014, Phase 3 exit) | owner: approved |
| 13 | 2026-12-09 | Review round 2 folded in: Phase 1's build reflected (status line, HAIR-CLS-001, HAIR-BSDF-001, §3.1 / §3.2 re-measured at HEAD); the design linked as written (Related, §11); HAIR-BSDF-010 observable; values Phase 0 set linked to the design instead of "Phase 0 sets"; measured numbers linked, not restated; status line cut to the current revision | claude: revise |
| 14 | 2026-12-09 | Owner approved revision 13: the review round 2 corrections as folded in | owner: approved |
| 15 | 2026-12-29 | HEAD correction after the ray half of #7767 (`87cd4ce46`) and hair card coverage (`11f76d6a5`): P5 and §6 row 5 describe the fractional ray rule that now lands | — |
