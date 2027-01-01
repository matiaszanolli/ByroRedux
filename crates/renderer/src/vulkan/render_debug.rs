//! Structured renderer debug views and the bounded selected-ray probe.

use std::fmt;
use std::str::FromStr;

/// Named full-frame renderer diagnostic.
///
/// The legacy `BYROREDUX_RENDER_DEBUG` bitmask remains available for narrow
/// feature ablations. This enum owns the mutually-exclusive, operator-facing
/// correctness views so compound bit patterns no longer have to be memorised.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum RenderDebugMode {
    /// Preserve the launch-time legacy bitmask's categorical view selection.
    #[default]
    LegacyFlags = crate::shader_constants::RENDER_DEBUG_LEGACY_FLAGS,
    Final = crate::shader_constants::RENDER_DEBUG_FINAL,
    ShadowVisibility = crate::shader_constants::RENDER_DEBUG_SHADOW_VISIBILITY,
    SelectedLight = crate::shader_constants::RENDER_DEBUG_SELECTED_LIGHT,
    DirectOnly = crate::shader_constants::RENDER_DEBUG_DIRECT_ONLY,
    IndirectOnly = crate::shader_constants::RENDER_DEBUG_INDIRECT_ONLY,
    MaterialLobe = crate::shader_constants::RENDER_DEBUG_MATERIAL_LOBE,
    CompositeTerm = crate::shader_constants::RENDER_DEBUG_COMPOSITE_TERM,
    RtLod = crate::shader_constants::RENDER_DEBUG_RT_LOD,
    VolumetricTerm = crate::shader_constants::RENDER_DEBUG_VOLUMETRIC_TERM,
    MaterialRole = crate::shader_constants::RENDER_DEBUG_MATERIAL_ROLE,
    WaterTerm = crate::shader_constants::RENDER_DEBUG_WATER_TERM,
    WaterNormal = crate::shader_constants::RENDER_DEBUG_WATER_NORMAL,
    TerrainLod = crate::shader_constants::RENDER_DEBUG_TERRAIN_LOD,
    WaterRefl = crate::shader_constants::RENDER_DEBUG_WATER_REFL,
    FacingRatio = crate::shader_constants::RENDER_DEBUG_FACING_RATIO,
    RestirLight = crate::shader_constants::RENDER_DEBUG_RESTIR_LIGHT,
    RestirHistory = crate::shader_constants::RENDER_DEBUG_RESTIR_HISTORY,
    /// M-LIGHT RLT-GI-009 — the traced share of indirect, SSAO included.
    TracedShare = crate::shader_constants::RENDER_DEBUG_TRACED_SHARE,
    /// M-LIGHT RLT-SHD-009 — direct light with the shadow filter applied.
    FilteredDirect = crate::shader_constants::RENDER_DEBUG_FILTERED_DIRECT,
    /// The froxel field's radiance with no opacity floor (#6727).
    VolumetricRadiance = crate::shader_constants::RENDER_DEBUG_VOLUMETRIC_RADIANCE,
    /// M-LIGHT PAF-011 — the direct-shadow filter's screen-space reach.
    ShadowFilterRadius = crate::shader_constants::RENDER_DEBUG_SHADOW_FILTER_RADIUS,
    /// RCG-DBG-001 — the radiance cache's level and hit per pixel. Magenta is "no sample", which is every
    /// fragment until the cache's lookup exists.
    RadianceCache = crate::shader_constants::RENDER_DEBUG_RADIANCE_CACHE,
    /// RCG-VAL-002 — the eligible-pixel mask coverage is measured over: white where the primary surface
    /// meets the material conditions of GI eligibility, black elsewhere.
    GiEligible = crate::shader_constants::RENDER_DEBUG_GI_ELIGIBLE,
    /// SMM-OBS-003 — the visible surface's opacity, unlit: grey from an opacity map or constant, blue
    /// where it is the colour texture's alpha.
    MaterialOpacity = crate::shader_constants::RENDER_DEBUG_MATERIAL_OPACITY,
    /// SMM-OBS-003 / -007 — the visible surface's base roughness, unlit; on a map-less mirror, the
    /// roughness the traced-hit sampling read at its reflection hit.
    MaterialRoughness = crate::shader_constants::RENDER_DEBUG_MATERIAL_ROUGHNESS,
    /// As [`Self::MaterialRoughness`], for metalness.
    MaterialMetalness = crate::shader_constants::RENDER_DEBUG_MATERIAL_METALNESS,
    /// HAIR-TAN-004 — the strand direction of hair-class surfaces; grey is not hair, black is hair with
    /// no usable tangent.
    HairTangent = crate::shader_constants::RENDER_DEBUG_HAIR_TANGENT,
    /// SMM-OBS-003 — the material-occlusion value the ambient terms receive after the SMM-AO-001
    /// combine with screen-space occlusion and the floors, unlit.
    MaterialOcclusion = crate::shader_constants::RENDER_DEBUG_MATERIAL_OCCLUSION,
    /// #8129 — refracted water luminance without (red) and with (green) caustics; blue where they apply.
    WaterCaustic = crate::shader_constants::RENDER_DEBUG_WATER_CAUSTIC,
}

