//! Scene-buffer sizing limits + GPU-side flag bits.
//!
//! Every `MAX_*` capacity ceiling, every `INSTANCE_FLAG_*` bit, every
//! material-kind discriminator. Owned in one file so a tunable change shows
//! up as a single diff.

use ash::vk;
use byroredux_core::ecs::components::MAX_BONES_PER_MESH;

/// Maximum lights we can upload per frame. The SSBO is pre-allocated to this size.
/// 1023 lights × 64 bytes plus the 4112-byte remap header is about 68 KiB
/// per frame. Raised from 512 after
/// the R2 integrity oracle measured 656 authored lights in Cydonia; the old
/// cap discarded 144 before cluster assignment. The non-power-of-two ceiling
/// is deliberate: ReSTIR packs the selected index into 10 bits and reserves
/// `0x3ff` (1023) as its invalid sentinel, leaving valid indices 0..=1022.
pub(super) const MAX_LIGHTS: usize = crate::shader_constants::MAX_LIGHTS;

/// LAND splat channel count (#5113) — the combined lane count of `Vertex`'s
/// two RGBA8 splat-weight words, sized identically into `GpuTerrainTile`'s
/// per-layer index arrays on both sides of the SSBO and pinned to the
/// `Vertex` fields via
/// `terrain_splat_constants_match_the_vertex_weight_lanes`.
pub(super) const TERRAIN_SPLAT_LAYERS: usize =
    crate::shader_constants::TERRAIN_SPLAT_LAYERS as usize;

/// Maximum bones we can upload per frame across all skinned meshes.
/// 196608 × 64 B ≈ 12.6 MB per bone-sized buffer. Eight such allocations
/// exist (three families × `MAX_FRAMES_IN_FLIGHT` = 2, plus the persistent
/// `bind_inverses` buffer and its first-sight staging), ≈ 100.6 MB in all;
/// the breakdown is in `docs/engine/memory-budget.md` § Scene Buffers.
/// Slot 0 is a reserved identity fallback (used by rigid vertices
/// through the sum-of-weights escape hatch and by `SkinnedMesh` bones
/// that failed to resolve). The remaining slots are assigned
/// sequentially per skinned mesh, with each mesh consuming
/// `MAX_BONES_PER_MESH` (144) slots for simplicity. That gives 1364
/// skinned-mesh slots per frame. The compute shader has an early-out
/// for unused slots (the `bone_end` tail guard in `skin_palette.comp`)
/// so unused tail headroom is free at dispatch time; only the SSBO bytes
/// are paid up-front, ≈ 1.7 % of the 6 GB VRAM target.
///
/// History of bumps (each driven by a real-content overflow):
/// - Pre-M41.0: 4096 bones (~31 meshes). Suited the no-NPC-spawn
///   baseline. FNV Prospector with M41.0 Phase 1b NPC spawn exposed
///   "rendered the first ~4 actors then dropped the rest".
/// - M41.0 → #1284-step-1: 32768 bones / 226 slots. Covered ~36 NPCs
///   at 7 skinned meshes each plus rigid scene content. FNV
///   `FreesideAtomicWrangler` (Atomic Wrangler casino, densest NPC
///   interior in FNV — Garret twins + dealers + escorts + patrons)
///   exposed 260 distinct skinned entities; 34 spilled and rendered
///   in bind pose with no RT shadows.
/// - #1284-step-1: 49152 bones / 340 slots. Picked from the static
///   estimate of ~260 entities × 1.3 headroom. Subsequently
///   under-shot the actual observed demand once the bone-palette
///   bottleneck cleared.
/// - #1284-step-2 (current): 196608 bones / 1364 slots. Sized from
///   the instrumented `overflow_attempts` counter (added to
///   `DebugStats` in the same change), which surfaced ~1040 over-cap
///   `allocate()` calls at Atomic Wrangler peak — far higher than the
///   static NPC × sub-mesh estimate suggested. NB: that counter is a
///   monotonic per-*call* spill count, not a per-frame distinct-entity
///   headcount (a stuck over-cap entity re-counts every frame, #1296),
///   so ~1040 is an upper bound on demand. 1364 sits comfortably above
///   it and gives ~4× headroom over the static estimate, covering Skyrim
///   Whiterun-Dragonsreach (5 885 entities) and FO4 Diamond City Market
///   without re-bumping.
///
/// The structural fix is variable-stride packing (size each slot by the
/// mesh's actual bone count rather than reserving `MAX_BONES_PER_MESH`),
/// which is deferred, unscheduled work tracked at #7535. This constant
/// provides the headroom in its absence. See `bone_palette` overflow path in
/// `byroredux/src/render/skinned.rs`.
pub const MAX_TOTAL_BONES: usize = 196608;

/// M29.6 — allocatable skin-slot count of the persistent bone palette:
/// `MAX_TOTAL_BONES / MAX_BONES_PER_MESH` slots of `MAX_BONES_PER_MESH`
/// bones each, minus slot 0 (the global identity matrix).
/// `floor(196608 / 144) - 1 = 1364` today. The single source of the
/// slot-pool capacity (#5583): `SkinSlotPool::new` in `main.rs`,
/// `context::SKIN_MAX_SLOTS` and the per-frame first-sight upload cap
/// below all derive from it, so a `MAX_TOTAL_BONES` /
/// `MAX_BONES_PER_MESH` change moves every one of them together.
pub const MAX_SKIN_SLOTS: usize = MAX_TOTAL_BONES / MAX_BONES_PER_MESH - 1;

