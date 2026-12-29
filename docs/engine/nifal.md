# NIFAL — NIF Abstraction Layer

**NIFAL** (NIF Abstraction Layer; pronounced "NYE-fal") is the engine's
canonical translation tier — the cornerstone of cross-game compatibility.
"Abstraction" is the brand; the mechanism is **canonical translation** (per-game
`Imported*` → one resolved, game-agnostic representation). Throughout the code the
verbs stay `translate` / `canonical` / `resolve`; **NIFAL** is the name for the
layer as a whole.

**Status**: ACTIVE (opened 2026-05-28). Generalizes
[`material-abstraction.md`](material-abstraction.md) from the material slice to
the whole NIF pipeline.

**Goal**: every supported engine version (Oblivion / FO3 / FNV / Skyrim LE/SE /
FO4 / FO76 / Starfield) translates its native, per-game NIF data into **one
canonical, fully-resolved representation** through a single explicit
`translate()` boundary. The engine (ECS systems, renderer, gameplay) consumes the
canonical representation **identically for every game** — no per-game branches
downstream, no `Option` "resolve-it-later" fallbacks, no render-time heuristics.

This formalises the long-standing directives (never per-game branches in the shader; translate at the parser→Material boundary — see [`architecture.md`](architecture.md) §7; the GameVariant pattern in [`per-game-translation-survey.md`](per-game-translation-survey.md)) — which were documented but only partially realised.

---

## 1. The three-tier model

```
                 parse                       translate()                   consume
  NIF bytes ─────────────▶  Imported*  ───────────────────▶  Canonical  ─────────────▶  ECS systems
            (per-game block            (raw, per-game,        (resolved,                 renderer
             structs in                 a faithful 1:1        game-agnostic,             gameplay
             crates/nif/blocks)         decode of the wire    single convention)
                                        format)
```

| Tier | What it is | Where it lives | Rule |
|---|---|---|---|
| **Raw / `Imported*`** | A faithful, per-game decode of the NIF wire format. May carry `Option`s, raw enum discriminators, per-game quirk fields. **This tier is allowed to be messy** — it mirrors the file. | `crates/nif/src/import/` (`ImportedMesh`, `ImportedNode`, `ImportedLight`, …) | Decode only; never the engine's source of truth. |
| **`translate()` boundary** | The single function that resolves a raw `Imported*` into the canonical tier. Folds in every per-game quirk so the output is one convention. | One module per category (e.g. `byroredux/src/material_translate/`). | Exactly **one** site per category. No duplicate construction sites. |
| **Canonical** | The resolved, game-agnostic type the engine consumes. No `Option` "resolve-later" fields; every classification decided here. | The ECS component, when one already serves the role. | The single source of truth. |

### The canonical-type rule

> **Where an ECS component already serves the game-agnostic, engine-facing role,
> that component IS the canonical type.** Introduce a *new* canonical type only
> where none exists.

We deliberately do **not** add a third `Canonical*` struct that the ECS component
then copies from — that is ceremony with no new capability and an extra copy step.
The ECS components already live low in the crate graph (`byroredux_core`), are
already game-agnostic, and are already what the renderer reads. The canonical tier
is reached by (a) making the `translate()` boundary the sole producer, and (b)
removing any residual `Option`/raw leaks from the component itself.

---

## 2. Per-category leak inventory (2026-05-28)

How close each NIF data category is to the canonical contract.

### Materials — **converged (this session)**

