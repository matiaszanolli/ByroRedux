//! Vulkan renderer for ByroRedux.
//!
//! Owns the full Vulkan pipeline: instance/device init, swapchain, RT
//! shadows/reflections/GI via `VK_KHR_ray_query`, SVGF temporal denoising,
//! TAA, the deferred G-buffer + composite pass, BLAS/TLAS lifecycle
//! (build, compaction, LRU eviction, refit), and GPU resource management
//! (mesh/texture registries, scene SSBOs/UBOs, descriptor sets). Built on
//! `ash` + `gpu-allocator`. See `docs/engine/renderer.md` and
//! `docs/engine/shader-pipeline.md` for the architecture and shader
//! contracts (`GpuInstance`/`GpuMaterial`/`GpuLight` layouts).

// #1904 — every `unsafe {}` block in this crate now carries a `SAFETY:`
// comment stating the ash precondition it upholds (device live, handles
// created by this device, not in use by an in-flight command buffer, pointers
// valid for the call). The audit suggested `allow` at the crate root with
// per-file `deny` as files were cleaned; since that sweep cleaned the *whole*
// crate at once (verified: `cargo clippy -- -W clippy::undocumented_unsafe_blocks`
// reports zero), we go straight to the end-state and `deny` crate-wide so any
// new undocumented block fails `cargo clippy`. This is a Clippy tool-lint, so
// it is inert under plain `cargo build` / `cargo test` and only gates clippy.
#![deny(clippy::undocumented_unsafe_blocks)]

pub(crate) mod deferred_destroy;
pub mod mesh;
pub mod radiance_cache;
pub mod shader_constants;
#[cfg(test)]
pub(crate) mod source_scan;
/// triangle.frag followed by the GI walk it shares with the radiance cache's update pass, for the
/// contracts that read the main pass as one text.
#[cfg(test)]
pub(crate) const MAIN_PASS_SOURCE: &str = concat!(
    include_str!("../shaders/triangle.frag"),
    include_str!("../shaders/include/path_walk.glsl"),
);
pub mod texture_registry;
pub mod tonemap;
pub mod vertex;
pub mod vulkan;

pub use mesh::{
    box_vertices_colored, cube_vertices, quad_vertices, triangle_vertices, uv_sphere,
    BlasCharge, GeometryAdmissionClass, MeshProvenance, MeshRegistry, MeshUploadSource,
    PoolReserve, SceneMeshUpload, TreeFit, TREE_RESIDENT_BYTE_CAP, TREE_RESIDENT_VERTEX_CAP,
};
pub use texture_registry::{TextureColorSpace, TextureRegistry};
pub use tonemap::{aces, agx, tonemap, TonemapOp, TONEMAP_OP_ACES, TONEMAP_OP_AGX};
pub use vertex::Vertex;

/// Re-export of the `image` crate. The renderer links it as a hard
/// dependency (screenshot PNG encoding); engine-side debug commands
/// (`tex.dump`) need the same encoder without adding a direct dependency
/// edge from the binary crate.
pub use image;
pub use vulkan::context::{
    is_refractive_glass, DepthCaptureHandle, DofView, DrawCommand, FrameTimings, ScreenshotHandle,
    SkyDalcCube, SkyParams, SkyWeatherParams, VulkanContext,
};
pub use vulkan::material::{GpuMaterial, MaterialTable};
pub use vulkan::morph_compute::MorphSlot;
pub use vulkan::presentation::ImageSpaceModifier;
pub use vulkan::render_debug::{RenderDebugMode, SelectedRayProbeResult};
pub use vulkan::sky_cube::SKY_GROUND_ALBEDO;
pub use vulkan::scene_buffer::{
    GpuLight, MATERIAL_KIND_EFFECT_SHADER, MATERIAL_KIND_ENVMAP, MATERIAL_KIND_EYE_ENVMAP,
    MATERIAL_KIND_FIRE_REFRACTION, MATERIAL_KIND_GLASS, MATERIAL_KIND_HAIR_TINT,
    MATERIAL_KIND_MULTI_LAYER_PARALLAX, MATERIAL_KIND_NO_LIGHTING, MATERIAL_KIND_SKIN_TINT,
    MATERIAL_KIND_SPARKLE_SNOW, MAX_MATERIALS, sort_lights_by_priority_with_ids,
};
pub use vulkan::upscaling::{
    FrameExtentSet, FsrQuality, RendererConfig, UpscalerMode, VolumetricsConfig,
    VolumetricsConfigError,
};
pub use vulkan::volumetrics::GpuFogVolume;
