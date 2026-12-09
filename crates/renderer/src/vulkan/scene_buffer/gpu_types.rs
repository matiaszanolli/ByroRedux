//! `#[repr(C)]` types uploaded to the per-frame scene SSBOs.
//!
//! `GpuInstance`, `GpuLight`, `GpuCamera`, `GpuTerrainTile` + their `Default`
//! impls. Byte layout is shader-contract-critical — see the layout tests in
//! [`super::gpu_instance_layout_tests`].

use crate::vulkan::buffer::NoUninit;

use super::constants::TERRAIN_SPLAT_LAYERS;

/// Per-tile terrain data with a 240 B std430 stride, pinned by `gpu_terrain_tile_is_240_bytes`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuTerrainTile {
    /// Bindless diffuse indices for LAND overlay layers 0-7.
    pub layer_diffuse_index: [u32; TERRAIN_SPLAT_LAYERS],
    /// Tangent-space normal maps paired with [`Self::layer_diffuse_index`].
    /// Zero means the layer contributes geometry normal only.
    pub layer_normal_index: [u32; TERRAIN_SPLAT_LAYERS],
    /// Specular-colour maps paired with [`Self::layer_diffuse_index`].
    /// Zero means the layer keeps the material's scalar specular colour.
    pub layer_specular_index: [u32; TERRAIN_SPLAT_LAYERS],
    // ── EXAL ground cover, §12.5's terrain receiver (#4057) ──────────────
    //
    // §12.5 has two receivers and one term: grass shadowing the *ground* is
    // the shadow anyone actually notices, and it needs `d_ground` evaluated
    // at the terrain fragment. Everything the density field wants is already
    // reachable from `triangle.frag` — splat weights arrive as interpolated
    // vertex attributes, the terrain normal is the shading geometry normal,
    // and the global vertex SSBO is bound for the height stencil — *except*
    // the four per-cell values below, which no existing GPU record carried.
    //
    // They ride this record rather than a new SSBO because that is exactly
    // what this record is: per-LAND-tile data indexed by the tile slot
    // `GpuInstance.flags`'s top 16 bits already carry. A parallel array
    // indexed the same way would be a second thing to keep in step with the
    // first, and a new descriptor binding to keep in step with both.
    /// `cover_affinity` for LAND splat layers 0-3 and 4-7, in the same layer
    /// order the vertex splat lanes use. Mirrors `GroundCoverCell`'s pair.
    pub cover_affinity0: [f32; 4],
    pub cover_affinity1: [f32; 4],
    /// Y-up world XZ of this tile's (row 0, col 0) vertex — the origin the
    /// terrain-attribute sampler inverts the grid mapping against.
    pub cell_origin_xz: [f32; 2],
    /// Y-up water-plane height, or `NO_WATER_HEIGHT`. The sentinel is
    /// load-bearing: §3's moisture term must resolve to 1.0 here, not 0.0.
    pub water_y: f32,
    /// Canopy slab thickness in world units — the palette's mean blade
    /// height (§12.5). **Zero disables the whole term for this tile**, which
    /// is what an interior, a LOD tile, or a worldspace with no resolved
    /// ground-cover palette gets, and is why no separate enable flag exists.
    pub canopy_height: f32,
    /// Bindless handle of the generated per-species ground-cover detail
    /// atlas, followed by the number of active species. Zero disables the
    /// Tier-3 terrain detail layer while the atlas has not been published.
    /// The remaining lanes keep this tail a std430 vec4.
    pub groundcover_detail_atlas: [u32; 4],
    /// The BTXT base LTEX's own `cover_affinity` (#4903) — the terrain-side
    /// density evaluations (`byroGcDensityGround` in `triangle.frag`) start
    /// their ordered mix from it, exactly like the scatter's cell record.
    pub base_cover_affinity: f32,
    /// Bindless diffuse handle of the BTXT base texture (#4907) — the
    /// colour under every splat layer, which `triangle.frag` blends and the
    /// blade's ground-colour coupling must blend identically. Zero when the
    /// base failed to resolve (the coupling then keeps the painted-layer
    /// average).
    pub base_diffuse_index: u32,
    /// Bindless handle of the BTXT base layer's height map (#6195), 0 when
    /// it has none yet. Heights are `[0, 1]`, single channel (BC4), one map
    /// per layer texture — generated from the layer's normal map or diffuse
    /// when no authored height exists, so "0" also means "still generating".
    pub base_height_index: u32,
    /// Height maps paired with [`Self::layer_diffuse_index`], same contract
    /// as [`Self::base_height_index`]. Appended at the tail so every earlier
    /// offset — and every shader that reads them — is unchanged.
    pub layer_height_index: [u32; TERRAIN_SPLAT_LAYERS],
    /// #6196 — transition band of the height-based layer blend
    /// (`byroTerrainHeightBlend`), in normalised height units; 0 disables it.
    /// A global setting, broadcast to every live tile by
    /// `VulkanContext::set_terrain_height_blend_band`, riding the slot that
    /// was the std430 tail pad at #6196 rather than growing the camera UBO.
    pub height_blend_band: f32,
    /// #6197 — near-camera terrain parallax occlusion, three more global
    /// settings broadcast like the band above by
    /// `VulkanContext::set_terrain_parallax`. `parallax_depth` is the relief
    /// amplitude in **world units** (the host converts the metre setting
    /// through `BETHESDA_UNITS_PER_METER`, once, there); 0 disables the
    /// effect. It fades to plain shading between `parallax_fade_start` and
    /// `parallax_fade_end` world units from the camera. #6197 added these
    /// three lanes and a named pad, which gave the record a 224 B stride
    /// before the patch-geometry lanes were added.
    pub parallax_depth: f32,
    pub parallax_fade_start: f32,
    pub parallax_fade_end: f32,
    /// Camera distance, in world units, at which the full-detail terrain is
    /// fully softened toward the distant-LOD look (`triangle.frag` widens the
    /// splat albedo's sampling gradients, so far ground samples blurrier mips);
    /// it starts at half of it. 0 disables the softening. A global setting
    /// broadcast like the band above by
    /// `VulkanContext::set_terrain_lod_soften_end`, reusing the named pad.
    pub lod_soften_end: f32,
    /// TSD-4.3 (design §3.6) — the displacement patches' geometry, broadcast to every live tile by
    /// `VulkanContext::set_terrain_patch_frame` from the frame's `TerrainPatchParams`: the amplitude
    /// (world units) and the camera distances over which it fades, so a patch draw's parallax march
    /// covers only the relief its vertices do not. `patch_parallax` is 1.0 to keep that march on patch
    /// draws and 0.0 for `terrain.patches parallax off`. Appended at the tail: stride 224 → 240.
    pub patch_amplitude: f32,
    pub patch_fade_start: f32,
    pub patch_fade_end: f32,
    pub patch_parallax: f32,
}