/// M29.6 — maximum number of `bind_inverses` first-sight uploads
/// scheduled per frame. The HOST_VISIBLE staging buffer for these
/// uploads is sized for this many concurrent slots; if more skinned
/// entities first-appear in a single frame, the renderer caps the
/// uploads at this count and defers the excess to the next frame.
///
/// Pre-#1198 this was 16 (matching the typical heavy-cell-load count).
/// Bumped to 227 to match the then slot-pool capacity (#1198), then
/// hand-re-bumped to 1366 after the `MAX_TOTAL_BONES` bump (#1284). The
/// pre-fix cap produced a one-frame bind-pose glitch when more than 16
/// skinned NPCs first-sighted in a single frame (FO4 MedTek: 23
/// SkinnedMesh entities; FO3 Megaton REFR spill on first entry). Per
/// #1191's identity-fallback contract the deferred entities rendered in
/// bind pose for one frame, then snapped to skinned pose on frame N+1.
///
/// #5583: the hand-typed 1366 matched neither `196608 / 144` (1365) nor
/// the real pool (1364), and nothing tied it to the pool, so the
/// documented lever (bump `MAX_TOTAL_BONES`) would have left it stale.
/// It is now [`MAX_SKIN_SLOTS`] itself, so the per-frame upload cap is
/// the slot pool's capacity by construction. FNV `FreesideAtomicWrangler`
/// is the densest first-sight workload (~1040 over-cap `allocate()` calls
/// at Atomic Wrangler peak per the
/// `DebugStats::skin_pool_overflow_attempts` counter — a monotonic
/// per-call spill count, an upper bound on demand rather than a
/// per-frame distinct-entity headcount; see #1296).
///
/// Staging buffer size is
/// `MAX_SKIN_SLOTS (1364) × MAX_BONES_PER_MESH (144) × 64 B ≈ 12 MB` —
/// < 1 % of the 6 GB VRAM target.
pub const MAX_PENDING_BIND_INVERSE_UPLOADS_PER_FRAME: usize = MAX_SKIN_SLOTS;

// A cap below the pool capacity brings back the #1198 one-frame
// bind-pose glitch when every slot first-sights in one frame.
const _: () = assert!(MAX_PENDING_BIND_INVERSE_UPLOADS_PER_FRAME >= MAX_SKIN_SLOTS);

/// Maximum instances per frame — `0x40000` (262144). Sized to
/// absorb the densest observed Skyrim/FO4 city cells (Solitude,
/// Whiterun draw distance, Diamond City — ~50K REFRs combined with
/// landscape + clutter) with ~5× headroom.
///
/// `triangle.frag` writes the stable ECS-derived surface ID for opaque
/// history and `(instance_index + 1)` for alpha-blended caustic lookups
/// into the low 31 bits of the mesh_id attachment, reserving bit 31
/// ([`crate::shader_constants::MESH_ID_NO_HISTORY_BIT`]) for the
/// `ALPHA_BLEND_NO_HISTORY` flag consumed by TAA
/// and SVGF disocclusion. The encoding ceiling is therefore
/// `0x7FFFFFFF` (~2.1G) — `MAX_INSTANCES` is set well below that
/// to bound the persistent SSBO allocation, not the encoding.
/// The warn-once `log::error!` + clamp in
/// `vulkan::context::draw::draw_frame` (+ `scene_buffer::upload`) keeps
/// instances within this contract — #956/#992 replaced the prior
/// `debug_assert!`, which leaked the in-flight cmd buffer on unwind; the
/// `max_instances_stays_within_mesh_id_encoding_ceiling` test
/// (`scene_buffer.rs`) pins the encoding ceiling separately so a
/// future `MAX_INSTANCES` bump past `0x7FFFFFFF` would force a
/// follow-up format flip just like the pre-#992 `R16_UINT` → `R32_UINT`
/// step.
///
/// This is the ceiling, not the allocation. At full size the instance SSBO
/// pair would be `262144 × (160 B + 64 B) × 2 frames-in-flight = 117.5 MB`
/// (#2219 grew `GpuInstance` from 112 B to 128 B; #3231 to 160 B). Since
/// #4199 the buffers start at [`INITIAL_INSTANCE_CAPACITY`] and grow toward
/// this per slot — see [`grown_instance_capacity`].
///
/// **History**:
///  - 8192 (original sizing for pre-M41 cells).
///  - 16384 (commit `fbba53e`, May 2026): live FNV cell render
///    showed transparent-draw flicker — fire / waterfall / particle
///    billboards popping in/out with the slightest camera move.
///    Depth-sorted tail spilled past 8192; sub-pixel camera moves
///    shuffled which entries fell off the cliff.
///  - 32767 / `0x7FFF` (commit `67da5af`): live Skyrim Markarth
///    render exceeded 16384. 32767 was the maximum the `R16_UINT`
///    mesh_id path could address without wrap-collapsing to the
///    sky sentinel.
///  - 262144 / `0x40000` (#992 / REN-MESH-ID-32): flip
///    `MESH_ID_FORMAT` to `R32_UINT` + shader-side bit 15 → bit 31
///    rework. Dense Skyrim/FO4 city cells (Solitude, Whiterun
///    draw, Diamond City — ~50K REFRs) saturated the R16 ceiling
///    and silently wrap-collapsed.
pub const MAX_INSTANCES: usize = 0x40000;

