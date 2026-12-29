//! Spawn ECS entities for one cached NIF placement.
//!
//! Per REFR placement the loader calls `spawn_placed_instances` to
//! create the actual ECS entities (mesh draw, lights from NiLight
//! blocks, particle emitters, collision shapes) under a single
//! `placement_root` parent. Driven by `load_references`; called once
//! per placement at cell load time.

use byroredux_core::ecs::components::{FormIdComponent, Locked};
use byroredux_core::ecs::{
    BSXFlags, Billboard, GlobalTransform, LightSource, SceneFlags, TextureHandle, Transform, World,
    WorldBound,
};
use byroredux_core::form_id::{FormIdPair, FormIdPool};
use byroredux_core::math::coord::EXTERIOR_CELL_UNITS;
use byroredux_core::math::{Quat, Vec3};
use byroredux_plugin::esm;
use byroredux_plugin::esm::cell::TextureSet;
use byroredux_renderer::{MeshUploadSource, SceneMeshUpload, VulkanContext};
use std::time::{Duration, Instant};

use crate::asset_provider::{
    derive_normal_map_path, derive_present_normal_map_path, resolve_texture, MaterialProvider,
    TextureProvider,
};
use crate::components::{DoorTeleport, MaterialTextureSource};

use super::nif_import_registry::CachedNifImport;
use super::references::attach_light_flicker_if_needed;
use super::refr::{
    canonical_swap_target, mswp_source_matches, same_material_path, RefrTextureOverlay,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct PlacementSpawnTimings {
    pub cpu_upload: Duration,
    pub blas: Duration,
    /// This placement authored an opaque FO4+ packed-Havok object and
    /// received a render-geometry compatibility collider.
    pub packed_collision_fallbacks: u32,
    /// This placement authored opaque packed collision but had no safe render
    /// geometry from which to build a compatibility collider.
    pub unresolved_packed_collision: u32,
    /// #4198 — this placement's static-BLAS batch: meshes submitted, and how
    /// many of those the budget admitted. Summed per cell by the caller.
    pub blas_requested: u32,
    pub blas_built: u32,
}

/// #2355 / SF-D8-04 — before `PackedAabbProxy` existed, this function only
/// ever returned `ArchitectureTriMesh` or `None`, so every Starfield
/// Clutter/Actor placement whose collision routes through the undecoded
/// `BhkSystemBinary` blob (see `crates/nif/src/import/collision/mod.rs`)
/// spawned with **no collider at all** — not even an approximate one.
/// `PackedAabbProxy` (below) closes that: any layer with
/// `authoring.needs_packed_collision_fallback()` now gets a conservative
/// AABB proxy instead of silently dropping collision. Bethesda containers
/// built into the level (footlockers, vending machines) are classified
/// `RenderLayer::Architecture` at spawn, so they already hit the more
/// precise `ArchitectureTriMesh` arm — the "container" gap in #2355's
/// title was Architecture-adjacent Clutter/Actor content, which this arm
/// covers. See `references/mod.rs`'s `packed_collision_fallbacks` /
/// `unresolved_packed_collision` per-cell log line for the measurable
/// count of placements this fallback catches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MissingCollisionFallback {
    None,
    /// Precise per-submesh static triangles for structural content.
    ArchitectureTriMesh,
    /// One conservative placement-following cuboid for opaque packed Havok.
    PackedAabbProxy,
}

/// Whether a mesh's render geometry is a plausible stand-in for solid
/// collision. Decals and alpha-tested overlays are planes laid over other
/// surfaces; fire-refraction and `BSEffectShaderProperty` meshes are VFX
/// sheets (rapids, waterfalls, mist, god-rays) that the game never collides
/// with. A synthesised trimesh from one of those is a zero-thickness wall
/// across open ground — the Riverwood `FXrapidsBig01` sheets wedged the
/// character capsule on the riverbank.
///
/// #6459 — FO3 / FNV author the same VFX sheets (light beams, light rays,
/// glow fills, dust shafts, bright spots) as `BSShaderNoLightingProperty` plus
/// a blended `NiAlphaProperty`: no effect shader, no alpha test, so they used
/// to pass. The dialect-independent signal is the canonical material: an
/// unlit ([`MATERIAL_KIND_NO_LIGHTING`]) alpha-blended surface is light made
/// visible, not a body. (FNV census: 98 non-marker STAT bases, 6,763 REFRs,
/// 6,726 under `meshes\effects\`.) An unlit *opaque* mesh (a sign, a screen)
/// is still solid.
///
/// #6519 — a Starfield `BSEffectShaderProperty` that is only a material-reference
/// stub never fills `effect_shader` (its fields are placeholders, #2353), yet the
/// import still tags it [`MATERIAL_KIND_EFFECT_SHADER`] — so the kind, not the
/// payload, is the effect-ness signal that survives the stub (88 stubs in 66 NIFs:
/// glow strips, LED spots, console screens, glass panes). Glass panes among them
/// are decided with the rest: an effect-shader surface is a sheet, never a body,
/// exactly as on Skyrim and FO76 where the same property fills `effect_shader`.
///
/// [`MATERIAL_KIND_EFFECT_SHADER`]: byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER
///
/// #6555 — Oblivion has neither signal: its cobwebs, hanging crud and FX sheets
/// (light beams, clouds, ground mist) are lit `NiAlphaProperty`-blended meshes
/// with `material_kind == 0`, the same material a rug or a glass pane has. What
/// they share is that the NIF authors no collision body, which is how every game
/// whose NIFs carry their own collision says "walk through this" — the original
/// engine gives such a mesh no body at all. So a blended surface is a stand-in
/// body only when collision *was* authored and the importer cannot read it (FO4+
/// packed Havok, a precombine's `_physics.nif`); with none authored it is an
/// overlay. (The 2026-10-31 Oblivion audit census: 19 STAT bases, 8,949 REFRs, 6,906 of them
/// cobwebs and `HangCrud01`.) An opaque surface keeps the fallback here; a classic-dialect
/// model that authored no body never reaches this predicate (#6549, [`missing_collision_fallback`]).
///
/// An alpha-tested mesh is a cutout, not a body (Refs #6677): leaf cards, fence mesh and cobwebs are
/// not solid. Two exceptions, both decided last and only for a mesh nothing else has ruled out.
/// Where the NIF authored collision the importer cannot read (the same condition as the blended
/// rule above), the flag is measured instead of trusted: `alpha_test_is_opaque` is
/// [`alpha_cutout`]'s answer for whether the mesh's own alpha test discards (at most
/// [`alpha_cutout::MAX_DISCARDED_SURFACE`] of) the surface it draws. It is a closure because the
/// answer costs a texture read, and it is asked only here. With no collision authored, an
/// alpha-tested mesh stays a cutout whatever its texture reads: nothing says it is a body.
///
/// [`MATERIAL_KIND_NO_LIGHTING`]: byroredux_renderer::MATERIAL_KIND_NO_LIGHTING
fn render_geometry_can_collide(
    material: &byroredux_nif::import::ImportedMaterial,
    authoring: byroredux_nif::import::collision::CollisionAuthoringSummary,
    alpha_test_is_opaque: impl FnOnce() -> bool,
) -> bool {
    let unlit_blended_sheet = material.material_kind == byroredux_renderer::MATERIAL_KIND_NO_LIGHTING
        && material.has_alpha;
    let blended_overlay = material.has_alpha && authoring.authors_no_body();
    !material.is_decal
        && material.effect_shader.is_none()
        && material.material_kind != byroredux_renderer::MATERIAL_KIND_EFFECT_SHADER
        && material.material_kind != byroredux_renderer::MATERIAL_KIND_FIRE_REFRACTION
        && !unlit_blended_sheet
        && !blended_overlay
        && (!material.alpha_test || (!authoring.authors_no_body() && alpha_test_is_opaque()))
}

fn missing_collision_fallback(
    collisions_empty: bool,
    authoring: byroredux_nif::import::collision::CollisionAuthoringSummary,
    base_layer: byroredux_core::ecs::components::RenderLayer,
) -> MissingCollisionFallback {
    use byroredux_core::ecs::components::RenderLayer;

    if !collisions_empty {
        return MissingCollisionFallback::None;
    }
    if base_layer == RenderLayer::Architecture {
        // #6549 — a classic-dialect model that authored no body has none in the original engine
        // (FNV's sky planes and cave fungus stalks, FO3's rubble, Skyrim's water planes).
        if authoring.walk_through_by_authoring() {
            return MissingCollisionFallback::None;
        }
        return MissingCollisionFallback::ArchitectureTriMesh;
    }
    if authoring.needs_packed_collision_fallback()
        && matches!(base_layer, RenderLayer::Clutter | RenderLayer::Actor)
    {
        return MissingCollisionFallback::PackedAabbProxy;
    }
    MissingCollisionFallback::None
}

#[derive(Clone, Copy)]
struct ProxyMeshGeometry<'a> {
    positions: &'a [[f32; 3]],
    translation: Vec3,
    rotation: Quat,
    scale: f32,
}

/// Union mesh geometry in placement-local space. Mesh-local TRS is applied,
/// while the outer REFR transform is deliberately left for the proxy entity's
/// parent relationship: keeping the result in placement-local units lets
/// transform propagation follow a moved/rotated/scaled placement.
///
/// The REFR scale is **not** baked in here. `collision_shape_to_parts` applies
/// `GlobalTransform::scale` exactly once at the solver boundary (#2860), and
/// the ghost's propagated global carries `ref_scale` — so pre-baking produced
/// `ref_scale²` half-extents (#3959). This is the same contract
/// `synthesize_static_trimesh` was moved onto in `b8c4e6af`.
fn transformed_mesh_aabb<'a>(
    meshes: impl IntoIterator<Item = ProxyMeshGeometry<'a>>,
) -> Option<(Vec3, Vec3)> {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut points = 0usize;
    for mesh in meshes {
        if !mesh.translation.is_finite()
            || !mesh.rotation.is_finite()
            || mesh.rotation.length_squared() <= f32::EPSILON
            || !mesh.scale.is_finite()
        {
            continue;
        }
        let rotation = mesh.rotation.normalize();
        for point in mesh.positions {
            let point = Vec3::from_array(*point);
            if !point.is_finite() {
                continue;
            }
            let point = mesh.translation + rotation * (point * mesh.scale);
            if point.is_finite() {
                min = min.min(point);
                max = max.max(point);
                points += 1;
            }
        }
    }
    (points > 0).then_some((min, max))
}

