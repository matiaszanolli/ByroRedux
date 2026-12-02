//! `GpuInstance` byte-layout pinning tests.
//!
//! Reflection-based checks that the shader's `GpuInstance` struct matches the
//! host `#[repr(C)]` member offsets and that every shader naming the type
//! stays in lockstep.
//!
//! The shader-*source* contract tests that had accumulated here — which assert
//! GLSL semantics rather than struct layout — moved to [`super::shader_contract_tests`]
//! under #2977.

use super::*;
use ash::vk;
use std::mem::offset_of;
use std::mem::size_of;

/// Regression guard for the Shader Struct Sync invariant (#318 / #417).
/// `shaders/include/gpu_instance.glsl` declares `GpuInstance` for every shader,
/// and must stay byte-for-byte identical with the Rust definition. Any drift here
/// silently corrupts per-instance data on the GPU. Verified offsets come from the
/// explicit `// offset N` comments inside that header.
#[test]
fn gpu_instance_is_160_bytes_std430_compatible() {
    // R1 Phase 6 collapsed the per-material fields onto the
    // separate `MaterialTable` SSBO. What's left here is
    // strictly per-DRAW: model (64 B) + 4 mesh refs +
    // bone_offset + flags + material_id + avg_albedo (kept
    // for caustic compute reads off its own descriptor set)
    // packed into 7 vec4 slots = 112 B, plus one more vec4 slot
    // (8 B `skinned_vertex_address` + 8 B `_reserved`) added by
    // #2219 for skinned-instance RT hit-normal reconstruction = 128 B,
    // plus two more vec4 slots (`morph_delta_address` +
    // `morph_weight_address` + `morph_target_count` + `_reserved2`)
    // added by #3231 for GPU morph-target blending = 160 B.
    assert_eq!(
        size_of::<GpuInstance>(),
        160,
        "GpuInstance must stay 160 B to match std430 shader layout"
    );
}

/// Regression for #1028 / R-D6-01, updated for #markarth-precision.
/// `GpuCamera` must stay 384 B (368 → 384 with `interior_sky`, M-LIGHT RLT-IBL-006) — three `mat4` (192 B) plus twelve
/// trailing 16-byte vectors (192 B): `position`, `flags`, `screen`, `fog`,
/// `jitter`, `sky_tint`, `sun_direction` (#1210 Phase A+B),
/// `dof_params`, `render_origin` (#markarth-precision), `render_debug`,
/// `exterior_sky_tint` (#3323), `interior_sky` (RLT-IBL-006).
/// Every shader that declares `CameraUBO` (`triangle.vert`,
/// `triangle.frag`, `water.vert`, `water.frag`, `cluster_cull.comp`,
/// `caustic_splat.comp`) must match this size — pre-#1028 some
/// were a `vec4` short, which this test would not have caught (no
/// Rust-side drift) but the audit did. Since #6682 they all take their
/// members from `include/camera_ubo_members.glsl`; the `.spv`-level check is the
/// `uniform_block_size_by_name` reflection pin in `reflect.rs`. This
/// pin at least catches the Rust-side regression so the doc-
/// comment stays honest. (#1492 — an earlier revision of this doc
/// named `ssao.comp`/`composite.frag` as CameraUBO readers; neither
/// declares `CameraUBO` — they use their own param blocks in
/// origin-relative space.)
#[test]
fn gpu_camera_is_384_bytes() {
    assert_eq!(
            size_of::<GpuCamera>(),
            384,
            "GpuCamera must be 384 B (368 B + 16 B interior_sky vec4, RLT-IBL-006; 352 → 368 with exterior_sky_tint, #3323) to match \
             the CameraUBO declaration in every declaring shader (triangle.vert, triangle.frag, \
             water.vert, water.frag, cluster_cull.comp, caustic_splat.comp — each pinned against the \
             shipped .spv by the reflect.rs uniform_block_size_by_name check, which also covers the \
             include-only consumers skin_vertices/ssao/volumetrics_inject). exterior_sky_tint is \
             APPENDED at the end of include/camera_ubo_members.glsl, the list they all share."
        );
}