/// Starting capacity of each frame-in-flight's instance and previous-model
/// SSBO (#4199).
///
/// Both used to be allocated at [`MAX_INSTANCES`] up front — 117.5 MB for the
/// pair across both slots, roughly half of every scene buffer combined —
/// for a ceiling sized with ~5× headroom over the densest city cells.
/// Measured workloads sit far below it: MedTek (FO4) renders ~13.5 K
/// instances. 64 K (65 536) covers every measured interior and exterior
/// without growing, at 29.4 MB for the pair across both slots
/// (`65536 × (160 + 64) B × 2`), and it is the working capacity #4199 itself
/// proposed. Measured on MedTek: GPU memory allocated fell by exactly the
/// computed 88.1 MB (84.0 MiB). A denser scene (Starfield's `citycydoniamainlevel` has
/// ~95 K static draws, #3540) grows past it through
/// [`grown_instance_capacity`] rather than truncating.
pub const INITIAL_INSTANCE_CAPACITY: usize = 0x10000;

// #4199 — the starting capacity must be a real saving under the ceiling, and
// both must be powers of two so doubling from one lands exactly on the other.
// Checked at compile time: a retune that breaks either fails the build.
const _: () = assert!(
    INITIAL_INSTANCE_CAPACITY.is_power_of_two()
        && MAX_INSTANCES.is_power_of_two()
        && INITIAL_INSTANCE_CAPACITY < MAX_INSTANCES,
    "INITIAL_INSTANCE_CAPACITY must be a power of two below MAX_INSTANCES"
);

/// Capacity a slot's instance buffers must have to hold `needed` instances,
/// given that they currently hold `current` (#4199).
///
/// Returns `current` unchanged when it already suffices, so the caller can
/// compare to decide whether to reallocate. Otherwise doubles until `needed`
/// fits: geometric growth means a scene that ramps up (a streaming exterior)
/// reallocates `O(log n)` times rather than once per new high-water mark.
/// Never exceeds [`MAX_INSTANCES`]; a request past it is clamped there, and
/// the upload path's existing overflow warning reports the dropped tail.
pub const fn grown_instance_capacity(current: usize, needed: usize) -> usize {
    let needed = if needed > MAX_INSTANCES {
        MAX_INSTANCES
    } else {
        needed
    };
    if needed <= current {
        return current;
    }
    let mut capacity = if current == 0 { 1 } else { current };
    while capacity < needed {
        capacity *= 2;
    }
    if capacity > MAX_INSTANCES {
        MAX_INSTANCES
    } else {
        capacity
    }
}
/// The cap `build_instance_map` must be given for a frame slot whose instance
/// SSBO holds `capacity` entries (#4833). The TLAS's `instance_custom_index`
/// values are read straight back as indices into that buffer by every RT hit
/// shader, unbounded, so the map may name no slot at or past what the buffer
/// actually holds — whatever [`MAX_INSTANCES`] would allow. Since #4199 the
/// buffer starts at [`INITIAL_INSTANCE_CAPACITY`] and a grow can fail, so the
/// two differ.
///
/// `capacity` never exceeds [`MAX_INSTANCES`] today ([`grown_instance_capacity`]
/// clamps it), so the second bound is a belt against a future growth policy
/// rather than a live one. A function rather than an inline `min` so the rule
/// has one home and a test that runs it, instead of a source-shape check that
/// can only see that the call was made.
pub const fn instance_map_cap(capacity: usize) -> usize {
    if capacity < MAX_INSTANCES {
        capacity
    } else {
        MAX_INSTANCES
    }
}

/// Compile-time guard: `instance_custom_index` in the TLAS instance struct
/// is a 24-bit field (`Packed24_8`).  If `MAX_INSTANCES` is ever bumped past
/// 2^24 the TLAS build will silently truncate SSBO indices and corrupt every
/// RT material/transform lookup.  Fail the build here so the bump author
/// knows to partition the TLAS first.  See tlas.rs + #957 / #1392.
const _: () = assert!(
    MAX_INSTANCES < (1 << 24),
    "MAX_INSTANCES exceeds the 24-bit instance_custom_index ceiling; \
     partition the TLAS or widen the encoding before raising this constant"
);

/// Maximum number of `VkDrawIndexedIndirectCommand` entries held in
/// the per-frame indirect buffer. Each entry is 20 bytes, so
/// `MAX_INSTANCES × 20 B ≈ 5.2 MB per frame × 2 frames-in-flight
/// ≈ 10.5 MB` total. Sized identically to `MAX_INSTANCES` (one
/// expression, one variable to bump) so the worst-case 1:1 mapping
/// (no per-mesh batching folds, every instance is its own indirect
/// draw) still fits — the comment used to say "must agree with
/// MAX_INSTANCES" but the two were independent literals that could
/// drift on the next bump. Real scenes with the instanced batching
/// from #272 emit a few hundred entries; the cap exists to bound
/// buffer allocation, not to throttle typical use. See #309 / #992.
///
/// The buffer is allocated at this full size at init, deliberately (#4615):
/// measured scenes peak at ~1.3 K batches, so most of it is never written, but
/// the cost is 10.5 MB of residency and no frame time. `memory-budget.md`'s
/// footnote on the indirect row has the measurements. Making it growable
/// means `should_use_indirect_draws` (#2751) and `upload_indirect_draws`'
/// overflow cap must read the live capacity instead of this constant.
pub const MAX_INDIRECT_DRAWS: usize = MAX_INSTANCES;

