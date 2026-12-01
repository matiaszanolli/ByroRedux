use super::*;
use byroredux_core::ecs::{GlobalTransform, SkinnedMesh, World, MAX_BONES_PER_MESH};
use byroredux_core::math::Mat4;
use byroredux_renderer::vulkan::scene_buffer::{MAX_SKIN_SLOTS, MAX_TOTAL_BONES};

fn make_skinned_world(num_meshes: usize) -> World {
    let mut world = World::new();
    for _ in 0..num_meshes {
        // Each mesh declares MAX_BONES_PER_MESH bones with self-
        // EntityId pointers. The palette closure looks up
        // GlobalTransform on each bone — we don't insert any, so
        // every bone falls back to identity (the test only cares
        // about overflow accounting, not the matrix values).
        let mesh_entity = world.spawn();
        world.insert(mesh_entity, GlobalTransform::IDENTITY);
        let bones = vec![Some(mesh_entity); MAX_BONES_PER_MESH];
        let binds = vec![Mat4::IDENTITY; MAX_BONES_PER_MESH];
        world.insert(
            mesh_entity,
            SkinnedMesh::new_with_global(None, bones, binds, Mat4::IDENTITY),
        );
    }
    world
}

#[test]
fn staged_body_gets_its_first_skin_upload_only_when_revealed() {
    use crate::npc_spawn::loot_appearance::NpcAppearanceHidden;
    let mut world = make_skinned_world(1);
    let mesh = world
        .query::<SkinnedMesh>()
        .unwrap()
        .iter()
        .next()
        .unwrap()
        .0;
    world.insert(mesh, NpcAppearanceHidden);
    let mut pool = byroredux_core::ecs::resources::SkinSlotPool::new(4);
    let mut bones = Vec::new();
    let mut offsets = rustc_hash::FxHashMap::default();
    super::skinned::build_skinned_palettes(&world, 1, &mut bones, &mut offsets, &mut pool);
    assert!(offsets.is_empty());
    assert!(pool.drain_pending(8).is_empty());
    world.remove::<NpcAppearanceHidden>(mesh);
    super::skinned::build_skinned_palettes(&world, 2, &mut bones, &mut offsets, &mut pool);
    assert!(offsets.contains_key(&mesh));
    assert_eq!(pool.drain_pending(8).len(), 1);
}

/// Lockstep guard for the PickedUp render-skip (REN-D9): the palette
/// dispatch skip here and the draw skip in `static_meshes.rs` must drop a
/// picked-up entity together — a palette-half-only skip would leave the mesh
/// drawn in bind pose. Mirrors
/// `staged_body_gets_its_first_skin_upload_only_when_revealed` above; the
/// draw-side half lives in `static_mesh_fx_skip_tests.rs`.
#[test]
fn picked_up_body_gets_its_first_skin_upload_only_when_dropped() {
    use crate::inventory::PickedUp;
    let mut world = make_skinned_world(1);
    let mesh = world
        .query::<SkinnedMesh>()
        .unwrap()
        .iter()
        .next()
        .unwrap()
        .0;
    world.insert(mesh, PickedUp);
    let mut pool = byroredux_core::ecs::resources::SkinSlotPool::new(4);
    let mut bones = Vec::new();
    let mut offsets = rustc_hash::FxHashMap::default();
    super::skinned::build_skinned_palettes(&world, 1, &mut bones, &mut offsets, &mut pool);
    assert!(offsets.is_empty());
    assert!(pool.drain_pending(8).is_empty());
    world.remove::<PickedUp>(mesh);
    super::skinned::build_skinned_palettes(&world, 2, &mut bones, &mut offsets, &mut pool);
    assert!(offsets.contains_key(&mesh));
    assert_eq!(pool.drain_pending(8).len(), 1);
}

fn run_build(world: &World) -> (Vec<[[f32; 4]; 4]>, rustc_hash::FxHashMap<EntityId, u32>) {
    let mut draw_commands = Vec::new();
    let mut gpu_lights = Vec::new();
    // M29.6 — pre-multiplied palette → sparse bone_world (slot-indexed)
    // + persistent bind_inverses SSBO (GPU-only). The overflow guard
    // now lives on the SkinSlotPool: when capacity is exhausted,
    // allocate() returns None and the entity is dropped. We assert
    // bone_world.len() reaches the resized ceiling = max_used_slot ×
    // MBPM, which is byte-equivalent to the pre-M29.6 dense-pack
    // length at full saturation.
    let mut bone_world = Vec::new();
    let mut skin_offsets = rustc_hash::FxHashMap::default();
    let mut material_table = byroredux_renderer::MaterialTable::new();
    let mut water_commands = Vec::new();
    // M29.6 — capacity matches main.rs's `App::new` construction:
    // `MAX_SKIN_SLOTS`, with slot 0 reserved.
    let max_skinned = MAX_SKIN_SLOTS as u32;
    let mut skin_slot_pool = byroredux_core::ecs::resources::SkinSlotPool::new(max_skinned);
    let _ = build_render_data(
        world,
        &mut draw_commands,
        &mut Vec::new(),
        &mut water_commands,
        &mut gpu_lights,
        &mut Vec::new(),
        &mut Vec::new(),
        &mut Vec::new(),
        &mut bone_world,
        &mut skin_offsets,
        &mut skin_slot_pool,
        &mut material_table,
        None,
    );
    (bone_world, skin_offsets)
}