/// #3763 (SAFE-2026-08-30-D6-02) —
/// `gpu_light_glsl_field_order_matches_rust_struct` in `shader_contract_tests.rs`
/// pins the GLSL field list, but unlike `GpuInstance` (160 B)
/// and `GpuCamera` (368 B) had no `size_of` pin against the Rust struct at
/// all. Four `[f32; 4]` fields (`position_radius` / `color_type` /
/// `direction_angle` / `params`) = 64 B; a fifth `uvec4 history_id` rode
/// the GPU struct until #5055 moved the identity CPU-side.
#[test]
fn gpu_light_is_64_bytes() {
    assert_eq!(
        size_of::<GpuLight>(),
        64,
        "GpuLight must stay 64 B to match its four GLSL mirrors' std430 layout"
    );
}

#[test]
fn selected_ray_probe_is_144_bytes_std430_compatible() {
    assert_eq!(size_of::<GpuSelectedRayProbe>(), 144);
    assert_eq!(offset_of!(GpuSelectedRayProbe, control), 0);
    assert_eq!(offset_of!(GpuSelectedRayProbe, ids), 16);
    assert_eq!(offset_of!(GpuSelectedRayProbe, origin_tmin), 32);
    assert_eq!(offset_of!(GpuSelectedRayProbe, direction_tmax), 48);
    assert_eq!(offset_of!(GpuSelectedRayProbe, hit_visibility), 64);
    assert_eq!(offset_of!(GpuSelectedRayProbe, light_position_radius), 80);
    assert_eq!(offset_of!(GpuSelectedRayProbe, light_params), 128);
}

#[test]
fn gpu_instance_field_offsets_match_shader_contract() {
    assert_eq!(offset_of!(GpuInstance, model), 0);
    assert_eq!(offset_of!(GpuInstance, texture_index), 64);
    assert_eq!(offset_of!(GpuInstance, bone_offset), 68);
    assert_eq!(offset_of!(GpuInstance, vertex_offset), 72);
    assert_eq!(offset_of!(GpuInstance, index_offset), 76);
    assert_eq!(offset_of!(GpuInstance, vertex_count), 80);
    assert_eq!(offset_of!(GpuInstance, flags), 84);
    assert_eq!(offset_of!(GpuInstance, material_id), 88);
    assert_eq!(offset_of!(GpuInstance, ior), 92);
    assert_eq!(offset_of!(GpuInstance, avg_albedo_r), 96);
    assert_eq!(offset_of!(GpuInstance, avg_albedo_g), 100);
    assert_eq!(offset_of!(GpuInstance, avg_albedo_b), 104);
    assert_eq!(offset_of!(GpuInstance, surface_id), 108);
    assert_eq!(offset_of!(GpuInstance, skinned_vertex_address), 112);
    assert_eq!(offset_of!(GpuInstance, _reserved), 120);
    assert_eq!(offset_of!(GpuInstance, morph_delta_address), 128);
    assert_eq!(offset_of!(GpuInstance, morph_weight_address), 136);
    assert_eq!(offset_of!(GpuInstance, morph_target_count), 144);
    assert_eq!(offset_of!(GpuInstance, _reserved2a), 148);
    assert_eq!(offset_of!(GpuInstance, _reserved2b), 152);
    assert_eq!(offset_of!(GpuInstance, _reserved2c), 156);
}