impl GpuTerrainTile {
    /// Every texture reference owned by this tile. The cell-unload path uses
    /// this exhaustive iterator to release the same diffuse/normal/specular
    /// acquisitions that terrain spawning retained, and the height maps
    /// patched in as they finish generating (#6195).
    pub fn texture_indices(&self) -> impl Iterator<Item = u32> + '_ {
        self.layer_diffuse_index
            .iter()
            .chain(self.layer_normal_index.iter())
            .chain(self.layer_specular_index.iter())
            .chain(std::iter::once(&self.base_height_index))
            .chain(self.layer_height_index.iter())
            .copied()
    }
}

/// Previous rigid-instance transform, aligned one-for-one with the current
/// frame's [`GpuInstance`] array. Kept in a vertex-only SSBO so adding motion
/// history does not inflate the hot instance record read by fragment and ray
/// hit paths.
pub type GpuPreviousModel = [[f32; 4]; 4];

/// Per-instance data uploaded to the instance SSBO each frame.
///
/// The vertex shader reads `instances[gl_InstanceIndex]` instead of push
/// constants, enabling instanced drawing: consecutive draws with the same
/// mesh + pipeline can be batched into a single `cmd_draw_indexed` call.
///
/// **CRITICAL**: All fields use scalar types (f32/u32) or vec4-equivalent
/// `[f32; 4]` — NEVER `[f32; 3]`. In std430 layout, a vec3 is aligned to
/// 16 bytes (same as vec4), which would silently mismatch a tightly-packed
/// `#[repr(C)]` Rust struct where `[f32; 3]` is only 12 bytes.
///
/// **Shader Struct Sync**: the one GLSL declaration is
/// `shaders/include/gpu_instance.glsl`, included by every shader that reads or
/// writes instances. When you add, remove, or reorder a field here, update it to
/// match and recompile the shaders that include it:
/// `gpu_instance_glsl_field_order_matches_rust_struct` (#2748 /
/// REN-D3-2026-08-12-01, in `shader_contract_tests.rs`) parses its field list and
/// asserts it's in the same order as this struct's field declarations.
/// `gpu_instance_glsl_names_expected_fields` is an older, narrower complementary
/// check for a few specific stale/required field names.
///
/// Layout: 160 bytes per instance, 16-byte aligned (10×16). R1 Phase 6
/// collapsed the per-material fields (texture indices, PBR scalars,
/// alpha state, Skyrim+ shader-variant payloads, BSEffect falloff,
/// BGSM UV transform, NiMaterialProperty diffuse/ambient, ~30 fields
/// total) onto a separate per-frame `MaterialTable` SSBO indexed by
/// `material_id`; the fragment shader reads them via
/// `materials[gpuInstance.material_id]`. What remains here is
/// strictly per-DRAW data: the model matrix, mesh refs, the
/// caustic-source `avg_albedo` (still consumed by `caustic_splat.comp`
/// off its own descriptor set), `flags` (mixed per-instance bits +
/// terrain tile slot), the `material_id` indirection, (#2219) the
/// skinned-vertex-buffer GPU address for deformed-pose RT hit-normal
/// reconstruction, and (#3231) the morph-target delta/weight buffer
/// addresses for GPU morph-target blending.
///
/// **Layout history** (every step preserves earlier offsets):
///   - 192 → 224 (#492, UV + material_alpha)
///   - 224 → 320 (#562, Skyrim+ BSLightingShaderProperty variants)
///   - 320 → 352 (#221, NiMaterialProperty diffuse + ambient)
///   - 352 → 384 (#620, BSEffectShaderProperty falloff cone)
///   - 384 → 400 (R1 Phase 3, `material_id` slot)
///   - 400 → 112 (R1 Phase 6, drop the migrated per-material fields)
///   - 112 → 128 (#2219, `skinned_vertex_address` + reserved padding)
///   - 128 → 160 (#3231, `morph_delta_address` + `morph_weight_address`
///     + `morph_target_count` + reserved padding)
///
/// `gpu_instance_is_160_bytes_std430_compatible` asserts the invariant;
/// shader-side `GpuInstance` must match.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GpuInstance {
    pub model: [[f32; 4]; 4], // 64 B, offset 0
    /// Diffuse / albedo bindless texture index. Held on the per-instance
    /// struct (not migrated to the material table) because the UI quad
    /// path appends an instance with a per-frame texture handle without
    /// going through the material table; keeping it here costs 4 B per
    /// instance and avoids a UI-specific material-intern dance.
    pub texture_index: u32, // 4 B, offset 64
    /// Bone palette base offset for skinned meshes. Per-DRAW; rigid
    /// instances set `0` (the identity slot at palette index 0).
    pub bone_offset: u32, // 4 B, offset 68
    /// Offset into the global vertex SSBO (in vertices, not bytes).
    pub vertex_offset: u32, // 4 B, offset 72
    /// Offset into the global index SSBO (in indices, not bytes).
    pub index_offset: u32, // 4 B, offset 76
    /// Vertex count for this mesh (for bounds checking).
    pub vertex_count: u32, // 4 B, offset 80
    /// Per-instance flags.
    ///   bit 0 — has non-uniform scale (needs inverse-transpose normal transform). See #273.
    ///   bit 1 — `alpha_blend` enabled (NiAlphaProperty blend bit). Used by the
    ///           fragment shader for its `isGlass`/`isWindow` classification.
    ///   bit 2 — caustic source: real refractive surface. The caustic compute
    ///           pass scatters caustic splats from every pixel whose instance
    ///           has this bit. Set by the CPU gate `draw::is_caustic_source`,
    ///           which requires `MATERIAL_KIND_GLASS` (engine-classified glass)
    ///           or Skyrim+ `MultiLayerParallax` (kind 11) with a non-zero
    ///           refraction scale. Pre-#922 fired for every alpha-blend +
    ///           low-metal draw, which over-included hair, foliage, particles,
    ///           decals and FX cards. See #321 (original) / #922 (gate tighten).
    ///   bits 3 — terrain-splat enable.
    ///   bits 16..32 — terrain tile slot (when bit 3 is set). See #470.
    pub flags: u32, // 4 B, offset 84
    /// R1 — index into the per-frame `MaterialTable` SSBO. Most
    /// per-material reads go through `materials[material_id].<field>`;
    /// Phase 6 dropped the redundant per-instance copies that used to
    /// inflate this struct from 112 B to 400 B. (112 B was the size right
    /// after that drop; #2219 later grew the struct to 128 B for the
    /// unrelated `skinned_vertex_address`, and #3231 grew it again to its
    /// current 160 B for morph-target fields — see the layout history
    /// on `GpuInstance` itself.)
    pub material_id: u32, // 4 B, offset 88
    /// Per-draw optical IOR. This occupies the former padding slot so the
    /// std430 layout size didn't change when this field was added (112 B
    /// at the time; #2219 later grew the struct to 128 B, then #3231 to
    /// its current 160 B, both for unrelated reasons — see
    /// `skinned_vertex_address` and the morph-target fields); the caustic pass consumes
    /// it without needing a duplicate material-table descriptor.
    ///
    /// Named `_pad_id0` until #2164/L-3 — live data wearing a padding
    /// name at 4 of its 5 mirror sites, which is how a "free slot at
    /// offset 92" reading survives three audits. `caustic_splat.comp`
    /// has always declared it `ior`; the other mirrors now agree.
    pub ior: f32, // 4 B, offset 92
    /// Pre-computed average albedo for GI bounce approximation.
    /// Avoids 11 divergent memory ops per GI ray hit by replacing
    /// full UV lookup + texture sample with a single SSBO read.
    /// Kept on the per-instance struct (not migrated) because
    /// `caustic_splat.comp` reads it from its own descriptor set
    /// (set 0 binding 5) and migrating that path requires adding
    /// a separate `MaterialBuffer` binding to the caustic compute
    /// pipeline — deferred to a follow-up R1 cleanup.
    pub avg_albedo_r: f32, // 4 B, offset 96
    pub avg_albedo_g: f32,    // 4 B, offset 100
    pub avg_albedo_b: f32,    // 4 B, offset 104
    /// Stable draw identity used by temporal direct-shadow reservoirs.
    /// Unlike the per-frame instance-buffer index, this follows the ECS
    /// entity when depth sorting or animated actors reorder draw commands.
    pub surface_id: u32, // 4 B, offset 108
    /// GPU virtual address of this entity's skinned-vertex output buffer
    /// (REN-2026-07-28-02 / #2219), queried via `vkGetBufferDeviceAddress`
    /// on `SkinSlot::output_buffer` at slot-allocation time. `0` for rigid
    /// instances (`bone_offset == 0`). `ray_hit.glsl`'s hit-normal helpers
    /// dereference this via `GL_EXT_buffer_reference` for skinned instances
    /// instead of reading the bind-pose global vertex SSBO, which is
    /// already-absolute-world position data with no per-vertex normal or
    /// tangent to reconstruct from except the raw triangle positions
    /// themselves — exactly what the bind-pose path already does, just
    /// pointed at the deformed buffer and skipping the (already-identity)
    /// model-matrix multiply.
    pub skinned_vertex_address: u64, // 8 B, offset 112
    /// Reserved — pads the struct back to a 16-byte-aligned std430 stride
    /// (120 → 128 after `skinned_vertex_address`). No live data.
    pub _reserved: [u32; 2], // 8 B, offset 120 → total 128 (pre-#3231)
    /// #3231 — GPU virtual address of this entity's morph-target DELTA
    /// buffer (`MorphSlot::delta_buffer`, static — uploaded once at
    /// spawn time from `ImportedMesh.morph_targets`, never re-uploaded).
    /// Layout: `target_count` groups of `vertex_count` `vec4` (xyz delta,
    /// w unused — vec3 would std430-misalign against the tightly-packed
    /// Rust upload, same rule this whole struct's doc warns about).
    /// `0` when the entity has no morph data (rigid instances, or
    /// skinned instances whose mesh carries no `NiGeomMorpherController`
    /// — the overwhelming majority).
    pub morph_delta_address: u64, // 8 B, offset 128
    /// #3231 — GPU virtual address of this entity's CURRENT morph
    /// weights (`MorphSlot::weight_buffer`, small, host-visible,
    /// re-written every frame from `AnimatedMorphWeights`). Layout:
    /// `target_count` scalar floats. `0` under the same conditions as
    /// `morph_delta_address` (both are always either both zero or both
    /// live — see `MorphSlot`).
    pub morph_weight_address: u64, // 8 B, offset 136
    /// #3231 — number of morph targets `morph_delta_address` /
    /// `morph_weight_address` carry. `0` when neither address is live.
    pub morph_target_count: u32, // 4 B, offset 144
    /// Reserved — pads the struct back to a 16-byte-aligned std430
    /// stride (148 → 160 after `morph_target_count`). No live data.
    ///
    /// **Deliberately three separate scalar `u32`s, NOT `[u32; 3]` /
    /// `uvec3`** — a `uvec3` GLSL mirror would be 16-byte-aligned under
    /// std430 (the same "vec3 padding" footgun this struct's own top
    /// doc warns about for `vec3`), silently desyncing the array
    /// stride the shader compiler computes from the one the CPU
    /// uploads with. Confirmed the hard way (#3231): this exact
    /// substitution produced a GPU device-lost hang with zero
    /// validation-layer diagnostic — every instance past the first
    /// read at the wrong offset. Three scalars avoid the rule
    /// entirely; keep it that way.
    pub _reserved2a: u32, // 4 B, offset 148
    pub _reserved2b: u32,     // 4 B, offset 152
    pub _reserved2c: u32,     // 4 B, offset 156 → total 160
                              // Struct is 160 bytes (10×16), 16-byte aligned for std430.
}