impl RenderDebugMode {
    pub const USER_MODES: [Self; 29] = [
        Self::Final,
        Self::ShadowVisibility,
        Self::SelectedLight,
        Self::DirectOnly,
        Self::IndirectOnly,
        Self::MaterialLobe,
        Self::CompositeTerm,
        Self::RtLod,
        Self::VolumetricTerm,
        Self::MaterialRole,
        Self::WaterTerm,
        Self::WaterNormal,
        Self::TerrainLod,
        Self::WaterRefl,
        Self::FacingRatio,
        Self::RestirLight,
        Self::RestirHistory,
        Self::TracedShare,
        Self::FilteredDirect,
        Self::VolumetricRadiance,
        Self::ShadowFilterRadius,
        Self::RadianceCache,
        Self::GiEligible,
        Self::MaterialOpacity,
        Self::MaterialRoughness,
        Self::MaterialMetalness,
        Self::HairTangent,
        Self::MaterialOcclusion,
        Self::WaterCaustic,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LegacyFlags => "legacy_flags",
            Self::Final => "final",
            Self::ShadowVisibility => "shadow_visibility",
            Self::SelectedLight => "selected_light",
            Self::DirectOnly => "direct_only",
            Self::IndirectOnly => "indirect_only",
            Self::MaterialLobe => "material_lobe",
            Self::CompositeTerm => "composite_term",
            Self::RtLod => "rt_lod",
            Self::VolumetricTerm => "volumetric_term",
            Self::MaterialRole => "material_role",
            Self::WaterTerm => "water_term",
            Self::WaterNormal => "water_normal",
            Self::TerrainLod => "terrain_lod",
            Self::WaterRefl => "water_refl",
            Self::FacingRatio => "facing_ratio",
            Self::RestirLight => "restir_light",
            Self::RestirHistory => "restir_history",
            Self::TracedShare => "traced_share",
            Self::FilteredDirect => "filtered_direct",
            Self::VolumetricRadiance => "volumetric_radiance",
            Self::ShadowFilterRadius => "shadow_filter_radius",
            Self::RadianceCache => "radiance_cache",
            Self::GiEligible => "gi_eligible",
            Self::MaterialOpacity => "material_opacity",
            Self::MaterialRoughness => "material_roughness",
            Self::MaterialMetalness => "material_metalness",
            Self::HairTangent => "hair_tangent",
            Self::MaterialOcclusion => "material_occlusion",
            Self::WaterCaustic => "water_caustic",
        }
    }

    pub const fn shader_value(self) -> u32 {
        self as u32
    }

    pub fn user_mode_names() -> String {
        Self::USER_MODES
            .iter()
            .map(|mode| mode.as_str())
            .collect::<Vec<_>>()
            .join("|")
    }
}