fn synthesize_packed_collision_proxy(
    meshes: &[byroredux_nif::import::ImportedMesh],
    ref_scale: f32,
) -> Option<(Vec3, byroredux_core::ecs::components::CollisionShape)> {
    use byroredux_core::ecs::components::CollisionShape;

    if !ref_scale.is_finite() {
        return None;
    }

    // #2531 / NIFAL-D6-NEW-01 — `mesh.positions` on a skinned mesh is
    // bind-pose (rest-pose) local geometry, the exact array GPU skinning
    // deforms at render time — NOT a runtime-posed shape. A T-pose
    // skeleton's splayed limbs would union into a substantially
    // oversized, permanently-wrong box (this proxy is `Keyframed` and
    // parented to `placement_root`, never re-derived per-pose). Mirrors
    // the Architecture-trimesh fallback's `mesh.skin.is_none()` gate —
    // but unlike that per-submesh loop (where skipping one skinned
    // submesh still leaves colliders from the rest), creature content is
    // commonly skinned end-to-end, so an outright skip here would
    // silently regress back to #2355's "no proxy at all" for exactly the
    // population most likely to need one. Skinned submeshes instead
    // contribute their own pose-independent local bounding sphere
    // (already computed at import time from bind-pose extent, but
    // consumed as a SPHERE rather than raw extremity positions, so
    // rotation can't amplify it into something larger than the mesh
    // actually occupies).
    let rigid_geometry = meshes
        .iter()
        .filter(|mesh| {
            mesh.skin.is_none()
                && !mesh.material.is_decal
                && !mesh.material.alpha_test
                && mesh.material.material_kind != byroredux_renderer::MATERIAL_KIND_FIRE_REFRACTION
                && !mesh.positions.is_empty()
        })
        .map(|mesh| ProxyMeshGeometry {
            positions: &mesh.positions,
            translation: Vec3::from_array(mesh.translation),
            rotation: Quat::from_array(mesh.rotation),
            scale: mesh.scale,
        });

    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut any = false;
    if let Some((rigid_min, rigid_max)) = transformed_mesh_aabb(rigid_geometry) {
        min = min.min(rigid_min);
        max = max.max(rigid_max);
        any = true;
    }

    for mesh in meshes.iter().filter(|m| m.skin.is_some()) {
        let translation = Vec3::from_array(mesh.translation);
        let rotation = Quat::from_array(mesh.rotation);
        if !translation.is_finite()
            || !rotation.is_finite()
            || rotation.length_squared() <= f32::EPSILON
            || !mesh.scale.is_finite()
        {
            continue;
        }
        let local_center = Vec3::from_array(mesh.local_bound_center);
        if !local_center.is_finite() || !mesh.local_bound_radius.is_finite() {
            continue;
        }
        // A sphere's shape is rotation-invariant, so its world AABB
        // contribution is exact (not an approximation the way unioning
        // rotated cube corners would need multiple sample points to
        // bound) — transform the center through the mesh's local TRS and
        // scale the radius by the (uniform) mesh scale only.
        let rotation = rotation.normalize();
        let world_center = translation + rotation * (local_center * mesh.scale);
        let world_radius = mesh.local_bound_radius * mesh.scale.abs();
        if world_radius <= 0.0 {
            continue;
        }
        let r = Vec3::splat(world_radius);
        min = min.min(world_center - r);
        max = max.max(world_center + r);
        any = true;
    }

    if !any {
        return None;
    }
    let center = (min + max) * 0.5;
    // Thin render cards still need a non-zero physical thickness. Half a
    // Gamebryo unit is small relative to clutter and actor bounds, while
    // avoiding a degenerate parry cuboid.
    let half_extents = ((max - min) * 0.5).max(Vec3::splat(0.5));
    // #2543 — corrupt geometry can drive `max - min` non-finite or
    // absurdly large on its own (the union above only skips individual
    // non-finite *points*, it never bounds the accumulated extent).
    // Reject non-finite outright (mirrors the `finite_vec` pattern every
    // other `CollisionShape` producer uses, e.g. `BhkBoxShape` at
    // `crates/nif/src/import/collision/shape.rs`), then clamp to the same
    // "corrupt content" ceiling the exterior-cell RT precision guard
    // already treats as the hard upper bound for a sane spatial magnitude
    // (`RT_ABSOLUTE_PRECISION_CEILING`, #1495) — a finite-but-extreme
    // extent shouldn't hand Rapier a collider that dwarfs the world and
    // corrupts its broad-phase for every other body in the scene.
    //
    // #3959 — the REFR scale is no longer part of this product, so the
    // ceiling here bounds authored local units. `clamp_shape_extent`
    // (`crates/physics/src/convert.rs`) re-applies the same 2^20 bound
    // *after* multiplying by `GlobalTransform::scale`, so the value Rapier
    // actually receives is still capped — that was #2543's real guarantee.
    if !half_extents.is_finite() {
        return None;
    }
    let half_extents = half_extents.min(Vec3::splat(
        super::references::RT_ABSOLUTE_PRECISION_CEILING,
    ));
    Some((center, CollisionShape::Cuboid { half_extents }))
}

pub(super) fn spawn_packed_collision_proxy(
    world: &mut World,
    cached: &CachedNifImport,
    placement_root: byroredux_core::ecs::EntityId,
    placement: Transform,
    placement_fid: Option<byroredux_core::form_id::FormId>,
    base_layer: byroredux_core::ecs::components::RenderLayer,
) -> bool {
    let Transform { translation: ref_pos, rotation: ref_rot, scale: ref_scale } = placement;
    use byroredux_core::ecs::components::{MotionType, PhysicsSourceForm, RigidBodyData};
    use byroredux_core::ecs::Parent;

    let Some((local_center, shape)) = synthesize_packed_collision_proxy(&cached.meshes, ref_scale)
    else {
        return false;
    };
    let (world_center, world_rot, _) = GlobalTransform::compose_trs(
        ref_pos,
        ref_rot,
        ref_scale,
        local_center,
        Quat::IDENTITY,
        1.0,
    );
    let motion_type = scripted_motion_type(world, placement_fid).unwrap_or(MotionType::Keyframed);
    let ghost = world.spawn();
    world.insert(ghost, Transform::new(local_center, Quat::IDENTITY, 1.0));
    world.insert(ghost, GlobalTransform::new(world_center, world_rot, 1.0));
    world.insert(ghost, shape);
    world.insert(ghost, byroredux_core::ecs::components::SynthesizedCollider);
    world.insert(
        ghost,
        RigidBodyData {
            // The packed blob's mass and motion type are unknown. Kinematic is
            // conservative and follows any script/animation that moves the
            // placement root instead of drifting away from the visual model.
            // A script's `SetMotionType` wins (#6237).
            motion_type,
            ..RigidBodyData::static_body()
        },
    );
    world.insert(ghost, Parent(placement_root));
    crate::helpers::add_child(world, placement_root, ghost);
    if let Some(fid) = placement_fid {
        world.insert(ghost, PhysicsSourceForm(fid));
    }
    world.insert(ghost, base_layer);
    true
}

/// `true` when an `ImportedLight` would actually spawn a `LightSource`
/// entity. Authored-off placeholder lights (FNV light-bulb meshes
/// park a zero-colour `NiPointLight` to mark intent without baking
/// the colour; the ESM LIGH base record carries the real value)
/// fail this predicate so the ESM-fallback gate in
/// `spawn_placed_instances` can attach the authoritative LightSource
/// instead. Known exporter-artifact lights (`__MAX_Default_Light`,
/// #5189) fail it too — #5264: the spawn loop and the count gate must
/// share ONE predicate, else a LIGH whose model carries only the
/// artifact pair reports 1-2 "spawned" NIF lights while spawning 0,
/// suppressing the ESM-authored fallback and leaving the fixture dark.
///
/// Threshold of `1e-4` matches the in-loop check exactly — kept as
/// a free function so #632's regression tests can pin the predicate
/// without standing up a full Vulkan context.
pub(crate) fn is_spawnable_nif_light(light: &byroredux_nif::import::ImportedLight) -> bool {
    light.color[0] + light.color[1] + light.color[2] >= 1e-4
        && !light
            .name
            .as_ref()
            .is_some_and(|n| is_known_exporter_artifact_light_name(n))
}

/// F3 (2026-05-27) — build a static `CollisionShape::TriMesh` +
/// `RigidBodyData` from a render mesh's canonical local geometry.
/// Placement scale stays on `GlobalTransform`; the shared PHYSAL
/// converter applies it exactly once when registering the collider.
///
/// Used as a fallback when the source NIF authored no bhk collision —
/// the FO4+ Havok-content-system case. Returns `None` when the mesh
/// has no usable triangle data (degenerate index count). Vertices are
/// in NIF-local Y-up space, matching the entity's local `Transform`,
/// so the physics body's world placement composes correctly.
fn synthesize_static_trimesh(
    positions: &[[f32; 3]],
    mesh_indices: &[u32],
) -> Option<(
    byroredux_core::ecs::components::CollisionShape,
    byroredux_core::ecs::components::RigidBodyData,
)> {
    let shape = synthesize_static_trimesh_shape(positions, mesh_indices)?;
    // Static architecture — `RigidBodyData::static_body()` (zero mass,
    // friction 0.5, restitution 0.3). Same default the bhk extract
    // path uses for a `motion_type == Static` body.
    Some((shape, byroredux_core::ecs::components::RigidBodyData::static_body()))
}

/// The shape half of [`synthesize_static_trimesh`]: the model's cache builds
/// it once per distinct geometry and every placement clones the handle
/// (`CachedNifImport::synthesized_collision`, MRS-COL-002).
pub(crate) fn synthesize_static_trimesh_shape(
    positions: &[[f32; 3]],
    mesh_indices: &[u32],
) -> Option<byroredux_core::ecs::components::CollisionShape> {
    use byroredux_core::ecs::components::CollisionShape;

    let tri_count = mesh_indices.len() / 3;
    if tri_count == 0 {
        return None;
    }
    let vertices: Vec<Vec3> = positions
        .iter()
        .map(|p| Vec3::new(p[0], p[1], p[2]))
        .collect();
    let vert_count = vertices.len() as u32;
    let mut indices: Vec<[u32; 3]> = Vec::with_capacity(tri_count);
    for tri in mesh_indices.as_chunks::<3>().0 {
        // Defensive: skip any triangle that references a vertex out of
        // range (corrupt index buffer) so parry3d's trimesh builder
        // doesn't panic mid-cell-load.
        if tri[0] < vert_count && tri[1] < vert_count && tri[2] < vert_count {
            indices.push([tri[0], tri[1], tri[2]]);
        }
    }
    if indices.is_empty() {
        return None;
    }

    Some(CollisionShape::TriMesh { vertices: vertices.into(), indices: indices.into() })
}

/// Synthesise a static trimesh collider from render geometry and attach it
/// to a physics-only ghost entity.
///
/// This is the single collider-synthesis path for *all* renderable static
/// geometry, whatever kind of cell it came from. Gamebryo/Creation split
/// collision by cell type — interiors got authored `bhk` bodies while
/// exterior landscape was a separate engine-side heightfield subsystem —
/// but that split is an artifact of their architecture, not a property of
/// the data: a triangle is a triangle. ByroRedux keeps one path so terrain
/// and architecture cannot drift apart (pre-fix, exterior LAND tiles
/// rendered with no collider at all and the player fell through the world).
///
/// The ghost carries no `MeshHandle`, so it takes no BLAS entry, no TLAS
/// instance, and no render cost — Rapier only needs `CollisionShape` +
/// `RigidBodyData` + `GlobalTransform`. Returns `true` when a collider was
/// actually spawned. See R6a-stale-14-collider-partial.
///
/// `surface_material` is the authored Havok material when the source names
/// one the geometry itself cannot carry — a LAND tile's ground texture
/// (#6048); `None` keeps the static default.
pub(crate) fn spawn_trimesh_collider_ghost(
    world: &mut World,
    positions: &[[f32; 3]],
    mesh_indices: &[u32],
    placement: Transform,
    source_form: Option<byroredux_core::form_id::FormId>,
    surface_material: Option<u32>,
) -> bool {
    let Some((shape, body)) = synthesize_static_trimesh(positions, mesh_indices) else {
        return false;
    };
    spawn_collider_ghost(world, shape, body, placement, source_form, surface_material)
}