/// Maximum number of `GpuTerrainTile` slots held in the per-frame
/// terrain-tile SSBO. 1024 × 240 B = 240 KiB — one slot per
/// terrain-mesh entity. A 3×3 loaded-cell grid emits 9 tiles; larger
/// exterior loads stay well under the cap. Capped at 65535 by the
/// 16-bit index packed into `GpuInstance.flags` (bits 16..31). See #470.
pub const MAX_TERRAIN_TILES: usize = 1024;

/// Maximum number of unique materials per frame in the
/// [`super::super::material::MaterialTable`] SSBO. 16384 × 444 B ≈ 7.3 MB
/// per frame × MAX_FRAMES_IN_FLIGHT (2) ≈ 14.5 MB total — well inside the
/// 4 GB total VRAM budget (`feedback_vram_baseline.md`). The per-material
/// size is pinned by `gpu_material_size_is_444_bytes`; see the size-history
/// comment on `GpuMaterial` in `material.rs` for the full growth chain.
///
/// Observed unique-material counts (post-Disney-PBR; #1248-#1251 added
/// ior / subsurface / sheen / sheen_tint / anisotropic, each a fresh
/// dedup-distinguishing axis):
/// * FNV / FO3 interior cell — 50-200
/// * FNV / FO3 3×3 exterior grid — 300-600
/// * Skyrim radius-3 (7×7 = 49 cells) Riverwood — 4000+ (exceeded the
///   prior 4096 cap; SAFE-22 / #797 cap-and-warn fired)
///
/// 16384 absorbs Skyrim radius-5 + DLC content + future Starfield/FO76
/// per-segment SubIndex materials with comfortable headroom. The cap-
/// and-warn safety net at `material.rs::MaterialTable::intern_by_hash`
/// still triggers on overflow (over-cap entries share material 0); the
/// overflow counter on the table surfaces how badly we're over.
pub const MAX_MATERIALS: usize = 16384;

/// Per-frame stride for the shared ray-budget buffer (#683 / MEM-2-8).
/// Each frame's slot must start on a `minStorageBufferOffsetAlignment`
/// boundary; 256 covers every common desktop / mobile GPU
/// (NVIDIA = 16, AMD = 4, Intel = 16, mobile up to 256). The actual
/// payload is currently 80 bytes (`GpuRayBudget::WORDS` = 20 words) — the rest is alignment padding. Total buffer
/// at MAX_FRAMES_IN_FLIGHT = 2 is 512 bytes.
pub const RAY_BUDGET_STRIDE: vk::DeviceSize = 256;

/// Per-instance flag bits on [`GpuInstance::flags`].
/// Kept in lockstep with the inline comments in `draw.rs` flag assembly
/// and with the fragment shader's `flags & N` checks.
pub const INSTANCE_FLAG_NON_UNIFORM_SCALE: u32 = 1 << 0;
pub const INSTANCE_FLAG_ALPHA_BLEND: u32 = 1 << 1;
pub const INSTANCE_FLAG_CAUSTIC_SOURCE: u32 = 1 << 2;
/// Terrain splat bit — tells the fragment shader to consume the
/// per-vertex splat weights (locations 6/7) and sample the 8 layer
/// textures indexed by `GpuTerrainTile` at the tile index packed into
/// the top 16 bits of `flags`. See #470.
pub const INSTANCE_FLAG_TERRAIN_SPLAT: u32 = 1 << 3;
/// Bit offset for the terrain tile index inside `GpuInstance.flags`.
/// `(flags >> INSTANCE_TERRAIN_TILE_SHIFT) & 0xFFFF` yields the tile slot.
pub const INSTANCE_TERRAIN_TILE_SHIFT: u32 = 16;
pub const INSTANCE_TERRAIN_TILE_MASK: u32 = 0xFFFF;
/// Bit offset for the [`RenderLayer`](byroredux_core::ecs::components::RenderLayer)
/// classification inside `GpuInstance.flags`. Layer is a 2-bit value
/// (Architecture / Clutter / Actor / Decal); bits 4..5 are unused by
/// any other flag, so packing here is collision-free.
/// `(flags >> INSTANCE_RENDER_LAYER_SHIFT) & 0x3u` yields the
/// [`RenderLayer`] discriminant. Consumed by the fragment shader's
/// debug-viz branch (`DBG_VIZ_RENDER_LAYER = 0x40`).
pub const INSTANCE_RENDER_LAYER_SHIFT: u32 = 4;
pub const INSTANCE_RENDER_LAYER_MASK: u32 = 0x3;

