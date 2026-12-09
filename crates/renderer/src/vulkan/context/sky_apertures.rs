//! Sky-aperture selection for the composite pass (VLM-INT-005): which marked openings reach the GPU
//! when a cell carries more than the composite UBO holds, and the once-per-cell log when some do not.
//! Split out of `frame_params.rs` (#5089's file budget) with its tests. Also the interior sky
//! mode and the aperture planes the main pass's GI escape reads (M-LIGHT RLT-IBL-006).
use super::super::composite::CompositeSkyAperture;

/// A fog volume that marks an interior's sky opening: a box or cone light
/// shaft authored as an aperture (`profile_params.w`). The composite's sky
/// mask and the main pass's GI escape (RLT-IBL-006) select openings with this
/// one predicate.
pub(super) fn is_sky_aperture(volume: &super::super::volumetrics::GpuFogVolume) -> bool {
    (volume.center_shape[3] == crate::shader_constants::FOG_VOLUME_SHAPE_BOX as f32
        || volume.center_shape[3] == crate::shader_constants::FOG_VOLUME_SHAPE_CONE as f32)
        && (volume.profile_params[0] - super::super::volumetrics::FOG_VOLUME_PROFILE_LIGHT_SHAFT).abs()
            < 0.5
        && volume.profile_params[3] >= 0.5
}

/// The aperture planes the main pass tests an escaping GI ray against
/// (set 1 / binding 27, RLT-IBL-006): in a bounded-aperture interior, the
/// openings nearest the camera, each its source plane relative to the render
/// origin. Elsewhere none: a Show Sky interior's every escape sees the sky, and
/// a sealed room (an outdoor palette with no marked opening, which is mode 2 with
/// an empty list) has no escape that does.
///
/// The planes are insertion-sorted into `out` by [`NearestApertures`], the way the
/// composite's are: nothing is collected per frame (#7964). Returns how many of
/// `out`'s first entries are the planes, nearest first.
pub(super) fn gi_sky_aperture_planes(
    sky_params: &super::types::SkyParams,
    volumes: &[super::super::volumetrics::GpuFogVolume],
    camera_pos: [f32; 3],
    render_origin: byroredux_core::math::Vec3,
    out: &mut [super::super::scene_buffer::GpuSkyAperturePlane; super::super::composite::MAX_SKY_APERTURES],
) -> usize {
    use byroredux_core::math::Vec3;
    if interior_sky_mode(sky_params) < crate::shader_constants::INTERIOR_SKY_BOUNDED as f32 {
        return 0;
    }
    let camera = Vec3::from_array(camera_pos);
    let mut nearest = NearestApertures::new(&mut out[..]);
    for volume in volumes.iter().filter(|volume| is_sky_aperture(volume)) {
        let centre = Vec3::from_slice(&volume.center_shape[..3]);
        let half = &volume.half_extents_extinction;
        if !(centre.is_finite() && half[0] > 0.0 && half[1] > 0.0) {
            continue;
        }
        let rel = centre - render_origin;
        nearest.push(
            (centre - camera).length_squared(),
            super::super::scene_buffer::GpuSkyAperturePlane {
                center: [rel.x, rel.y, rel.z, 0.0],
                half_extents: [half[0], half[1], 0.0, 0.0],
                inverse_rotation: volume.inverse_rotation,
            },
        );
    }
    nearest.finish().0
}

/// The interior sky mode: 0 none (an exterior, or an interior with no outdoor
/// palette, which in production means no `SkyParamsRes`), 1 Show Sky (the whole
/// cell is open to the sky), 2 an interior with an outdoor palette (every cell
/// that has a `SkyParamsRes`, `build_sky_params`), whose sky shows only through
/// marked openings; a sealed room is mode 2 with no openings. The composite packs it into
/// `sky_lower.w`; the main pass reads it as `CameraUBO.interiorSky.x` so a GI
/// path that leaves the cell reads the same sky the composite paints
/// (M-LIGHT RLT-IBL-006). One function so the two cannot disagree.
pub(super) fn interior_sky_mode(sky_params: &super::types::SkyParams) -> f32 {
    use crate::shader_constants::{INTERIOR_SKY_BOUNDED, INTERIOR_SKY_NONE, INTERIOR_SKY_SHOW_SKY};
    (if sky_params.is_exterior {
        INTERIOR_SKY_NONE
    } else if sky_params.interior_show_sky {
        INTERIOR_SKY_SHOW_SKY
    } else if sky_params.portal_outdoor_sky.is_some() {
        INTERIOR_SKY_BOUNDED
    } else {
        INTERIOR_SKY_NONE
    }) as f32
}


