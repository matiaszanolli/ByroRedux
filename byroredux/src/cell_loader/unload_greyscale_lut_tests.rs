//! Regression tests for #1341 / D3-05 — the cell-unload victim walk
//! (`collect_victim_gpu_handles`) must sweep `MaterialTextureHandles` so the
//! BSEffectShaderProperty greyscale-LUT texture refcount + bindless slot
//! is released on cell unload. Pre-fix the component was attached at
//! spawn (via `resolve_texture`, which bumps the refcount) but omitted
//! from the walk, leaking one texture per distinct LUT per unloaded cell.
//!
//! These exercise the GPU-free collection fn directly (the Vulkan half of
//! `unload_cell` can't run without a `VulkanContext`), so a future change
//! that drops the greyscale role from the walk fails here.

use super::unload::collect_victim_gpu_handles;
use crate::components::{MaterialTextureHandles, NormalMapHandle};
use byroredux_core::ecs::{MeshHandle, TextureHandle, World};
use byroredux_nif::import::MaterialTextureSet;

fn material_handles(textures: MaterialTextureSet<u32>) -> MaterialTextureHandles {
    MaterialTextureHandles {
        textures,
        normal_has_alpha: false,
        // #4423 — fixture binds no tint texture.
        tint_has_alpha: false,
        parallax_height_scale: 0.04,
        parallax_max_passes: 4.0,
    }
}

/// A victim entity carrying a real greyscale LUT must have that handle
/// collected for drop. This is the exact #1341 leak case.
#[test]
fn unload_walk_collects_greyscale_lut_handle() {
    let mut world = World::new();
    let fallback_tex: u32 = 999;

    let fx = world.spawn();
    world.insert(fx, MeshHandle(1));
    world.insert(
        fx,
        material_handles(MaterialTextureSet {
            greyscale_lut: 42,
            ..Default::default()
        }),
    );

    let (_mesh, texture_drops, _terrain) = collect_victim_gpu_handles(&world, &[fx], fallback_tex);

    assert!(
        texture_drops.contains(&42),
        "greyscale LUT handle (42) must be collected for drop_texture on \
         cell unload — its resolve_texture acquire is otherwise leaked (#1341)"
    );
}

/// A LUT that resolved to the registry fallback (handle == fallback_tex)
/// or to 0 must NOT be dropped — those are shared placeholder slots that
/// were never per-cell refcounted. Mirrors the `push_tex_drop` skip rule.
#[test]
fn unload_walk_skips_fallback_and_zero_greyscale_lut() {
    let mut world = World::new();
    let fallback_tex: u32 = 999;

    let fb = world.spawn();
    world.insert(
        fb,
        material_handles(MaterialTextureSet {
            greyscale_lut: fallback_tex,
            ..Default::default()
        }),
    );
    let zero = world.spawn();
    world.insert(zero, material_handles(MaterialTextureSet::default()));

    let (_mesh, texture_drops, _terrain) =
        collect_victim_gpu_handles(&world, &[fb, zero], fallback_tex);

    assert!(
        !texture_drops.contains(&fallback_tex),
        "fallback-resolved LUT must be skipped (no per-cell refcount)"
    );
    assert!(
        !texture_drops.contains(&0),
        "handle 0 (placeholder) must never be dropped"
    );
}