/// **Reserved** — bit set by the M29 GPU-skinning compute pass on
/// instances whose vertex data lives at the pre-skinned offset
/// (driven by `skin_compute`) instead of the source mesh's authored
/// position. Phase 2 of skinning (RT side only) reads the per-frame
/// pre-skinned vertex slice via `bone_offset` indirection on the
/// hit path; Phase 3 (rasteriser) will gate the vertex-fetch on
/// this bit so the inline-skinning + compute-pre-skin paths can
/// coexist on the same mesh without one silently shadowing the
/// other.
///
/// Reserved here rather than at Phase 3 landing so the bit number
/// is stable across the intervening commits — content authoring
/// tools / debug overlays that already grew a `flags & 0x40` check
/// don't end up at a different bit after the reservation lands.
/// No production reader today; the flag is written as zero on
/// every draw command. See REN-D12-NEW-05 (audit 2026-05-09).
pub const INSTANCE_FLAG_PRESKINNED: u32 = 1 << 6;

/// `NiShadeProperty.flags == 0` flat-shading bit (#869). When set,
/// the fragment shader replaces the interpolated vertex normal with
/// the per-face derivative
/// `normalize(cross(dFdx(world_pos), dFdy(world_pos)))` so the mesh
/// reads as faceted. Off by default; set on a handful of Oblivion
/// architectural pieces that author NiShadeProperty.
///
/// Bit 7 sits between PRESKINNED (bit 6) and the render-layer slot
/// (bits 4..5 via [`INSTANCE_RENDER_LAYER_SHIFT`]) so no other reader
/// collides. Lives below the terrain-tile-index window (bits 16..31).
pub const INSTANCE_FLAG_FLAT_SHADING: u32 = 1 << 7;

/// Diffuse texture carries a genuine authored alpha channel
/// (BC2/BC3/BC7/RGBA, per `dds::format_has_alpha`).
/// Set CPU-side in `draw.rs` from the cached `handle_has_alpha`
/// classification — never re-derived at render time from the texture
/// encoding. When this bit is CLEAR (BC1 and other alpha-less formats),
/// `triangle.frag` pins `texColor.a` to 1.0 unless an alpha test is
/// active: a BC1 diffuse decodes as `BC1_RGBA` so its 1-bit punch-through
/// alpha reaches alpha-test cutouts (2aac5351), but on a pure-blend mesh
/// a BC1 3-colour block's index-3 texel reads `a == 0` in opaque regions
/// and would otherwise leak transparency into the discard / decalWeight /
/// finalAlpha paths. `format_has_alpha` excludes `BC1_RGBA`, so the pin
/// fires for exactly that class — restoring pre-2aac5351 behaviour while
/// authored-alpha formats (BC2/BC3/BC7/RGBA) keep their alpha. See #1653.
///
/// Bit 8 is the first slot above the FLAT_SHADING bit (7) and below the
/// terrain-tile-index window (bits 16..31), so it collides with nothing.
pub const INSTANCE_FLAG_DIFFUSE_ALPHA: u32 = 1 << 8;
/// Distant terrain/object/placement LOD block. Raster-only diagnostic state:
/// `terrain_lod` colours this blue so handoffs can be inspected in-frame.
pub const INSTANCE_FLAG_LOD_BLOCK: u32 = 1 << 9;
/// This instance moved this build: a rigid model matrix that differs from
/// its previous one, or a skinned pose marked dirty. Read on the selected
/// shadow ray's hit to keep that pixel's direct-light history short, so a
/// moving NPC no longer drops the whole screen out of the parked tail.
/// Assembled for every draw, rasterized or not: rays hit off-screen movers.
pub const INSTANCE_FLAG_MOVED_THIS_FRAME: u32 = 1 << 10;
/// TSD-4 terrain displacement patch (#7152): the draw of a patch mesh, whose
/// geometry already carries part of the relief, so `triangle.frag`'s TSD-3
/// terrain parallax march covers only the rest (design §3.6: the two must not
/// stack). Set on every patch draw; the tile's `patch_parallax` turns the march off.
/// Rasterizer-only; set from the reserved patch meshes, not the draw command.
pub const INSTANCE_FLAG_TERRAIN_PATCH: u32 = 1 << 11;

/// Engine-synthesized material kinds for [`GpuMaterial::material_kind`]
/// (moved off `GpuInstance` in R1 Phase 6, #785).
///
/// The low range (0..=19) is reserved for Skyrim+
/// `BSLightingShaderProperty.shader_type` values the NIF importer
/// forwards verbatim — `SkinTint`, `HairTint`, `EyeEnvmap`, etc.
/// (see #344). The high range (100..) is reserved for kinds the
/// engine classifies itself from heuristics against the NIF material.
///
/// A low-range value gets a named constant here when more than one place
/// has to agree on it: the CPU payload pack and `triangle.frag`'s ladder
/// read envmap, skin tint, hair tint, sparkle snow, multi-layer parallax
/// and eye envmap (#7524). The numbering is the NIF importer's canonical
/// one (`slot_role::bs_lighting`), which `byroredux` pins equal.
///
/// `MultiLayerParallax` (11) is also consulted by RT classification logic
/// (`context::draw::is_refractive_glass`,
/// `acceleration::predicates::shadow_mask_for_instance`) alongside the
/// high-range engine-classified kinds below, so it needs the same
/// single-source-of-truth treatment they get. #2770 / REN-D1-03 —
/// previously hand-copied as a local `const ... = 11` at four
/// independent sites (three Rust, one raw `11u` in triangle.frag).
pub const MATERIAL_KIND_MULTI_LAYER_PARALLAX: u32 = 11;

