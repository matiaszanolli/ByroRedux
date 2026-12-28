//! `--cornell-oracle l2-hair-stack` — hair cards of known coverage between the
//! L2 receiver and its directional light (HAIR-OBS-002, shadow half).
//!
//! Each card is one quad wound away from the camera: primary rays cull it and
//! shadow rays still hit it, so a probe on the receiver reads the shadow
//! walk's visibility and nothing else. `tests/cornell_rt_oracle.rs` repeats the
//! alphas and probe points; a change here has to change them there.
use super::*;
use byroredux_core::ecs::components::hair::{HairClass, HairSignal};

/// Stored 8-bit card alphas; the stack of `n` cards takes the first `n`.
const ALPHAS: [u8; 8] = [64, 128, 32, 96, 48, 80, 16, 112];
/// `(cards, receiver point the stack shades)`.
const STACKS: [(usize, f32, f32); 4] =
    [(1, -3.0, 5.0), (2, -1.0, 5.0), (4, 1.0, 5.0), (8, 3.0, 5.0)];
/// The stack that also authors an alpha test its texels fail (HAIR-SHD-009:
/// an authored cut-off does not reach a hair card's shadow).
const ALPHA_TESTED_STACK: usize = 2;
const CARD_HALF: f32 = 0.6;
/// HAIR-SHD-010: the card-to-skin gap, and the alpha of the card at it.
const GAP: f32 = 0.03;
const GAP_ALPHA: u8 = 128;
const GAP_POINT: (f32, f32) = (-1.0, 2.5);

/// A 4x4 white BC3 `.dds` of one stored alpha. A card needs a texture the
/// registry records as having alpha, as a game's hair DDS does; a raw RGBA
/// registration reads as alpha-less and the shader pins it opaque.
fn card_dds(alpha: u8) -> Vec<u8> {
    let mut dds = vec![0_u8; 128];
    let mut put =
        |offset: usize, bytes: &[u8]| dds[offset..offset + bytes.len()].copy_from_slice(bytes);
    put(0, b"DDS ");
    put(4, &124_u32.to_le_bytes());
    put(8, &0x0008_1007_u32.to_le_bytes()); // caps, height, width, pixel format, linear size
    put(12, &4_u32.to_le_bytes()); // height
    put(16, &4_u32.to_le_bytes()); // width
    put(20, &16_u32.to_le_bytes()); // one block
    put(76, &32_u32.to_le_bytes()); // pixel format size
    put(80, &4_u32.to_le_bytes()); // FourCC
    put(84, b"DXT5");
    put(108, &0x1000_u32.to_le_bytes()); // texture
    // Both alpha endpoints at `alpha`, both colour endpoints white, indices 0.
    dds.extend_from_slice(&[alpha, alpha, 0, 0, 0, 0, 0, 0]);
    dds.extend_from_slice(&[0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0]);
    dds
}

pub(super) fn spawn_hair_stacks(world: &mut World, builder: &mut MeshBuilder, world_offset: Vec3) {
    let (mut vertices, _) = box_vertices_colored([CARD_HALF, CARD_HALF, 0.0], [1.0; 3]);
    vertices.truncate(4);
    for vertex in &mut vertices {
        vertex.normal = [0.0, 0.0, -1.0];
    }
    let card = builder.upload(&vertices, &[0, 2, 1, 0, 3, 2]);

    let mut spawn = |world: &mut World, alpha: u8, tested: bool, center: Vec3| {
        let upload_ctx = byroredux_renderer::upload_ctx!(builder.ctx);
        let texture = builder
            .ctx
            .texture_registry
            .load_dds_with_clamp(
                upload_ctx,
                &format!("oracle/hair_card_{alpha}.dds"),
                &card_dds(alpha),
                3,
            )
            .expect("oracle hair-card texture upload");
        let mut material = matte([1.0; 3]);
        material.hair = HairClass::Fibre(HairSignal::Console);
        if tested {
            material.alpha_test = true;
            material.alpha_threshold = 0.5;
        }
        spawn_object(
            world,
            card,
            TextureHandle(texture),
            center + world_offset,
            Quat::IDENTITY,
            material,
            "oracle_hair_card",
        );
    };

    for (count, x, y) in STACKS {
        // The light leans (1, 1, 2), so a card at height `h` shades the point
        // `h / 2` below and left of itself; this centre covers the probe from
        // every height in the stack.
        for (layer, &alpha) in ALPHAS.iter().take(count).enumerate() {
            let height = 0.2 + 0.1 * layer as f32;
            let center = Vec3::new(x + 0.25, y + 0.25, height);
            spawn(world, alpha, count == ALPHA_TESTED_STACK, center);
        }
    }
    spawn(
        world,
        GAP_ALPHA,
        false,
        Vec3::new(GAP_POINT.0, GAP_POINT.1, GAP),
    );
}