/// [`spawn_trimesh_collider_ghost`] for a shape that is already built, which
/// is how a model's placements share one set of buffers.
pub(crate) fn spawn_collider_ghost(
    world: &mut World,
    shape: byroredux_core::ecs::components::CollisionShape,
    mut body: byroredux_core::ecs::components::RigidBodyData,
    placement: Transform,
    source_form: Option<byroredux_core::form_id::FormId>,
    surface_material: Option<u32>,
) -> bool {
    let Transform { translation: pos, rotation: rot, scale } = placement;
    if let Some(material) = surface_material {
        body.surface_material = material;
    }
    if let Some(motion_type) = scripted_motion_type(world, source_form) {
        body.motion_type = motion_type;
    }
    let ghost = world.spawn();
    world.insert(ghost, Transform::new(pos, rot, scale));
    world.insert(ghost, GlobalTransform::new(pos, rot, scale));
    world.insert(ghost, shape);
    world.insert(ghost, body);
    world.insert(ghost, byroredux_core::ecs::components::SynthesizedCollider);
    if let Some(form_id) = source_form {
        world.insert(
            ghost,
            byroredux_core::ecs::components::PhysicsSourceForm(form_id),
        );
    }
    true
}

/// Count NIF lights that would survive `is_spawnable_nif_light`. The
/// ESM-fallback gate uses this instead of `nif_lights.is_empty()` so
/// a NIF carrying only zero-colour placeholders still receives the
/// ESM LIGH-authored `LightSource` (#632).
pub(crate) fn count_spawnable_nif_lights(
    nif_lights: &[byroredux_nif::import::ImportedLight],
) -> usize {
    nif_lights
        .iter()
        .filter(|l| is_spawnable_nif_light(l))
        .count()
}

/// Has a Papyrus `Disable()` been recorded against this placement?
///
/// #3278 — extracted from [`spawn_placed_instances`] so the decision is
/// unit-testable: that function needs a live `VulkanContext`, so the gate
/// itself would otherwise be reachable only on a machine with a GPU and real
/// game data. Same posture as [`count_spawnable_nif_lights`] above.
///
/// Answers `false` for every placement with no form id (the precombined and
/// loose-NIF spawn paths pass `None` — bake artifacts have no placement-level
/// identity to disable), and for a world with no `ReferenceEnableState` or no
/// `FormIdPool` registered. `ReferenceEnableState` is keyed by *local* form
/// id, matching `byroredux_scripting`'s own writers.
pub(crate) fn placement_is_disabled(
    world: &World,
    placement_fid: Option<byroredux_core::form_id::FormId>,
) -> bool {
    let Some(fid) = placement_fid else {
        return false;
    };
    let Some(local) = world
        .try_resource::<FormIdPool>()
        .and_then(|pool| pool.local_of(fid))
    else {
        return false;
    };
    // #6077 — through the enable-parent chain, so a child of a disabled
    // parent is disabled too.
    !byroredux_scripting::reference_enabled(world, local)
}

/// Is the reference whose own form id is `reference_form_id` (a
/// `PlacedRef::form_id`) disabled at spawn?
///
/// #4327 — the per-REFR form of [`placement_is_disabled`], for spawn paths
/// that hold the placed reference rather than an interned placement id. The
/// actor job, invisible trigger volumes and LIGH-only / fxlight placements
/// never reach `spawn_placed_instances`, so they bypassed that gate and a
/// `Disable()`d NPC, trigger or light respawned in full on the next load.
/// `load_references_budgeted` now asks this once per REFR, ahead of every
/// branch, and hands the answer to `spawn_placed_instances`.
///
/// #4813 — `initially_disabled` is the placement's authored "Initially
/// Disabled" flag. A scripted `Enable()`/`Disable()` recorded in
/// `ReferenceEnableState` overrides it; with no ledger at all the authored
/// flag still stands.
///
/// #6077 — `enable_parent` is the placement's `XESP`. A child's own flag and
/// any script override on it are inert: its state is its parent's, resolved
/// through the load order's authored table (`reference_enabled_with_parent`),
/// so a disabled quest-marker parent keeps its staged children hidden and a
/// script enabling it brings them back at the next load.
pub(crate) fn reference_is_disabled(
    world: &World,
    reference_form_id: u32,
    initially_disabled: bool,
    enable_parent: Option<byroredux_plugin::esm::cell::EnableParent>,
) -> bool {
    if let Some(parent) = enable_parent.filter(|parent| parent.form_id != 0) {
        return !byroredux_scripting::reference_enabled_with_parent(
            world,
            reference_form_id,
            Some(parent),
        );
    }
    match world.try_resource::<byroredux_scripting::ReferenceEnableState>() {
        Some(state) => !state.is_enabled_with_default(reference_form_id, initially_disabled),
        None => initially_disabled,
    }
}

/// The scripted lock override for this placement, if a fragment has
/// changed it this session (#4136).
///
/// `None` — no script has touched this reference, so the plugin's
/// authored `XLOC` stands. Keyed by *local* form id, matching
/// `byroredux_scripting`'s own writers, exactly as
/// [`placement_is_disabled`] is for its sibling ledger.
///
/// Takes the `FormIdPair` the caller already has rather than a `FormId`
/// handle, so this needs no `FormIdPool` lookup — the pair carries the
/// local id directly.
pub(crate) fn scripted_lock_override(
    world: &World,
    placement_form_id_pair: Option<FormIdPair>,
) -> Option<byroredux_scripting::LockOverride> {
    let pair = placement_form_id_pair?;
    world
        .try_resource::<byroredux_scripting::ReferenceLockState>()
        .and_then(|state| state.override_for(pair.local.0))
}

/// The motion type a script gave this placement's bodies with
/// `SetMotionType`, if one has (#6237). Applied to every collider the
/// placement spawns, so the change survives a save/load and a cell revisit
/// (both rebuild the bodies from the NIF). Keyed by *local* form id like its
/// [`scripted_lock_override`] sibling.
pub(crate) fn scripted_motion_type(
    world: &World,
    placement_fid: Option<byroredux_core::form_id::FormId>,
) -> Option<byroredux_core::ecs::components::MotionType> {
    let local = world
        .try_resource::<FormIdPool>()
        .and_then(|pool| pool.local_of(placement_fid?))?;
    world
        .try_resource::<byroredux_scripting::ReferenceMotionTypeState>()
        .and_then(|state| state.override_for(local))
}

/// Sanitise a placement-time light radius before it reaches the GPU
/// `position_radius.w` slot. A non-positive value would zero the
/// shader's `effectiveRange = radius * 4.0` attenuation window
/// (light contributes nothing) AND collapse the shadow-ray jitter
/// disk to the dead 1.5u floor (RT-9 / #672 — penumbra degenerates
/// to a hard point shadow if the light ever crosses the
/// `contribution >= 0.001` gate).
///
/// `EXTERIOR_CELL_UNITS` (4096) matches the cell-scale fallback
/// already used at the NIF-direct spawn site for ambient / directional
/// placeholders without an authored radius. Authored Bethesda XCLL
/// radii are 256–4096 units, so this default is a "covers the cell"
/// net, not a typical value — a malformed LIGH record that ships
/// `radius=0` becomes visible rather than silently invisible.
#[inline]
pub(crate) fn light_radius_or_default(radius: f32) -> f32 {
    if radius > 0.0 {
        radius
    } else {
        EXTERIOR_CELL_UNITS
    }
}

/// Stamp the FO4+ weapon-mod attach graph (`AttachPoints` /
/// `ChildAttachConnections`) from a cache entry onto a placement-root
/// entity. A no-op for the dominant non-modular case (both `None`). Split
/// out so the materialization is unit-testable without a Vulkan device.
/// See #985 / #1594.
pub(super) fn stamp_attach_components(
    world: &mut World,
    root: byroredux_core::ecs::storage::EntityId,
    cached: &CachedNifImport,
) {
    if let Some(ap) = &cached.attach_points {
        world.insert(root, ap.clone());
    }
    if let Some(cac) = &cached.child_attach_connections {
        world.insert(root, cac.clone());
    }
    // M41.5 Phase B — stamp furniture sit/sleep/lean markers. `None` for
    // the dominant non-furniture case; furniture still renders as its
    // static mesh, this only surfaces the entry positions to the runtime.
    if let Some(furn) = &cached.furniture {
        world.insert(root, furn.clone());
    }
}