/// R1 Phase 6 sentinel — the fields that USED to live on `GpuInstance`
/// and were collapsed onto the `MaterialTable` SSBO. If any of those names
/// grows back here, R1 is being undone.
///
/// #2433 (TD9-002) — this test used to build a `GpuInstance::default()` and
/// discard it. Since the struct derives `Default` that cannot fail under any
/// circumstance: it was permanently green regardless of the struct's shape,
/// and its comment deferred to "the list below", which was empty. (The stale
/// "112 B" the audit also flagged was already corrected by #2692.)
///
/// Deferring to the size guard was not sufficient either, which is why this
/// now asserts on names rather than being deleted as a duplicate:
/// `GpuInstance` carries two reserved regions today — 8 bytes of `_reserved`
/// at offset 120, and 12 bytes across `_reserved2a`/`_reserved2b`/
/// `_reserved2c` at offset 148 (#3231) — so per-material `u32` fields can be
/// reintroduced *into either padding region* with the struct still exactly
/// 160 B and every existing offset unchanged. The size and offset pins both
/// stay green through that; only a name check catches it.
#[test]
fn gpu_instance_does_not_re_expand_with_per_material_fields() {
    // Compile-time and exhaustive: destructuring a `GpuInstance` with every
    // field named and no `..` stops compiling the moment a field is added,
    // removed or renamed — including a per-material field written over one of
    // the reserved padding words, which the size and offset pins let through
    // (#2433, #6687). It replaces a search of `gpu_types.rs` for 45 banned
    // names, which saw only the spellings on the list.
    //
    // Per-material state lives on `GpuMaterial` (`vulkan/material.rs`) and must
    // not reappear per draw: roughness, metalness, material flags/kind/alpha,
    // the emissive / specular / diffuse / ambient colours, the alpha test, the
    // normal / glow / dark / detail / gloss / parallax / env map indices, the
    // parallax and UV-transform parameters. Deliberately kept here:
    // `texture_index` (the per-draw base texture), `ior`, and `avg_albedo_*`
    // (read by the caustic compute pass off its own descriptor set). If a field
    // is added on purpose, add it below and say which of these it is.
    #[allow(dead_code)]
    fn reviewed_fields(instance: &GpuInstance) {
        let GpuInstance {
            model: _,
            texture_index: _,
            bone_offset: _,
            vertex_offset: _,
            index_offset: _,
            vertex_count: _,
            flags: _,
            material_id: _,
            ior: _,
            avg_albedo_r: _,
            avg_albedo_g: _,
            avg_albedo_b: _,
            surface_id: _,
            skinned_vertex_address: _,
            _reserved: _,
            morph_delta_address: _,
            morph_weight_address: _,
            morph_target_count: _,
            _reserved2a: _,
            _reserved2b: _,
            _reserved2c: _,
        } = instance;
    }
    let _ = reviewed_fields;
}

/// Regression: #309 — `VkDrawIndexedIndirectCommand` is a Vulkan-
/// specified C struct that `cmd_draw_indexed_indirect` reads
/// directly from the device-side buffer. Its layout is part of
/// the Vulkan contract (20 bytes, five u32 fields in a fixed
/// order). Guard the size so a future `ash` upgrade that
/// accidentally renames / reorders fields breaks the test
/// instead of silently producing garbage draw params.
#[test]
fn draw_indexed_indirect_command_is_20_bytes() {
    assert_eq!(
        size_of::<vk::DrawIndexedIndirectCommand>(),
        20,
        "VkDrawIndexedIndirectCommand must be 20 bytes (5 × u32) per the Vulkan spec"
    );
}

/// Regression: #309 — `upload_indirect_draws` clamps at
/// `MAX_INDIRECT_DRAWS` so a future bug that produces an
/// unbounded batch list can't overflow the indirect buffer.
/// `0x40000 × 20 B = 5.2 MB` per frame; the allocation matches.
///
/// Cap history: 8192 → 16384 → 0x7FFF (32767) → 0x40000 (262144,
/// post-#992 `R32_UINT` mesh_id). See the `MAX_INSTANCES` doc
/// comment for the encoding rationale; the cap remains sized
/// to match `MAX_INSTANCES` so the worst-case 1:1 mapping fits.
#[test]
fn indirect_buffer_capacity_matches_max_draw_constant() {
    let bytes_per_command = size_of::<vk::DrawIndexedIndirectCommand>();
    assert_eq!(bytes_per_command, 20);
    assert_eq!(
        bytes_per_command * MAX_INDIRECT_DRAWS,
        20 * 0x40000,
        "MAX_INDIRECT_DRAWS × sizeof(VkDrawIndexedIndirectCommand) \
             must match the per-frame indirect buffer allocation"
    );
}