// SAFETY: `#[repr(C)]`, and every byte of the declared 160 is covered by a
// field. #3990 — this is the impl the old prose safety argument in
// `upload_instances` was standing in for, and it was wrong about the shape it
// described: since #2219 / #3231 this struct is NOT "plain f32/u32 fields".
// It carries three `u64`s, which raise its alignment to 8 and are the only
// way implicit padding could ever appear in it.
//
// The three of them are what this impl has to argue about, and the argument is
// positional: `surface_id` ends at 112, `skinned_vertex_address` starts there
// and 112 % 8 == 0; `_reserved[2]` carries 120..128 so `morph_delta_address`
// starts 8-aligned; `morph_weight_address` follows it at 136; and the trailing
// three scalar `u32`s take the struct to 160, which is a multiple of 8 so the
// array stride needs no tail padding either. `gpu_instance_field_offsets_match_
// shader_contract` pins every one of those offsets, so a field insertion that
// broke the argument breaks a test rather than this comment.
unsafe impl NoUninit for GpuInstance {}

impl Default for GpuInstance {
    fn default() -> Self {
        Self {
            model: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
            texture_index: 0,
            bone_offset: 0,
            vertex_offset: 0,
            index_offset: 0,
            vertex_count: 0,
            flags: 0,
            // #807 — slot 0 is reserved by `MaterialTable::new()` /
            // `clear()` for the neutral-lit `GpuMaterial::default()`.
            // Default-initialised instances (UI quad, debug overlays,
            // future synthetic / editor-preview meshes) safely read
            // `materials[0]` and get a sane neutral record rather than
            // aliasing whichever user material happened to intern
            // first. User-interned distinct materials start at id 1.
            material_id: 0,
            ior: 0.0,
            avg_albedo_r: 0.5,
            avg_albedo_g: 0.5,
            avg_albedo_b: 0.5,
            surface_id: 0,
            skinned_vertex_address: 0,
            _reserved: [0; 2],
            morph_delta_address: 0,
            morph_weight_address: 0,
            morph_target_count: 0,
            _reserved2a: 0,
            _reserved2b: 0,
            _reserved2c: 0,
        }
    }
}