/// Spawn entities for every mesh / light / collision in a pre-parsed NIF
/// with a parent REFR transform applied. Each NIF sub-mesh has its own
/// local transform from the scene graph which composes on top of the
/// REFR placement transform. `cached` is produced by
/// `parse_and_import_nif` and shared across all placements of the same
/// model via `Arc`.
///
/// `mesh_cache_key` is the lowercased model path used to dedup GPU
/// uploads across REFR placements (#879). When `Some`, the mesh
/// uploader first asks `MeshRegistry::acquire_cached` for an existing
/// handle (refcount-bumped) and only falls through to a fresh upload
/// on a miss. `None` keeps the legacy fresh-upload-per-call path —
/// callers that don't share placements (terrain-tile / single-NIF CLI
/// view) keep the old shape.
#[tracing::instrument(
    name = "spawn_placed_instances",
    skip_all,
    fields(ref_scale = ref_scale, mesh_count = cached.meshes.len()),
)]
#[allow(clippy::too_many_arguments)] // One placed instance: the placement transform and light data are Copy inputs beside the world, GPU context and provider borrows.
pub(super) fn spawn_placed_instances(
    world: &mut World,
    ctx: &mut VulkanContext,
    cached: &CachedNifImport,
    tex_provider: &TextureProvider,
    ref_pos: Vec3,
    ref_rot: Quat,
    ref_scale: f32,
    light_data: Option<&esm::cell::LightData>,
    // Shared light-animation behavior already decoded from the active
    // game's raw LIGH flag layout. Kept separate from `light_data.flags`,
    // whose non-animation bits retain their source-game meanings.
    light_animation_flags: u32,
    // #2250 (REN-D22-01) — canonical shadow-projection type, decoded the
    // same way as `light_animation_flags` above (`canonical_light_shadow_flags`).
    light_shadow_flags: u32,
    // #2439 (NIFAL-D2-01) — geometry half of the same translation
    // boundary (`crate::systems::translate_light`), decoded by the
    // caller (which has `game` and `ref_rot` both available) the same
    // way `light_animation_flags`/`light_shadow_flags` above already are.
    // `EmitterKind::Point` / `[0.0; 3]` / `0.0` when `light_data` is `None`.
    light_kind: byroredux_core::ecs::EmitterKind,
    light_direction: [f32; 3],
    light_outer_angle: f32,
    // REN-D10-2026-09-20-01 (#4514) — LIGH falloff exponent, resolved by the
    // caller through `canonical_light_falloff_exponent` (which needs `game`)
    // the same way the flags lanes above are. Inert `1.0` when `light_data`
    // is `None` — the `Emitter` default this lane replaces at the spawn site.
    // Consumed by both the ESM-light fallback and `spawn_nif_lights` (#4938).
    light_falloff_exponent: f32,
    refr_overlay: Option<&RefrTextureOverlay>,
    // #8106 — base-object MODS alternate-texture overrides, resolved against
    // `EsmCellIndex.texture_sets` by the caller. Each entry pairs a shape
    // name (matched against `mesh.name` at spawn time) with a TXST whose
    // texture slots replace that shape's authored textures. `None` on the
    // precombined path and on any REFR whose base carries no MODS.
    mods_overrides: Option<&[(byroredux_core::string::FixedString, esm::cell::TextureSet)]>,
    clip_handle: Option<u32>,
    // #renderlayer — base content-class derived from the REFR's base
    // record type via `RecordType::render_layer()`. Per-mesh
    // `is_decal` / `alpha_test_func` escalate this to
    // `RenderLayer::Decal` at the spawn site below; the caller passes
    // the unescalated base layer.
    base_layer: byroredux_core::ecs::components::RenderLayer,
    mesh_cache_key: Option<&str>,
    // #1212 / D1-NEW-01 — placement form-id (placement-level identity,
    // distinct from `base_form_id` of the referenced base record). When
    // `Some`, the spawn site interns via `FormIdPool` and attaches a
    // `FormIdComponent` to the placement root so `World::find_by_form_id`
    // / debug-server `prid <fid>` / Papyrus `ObjectReference` lookups
    // resolve to the entity. Pre-#1212 every cell-loaded REFR was
    // invisible to those code paths.
    //
    // `None` is the precombined-spawn path (`precombined.rs`) — bake
    // artifacts have no placement-level identity. Loose-NIF (single-NIF
    // CLI view) also passes `None`.
    placement_form_id_pair: Option<FormIdPair>,
    // M40 Phase 2 Stage 1 — XTEL teleport payload from `PlacedRef.teleport`.
    // When `Some`, the placement root carries a `DoorTeleport` component
    // that the `door.teleport` console command (and the future F-key
    // activate system) reads to drive cell-swap orchestration. `None` on
    // every non-door REFR + on the precombined / loose-NIF spawn paths.
    teleport: Option<esm::cell::TeleportDest>,
    // #3098 — XLOC lock payload from `PlacedRef.lock`. `None` on the
    // vast majority of REFRs (unlocked); `Some` on locked doors and
    // containers. Threaded through the same way as `teleport` above.
    lock: Option<esm::cell::LockData>,
    // #973 / FO4-D4-NEW-08-followup — same provider `build_refr_texture_overlay`
    // already consumed to build `refr_overlay`. Re-borrowed here (not moved)
    // so `resolve_mesh_paths`'s per-shape MSWP consumer can walk a swapped
    // shape's BGSM/BGEM chain. `None` on the precombined path (no REFR
    // overlay, so the per-shape swap is always a no-op there too).
    mat_provider: Option<&mut MaterialProvider>,
    // #7948 — the placement is in an interior cell (`PlacementCtx::interior`).
    // `false` on the precombined path: FO4 bakes carry no window cards.
    interior: bool,
    // #3278 / #4813 — the caller's per-REFR `reference_is_disabled` answer
    // (scripted `Disable()` or the authored "Initially Disabled" flag).
    // Passed in rather than re-derived here: only the primary synth child
    // carries `placement_form_id_pair`, so a lookup keyed on it let every
    // other SCOL/PKIN child of a disabled REFR spawn its content. `false`
    // on the precombined path (bake artifacts have no placement identity).
    placement_disabled: bool,
) -> (byroredux_core::ecs::EntityId, usize, PlacementSpawnTimings) {
    let total_started = Instant::now();
    let imported = &cached.meshes;
    let collisions = &cached.collisions;
    let nif_lights = &cached.lights;
    let mut count = 0;

    // #544 — per-REFR placement root entity. Mesh entities spawned
    // below become its children with NIF-local transforms; the
    // transform-propagation system composes the REFR transform onto
    // them each frame. Pre-#544 every mesh was anchored independently
    // at the world-space-composed transform, which prevented the
    // embedded animation clip's subtree walk from finding the spawned
    // entities (no `Parent` / `Children` edges, no `Name` to bind
    // node-keyed channels against). The placement root carries the
    // composed REFR transform AND the world-space `GlobalTransform`
    // up front so any read that hits the entity before the next
    // propagation tick still sees the right placement (e.g. BLAS
    // build during `build_blas_batched` later in the function).

    let (placement_root, placement_fid) = spawn_placement_root(
        world,
        cached,
        byroredux_core::ecs::components::Transform::new(ref_pos, ref_rot, ref_scale),
        placement_form_id_pair,
        teleport,
        lock,
    );

    // #3278 (SCR-D5-2026-08-24-01) — the runtime consumer for a Papyrus
    // `Disable()`. Before this, `ReferenceEnableState` recorded intent that
    // nothing ever read: a disabled reference stayed fully visible,
    // collidable and interactive.
    //
    // Gating here — after the placement root, before any mesh, collider or
    // light — is what makes one check cover all three at once. An unspawned
    // mesh cannot render, an unspawned collider cannot block, an unspawned
    // light cannot contribute. Hooking a render-side visibility flag instead
    // would have covered only the first: `AnimatedVisibility` is honoured in
    // `render/static_meshes.rs` but *not* in `render/skinned.rs`, and nothing
    // on the physics side reads it at all.
    //
    // The placement root itself still spawns, and deliberately so: it carries
    // the REFR's `FormIdComponent`, teleport and lock payloads, so a disabled
    // door is still addressable by `prid <fid>` / `World::find_by_form_id`
    // and still rides the normal `CellRootIndex` teardown. What it has is no
    // renderable or collidable content.
    //
    // A live `Enable()` of such a root fills it in place (#5065,
    // `cell_loader::enabled`). KNOWN LIMITATION: the disable edge is still
    // consulted only here, so a `Disable()` on an already-resident reference
    // takes effect on that cell's next load. Applying it live means
    // despawning mid-frame, which has to go through `unload_cell`'s
    // GPU-handle release path or it leaks mesh/texture refcounts.
    if placement_disabled {
        log::debug!(
            "REFR {:?} is disabled (ReferenceEnableState / Initially Disabled) — \
             placement root spawned without renderable or collidable content (#3278)",
            placement_form_id_pair,
        );
        // #4820 — mark the root so interaction never offers it until its
        // content exists; the enable edge (#5065) removes the mark.
        world.insert(placement_root, crate::components::PlacementContentWithheld);
        return (placement_root, 0, PlacementSpawnTimings::default());
    }

    // Pre-compute how many NIF lights will actually spawn. The
    // ESM-fallback gate at the bottom of this function uses this
    // count instead of `nif_lights.is_empty()` so a NIF that
    // authored only zero-colour placeholders (FNV light-bulb
    // meshes are the audit's example) still receives the ESM
    // LIGH-authored LightSource. Pre-#632 the gate checked the
    // raw array length, so placeholders prevented the fallback
    // and the cell rendered dark even when both NIF intent and
    // ESM authority agreed it should be lit.
    let spawned_nif_lights = count_spawnable_nif_lights(nif_lights);

    spawn_nif_lights(
        world,
        nif_lights,
        ref_pos,
        ref_rot,
        ref_scale,
        light_data,
        light_falloff_exponent,
    );

    spawn_particle_emitters(
        world,
        ctx,
        tex_provider,
        cached,
        ref_pos,
        ref_rot,
        ref_scale,
    );

    // (A collider that is its animated node's own body is spawned beneath that node
    // below, once the node entities exist.)
    let node_owned: &[Option<usize>] = cached.graph_nodes.as_deref().map_or(&[], |graph| graph.collision_nodes.as_slice());
    spawn_collision_shapes(
        world,
        collisions,
        node_owned,
        byroredux_core::ecs::components::Transform::new(ref_pos, ref_rot, ref_scale),
        placement_fid,
        base_layer,
    );

    let collision_fallback = missing_collision_fallback(
        collisions.is_empty(),
        cached.collision_authoring,
        base_layer,
    );
    let mut synthesized_collision_proxy = collision_fallback
        == MissingCollisionFallback::PackedAabbProxy
        && spawn_packed_collision_proxy(
            world,
            cached,
            placement_root,
            byroredux_core::ecs::components::Transform::new(ref_pos, ref_rot, ref_scale),
            placement_fid,
            base_layer,
        );

    let resolved_paths = resolve_mesh_paths_with_pre_merge(
        world,
        imported,
        &cached.pre_merge_materials,
        refr_overlay,
        mods_overrides,
        mat_provider,
        Some(tex_provider),
    );
    let mut blas_specs: Vec<(u32, u32, u32)> = Vec::new();
    let pc = PlacementCtx {
        tex_provider,
        geometry_dedup: &cached.geometry_dedup,
        ref_pos,
        ref_rot,
        ref_scale,
        base_layer,
        mesh_cache_key,
        light_data,
        light_animation_flags,
        light_shadow_flags,
        light_kind,
        light_direction,
        light_outer_angle,
        light_falloff_exponent,
        placement_root,
        collision_fallback,
        collision_authoring: cached.collision_authoring,
        spawned_nif_lights,
        interior,
    };
    let prepared_meshes = prepare_mesh_uploads(ctx, &pc, cached, &resolved_paths);
    // M47.2 — an animated prop (behavior graph) keeps the NiNodes its clips move.
    let graph_nodes = cached.graph_nodes.as_deref().map(|graph| {
        (
            graph,
            super::graph_nodes::spawn_nodes(world, graph, placement_root, ref_pos, ref_rot, ref_scale),
        )
    });
    // #7741 — a driven skinned model's meshes bind against those node entities.
    let bone_map = super::skinned_placement::bone_map(graph_nodes.as_ref(), cached.cell_skin.as_ref(), placement_root);
    super::skinned_placement::note_placement(world, placement_root, mesh_cache_key, cached.cell_skin.as_ref());
    // The colliders that are their animated nodes' own bodies ride the nodes.
    if let Some((graph, spawned)) = &graph_nodes {
        spawn_node_collisions(world, graph, spawned, collisions, byroredux_core::ecs::components::Transform::new(ref_pos, ref_rot, ref_scale), placement_fid, base_layer);
    }
    for (sub_mesh_index, (mesh, prepared)) in imported.iter().zip(prepared_meshes).enumerate() {
        let node_parent = graph_nodes
            .as_ref()
            .and_then(|(graph, spawned)| spawned.mesh_parent(graph, sub_mesh_index));
        if spawn_mesh_instance(
            world,
            ctx,
            &pc,
            cached,
            mesh,
            sub_mesh_index,
            &resolved_paths[sub_mesh_index],
            count,
            prepared,
            &mut blas_specs,
            &mut synthesized_collision_proxy,
            node_parent,
            bone_map.as_ref(),
        ) {
            count += 1;
        }
    }

    // Batched BLAS build: one GPU submission for all of THIS placement's
    // meshes. #4198 — the log used to say "Cell BLAS batch", but this runs
    // once per placed reference, so a cell load printed hundreds of lines an
    // operator read as per-cell totals. It is now labelled with its real
    // scope, at `debug`, and the per-cell total is summed by the caller into
    // the cell summary (`references/complete.rs`).
    let blas_started = Instant::now();
    let blas_requested = blas_specs.len() as u32;
    let mut blas_built = 0u32;
    if !blas_specs.is_empty() {
        blas_built = ctx.build_blas_batched(&blas_specs) as u32;
        log::debug!(
            "REFR BLAS batch (placement {placement_root}): {blas_built}/{blas_requested} meshes"
        );
    }
    let blas_elapsed = blas_started.elapsed();

    // #544 — bind the embedded animation clip to this REFR. Mirrors
    // the loose-NIF path in `scene.rs::load_nif_bytes`. The clip
    // registration itself happens once per unique parsed NIF in
    // `load_references` (cached on `NifImportRegistry`); here we
    // just spawn one `AnimationPlayer` per placement so the
    // animation system's subtree walk finds this REFR's mesh
    // children. Without this insert, water UV scrolls / lava
    // emissive pulses / torch visibility flickers / fade-in alphas
    // all stay frozen on cell-rendered REFRs, while loose-NIF
    // imports of the same models animate correctly.
    //
    // M47.3 — the model's named animation sequences, for an object script's
    // `PlayGroup`. #3602 — the object's idle plays from spawn (Oblivion's gates
    // and machinery, FNV's flags spawned frozen without it), on a player of its
    // own (#6253). #6471 — only the idle (`Idle`, else `SpecialIdle`): the
    // first listed sequence is usually a clamped activation clip, and playing
    // it loaded every animated door open and every activator activated. With
    // no idle nothing plays and the object holds its first sequence's first frame
    // (#6543: the legacy load's rule, traced in `NamedSequences::spawn_handle`). The standalone controllers and the sequence each keep
    // their own cycle type, frequency and phase. Merged into one clip, the
    // standalone envelope won (a looping flag played once) and the
    // sequence's non-transform channels were dropped (a gate's idle showed
    // the emitters it hides).
    //
    // #6254 — `PlayGroup` swaps the sequence player onto ANY of the model's
    // sequences, and a sequence can animate a target or channel kind the first
    // one doesn't (an Oblivion gate's flash-plane alpha and blade visibility, a
    // terminal pod's monitor UV scroll), so every sequence's sinks are attached
    // here, not only the one that plays from spawn. Sinks are insert-if-missing.
    let mut spawn_sequence = None;
    // #6610 — with no idle to play, a stopped player is parked on a sequence so `PlayGroup` has one to retarget.
    let mut parked_sequence = None;
    if let Some(key) = mesh_cache_key
        && let Some(sequences) = super::object_sequences::named_sequences_for(world, key, &cached.object_sequences) {
            let handles: Vec<u32> = sequences.0.iter().map(|(_, handle)| *handle).collect();
            // #6543 — the legacy load starts an `Idle` only when it loops.
            spawn_sequence = {
                let registry = world.resource::<byroredux_core::animation::AnimationClipRegistry>();
                sequences.spawn_handle(|handle| {
                    registry.get(handle).is_some_and(|clip| clip.cycle_type == byroredux_core::animation::CycleType::Loop)
                })
            };
            parked_sequence = sequences.parked_handle().filter(|_| spawn_sequence.is_none());
            world.insert(placement_root, sequences);
            // The playing sequence's sinks are attached by the loop below.
            for handle in handles.into_iter().filter(|&handle| Some(handle) != spawn_sequence) {
                crate::anim_convert::attach_clip_sinks(world, handle, ctx, tex_provider, placement_root);
            }
        }
    for handle in clip_handle.into_iter().chain(spawn_sequence) {
        // #2221 — attach the `Animated*` sinks this clip's non-transform
        // channels write into, BEFORE the player starts ticking.
        // `animation_system` can only write into components that already
        // exist (it holds `&World`), so without this the UV scrolls /
        // emissive pulses / visibility flickers described above resolve
        // their target entity and then discard every sampled value.
        // Channels are cloned out so the registry guard drops before
        // `attach_animation_sinks` takes `&mut World`.
        crate::anim_convert::attach_clip_sinks(world, handle, ctx, tex_provider, placement_root);
        spawn_placement_player(world, placement_root, handle);
    }
    if let Some(handle) = parked_sequence {
        // Its sinks were attached with the other non-playing sequences above. Stopped but still sampled:
        // the object holds the sequence's first frame until a script plays a group (#6543).
        let player = spawn_placement_player(world, placement_root, handle);
        if let Some(mut players) = world.query_mut::<byroredux_core::animation::AnimationPlayer>()
            && let Some(player) = players.get_mut(player) {
                player.playing = false;
            }
    }

    // M47.0 Phase 3b — return the placement_root alongside the
    // entity count so the caller (cell_loader/references.rs) can
    // attach script-state components keyed on the REFR's base
    // record `script_form_id`. Pre-Phase-3b the function returned
    // only the count. Precombined streaming also consumes the bounded
    // CPU-upload / batched-BLAS timing split to identify atomic hash tails;
    // ordinary REFR callers discard it.
    let total_elapsed = total_started.elapsed();
    let packed_collision_authored =
        collisions.is_empty() && cached.collision_authoring.needs_packed_collision_fallback();
    (
        placement_root,
        count,
        PlacementSpawnTimings {
            cpu_upload: total_elapsed.saturating_sub(blas_elapsed),
            blas: blas_elapsed,
            packed_collision_fallbacks: u32::from(
                packed_collision_authored && synthesized_collision_proxy,
            ),
            unresolved_packed_collision: u32::from(
                packed_collision_authored && !synthesized_collision_proxy,
            ),
            blas_requested,
            blas_built,
        },
    )
}