/// BSLightingShaderProperty type 1 — environment map. `triangle.frag`
/// takes it, beside a bound cubemap, as an explicit environment.
pub const MATERIAL_KIND_ENVMAP: u32 = 1;

/// BSLightingShaderProperty type 5 — skin tint (`skin_tint_*`).
pub const MATERIAL_KIND_SKIN_TINT: u32 = 5;

/// BSLightingShaderProperty type 6 — hair tint (`hair_tint_*`). The shader
/// multiplies albedo by the payload, so a CPU pack that gated on another
/// value would draw hair black.
pub const MATERIAL_KIND_HAIR_TINT: u32 = 6;

/// BSLightingShaderProperty type 14 — sparkle snow (`sparkle_*`).
pub const MATERIAL_KIND_SPARKLE_SNOW: u32 = 14;

/// BSLightingShaderProperty type 16 — EyeEnvmap (#5961). The packed
/// `eye_left/right_center` + `eye_cubemap_scale` fields reach
/// `triangle.frag`'s iris-centred authored-cubemap reflection, which
/// also requires an authored cubemap (`envMapIndex != 0`) and a
/// positive scale. No `discard` / depth-write path — under
/// [`MATERIAL_KIND_MAX_LIGHTING_SHADER`]'s early-test review.
pub const MATERIAL_KIND_EYE_ENVMAP: u32 = 16;

/// #5057 — the inclusive ceiling of the reviewed
/// `BSLightingShaderProperty` shader types that reach the GPU verbatim as
/// `material_kind` and only change shading (0 default lit; 1-16 env map,
/// glow, parallax variants, face/skin/hair tint, eye env — see #344). The
/// engine-classified kinds above it (100 glass, 101 effect, 102
/// no-lighting, 103 fire-refraction) stay on the late-test pipeline: 101
/// and 103 own `discard` paths in `triangle.frag`, and glass draws are
/// alpha-blend. Admitted by `DrawCommand::allows_early_fragment_tests`,
/// whose doc + source-scan pin
/// (`early_fragment_kinds_have_no_discard_or_depth_write_path` in
/// `context/types.rs`) hold the review.
pub const MATERIAL_KIND_MAX_LIGHTING_SHADER: u32 = 16;

/// `Glass` is the first such kind (#Tier C Phase 2): alpha-blend
/// material, metalness < 0.3, not a decal. The fragment shader branches
/// on this value to dispatch the RT reflection + refraction path —
/// replaces the pre-Phase-2 per-pixel `texColor.a` heuristic that
/// flickered across textures. Callers (`byroredux/src/render/`) must
/// compute the kind BEFORE populating `DrawCommand.material_kind`.
pub const MATERIAL_KIND_GLASS: u32 = 100;

/// `EffectShader` (`#706` / FX-1): Skyrim+ `BSEffectShaderProperty`
/// surface — fire flames, magic auras, glow rings, force fields, dust
/// planes, decals over emissive cones. The fragment shader branches on
/// this value to short-circuit lit shading: no scene point/spot lights,
/// no ambient, no GI bounce reads — output is `emissive_color *
/// emissive_mult * texColor.rgba`. Without this branch, fires get
/// modulated by every nearby lantern + ambient term + RT GI bounce,
/// producing rainbow-tinted flames where Bethesda authored a pure
/// orange/yellow additive surface.
///
/// Callers (`render.rs`) override the base shader_type-derived kind
/// to this value when `Material.effect_shader.is_some()`. Pre-existing
/// effect-shader data (falloff cone, greyscale palette, lighting_influence)
/// captured via #345 rides through on the same instance — the variant
/// branch in the fragment shader is the missing renderer-side dispatch
/// (SK-D3-02 follow-up).
pub const MATERIAL_KIND_EFFECT_SHADER: u32 = 101;

/// `NoLighting` (FO3/FNV `BSShaderNoLightingProperty`): fullbright /
/// unlit surface — terminal screens, computer text, neon/sign faces,
/// HUD/scope overlays, blood-splat decals. In the original engine the
/// "no lighting" shader outputs the texture (× per-vertex color)
/// **directly**: no scene point/spot/directional lights, no ambient,
/// no GI bounce, no camera-distance term. The fragment shader branches
/// on this value to emit `texColor.rgb * vertexColor` and return.
///
/// Distinct from [`MATERIAL_KIND_EFFECT_SHADER`]: that path forces
/// additive transparency (z-write off) for glows/dust planes, whereas
/// NoLighting **preserves the authored blend / depth state** — most
/// NoLighting surfaces (terminal screens, signs) are opaque and must
/// write depth. Pre-fix these surfaces went through the full lit path
/// (`material_kind = 0`) and so picked up scene lighting plus a
/// camera-distance-dependent GI term that faded at the rtLOD tier —
/// the user-reported "self-illumination dims with distance" (2026-05-27).
///
/// Set by the NIF importer's `BSShaderNoLightingProperty` branch when
/// the mesh isn't already an engine-synthesized kind.
pub const MATERIAL_KIND_NO_LIGHTING: u32 = 102;