/// GPU-side light struct (64 bytes, std430 layout).
///
/// Shader Struct Sync: the one GLSL declaration is
/// `shaders/include/gpu_light.glsl` (#1916). The trailing
/// `params` vec4 was added in lockstep with the LIGH
/// `falloff_exponent` plumb-through — pre-fix the shader applied
/// a hardcoded `1/(1 + 0.01*d)` linear attenuation that ignored
/// the LIGH-authored curve, producing visibly sharper falloff on
/// FO3/FNV/FO4 lights (smaller authored radii) than on Skyrim
/// lights (larger authored radii). See REN-LIGHT-FALLOFF-NEW-01.
///
/// #5055 — the trailing `uvec4 history_id` (ReSTIR reservoir remap
/// identity) is gone: no shader ever read it, and the remap is a
/// CPU-side job (`light_history.rs`) that now consumes a parallel
/// `[[u32; 4]]` identity slice owned by the light collector. Do not
/// re-add identity data here; carry it CPU-side beside `gpu_lights`.
///
/// ## Near-identical sibling pairs (#3575 / #3232 bug class)
///
/// Three quantities on this struct have a CPU-side sibling that looks like
/// the one a consumer wants. Every recurrence of that class so far
/// (#3575: shadow disk sized off the cull radius; #3232: position rotated,
/// direction not) has been a consumer or producer picking the wrong half.
/// Which half is canonical, and where the other one is derived:
///
/// | pair | canonical | derived | rule |
/// |---|---|---|---|
/// | influence range | `Emitter::range` (CPU) | `position_radius.w` = `range × LEGACY_LIGHT_CULL_RANGE_MULTIPLIER` | the cull radius crosses because four shaders need it as the cull-window edge; the authored range is recovered **only** as `.w / LEGACY_LIGHT_CULL_RANGE_MULTIPLIER`, never a bare literal |
/// | emitter size | `Emitter::source_radius` → `params.y` | — | anything asking "how big is the lamp" reads `params.y`. Never `position_radius.w × <small constant>` |
/// | placement | producer's `ref_rot` | `position_radius.xyz` **and** `direction_angle.xyz` | both are world-space; a producer that rotates one must rotate the other |
///
/// `direction_angle.w` (spot outer-cone **cosine**) and `color_type.rgb`
/// (radiant intensity already scaled by `dimmer × intensity`) have no
/// sibling crossing beside them — the raw half-angle and the unscaled
/// intensity stay CPU-side — so they are single-valued by construction.
///
/// Pinned by `light_boundary_contract_tests` in
/// `crates/renderer/src/vulkan/scene_buffer/shader_contract_tests.rs`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GpuLight {
    /// xyz = world position, w = radius (Bethesda units).
    pub position_radius: [f32; 4],
    /// rgb = color (0–1), w = type (0=point, 1=spot, 2=directional).
    pub color_type: [f32; 4],
    /// xyz = direction (spot/directional), w = spot outer angle cosine.
    pub direction_angle: [f32; 4],
    /// x = legacy attenuation exponent; y = finite luminous-source radius;
    /// z = explicit `VisibilityMask` bits encoded as an exact f32 integer;
    /// w = `AttenuationModel` discriminant encoded as f32.
    pub params: [f32; 4],
}