#[test]
fn at_capacity_fills_palette_completely() {
    // M29.6 — slot pool capacity is `MAX_SKIN_SLOTS`
    // (`(MAX_TOTAL_BONES / MBPM) - 1`, slot 0 reserved for global
    // identity). Spawning exactly that many entities fills every
    // allocatable slot; the persistent
    // bone_world array reaches `(max_used_slot + 1) × MBPM =
    // MAX_TOTAL_BONES_rounded_down` entries.
    let max_skinned = MAX_SKIN_SLOTS;
    let world = make_skinned_world(max_skinned);
    let (palette, offsets) = run_build(&world);
    assert_eq!(
        offsets.len(),
        max_skinned,
        "all {} meshes must register a bone offset",
        max_skinned
    );
    // M29.6 sparse-slot layout: slot 0 (identity) + slots 1..=
    // max_skinned, each occupying MBPM bones → (max_skinned + 1)
    // × MBPM total entries. At the full ceiling that is
    // floor(196608/144) × 144 = 196560.
    let expected_slots = (max_skinned + 1) * MAX_BONES_PER_MESH;
    assert_eq!(palette.len(), expected_slots);
    assert!(
        expected_slots <= MAX_TOTAL_BONES,
        "expected_slots={expected_slots} must fit inside MAX_TOTAL_BONES={MAX_TOTAL_BONES}"
    );
}

#[test]
fn over_capacity_breaks_loop_and_truncates_offsets() {
    // M29.6 — requesting one more entity than the pool capacity
    // makes the pool's `allocate` return `None` for the offending
    // entity. That entity gets no slot, no `skin_offsets` entry,
    // and renders in bind pose (bone_offset = 0 = identity slot).
    // The palette stays bounded at the at-capacity ceiling.
    let max_skinned = MAX_SKIN_SLOTS;
    let world = make_skinned_world(max_skinned + 1);
    let (palette, offsets) = run_build(&world);
    assert!(
        offsets.len() < max_skinned + 1,
        "pool overflow must drop at least one mesh; got {} offsets for {} meshes",
        offsets.len(),
        max_skinned + 1
    );
    assert!(
        palette.len() <= MAX_TOTAL_BONES,
        "palette must never exceed MAX_TOTAL_BONES={}; got {}",
        MAX_TOTAL_BONES,
        palette.len()
    );
}

/// BPP-TEL-001 — the padding telemetry's numerator. `build_skinned_palettes`
/// hands the pool each entity's bound-bone count, so the live sums and the
/// per-span lookup the dirty-span sums use reflect what the meshes bind, not
/// the stride the palette reserves for them.
#[test]
fn palette_build_reports_bound_bones_to_the_pool() {
    let mut world = World::new();
    let mut bound_by_entity = Vec::new();
    for bound in [3usize, 40, 1] {
        let e = world.spawn();
        world.insert(e, GlobalTransform::IDENTITY);
        world.insert(
            e,
            SkinnedMesh::new_with_global(
                None,
                vec![Some(e); bound],
                vec![Mat4::IDENTITY; bound],
                Mat4::IDENTITY,
            ),
        );
        bound_by_entity.push((e, bound));
    }
    let mut pool = byroredux_core::ecs::resources::SkinSlotPool::new(8);
    let mut bones = Vec::new();
    let mut offsets = rustc_hash::FxHashMap::default();
    super::skinned::build_skinned_palettes(&world, 1, &mut bones, &mut offsets, &mut pool);

    assert_eq!(pool.live_bound_bones(), 3 + 40 + 1);
    assert_eq!(pool.live_reserved_bones(), 3 * MAX_BONES_PER_MESH as u32);
    for (entity, bound) in bound_by_entity {
        let base = offsets[&entity];
        assert_eq!(
            pool.span_at(base),
            Some((bound as u32, MAX_BONES_PER_MESH as u32)),
            "span at palette index {base} must report the entity's own bones"
        );
    }
}