/// #4615 — the indirect buffer is allocated at the full `MAX_INDIRECT_DRAWS`
/// on purpose, and `memory-budget.md` is where that decision is recorded. The
/// ledger row must carry the size the constant actually allocates, and its
/// footnote must say the eager size is deliberate, so a change to the constant
/// (or a grow path landing) has to update the page instead of leaving a stale
/// claim behind.
#[test]
fn memory_budget_ledger_records_the_indirect_buffer_as_deliberate() {
    const BUDGET_MD: &str = include_str!("../../../../../docs/engine/memory-budget.md");
    let row = BUDGET_MD
        .lines()
        .find(|line| line.starts_with("| Indirect draw SSBO"))
        .expect("memory-budget.md must keep an indirect-draw row");

    let bytes = size_of::<vk::DrawIndexedIndirectCommand>()
        * MAX_INDIRECT_DRAWS
        * crate::vulkan::sync::MAX_FRAMES_IN_FLIGHT;
    let megabytes = format!("{:.1} MB", bytes as f64 / 1.0e6);
    assert!(
        row.contains(&megabytes),
        "the ledger's indirect-draw row must state {megabytes} (every frame in flight of \
         MAX_INDIRECT_DRAWS commands, decimal MB like the rest of the page): {row}"
    );
    assert!(
        row.contains("³"),
        "the indirect-draw row must point at its footnote: {row}"
    );
    assert!(
        BUDGET_MD.contains("³ Allocated at the full `MAX_INDIRECT_DRAWS` at init, on purpose"),
        "memory-budget.md must keep the footnote recording the eager indirect-buffer size as \
         deliberate (#4615)"
    );
}

/// #5172 — `GpuTerrainTile` grew 160 → 176 B (#4903/#4907's base-affinity
/// and base-diffuse tail) and six texts kept billing the old size, including
/// this ledger row naming a pin test that no longer exists. Keep the row
/// honest against the live struct: exact size, exact KB, the live pin's
/// name, and no stale `160` left anywhere in the row.
#[test]
fn memory_budget_ledger_pins_the_terrain_tile_row() {
    const BUDGET_MD: &str = include_str!("../../../../../docs/engine/memory-budget.md");
    let row = BUDGET_MD
        .lines()
        .find(|line| line.starts_with("| Terrain tile SSBO"))
        .expect("memory-budget.md must keep a terrain-tile row");

    let size = size_of::<super::gpu_types::GpuTerrainTile>();
    let kilobytes = size * super::constants::MAX_TERRAIN_TILES / 1024;
    for claim in [
        format!("{size} B"),
        format!("~{kilobytes} KB"),
        "gpu_terrain_tile_is_240_bytes".to_string(),
    ] {
        assert!(
            row.contains(&claim),
            "the terrain-tile row must state `{claim}` ({size} B × MAX_TERRAIN_TILES, pinned \
             by `gpu_terrain_tile_is_240_bytes`): {row}"
        );
    }
    assert!(
        !row.contains("160"),
        "a `160` survived in the terrain-tile row — the pre-#4903 size or the retired \
         `gpu_terrain_tile_is_160_bytes` pin: {row}"
    );
}

/// #4952 — the light SSBO is a `LightHeader` (count, pads and the
/// `MAX_LIGHTS + 1` previous→current remap) followed by `GpuLight[]`. The
/// ledger row billed 64 B lights with no header, and both descriptor tables
/// said `u32 count` + `GpuLight[]`, placing `lights[]` at 16 instead of 4112.
#[test]
fn light_ssbo_docs_state_the_real_header_and_entry_size() {
    const BUDGET_MD: &str = include_str!("../../../../../docs/engine/memory-budget.md");
    const PIPELINE_MD: &str = include_str!("../../../../../docs/engine/shader-pipeline.md");
    let header = size_of::<super::buffers::LightHeader>();
    let entry = size_of::<super::gpu_types::GpuLight>();
    let slot = header + entry * super::constants::MAX_LIGHTS;
    // The page groups thousands with a space ("4 112").
    let grouped = |n: usize| {
        let digits = n.to_string();
        let mut out = String::new();
        for (i, c) in digits.chars().enumerate() {
            if i > 0 && (digits.len() - i).is_multiple_of(3) {
                out.push(' ');
            }
            out.push(c);
        }
        out
    };

    let row = BUDGET_MD
        .lines()
        .find(|line| line.starts_with("| Light SSBO"))
        .expect("memory-budget.md must keep a Light SSBO row");
    let entry_claim = format!("{entry} B + {} B header", grouped(header));
    let per_frame = format!("{:.0} KB", slot as f64 / 1.0e3);
    let total = format!(
        "{:.0} KB",
        (slot * crate::vulkan::sync::MAX_FRAMES_IN_FLIGHT) as f64 / 1.0e3
    );
    for claim in [&entry_claim, &per_frame, &total] {
        assert!(
            row.contains(claim.as_str()),
            "the Light SSBO row must state `{claim}` (header {header} B + {entry} B × \
             MAX_LIGHTS = {slot} B per frame in flight): {row}"
        );
    }

    let offset_claim = format!("`GpuLight[]` at offset {header}");
    let light_rows: Vec<_> = PIPELINE_MD
        .lines()
        .filter(|line| line.contains("`STORAGE_BUFFER` | Light buffer"))
        .collect();
    assert!(light_rows.len() >= 2, "shader-pipeline.md lost a light-buffer binding row");
    for row in light_rows {
        assert!(
            row.contains(&offset_claim) && row.contains("previousLightToCurrent"),
            "light-buffer binding rows must describe the remap header and `{offset_claim}`: {row}"
        );
    }
}