/// One `AnimationPlayer` for `handle`, on an entity of its own, scoped to
/// `placement_root`'s subtree and started at the clip's authored phase
/// offset (#3345). A placement runs one per clip source (#6253).
pub(super) fn spawn_placement_player(
    world: &mut World,
    placement_root: byroredux_core::ecs::EntityId,
    handle: u32,
) -> byroredux_core::ecs::EntityId {
    let player_entity = world.spawn();
    let phase = crate::anim_convert::clip_start_phase(world, handle);
    let mut player = byroredux_core::animation::AnimationPlayer::new(handle).with_phase(phase);
    player.root_entity = Some(placement_root);
    world.insert(player_entity, player);
    player_entity
}

/// Spawn the per-REFR placement root entity and stamp every
/// placement-level component (transforms, bounds, billboard, attach
/// graph, form id, teleport, BSX / scene flags). Returns the root
/// plus the interned placement `FormId` (when the REFR carried one) so
/// the standalone collision entities can share it. Split out of
/// `spawn_placed_instances` (#2057).
fn spawn_placement_root(
    world: &mut World,
    cached: &CachedNifImport,
    placement: Transform,
    placement_form_id_pair: Option<FormIdPair>,
    teleport: Option<esm::cell::TeleportDest>,
    // #3098 — XLOC lock payload from `PlacedRef.lock`. `Some` on any
    // locked door or container; `None` (the common case) leaves the
    // placement root without a `Locked` component.
    lock: Option<esm::cell::LockData>,
) -> (
    byroredux_core::ecs::EntityId,
    Option<byroredux_core::form_id::FormId>,
) {
    let Transform { translation: ref_pos, rotation: ref_rot, scale: ref_scale } = placement;
    // #1212 / D1-NEW-01 — the placement's form id (stamped as
    // `FormIdComponent` below). The FormIdPool intern is a single write-lock
    // per REFR; for cell loads measuring at 800–1000 REFRs (Megaton /
    // Diamond City), the cost is dominated by the StringPool intern (#882)
    // one level above this.
    let placement_fid = placement_form_id_pair.map(|pair| world.resource_mut::<FormIdPool>().intern(pair));
    // #5065 — a placement spawned disabled whose reference has since been
    // enabled is filled in its own root: the identity, scripts and script
    // variables it already has stay where they are.
    let placement_root = match placement_fid.and_then(|fid| super::enabled::take_realizing_root(world, fid)) {
        Some(root) => {
            world.remove::<crate::components::PlacementContentWithheld>(root);
            root
        }
        None => world.spawn(),
    };
    world.insert(placement_root, Transform::new(ref_pos, ref_rot, ref_scale));
    world.insert(
        placement_root,
        GlobalTransform::new(ref_pos, ref_rot, ref_scale),
    );
    // Bounds-propagation system (Pass 2) folds child WorldBounds into
    // their parent — but only writes to entities that already have a
    // `WorldBound` row. Without this seed insert, every REFR placement
    // root would be invisible to ray-cast picking, culling, and any
    // future RT-budget-by-bounding-sphere consumer. See bounds.rs:161.
    world.insert(placement_root, WorldBound::ZERO);
    // #994 — seam for a future NiBillboardNode-rooted NIF producer that
    // flags a billboard mode on the cache entry instead of on the mesh.
    // No producer sets `placement_root_billboard` today — #3076 moved
    // the SpeedTree billboard onto the renderable mesh itself
    // (`scene/mesh_entity.rs` attaches `Billboard` alongside the mesh), so
    // this branch is currently unreachable.
    if let Some(mode) = cached.placement_root_billboard {
        world.insert(placement_root, Billboard::new(mode));
    }
    // #985 / #1594 — stamp the FO4+ weapon-mod attach graph onto the
    // placement root so it reaches the ECS (it dead-ended at the import
    // boundary before this). Visible attachment of mod parts at the named
    // connect points is the #973 OMOD consumer's job; this lands the data.
    stamp_attach_components(world, placement_root, cached);
    // #1212 / D1-NEW-01 — attach FormIdComponent so console / Papyrus /
    // debug-server can locate this REFR by its placement form-id.
    //
    // #1698 — the id is also returned (not just inserted) so the standalone
    // bhk collision entities spawned below can carry the same form id. Those
    // entities are NOT children of `placement_root`'s render mesh (they're
    // spawned bare from `cached.collisions`, see the loop's own comment),
    // so without this they're otherwise unresolvable to their source REFR
    // — the runtime `dump_awake_fallers` diagnostic could only ever print
    // `form=? layer=?` for any awake dynamic clutter body.
    if let Some(fid) = placement_fid {
        world.insert(placement_root, FormIdComponent(fid));
    }
    // M40 Phase 2 Stage 1 — XTEL portal plumbing. When the REFR carries
    // a teleport destination, stamp a `DoorTeleport` component on the
    // placement root so the console command + future F-key activate
    // system can resolve "this door leads to <cell>, materialise at
    // <position> with <rotation>". Pre-Phase-2 every XTEL parsed at
    // the ESM layer landed on the floor — `TeleportDest` rode along on
    // `PlacedRef` since #412 but no consumer existed.
    if let Some(t) = teleport {
        world.insert(
            placement_root,
            DoorTeleport {
                destination_form_id: t.destination,
                position_zup: t.position,
                rotation_zup: t.rotation,
            },
        );
    }
    // #3098 — XLOC lock plumbing. Stamped on the placement root for any
    // locked door OR container (this fn is generic across REFR base
    // types, so this is the shared spawn site for both) so the
    // interaction system's activation gate has something to consult.
    // See `Locked`'s doc for what's deferred.
    //
    // #4136 — a scripted lock change wins over the authored XLOC. Before
    // this, the stamp was unconditional, so a player who picked a lock and
    // then triggered any cell reload — a `load <slot>`, or simply leaving
    // and re-entering in the same session — found the door re-locked, with
    // nothing anywhere recording what happened.
    //
    // The override has to come from a FormID-keyed resource rather than
    // from the entity: cell unload despawns the placement root outright,
    // so there is no prior component for a "already locked?" check to
    // consult, and registering `Locked` for save would have fixed only the
    // save/load half. Exactly the shape `placement_is_disabled` uses for
    // `Enable`/`Disable` above (#3278/#3789).
    match scripted_lock_override(world, placement_form_id_pair) {
        Some(byroredux_scripting::LockOverride::Unlocked) => {}
        Some(
            byroredux_scripting::LockOverride::Locked {
                lock_level,
                key_form_id,
            }
            // #8144 — a broken lock or locked-out terminal is still locked: the
            // ledger's state is consulted by the pick/hack path and `GetLocked`,
            // while the component keeps the activation gate closed.
            | byroredux_scripting::LockOverride::Broken {
                lock_level,
                key_form_id,
                ..
            }
            | byroredux_scripting::LockOverride::LockedOut {
                lock_level,
                key_form_id,
                ..
            },
        ) => {
            world.insert(
                placement_root,
                Locked {
                    lock_level,
                    key_form_id,
                },
            );
        }
        None => {
            if let Some(l) = lock {
                world.insert(
                    placement_root,
                    Locked {
                        lock_level: l.lock_level,
                        key_form_id: l.key_form_id,
                    },
                );
            }
        }
    }
    // #1214 / D1-NEW-03 — attach BSXFlags on the placement root when
    // the NIF authored them. Editor-marker bit (0x20) is filtered at
    // parse time (`cell_loader/references/import.rs`), so any cached entry reaching
    // here either has the bit clear OR comes from a `.spt` /
    // generated path with `bsx_flags = 0`.
    if cached.bsx_flags != 0 {
        world.insert(placement_root, BSXFlags(cached.bsx_flags));
    }
    // A launcher's muzzle (a trap's dart port): where `Weapon.Fire` starts a projectile.
    if let Some(offset) = cached.projectile_offset {
        world.insert(placement_root, crate::components::ProjectileMuzzle(Vec3::from_array(offset)));
    }
    // M47.2 — an animated prop's Havok behavior graph, resolved and attached by
    // `asset_provider::populate_object_graphs` once an archive provider is at hand.
    if let Some(project) = &cached.behavior_graph_file {
        world.insert(placement_root, byroredux_scripting::BehaviorGraphRef(std::sync::Arc::clone(project)));
        // The NIF's own `NiControllerSequence`s, which the graph's Gamebryo sequence
        // generators play by name: registered once per project and sequence.
        if !cached.graph_sequences.is_empty() {
            let mut registered = Vec::with_capacity(cached.graph_sequences.len());
            for sequence in &cached.graph_sequences {
                let key = format!("{}#seq#{}", project.to_ascii_lowercase(), sequence.name.to_ascii_lowercase());
                let existing = world.resource::<byroredux_core::animation::AnimationClipRegistry>().get_by_path(&key);
                let handle = match existing {
                    Some(handle) => handle,
                    None => {
                        let converted = {
                            let mut pool = world.resource_mut::<byroredux_core::string::StringPool>();
                            crate::anim_convert::convert_nif_clip(sequence, &mut pool)
                        };
                        world
                            .resource_mut::<byroredux_core::animation::AnimationClipRegistry>()
                            .get_or_insert_by_path(key, || converted)
                    }
                };
                let duration = world
                    .resource::<byroredux_core::animation::AnimationClipRegistry>()
                    .get(handle)
                    .map_or(0.0, |clip| clip.duration);
                log::debug!(
                    "graph '{project}' sequence '{}': {duration:.2} s, {} transform channels, {} float channels",
                    sequence.name,
                    sequence.channels.len(),
                    sequence.float_channels.len()
                );
                registered.push((
                    sequence.name.to_ascii_lowercase(),
                    byroredux_scripting::GraphClip { handle, duration },
                ));
            }
            world.insert(placement_root, byroredux_scripting::GraphSequences(std::sync::Arc::new(registered)));
        }
    }
    // #1235 / LC-D1-NEW-01 — attach SceneFlags on the placement root for
    // parity with the loose-NIF loader (`scene/nif_loader.rs:450-452`).
    // APP_CULLED (bit 0) is filtered import-side in `walk/mod.rs`, so
    // any cached entry reaching here has the bit clear; the remaining
    // bits (SELECTIVE_UPDATE / DISABLE_SORTING / DISPLAY_OBJECT /
    // IS_NODE) ride through for downstream consumers (future
    // visibility-toggle systems, alpha-sort draw order, animation-cost
    // gating).
    if cached.root_flags != 0 {
        world.insert(placement_root, SceneFlags::from_nif(cached.root_flags));
    }
    (placement_root, placement_fid)
}