impl fmt::Display for RenderDebugMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for RenderDebugMode {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let normalized = value.trim().to_ascii_lowercase().replace('-', "_");
        match normalized.as_str() {
            "legacy" | "legacy_flags" => Ok(Self::LegacyFlags),
            "final" => Ok(Self::Final),
            "shadow" | "visibility" | "shadow_visibility" => Ok(Self::ShadowVisibility),
            "selected" | "selected_light" => Ok(Self::SelectedLight),
            "direct" | "direct_only" => Ok(Self::DirectOnly),
            "indirect" | "indirect_only" => Ok(Self::IndirectOnly),
            "material" | "material_lobe" => Ok(Self::MaterialLobe),
            "composite" | "composite_term" => Ok(Self::CompositeTerm),
            "lod" | "rt_lod" => Ok(Self::RtLod),
            "volume" | "volumetric" | "volumetric_term" => Ok(Self::VolumetricTerm),
            "volumetric_radiance" | "radiance" => Ok(Self::VolumetricRadiance),
            "role" | "material_role" => Ok(Self::MaterialRole),
            "water" | "water_term" => Ok(Self::WaterTerm),
            "water_normal" => Ok(Self::WaterNormal),
            "water_refl" | "water_reflection" => Ok(Self::WaterRefl),
            "terrain_lod" | "terrain-lod" => Ok(Self::TerrainLod),
            "facing" | "facing_ratio" => Ok(Self::FacingRatio),
            "restir" | "restir_light" => Ok(Self::RestirLight),
            "history" | "restir_history" => Ok(Self::RestirHistory),
            "traced" | "traced_share" => Ok(Self::TracedShare),
            "filtered_direct" => Ok(Self::FilteredDirect),
            "shadow_filter_radius" => Ok(Self::ShadowFilterRadius),
            "radiance_cache" | "cache" => Ok(Self::RadianceCache),
            "gi_eligible" | "eligible" => Ok(Self::GiEligible),
            "material_opacity" | "opacity" => Ok(Self::MaterialOpacity),
            "material_roughness" | "roughness" => Ok(Self::MaterialRoughness),
            "material_metalness" | "metalness" => Ok(Self::MaterialMetalness),
            "hair_tangent" => Ok(Self::HairTangent),
            "material_occlusion" | "occlusion" => Ok(Self::MaterialOcclusion),
            "water_caustic" => Ok(Self::WaterCaustic),
            _ => Err(format!(
                "unknown render debug mode '{value}' (expected {})",
                Self::user_mode_names()
            )),
        }
    }
}

/// Result of one bounded selected-light visibility-ray request.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectedRayProbeResult {
    pub generation: u32,
    pub pixel: [u32; 2],
    /// False when no eligible main-pass fragment reached the probe site.
    pub fragment_captured: bool,
    /// False when the captured fragment had no selected visibility ray.
    pub ray_valid: bool,
    pub selected_light_index: Option<u32>,
    pub visibility_mask: u32,
    pub ray_origin: [f32; 3],
    pub ray_t_min: f32,
    pub ray_direction: [f32; 3],
    pub ray_t_max: f32,
    pub committed_hit_instance: Option<u32>,
    /// ECS entity mapped from the hit's compacted instance-SSBO index.
    /// Resolved on the CPU at readback against the SSBO→entity map captured
    /// when this probe was armed, i.e. the TLAS gather of the frame the ray
    /// was traced in (#4978). Absent when there was no hit or no map for
    /// that frame (the TLAS build failed, or RT is off).
    pub committed_hit_entity_id: Option<u32>,
    pub committed_hit_distance: Option<f32>,
    pub averaged_visibility: [f32; 3],
    /// Exact four-`vec4` GPU light record addressed by the selected index.
    pub light_position_radius: [f32; 4],
    pub light_color_type: [f32; 4],
    pub light_direction_angle: [f32; 4],
    pub light_params: [f32; 4],
}

/// #4978 — the instance-SSBO→entity map of the frame a selected-ray probe
/// was armed in, one per frame-in-flight slot.
///
/// SSBO indices are the compacted per-frame draw order, and the probe's
/// record is read back `MAX_FRAMES_IN_FLIGHT` frames after it was traced.
/// Resolving the hit through the acceleration manager's live map at that
/// point used a later frame's order and could name an unrelated entity.
/// Probes are one-shot, so the copy is bounded to the frames that arm one.
#[derive(Debug, Default)]
pub(crate) struct SelectedRayProbeEntityMap {
    /// Probe generation the map was captured for; 0 = none.
    generation: u32,
    entity_ids: Vec<u32>,
}

impl SelectedRayProbeEntityMap {
    /// Record this frame's map for an armed probe, or forget any previous
    /// one. `entity_ids` is `None` when no TLAS was built for the frame, so
    /// no hit it reports can be attributed.
    pub(crate) fn capture(&mut self, generation: Option<u32>, entity_ids: Option<&[u32]>) {
        self.entity_ids.clear();
        match (generation, entity_ids) {
            (Some(generation), Some(ids)) => {
                self.generation = generation;
                self.entity_ids.extend_from_slice(ids);
            }
            _ => self.generation = 0,
        }
    }