The reference realisation. See §3. The ECS `Material`
(`crates/core/src/ecs/components/material.rs`) is the canonical type. Its boundary
is the ordered pipeline formed by `merge_external_material`,
`pack_imported_material_flags`, `translate_material`, and the final
`Material::resolve_pbr` invariant enforcement — plus a **second, post-texture-resolution
phase** for the two fields that cannot be known until texture handles exist
(#2330; see §3's *Two-phase boundary*). PBR is fully resolved
(`metalness`/`roughness` are plain `f32`, no `Option`, no render-time fallback);
glass is classified once, alpha-aware; the two previously-duplicated construction
sites both use this pipeline.

Stale notes in `material-abstraction.md` corrected: the render-side glass heuristic
(its §2 "Leak A" / §4 step-3 "still pending (b)") was already deleted, and the
`Option`-override framing of "Leak B" is now closed.

Residual gap (#2284 / MAT-D1-NEW-04, fixed 2026-08-05): six
`BSLightingShaderProperty` shading scalars (`lighting_effect_1/2`,
`subsurface_rolloff`, `rimlight_power`, `backlight_power`, `fresnel_power`) now
land on the canonical `Material`. **The GPU-side follow-up closed on
2026-08-25:** all six are present in the `GpuMaterial`, hashed in both
material-table paths, mirrored in GLSL, and consumed by the canonical direct,
glass, and GI response. Soft/rim/back feature flags and their lighting-mask /
back-light texture roles are normalized before the renderer; the shader never
asks which game or source format authored them.

`fresnel_power` reaches the light loop, the diffuse weight, glass and the eye term,
but not the environment specular: since M-LIGHT RLT-IBL-003 that term is the
split sum from the exactly integrated table, which bakes the standard Schlick
curve, so a material authored off the default power has its diffuse weight and
light-loop specular on one Fresnel curve and its environment specular on
another (#7371). Folding the power into the table is an open option, to be
measured on a non-default-power FO4 BGSM first.

That paragraph and the `Material` doc used to call this "matching the existing
`grayscale_to_palette_scale` precedent". It was not one, and the correction
(#2592 / SKY-D7-04) is what kept this section's **converged** verdict honest:
`grayscale_to_palette_scale` did not reach `Material` at all. It was captured on
`ImportedMaterial` (`asset_provider/material/merge.rs` reads it off the BGSM) and
then dropped by `translate_material` — an actual boundary omission, one tier
earlier than the #2284 fields.

**#2443 (MAT-D3-01) closed it**: `Material::grayscale_to_palette_scale` now
exists and `translate_material` copies it, so the field has caught up to the
#2284 six and the two groups really are the same shape. The 2026-08-25 GPU
follow-up added `GpuMaterial.grayscale_to_palette_scale` and applies it as a
bounded blend in both effect-shader and lit BGSM palette paths, so authored
non-1.0 values now affect rendered output without a format-specific branch.

### Mesh water — **converged at the NIFAL/WATAL seam**

Dedicated `WaterShaderProperty` / `BSWaterShaderProperty` meshes cross NIFAL
through `byroredux/src/material_translate/water.rs`, rather than constructing water
components independently at their consumers. The live boundary has four
reviewable helpers:

- `water_material_from_mesh` translates canonical `Material` optics and the
  authored normal/flow-map handles into `WaterMaterial`;
- `water_kind_from_mesh_geometry` combines conservative name classification
  with mesh orientation, keeping horizontal waterfall-named planes as rivers;
- `water_volume_from_mesh` derives the Y-up gameplay volume for non-waterfall
  surfaces; and
- `attach_mesh_water` composes `WaterPlane`, optional `WaterFlow`, and optional
  `WaterVolume` once, including canonical foam-by-kind.

Both consumers—`cell_loader/spawn/mesh_instance.rs::spawn_mesh_instance` and
`scene/nif_loader.rs::load_nif_bytes_with_skeleton`—reach `attach_mesh_water`
through the spawn step they share, `scene/mesh_entity.rs::spawn_mesh_entity`.
Mesh-water damage remains deliberately parked at
`damage_per_second = 0.0`: neither NIF water shader property authors a gameplay
hazard, unlike ESM WATR/XNAM content. See `docs/engine/watal.md` for the shared
rendering/physics contract.

### Participating media (beam / fog cards) — **declared boundary, cell path only (2026-10-01)**

A drawn submesh can translate into a canonical **medium** instead of a raster
surface, at spawn/import — never at render time. Two converter families in
`byroredux/src/fog.rs` do this, both chained from
`CachedNifImport::beam_volumes` (`cell_loader/nif_import_registry.rs`) and
`prepare_fog_mesh_instance` (`cell_loader/spawn/mesh_instance.rs`):

- seven asset-signature beam converters (`fnv_nellis_hangar_beam_volumes_from_mesh`,
  which claims the painted cards and emits no medium,
  `window_beam_volume_from_mesh`, `oblivion_dungeon_beam_volume_from_mesh`,
  `authored_cone_beam_volume_from_mesh`, `fnv_superwide_beam_volume_from_mesh`,
  `vault_window_beam_volume_from_mesh`, #4809 lineage — plus
  `fo4_ambient_lamp_beam_volume_from_mesh`, #5285: FO4's
  `effects\ambient\` emergency / fluorescent / dusty lamp shafts, incl.
  `emergencylightbeam01.nif`, the largest population of them all; its media
  constants are the alpha-derived `−ln(1−α)` extinction clamped to
  0.001–0.3 and `edge_softness` 0.5), each matching a file
  name plus exact vertex/index counts — on a match the drawn submesh is
  **replaced** before upload (no `Material`, no raster entity, no BLAS; one or
  more canonical `FogVolume`s are emitted instead), 0572bfd5a;
- the older fog-token converter `fog_volume_from_mesh` (733dff8f1), for
  `dst_blend == 7` fog/smoke quads.

**Path scope, deliberate:** both families run on the **cell path only**.
`scene/nif_loader.rs` (the loose-NIF viewer) calls none of them, so
`cargo run -- effects/ambient/windowlightbeam.nif` draws the painted card
while the same NIF placed in a cell becomes a medium. That divergence is
deliberate: the viewer is a NIF inspector that shows what the file authors,
and the cell path is the game-fidelity translation. Contrast
`fog::medium_from_particle`, the sibling mesh-replacement, which runs on
BOTH paths (`scene/nif_loader.rs` and `cell_loader/spawn.rs`) — particle
presets carry the medium parameters, so both consumers translate them.

**Media parameters** (extinction 0.12 m⁻¹, single-scatter albedo peak 0.9,
`edge_softness` 0.35–0.65, an 80-BU beam half-width floor, extrusion of
span × 0.3 or width × 0.75) are **engine tuning constants named in
`fog.rs`**, not Bethesda-sourced: a painted card has no extinction or albedo
to translate, so the constants parameterize the godray look rather than
decode authored data. See `docs/engine/interior-godrays-status.md` for the
rendering side.


### Geometry / transform — **converged (reference template)**

Z-up → Y-up conversion (`crates/nif/src/import/coord.rs`), tangent extraction +
Lengyel synthesis (`mesh/tangent.rs`), local-bound derivation, degenerate-rotation
SVD repair (`crates/nif/src/rotation.rs` — `sanitize_rotation` /
`repair_rotation_svd_or_identity`, fired once at parse; `transform.rs::compose_transforms`
assumes already-sanitized rotations). Per-game vertex decode (NiTriShape / BSTriShape packed
half / BSGeometry UDEC3) all converge to a single `Vec<[f32;3]>` + `Vec<u32>` in
renderer space. This is the cleanest category — it is the model the others should
match. No `Option` leaks; the consumer (`MeshRegistry::upload`) is format-agnostic.

**Placement-root replacement (62782dd3b, 7f2d98944; #6820).** One per-game rule
rewrites a transform on the raw scene before any importer runs: for FO3/FNV,
FO4 and Skyrim a REFR *replaces* its model's root-node local transform rather
than composing with it (`placement_replaces_model_root`,
`cell_loader/references/import.rs`), applied through
`prepare_placed_model_scene` → `NifScene::clear_root_transform`
(`crates/nif/src/scene.rs`). It is a single mutation site on the raw tier, ahead
of `extract_bsx_flags`, mesh/collision/light/emitter/animation import and the
scene satellites, so every consumer sees the cleared scene. Oblivion, FO76 and
Starfield still compose (`placement_replaces_model_root_only_for_verified_games`
pins the set). Skyrim joined in `c9e705a74` on the `WhiterunBanneredMare`
kitchen floor; no other Skyrim cell, interior or exterior, was checked by eye.
Every REFR cache-fill path must route through it — the sync path
(including SCOL/PKIN children), the streaming worker (`streaming/pre_parse.rs`)
and `precombined.rs`. Deliberate exemptions: ground-cover templates (not
placements), LOD, and `_physics.nif`, which must keep its authored root.

### Skinning — **both load paths bind (2026-12-05), plus a Starfield bone-name sub-slice**

`ImportedSkin` emits **global** bone indices (#613 — partition-local remap done at
extraction) and carries the global skin transform (M41 Phase 1b.x). Palette skinning
is game-agnostic downstream, for the entities that get a `SkinnedMesh` component.

One function translates `ImportedMesh.skin` into it, `attach_nif_skin_binding`
(`scene/nif_loader.rs`), resolving each bone name against a per-placement name map:

- the loose-NIF / NPC loader spawns the whole NiNode hierarchy and binds every skin;
- the cell loader (#7741) binds only a model something drives (a behavior graph, or a
  sequence or controller aimed at a bone or its ancestor) whose every mesh resolves
  fully, against the node tree `cell_loader/graph_nodes.rs` spawns for it. The decision
  is made once at parse (`byroredux/src/cell_loader/skinned_placement.rs`), because bone weights are
  uploaded only for a model that will bind: a weighted vertex without a `SkinnedMesh`
  draws through the identity palette slot.

Every other cell placement stays flat and rigid: undriven and physics-driven models
(Havok bodies on bones, `BSClothExtraData`) by design, and a driven model that cannot
fully bind with a reported reason. Which vanilla content falls where is the
[cell-skinned census](cell-skinned-census.md); the promise is the
[Cell-Placed Skinned Statics PRD](../prd/cell-skinned-statics.md) (#7536).

**Starfield external-skeleton sub-slice (#3549).** A second, independent
skinning concern lives in `crates/nif/src/import/mesh/skeleton.rs`
(`resolve_external_bone_names`) and is *not* part of the #7536 cell-placement work
above. Starfield authors `BSSkin::Instance` bone refs as NULL at scale, so the
bone *names* the palette needs are simply absent from the mesh file: census
over 68,459 vanilla NIFs found 5,896 `BSSkin::Instance` blocks carrying 107,717
bone refs, of which **78,587 (73%) are NULL**, and 3,738 skins (63%) have every
ref NULL. The slice recovers the names geometrically by matching authored bind
positions against candidate external skeleton files.

Its contract is **resolve correctly or decline**: `resolve_external_bone_names`
returns `None` unless a candidate skeleton yields a *unique* full match, and a
decline restores the prior `Bone{i}` behaviour exactly. Validated against 346
in-file skins with known ground truth — a unique solve on 239 (69%), and of the
9,057 names recovered, **8,708 exact, 349 position-coincident (colocated twist
bones with identical binds), and ZERO wrong**. That asymmetry is the design: the
failure mode is "no better than before", never "confidently mis-bound".

**`SkinAttach` is the primary input now (#3930, closed; #4270).** The former
"open follow-up" below landed: Starfield `BSGeometry` skins read their
authored `SkinAttach` bone-name list first (`import/mesh/skin.rs`), with a
per-entry contract — a `SkinAttach` of the wrong length is evidence the block
means something else and is declined, restoring the geometric path. The
geometric solve (#3549) is the **fallback**, and since #4270 it is skipped
entirely when the resolved `SkinAttach` names cover every bone
(`attach_names_cover_every_bone`) — exact by construction where the authored
names exist, bind-pose coincidence only where they do not.

<details><summary>Historical framing (pre-#3930, superseded)</summary>

#3930 proposed `SkinAttach` as a better *input* to the #3549 solve — it
carries the authored names for 100% of the skins the geometric solve recovers,
which would make the match exact by construction rather than by bind-pose
coincidence.

</details>

**Residual note (#2441 / NIFAL-D2-03):** `SkinnedMesh.bones` /
`skeleton_root` carry `Option`s past the translation boundary
(`crates/core/src/ecs/components/skinned_mesh.rs`) rather than resolving
before construction — `compute_palette_into` substitutes `Mat4::IDENTITY`
for `None` entries. This is a terminal "bone-name lookup against the
placement's node map failed" sentinel, logged at the producer
(`scene/nif_loader.rs`'s unresolved-bone warning), not a resolve-later leak
that some future pass is expected to close out. Recorded explicitly so a
future audit reading this section doesn't have to rediscover that distinction
from the code.

### Lights — **converged**

**Affected-node scope — untranslated for every `NiLight` kind (parked,
#5282).** Gamebryo scopes every `NiDynamicEffect` to its affected-node
subtrees — the on-light list, and pre-FO4 the `NiNode.effects` side
(Oblivion-era content writes the on-light list empty and registers scope
on the node). The importer parses `NiNode.effects`
(`crates/nif/src/blocks/node.rs`) but walks it only for texture effects
(`import/walk/texture_effect.rs`), so `ImportedLight` carries no scope and
every point/spot/directional NIF light spawns unscoped. The one known
vanilla artifact is dropped by name at the spawn gate instead —
`spawn_nif_lights`' `__MAX_Default_Light` allowlist (#5189; 48 Oblivion
carriers; `cell_loader/spawn.rs`) — a census-backed name skip, NOT a
scoping translation. No other vanilla population is known; a scoped
non-artifact light (modded, or an unsurveyed vanilla mesh) would light
the whole scene. Parked until a consumer demands per-node light scoping.


**`NiAmbientLight` — parked by census (2026-09-18, light & shadow campaign W2.9).**
The subtree-scoped ambient semantic (brighten `affected_nodes` only,
unshadowed) has a zero live vanilla population: `ambient_light_census`
over four games reports Oblivion+SI 17/9,470 files · FNV 8/14,881 ·
Skyrim SE 0/18,862 · FO4 0/34,995, every instance black
(luma < 1/255), none with `affected_node_names`, none with a radius. The
spawn gate's colour-sum predicate (`is_spawnable_nif_light`) already
drops them, so no vanilla cell spawns a phantom light. Two consequences
pinned by `black_ambient_lights_stay_dropped_census_pinned`: (1) the
gate must stay colour-based, or each black placeholder becomes a
4096-unit omni point; (2) a non-black `NiAmbientLight` (modded content
only) spawns as the documented 4096-omni approximation —
`EmitterKind::Ambient` packs to GPU type 0.0 (point) with
`light_radius_or_default`'s attenuation-free fallback — which is a
deliberate approximation, not the Gamebryo semantic. Affected-node
scoping and per-node ambient accumulation stay parked until a real
consumer (or mod content that actually ships lit ambient nodes) demands
them; `affected_node_names` remains resolved at import for that future.

`ImportedLight` resolves to an `EmitterKind` enum (ambient / directional / point /
spot) with a derived effective radius; the renderer never inspects the source block
type. `EmitterKind` itself lives in `byroredux_core::lighting` and is carried by the
canonical `LightSource` component — `byroredux_nif::import::EmitterKind` is
a re-export of the same type, not a second copy.

Was **half-stale 2026-07-27 → 2026-08-02** (NIFAL-D3-01 / #2205): `kind` /
`direction` / `outer_angle` were resolved correctly at import but the canonical
`LightSource` had no field to receive them, so every placed light — including
Oblivion's ubiquitous `NiDirectionalLight` fixtures — spawned as a point light.
Fixed by adding the three fields to `LightSource` and wiring
`GpuLight.color_type.w` / `direction_angle` from them at the render boundary
(`byroredux/src/render/lights.rs`); the renderer-side point/spot/directional
support this unblocks already existed (`lighting.glsl`).

Was **half-stale, one tier up, 2026-08-02 → 2026-08-07** (NIFAL-D2-01 /
#2439): #2205 fixed the field, but only the direct-`NiPointLight`/
`NiSpotLight` NIF-import producer ever populated it — the three ESM-LIGH-
sourced producers (`cell_loader/spawn.rs`, `cell_loader/references/mod.rs`
×2) hand-copied radius/color/flags/falloff and hard-defaulted the rest, so
every ESM-placed spotlight in every supported game still rendered as a full
omnidirectional point light. `LightData` had no `fov_degrees` field (LIGH
DATA/DAT2 byte 20-23, present but unread) and the codebase had no constant
for xEdit's `'Spot Light'` shape bit (0x200) — only the DISTINCT `'Shadow
Spotlight'` projection-technique bit (0x400, `LIGHT_FLAG_SHADOW_SPOTLIGHT`)
existed, which the audit's own suggested fix would have conflated with the
shape signal. Fixed by adding `LIGHT_FLAG_SPOT` (0x200) and a
`translate_light(ld, game, ref_rot) -> LightGeometry` boundary
(`byroredux/src/systems/light_anim.rs`, sibling to
`canonical_light_shadow_flags`) that all three ESM producers now collapse
onto; `direction` is `ref_rot` applied to Gamebryo's `(1, 0, 0)` `NiSpotLight`
model direction (verified against `gamebryo-v32/Include/NiSpotLight.h`, NOT
local -Z), the same convention already validated for `NiDirectionalLight` via
`euler_zup_to_quat_yup_tests.rs`.

### Nodes — **triaged (2026-05-28)**

The live node data is canonical: `name`, `flags` (→ `SceneFlags`), `collision`
(→ Havok-transformed `CollisionShape`/`RigidBodyData`), and `billboard_mode`
(→ `Billboard`) are all consumed at the spawn sites. Unlike materials, the
`ImportedNode` → ECS step is **not** a duplicated literal to dedupe: the two load
paths handle nodes structurally differently (the loose-NIF loader spawns the full
NiNode hierarchy as entities; the cell loader uses a flattened placement-root), so
there is no single *translate_node* boundary to collapse them into.

Was **half-stale 2026-05-28 → 2026-08-03** (NIFAL-D4-02 / #2206) for
`billboard_mode` specifically: that claim held for the loose-NIF path
(`ImportedNode::billboard_mode` → `Billboard`, `scene/nif_loader.rs`) but not the
cell-loader path — `walk_node_flat` never produces `ImportedNode`s at all (it's a
flat mesh list, not a hierarchy), so `CachedNifImport::placement_root_billboard`
sat hardcoded `None` and no cell-loaded `NiBillboardNode` (213–1,527 vanilla
instances per game archive) ever rotated to face the camera. Four prior audit
sweeps restated the PASS from this doc's prose instead of the code. Fixed by
propagating the nearest-ancestor billboard mode onto `ImportedMesh` itself in
`walk_node_flat` (the flat walk's per-mesh sibling of `ImportedNode::
billboard_mode`) and attaching `Billboard` per mesh entity in
`byroredux/src/cell_loader/spawn.rs`, reusing the #1235 `flags`-parity pattern.
The `.spt` SpeedTree placeholder path (#994) never goes through
`walk_node_flat`, but it no longer uses the placement root either: since #3076
(`aee8783f2`) its root is a plain anchor (`billboard_mode: None`, pinned by
`placeholder_uses_default_size_without_bounds`) and the placeholder quad carries
`BILLBOARD_MODE_BS_ROTATE_ABOUT_UP` on `ImportedMesh.billboard_mode`, which the
same per-mesh #2206 consumer attaches. `CachedNifImport::placement_root_billboard`
is therefore never set by any producer — a documented dead seam (the
"currently unreachable" branch in `cell_loader/spawn.rs`) kept for a future
`NiBillboardNode`-rooted producer. (#4558: #3533's fix swept the code comments
but missed this paragraph.)

Four fields are **raw-tier-parked with translation formally deferred** — verified
(2026-05-28) to have *zero* engine consumers. They are NOT leaks: they sit on the
raw `ImportedNode` (which the tier model permits to carry per-game data) and have
**not** reached any canonical ECS component. Each is blocked on a consumer feature
that does not exist yet; translating them now would mean inventing ECS components
nothing reads. Deferred deliberately, not overlooked:

| Field | Source block | Authored data | Blocked on (future consumer) |
|---|---|---|---|
| `bs_value_node` | `BSValueNode` | LOD-distance override / billboard-mode hint (FO3/FNV) | M35 LOD selector / billboard hinting |
| `bs_ordered_node` | `BSOrderedNode` | alpha-sort bound + draw-order hint | `RenderOrderHint` + `build_render_data` sort-key tweak |
| `tree_bones` | `BSTreeNode` | SpeedTree branch/trunk bone names | SpeedTree wind/bend simulation |
| `range_kind` | `BSRange/DamageStage/Blast/DebrisNode` | destructible/blast/debris discriminator | destructible-switching / blast / debris systems |

When any of those consumer features lands, its slice translates the parked field into
the canonical ECS concept (the data is already captured, so no parser/import change is
needed then). Until then this table is the record that the gap is known and bounded.

One **canonical-tier** field is parked the same way: `Material::source_shader_type`
(#4256, saved column, `FORMAT_MAJOR` 113). It is **reserved with no reader** (#6138):
every consumer that needs the authored `BSLightingShaderType` today (the REFR overlay's
`TextureSlotContext`, `select_facegen_diffuse`, the FO3/FNV hair branch) runs on the
imported tier *before* `translate_material`, so it reads
`ImportedMaterial.shader_type`; downstream of the boundary only the shader reads
`material_kind`. The first planned reader is a post-boundary consumer of the authored
type that the glass reassignment of `material_kind` would otherwise hide (NIFAL-SD-03).
If none lands, fold the field at the next `FORMAT_MAJOR` bump rather than carry a
dead 4 B per row.

### Particles — **emitter base params converged (2026-05-28)**

The scene builder still seeds a **name-heuristic preset** (torch_flame / smoke /
magic_sparkles / embers) by host-node name, but the authored `NiPSysEmitter` base
params now **override** the preset's guesses where they are genuinely authored:

- Parser: `NiPSysEmitter` is now a *typed* block carrying decoded `EmitterBaseParams`
  (the box/sphere/cylinder/array/mesh parsers read the base instead of skipping it;
  byte advancement unchanged, values captured in nif.xml order — `Radius Variation`
  interleaved before `Life Span`).
- Import: `extract_emitter_params` surfaces `ImportedEmitterParams` on
  `ImportedParticleEmitter(+Flat)` (mirrors the `color_curve` / `force_fields`
  precedent).
- Translate: `systems::particle::apply_emitter_params` (one shared helper, both
  load-path sites) applies the **kinematic + lifetime** fields (speed,
  speed_variation, declination, declination_variation, life, life_variation)
  plus the **planar** pair (`planar_angle`, `planar_angle_variation` — #4240).
  Variation convention: NIF authors a **half-spread**, the canonical field is a
  **full width**, so the translate doubles it (`× 2.0`) and the spawn sampler
  draws `angle + (rand − 0.5) × variation` — fog-volume sizing must use the
  doubled value (`fog.rs`'s emitter extent).
  Verified against FNV + Oblivion content (these are authored and distinctive —
  oasis torch `speed 24 / var 45.6 / life 1.33±0.67`). `initial_color` (shipped as
  the white nif.xml default) is **intentionally not applied** — colour stays owned by
  the `color_curve` override — to avoid washing out tuned presets with defaults.
  `initial_radius` **is** applied, via `initial_radius × base_scale`; see the
  "Particle **size** is authored too" paragraph below, which owns that contract.

Spawn **rate** (particles/sec) is also authored now: `NiPSysEmitterCtlr` is a typed
block carrying its `interpolator_ref`; `extract_emitter_rate` resolves it through
four tiers, in order (verified authored + sane on FNV/Oblivion — oasis torch 15.0,
Oblivion torch smoke 13.3; legacy `NiParticleSystemController` content has no
controller and keeps the preset rate):

1. **Constant / keyed curve** — the `NiFloatInterpolator`'s constant value, or its
   `NiFloatData` keys reduced by their **time-weighted trapezoid mean** (#3754:
   the mean, not the peak — Tenpenny's gate authors a 0.13 s 600/s spike inside a
   2 s clip; the peak would run it 30× hot against an authored ~20/s average).
   Negative keys clamp to zero; a non-finite/sentinel key rejects the curve.
2. **Legacy fallback** — `NiPSysEmitterCtlrData`'s first birth-rate key.
3. **Blend interpolator** — a `NiBlendFloatInterpolator` target's highest-weight
   sub-interpolator via `resolve_blend_interpolator_target` (#2548: 78% of real
   FO3 emitter-controller targets are blends, which tier 1 never followed), then
   the blend's own constant `value`.
4. **Embedded sequence** (#3329) — when the blend is manager-driven (`items`
   empty; 168 of 307 emitter-bearing FNV meshes), the rate lives on the sibling
   `NiControllerSequence`'s controlled block; sequences are scanned with
   steady-state (`Idle`-family) names preferred over transitions.

The translate sets `preset.rate` when any tier resolves.

Particle **size** is authored too: the `NiPSysGrowFadeModifier` is a typed block
capturing `base_scale`, and the translate sets a **constant** `start_size = end_size
= initial_radius × base_scale` (base_scale `None` → 1.0). `base_scale` is essential —
FNV oasis smoke is `radius 50 × 0.15 = 7.5` (preset smoke 8→22), so raw radius alone
would be ~7× oversized. The grow→steady→fade *bell shape* the modifier encodes cannot
map to the canonical linear `start_size→end_size`, so only the authored *magnitude*
is translated (a size-over-life curve is future work). `initial_color` is still not
applied (white nif.xml default; colour stays with the `color_curve` override).

This paragraph is the authority on particle size. Until #2488 the bullet above still
carried the pre-size-work claim that `initial_radius` was "intentionally not applied"
and that size stayed owned by the preset — the opposite of both this paragraph and
`systems::particle::apply_emitter_params`, and the first of the two an auditor reads.
A change that "restored the documented invariant" by dropping the size override would
regress FNV oasis smoke back to ~7× oversized.

**Attribution (multi-emitter NIFs).** #4261 made the emitter base params, the
`color_curve` override, the emitter budget and the modern (tiers 1–3) rate
per-instance: each emitter in a multi-emitter NIF resolves its own controller
chain instead of a whole-scene first-match handing one emitter's values to
every emitter. Still whole-scene: only the emitter-budget scan when the
system's own `data_ref` does not resolve. The legacy
`NiPSysEmitterCtlrData` tier went per-instance with #4560 (it resolves
through the ctlr's own `data_ref`; an unlinked block is attributed to
nobody), and the #3329 sequence tier with #4620 (`find_own_emitter_ctlr_refs`
in `crates/nif/src/import/walk/emitter.rs`: a controlled block with a
non-null `controller_ref` must name this system's own ctlr; only a missing
ref falls back to matching the system's name).

**Still pending (follow-ups):** size-over-life *curve* (the grow/fade bell shape needs
a richer canonical size model). Tooling: `crates/nif/examples/emitter_dump.rs`
(`rate / radius / bscale / speed / spdVar / decl / declVar / life / lifeVar /
planar / planarVar / initColor(rgba)`).

**Starfield: particle slice N/A** (#2354 / SF-D8-03, 2026-08-03 audit). This
whole slice — `extract_emitter_params`/`extract_emitter_rate` dispatching on
`NiPSysEmitter`/`NiPSys*FieldModifier` — is structurally unreachable on
Starfield content, not a silent leak: the full Meshes01 corpus (31,058 files,
22 distinct block types) contains zero `NiPSys*`/`NiParticleSystem` blocks.
Starfield authors particle systems entirely outside the NIF container (the
BSGeometry-only import path, Dimension 2 of the same audit, has no
NiNode/NiParticleSystem hierarchy for Starfield content at all). Pinned by
`crates/nif/tests/per_block_baselines.rs::starfield_corpus_has_no_particle_blocks`
(always-on, reads the checked-in corpus histogram — no game data needed) so a
future format discovery flips a test red instead of the particle regression
suite (#1411/#1434/#1445/#1771/#1775, all Oblivion/FO3/FNV/Skyrim-driven)
silently saying nothing about Starfield coverage. FO76 (same BA2/BGSM/
BSGeometry era) is unconfirmed either way — no FO76 audit has run this check
yet.

### Collision — **audited (2026-05-28; remediation 2026-07-30)**

Havok → engine transform + `havok_scale` are applied uniformly in
`import/collision/shape.rs::resolve_shape`, and the bhk* shapes map to `CollisionShape` /
`RigidBodyData`. The audit diffed every parsed `bhk*Shape` struct against the
translated set and found **two leaks** (parsed for byte-correctness, then dropped at
the "unsupported shape" fallback → the authored collision silently vanished):

- `BhkMultiSphereShape` → now a `Compound` of `Ball` children at each sphere's
  (scaled) center (single centred sphere unwraps to a plain `Ball`).
- `BhkConvexListShape` → now a `Compound` of resolved convex sub-shapes (mirrors
  `BhkListShape`; FO3/FNV/Skyrim destructibles + debris).

The authoritative shape-coverage inventory is the type-dispatch in
`import/collision/shape.rs::resolve_shape_inner`; do not copy its arm count into
this spec. Every parsed shape is either mapped there, explicitly routed through a
wrapped child, or deliberately rejected to the documented mesh/trigger fallback.
Remaining collision *non*-leaks are documented limitations, not gaps:
`BhkNPCollisionObject` (FO4+ Havok-serialised blob — decoder is a separate project)
and `BhkPCollisionObject` phantoms (need a `TriggerVolume` ECS path, not a rigid
body) — see the table at the top of `import/collision/mod.rs`.

**`BhkNPCollisionObject` fallback coverage** (#2355 / SF-D8-04, 2026-08-03 audit,
closed by `8ee151e0`/`716b7ee9`/`8d67c700`): this is Starfield's *entire* collision
authoring — the corpus census found zero `bhk*Shape` blocks and 100% `BhkSystemBinary`.
`cell_loader/spawn.rs::missing_collision_fallback` picks the proxy by `RenderLayer`:
`Architecture` (structural — walls/floors/built-in containers) gets a precise
per-submesh synthesized trimesh; `Clutter`/`Actor` get a conservative placement-
following AABB proxy (`PackedAabbProxy`, added specifically to close the "no collider
at all" gap the audit found for non-Architecture content) gated on
`CollisionAuthoringSummary::needs_packed_collision_fallback()`. Per-cell counts of
approximated vs. unresolved placements log via `references/mod.rs`'s
`packed_collision_fallbacks` / `unresolved_packed_collision` line. The real fix
(decoding the `BhkSystemBinary` blob itself) remains future work tracked in the
PHYSAL notes — this is a spawn-time compatibility proxy, not a NIFAL translation-
boundary change.

The 2026-07-30 playable-cell remediation corrected four canonical-boundary bugs
found by the later real-data audit: compressed-mesh chunk indices are direct
vertex indices (only the authored vertex component count is divided by three);
strip runs may be followed by a plain triangle-list tail; a resolved `TriMesh`
must contain at least one finite, in-range, non-degenerate triangle or return
`None` so the cell loader's synthesized fallback remains available; and cuboid
half-extents use the Z-up → Y-up axis permutation without the position
transform's sign. Release runs against Skyrim SE now keep the player grounded in
both `BleakFallsBarrow01` and the `WhiterunDragonsreach` control. Oblivion's
separate inverted-contact-normal follow-up remains tracked by #2193.

**Havok surface material — raw per-game id, translation parked (#5574).** The
collision tree's `bhkMaterial` value reaches the canonical `RigidBodyData` at
the parser-to-canonical boundary as `surface_material` (the first authored
leaf, reduced by `body_surface_material` from `resolve_shape_with_materials`)
and `part_surface_materials` (leaf-aligned with `collision_shape_to_parts`).
Zero is authored STONE on Oblivion/FO3/FNV and NONE on Skyrim and later. It is
the **per-game id, not a
canonical surface**: Oblivion's 0–31 enum, FO3/FNV's 0–127 enum and Skyrim's
CRC32 of the Creation Kit material name (`SKY_HAV_MAT_STONE` = 3741512247) share
one `u32`, and `0` is STONE on the first two but `SKY_HAV_MAT_NONE` on Skyrim. It
is carried deliberately raw because no sourced Havok-material → surface table
exists in-tree (the planned map is MATT/IPDS-keyed, deferred); inventing one would
break no-fabrication, so the translate step is **parked, not a leak** — the
consumers (`FootstepConfig` / `ImpactConfig` `surface_sounds`, `BTreeMap<u32, _>`)
ship empty and nothing is audible. Constraints on the eventual translation: the
key must be the loaded game's id space (a populated map is per-game data, never a
`match game` in a consumer), and a switch to a canonical surface id moves the
saved column, so it needs a `FORMAT_MAJOR` bump. Not saved: `part_surface_materials`
(`serde(skip)`, re-derived from the NIF on load).

### Animation / controllers — **converged (surveyed 2026-06-02)**

Both entry points — `anim::import_kf` (KF sequences) and `anim::import_embedded_animations`
(mesh-embedded controllers) — funnel through one set of `extract_*_channel_at`
cores (the `extract_*` wrappers are ControlledBlock→block-index adapters, not
duplicated logic), and `anim_convert::convert_nif_clip` is the single NIF→core
`AnimationClip` boundary. The canonical type is the ECS `AnimationClip`
(`crates/core/src/animation/`).

Correction (#2442 / NIFAL-D2-04, 2026-08-07): "no parallel struct" above
overstated it — `byroredux_nif::anim::AnimationClip` (`crates/nif/src/anim/
types.rs`) is a distinct, identically-named raw-tier type the tier model
explicitly permits (§1's canonical-type rule is about ECS components, not raw
parse-tier structs). It's correctly type-qualified at every call site and
never reaches the ECS unconverted — `anim_convert::convert_nif_clip` is still
the one boundary that turns it into the canonical type. The defect was only
doc precision: a grep-based "single producer" check for `AnimationClip` is
ambiguous between the two same-named structs without reading this note.
Reworded rather than renaming the raw type to `ImportedAnimationClip` (the
`Imported*` convention every other raw-tier type in this doc follows) — a
rename is still open as a low-risk future cleanup if the ambiguity proves
costly in practice; not required to close this finding.

Every per-game variation is resolved at import: B-spline compressed interpolators (FO3/FNV + Skyrim+) are
sampled to linear keys, XYZ-Euler rotation keys are composed to quaternions,
TBC/Hermite tangents are decoded, and Z-up→Y-up runs once — the player/stack
consumers see only game-agnostic quaternion keys with no `Option`/era branches.
Text-key events are wired (`NiControllerSequence.text_keys_ref` →
`AnimationClip.text_keys` → `AnimationTextKeyEvents` ECS → scripting); embedded
controllers set `text_keys: Vec::new()` by design (mesh-local controllers carry no
event keys). Intentionally parked (captured, no renderer consumer yet, *not*
a leak): per-light **ambient** colour channels. **Morph-weight** channels are
NOT in this state — since `a8b0cf64` they reach a live `AnimatedMorphWeights`
ECS sink every frame (confirmed by `sink_lifecycle_end_to_end_tests`); they
only lack a downstream GPU/mesh-vertex-blend consumer, tracked separately by
#2221.

**`NiPathInterpolator` (#605, #5571).** The `NiPosData` path keys are a parametric
curve (key time = ratio 0..1 along the path); the `NiFloatData` percent keys map
animation time onto that ratio (Gamebryo 3.2 `NiPathInterpolator` reference:
"uses the input time to interpolate a percentage value from the percentage keys.
It then uses this percentage to determine a position along the spline"). The
importer composes them — `position(t) = path(percent(t))`, both curves evaluated
with their authored interpolation type through
`byroredux_core::animation::interpolation` — and resamples to linear
translation keys over the percent curve's span under the B-spline resampler's
span / ceiling / budget bounds (`extract_transform_channel_path`). Census
(vanilla BSAs, #5571): all 205 path interpolators carry percent data (Oblivion
82, FO3 15, FNV 52, Skyrim SE 71) and have path keys at exactly t=[0,1]. A path
without percent data is skipped: there is no sourced time→path mapping.
Rotation and scale are left empty (the node keeps its bind values) rather than
stamped identity. **Parked, not translated (no canonical consumer):**
follow-axis tangent alignment (`follow_axis`, flag `0x20`), banking
(`bank_dir`, `max_bank_angle`, `smoothing`), constant-velocity arc-length
reparameterisation (flag `0x10`) and closed-curve wrap — a percentage outside
the path's key range holds the nearest end, because the `Update` body that
defines the closed-curve behaviour is not in the available reference headers
(`gamebryo-v26` / `gamebryo-v32` ship `NiPathInterpolator.h/.inl` only).

`anim_convert::convert_nif_clip` is the single NIF→core boundary, but not the
only production boundary for the canonical `AnimationClip`: Skyrim's cart/
furniture idles ship as Havok 2010 packfiles (`.hkx`), not NIF, so
`byroredux/src/asset_provider/animation.rs::convert_hkx_clip` is a second,
declared boundary — same source-agnostic `AnimationClip` target, no parallel
struct (#2305 / NIFAL-D7-NEW-01). It reads `HkxSkeleton`/`HkxAnimation` (the
`hkx` crate's parse of the packfile) and builds `TransformChannel`s directly,
same Z-up→Y-up conversion as the NIF path. One deliberate, documented
exception to no-fabrication: `behavior_completion_events` synthesizes two
text-key events — `ExitCartEnd` and `IdleFurnitureExit` — appended at
`animation.duration` for any idle whose event name matches the
`idlecart*exit` pattern, when neither is already present in the authored
annotations. Those completions live in Skyrim's behavior graph, not in the
per-clip `.hkx` data the parser reads, so `convert_hkx_clip` fabricates the
two the ECS scripting layer needs to detect cart/furniture-exit completion
without a full behavior-graph interpreter.

The same boundary also serves Fallout 4's Havok 2014 clips. Their extracted
motion (`hkaDefaultAnimatedReferenceFrame`, `ReferenceFrame.samples` =
`(x, y, z, yaw)`) is translated, not dropped: the position rides the root
bone, where the accumulation root splits it back out as `RootMotionDelta`
(e8026e737), and the yaw becomes `AnimationClip::root_yaw` keys (#6241,
`reference_frame_yaw_keys`), sampled per tick into `RootMotionYaw`. The yaw is
the turn itself, not a copy of the pose: `turninplaceright90.hkx` runs its
frame's yaw 0 → −π/2 while its `Root` and `COM` rotations stay constant
(pinned on real data by
`fallout_4_turn_in_place_clip_carries_its_turn_as_root_yaw`). Only
`graph_root_motion_system` applies it, to a `bGraphDriven` /
`bAnimationDriven` actor; an actor the AI movers steer never reads it, so a
turn is not applied twice. A turning clip's travel is re-expressed in the
heading already turned (`sampled_root_motion_delta`), and a clip with no yaw
keys (every NIF / KF clip) is unchanged.

### Shader flags / texture sets / effect shaders — **converged (surveyed 2026-06-02)**

**Skin-tint (`_sk`) consumer — parked pending M56 (#4423, 2026-09-18).** The
tint role's only vanilla producer is the Skin Tint shader's `*_sk.dds` map
(slot 2 under the Skin Tint type). Documented semantics (Beyond Skyrim,
*NetImmerse Format/Texture Slots*): the effect "simulates the diffusion of
light inside a translucent medium" — a subsurface input, not an albedo
multiplier. The audit's full BC1 decode (#4423) confirmed the multiply reading
cannot be right: all nine vanilla `_sk` paths are DXT1 with zero alpha-0
texels (sampled `.a` = 1.0 everywhere) and dark red RGB, so the weighted
`mix(albedo, albedo * tint.rgb, tint.a)` consumer added in `1d94eb246` was
collapsing Skyrim head/body/hand skin to between 1/5 and 1/200 of its diffuse
per channel. The role now binds only through `TINT_ALPHA_WEIGHT_BIT`, set
when the registry reports the bound tint DDS actually carries an alpha
channel; vanilla's alpha-less `_sk` maps stay inert until the subsurface
consumer (M56, Tier 8) exists. FO4/FO76 tint-family slot-2 content was NOT
measured by the audit — if its textures carry alpha, the weighted path
applies unchanged; if not, it is inert the same way.


The "GameVariant trait" the early docs called aspirational is realised *as the
correct shape*, not as a trait: per-game flag vocabularies live as namespaced
constants in one file (`shader_flags.rs` — `fo3nv_f1`, `skyrim_slsf1`, `fo4_slsf1`,
+ FO76/Starfield CRC32 arrays), dispatched by **block type** (the wire format
already discriminates the game), with `#[test]`-gated runtime equivalence asserts
(bits 26/27, e.g. `fo3nv_and_skyrim_decal_bits_agree`) guarding the bit-meaning
collisions (e.g. bit 21 flags2 = Alpha_Decal on FO3/FNV vs Anisotropic_Lighting on
Skyrim/FO4). The `ShaderFlags<'a>` typed view that used to wrap these constants was
deleted as transitively dead (#1897); production import reads the constants
directly via `is_decal_from_legacy_shader_flags` / `is_decal_from_modern_shader_flags`
/ `is_two_sided_from_modern_shader_flags` (`crates/nif/src/import/material/mod.rs`).
Decal / two-sided are read once per property type into `MaterialInfo`; the renderer reads
`material.is_decal` / `two_sided` with no per-game branch (verified: `triangle.frag`
has zero `if game ==`). Texture-slot→role mapping (`BSShaderTextureSet`) is one
decision tree keyed on `shader_type` (block structure, not a game check). All 9
`BSLightingShaderProperty` shader-type variants now forward their trailing data
(SkinTint/HairTint/Parallax/MultiLayer/Eye/Sparkle — the pre-#343 8-of-9 drop is
closed). `BSEffectShaderProperty` is captured + routed (`material_kind == 101`,
EFFECT_* flags); the one *deferred* item is the `base_color_scale`
diffuse-tint-vs-emissive render path (§4) — tagged via `EmissiveSource::Effect`, not
dropped.

SLSF1 `Refraction` (bit 15, shared position/semantic across `fo3nv_f1` /
`skyrim_slsf1` / `fo4_slsf1`) is a partial exception, documented rather than
fixed (SKY-D7-02 / #2327): `refraction_strength`, the scalar it gates, is
captured into `ImportedMaterial` for every Skyrim+ material
(`dedicated_shader.rs::apply_bs_lighting_shader` — shared code across
Skyrim/FO4/FO76/Starfield, not per-game) but only reaches the canonical
`Material.ior` field when paired with `Fire_Refraction` too
(`material_translate/constants.rs::material_optical_scalar`, `material_kind ==
MATERIAL_KIND_FIRE_REFRACTION`). This is deliberate, not a translation
leak: nif.xml's own spec for "Refraction Strength" states it is "**not
based on physically accurate refractive index**" (0-1 distortion amount),
so it cannot correctly ride `ior` — a real 1.0+ physical index the RT
refraction path traces against — for an ordinary dielectric. `Refraction`
authored *without* `Fire_Refraction` (ordinary refractive glass/ice/crystal)
therefore has no engine consumer for its authored distortion intent today;
that gap needs its own canonical field + shader consumer to close, not a
reuse of `ior`.

`ImportedMesh` now owns one source-agnostic `ImportedMaterial` payload. The
NiTriShape, BSTriShape, and BSGeometry extractors all delegate
`MaterialInfo` → `ImportedMaterial` construction to the same boundary instead of
forwarding the material field set independently. `ShaderTypeFields` is likewise
defined once in `byroredux_core` and carried through the import boundary directly;
there is no NIF-local mirror or `to_core()` copy to keep synchronized.
`ImportedMesh` does not dereference implicitly to its material: consumers cross
the boundary explicitly through `mesh.material`, while external BGSM/BGEM/`.mat`
resolution and canonical ECS translation accept `ImportedMaterial` directly.
FO4 precombined CSG geometry also carries this full payload; the former
*PrecombineMaterial* subset and field-by-field patch operation were removed.

Texture paths cross the NIF boundary in one generic semantic contract:
`MaterialTextureSet<T>`. Its 26 named roles plus four ordered decal layers cover
legacy `NiTexturingProperty`, `BSShaderTextureSet`, inline effect shaders, and
BGSM/BGEM material files. The source-specific slot vocabulary is gone before
runtime spawning; the same shape is reused as `MaterialTextureSet<Option<String>>`
for resolved paths and `MaterialTextureSet<u32>` inside
`MaterialTextureHandles`. Tint, inner-layer, standalone specular, reflectance,
emittance-gradient, and legacy decal layers now reach fragment shading alongside
the established base/normal/emissive/detail/smoothness/dark/height/environment
roles. Lighting, flow, and wrinkle roles are preserved through the GPU contract
but remain deliberately unsampled until their authored lookup coordinates or
actor controls are available; treating them as ordinary RGB modulation would be
format-specific guesswork at the supposedly game-agnostic boundary. Generic
`values()` / `secondary_values()` traversal is the exhaustive lifecycle contract;
cell unload uses it directly rather than maintaining a separate role list.

**Starfield single-channel PBR kinds — parked by name (SF-2026-09-16-D3-01,
#4429, recorded 2026-09-22).** Starfield authors separate single-channel maps
with five first-class suffix kinds. One is still parked (`_opacity` landed
as the `opacity` role, #7421; the roughness and metalness suffixes as the
`roughness` and `metalness` roles, #7422; the occlusion suffix as the
`occlusion` role, #7423): <!-- parked-starfield-kinds: the anchored
span the #4429 XOR guard in asset_provider/tests/starfield_mat.rs scans; a
kind lands by gaining a MaterialTextureSet role AND leaving this list in the
same change. Keep this comment free of backticks (#5003) -->`_transmissive`<!-- /parked-starfield-kinds -->. Starfield's own TXST records carry all five in dedicated slots
(TX09 → `_rough`, TX08 → `_metal`, TX17 → `_ao`, TX19 → `_opacity`; measured
over `Starfield.esm`'s 23 TXST records). A 45,756-file texture-archive census
put 17,998 files (39%) on these five kinds. **`MaterialTextureSet` has no
destination for the parked one**, and the near-miss roles are wrong, not
merely imperfect: `smooth_spec` is consumed as *gloss* (`roughness = mix(1.0,
roughness, glossTexel.r)` in `triangle.frag`), so routing `_rough` there is a
silent sign flip, and `specular` is a colour map, not metalness. CDB Phase 2
(#3398) landed its per-texture extraction for the canonical-fit slots —
colour / normal / emissive forward through `apply_cdb_material`
(`asset_provider/material/merge.rs`; the loose `.mat` JSON resolver #4277
rides the same lookup), pinned by `mat_path_merges_cdb_authored_textures_when_indexed`
and `mat_path_lookup_miss_keeps_presence_only_and_no_textures`
(`asset_provider/tests/starfield_mat.rs`) — but the parked kind still
has no `MaterialTextureSet` destination (the transmissive CDB slot stays
parked; #5381 moved `_height` out of the
canonical `height` role because Starfield authors it as an alpha-layer blend,
not parallax), so the recorded vocabulary below remains the contract the next
phase must honour. The Phase-2 **scalar** translations that did land, all in
`apply_cdb_material`: the `SLOT_COLOR` flat-colour replacement →
`diffuse_color` (#5190 — replacement-only, never a tint beside a bound
colour texture), the cutout rule only when
`HasOpacity = true` is authored on the `Parent` chain — `AlphaTestThreshold`,
or one third when none is authored, tested when above zero with
`alpha > threshold` (#7421, `asset_provider/material/opacity.rs`) — (#5196, #5661: an
absent field is the class default, `false` by the CDB diff census — `true`
authored 1,449 times always over an inherited `None`, `false` 28 times, 27
overriding an inherited `true`; measured, not sourced), `IsGlass` → the `bgem_glass`
classifier input with `thin_glass` deliberately NOT implied (#5196),
`EffectSettingsComponent.BlendingMode` = "AlphaBlend" → `has_alpha` (#5277 —
the Starfield twin of the BGSM `alpha_blend_mode` forward; without it the
classifier's no-coverage early return fired before `bgem_glass` was
consulted and authored glass rendered opaque; the Alpha-side
`Blender`→`AlphaBlenderSettings` edge has zero top-level instances in the
base CDB, schema probe 2026-10-09), and the
**parked additive-family blend modes (#5509)**: `BlendingMode` is authored
on 526 `EffectSettingsComponent`s — Additive 234, SourceSoftAdditive 283,
AlphaBlend 2 — and Starfield shapes almost never carry `NiAlphaProperty`
(884 blocks against 190,549 `BSGeometry`), so the CDB string is their only
blend signal. The shapes that reference them render opaque, depth-writing
cards today: Additive 182 (ship weapon projectile glows
`ShipBallisticBoltCore` / `ShipEM_SwirlGlow_01` / `ShipKineticCannonGlow`,
`starborntempleintpedestal_b02`), SourceSoftAdditive 277
(`smod_fx_enginemain_*` `EngineGlowFlames.mat`, `spacemine.nif`
`RadialGlow_01_Red`), DestinationInvertedSoftAdditive 29
(`nathemast_topwaterfall.nif` `Water\Waterfall01.mat`), and one shape each
of DestinationSoftAdditive / Multiply / TakeSmaller
(`effects\debugfiles\testblendingmodes_*`) — 491 total, all on
`BSLightingShaderProperty` stubs with no `NiAlphaProperty`. **Additive and
Multiply are sourced but not landed**: the studio's own preset table
(`/mnt/data/src/reference/Material-Editor/MaterialLib/BaseMaterialFile.cs`,
`ConvertAlphaBlendMode`) maps Additive = (SRC_ALPHA=6, ONE=0) and
Multiplicative = (DEST_COLOR=4, ZERO=1) — the same Gamebryo-native factors
the BGSM arm forwards and the renderer keys (#1651/#1823) — but the
cross-game carry-over (that Starfield's CDB string means the FO4-era preset
factors) must be confirmed against a capture before the arms land in
`apply_cdb_material`. The soft variants and `TakeSmaller` have no local
source at all and stay parked until one is found.
`EmissiveSettingsComponent` capture — Enabled + the nested
`EmittanceSettings` tint / luminous emittance is captured by
`byroredux_sfmaterial` but **parked** at the canonical boundary (#5283
first forwarded it raw into `emissive_mult`; #5503 parked it — Starfield's
physical luminance has no measured mapping, see §4's Starfield note, so a
Starfield emissive map is not bound while the settings are parked, MRS-TEX-002); `UseSSS` stays parked until a
subsurface-colour source exists — the gate alone bought visibility rays
for a zero term (#5196). **`ObjectInfo.Parent` inheritance (#5502):**
`MaterialIndex` records each object's `Parent` and `lookup` resolves the
*settings* (alpha / effect / emissive / translucency / params) nearest-wins
along the parent chain (bounded at 64, cycle-safe) — the CDB stores a
derived object as a diff, and before this every inherited `IsGlass` /
emissive `Enabled` read as absent. Census over the 10,152 NIF-referenced
materials that resolve (Meshes01): `IsGlass` 4 → 217, emissive `Enabled`
0 → 619 (337 binding an emissive map), authored `AlphaTestThreshold`
1,847 → 7,917 (most `0.0`, which the `> 0.0` gate in `apply_cdb_material`
ignores). **Texture slots and flat-colour replacements inherit the same way**
(`collect_slots` walks the `TextureSet`'s own `Parent` chain through the shared
`ancestry` iterator, nearest set per slot; an authored `Enabled = false`
replacement on a nearer set stops that slot's colour being inherited — a
reading of the diff rule, not a measured one). The 2026-10-11 audit had found
that the 97.9 % "texture resolution" was only the name → object key-hash hit
rate (10,158 of 10,380): **2,051 of those materials resolved with no texture
at all** (2,525 with neither a colour texture nor a flat colour), because a
derived `TextureSet` authors only deltas. Census with the walk, over the
10,152 Meshes01-referenced materials that resolve: no texture 2,049 → 217,
neither texture nor flat colour 1,587 → 35 (217 still resolve no
texture, 35 of them no flat colour either). Inheriting the `LayerID`/`TextureSetID`/
`MaterialID` child edges instead changes nothing. **Open decision (not guessed):**
none of the 217 inherited-glass materials authors a coverage signal
(`BlendingMode = AlphaBlend`, `HasOpacity`, or a threshold), so
`classify_glass_into_material`'s no-transparent-coverage early return still
fires and they render opaque; which signal carries Starfield glass coverage
is undecided and needs a capture from the game. The contract for the
parked kinds: each lands as a **named** `MaterialTextureSet`
role with documented channel semantics, a `GpuMaterial` lane (lockstep
`bindings.glsl` change against the record's size pin,
`gpu_material_size_is_448_bytes`) and a `triangle.frag` consumer —
never a CDB slot index, never a reuse of `smooth_spec`/`specular`. When the
first role lands, `starfield_single_channel_kinds_are_parked_by_name_or_canonical`
(the XOR guard beside the lookup-miss pin in `asset_provider/tests/starfield_mat.rs`)
forces this table and the struct to move together.

**Starfield material-map role contract (SMM, Phase 0, #7420, recorded
2026-11-26).** The contract the opacity, roughness, metalness and occlusion
roles land under ([PRD](../prd/starfield-material-maps.md); sources and the
census are in the
[Phase 0 record](../audits/SF_MATERIAL_CENSUS_2026-11-26.md)). Opacity is
implemented (#7421), and so are roughness and metalness (#7422) and occlusion
(#7423). The
format rules rest on one third-party source, the `fo76utils` viewer at
`3797c893`.

| Role (new) | CDB slot / `TXST` | Layer | Map is sampled | Constant travels as | Absent shades as |
|---|---|---|---|---|---|
| `opacity` | 2 / TX19 | `OpacitySourceLayer` (unauthored: 0) | red | a 1×1 texture in the role's lane | base-colour alpha |
| `roughness` | 3 / TX09 | the first layer supplying it | red | the canonical `roughness_override` scalar | the neutral scalar |
| `metalness` | 4 / TX08 | the first layer supplying it | red | the canonical `metalness_override` scalar | the neutral scalar |
| `occlusion` | 5 / TX17 | the first layer supplying it | red | a 1×1 texture in the role's lane | no material occlusion |

- **Colour space.** A Map is sampled in its file's own colour space. Nearly
  all are `BC4_UNORM`; a few dozen are `BC1_UNORM_SRGB` and decode as sRGB.
  The data-role profile in `map_secondary_texture_handles` forces the linear
  view, which would skip that decode, so these four roles use
  `TextureColorSpace::AsAuthored`. `parse_dds` presumes sRGB for the
  colour-capable formats whatever the file declares, so that view reads the
  DX10 header: only an `_SRGB` DXGI format decodes as sRGB.
- **One layer.** A slot's texture and replacement come from one layer.
  `byroredux_sfmaterial::one_layer_slots` applies the rule for roughness,
  metalness and occlusion into `CdbMaterial::one_layer` (opacity has its own layer rule);
  colour, normal and emissive keep the independent first-wins merge.
- **Texture and replacement.** The texture wins. The replacement is the
  source only when the layer authors no texture path. A texture that fails to
  load shades as Absent, not as the replacement (SMM-SRC-011; the viewer
  differs).
- **Constant.** The value is the red channel of `BSMaterial::Color.Value`,
  linear. Roughness and metalness use the scalars traced hits already read,
  under `resolve_pbr`'s clamps, which a roughness Map must also obey. An
  opacity or occlusion Constant is a generated 1×1 texture holding the value,
  one per distinct 8-bit value, bound where a Map would be. No role adds a
  `DrawCommand` or `GpuInstance` field.
- **Lanes.** Each role is a `supplemental_texture_slot` entry copied into
  `GpuMaterial` by `to_gpu_material`; `compute_wanted` must then walk the
  supplemental array.
- **Opacity.** Only with `HasOpacity` true. The cutout threshold is the
  authored `AlphaTestThreshold`, or one third when nothing on the chain
  authors one; the test is on when it is above zero. The viewer passes
  `alpha > threshold`, which is `alphaComparePass` func 4, not the engine's
  default 6 (`>=`).
- **Layer number.** `MATERIAL_LAYER_n` is the layer whose `LayerID` component
  index is `n`; an unresolved name leaves opacity Absent.
- **Coverage readers.** Every shader coverage test takes its alpha through
  `crates/renderer/shaders/include/coverage_alpha.glsl`: the visible surface,
  `rayHitHasCoverage` for traced hits, and the volumetrics sun trace.
- **Roughness and metalness** (`asset_provider/material/pbr.rs`, #7422). The
  merge records each property's source on `ImportedMaterial::roughness_source`
  / `metalness_source`: Override, Map, Constant or Absent. A Map leaves the
  neutral scalar under it, which shades if the texture cannot load. A value the
  NIF legacy classifier filled in is a guess, not an Override: a database
  source replaces it, and an Absent property keeps it. No installed shape
  carries one (all 339,858 shapes naming a material, over the PRD §3.3
  models). No later pass rewrites a Map's neutral or a Constant: the overlay
  re-classification, both glass-classifier arms and the normal-alpha pass skip
  them (`authored_database_pbr_survives_every_resolver`). In the shader the two
  maps enter through `crates/renderer/shaders/include/material_pbr.glsl`, for
  the visible surface and for the path loop's hits; the gloss mask and the
  legacy environment-mask blend leave a mapped value alone, and weather applies
  after it. The sharp reflection ray shades its hit without either value, with
  or without a map.
- **Occlusion** (`asset_provider/material/merge.rs`, #7423). A Map or a
  Constant fills the `occlusion` role through the same helper as opacity; a
  material with neither keeps no role and is lit as before. The visible surface
  alone reads it (`include/material_occlusion.glsl`), into the four untraced
  ambient terms that already take screen-space occlusion: exterior sky diffuse,
  the Skyrim directional ambient cube, flat ambient and the probe share of
  environment reflections. Each takes the lower of the two values, then its
  floor (SMM-AO-001). Traced hits and direct light do not read it.
- **Loose files.** `parse_loose_mat` reads the alpha settings, the opacity
  layer and the one-layer slots along the file's root → `LayerID` → `MaterialID` → `TextureSetID`
  graph, as the database lookup does, so a LOD material's settings no longer
  reach the main material. Where the root's parent is a `.mat` path the
  database holds, the alpha settings the file leaves unauthored are the
  parent's; nothing else is inherited from outside the file. The reader still
  merges every object for the other properties.

**Starfield additive-family blend modes — partly forwarded (SF-2026-10-09-D6-01,
#5509, recorded 2026-10-11; `Additive` / `Multiply` landed 2026-11-07).**
`apply_cdb_material` now forwards `AlphaBlend` (#5277), `Additive`
(`has_alpha`, factors `(SRC_ALPHA, ONE)` = Gamebryo `(6, 0)`) and `Multiply`
(`(DEST_COLOR, ZERO)` = `(4, 1)`), the last two from the FO4 BGSM preset table
below; pinned by `cdb_blend_mode_tests`. What follows is the original census; the
**still-parked** modes are `SourceSoftAdditive` (277 shapes),
`DestinationInvertedSoftAdditive` (29), `DestinationSoftAdditive` (1) and
`TakeSmaller` (1), which have no local source. The Additive carry-over was
checked only as far as a render can: `meshes\effects\shipweapons\shipwep_emswirl_projectile_b.nif`
(`--game starfield --mesh`, vanilla archives) draws a solid dome and three solid
teal beams before, and a blended swirl with the sky visible behind it after; no
in-game reference frame exists, so `(SRC_ALPHA, ONE)` against `(ONE, ONE)` is not
separated by it. Original text: `apply_cdb_material` forwarded only
`EffectSettingsComponent.BlendingMode == "AlphaBlend"` (#5277). Every other
authored mode leaves `has_alpha == false`, so the shape takes the opaque,
depth-writing, lit path and an additive glow sprite draws as a solid card.
Audit probe over all 344,355 `BSGeometry` shapes in `Meshes01/02/Patch`
(base CDB lookup crossed with `NiAlphaProperty`; all 491 hits sit on
`BSLightingShaderProperty` stubs, none carries a `NiAlphaProperty`):

| `BlendingMode` | shapes | samples |
|---|---|---|
| `Additive` | 182 | `shipwep_*_projectile_*`, `starborntempleintpedestal_b02` |
| `SourceSoftAdditive` | 277 | `smod_fx_enginemain_*`, `spacemine.nif` |
| `DestinationInvertedSoftAdditive` | 29 | `nathemast_topwaterfall.nif` |
| `DestinationSoftAdditive` / `Multiply` / `TakeSmaller` | 1 / 1 / 1 | `effects\debugfiles\testblendingmodes_*` |
| `AlphaBlend` | **0** | — (the one arm that is forwarded matches no vanilla shape) |

Raw CDB: `BlendingMode` is authored on 526 `EffectSettingsComponent`s
(`Additive` 234, `SourceSoftAdditive` 283, `AlphaBlend` 2). **Not guessed:**
`Additive` / `Multiply` have a same-studio local vocabulary (the FO4 BGSM
preset table: Additive = `(SRC_ALPHA, ONE)`, Multiplicative = `(DEST_COLOR,
ZERO)`, `MaterialLib/BaseMaterialFile.cs:363-427`, and the renderer already
keys those pipelines), but the Starfield carry-over needs a capture before it
lands; the soft variants and `TakeSmaller` have no local source at all.
Visible effect until then: ship engine flames, weapon projectile glows,
space-mine glows and the New Atlantis MAST waterfall.

**Skyrim MultiLayerParallax (kind 11) `inner_layer_thickness` — saturated, not
mapped (#7024).** `nif.xml` defines the field as a *distance* ("how far from the
surface the inner layer appears to be", authored 5..500; all 662 vanilla kind-11
meshes author 5..500, median 22.9), but the shader consumes it as a 0..1 weight
(`clamp(multiLayerInnerThickness, 0, 1)` in `triangle.frag`: the inner-layer
blend weight and the refraction UV offset). For vanilla content the clamp is
therefore always exactly 1.0 — 22.9 and 500 shade identically, the blend weight
is the inner layer's own alpha, and only `refraction_scale` varies the primary
path. **Not guessed:** nifly and OpenMW parse the field and never consume it, so
no shipped reference pins a transfer function. The secondary-ray path
(`ray_hit.glsl`) applies the inner layer without the refraction UV offset the
primary path uses (≤ ~0.066 × the tangent-space view at ice values), also
undocumented until now. If a transfer function is ever measured, resolve it to a
weight at `translate_material`, not in the shader.

### Synthetic static height — opt-in role written AFTER the boundary (prototype, #6817)

`static_height::bind_synthetic_height` (51ce1c2f9, 997dc05cd) is the one place a
canonical texture role is filled with data **nobody authored**. A tiling static
(UV extent above `MIN_TILING_UV_EXTENT`, no authored height map, normal map
whose seam score passes `MAX_SEAM_EXCEEDANCE`) gets a height map integrated
from its normal map, plus a UV slide and march budget derived from the mesh's
UV density. It is **off** unless `render.static_parallax_depth_m` is above 0.

Deliberate exception to "everything is decided in `translate_material`":

- It runs in the shared attach step (`scene/mesh_entity.rs::spawn_mesh_entity`)
  *after* `translate_material`, because the verdict needs the mesh geometry and a
  decoded normal map. It writes `MaterialTextureHandles.textures.height`,
  `parallax_height_scale` and `parallax_max_passes` and stamps
  `MaterialTextureSource::SyntheticHeight`. `Material.parallax_*` keeps the
  translate default; the renderer reads the handles, so the draw is consistent,
  but the canonical `Material` does not describe the synthetic relief.
- Its gate reads the **carried** material, not the mesh's own: alpha / decal from
  `source_material` (the REFR material-swap target on the cell path) and
  model-space normals from the canonical `effect_shader_flags` word (which holds
  the BGSM bool, the REFR overlay bit and the `_msn` name rule). Pinned by
  `gate_reads_the_carried_material_not_the_meshes_own` and
  `the_synthetic_height_gate_is_handed_the_source_material`.
- Not yet measured, so provisional: `MARCH_PASSES`, `MIN_TILING_UV_EXTENT`, and
  `MAX_SEAM_EXCEEDANCE` (a starting point just inside the terrain-layer p90 of
  0.062). The REFR placement scale is not applied to the UV density. All of
  that is to be settled before the setting leaves prototype.

### Legacy specular mask — roles written AFTER the boundary (default on, #7787)

`legacy_mask::bind_legacy_mask_maps` is the second post-boundary writer, and unlike
synthetic height it is **on by default**. A Fallout 3 / New Vegas material on route
`legacy_no_signal` (no environment map, glossiness or specular colour of its own) with
no roughness, metalness or height map bound gets a roughness and a metalness map
derived from its normal map's alpha, the specular mask. The rules, the derivation and
the cost are in [material-abstraction.md](material-abstraction.md#legacy-specular-mask-maps).

The same exception to "everything is decided in `translate_material`" as above:

- It runs in `scene/mesh_entity.rs::spawn_mesh_entity` *after* `translate_material`,
  because the verdict needs the decoded normal map. It writes
  `MaterialTextureHandles.textures.roughness` / `.metalness` and stamps both sources
  `MaterialTextureSource::DerivedSpecularMask`. The canonical `Material` keeps the
  route's scalar pair (0.85 / 0); the renderer reads the maps over it.
- The derivation is a worker-pool job (kind `legacy_mask`): until it reports, the
  entity carries `PendingLegacyMask` and draws with the scalar pair, and
  `poll_legacy_mask` binds the maps afterwards.

### Passthroughs — parked / dropped inventory (surveyed 2026-06-02)

The 2026-06-02 coverage sweep traced every `ImportedScene`/`ImportedNode`/`ImportedMesh`
field to its consumer. Beyond the four §"Nodes" fields, these are **parsed but not
yet consumed** — each blocked on a feature that does not exist, so translating now
would invent an ECS component nothing reads (the no-fabrication rule). This table is
the record that each gap is known and bounded, with its unblocking consumer:

| Data | Source block | State | Blocked on (future consumer) |
|---|---|---|---|
| `ImportedTextureEffect` | `NiTextureEffect` | extracted (`import_nif_texture_effects`) but the fn is **never called** — and **content-absent**: 0 occurrences across Oblivion / FNV / Skyrim mesh archives (measured 2026-06-02 via `nif_stats --tsv`). The dead extractor is dead *because there is nothing to consume*, not a leak. A renderer projector pass would render a feature no shipped content drives — **do not build speculatively**; revisit only if real content (modded / later titles) surfaces it | (none — content-absent) |
| `bs_lod_cutoffs` | `BSLODTriShape` | raw-parked on `ImportedMesh` — **this is the content-bearing in-cell LOD** (Skyrim ~43 meshes; mesh-level LOD0/1/2 triangle-count cutoffs). Foundation already present; only the runtime draw-count switch is deferred | in-cell LOD draw-count consumer (draw fewer indices by camera distance) |
| `lod_group` | `NiLODNode` → `NiRangeLODData` | **foundation done (2026-06-02):** `NiRangeLODData` now parsed (+ dispatcher + test) and surfaced as `ImportedNode.lod_group` (center + per-level near/far, Y-up). Import still walks child 0 only. BUT `NiLODNode` is **content-absent** in shipped archives (0 across Oblivion/FNV/Skyrim/FO4 — measured) — this is forward-compat (mods / other titles), not a shipped-content gap | per-frame distance-switch system (deferred — load-bearing walker change for perf-only gain, see below) |
| `bs_sub_index` | `BSSubIndexTriShape` | **consumed** by `ImportedMesh::hide_skin_partitions` (`crates/nif/src/import/types/mesh.rs`) — the equip-time skin hiding that removes the triangles worn armour covers, driven from the NPC spawn `pre_spawn` hooks (`byroredux/src/npc_spawn/resumable/{mod,prebaked}.rs`, `scene/nif_loader.rs`). A raw-tier → raw-tier transform ahead of `translate_material`; it feeds no canonical component. The dismemberment / locational-damage system itself remains parked | dismemberment / locational-damage system |
| `triangle_body_parts` / gore caps | `NiSkinPartition` + `BSDismemberSkinInstance` (FO3/FNV/Oblivion) | **consumed** by `hide_skin_partitions` (per-triangle body-part values, same hiding as above). `ImportedMesh::is_dismemberment_cap` (every triangle in a gore-cap partition) is **dropped at NPC spawn** and excluded as a seam-blend neighbour (`npc_spawn/seam_blend.rs`) — a deliberate "until dismemberment exists" translation drop, not a leak | dismemberment system (draws the cap on a severed limb) |
| furniture marker | `BSFurnitureMarker` | **consumed** since #2010 / M41.5 Phase B — walked into `ImportedFurnitureMarker` (`extract_furniture_markers`), lifted to the `Furniture`/`FurnitureMarker` ECS components (`furniture_component`, `cell_loader/references/attach.rs`), and read by the sandbox sit/lean/sleep system (`byroredux/src/systems/sandbox.rs`) | (consumed — no longer blocked) |
| inv marker | `BSInvMarker` | parsed, not walked into `Imported*` | inventory-icon system |
| `NiSwitchNode` identity | `NiSwitchNode` | walked via **active-index** (furniture states, sheaths, destruction); the type discriminator is not surfaced. Content-present (Skyrim ~165, FO4 ~51) | geometry state-switching driver (gameplay) |
| `bs_bound` | `BSBound` extra-data | consumed on the **loose-NIF** path only (`nif_loader.rs`), not the cell path | a cell-path bound consumer (low value — the cell path already derives `WorldBound` from geometry) |
| ~~`glass_roughness_scratch` / `glass_dirt_overlay`~~ | `BGEM` (v21+/v22) | **NOT PARKED — routed since #2109 (CLOSED).** Both are named roles on `MaterialTextureSet<T>` (`crates/nif/src/import/types/material.rs`), carry `supplemental_texture_slot::GLASS_ROUGHNESS_SCRATCH` / `GLASS_DIRT_OVERLAY` lanes on `GpuMaterial`, and are sampled by `triangle.frag`. Row kept struck-through rather than deleted because the claim survived #2109 by 33 lines below this section's own "25 named roles" count and was filed again as #3907 | (consumed — no longer blocked) |

**In-cell LOD (2026-06-02, user-directed):** measured prevalence before building. `NiLODNode`
(node-level Z-depth LOD) is **content-absent** across all target games; the parser +
`lod_group` surfacing landed as forward-compat foundation + format coverage. The actual
content-bearing in-cell LOD is **`BSLODTriShape`** (mesh-level), whose foundation
(`bs_lod_cutoffs`) was **already parked** — so the foundation goal is met on both fronts.
The runtime switch (either node-child visibility or mesh draw-count) is deferred: it is a
load-bearing walk/draw change for a **perf-only** gain on modest content while the engine
runs with frame headroom — poor risk/reward until a perf need surfaces (same measure-first
verdict as `NiTextureEffect`).

When any consumer feature lands, its slice translates the already-captured field — no
parser change needed then.

---

## 3. Materials — the reference realisation

The material slice was executed this session as the template. Mechanics:

- **Canonical type**: ECS `Material` (`crates/core/src/ecs/components/material.rs`).
  - `metalness: f32`, `roughness: f32` — **plain, resolved, clamped to the renderer
    ranges** (`metalness ∈ [0,1]`, `roughness ∈ [0.04,1]`). The pre-canonical
    `metalness_override: Option<f32>` / `roughness_override: Option<f32>` + per-draw
    `classify_pbr` fallback are gone.
  - `material_kind: u32` — **kept as-is.** It is the GPU shader-dispatch contract
    (`GpuInstance.material_kind`, the `material_kind == N` ladder in `triangle.frag`).
    Its values (0–20 vanilla `shader_type`; 100/101 engine-synthesized
    GLASS/EFFECT_SHADER) are already resolved-at-parse and game-agnostic — a CPU
    `SurfaceClass` enum would only have to lower back to the same `u32` and would
    add a second place the ladder lives (drift risk vs the shader). **Future-slice
    invariant**: any `SurfaceClass` enum MUST lower to the exact `triangle.frag`
    ladder, and is a shader-adjacent change.
- **Boundary pipeline**: all four sites below are part of the material contract.
  External-material enrichment runs only when that source exists; the remaining
  sites form the common lowering path rather than renderer post-processes:

  1. `byroredux/src/asset_provider/material/merge.rs::merge_external_material` resolves
     BGSM/BGEM data into `ImportedMaterial` before canonical lowering.
  2. `byroredux/src/material_translate/core.rs::translate_material` is the sole lowering
     step. Its live signature takes
     `(&ImportedMaterial, mesh_name: Option<&str>, ResolvedPaths,
     extra_material_flags: u32) -> Material`. In particular, it cannot inspect an
     `ImportedMesh`; geometry-dependent material translation is excluded by the
     type boundary.
  3. `byroredux/src/material_flags.rs::pack_imported_material_flags` is the shared
     feature-bit packer called inside `translate_material` (it moved out of
     `cell_loader` beside the translator in #6712); it runs for both cell and
     loose-NIF lowering. Placement-only bits
     arrive separately through `extra_material_flags`. One is the daylight-backdrop
     bit (`MAT_FLAG_DAYLIGHT_BACKDROP`): the Nellis hangar shell, and in an
     interior a FO3/FNV window's white daylight card (#7948). The card match
     reads geometry, so it runs at the cell spawn site
     (`cell_loader/spawn/mesh_instance.rs::daylight_backdrop_flags`), not in the
     translator. The fourth union
     contributor — the `_msn`-name classifier — is a name-keyed rule inside
     `translate_material` itself (see the lowering step 2 note above), not a
     bit any caller passes in.
  4. `Material::resolve_pbr` runs inside the lowering step and guarantees finite,
     clamped canonical PBR scalars before the result reaches ECS consumers.
  5. `byroredux/src/material_translate/`'s `resolve_normal_alpha_spec_roughness`,
     `resolve_msn_z_source` and `resolve_unresolved_gloss_neutral_roughness`
     finish the three texture-dependent fields once `MaterialTextureHandles` is
     attached — the second phase, below.

- **Drawn-surface exemptions, recorded** (#4304). "Every drawn surface's
  canonical material is produced at one boundary" has deliberate
  exemptions:
  - Cornell's synthetic fixtures (the Cornell room lives in
    `cornell/builders.rs`, outside the spawner scan's roots by choice; the
    M-LIGHT reference rungs in `cornell/reference.rs` also hand-build a
    fixture-only `AnimationClip` for their sway proxy — the one canonical clip
    not produced by `convert_nif_clip` / `convert_hkx_clip`, and every Cornell
    `MeshHandle` insert still goes through `builders.rs`);
  - `crates/save`'s reconstructed materials (`restore_world` reinserts
    saved `Material`s through the save registry);
  - **EXAL ground cover**: blades shade from `GroundCoverPalette`
    (`groundcover_translate.rs`) with no `Material`, no `GpuMaterial` row and
    no `MaterialTable` intern. That is the correct shape (no `Imported*`
    tier, no renderer per-game branch — the palette IS the canonical
    translation of the species table), recorded here so the next audit does
    not re-derive it. See `exal-groundcover.md`.
  - **mesh → participating medium** (§2 "Participating media"): beam/fog
    cards that spawn as `FogVolume`s with no `Material` at all — a
    translation to a different canonical category, recorded there with its
    path scope and media tuning constants (#5102).
  - `scene.rs`'s four material-free demo primitives (`cube`, `quad`,
    `red_tri`, `blue_tri`), exempt by entity name in the spawner guard.

  The spawner guard (`every_exterior_spawner_inserts_a_boundary_material`,
  `material_translate/translate_tests.rs`) owns the current set — it is the source of truth
  for the count, not this list. It also records two **scan-level**
  exemptions that are not boundary exemptions: the LOD-water `plane.entity`
  re-insert keeps the `Material` `spawn_lod_water_plane` already translated
  (#5243), and `npc_spawn/resumable/mod.rs`'s mock `MeshHandle`s are
  test-only (stripped by the scan's inline-test-module rule).

- **Two-phase boundary** (#2330). `translate_material` runs *before* texture
  handles exist, so any field whose value depends on which textures actually
  resolved cannot be finished there. Three are (#4228 — this table previously
  undercounted the third):

  | Phase | Site | Writes |
  |---|---|---|
  | 1 — base lowering | `translate_material` | the `Material` literal: scalars, colours, flags, glass classification, `resolve_pbr` clamping |
  | 2 — post-texture | `resolve_normal_alpha_spec_roughness` | `Material::roughness` for the normal-alpha-as-spec convention (#1480) |
  | 2 — post-texture | `resolve_msn_z_source` | `MAT_FLAG_MSN_HAS_AUTHORED_Z` for model-space normals (#2826) |
  | 2 — post-texture | `resolve_unresolved_gloss_neutral_roughness` | `Material::roughness`, when authored BGSM PBR scalars sit at the near-mirror floor and no gloss map *resolved* to modulate them (#3905; the glass classifier's forced mirror panes are exempt, #5230) |

  All three Phase-2 resolvers run at **every `translate_material` caller that
  attaches `MaterialTextureHandles`**, immediately after that attachment. Since
  #6690 that is **one call site**: `attach_mesh_components` in
  `scene/mesh_entity.rs`, the shared step both `scene/nif_loader.rs` and
  `cell_loader/spawn/mesh_instance.rs` attach through. The other two
  production callers, `cell_loader/placement_lod.rs` and
  `cell_loader/object_lod.rs` (a caller since #4245), are exempt because they
  attach no `MaterialTextureHandles` and run no BGSM merge. The first two
  resolvers early-return without the component; the third does not (an absent
  component defaults its gloss-map handle to `0`, which *satisfies* its
  predicate) and is inert there only because its `bgsm_pbr_scalars_authored`
  gate is false without a BGSM merge — so a handle-less site that merges a BGSM
  must not call it (#3465, #4246; the text used to say "both spawn sites",
  which stopped identifying the set once the third caller landed).

  The texture-only boundary (`translate_texture_only_material*`, used by the
  exterior terrain / water spawners) has Phase-2 callers of its own:
  `cell_loader/terrain_lod_btr.rs` and `cell_loader/terrain_lod.rs` (the
  synthesized-block path, when it bound a normal map) call `resolve_msn_z_source`
  (#4632). The `.btr` case is the one that matters: its
  `.btr` NIFs author the model-space-normals bit, and their normal maps are
  DXT5 with an authored, signed blue axis, so `MAT_FLAG_MSN_HAS_AUTHORED_Z` has
  to be resolved from the bound DDS; reconstructing |z| in the shader would
  lose the sign over half the terrain's folds. The three terrain spawners
  (`terrain.rs`, `terrain_lod.rs`, `terrain_lod_btr.rs`) deliberately do
  **not** call the other two resolvers, and that is inert by construction,
  not an omission (#4264). `resolve_normal_alpha_spec_roughness`'s overwrite
  arm cannot fire on this boundary's output: `Material::default()` seeds
  `specular_strength = 1.0` (the arm needs `> 1.2`) and `env_map_scale` is
  0.0, and an alpha-bearing terrain normal is consumed per-pixel by the shader
  as the specular mask anyway. `resolve_unresolved_gloss_neutral_roughness`
  only acts on authored BGSM PBR scalars, which texture-only surfaces never
  have. If either resolver's gates are widened, re-audit these spawners
  before the new reach can touch terrain.

  All three are idempotent and read only canonical components, so this
  is a staging constraint rather than a mutable-state leak — and it is why the
  render path carries no material heuristic of its own (#1480's "resolve once
  at spawn" contract).

  This is load-bearing for Skyrim: it ships no dedicated gloss map and puts its
  spec mask in the normal-map alpha, so most Skyrim architecture's shipped
  roughness comes from Phase 2, not Phase 1's literal. **Per-game material logic
  must account for both write sites** — a Phase-1-only change will not stick for
  a field Phase 2 also writes.

  The lowering step:

  1. copies the scalars / colours / flags across;
  2. packs `effect_shader_flags` as the union of the BSEffect SLSF bits, the BGSM
     v>2 bits, the caller's extra bits (REFR-overlay model-space-normals on the
     cell path; `0` on the loose-NIF path), and the `_msn`-name classifier
     (#4548): a normal slot whose resolved path ends `_msn.dds` sets
     `MODEL_SPACE_NORMALS` *here, inside `translate_material`* — the
     classifier lives at the NIFAL boundary, not in the renderer and not as a
     per-game special case. Bethesda's FaceGen pipeline swaps the generated
     head's normal texture to the per-NPC `_msn` without touching the shared
     skin material's authored bool, so the texture name is authoritative
     where the BGSM bit is stale. Census (2026-09-21, vanilla corpora): fires
     on FO4 only — 1,470 FaceCustomization heads + 3 inert dead-path bodies —
     and zero times on Skyrim LE/SE, FO76, FNV, FO3, and Oblivion;
  3. seeds `metalness`/`roughness` from the pre-resolved override (`Some`) or a `NaN`
     sentinel. Three content classes reach the two arms today. Most NIF import ran
     the keyword classifier at import (`classify_legacy_pbr`,
     `crates/nif/src/import/mesh/`) and arrives `Some(…)` — `resolve_pbr` only
     clamps those. #2707's Starfield material-reference stubs arrive with BOTH
     overrides `None` (the walker returns before writing any field for a stub),
     and the BGEM merge deliberately leaves the NaN sentinel: a CDB lookup MISS
     keeps it, while a CDB HIT stamps `PbrMaterial::NO_SIGNAL_NEUTRAL` (#5197)
     so the classifier's filename arm cannot fabricate conductors out of asset
     names. The classifier arm is therefore LIVE — for CDB misses and BGEM
     content — not a backstop for hypothetical future sources. (#1346 / D7-01;
     corrected by #5279, the third copy of the stale claim #4441 fixed in
     rustdoc.)
     The classifier also reads `PbrClassifierInputs::has_env_mask` (2ed1d91ce,
     #6816): an env-mapped surface (`env_map_scale > 0.3`) that authors an
     environment mask is capped at `ENV_MASK_ROUGHNESS_CEILING` (0.55, under the
     renderer's `roughness < 0.6` reflection gate), and the fragment shader
     blends metalness toward 0.9 per mask texel for `materialKind == 0`. The
     input is fed by the two live wires — `MaterialInfo::classify_legacy_pbr`
     (import) and the overlay recompute in `translate_material_with_provenance`
     — and not by `resolve_pbr`, whose `Material` carries no mask (it passes
     `false`; the arm is live only for BGEM / CDB-miss stubs). The wires are
     pinned by `an_authored_env_mask_reaches_the_classifier_through_the_adapter`
     and `overlay_recompute_forwards_the_environment_mask_role`; the shader
     literals by `env_mask_classifier_and_shader_literals_agree`. Both wires
     enable the ceiling only for default lit materials (kind 0), which also
     receive the shader's per-texel mask weighting. Other kinds retain their
     regular roughness and their authored environment-mask role.

     Run `cargo run --release -p byroredux-nif --example env_mask_census -- <archive>...`
     to compare inline classification with and without the ceiling. Counts
     are per imported shape. A declared sidecar is counted separately because
     resolving it can change the inline scalars.

     | Archives | Material kind | Mask and scale > 0.3 | Already below 0.6 | Crossed below 0.6 with ceiling |
     |---|---:|---:|---:|---:|
     | Fallout New Vegas base meshes | 0 | 3,576 | 591 | 2,971 |
     | Fallout 3 base meshes and all five DLC main archives | 0 | 3,855 | 561 | 3,277 |
     | Skyrim SE Meshes0 and Meshes1 | 1 | 2,583 | 2,148 | 95 |
     | Fallout 4 Meshes, MeshesExtra and six DLC main archives, inline | 1 | 38 | 36 | 0 |
     | Fallout 4 same archives, inline | 101 | 168 | 108 | 60 |
     | Fallout 4 same archives, sidecar declared | 101 | 361 | 268 | 93 |

     The Skyrim SE and Fallout 4 entries show the effect of lifting the
     kind-0 gate for comparison. Skyrim SE's ebony cuirass is one of the
     cases that would enter the reflective tier without the matching mask
     weighting.
  4. classifies glass once, alpha-aware
     (`helpers::classify_glass_into_material_with_provenance`), after the PBR
     resolve so the forced glass roughness wins. The classifier consumes two
     distinct provenance signals: `external_material_resolved` gates keyword
     promotion of effect carriers (#4283 — an external material description was
     resolved, whatever its format), while `from_bgsm` separately gates
     overriding an authored lit dispatch `2..=20` (#4855 — the FO4
     spec-glossiness convention). The bare `classify_glass_into_material` name
     is a `#[cfg(test)]` shim (`helpers.rs`) that pins `from_bgsm = false`;
     production calls only the `_with_provenance` form.
- **De-duplication**: the two ~110-line `Material` construction sites
  (`cell_loader/spawn/mesh_instance.rs`, `scene/nif_loader.rs`) now both call
  the common lowering boundary, and since #6690 both reach it through the one
  attach step in `scene/mesh_entity.rs`. A field added in one place can no longer silently
  diverge the two load paths.
- **Renderer**: `render/static_meshes.rs` reads `m.metalness` / `m.roughness`
  directly — no per-draw keyword scan.

### Layering note

`translate_material` lives in the top `byroredux` crate (not `core` / `nif`)
because it folds in `classify_glass_into_material_with_provenance` (needs
`byroredux_renderer::MATERIAL_KIND_GLASS`) and consumes the spawn sites' resolved
common texture set (BGSM `material_path` → real textures, `StringPool`-resolved).
This is the expected shape: a category whose translation needs renderer constants
or asset-provider state translates in the top crate; a category whose translation
is self-contained (geometry, skinning) can translate inside `crates/nif`.

---

## 4. Emissive scale — ground-truth measurement (2026-05-28, re-censused 2026-08-29)

`Material.emissive_mult` is fed by three NIF shader-property classes with possibly
different scales (`EmissiveSource`): `Material` (`NiMaterialProperty.emissive_mult`,
legacy), `Lighting` (`BSLightingShaderProperty.emissive_multiple`, Skyrim+/FO4), and
`Effect` (`BSEffectShaderProperty.base_color_scale`, FO4+ — semantically a
diffuse-tint scale, not emissive). Per the no-guessing policy, no normalization is
applied until the per-source scales are measured.

Instrumentation: `crates/nif/examples/material_dump.rs` prints an `emSrc` column
(`mat` / `lit` / `fx` / `-`) beside `emisM` for a single NIF;
`crates/nif/examples/emissive_census.rs` (#3337) sweeps whole archives and
histograms `emissive_mult` per source, filtered through
`emissive_contribution_is_authored`.

### Findings — full census (2026-08-29)

The 2026-05-28 pass sampled ~4 values per source, which is not enough to
characterise a distribution; #3337 replaced it with a full archive sweep.
Every `.nif` in FNV `Fallout - Meshes.bsa`, Skyrim SE `Skyrim - Meshes{0,1}.bsa`
and FO4 `Fallout4 - Meshes{,Extra}.ba2` — 196,794 files, 20,288
authored-emissive meshes:

| Source | Game | Meshes | Mode | 2nd mode | `>= 10` |
|---|---|---:|---:|---:|---:|
| `Material` | FNV | 5,670 | **1.0** (1,912) | 2.0 (1,454) | 635 (**11.2 %**) |
| `Lighting` | Skyrim SE | 2,388 | **1.0** (508) | 2.0 (300) | 31 (1.3 %) |
| `Lighting` | FO4 | 1,939 | **0.05** (1,187) | 1.0 (255) | 23 (1.2 %) |
| `Effect` | Skyrim SE | 4,695 | **1.0** (2,416) | 2.0 (588) | 3 (0.1 %) |
| `Effect` | FO4 | 5,596 | **1.0** (3,556) | 2.0 (334) | 186 (3.3 %) |

**Conclusion: still no per-source normalization — but two of the 2026-05-28
statements do not survive the census and are withdrawn.**

1. *Withdrawn: "the legacy `Material` 7.5 is an authored bright-neon outlier."*
   FNV's `Material` distribution has a clear **secondary mode at exactly 10.0**
   (477 meshes) and a tail through 100.0; 11.2 % of its authored-emissive meshes
   sit at `>= 10`, roughly an order of magnitude more of them than either modern
   source. That is an authoring-convention difference, not a scattered outlier tail.
2. *Withdrawn: "all three sources cluster at ~1.0."* **FO4's `Lighting` mode is
   0.05**, carried by 61 % of its meshes (1,187 / 1,939) — 20× below every other
   population. Skyrim's `Lighting` mode is 1.0, so this is a per-**game** shift
   inside one source, which a per-source constant could not express anyway.

What *is* confirmed is the thing the canonical tier actually depends on: no source
is systematically offset from the others by a fixed factor, so there is no
normalization constant to apply, and inventing one would be a
`feedback_no_guessing` violation in the other direction. Open question Q2 in
`material-abstraction.md` stays **resolved as no-op** on that ground — not on the
"shared ~1.0 scale" claim, which is now known to be false for FO4.

Two live consequences are recorded rather than fixed here:

- `triangle.frag:1420`'s `min(emissiveColor * emissiveMult * emissiveMask,
  vec3(64.0))` ceiling bounds FNV's 100× materials. That ceiling is a
  **render-time material decision** doing work the canonical tier declined to do —
  a NIFAL boundary smell, tracked as such rather than moved, since moving it
  would mean picking a number.
- FO4's 0.05 `Lighting` mode means an FO4 emissive surface is, by default,
  authored 20× dimmer than the Skyrim equivalent. Whether that is compensated
  elsewhere in FO4's pipeline (light-template scaling, exposure) is unmeasured
  and must be censused on that side before anyone rescales it.

### Starfield (`EmissiveSettingsComponent`) — parked, not measured here (#5503)

Starfield's emissive is a **physical luminance**, not a Gamebryo multiplier, so
it does not belong in the table above and has no row in it. Figures from
`AUDIT_NIFAL_2026-10-09` (not re-run here): `LuminousEmittance` on enabled
`EmissiveSettingsComponent` instances runs 50 to 5,199.2 (mode 50, p90
1,362.9; all instances p50 200, max 30,000), and the 215 `ColorEmissive`-
inheriting referenced roots author 100–500 — i.e. 100× to 10,000× the 0.05–10
modes above, against the shader's 64 ceiling. `EmittanceSettings` also
carries `AdaptiveEmittance` (true on 811 `LayeredEmissivityComponent`
instances) and `ExposureOffset` (present on 1,820), and the dominant emissive
carrier is `BSMaterial::LayeredEmissivityComponent` (32,817 instances vs
1,058 for `EmissiveSettingsComponent`), which has no capture at all.

Decision (#5503, no-guessing): the arm is **parked** — nothing is forwarded
onto the canonical `Material` — until a physical-luminance → canonical mapping
is *measured* (a Starfield row here, with the §4 tooling) or Starfield gets
its own `EmissiveSource`. The earlier claim that the EV100-metered HDR pipeline
"consumes linear luminance natively" was unsourced and is withdrawn: the rest
of the scene is monitor-space radiance. The capture should target
`LayeredEmissivityComponent` first, ahead of `EmissiveSettingsComponent`.

---

## 5. Rollout order (later sessions)

1. ~~Materials~~ — done (this session).
2. ~~Nodes / passthroughs~~ — triaged (2026-05-28): the four unconsumed fields are
   formally recorded as raw-tier-parked with deferred translation (see the Nodes
   leak-inventory entry), each blocked on a not-yet-existing consumer feature.
3. ~~Particles (emitter base)~~ — done (2026-05-28): authored kinematic + lifetime
   params override the preset. Follow-ups: spawn rate, grow/fade size, multi-emitter
   attribution.
4. ~~Collision~~ — audited (2026-05-28): found + fixed two dropped shapes
   (`BhkMultiSphereShape`, `BhkConvexListShape`). The live coverage inventory is
   `import/collision/shape.rs::resolve_shape_inner`; remaining gaps (FO4+ NP blob,
   phantoms) are documented limitations.
5. ~~Emissive unification~~ — resolved no-op (2026-05-28; re-censused 2026-08-29,
   #3337): no source is offset from the others by a fixed factor, so there is no
   normalization constant to apply. The original "all three share a ~1.0 scale"
   framing is withdrawn — FNV `Material` has a 10.0 secondary mode and FO4
   `Lighting` a 0.05 primary one (§4).

Each step ships independently behind `cargo test`; none touches the Vulkan
render-pass / pipeline (the shader already consumes canonical flags).

## 6. Tooling

- `crates/nif/examples/emissive_census.rs` — whole-archive `emissive_mult`
  histogram per `EmissiveSource` (BSA or BA2; grounds §4).
- `crates/nif/examples/material_dump.rs` — per-mesh canonical-material dump
  (`kind / metO / rghO / gloss / env / specS / specClum / emisM / emSrc / alpha /
  decal / path`).
- `crates/bsa/examples/bsa_grep.rs` / `bsa_extract_one.rs` — find + extract a single
  NIF from a BSA for inspection.
- `tex.missing` / `mesh.info` debug-server commands — runtime per-entity material
  inspection (`byro-dbg` attach).