/// Sanity: the walk still sweeps the other texture-handle components in
/// the same pass, so this fn fully replaces the previous inline loop and
/// the greyscale add didn't regress the existing coverage.
///
/// Every common semantic role is included so adding a map cannot silently
/// leak its texture-registry acquire on cell unload.
#[test]
fn unload_walk_collects_all_texture_handle_components() {
    let mut world = World::new();
    let fallback_tex: u32 = 999;

    let e = world.spawn();
    world.insert(e, MeshHandle(7));
    world.insert(e, TextureHandle(10));
    // Specialized water normal path remains independently swept.
    world.insert(e, NormalMapHandle(50));
    world.insert(
        e,
        material_handles(MaterialTextureSet {
            base_color: 10, // released through TextureHandle, not twice here
            normal: 11,
            emissive: 12,
            detail: 13,
            smooth_spec: 14,
            dark: 15,
            height: 16,
            environment: 17,
            environment_mask: 0, // placeholder — must NOT be collected
            tint: 18,
            inner_layer: 19,
            specular: 20,
            lighting_mask: 33,
            back_lighting: 34,
            lighting: 21,
            flow: 22,
            wrinkle: 23,
            greyscale_lut: 24,
            reflectance: 25,
            emittance_gradient: 26,
            glass_roughness_scratch: 31,
            glass_dirt_overlay: 32,
            opacity: 35,
            roughness: 36,
            metalness: 37,
            occlusion: 38,
            decals: [27, 28, 29, 30],
        }),
    );

    let (mesh_drops, texture_drops, _terrain) =
        collect_victim_gpu_handles(&world, &[e], fallback_tex);

    assert!(mesh_drops.contains(&7), "mesh handle must be collected");
    for tex in [
        10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30, 31, 32,
        33, 34, 35, 36, 37, 38, 50,
    ] {
        assert!(
            texture_drops.contains(&tex),
            "texture handle {tex} must be collected by the unload walk"
        );
    }
    // The placeholder (0) env_mask slot must never be dropped — handle 0
    // is the shared sky/missing-texture slot, never per-cell refcounted.
    assert!(
        !texture_drops.contains(&0),
        "MaterialTextureHandles placeholder slot (handle 0) must never be dropped"
    );
}

/// #4427 — `attach_animation_sinks` acquires one registry reference per
/// flipbook frame per placement and stores the handles only on
/// `AnimatedTextureFlip`. The unload walk must release every frame of every
/// entry (including frames that aren't currently active), or each cell load
/// that places an Oblivion gate leaks its whole flipbook.
#[test]
fn unload_walk_collects_every_texture_flip_frame() {
    use byroredux_core::ecs::{AnimatedTextureFlip, FlipTextureRole, TextureFlipEntry};

    let mut world = World::new();
    let fallback_tex: u32 = 999;

    let gate = world.spawn();
    world.insert(gate, TextureHandle(10));
    world.insert(
        gate,
        AnimatedTextureFlip(vec![
            TextureFlipEntry {
                role: FlipTextureRole::BaseColor,
                handles: vec![60, 61, 62],
                handles_have_alpha: Vec::new(),
                current_index: 1,
            },
            TextureFlipEntry {
                role: FlipTextureRole::Dark,
                handles: vec![70, fallback_tex, 0],
                handles_have_alpha: Vec::new(),
                current_index: 0,
            },
        ]),
    );

    let (_mesh, mut texture_drops, _terrain) =
        collect_victim_gpu_handles(&world, &[gate], fallback_tex);
    texture_drops.sort_unstable();

    assert_eq!(
        texture_drops,
        vec![10, 60, 61, 62, 70],
        "every flipbook frame must be dropped exactly once alongside the \
         base TextureHandle; the fallback and placeholder frames are skipped"
    );
}

/// #6109 - a particle emitter's greyscale palette LUT is a `resolve_texture`
/// ref held in a plain `u32` on `ParticleEmitter`; the victim walk used to read
/// the `TextureHandle` sprite but not it, so every distinct LUT's ref leaked per
/// unloaded cell. `0` (its "no LUT" sentinel) and the fallback are skipped.
#[test]
fn unload_walk_collects_a_particle_emitters_greyscale_lut() {
    use byroredux_core::ecs::ParticleEmitter;

    let mut world = World::new();
    let fallback_tex: u32 = 999;
    let mut emitter = |lut: u32, sprite: u32| {
        let entity = world.spawn();
        world.insert(entity, TextureHandle(sprite));
        world.insert(entity, ParticleEmitter { greyscale_lut_index: lut, ..ParticleEmitter::default() });
        entity
    };
    let with_lut = emitter(42, 7);
    let no_lut = emitter(0, 8);
    let fallback_lut = emitter(fallback_tex, 9);

    let (_mesh, drops, _terrain) =
        collect_victim_gpu_handles(&world, &[with_lut, no_lut, fallback_lut], fallback_tex);

    assert!(drops.contains(&42), "the emitter's LUT ref must be released on unload (#6109)");
    for sprite in [7, 8, 9] {
        assert!(drops.contains(&sprite), "the sprite is still released through TextureHandle");
    }
    assert!(!drops.contains(&0), "the no-LUT sentinel is never released");
    assert!(!drops.contains(&fallback_tex), "nor the shared fallback");
    assert_eq!(drops.iter().filter(|&&handle| handle == 42).count(), 1);
}