/// VLM-INT-005: keep the apertures nearest the camera, as many as `out` holds, in nearest-first order,
/// and count how many were dropped. Each [`Self::push`] carries the aperture's squared distance to the
/// camera; ties keep their submission order, so which one survives a tie is stable from frame to frame,
/// and `total_cmp` orders NaN last, so a degenerate distance is the first thing dropped.
///
/// The survivors are insertion-sorted straight into `out` with their distances beside them on the
/// stack: no per-frame candidate vector (#6841; #6753 removed the second one).
pub(super) struct NearestApertures<'a, T: Copy = CompositeSkyAperture> {
    out: &'a mut [T],
    distances: [f32; super::super::composite::MAX_SKY_APERTURES],
    kept: usize,
    dropped: usize,
}

impl<'a, T: Copy> NearestApertures<'a, T> {
    /// The cap is `out.len()`, at most `MAX_SKY_APERTURES`.
    pub(super) fn new(out: &'a mut [T]) -> Self {
        let cap = out.len().min(super::super::composite::MAX_SKY_APERTURES);
        Self { out: &mut out[..cap], distances: [0.0; super::super::composite::MAX_SKY_APERTURES], kept: 0, dropped: 0 }
    }

    pub(super) fn push(&mut self, distance_sq: f32, aperture: T) {
        let cap = self.out.len();
        // After every kept aperture at or nearer this distance: equal distances keep submission order.
        let at = self.distances[..self.kept].partition_point(|kept| kept.total_cmp(&distance_sq).is_le());
        if at >= cap {
            self.dropped += 1;
            return;
        }
        if self.kept == cap {
            // Full: the farthest survivor makes room.
            self.dropped += 1;
        } else {
            self.kept += 1;
        }
        self.distances.copy_within(at..self.kept - 1, at + 1);
        self.out.copy_within(at..self.kept - 1, at + 1);
        self.distances[at] = distance_sq;
        self.out[at] = aperture;
    }

    /// `(kept, dropped)`; the first `kept` entries of `out` are the survivors, nearest first.
    pub(super) fn finish(self) -> (usize, usize) {
        (self.kept, self.dropped)
    }
}

/// Per-renderer state keyed by the current cell root, not the number dropped.
/// A root changes on a cell load; `None` also separates interior visits across
/// exterior or loading frames. Count changes within one cell do not re-log.
#[derive(Default)]
pub(super) struct ApertureOverflowLog {
    cell: Option<u32>,
    reported: bool,
}

impl ApertureOverflowLog {
    fn should_report(&mut self, cell: Option<u32>, dropped: usize) -> bool {
        if self.cell != cell {
            self.cell = cell;
            self.reported = false;
        }
        if dropped == 0 || self.reported {
            return false;
        }
        self.reported = true;
        true
    }

    pub(super) fn note(&mut self, cell: Option<u32>, dropped: usize, kept: usize) {
        if !self.should_report(cell, dropped) {
            return;
        }
        log::warn!(
            "sky apertures over capacity: {dropped} marked opening(s) dropped, kept the {kept} nearest \
             the camera (MAX_COMPOSITE_SKY_APERTURES, VLM-INT-005)"
        );
    }
}

#[cfg(test)]
mod sky_aperture_overflow_tests {
        use super::*;

    /// An aperture tagged by `id` in a field the selection never touches.
    fn tagged(distance_sq: f32, id: f32) -> (f32, CompositeSkyAperture) {
        (distance_sq, CompositeSkyAperture { half_extents: [id, 0.0, 0.0, 0.0], ..Default::default() })
    }

    /// `NearestApertures` against a `cap`-long output, as the Vec-returning shape the cases read.
    fn nearest(candidates: Vec<(f32, CompositeSkyAperture)>, cap: usize) -> (Vec<CompositeSkyAperture>, usize) {
        let mut out = vec![CompositeSkyAperture::default(); cap];
        let mut nearest = NearestApertures::new(&mut out);
        for (distance_sq, aperture) in candidates {
            nearest.push(distance_sq, aperture);
        }
        let (kept, dropped) = nearest.finish();
        out.truncate(kept);
        (out, dropped)
    }

    fn ids(apertures: &[CompositeSkyAperture]) -> Vec<f32> {
        apertures.iter().map(|a| a.half_extents[0]).collect()
    }

    /// VLM-INT-005: over the cap, the apertures nearest the camera survive, not the ones that came
    /// last, and the count dropped is reported.
    #[test]
    fn the_nearest_apertures_survive_the_cap() {
        // Submission order is deliberately the reverse of distance: the old loop would have kept the
        // farthest three.
        let candidates = (0..6).map(|i| tagged(100.0 - i as f32 * 10.0, i as f32)).collect();
        let (kept, dropped) = nearest(candidates, 3);
        assert_eq!(dropped, 3);
        assert_eq!(ids(&kept), [5.0, 4.0, 3.0], "nearest first");
    }