/// `FireRefraction`: Skyrim/FO4 `BSLightingShaderProperty` carrying both
/// SLSF1 `Refraction` and `Fire_Refraction`. These meshes are heat-haze
/// distortion proxies, not lit surfaces: their diffuse slot commonly points
/// at the same tangent-space normal texture as the normal slot, so ordinary
/// shading displays that vector texture as an opaque rainbow slab.
///
/// The fragment shader uses the normal map to perturb a camera-through ray
/// and samples the scene behind the proxy. The mesh stays raster-only: it
/// must not cast shadows, receive GI hits, enter reflections, or synthesize a
/// physics collider. `GpuMaterial.ior` carries the authored
/// `refraction_strength` for this kind only; all other kinds retain its
/// canonical index-of-refraction meaning.
pub const MATERIAL_KIND_FIRE_REFRACTION: u32 = 103;

/// Cell-grid snap for the camera-relative render origin
/// (#markarth-precision). The origin all GPU clip-space math is performed
/// relative to is `floor(camera_pos / SNAP) * SNAP`, so it only moves when
/// the camera crosses a 4096-unit cell boundary; on a crossing the renderer
/// uploads an origin-corrected `prev_view_proj` so motion vectors stay
/// valid (#1489). 4096 is the Gamebryo/Creation exterior cell edge length —
/// the same grid the cell loader streams on.
///
/// Single source of truth (#1494 / REN2-09): consumed by the camera
/// assembly in the `byroredux` binary (`render::camera::assemble_camera`)
/// and by `context::draw::draw_frame`, which MUST agree on the origin for
/// the rebased per-instance models and the uploaded matrices to line up.
/// Pre-#1494 each site carried its own `4096.0` literal coupled only by a
/// comment.
///
/// #2436 / COORD-3 — this was itself a second, bare `4096.0` literal
/// coupled to the cell-loader's own `EXTERIOR_CELL_UNITS`
/// (`crates/core/src/math/coord.rs`) only by this comment, the exact
/// #1112 / TD3-202 pattern that session's literal collapse was meant to
/// eliminate — `byroredux-renderer` already depends on `byroredux-core`,
/// so there was no reason for the two to stay uncoupled. Bound directly
/// to the SoT constant instead of merely re-stating its value.
pub const RENDER_ORIGIN_SNAP: f32 = byroredux_core::math::coord::EXTERIOR_CELL_UNITS;

/// Snap a camera position to the render origin (#1494 / #1588): the single
/// source of truth for the `floor(pos / SNAP) * SNAP` expression that the
/// per-instance rebase (`context::draw::draw_frame`) and the relative
/// `view_proj` assembly (`render::camera::assemble_camera`, in the binary)
/// MUST agree on bit-for-bit. Pre-#1588 the const was unified but the
/// expression itself stayed duplicated across the crate boundary, so a
/// one-sided edit could shift geometry by up to one cell with no
/// compile-time guard.
#[inline]
pub fn snap_render_origin(camera_pos: byroredux_core::math::Vec3) -> byroredux_core::math::Vec3 {
    (camera_pos / RENDER_ORIGIN_SNAP).floor() * RENDER_ORIGIN_SNAP
}

#[cfg(test)]
mod tests {
    /// #4199 — the growth policy the per-slot reallocation relies on.
    #[test]
    fn instance_capacity_grows_geometrically_and_stops_at_the_ceiling() {
        use super::{grown_instance_capacity, INITIAL_INSTANCE_CAPACITY, MAX_INSTANCES};

        // Fits: unchanged, which is how the caller knows not to reallocate.
        assert_eq!(
            grown_instance_capacity(INITIAL_INSTANCE_CAPACITY, 0),
            INITIAL_INSTANCE_CAPACITY
        );
        assert_eq!(
            grown_instance_capacity(INITIAL_INSTANCE_CAPACITY, INITIAL_INSTANCE_CAPACITY),
            INITIAL_INSTANCE_CAPACITY
        );
        // One past: exactly one doubling.
        assert_eq!(
            grown_instance_capacity(INITIAL_INSTANCE_CAPACITY, INITIAL_INSTANCE_CAPACITY + 1),
            INITIAL_INSTANCE_CAPACITY * 2
        );
        // Starfield Cydonia's ~95 K static draws: two doublings from 64 K.
        assert_eq!(
            grown_instance_capacity(INITIAL_INSTANCE_CAPACITY, 95_000),
            0x20000
        );
        // Past the ceiling: clamped, never larger than MAX_INSTANCES.
        assert_eq!(
            grown_instance_capacity(0x20000, MAX_INSTANCES + 1),
            MAX_INSTANCES
        );
        assert_eq!(
            grown_instance_capacity(MAX_INSTANCES, usize::MAX),
            MAX_INSTANCES
        );
        // Never shrinks.
        assert_eq!(grown_instance_capacity(MAX_INSTANCES, 1), MAX_INSTANCES);
        // Degenerate zero start still makes progress.
        assert_eq!(grown_instance_capacity(0, 3), 4);
    }

    use super::*;