impl GpuLight {
    /// Stable frame-wide influence proxy that orders the point-light suffix
    /// of the uploaded light array (directional lights stay pinned in front).
    /// It no longer gates what GI sees — #4017 replaced the fixed-prefix GI
    /// scan with `pathHitRadiance`'s per-hit top-K — but it still decides
    /// which lights survive `upload_lights`' `MAX_LIGHTS` clamp (the
    /// lowest-scoring tail drops, deterministically) and it is the key for
    /// the re-sort after combustion field-derived lights are appended. Kept on
    /// the canonical GPU light type so authored lights and renderer-derived
    /// transported-field lights cannot grow different copies of the ordering
    /// rule.
    pub fn gi_priority_score(&self) -> f32 {
        (self.color_type[0] + self.color_type[1] + self.color_type[2]) * self.position_radius[3]
    }
}

/// One bounded selected-light visibility-ray record (144 bytes, std430).
///
/// Binding 19 exposes one record per frame-in-flight. `control.y` is the
/// atomic state word: 0=disabled, 1=armed, 2=claimed, 3=ready. The fragment
/// shader can therefore publish at most one record for the requested pixel,
/// even when overlapping alpha-blended draws cover it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct GpuSelectedRayProbe {
    /// x=generation, y=status, z=pixel x, w=pixel y.
    pub control: [u32; 4],
    /// x=selected light, y=visibility mask, z=hit instance, w=flags.
    pub ids: [u32; 4],
    /// xyz=absolute ray origin, w=tMin.
    pub origin_tmin: [f32; 4],
    /// xyz=ray direction, w=tMax.
    pub direction_tmax: [f32; 4],
    /// x=committed hit distance, yzw=averaged RGB visibility.
    pub hit_visibility: [f32; 4],
    pub light_position_radius: [f32; 4],
    pub light_color_type: [f32; 4],
    pub light_direction_angle: [f32; 4],
    pub light_params: [f32; 4],
}

// SAFETY: every field is `[f32; 4]` or `[u32; 4]` — homogeneous scalar
// arrays tile the struct's declared size with no implicit padding (#3761).
unsafe impl NoUninit for GpuSelectedRayProbe {}

impl GpuSelectedRayProbe {
    pub(crate) const STATUS_DISABLED: u32 = 0;
    pub(crate) const STATUS_ARMED: u32 = 1;
    pub(crate) const STATUS_READY: u32 = 3;
    pub(crate) const INVALID_INDEX: u32 = u32::MAX;
    pub(crate) const FLAG_RAY_VALID: u32 = 1;

    pub(crate) fn armed(generation: u32, pixel: [u32; 2]) -> Self {
        Self {
            control: [generation, Self::STATUS_ARMED, pixel[0], pixel[1]],
            ids: [Self::INVALID_INDEX, 0, Self::INVALID_INDEX, 0],
            hit_visibility: [f32::INFINITY, -1.0, -1.0, -1.0],
            ..Self::default()
        }
    }
}

/// One interior sky opening for the main pass's GI escape (M-LIGHT
/// RLT-IBL-006, set 1 / binding 27, `SkyAperturePlane` in
/// `include/bindings.glsl`): the aperture's source plane, its local +Z the
/// plane normal. 48 B, std430.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuSkyAperturePlane {
    /// xyz = plane centre relative to the render origin; w = 0.
    pub center: [f32; 4],
    /// xy = half extents in the plane; zw = 0.
    pub half_extents: [f32; 4],
    /// World-to-aperture rotation (x, y, z, w).
    pub inverse_rotation: [f32; 4],
}

// SAFETY: three `[f32; 4]` lanes, no padding.
unsafe impl crate::vulkan::buffer::NoUninit for GpuSkyAperturePlane {}

