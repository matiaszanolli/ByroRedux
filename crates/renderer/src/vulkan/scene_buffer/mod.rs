//! Per-frame scene data buffers for multi-light rendering.
//!
//! Manages SSBOs (instance / light / bone / material / terrain / indirect)
//! and UBOs (camera) for the scene pass, double-buffered per
//! frame-in-flight to avoid write-after-read hazards. Bound as
//! descriptor set 1 in the pipeline layout.
//!
//! ## Module layout
//!
//! Split out of the 2 334-LOC monolith into:
//!
//! - [`constants`]   — `MAX_*` ceilings, `INSTANCE_FLAG_*`, material kinds
//! - [`gpu_types`]   — `#[repr(C)]` shader-contract structs (`GpuInstance`, `GpuLight`, etc.)
//! - [`buffers`]     — `SceneBuffers` storage + `new` + accessors + `destroy`
//! - [`upload`]      — per-SSBO upload-and-flush routines
//! - [`descriptors`] — descriptor-set writes for AO / GBuffer / cluster / TLAS
//!
//! Tests live as `#[cfg(test)]` siblings under the same directory.

mod buffers;
mod constants;
mod descriptors;
mod env_brdf_lut;
mod gpu_types;
mod light_history;
mod ray_budget;
mod upload;

pub use buffers::SceneBuffers;
pub use constants::*;
pub(crate) use gpu_types::GpuSelectedRayProbe;
pub use gpu_types::{
    GpuCamera, GpuDalcCube, GpuInstance, GpuLight, GpuPreviousModel, GpuSkyAperturePlane, GpuTerrainTile,
};
pub use light_history::sort_lights_by_priority_with_ids;
pub use ray_budget::{
    penumbra_search_for_tier, GpuRayBudget, CACHE_UPDATE_STRIDE_BY_TIER, RtLodTelemetry, SHADOW_FILTER_MAX_ITERATIONS,
    SHADOW_FILTER_PENUMBRA_SEARCH_MIN_TIER,
};

#[cfg(test)]
mod destroy_coverage_tests;
#[cfg(test)]
mod gpu_instance_layout_tests;
#[cfg(test)]
mod indirect_hash_tests;
#[cfg(test)]
mod instance_hash_tests;
#[cfg(test)]
mod light_hash_tests;
#[cfg(test)]
mod light_overflow_tests;
#[cfg(test)]
mod material_hash_tests;
#[cfg(test)]
mod scene_descriptor_reflection_tests;
#[cfg(test)]
mod shader_contract_tests;
#[cfg(test)]
mod terrain_height_blend_tests;
#[cfg(test)]
mod terrain_parallax_tests;