/// Regression: `MAX_INSTANCES` must stay at or below the
/// `R32_UINT` mesh_id encoding ceiling (`0x7FFFFFFF`, with bit
/// 31 reserved for the `ALPHA_BLEND_NO_HISTORY` flag). Past
/// that ceiling the `(instance_index + 1) & 0x7FFFFFFFu`
/// encoding in `triangle.frag:1532` would wrap to meshId 0
/// (the "sky / no instance" sentinel) and shadow / reflection /
/// SVGF disocclusion queries against that instance silently
/// route to the wrong target. The `draw.rs` debug_assert
/// catches the same drift at runtime in debug builds; this
/// test pins the contract at build time so a future
/// `MAX_INSTANCES` bump past the encoding ceiling can't
/// accidentally trip the wrap.
///
/// Pre-#992 this test pinned `MAX_INSTANCES <= 0x7FFF` — the
/// `R16_UINT` encoding ceiling. Dense Skyrim/FO4 city cells
/// (Solitude, Whiterun draw, Diamond City) saturated it, so
/// the format flipped to `R32_UINT` and the ceiling moved to
/// `0x7FFFFFFF`. `MAX_INSTANCES` itself sits at `0x40000`
/// (~262K), with ~5× headroom past the worst observed scene.
#[test]
fn max_instances_stays_within_mesh_id_encoding_ceiling() {
    // #4030 — `bf8ded3d` (#3881) gave the mesh-ID ABI's mask a single Rust
    // source of truth (`MESH_ID_STABLE_MASK = !MESH_ID_NO_HISTORY_BIT` in
    // `shader_constants_data.rs`) and repointed the GLSL literals at it; this
    // local `0x7FFF_FFFF` was the one copy that survived. If the no-history
    // bit ever moved, this ceiling would silently keep asserting against the
    // stale value instead of tracking the real one.
    const MESH_ID_ENCODING_CEILING: usize = crate::shader_constants::MESH_ID_STABLE_MASK as usize;
    const {
        assert!(MAX_INSTANCES <= MESH_ID_ENCODING_CEILING);
    }
}

/// Regression: pin `MESH_ID_FORMAT` at `R32_UINT` so a future
/// "save VRAM by going back to R16_UINT" attempt fails loudly
/// — pre-#992 that's exactly what the format was, and dense
/// Skyrim/FO4 city cells silently wrap-collapsed at 32767
/// instances. The +4.15 MB / 1080p / frame cost of `R32_UINT`
/// is trivial on the 6 GB RT-minimum target; "savings" here
/// would re-introduce the silent ghosting / flicker regression.
#[test]
fn mesh_id_format_is_r32_uint() {
    assert_eq!(
        super::super::gbuffer::MESH_ID_FORMAT,
        ash::vk::Format::R32_UINT,
        "MESH_ID_FORMAT must stay R32_UINT — the R16_UINT \
             predecessor capped at 32767 distinct instances and \
             dense city cells silently wrap-collapsed to meshId 0 \
             (the sky sentinel), misrouting every shadow / \
             reflection / SVGF disocclusion query against the \
             wrapped instance. See #992 / REN-MESH-ID-32."
    );
}