/// GPU-side camera data (**384 bytes**, std140-compatible).
///
/// Layout pinned by `gpu_camera_is_384_bytes` test — three `mat4` (3×64 = 192 B) +
/// twelve trailing `vec4` (12×16 = 192 B: position, flags, screen, fog, jitter,
/// sky_tint, sun_direction, dof_params, render_origin, render_debug,
/// exterior_sky_tint, interior_sky) → 384 B. The size grew
/// 304 → 320 B with the DOF `dof_params` field and 320 → 336 B with the
/// `render_origin` field (#markarth-precision / #1492), then 336 → 352 B with
/// the structured renderer-debug control, then 352 → 368 B with the appended
/// `exterior_sky_tint` vec4 (#3323), then 368 → 384 B with the appended
/// `interior_sky` vec4 (M-LIGHT RLT-IBL-006).
/// Every
/// shader that re-declares this struct
/// MUST keep field order and field count in lockstep:
///
/// * `triangle.vert`, `triangle.frag`, `water.vert`, `water.frag`
///   (set 1, binding 1).
/// * `cluster_cull.comp` (set 0, binding 1).
/// * `caustic_splat.comp` (set 0, binding 4).
///
/// See [`feedback_shader_struct_sync`] for the broader policy and
/// #1028 / R-D6-01 for the audit that caught `triangle.vert` /
/// `cluster_cull.comp` / `caustic_splat.comp` lagging behind the
/// `sky_tint` addition.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GpuCamera {
    /// Combined view-projection matrix (column-major).
    pub view_proj: [[f32; 4]; 4],
    /// Previous frame's view-projection matrix (column-major). Used by the
    /// vertex shader to compute screen-space motion vectors: projecting a
    /// vertex's current world position through both matrices gives the
    /// screen motion that downstream temporal filters (SVGF, TAA) need.
    /// On the very first frame, this equals `view_proj` so motion is zero.
    pub prev_view_proj: [[f32; 4]; 4],
    /// Precomputed `inverse(viewProj)` — used by cluster culling and SSAO
    /// to reconstruct world positions from depth without a per-invocation
    /// matrix inverse on the GPU.
    pub inv_view_proj: [[f32; 4]; 4],
    /// xyz = ABSOLUTE world position (raw camera position, NOT rebased by
    /// `render_origin` the way `GpuInstance.model` translations are — see
    /// `triangle.frag`'s "`cameraPos.xyz` is ABSOLUTE" comment near its
    /// `ssao_cam_rel` rebase, #2756); w = frame counter (for temporal
    /// jitter seed).
    pub position: [f32; 4],
    /// x = RT enabled (1.0), y/z/w = ambient light color (RGB).
    pub flags: [f32; 4],
    /// x = screen width, y = screen height, z = fog near, w = fog far.
    pub screen: [f32; 4],
    /// xyz = fog color (RGB 0-1), w = fog enabled (1.0 = yes).
    pub fog: [f32; 4],
    /// xy = sub-pixel projection jitter in NDC space (Halton 2,3 sequence),
    /// applied to `gl_Position.xy` AFTER motion-vector clip positions are
    /// captured so reprojection remains jitter-free.
    ///
    /// z = `bitcast<f32>(render_debug_flags)` — fragment-shader debug-
    /// bypass bitmask, read via `floatBitsToUint(jitter.z)`.
    ///
    /// w = `is_exterior` flag (1.0 = exterior cell with TOD-driven
    /// SkyParamsRes, 0.0 = interior cell or no exterior load yet —
    /// the `SkyParams::default()` path returns clear-noon-blue zenith
    /// which would otherwise bleed into interior glass via the half-
    /// sky reflection / refraction miss blend in `triangle.frag`).
    /// See #1125 / REN-D9-NEW-01.
    pub jitter: [f32; 4],
    /// xyz = active TOD/weather zenith colour in linear RGB (mirrors
    /// `CompositeParams.sky_zenith.xyz`); w = sun angular radius (rad,
    /// half-angle of the directional-light disk used for PCSS-lite
    /// shadow jitter in `triangle.frag` — see #1023 / REN-D20-NEW-01).
    /// Sourced from the same `SkyParams.zenith_color` /
    /// `sun_angular_radius` that drives `compute_sky` so the
    /// triangle.frag window-portal escape transmits a sky tint
    /// matching whatever the composite pass paints behind the world.
    /// Pre-#925 the window-portal site hardcoded `vec3(0.6, 0.75, 1.0)`
    /// (clear-noon blue), so interior cells with windows looked midday
    /// regardless of TOD / weather. See audit REN-D15-NEW-03.
    pub sky_tint: [f32; 4],
    /// xyz = sun direction (unit vector, world space, pointing FROM
    /// the sun TOWARD the scene — i.e. the direction sunlight travels).
    /// w = sun intensity multiplier (1.0 = full daylight, 0.0 = no sun
    /// contribution; matches `SkyParams.sun_intensity` magnitude
    /// authored per-WTHR record).
    ///
    /// Plumbed through every shader declaring `CameraUBO` because the
    /// water-caustic synthesis in `water.frag` (#1210) casts a shadow
    /// ray toward the sun and refracts when unobstructed. Other shaders
    /// don't consume the field today, but the shader-struct-sync
    /// invariant (`feedback_shader_struct_sync.md`) requires the
    /// declaration shape to match across triangle.frag/.vert +
    /// cluster_cull.comp + caustic_splat.comp + water.frag.
    pub sun_direction: [f32; 4],
    /// x = aperture half-radius (0.0 = pinhole, world units), y = focal
    /// distance (world units), z = `light_atten_knee` — the #1451
    /// point/spot attenuation knee fraction, live-tunable via the
    /// `light.atten` console command and read by
    /// `include/lighting.glsl`'s `kneeFrac` — w = history mode (#4942):
    /// `0.0` moving, `1.0` parked, `2.0` parked + scene-static, `3.0`
    /// parked + light-rig geometry static under intensity flicker
    /// (#5369), from `restir_history_mode`. `triangle.frag` reads it as
    /// `> 0.5` (advance the GI seed every frame) and `> 1.5` (the long
    /// ReSTIR direct-light EMA); a reader keyed on `== 1.0` would miss
    /// the scene-static parked states. Both `z` and `w` are live, NOT reserved —
    /// see #2750 / REN-D3-2026-08-12-02 (this doc previously said
    /// `zw = reserved (0)`, which invited a future author to repurpose a
    /// lane two consumers already depend on). Written in
    /// `vulkan/context/assemble_camera_and_lights.rs`; the GLSL member list
    /// (`include/camera_ubo_members.glsl`) must carry this same comment.
    pub dof_params: [f32; 4],
    /// **Camera-relative render origin** (#markarth-precision). xyz = the
    /// world-space origin all GPU clip-space math is performed relative to;
    /// w = FSR history-reset-pending diagnostic bit (zero on the TAA path).
    /// The same field name is separately
    /// overloaded in `VolumetricsParams::render_origin` (`volumetrics.rs`),
    /// where w packs open-sky permission (read by `volumetrics_inject.comp`) — a
    /// distinct struct with its own layout, not a shared UBO slot. Don't
    /// assume `GpuCamera`'s w is free to repurpose without checking that
    /// sibling struct too (#1928 / REN-D10-01).
    ///
    /// To survive large worldspace offsets (e.g. MarkarthWorld
    /// at world X ≈ −176 000, where f32 carries only ~0.015-unit precision),
    /// `view_proj` / `prev_view_proj` / `inv_view_proj` are built with the
    /// camera at `cam − render_origin`, and `GpuInstance.model` translations
    /// are pre-rebased by `render_origin` on the CPU. The vertex shader
    /// therefore transforms vertices near the origin (full f32 precision)
    /// and reconstructs the ABSOLUTE world position as
    /// `worldPos_rel + render_origin` for lighting / RT / fog (which tolerate
    /// the residual ~0.015 uniform shift). `render_origin` is snapped to the
    /// cell grid ([`RENDER_ORIGIN_SNAP`](super::constants::RENDER_ORIGIN_SNAP))
    /// so it is stable between cell crossings; on a crossing the uploaded
    /// `prev_view_proj` is origin-corrected (`prev_vp · translation(O₂ − O₁)`,
    /// #1489) so motion vectors stay valid — temporal history is NOT reset.
    ///
    /// Consumers (#1492, corrected #2753 / REN-D10-03): every `CameraUBO`
    /// block carries the field through the shared member list; the ones that
    /// USE it are `triangle.vert` (subtracts it when building the pre-rebased
    /// model matrix — since #1496 it no longer reconstructs absolute
    /// position itself, only emits `fragWorldPosRel`), `triangle.frag`
    /// (now the busiest consumer: absolute `fragWorldPos = fragWorldPosRel
    /// + renderOrigin`, the `camRel` soft-particle depth rebase, and
    /// `renderOrigin.w` as the FSR history-reset-pending diagnostic bit),
    /// `water.vert` (absolute `vWorldPos`), `cluster_cull.comp` +
    /// `caustic_splat.comp` (absolute reconstruction), and `water.frag` /
    /// `caustic_splat.comp` again on the deposit re-projection side
    /// (#1488). `ssao.comp` and `composite.frag` do NOT declare
    /// `CameraUBO` at all — they take their own param blocks and stay
    /// fully origin-relative (the CPU supplies the camera position minus
    /// `render_origin`); `volumetrics_inject.comp` receives the origin via
    /// `VolumetricsParams`.
    pub render_origin: [f32; 4],
    /// x = [`RenderDebugMode`](crate::vulkan::render_debug::RenderDebugMode)
    /// shader discriminant; y = optional `f32::to_bits` RT-LOD scale;
    /// z = diagnostic bits: 0 = LOD-counter enable, 1 = bounded-path
    /// luminance clamp off (`--rt-test-no-gi-clamp`, M-LIGHT RLT-GI-006),
    /// 2 = ReSTIR reservoir `W` clamp off (`--rt-test-no-reservoir-clamp`,
    /// RLT-SHD-005), 3 = the frame's static draws include a daylight-backdrop
    /// surface, so the architectural-glass pane ray has something to find (#7963);
    /// w = packed weather surface
    /// (low 16 bits wetness, high 16 bits snow coverage). Kept separate from `jitter.z` so
    /// named mutually-exclusive views do not consume or reinterpret the
    /// orthogonal legacy feature-ablation bitmask.
    pub render_debug: [u32; 4],
    /// xyz = the **exterior** TOD/weather zenith colour in linear RGB;
    /// w = sky-cubemap ready flag — 1.0 when the `SkyCubePipeline` exists,
    /// else 0.0 — and it gates every `skyCube` read: set 1 / binding 20 is
    /// `PARTIALLY_BOUND` and never written when the bake fails to
    /// initialise, so an ungated read samples undefined data. **Not a free
    /// slot** (#4299).
    ///
    /// #3323 — deliberately NOT the same lane as [`Self::sky_tint`].
    /// `build_sky_params` returns `SkyParams::default()` on any interior
    /// cell, on purpose: #1199 / #2226 established that an interior must
    /// never read a stale exterior `SkyParamsRes`, because the TOD sky /
    /// sun / cloud set leaking into interior lighting is a real bug that
    /// a sealed roof only hides. So `sky_tint.rgb` is the hardcoded
    /// `SkyParams::default().zenith_color` — clear-noon blue — for every
    /// interior frame.
    ///
    /// The window-portal escape branch in `triangle.frag` is the one
    /// consumer for which that is wrong rather than right: a ray that
    /// escapes the cell genuinely *does* see the outdoor sky, so
    /// transmitting noon-blue at 03:00 defeats the exact TOD cross-fade
    /// #925 was written for, on the exact cells (Vault 21/34/22, the Novac
    /// motel rooms) it named. This lane exists so that one branch can read
    /// the live exterior sky without widening the interior bypass — which
    /// is what #2226 removed and must not come back.
    ///
    /// Populated on interiors from the canonical outdoor `SkyParamsRes`,
    /// which every cell boot now carries, including a direct `--cell`
    /// interior boot (`0572bfd5a`, #4902: there is no "no exterior loaded
    /// yet" state and no render-time fallback). Only a non-cell harness with
    /// no `SkyParamsRes` still uploads `SkyParams::default()`'s colour. Since
    /// the SKYAL bake, the portal escape samples the outdoor sky cube along
    /// the view ray (#4950) and reads this `.rgb` only as the fallback when
    /// the cube is not live (`.w`).
    pub exterior_sky_tint: [f32; 4],
    /// M-LIGHT RLT-IBL-006: x = the interior's sky mode, the same value the
    /// composite packs into `sky_lower.w` (`interior_sky_mode`: 0 none,
    /// 1 Show Sky, 2 an outdoor palette seen through marked apertures, none in a sealed room); yzw = 0. A GI path that escapes the
    /// TLAS in a Show Sky interior, or through one of the aperture planes at
    /// set 1 / binding 27 in a bounded one, reads the portal sky instead of
    /// the authored ambient (`pathEnvironmentRadiance`, `include/lighting.glsl`).
    pub interior_sky: [f32; 4],
}