/// Names of well-known 3ds Max / exporter default-light artifacts that a
/// NIF export can carry through verbatim, one per contributing mesh.
///
/// #3557 (RT-11) — `__max_default_light` is the one confirmed instance:
/// measured on Oblivion's `ICMarketDistrictTheGildedCarafe`, two REFRs
/// each placing a mesh with an identical `NiDirectionalLight` node named
/// `__max_default_light` produced two byte-identical synthetic emitters,
/// doubling their contribution to the cell's lighting. `spawn_nif_lights`
/// below de-duplicates by name, but only for names on this allowlist —
/// an ordinary content light sharing a name with another (however
/// unlikely) is never affected.
///
/// #5123 (RT-2) — the match is case-INSENSITIVE: the vanilla exporter
/// spells the block `__MAX_Default_Light` (Oblivion
/// `meshes\characters\imperial\earshuman.nif` carries two of them, the
/// classic ± key/fill pair). The audit dump had shown the name
/// lowercased because every `Name` component interns through the
/// case-folding `StringPool`, which masked the real spelling and left
/// this allowlist matching nothing on the NPC / actor-part path. The
/// pool itself is case-insensitive, so the ECS side of the comparison
/// always was; the allowlist now agrees.
///
/// No other exporter-artifact light names are confirmed in this
/// codebase's corpus today (SIBLING check, #3557) — extend this
/// allowlist when one turns up rather than widening the match to a
/// heuristic.
pub(crate) fn is_known_exporter_artifact_light_name(name: &str) -> bool {
    name.eq_ignore_ascii_case("__max_default_light")
}

/// Spawn a `LightSource` entity per authored NIF light with a
/// non-trivial diffuse contribution. Split out of
/// `spawn_placed_instances` (#2057). Widened to `pub(crate)` by #2530 /
/// NIFAL-D3-NEW-01 so `scene::nif_loader::load_nif_bytes_with_skeleton`
/// (the loose-NIF / NPC-part load path, which has no REFR and therefore
/// no `esm::cell::LightData` — pass `None`) can spawn lights through the
/// exact same construction + sanitization the cell loader uses, instead
/// of re-deriving it a third time.
///
/// `falloff_exponent` is the same canonicalized LIGH lane
/// `spawn_placed_instances` receives (#4938): on the cell path the lamp
/// NIF's lights take their radius from the REFR's `LightData`, so they must
/// take its falloff too — otherwise one LIGH base renders k=2.0 through the
/// ESM fallback and k=1.0 here, depending only on whether its NIF carries a
/// spawnable `NiLight`. Pass `1.0` (the `Emitter` default) when
/// `light_data` is `None` — the loose-NIF path is genuinely non-ESM.
pub(crate) fn spawn_nif_lights(
    world: &mut World,
    nif_lights: &[byroredux_nif::import::ImportedLight],
    ref_pos: Vec3,
    ref_rot: Quat,
    ref_scale: f32,
    light_data: Option<&esm::cell::LightData>,
    falloff_exponent: f32,
) {
    use byroredux_core::ecs::Name;
    // Spawn per-mesh NiLight blocks as LightSource entities. Parented
    // through the reference transform so torches/candles inside cell
    // refs contribute to the live GpuLight buffer. See issue #156.
    // When the ESM LIGH record provides an authored radius, prefer it
    // over the NIF-computed attenuation_radius (which often returns 2048
    // for NiPointLights with constant-only attenuation coefficients).
    let esm_radius = light_data.as_ref().map(|ld| ld.radius);
    for light in nif_lights {
        // Skip lights that would not spawn a scene light: zero-colour
        // placeholders (authored-off intent markers — the ESM LIGH base
        // record carries the real colour) AND known exporter-artifact
        // lights (#5189/REN-D10-2026-10-03-01 — the `__MAX_Default_Light`
        // ± key/fill pair is a 3ds Max exporter leftover scoped to its own
        // subtree by the legacy engine, has no LIGH authority, and every
        // vanilla instance is the artifact; pre-#5189 a de-dup still left
        // one full-white, shadow-traced directional lighting the whole
        // scene). #5264 — both halves live in the one predicate, so this
        // loop and `count_spawnable_nif_lights` (the ESM-fallback gate)
        // can never disagree about what "spawned" means.
        if !is_spawnable_nif_light(light) {
            continue;
        }
        let nif_pos = Vec3::new(
            light.translation[0],
            light.translation[1],
            light.translation[2],
        );
        let final_pos = GlobalTransform::compose_translation(ref_pos, ref_rot, ref_scale, nif_pos);
        // Pick the authored radius source, then sanitise. Pre-#672
        // an `esm_radius == Some(0.0)` slipped through as a real
        // `0 * ref_scale = 0` and the light became invisible at
        // the shader (zero attenuation, dead-floor jitter disk).
        // Falling through to `light_radius_or_default` keeps the
        // 4096u cell-scale fallback that previously only fired on
        // the NIF-side `else` branch.
        let raw_radius = match esm_radius {
            Some(r) if r > 0.0 => r * ref_scale,
            _ if light.radius > 0.0 => light.radius * ref_scale,
            _ => 0.0,
        };
        let radius = light_radius_or_default(raw_radius);
        let world_direction = (ref_rot
            * Vec3::new(light.direction[0], light.direction[1], light.direction[2]))
        .to_array();
        let entity = world.spawn();
        world.insert(entity, Transform::from_translation(final_pos));
        world.insert(entity, GlobalTransform::new(final_pos, Quat::IDENTITY, 1.0));
        world.insert(
            entity,
            LightSource::from_legacy_world_units(
                radius,
                light.color,
                // #4972 — a direct NiLight has no ESM LIGH DATA flags, so both
                // raw flag words stay zero. They are diagnostic-only (the
                // `light` console command prints them); visibility comes from
                // `VisibilityMask::for_legacy_local_light()` regardless.
                0,
                falloff_exponent,
                light.kind,
                world_direction,
                light.outer_angle,
                0,
            ),
        );
        // #983 — attach the NIF light's own block name so the
        // animation system can resolve `NiLight*Controller` channels
        // keyed by this name. Anonymous lights (`name.is_none()`)
        // can't be animated by anything but transform-derived
        // ancestor controllers, which fall through this path.
        //
        // Inline `world.resource_mut::<StringPool>()` intern site —
        // lights per cell typically number 1-50 (Skyrim Riften ~25,
        // FNV Goodsprings ~30), so the short write-lock cost is
        // bounded. Pre-fix the mesh path pre-interned via a
        // separate pre-pass (#882); a parallel pre-pass for light
        // names is a deferred optimisation if a light-heavy cell
        // surfaces a measurable cost.
        if let Some(ref nif_name) = light.name {
            let interned = {
                let mut pool = world.resource_mut::<byroredux_core::string::StringPool>();
                pool.intern(nif_name)
            };
            world.insert(entity, Name(interned));
        }
    }
}