    #[test]
    fn under_the_cap_nothing_is_dropped_and_the_order_is_nearest_first() {
        let (kept, dropped) = nearest(vec![tagged(9.0, 0.0), tagged(1.0, 1.0), tagged(4.0, 2.0)], 8);
        assert_eq!((dropped, ids(&kept)), (0, vec![1.0, 2.0, 0.0]));
        let (none, dropped) = nearest(Vec::new(), 8);
        assert_eq!((none.len(), dropped), (0, 0));
    }

    /// Equal distances keep their submission order, so the survivor of a tie cannot flicker, and a
    /// non-finite distance is the first thing dropped.
    #[test]
    fn ties_are_stable_and_a_degenerate_distance_goes_first() {
        let candidates = vec![tagged(5.0, 0.0), tagged(f32::NAN, 1.0), tagged(5.0, 2.0), tagged(5.0, 3.0)];
        let (kept, dropped) = nearest(candidates, 3);
        assert_eq!(dropped, 1);
        assert_eq!(ids(&kept), [0.0, 2.0, 3.0]);
    }

    /// The selection matches a full stable sort for any submission order, including evictions from a
    /// full output and ties across the cap boundary.
    #[test]
    fn the_selection_matches_a_stable_sort() {
        let distances = [7.0, 3.0, 3.0, 9.0, 1.0, 3.0, 8.0, 0.5, 3.0, 2.0, 7.0];
        for cap in 0..=distances.len() + 1 {
            let candidates: Vec<_> = distances.iter().enumerate().map(|(i, d)| tagged(*d, i as f32)).collect();
            let mut sorted = candidates.clone();
            sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
            let want: Vec<f32> = sorted.iter().take(cap).map(|(_, a)| a.half_extents[0]).collect();
            let (kept, dropped) = nearest(candidates, cap);
            assert_eq!(ids(&kept), want, "cap {cap}");
            assert_eq!(dropped, distances.len().saturating_sub(cap));
        }
    }

    /// A new cell with the same overflow logs, while changes inside one cell do not.
    #[test]
    fn an_overflow_logs_once_per_cell_even_when_counts_match() {
        let mut log = ApertureOverflowLog::default();
        assert!(!log.should_report(Some(1), 0));
        assert!(log.should_report(Some(1), 7));
        assert!(!log.should_report(Some(1), 9));
        assert!(!log.should_report(Some(1), 0));
        assert!(!log.should_report(Some(1), 7));
        assert!(log.should_report(Some(2), 7));
        assert!(!log.should_report(None, 0));
        assert!(log.should_report(Some(2), 7));
    }
}

#[cfg(test)]
mod gi_sky_aperture_tests {
    use super::*;
    use crate::vulkan::context::types::SkyParams;
    use crate::vulkan::scene_buffer::GpuSkyAperturePlane;
    use crate::vulkan::volumetrics::{GpuFogVolume, FOG_VOLUME_PROFILE_LIGHT_SHAFT};
    use byroredux_core::math::Vec3;

    /// `gi_sky_aperture_planes` as the Vec the cases read.
    fn gi_planes(
        sky_params: &SkyParams,
        volumes: &[GpuFogVolume],
        camera_pos: [f32; 3],
        render_origin: Vec3,
    ) -> Vec<GpuSkyAperturePlane> {
        let mut out = [GpuSkyAperturePlane::default(); crate::vulkan::composite::MAX_SKY_APERTURES];
        let n = gi_sky_aperture_planes(sky_params, volumes, camera_pos, render_origin, &mut out);
        out[..n].to_vec()
    }

    /// #7964 — more openings than the cap keep the nearest, nearest first, as the composite's do.
    #[test]
    fn gi_planes_over_the_cap_keep_the_nearest() {
        let bounded = SkyParams {
            is_exterior: false,
            portal_outdoor_sky: Some(outdoor().into()),
            ..SkyParams::default()
        };
        let cap = crate::vulkan::composite::MAX_SKY_APERTURES;
        let volumes: Vec<GpuFogVolume> = (0..cap + 5).map(|i| window(1000.0 - i as f32)).collect();
        let planes = gi_planes(&bounded, &volumes, [0.0; 3], Vec3::ZERO);
        assert_eq!(planes.len(), cap);
        assert_eq!(planes[0].center[0], 1000.0 - (cap + 4) as f32, "the nearest of all of them first");
        assert!(planes.windows(2).all(|w| w[0].center[0] <= w[1].center[0]));
    }