// ── GpuTerrainTile layout + GLSL lockstep (#2463 / REN-D3-2026-08-07-01) ──

/// `GpuTerrainTile` is a `#[repr(C)]` struct uploaded to the set 1 /
/// binding 10 SSBO and hand-mirrored in `include/bindings.glsl`, exactly
/// like `GpuInstance`, `GpuMaterial`, `GpuLight` and `GpuFogVolume` — but
/// unlike all of those it had no size pin, no offset pin, and no GLSL
/// lockstep check. The only thing coupling the two declarations was a
/// comment.
///
/// The asymmetry is what makes drift silent: the SSBO is *sized* from the
/// Rust side (`buffers.rs`'s `size_of::<GpuTerrainTile>() *
/// MAX_TERRAIN_TILES`) and the upload memcpy uses the Rust stride, while
/// the shader indexes `terrainTiles[tileIdx]` with the GLSL stride. Adding
/// a fourth layer role on the Rust side alone (say `layer_glow_index:
/// [u32; 8]`, a natural next step for LAND splatting) makes the strides
/// 128 vs 96, and every tile from index 1 onward reads misaligned bindless
/// texture indices — garbage diffuse/normal/specular layers across every
/// exterior cell. No test fails, no validation layer fires: the byte count
/// is legal either way.
#[test]
fn gpu_terrain_tile_is_240_bytes() {
    assert_eq!(
        size_of::<GpuTerrainTile>(),
        240,
        "GpuTerrainTile must stay 240 B (3 × uint[8], then #4057's two vec4 \
         affinity rows, the vec2+float+float canopy tail, Tier-3's atlas \
         vec4, #4903's base affinity + base diffuse, #6195's base + 8 layer \
         height handles, #6196's blend band, #6197's three parallax settings \
         plus the LOD-soften lane, and TSD-4.3's four patch-geometry lanes) to \
         match the std430 `struct GpuTerrainTile` in include/terrain_tile.glsl. \
         The shipped triangle.frag.spv carries `ArrayStride 240` for this type; \
         changing the record means recompiling every shader that indexes \
         `terrainTiles`, not just this assert."
    );
}

#[test]
fn gpu_terrain_tile_field_offsets_match_shader_contract() {
    // Matches `OpDecorate ... ArrayStride 240` + members at 0 / 32 / 64 /
    // 96 / 112 / 128 / 136 / 140 / 144 / 160 / 164 / 168 / 172 / 204 / 208 /
    // 212 / 216 / 220 / 224 / 228 / 232 / 236 in the shipped triangle.frag.spv.
    assert_eq!(offset_of!(GpuTerrainTile, layer_diffuse_index), 0);
    assert_eq!(offset_of!(GpuTerrainTile, layer_normal_index), 32);
    assert_eq!(offset_of!(GpuTerrainTile, layer_specular_index), 64);
    // The two vec4 rows have to sit on their std430 16-byte boundaries, or
    // GLSL reads the affinity table shifted by one lane — which yields
    // plausible density numbers over the wrong layers, not a crash.
    assert_eq!(offset_of!(GpuTerrainTile, cover_affinity0), 96);
    assert_eq!(offset_of!(GpuTerrainTile, cover_affinity1), 112);
    assert_eq!(offset_of!(GpuTerrainTile, cell_origin_xz), 128);
    assert_eq!(offset_of!(GpuTerrainTile, water_y), 136);
    assert_eq!(offset_of!(GpuTerrainTile, canopy_height), 140);
    assert_eq!(offset_of!(GpuTerrainTile, groundcover_detail_atlas), 144);
    // #4903 — the base affinity follows the atlas uvec4; #4907 — the BTXT
    // base diffuse handle rides at 164, and the named tail pads round the
    // record out to the std430 stride.
    assert_eq!(offset_of!(GpuTerrainTile, base_cover_affinity), 160);
    assert_eq!(offset_of!(GpuTerrainTile, base_diffuse_index), 164);
    // #6195 — the height handles follow, appended so nothing above moved.
    assert_eq!(offset_of!(GpuTerrainTile, base_height_index), 168);
    assert_eq!(offset_of!(GpuTerrainTile, layer_height_index), 172);
    assert_eq!(offset_of!(GpuTerrainTile, height_blend_band), 204);
    // #6197 — the terrain parallax settings follow the band.
    assert_eq!(offset_of!(GpuTerrainTile, parallax_depth), 208);
    assert_eq!(offset_of!(GpuTerrainTile, parallax_fade_start), 212);
    assert_eq!(offset_of!(GpuTerrainTile, parallax_fade_end), 216);
    assert_eq!(offset_of!(GpuTerrainTile, lod_soften_end), 220);
    // #7376 — TSD-4.3's patch-geometry lanes sit at the tail (224 -> 240 B). They were held only
    // by the 22-name order check and the size, so a swap that kept both would not have failed.
    assert_eq!(offset_of!(GpuTerrainTile, patch_amplitude), 224);
    assert_eq!(offset_of!(GpuTerrainTile, patch_fade_start), 228);
    assert_eq!(offset_of!(GpuTerrainTile, patch_fade_end), 232);
    assert_eq!(offset_of!(GpuTerrainTile, patch_parallax), 236);
}