impl Default for GpuCamera {
    fn default() -> Self {
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        Self {
            view_proj: identity,
            prev_view_proj: identity,
            inv_view_proj: identity,
            position: [0.0; 4],
            flags: [0.0; 4],
            screen: [1280.0, 720.0, 0.0, 0.0],
            fog: [0.0, 0.0, 0.0, 0.0],
            jitter: [0.0, 0.0, 0.0, 0.0],
            // Default to the pre-#925 hardcoded sky so unbootstrapped
            // frames (engine just opened, sky_params not yet computed)
            // render windows the same way they always have.
            // w = sun_angular_radius (rad); default matches the
            // pre-#1023 triangle.frag hardcoded const (0.020 ≈ 1.15°).
            sky_tint: [0.6, 0.75, 1.0, 0.020],
            // #1210 — default sun pointing roughly downward (-Y) with
            // intensity zero so unbootstrapped frames produce no
            // caustic contribution (water.frag's gate is on intensity
            // > 0, see Phase D below).
            sun_direction: [0.0, -1.0, 0.0, 0.0],
            dof_params: [0.0; 4],
            // Identity origin: unbootstrapped frames render in absolute
            // world space (rel == abs), matching pre-camera-relative behaviour.
            render_origin: [0.0; 4],
            render_debug: [crate::shader_constants::RENDER_DEBUG_LEGACY_FLAGS, 0, 0, 0],
            // Matches `SkyParams::default().zenith_color` — the value the
            // window portal already transmitted before #3323, so an
            // unbootstrapped frame is unchanged.
            exterior_sky_tint: [0.15, 0.3, 0.6, 0.0],
            // No interior sky: escaped GI keeps the authored ambient.
            interior_sky: [0.0; 4],
        }
    }
}