/// Spawn one particle-emitter entity per detected NiParticleSystem,
/// overlaying authored emitter params onto the name-derived preset.
/// Split out of `spawn_placed_instances` (#2057).
fn spawn_particle_emitters(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    cached: &CachedNifImport,
    ref_pos: Vec3,
    ref_rot: Quat,
    ref_scale: f32,
) {
    for em in &cached.particle_emitters {
        let nif_pos = Vec3::new(
            em.local_position[0],
            em.local_position[1],
            em.local_position[2],
        );
        let world_pos = GlobalTransform::compose_translation(ref_pos, ref_rot, ref_scale, nif_pos);
        // #4398 — the rotation half of #1333: compose the flat import's
        // NIF-side rotation under the REFR rotation, the same parent×local
        // order the mesh path uses. Pre-fix the billboard entity was
        // spawned with `Quat::IDENTITY`, so `particle_system` (which reads
        // `GlobalTransform`) built every spawn cone around world +Y/+X and
        // the authored azimuth wedge aimed at a fixed world direction on
        // any rotated placement.
        let nif_rot = Quat::from_xyzw(
            em.local_rotation[0],
            em.local_rotation[1],
            em.local_rotation[2],
            em.local_rotation[3],
        );
        let em_rot = ref_rot * nif_rot;
        let host = em.host_name.as_deref().unwrap_or("").to_ascii_lowercase();
        let mut preset = crate::fog::particle_preset(&host, em.texture_path.as_deref());
        // #3590 — resolve the greyscale→palette LUT the `effect_shader_flags`
        // palette bits (passed to `apply_emitter_overlays` below) index. Done
        // here, not inside the boundary, because `resolve_texture` needs
        // `&mut VulkanContext`, which the boundary fn doesn't take. Gated on
        // `Some` so an emitter with no authored LUT keeps bindless slot 0
        // (the shader's "no LUT" sentinel) rather than `resolve_texture`'s
        // neutral-fallback handle for an absent path.
        let greyscale_lut = em
            .greyscale_lut_map
            .as_deref()
            .map(|path| resolve_texture(ctx, tex_provider, Some(path)));
        // NIFAL particles slice (#1513) — overlay every authored emitter
        // override (colour curve #707, NiPSysEmitter base params, birth
        // rate, force fields #984, texture/blend #2300, BGEM effect payload
        // #2610/#3589, greyscale LUT #3590/#4044) onto the heuristic preset
        // through the single shared boundary. Parallel to the loose-NIF site
        // in scene/nif_loader.rs — both call the same helper so the two load
        // paths can't diverge.
        // #6717 — stays a call into `systems`: the overlay boundary shares `apply_emitter_params`,
        // the force-field conversion and its in-file scan/tests with `systems::particle`, and the
        // loose-NIF loader calls it from the same place. Moving the cluster is its own change.
        crate::systems::apply_emitter_overlays(
            &mut preset,
            &em.color_curve,
            &em.emitter_params,
            em.emitter_rate,
            &em.force_fields,
            &em.texture_path,
            em.src_blend,
            em.dst_blend,
            em.max_particles,
            em.effect_shader.as_ref(),
            greyscale_lut,
        );

        // Alpha-over fog/smoke and additive flame/ember are both participating
        // media, not transparent geometry. Replace the billboard system at the
        // translation boundary so it cannot fight froxel history or FSR later.
        // The local ellipsoid retains the authored emitter's swept extent;
        // smoke seeds optical density from authored alpha, fire from its
        // blackbody temperature. Lighting visibility remains the shared
        // BLAS-backed TLAS query in the volumetric inject pass.
        if let Some(fog_volume) = crate::fog::medium_from_particle(&host, &preset) {
            // #6109 — the volume carries no `ParticleEmitter`, so nothing would
            // release the LUT ref taken above.
            crate::asset_provider::release_unattached_texture(ctx, greyscale_lut);
            log::debug!(
                target: "byroredux::fog",
                "replaced particle emitter with local {} volume: \
                 type={:?} host={:?} texture={:?}",
                if fog_volume.is_emissive() { "emissive" } else { "fog" },
                em.original_type,
                em.host_name,
                preset.texture_path,
            );
            let entity = world.spawn();
            // #4398 — `em_rot` (REFR × NIF-local), not bare `ref_rot`: the
            // volume's swept extent follows the composed emitter frame too.
            world.insert(
                entity,
                Transform::new(world_pos, em_rot, ref_scale.abs().max(1.0e-4)),
            );
            world.insert(
                entity,
                GlobalTransform::new(world_pos, em_rot, ref_scale.abs().max(1.0e-4)),
            );
            let now_seconds = { world.resource::<byroredux_core::ecs::TotalTime>().0 };
            let combustion_state =
                crate::fog::combustion_state_from_particle(fog_volume, &preset, now_seconds);
            world.insert(entity, fog_volume);
            if let Some(state) = combustion_state {
                world.insert(entity, state);
            }
            continue;
        }
        if preset.dst_blend == 7 {
            log::debug!(
                target: "byroredux::fog",
                "alpha-over particle emitter kept on billboard path: \
                 type={:?} host={:?} texture={:?} alpha={:.3}->{:.3} \
                 rate={:.3} life={:.3} max_particles={} size={:.3}->{:.3}",
                em.original_type,
                em.host_name,
                preset.texture_path,
                preset.start_color[3],
                preset.end_color[3],
                preset.rate,
                preset.life,
                preset.max_particles,
                preset.start_size,
                preset.end_size,
            );
        }

        // A particle without a real sprite is not a valid white quad. The
        // old renderer hardcoded bindless slot zero, turning every such
        // billboard into the giant white streaks seen in Railroad HQ.
        let texture_handle = resolve_texture(ctx, tex_provider, preset.texture_path.as_deref());
        if texture_handle == ctx.texture_registry.fallback()
            || texture_handle == ctx.texture_registry.neutral_fallback()
        {
            log::debug!(
                "skipping particle emitter {:?}: no resolvable sprite texture {:?}",
                em.original_type,
                preset.texture_path,
            );
            // #6109 — no emitter entity: give the LUT ref back.
            crate::asset_provider::release_unattached_texture(ctx, greyscale_lut);
            continue;
        }
        let entity = world.spawn();
        // #4398 — both the billboard and the volume carry the composed
        // REFR × NIF rotation so spawn cones and swept ellipsoid extents
        // follow the placement's facing (the volume branch used to carry
        // only `ref_rot`, dropping the NIF-local half).
        world.insert(entity, Transform::new(world_pos, em_rot, 1.0));
        world.insert(entity, GlobalTransform::new(world_pos, em_rot, 1.0));
        world.insert(entity, TextureHandle(texture_handle));
        world.insert(entity, preset);
    }
}

/// Spawn the colliders that are their animated nodes' own bodies as children of
/// the node entities, so a keyframed body follows the node as the behavior graph
/// moves it (a swinging blade's body swings with it). Each is at the pose of its
/// node, so its local transform is the identity.
fn spawn_node_collisions(
    world: &mut World,
    graph: &super::graph_nodes::GraphNodes,
    spawned: &super::graph_nodes::SpawnedNodes,
    collisions: &[byroredux_nif::import::ImportedCollision],
    placement: Transform,
    placement_fid: Option<byroredux_core::form_id::FormId>,
    base_layer: byroredux_core::ecs::components::RenderLayer,
) {
    let Transform { translation: ref_pos, rotation: ref_rot, scale: ref_scale } = placement;
    use byroredux_core::ecs::Parent;
    for (index, coll) in collisions.iter().enumerate() {
        let Some(node) = graph.collision_nodes.get(index).copied().flatten() else { continue };
        let Some(node_entity) = spawned.node_entity(node) else { continue };
        let (pos, rot, scale) = GlobalTransform::compose_trs(
            ref_pos,
            ref_rot,
            ref_scale,
            Vec3::from_array(coll.translation),
            Quat::from_xyzw(coll.rotation[0], coll.rotation[1], coll.rotation[2], coll.rotation[3]),
            coll.scale,
        );
        log::debug!(
            "node collision: node {node} of the graph prop is a {:?} body (layer {}), riding entity {node_entity}",
            coll.body.motion_type,
            coll.body.havok_layer
        );
        // A body on a node the behavior graph moves has to move with it: Havok
        // authors these as fixed bodies and the animation drives them, so the body
        // is keyframed here (the physics sync follows a keyframed body's
        // `GlobalTransform`, which the node's animation moves). A closed portcullis
        // that opened would otherwise stay solid.
        let mut body = coll.body.clone();
        if body.motion_type == byroredux_core::ecs::components::MotionType::Static {
            body.motion_type = byroredux_core::ecs::components::MotionType::Keyframed;
        }
        if let Some(motion_type) = scripted_motion_type(world, placement_fid) {
            body.motion_type = motion_type;
        }
        let entity = world.spawn();
        world.insert(entity, Transform::new(Vec3::ZERO, Quat::IDENTITY, 1.0));
        world.insert(entity, GlobalTransform::new(pos, rot, scale));
        world.insert(entity, coll.shape.clone());
        world.insert(entity, body);
        world.insert(entity, Parent(node_entity));
        crate::helpers::add_child(world, node_entity, entity);
        if let Some(fid) = placement_fid {
            world.insert(entity, byroredux_core::ecs::components::PhysicsSourceForm(fid));
        }
        world.insert(entity, base_layer);
    }
}

/// Spawn standalone collision entities from the NIF's bhk shapes.
/// Split out of `spawn_placed_instances` (#2057). The argument list is the
/// caller's placement frame (position/rotation/scale + the two ids) in the
/// order `spawn_placed_instances` already holds them.
fn spawn_collision_shapes(
    world: &mut World,
    collisions: &[byroredux_nif::import::ImportedCollision],
    node_owned: &[Option<usize>],
    placement: Transform,
    placement_fid: Option<byroredux_core::form_id::FormId>,
    base_layer: byroredux_core::ecs::components::RenderLayer,
) {
    let Transform { translation: ref_pos, rotation: ref_rot, scale: ref_scale } = placement;
    for (index, coll) in collisions.iter().enumerate() {
        if node_owned.get(index).copied().flatten().is_some() {
            continue;
        }
        let nif_pos = Vec3::new(
            coll.translation[0],
            coll.translation[1],
            coll.translation[2],
        );
        let nif_quat = Quat::from_xyzw(
            coll.rotation[0],
            coll.rotation[1],
            coll.rotation[2],
            coll.rotation[3],
        );
        let (final_pos, final_rot, final_scale) = GlobalTransform::compose_trs(
            ref_pos, ref_rot, ref_scale, nif_pos, nif_quat, coll.scale,
        );

        // `coll.shape` is the canonical `CollisionShape` enum — a plain
        // data structure (#[derive(Clone)] on Vec/Box/glam types) — so
        // cloning it here cannot panic regardless of nesting depth. The
        // nested-Compound parry3d panic this used to guard against was
        // fixed structurally by #373, which made the Rapier conversion
        // (`crates/physics/src/convert.rs`) flatten any Compound-of-
        // Compound into a `Vec<(Pose, SharedShape, u32)>` before it ever
        // reaches parry3d — a step that happens downstream of this spawn
        // site, not here.
        let shape = coll.shape.clone();
        let mut body = coll.body.clone();
        // #6237 — a script's `SetMotionType` outlives the bodies it changed.
        if let Some(motion_type) = scripted_motion_type(world, placement_fid) {
            body.motion_type = motion_type;
        }

        let entity = world.spawn();
        world.insert(entity, Transform::new(final_pos, final_rot, final_scale));
        world.insert(
            entity,
            GlobalTransform::new(final_pos, final_rot, final_scale),
        );
        world.insert(entity, shape);
        world.insert(entity, body);
        // #1698 — tag this collision entity with its source REFR's form id
        // and content-class so a runtime diagnostic (`dump_awake_fallers`)
        // can resolve WHICH placement an awake/free-falling dynamic body
        // belongs to. Pre-fix these entities carried neither — structurally
        // unresolvable to anything a user could act on.
        //
        // Deliberately `PhysicsSourceForm`, NOT `FormIdComponent`: this
        // entity isn't parented to `placement_root` (its `Transform` is
        // already world-composed above, not NIF-local — adding `Parent`
        // would either double-transform it under propagation, or (without
        // the matching `Children` bookkeeping `add_child` provides) orphan
        // it from propagation entirely and freeze its `GlobalTransform`).
        // Reusing `FormIdComponent` here would also make
        // `World::find_by_form_id` ambiguous: a compound bhk shape can
        // spawn several of these per REFR, all sharing the placement's
        // form id, and that lookup returns the first match — it must stay
        // resolvable to the actual placement root, not an arbitrary
        // collision proxy.
        if let Some(fid) = placement_fid {
            world.insert(
                entity,
                byroredux_core::ecs::components::PhysicsSourceForm(fid),
            );
        }
        world.insert(entity, base_layer);
    }
}