/// #7390, #7486 — tie the current stride and the cited layout test to the actual Rust type.
#[test]
fn comments_name_the_tile_size_test_by_its_live_size() {
    let live = size_of::<GpuTerrainTile>();
    assert_eq!(live, 240, "update the sites below with the size");
    let name = format!("gpu_terrain_tile_is_{live}_bytes");
    // A reference, not a scan: this fails to compile if the test is renamed again, so the
    // name every comment points at keeps existing.
    let _: fn() = gpu_terrain_tile_is_240_bytes;
    for (file, text, stride) in [
        ("shaders/include/terrain_tile.glsl", include_str!("../../../shaders/include/terrain_tile.glsl"), None),
        ("scene_buffer/upload.rs", include_str!("upload.rs"), None),
        ("scene_buffer/gpu_types.rs", include_str!("gpu_types.rs"), Some(format!("{live} B std430 stride"))),
        (
            "shaders/include/terrain_sample.glsl",
            include_str!("../../../shaders/include/terrain_sample.glsl"),
            Some(format!("`GpuTerrainTile` ({live} B,")),
        ),
        (
            "docs/engine/exal-groundcover.md",
            include_str!("../../../../../docs/engine/exal-groundcover.md"),
            Some(format!("stride is {live} B")),
        ),
    ] {
        if let Some(stride) = stride {
            assert!(text.contains(&stride), "{file} must describe the current tile stride ({live} B)");
        }
        assert!(text.contains(&name), "{file} must cite the live layout test `{name}`");
        for (at, _) in text.match_indices("gpu_terrain_tile_is_") {
            let mention = &text[at..];
            let end = mention.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(mention.len());
            assert_eq!(
                &mention[..end],
                name,
                "{file} names a tile-size test that is not `{name}` — the record is {live} B (#7390)"
            );
        }
    }
}

/// The shipped SPIR-V is the contract's other half. A Rust-side layout change
/// that never reached a `glslangValidator` run would pass every assertion
/// above and still read the tile array at the old stride on the GPU. Every
/// shader that indexes `terrainTiles` carries its own copy of the stride (#7376),
/// so each one is checked, not only the main fragment shader.
#[test]
fn every_shipped_shader_reading_the_tile_array_carries_the_terrain_tile_stride() {
    let shaders: [(&str, &[u8]); 5] = [
        ("triangle.frag.spv", include_bytes!("../../../shaders/triangle.frag.spv")),
        ("triangle_early.frag.spv", include_bytes!("../../../shaders/triangle_early.frag.spv")),
        ("groundcover_blade.frag.spv", include_bytes!("../../../shaders/groundcover_blade.frag.spv")),
        ("water.frag.spv", include_bytes!("../../../shaders/water.frag.spv")),
        ("terrain_patch.comp.spv", include_bytes!("../../../shaders/terrain_patch.comp.spv")),
    ];
    for (name, spv) in shaders {
        // ArrayStride is `OpDecorate <id> ArrayStride <n>`: opcode 71, decoration
        // 6. Scan the word stream for any array decorated with the stride rather
        // than parsing the module — the point is only that the current stride is
        // present, and the old one is not still describing this array.
        let words: Vec<u32> = spv
            .as_chunks::<4>().0.iter()
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
            .collect();
        let mut strides = Vec::new();
        let mut i = 5; // skip the 5-word header
        while i < words.len() {
            let len = (words[i] >> 16) as usize;
            let op = words[i] & 0xFFFF;
            if len == 0 {
                break;
            }
            if op == 71 && len == 4 && words[i + 2] == 6 {
                strides.push(words[i + 3]);
            }
            i += len;
        }
        assert!(
            strides.contains(&(size_of::<GpuTerrainTile>() as u32)),
            "no ArrayStride {} in the shipped {name} — recompile it after changing \
             GpuTerrainTile (TSD-4.3's patch-geometry lanes grew the record 224 -> 240). \
             Found: {strides:?}",
            size_of::<GpuTerrainTile>()
        );
    }
}