    /// Fill `result.committed_hit_entity_id` from the map captured for its
    /// generation, then release the map.
    pub(crate) fn resolve(&mut self, result: &mut SelectedRayProbeResult) {
        result.committed_hit_entity_id = if self.generation != 0
            && self.generation == result.generation
        {
            result
                .committed_hit_instance
                .and_then(|index| self.entity_ids.get(index as usize).copied())
        } else {
            None
        };
        self.capture(None, None);
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectedRayProbeRequest {
    pub generation: u32,
    pub pixel: [u32; 2],
}

impl SelectedRayProbeResult {
    pub(crate) fn from_gpu(record: crate::vulkan::scene_buffer::GpuSelectedRayProbe) -> Self {
        let fragment_captured =
            record.control[1] == crate::vulkan::scene_buffer::GpuSelectedRayProbe::STATUS_READY;
        let ray_valid = fragment_captured
            && record.ids[3] & crate::vulkan::scene_buffer::GpuSelectedRayProbe::FLAG_RAY_VALID
                != 0;
        let valid_index = |value| (value != u32::MAX).then_some(value);
        Self {
            generation: record.control[0],
            pixel: [record.control[2], record.control[3]],
            fragment_captured,
            ray_valid,
            selected_light_index: valid_index(record.ids[0]),
            visibility_mask: record.ids[1],
            ray_origin: [
                record.origin_tmin[0],
                record.origin_tmin[1],
                record.origin_tmin[2],
            ],
            ray_t_min: record.origin_tmin[3],
            ray_direction: [
                record.direction_tmax[0],
                record.direction_tmax[1],
                record.direction_tmax[2],
            ],
            ray_t_max: record.direction_tmax[3],
            committed_hit_instance: valid_index(record.ids[2]),
            committed_hit_entity_id: None,
            committed_hit_distance: (record.hit_visibility[0].is_finite())
                .then_some(record.hit_visibility[0]),
            averaged_visibility: [
                record.hit_visibility[1],
                record.hit_visibility[2],
                record.hit_visibility[3],
            ],
            light_position_radius: record.light_position_radius,
            light_color_type: record.light_color_type,
            light_direction_angle: record.light_direction_angle,
            light_params: record.light_params,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe_result(generation: u32, hit: Option<u32>) -> SelectedRayProbeResult {
        let mut record = crate::vulkan::scene_buffer::GpuSelectedRayProbe::armed(generation, [0, 0]);
        record.ids[2] = hit.unwrap_or(u32::MAX);
        SelectedRayProbeResult::from_gpu(record)
    }

    /// #4978 — a probe hit resolves through the map captured when it was
    /// armed, not through whatever the SSBO order is at readback.
    #[test]
    fn probe_hit_entity_resolves_against_the_armed_frames_map() {
        let mut map = SelectedRayProbeEntityMap::default();
        map.capture(Some(7), Some(&[100, 200, 300]));
        let mut result = probe_result(7, Some(1));
        map.resolve(&mut result);
        assert_eq!(result.committed_hit_entity_id, Some(200));

        // The map is one-shot: a later result for the same slot has none.
        let mut again = probe_result(7, Some(1));
        map.resolve(&mut again);
        assert_eq!(again.committed_hit_entity_id, None);

        // A result from another generation is never attributed.
        map.capture(Some(8), Some(&[100, 200, 300]));
        let mut stale = probe_result(9, Some(1));
        map.resolve(&mut stale);
        assert_eq!(stale.committed_hit_entity_id, None);

        // No TLAS that frame → no attribution, and out-of-range stays None.
        map.capture(Some(10), None);
        let mut no_tlas = probe_result(10, Some(0));
        map.resolve(&mut no_tlas);
        assert_eq!(no_tlas.committed_hit_entity_id, None);
        map.capture(Some(11), Some(&[5]));
        let mut out_of_range = probe_result(11, Some(4));
        map.resolve(&mut out_of_range);
        assert_eq!(out_of_range.committed_hit_entity_id, None);
    }

    #[test]
    fn render_debug_mode_parser_accepts_canonical_names_and_aliases() {
        assert_eq!(
            "shadow_visibility".parse(),
            Ok(RenderDebugMode::ShadowVisibility)
        );
        assert_eq!("selected-light".parse(), Ok(RenderDebugMode::SelectedLight));
        assert_eq!("direct".parse(), Ok(RenderDebugMode::DirectOnly));
        assert_eq!("rt-lod".parse(), Ok(RenderDebugMode::RtLod));
        assert_eq!("volumetric".parse(), Ok(RenderDebugMode::VolumetricTerm));
        assert_eq!("volumetric_radiance".parse(), Ok(RenderDebugMode::VolumetricRadiance));
        assert_eq!("radiance".parse(), Ok(RenderDebugMode::VolumetricRadiance));
        assert_eq!("material-role".parse(), Ok(RenderDebugMode::MaterialRole));
    }

    #[test]
    fn user_mode_values_match_the_dense_shader_contract() {
        for (index, mode) in RenderDebugMode::USER_MODES.iter().enumerate() {
            assert_eq!(mode.shader_value(), index as u32);
            assert_eq!(mode.as_str().parse(), Ok(*mode));
        }
        assert_eq!(
            RenderDebugMode::LegacyFlags.shader_value(),
            crate::shader_constants::RENDER_DEBUG_LEGACY_FLAGS
        );
    }

    /// RCG-DBG-001 — the radiance-cache view is a named, parseable, user-selectable mode and the last one,
    /// so `RENDER_DEBUG_MODE_MAX` names it; `radiance` stays the froxel field's alias, not this view's. The
    /// main pass owns it: a raw view `triangle.frag` does not implement would paint lit colour, which is
    /// what the receding rule exists to prevent.
    #[test]
    fn the_radiance_cache_view_is_named_selectable_and_drawn_by_the_main_pass() {
        assert_eq!("radiance_cache".parse(), Ok(RenderDebugMode::RadianceCache));
        assert_eq!("cache".parse(), Ok(RenderDebugMode::RadianceCache));
        assert_eq!("radiance".parse(), Ok(RenderDebugMode::VolumetricRadiance));
        assert_eq!(RenderDebugMode::RadianceCache.shader_value(), 21);
        let frag = include_str!("../../shaders/triangle.frag");
        assert!(frag.contains("bool viewRadianceCache = debugMode == RENDER_DEBUG_RADIANCE_CACHE;"));
        assert!(frag.contains("} else if (viewRadianceCache) {"), "the main pass must draw the view");
    }

    /// RCG-DBG-001 — the radiance-cache view shows the lookup's level and whether it hit, not a constant. The lookup
    /// site records the state (1 miss, 2 hit) and the level it keyed on, only while the view is selected so the
    /// level function runs once per pixel otherwise; the view branch reads both, scales the level by the header's
    /// `cacheLevelCount`, and keeps magenta for the pixels that did no lookup.
    #[test]
    fn the_radiance_cache_view_reports_the_lookups_level_and_hit() {
        let frag = include_str!("../../shaders/triangle.frag");
        // #8194 — include the gate in the check. Starting at the query
        // hides short-circuits that turn a skipped lookup into a miss.
        assert!(frag.contains("uint cacheViewState = 0u;"));
        let (_, lookup) = frag
            .split_once("if (rtLodTelemetryEnabled && path.hasSurface) {")
            .expect("disabled telemetry and paths without a surface skip the lookup");
        let mut depth = 1;
        let end = lookup
            .find(|c| {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                depth == 0
            })
            .expect("end of the lookup block");
        let site = &lookup[..end];
        assert!(site.contains("bool cacheResolved = radianceCacheQuery(path.surfacePos"));
        assert!(site.contains("if (cacheResolved) {"));
        for counter in ["rtCacheResolved", "rtCacheMisses"] {
            let update = format!("atomicAdd(rayBudget.{counter}, 1u);");
            assert_eq!(frag.matches(&update).count(), 1);
            assert!(site.contains(&update), "{counter} requires a lookup");
        }
        assert!(site.contains("if (viewRadianceCache) {"));
        assert!(site.contains("cacheViewState = cacheResolved ? 2u : 1u;"));
        assert!(site.contains("cacheViewLevel = radianceCacheLevel(path.surfacePos, cameraPos.xyz);"));
        let view = frag.find("} else if (viewRadianceCache) {").expect("the view branch");
        let branch = &frag[view..view + frag[view..].find("} else if (viewGiEligible) {").expect("next view")];
        for needle in ["cacheViewState != 0u", "cacheViewState == 2u", "cacheViewLevel", "radianceCache.cacheLevelCount"] {
            assert!(branch.contains(needle), "the view branch must read `{needle}`");
        }
        assert!(
            branch.contains("vec3 cacheViewColor = vec3(1.0, 0.0, 1.0);"),
            "magenta stays the colour of a pixel that did no lookup"
        );
        assert!(
            !branch.contains("outColor = vec4(1.0, 0.0, 1.0, 1.0);"),
            "the view must not paint a constant"
        );
    }

    /// SMM-OBS-003 / -007 — both PBR views are named and selectable, and the main pass draws them unlit. On a map-less mirror they
    /// show what the traced-hit sampling read at the reflection hit: the same function the path loop calls.
    #[test]
    fn the_material_pbr_views_draw_the_surface_and_the_mirror_hit_unlit() {
        assert_eq!("roughness".parse(), Ok(RenderDebugMode::MaterialRoughness));
        assert_eq!("material_metalness".parse(), Ok(RenderDebugMode::MaterialMetalness));
        assert!(RenderDebugMode::USER_MODES.contains(&RenderDebugMode::MaterialMetalness));
        let frag = crate::MAIN_PASS_SOURCE;
        let view = frag.find("} else if (viewMaterialRoughness || viewMaterialMetalness) {").expect("view branch");
        let branch = &frag[view..view + frag[view..].find("return;").expect("early return")];
        assert!(branch.contains("viewMaterialRoughness ? roughness : metalness"));
        assert!(branch.contains("mat.roughnessMapIndex == 0u && mat.metalnessMapIndex == 0u"));
        assert!(branch.contains("applyRayHitPbrMaps(hitMaterial, hit.uv);"));
        assert!(branch.contains("outRawIndirect = vec4(0.0);"));
        assert_eq!(
            frag.matches("applyRayHitPbrMaps(").count(),
            2,
            "the path loop and the mirror view are the two callers"
        );
    }

    /// SMM-OBS-003 — the opacity view is named, selectable, and draws the value the coverage test reads, before material and vertex alpha scale it
    /// and before any lighting.
    #[test]
    fn the_material_opacity_view_draws_the_coverage_source_unlit() {
        assert_eq!("opacity".parse(), Ok(RenderDebugMode::MaterialOpacity));
        assert_eq!("material_opacity".parse(), Ok(RenderDebugMode::MaterialOpacity));
        assert!(RenderDebugMode::USER_MODES.contains(&RenderDebugMode::MaterialOpacity));
        let frag = include_str!("../../shaders/triangle.frag");
        let source = frag.find("texColor.a = coverageAlphaGrad(").expect("coverage source");
        let kept = frag.find("float coverageSourceValue = texColor.a;").expect("kept value");
        let scaled = frag.find("texColor.a *= mat.materialAlpha").expect("material alpha");
        assert!(source < kept && kept < scaled);
        let view = frag.find("} else if (viewMaterialOpacity) {").expect("view branch");
        let branch = &frag[view..view + frag[view..].find("return;").expect("early return")];
        assert!(branch.contains("mat.opacityMapIndex != 0u"));
        assert!(branch.contains("vec3(coverageSourceValue)"));
    }

    /// SMM-OBS-003 — the occlusion view is named, selectable, and draws the same
    /// combined value that darkens diffuse ambient.
    #[test]
    fn the_material_occlusion_view_draws_the_combined_ambient_term() {
        assert_eq!("occlusion".parse(), Ok(RenderDebugMode::MaterialOcclusion));
        assert_eq!("material_occlusion".parse(), Ok(RenderDebugMode::MaterialOcclusion));
        // The newest view: `RENDER_DEBUG_MODE_MAX` names it.
        assert_eq!("water_caustic".parse(), Ok(RenderDebugMode::WaterCaustic));
        assert_eq!(RenderDebugMode::USER_MODES.last(), Some(&RenderDebugMode::WaterCaustic));
        assert_eq!(
            RenderDebugMode::WaterCaustic.shader_value(),
            crate::shader_constants::RENDER_DEBUG_MODE_MAX
        );
        let frag = include_str!("../../shaders/triangle.frag");
        // One arm of the output chain: it ends where the next arm starts.
        let arm = frag.split("} else if (viewMaterialOcclusion) {").nth(1).expect("view branch");
        let arm = arm.split("} else").next().unwrap();
        assert!(arm.contains("outColor = vec4(vec3(combinedAO), 1.0);"));
    }

    /// RCG-VAL-002 — the eligible-pixel mask view is named, parseable, user-selectable and drawn by the
    /// main pass from the GI material predicate, with alpha-blended coverage removed for scoring.
    #[test]
    fn the_gi_eligible_view_shares_the_gate_predicate() {
        assert_eq!("gi_eligible".parse(), Ok(RenderDebugMode::GiEligible));
        assert_eq!("eligible".parse(), Ok(RenderDebugMode::GiEligible));
        assert!(RenderDebugMode::USER_MODES.contains(&RenderDebugMode::GiEligible));
        let frag = include_str!("../../shaders/triangle.frag");
        assert!(frag.contains("bool viewGiEligible = debugMode == RENDER_DEBUG_GI_ELIGIBLE;"));
        assert!(frag.contains("} else if (viewGiEligible) {"), "the main pass must draw the view");
        assert!(
            frag.contains("bool giMaterialEligible = giRayEnabled")
                && frag.contains("bool giMaskEligible = giMaterialEligible && !alphaBlendFrag;")
                && frag.contains("bool giTransportEligible = giMaterialEligible")
                && frag.contains("outColor = vec4(vec3(giMaskEligible ? 1.0 : 0.0), 1.0);"),
            "the mask must use material eligibility and exclude blended coverage"
        );
        // The mask is the material conditions only: no budget, fade or footprint term.
        let predicate = frag.split("bool giMaterialEligible").nth(1).unwrap().split(';').next().unwrap();
        for forbidden in ["rayBudget", "giFade", "rtLOD", "giDist"] {
            assert!(!predicate.contains(forbidden), "eligibility must not depend on {forbidden}");
        }
    }

    #[test]
    fn armed_probe_without_fragment_decodes_as_completed_no_fragment_result() {
        let record = crate::vulkan::scene_buffer::GpuSelectedRayProbe::armed(7, [12, 34]);
        let result = SelectedRayProbeResult::from_gpu(record);
        assert_eq!(result.generation, 7);
        assert_eq!(result.pixel, [12, 34]);
        assert!(!result.fragment_captured);
        assert!(!result.ray_valid);
        assert_eq!(result.selected_light_index, None);
    }

    #[test]
    fn ready_probe_decodes_indices_geometry_visibility_and_light_record() {
        let mut record = crate::vulkan::scene_buffer::GpuSelectedRayProbe::armed(9, [2, 3]);
        record.control[1] = crate::vulkan::scene_buffer::GpuSelectedRayProbe::STATUS_READY;
        record.ids = [5, 0x13, 42, 1];
        record.origin_tmin = [1.0, 2.0, 3.0, 0.0];
        record.direction_tmax = [0.0, 1.0, 0.0, 99.0];
        record.hit_visibility = [17.0, 0.2, 0.4, 0.6];
        record.light_params = [7.0, 8.0, 9.0, 10.0];
        let result = SelectedRayProbeResult::from_gpu(record);
        assert!(result.fragment_captured);
        assert!(result.ray_valid);
        assert_eq!(result.selected_light_index, Some(5));
        assert_eq!(result.visibility_mask, 0x13);
        assert_eq!(result.committed_hit_instance, Some(42));
        assert_eq!(result.committed_hit_distance, Some(17.0));
        assert_eq!(result.averaged_visibility, [0.2, 0.4, 0.6]);
        assert_eq!(result.light_params, [7.0, 8.0, 9.0, 10.0]);
    }

    /// HAIR-TAN-004 / HAIR-OBS-006 — the strand view is named and selectable, it draws the same strand direction the frame header builds, and
    /// the lobe view tells `fibre` from `fibre-fallback`.
    #[test]
    fn the_hair_views_read_the_class_and_the_shared_strand_frame() {
        assert_eq!("hair_tangent".parse(), Ok(RenderDebugMode::HairTangent));
        assert!(RenderDebugMode::USER_MODES.contains(&RenderDebugMode::HairTangent));
        let frag = include_str!("../../shaders/triangle.frag");
        assert!(frag.contains("bool isHair = (mat.materialFlags & MAT_FLAG_HAIR) != 0u;"));
        assert!(frag.contains("hairHasFrame = hairStrandDirection("));
        assert!(frag.contains("authoredVertexNormal, fragTangent, N, hairStrand);"));
        assert!(frag.contains("} else if (viewHairTangent) {"), "the main pass must draw the view");
        assert!(
            frag.contains("(hairHasFrame ? vec3(0.10, 0.85, 0.20) : vec3(0.05, 0.85, 0.85))"),
            "fibre and fibre-fallback are two lobe categories"
        );
    }
}