#[cfg(test)]
mod node_collision_tests {
    use super::*;
    use byroredux_core::ecs::components::{CollisionShape, MotionType, RenderLayer, RigidBodyData};
    use byroredux_core::ecs::{Children, Parent};
    use byroredux_nif::import::ImportedCollision;

    fn shaped(world: &World) -> Vec<byroredux_core::ecs::EntityId> {
        world.query::<CollisionShape>().map(|q| q.iter().map(|(e, _)| e).collect()).unwrap_or_default()
    }

    /// A blade-shaped graph prop: root -> Blade01 (rotated, 256 up) carrying a Static
    /// body at the node's pose. The collider rides the node: it is the node entity's
    /// child, keyframed, at the node's world pose, and the detached copy is not made.
    #[test]
    fn a_nodes_own_body_rides_the_node_as_a_keyframed_child() {
        let mut world = World::new();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<Parent>();
        world.register::<Children>();
        world.register::<byroredux_core::ecs::Name>();
        world.register::<RigidBodyData>();
        world.register::<CollisionShape>();
        world.register::<RenderLayer>();
        world.insert_resource(byroredux_core::string::StringPool::new());
        let root = world.spawn();
        let node_rotation = Quat::from_rotation_z(0.9);
        let graph = super::super::graph_nodes::GraphNodes::for_test(
            vec![("Blade", None, Vec3::ZERO, Quat::IDENTITY), ("Blade01", Some(0), Vec3::new(0.0, 256.0, 0.0), node_rotation)],
            vec![Some(1)],
        );
        let ref_pos = Vec3::new(100.0, 0.0, 0.0);
        let spawned = super::super::graph_nodes::spawn_nodes(&mut world, &graph, root, ref_pos, Quat::IDENTITY, 1.0);
        let node = spawned.node_entity(1).expect("the collider's node was spawned");
        let collision = ImportedCollision {
            translation: [0.0, 256.0, 0.0],
            rotation: node_rotation.to_array(),
            scale: 1.0,
            shape: CollisionShape::Ball { radius: 5.0 },
            body: RigidBodyData { havok_layer: 14, ..RigidBodyData::static_body() },
        };
        // The flat spawn leaves it to the node...
        let before = shaped(&world).len();
        spawn_collision_shapes(&mut world, std::slice::from_ref(&collision), &graph.collision_nodes, byroredux_core::ecs::components::Transform::new(ref_pos, Quat::IDENTITY, 1.0), None, RenderLayer::Architecture);
        assert_eq!(shaped(&world).len(), before, "no detached copy");
        // ...which spawns it beneath the node.
        spawn_node_collisions(&mut world, &graph, &spawned, std::slice::from_ref(&collision), byroredux_core::ecs::components::Transform::new(ref_pos, Quat::IDENTITY, 1.0), None, RenderLayer::Architecture);
        let collider = *shaped(&world).first().expect("the node's collider");
        assert_eq!(world.get::<Parent>(collider).map(|p| p.0), Some(node));
        assert_eq!(world.get::<RigidBodyData>(collider).unwrap().motion_type, MotionType::Keyframed);
        assert_eq!(world.get::<RigidBodyData>(collider).unwrap().havok_layer, 14);
        let global = world.get::<GlobalTransform>(collider).unwrap();
        assert!((global.translation - Vec3::new(100.0, 256.0, 0.0)).length() < 1.0e-3, "{:?}", global.translation);
    }

    /// #6237 — a script's `SetMotionType` is recorded against the placement's
    /// local FormID and re-applied to every collider the placement spawns, so a
    /// load or a cell revisit (both rebuild the bodies) keeps it. A placement
    /// no script touched keeps its authored type.
    #[test]
    fn a_scripted_motion_type_is_applied_to_the_placements_rebuilt_colliders() {
        use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
        let mut world = World::new();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<RigidBodyData>();
        world.register::<CollisionShape>();
        world.register::<RenderLayer>();
        world.register::<byroredux_core::ecs::components::PhysicsSourceForm>();
        world.insert_resource(FormIdPool::new());
        let pair = |local| FormIdPair { plugin: PluginId::from_filename("Skyrim.esm"), local: LocalFormId(local) };
        let (moved, untouched) = {
            let mut pool = world.resource_mut::<FormIdPool>();
            (pool.intern(pair(0x0001_0BF2)), pool.intern(pair(0x0001_0BF3)))
        };
        let mut ledger = byroredux_scripting::ReferenceMotionTypeState::default();
        ledger.set(0x0001_0BF2, MotionType::Dynamic);
        world.insert_resource(ledger);

        let collision = ImportedCollision {
            translation: [0.0; 3],
            rotation: Quat::IDENTITY.to_array(),
            scale: 1.0,
            shape: CollisionShape::Ball { radius: 5.0 },
            body: RigidBodyData::static_body(),
        };
        for fid in [moved, untouched] {
            spawn_collision_shapes(&mut world, std::slice::from_ref(&collision), &[None], byroredux_core::ecs::components::Transform::IDENTITY, Some(fid), RenderLayer::Clutter);
        }
        let motion_of = |fid| {
            let colliders = world.query::<byroredux_core::ecs::components::PhysicsSourceForm>().unwrap();
            let (entity, _) = colliders.iter().find(|(_, source)| source.0 == fid).expect("the placement's collider");
            world.get::<RigidBodyData>(entity).unwrap().motion_type
        };
        assert_eq!(motion_of(moved), MotionType::Dynamic, "the scripted type wins over the authored one");
        assert_eq!(motion_of(untouched), MotionType::Static, "an untouched placement keeps its authored type");
    }
}

// Per-sub-mesh instance spawn (#2410 / TD1-007).
// `pub(crate)` (not `pub(super)`): the loose-NIF / NPC path in
// `scene/nif_loader.rs` calls `mesh_instance::try_spawn_morph_slot` where
// its `SkinnedMesh` is built (#4399).
pub(crate) mod mesh_instance;
// Whether an alpha-tested mesh is a cutout or a body that only carries the flag.
pub(super) mod alpha_cutout;
// #4413 — authored ground-cover templates, spawned through the same
// `mesh_instance` path as a placed reference.
pub(crate) mod authored_cover;
pub(crate) mod authored_cover_colour;
mod precombined;
pub(super) use precombined::PrecombinedPlacement;
use mesh_instance::{
    prepare_mesh_uploads, resolve_mesh_paths_with_pre_merge, spawn_mesh_instance, PlacementCtx,
};

#[cfg(test)]
mod alpha_cutout_tests;
#[cfg(test)]
mod dismemberment_cap_census_tests;
#[cfg(test)]
mod synthesize_trimesh_tests;

/// #4198 / PERF-D3-2026-09-11-03 — the static-BLAS batch in
/// `spawn_placed_instances` runs once per placed reference. Its log line used
/// to call itself a "Cell" batch at `info`, so a cell load printed hundreds of
/// lines an operator read as per-cell totals — which is what hid
/// PERF-D3-2026-09-11-01's reachability gap. Pinned at source level: driving a
/// real batch needs a `VulkanContext`.
#[cfg(test)]
mod blas_batch_log_scope_tests {
    #[test]
    fn per_placement_blas_batch_is_not_reported_as_a_cell_total() {
        let spawn = include_str!("spawn.rs");
        // The call syntax, so this file's own prose about the old label
        // cannot satisfy or trip the check.
        assert!(
            !spawn.contains(concat!("log::info!(\"Cell", " BLAS batch")),
            "the per-placement BLAS batch must not be logged as a per-cell total (#4198)"
        );
        assert!(
            spawn.contains("\"REFR BLAS batch (placement {placement_root}):"),
            "the per-placement line must name its real scope (#4198)"
        );

        // And the real per-cell figure must reach the cell summary, summed
        // from every placement rather than reported per batch.
        let complete = include_str!("references/complete.rs");
        assert!(
            complete.contains(
                "\"  Static BLAS: {}/{} meshes built across this cell's placement batches\""
            ),
            "the cell summary must carry the summed static-BLAS figure (#4198)"
        );
        let synth = include_str!("references/synth_child.rs");
        assert!(
            synth.contains("accum.blas_built += spawn_stats.blas_built;")
                && synth.contains("accum.blas_requested += spawn_stats.blas_requested;"),
            "every placement's batch must be summed into the cell accumulator (#4198)"
        );
    }
}

/// #6253 — a placement whose model authors standalone controllers and a
/// `NiControllerSequence` runs one player per clip, each scoped to the
/// placement and started at its own clip's phase; driving the spawn itself
/// needs a `VulkanContext`, so the shared player constructor is pinned here
/// and the call that feeds it both handles at source level.
#[cfg(test)]
mod placement_player_tests {
    use super::spawn_placement_player;
    use byroredux_core::animation::{AnimationClip, AnimationClipRegistry, AnimationPlayer, CycleType};
    use byroredux_core::ecs::World;

    fn clip(cycle_type: CycleType, phase: f32) -> AnimationClip {
        AnimationClip {
            name: String::new(),
            duration: 5.0,
            cycle_type,
            frequency: 1.0,
            phase,
            weight: 1.0,
            accum_root_name: None,
            channels: Default::default(),
            float_channels: Vec::new(),
            color_channels: Vec::new(),
            bool_channels: Vec::new(),
            texture_flip_channels: Vec::new(),
            text_keys: Vec::new(),
            root_yaw: Vec::new(),
            derived_motion: None,
        }
    }

    #[test]
    fn each_clip_source_gets_its_own_player_with_its_own_envelope() {
        let mut world = World::new();
        let mut registry = AnimationClipRegistry::new();
        let standalone = registry.add(clip(CycleType::Clamp, 0.0));
        let sequence = registry.add(clip(CycleType::Loop, 1.5));
        world.insert_resource(registry);
        let root = world.spawn();
        let a = spawn_placement_player(&mut world, root, standalone);
        let b = spawn_placement_player(&mut world, root, sequence);
        assert_ne!(a, b);
        let player = |entity| {
            let p = world.get::<AnimationPlayer>(entity).unwrap();
            (p.clip_handle, p.root_entity, p.local_time)
        };
        assert_eq!(player(a), (standalone, Some(root), 0.0));
        assert_eq!(player(b), (sequence, Some(root), 1.5));
    }

    #[test]
    fn spawn_plays_the_idle_sequence_beside_the_standalone_clip() {
        // Production text only: the needles below would match this test's own source (#6474 class).
        let spawn = byroredux_core::source_scan::production_text(include_str!("spawn.rs"));
        assert!(spawn.contains("for handle in clip_handle.into_iter().chain(spawn_sequence) {"));
        assert!(spawn.contains("sequences.spawn_handle(|handle| {"));
        // #6543 — and only an `Idle` that loops, as the legacy object load does.
        assert!(spawn.contains("clip.cycle_type == byroredux_core::animation::CycleType::Loop"));
        // #6610 — and a model with no idle parks a STOPPED player for PlayGroup rather than playing nothing at all.
        assert!(spawn.contains("parked_sequence = sequences.parked_handle().filter(|_| spawn_sequence.is_none());"));
        assert!(spawn.contains("player.playing = false;"));
        assert!(!spawn.contains("handles.first()"), "the first listed sequence is a catalog entry, not the idle (#6471)");
    }
}