// SAFETY: every field is `[f32; 4]`, `[u32; 4]` (`render_debug`), or
// `[[f32; 4]; 4]` — homogeneous 16-byte-lane arrays tile the struct's
// declared size with no implicit padding (#3761, #4953).
unsafe impl NoUninit for GpuCamera {}

/// 6-axis directional ambient cube uploaded to set 1 binding 14 as a
/// UBO. Sourced from Skyrim `WTHR.DALC` records, axis-swapped to engine
/// Y-up by `byroredux/src/components.rs::DalcCubeYup::from_skyrim_zup`,
/// per-TOD lerped by `weather_system`, then assembled in
/// `context::draw_frame` and consumed by `triangle.frag::sampleDalcCube`.
/// Replaces the hand-tuned `AMBIENT_AO_FLOOR = 0.3` constant the Skyrim
/// canyon-dimness incident introduced (commit `bf40401`). See #993.
///
/// Each axis vec4 stores RGB in xyz; w is unused padding (std140 vec3
/// would round up to 16 B anyway, so a vec4 is the same cost and lets
/// the shader read with a single `.xyz` swizzle).
/// `flags.x = 1.0` when the DALC cube is authored (Skyrim cells with a
/// `WTHR.DALC`); `0.0` otherwise — the shader uses this to fall back to
/// the legacy `ambient * max(combinedAO, AMBIENT_AO_FLOOR)` path so
/// FNV / FO3 / Oblivion exterior rendering is unchanged.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct GpuDalcCube {
    /// Engine +X (east) ambient — RGB in xyz, w = pad.
    pub pos_x: [f32; 4],
    /// Engine -X (west) ambient — RGB in xyz, w = pad.
    pub neg_x: [f32; 4],
    /// Engine +Y (sky-fill / up) ambient — RGB in xyz, w = pad.
    pub pos_y: [f32; 4],
    /// Engine -Y (ground-bounce / down / cavity-fill) ambient — RGB in xyz, w = pad.
    pub neg_y: [f32; 4],
    /// Engine +Z (north after the Zup → Yup axis swap) ambient — RGB in xyz, w = pad.
    pub pos_z: [f32; 4],
    /// Engine -Z (south after the Zup → Yup axis swap) ambient — RGB in xyz, w = pad.
    pub neg_z: [f32; 4],
    /// xyz = DALC specular tint, w = fresnel_power (vanilla Skyrim ships 1.0).
    /// Reserved for future per-cell specular tint plumbing — the shader
    /// reads neither today but the field is laid out so it lands when a
    /// consumer arrives without a UBO size change.
    pub specular_fresnel: [f32; 4],
    /// x = `1.0` when an authored DALC is available (Skyrim cells); `0.0`
    /// otherwise. yzw = reserved padding to keep the struct 16-byte aligned.
    pub flags: [f32; 4],
}

impl Default for GpuDalcCube {
    fn default() -> Self {
        // All zeros + flags.x = 0 → shader falls back to the
        // AMBIENT_AO_FLOOR path. Used on the very first frame and for
        // every non-Skyrim cell.
        Self {
            pos_x: [0.0; 4],
            neg_x: [0.0; 4],
            pos_y: [0.0; 4],
            neg_y: [0.0; 4],
            pos_z: [0.0; 4],
            neg_z: [0.0; 4],
            specular_fresnel: [0.0, 0.0, 0.0, 1.0],
            flags: [0.0, 0.0, 0.0, 0.0],
        }
    }
}

// SAFETY: every field is `[f32; 4]` — homogeneous scalar arrays tile the
// struct's declared size with no implicit padding (#3761).
unsafe impl NoUninit for GpuDalcCube {}