    /// #1494 / REN2-09 — the render-origin snap is the exterior cell edge
    /// length; the cell loader streams on the same 4096-unit grid and the
    /// `floor()` snap math in both consumers (`render::camera` in the
    /// binary, `context::draw` here) assumes it. Changing it is a renderer-
    /// wide retune (motion-vector correction, doc'd headroom bounds), not a
    /// constant tweak — pin the value so it can't drift casually.
    /// #1588 — pin `snap_render_origin` so the two consumers (camera.rs in
    /// the binary, draw.rs here) can never silently diverge from the
    /// `floor(pos / SNAP) * SNAP` expression.
    #[test]
    fn snap_render_origin_floors_to_cell_grid() {
        use byroredux_core::math::Vec3;
        // Below one cell on every axis → origin 0.
        assert_eq!(
            snap_render_origin(Vec3::new(100.0, 4095.0, -1.0)),
            Vec3::new(0.0, 0.0, -RENDER_ORIGIN_SNAP)
        );
        // Just past one cell on X → 4096 on X only.
        assert_eq!(
            snap_render_origin(Vec3::new(4097.0, 0.0, 0.0)),
            Vec3::new(RENDER_ORIGIN_SNAP, 0.0, 0.0)
        );
        // Negative (Markarth-style) floors toward -inf.
        assert_eq!(
            snap_render_origin(Vec3::new(-176000.0, 0.0, 0.0)),
            Vec3::new(
                (-176000.0_f32 / RENDER_ORIGIN_SNAP).floor() * RENDER_ORIGIN_SNAP,
                0.0,
                0.0
            )
        );
    }

    #[test]
    fn render_origin_snap_is_exterior_cell_edge() {
        // #2436 / COORD-3 — assert against the core SoT constant, not a
        // bare `4096.0` restatement of it; the two must be the SAME
        // constant now (see `RENDER_ORIGIN_SNAP`'s doc), not merely equal
        // in value, so this test would fail to compile — not just fail
        // at runtime — if a future edit re-decoupled them.
        assert_eq!(
            RENDER_ORIGIN_SNAP,
            byroredux_core::math::coord::EXTERIOR_CELL_UNITS,
            "RENDER_ORIGIN_SNAP must equal the exterior cell edge length \
             — both the camera assembly and draw_frame snap the origin with \
             it, and the #1489 prev_view_proj origin correction assumes \
             grid-aligned jumps"
        );
    }

    /// #869 — every `INSTANCE_FLAG_*` bit must be distinct and must
    /// not collide with the render-layer slot (bits 4..5) or the
    /// terrain-tile-index window (bits 16..31). If a future flag
    /// reuses a populated bit, both the CPU packing site
    /// (`context/draw.rs`) and the shader-side `& N` test would
    /// silently merge two unrelated meanings.
    #[test]
    fn instance_flag_bits_unique_and_outside_packed_windows() {
        let layer_window: u32 = INSTANCE_RENDER_LAYER_MASK << INSTANCE_RENDER_LAYER_SHIFT;
        let tile_window: u32 = INSTANCE_TERRAIN_TILE_MASK << INSTANCE_TERRAIN_TILE_SHIFT;
        let flags: &[(&str, u32)] = &[
            ("NON_UNIFORM_SCALE", INSTANCE_FLAG_NON_UNIFORM_SCALE),
            ("ALPHA_BLEND", INSTANCE_FLAG_ALPHA_BLEND),
            ("CAUSTIC_SOURCE", INSTANCE_FLAG_CAUSTIC_SOURCE),
            ("TERRAIN_SPLAT", INSTANCE_FLAG_TERRAIN_SPLAT),
            ("PRESKINNED", INSTANCE_FLAG_PRESKINNED),
            ("FLAT_SHADING", INSTANCE_FLAG_FLAT_SHADING),
            ("DIFFUSE_ALPHA", INSTANCE_FLAG_DIFFUSE_ALPHA),
            ("LOD_BLOCK", INSTANCE_FLAG_LOD_BLOCK),
            ("MOVED_THIS_FRAME", INSTANCE_FLAG_MOVED_THIS_FRAME),
            ("TERRAIN_PATCH", INSTANCE_FLAG_TERRAIN_PATCH),
        ];
        for (i, (a_name, a)) in flags.iter().enumerate() {
            // Each flag is a single bit.
            assert_eq!(a.count_ones(), 1, "{a_name} is not a single bit: {a:#b}");
            // No flag falls inside a packed-value window.
            assert_eq!(
                a & layer_window,
                0,
                "{a_name} ({a:#b}) collides with render-layer window {layer_window:#b}"
            );
            assert_eq!(
                a & tile_window,
                0,
                "{a_name} ({a:#b}) collides with terrain-tile window {tile_window:#b}"
            );
            // No two flags share a bit.
            for (b_name, b) in flags.iter().skip(i + 1) {
                assert_eq!(
                    a & b,
                    0,
                    "{a_name} ({a:#b}) and {b_name} ({b:#b}) share a bit"
                );
            }
        }
    }

    /// #869 / #1190 — `triangle.frag` tests the flat-shading bit via the
    /// generated `#define INSTANCE_FLAG_FLAT_SHADING 128u` (emitted from
    /// this constant into `shader_constants.glsl`; the bare `& 128u` literal
    /// the shader used pre-#1190 is now forbidden by
    /// `triangle_shaders_use_named_instance_flag_constants`). This pin keeps
    /// the *value* at 128 (bit 7): if the Rust-side constant ever shifts, the
    /// generated #define — and every shader reading it — would silently move
    /// to the wrong bit.
    #[test]
    fn flat_shading_bit_pinned_at_128_for_shader_constant() {
        assert_eq!(
            INSTANCE_FLAG_FLAT_SHADING, 128,
            "INSTANCE_FLAG_FLAT_SHADING feeds the generated shader #define; \
             it must equal 128 (bit 7) or every shader reading it moves bits"
        );
    }
}