    fn window(x: f32) -> GpuFogVolume {
        let mut volume = GpuFogVolume {
            center_shape: [x, 200.0, 300.0, crate::shader_constants::FOG_VOLUME_SHAPE_BOX as f32],
            half_extents_extinction: [10.0, 20.0, 5.0, 0.0],
            inverse_rotation: [0.0, 0.0, 0.0, 1.0],
            ..Default::default()
        };
        volume.profile_params[0] = FOG_VOLUME_PROFILE_LIGHT_SHAFT;
        volume.profile_params[3] = 1.0;
        volume
    }

    fn outdoor() -> SkyParams {
        SkyParams { is_exterior: true, ..SkyParams::default() }
    }

    /// TD7-2026-11-28-03: the GLSL decodes the mode only through `include/interior_sky.glsl`, whose thresholds are
    /// midpoints of the `INTERIOR_SKY_*` constants. A consumer comparing the lane to a bare number would classify a
    /// room by its own copy of the numbering.
    #[test]
    fn shaders_decode_the_interior_sky_mode_only_through_the_named_predicates() {
        for (name, source) in [
            ("composite.frag", include_str!("../../../shaders/composite.frag")),
            ("lighting.glsl", include_str!("../../../shaders/include/lighting.glsl")),
            ("sky.glsl", include_str!("../../../shaders/include/sky.glsl")),
        ] {
            for line in source.lines().map(|line| line.split("//").next().unwrap_or("")) {
                for lane in ["sky_lower.w", "interiorSky.x"] {
                    for (at, _) in line.match_indices(lane) {
                        let after = line[at + lane.len()..].trim_start();
                        let compared = after.starts_with('<') || after.starts_with('>') || after.starts_with("==");
                        assert!(!compared, "{name}: `{lane}` is compared to a bare number; use the interiorSky* predicates");
                    }
                }
            }
        }
        let predicates = include_str!("../../../shaders/include/interior_sky.glsl");
        for constant in ["INTERIOR_SKY_SHOW_SKY", "INTERIOR_SKY_BOUNDED"] {
            assert!(predicates.contains(constant), "interior_sky.glsl no longer reads {constant}");
        }
    }

    /// RLT-IBL-006: the camera and the composite read one sky mode.
    #[test]
    fn interior_sky_mode_matches_the_composite_lanes() {
        use crate::shader_constants::{INTERIOR_SKY_BOUNDED, INTERIOR_SKY_NONE, INTERIOR_SKY_SHOW_SKY};
        assert_eq!(interior_sky_mode(&outdoor()), INTERIOR_SKY_NONE as f32);
        // No outdoor palette at all: only a harness with no `SkyParamsRes` builds this
        // (`build_sky_params` gives every loaded interior one, #7391).
        let no_outdoor_palette = SkyParams { is_exterior: false, ..SkyParams::default() };
        assert_eq!(interior_sky_mode(&no_outdoor_palette), INTERIOR_SKY_NONE as f32);
        let show_sky = SkyParams { is_exterior: false, interior_show_sky: true, ..SkyParams::default() };
        assert_eq!(interior_sky_mode(&show_sky), INTERIOR_SKY_SHOW_SKY as f32);
        let bounded = SkyParams {
            is_exterior: false,
            portal_outdoor_sky: Some(outdoor().into()),
            ..SkyParams::default()
        };
        assert_eq!(interior_sky_mode(&bounded), INTERIOR_SKY_BOUNDED as f32);
        // A sealed room is the same mode with no openings: it reads mode 2 and uploads no planes,
        // so a GI escape falls through to the authored ambient exactly as mode 0 would (#7391).
        assert!(gi_planes(&bounded, &[], [0.0; 3], Vec3::ZERO).is_empty());
    }

    /// Only a bounded-aperture interior uploads planes, marked openings only,
    /// relative to the render origin and nearest the camera first.
    #[test]
    fn gi_planes_are_the_marked_openings_nearest_first() {
        let bounded = SkyParams {
            is_exterior: false,
            portal_outdoor_sky: Some(outdoor().into()),
            ..SkyParams::default()
        };
        let mut unmarked = window(0.0);
        unmarked.profile_params[3] = 0.0;
        let volumes = [window(500.0), unmarked, window(50.0)];
        let origin = Vec3::new(10.0, 0.0, 0.0);
        let planes = gi_planes(&bounded, &volumes, [0.0, 200.0, 300.0], origin);
        assert_eq!(planes.len(), 2, "the unmarked beam is not an opening");
        assert_eq!(planes[0].center[0], 40.0, "nearest first, relative to the render origin");
        assert_eq!(planes[1].center[0], 490.0);
        assert_eq!(planes[0].half_extents[..2], [10.0, 20.0]);
        let show_sky = SkyParams { is_exterior: false, interior_show_sky: true, ..SkyParams::default() };
        assert!(gi_planes(&show_sky, &volumes, [0.0; 3], origin).is_empty());
        assert!(gi_planes(&outdoor(), &volumes, [0.0; 3], origin).is_empty());
    }
}