/// #3990 — the byte view `upload_instances` and `hash_instance_slice` take is
/// only sound while the struct has no implicit padding, and the three `u64`s
/// added by #2219 / #3231 are the only way padding could enter it: they raise
/// the alignment to 8, so a `u32` landing immediately before one at an odd
/// 4-byte offset would make the compiler insert four uninitialised bytes.
///
/// `gpu_instance_is_160_bytes_std430_compatible` would catch the resulting size
/// change, but nothing would say *why* — and the failure that matters is not
/// the size, it is that the byte view now contains uninitialised bytes (UB in
/// the upload copy and in the dirty-gate hash, and garbage in whichever std430
/// lane the padding lands). This pins the positional argument the
/// `unsafe impl NoUninit for GpuInstance` rests on, so the argument breaks
/// rather than the comment going quietly stale the way the old prose did.
#[test]
fn the_u64_fields_cannot_introduce_implicit_padding() {
    for (name, offset) in [
        (
            "skinned_vertex_address",
            offset_of!(GpuInstance, skinned_vertex_address),
        ),
        (
            "morph_delta_address",
            offset_of!(GpuInstance, morph_delta_address),
        ),
        (
            "morph_weight_address",
            offset_of!(GpuInstance, morph_weight_address),
        ),
    ] {
        assert_eq!(
            offset % 8,
            0,
            "{name} sits at offset {offset}, which is not 8-aligned — the \
             compiler has inserted implicit padding before it (#3990)"
        );
    }
    // The declared fields must tile the struct with nothing left over: the
    // last field ends exactly at the struct's size, and the size is a
    // multiple of the 8-byte alignment so the ARRAY stride needs no tail
    // padding either (the upload writes `count` contiguous instances).
    assert_eq!(
        offset_of!(GpuInstance, _reserved2c) + size_of::<u32>(),
        size_of::<GpuInstance>()
    );
    assert_eq!(align_of::<GpuInstance>(), 8);
    assert_eq!(size_of::<GpuInstance>() % align_of::<GpuInstance>(), 0);
}

/// The two most churn-prone GPU structs in the workspace must carry the
/// type-level no-uninit guard rather than a prose one, and their uploads must
/// go through the bound that enforces it (#3990 / #3761).
#[test]
fn the_churn_prone_gpu_structs_upload_through_the_nouninit_bound() {
    // Compile-time half: these calls do not typecheck without the impls.
    fn requires_no_uninit<T: crate::vulkan::buffer::NoUninit>() {}
    requires_no_uninit::<GpuInstance>();
    requires_no_uninit::<crate::vulkan::material::GpuMaterial>();

    // Call-site half: prose can be right and still leave the hazard one field
    // insertion away, which is what #3761 was added to remove.
    let src = include_str!("upload.rs");
    for call in [
        "self.instance_buffers[frame_index].write_mapped(device, &instances[..count])?;",
        "self.material_buffers[frame_index].write_mapped(device, &materials[..count])?;",
    ] {
        assert!(
            src.contains(call),
            "expected `{call}` — a hand-rolled copy_nonoverlapping here would \
             argue the no-uninit invariant in a comment again (#3990)"
        );
    }
}
