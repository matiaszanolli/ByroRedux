//! Ground-cover preparation for the frame driver: the per-frame scatter and
//! model-tier inputs, the terrain detail atlas and the sampling-bench
//! drivers. `render_one_frame` decides when each runs.

use byroredux_core::ecs::components::groundcover::{GroundCoverDimmer, WindField};
use byroredux_core::ecs::DeltaTime;
use byroredux_renderer::shader_constants::GROUNDCOVER_DETAIL_ATLAS_EDGE;

/// #4052 — EXAL ground cover §11.1. Stand the harness up on the first frame
/// with a device, then publish this frame's resident exterior terrain cells.
/// Both are no-ops without `--bench-groundcover-sampling`. (Extracted from
/// `render_one_frame` to keep it inside its size pin, #5096 / #6143.)
pub(super) fn drive_groundcover_bench(
    config: Option<crate::bench::GroundcoverBenchConfig>,
    started: &mut bool,
    world: &byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::VulkanContext,
) {
    let Some(config) = config else {
        return;
    };
    if !*started {
        *started = true;
        if let Err(error) =
            ctx.enable_groundcover_bench(config.samples_per_thread, config.blades_per_chunk)
        {
            log::error!("--bench-groundcover-sampling: setup failed: {error:#}");
        }
    }
    ctx.set_groundcover_bench_cells(collect_groundcover_bench_cells(world));
}

/// Ensure the terrain-side Tier-3 detail atlas represents the active engine
/// blade palette. It is a persistent bindless allocation whose image is
/// replaced in place when a worldspace changes palette; terrain tiles receive
/// the handle through their existing SSBO row.
fn publish_groundcover_detail_atlas(
    world: &byroredux_core::ecs::World,
    atlas_state: &mut Option<(u32, u64)>,
    ctx: &mut byroredux_renderer::VulkanContext,
) {
    // #4609 — signature first, O(species): the steady-state frame reuses
    // the published image in place and never builds the pixel buffer (and
    // its per-texel `powf` calls) just to compare a signature against it.
    let (signature, species_count) =
        crate::render::groundcover::groundcover_detail_atlas_signature(world);
    if let Some((handle, cached)) = *atlas_state
        && cached == signature {
            ctx.set_groundcover_detail_atlas(handle, species_count);
            return;
        }
    let atlas = crate::render::groundcover::build_groundcover_detail_atlas(world);
    let edge = GROUNDCOVER_DETAIL_ATLAS_EDGE;
    let height = edge * atlas.species_count.max(1);
    if ctx.allocator.is_none() {
        return;
    }
    let upload_ctx = byroredux_renderer::upload_ctx!(ctx);
    let handle = match *atlas_state {
        Some((handle, signature)) if signature == atlas.signature => handle,
        Some((handle, _)) => {
            match ctx
                .texture_registry
                .update_rgba(upload_ctx, handle, edge, height, &atlas.pixels)
            {
                Ok(()) => {
                    *atlas_state = Some((handle, atlas.signature));
                    handle
                }
                Err(error) => {
                    log::warn!(target: "engine::groundcover", "failed to refresh Tier-3 detail atlas: {error:#}");
                    return;
                }
            }
        }
        None => match ctx
            .texture_registry
            .register_rgba(upload_ctx, edge, height, &atlas.pixels)
        {
            Ok(handle) => {
                *atlas_state = Some((handle, atlas.signature));
                handle
            }
            Err(error) => {
                log::warn!(target: "engine::groundcover", "failed to create Tier-3 detail atlas: {error:#}");
                return;
            }
        },
    };
    ctx.set_groundcover_detail_atlas(handle, atlas.species_count);
}

/// The ground-cover scratch `render_one_frame` lends to
/// [`collect_and_prepare_groundcover`], as disjoint borrows of `App`'s own
/// fields.
///
/// #4342 — a bundle rather than ten parameters: the collection runs inside
/// `if let Some(ref mut ctx) = self.renderer`, so the helper cannot take
/// `&mut self`, and ten separate `&mut` arguments would exceed the
/// argument-count lint. Regrouping these onto `App` itself is #3736's
/// subject, not this one's.
pub(super) struct GroundCoverScratch<'a> {
    pub(super) residency: &'a mut crate::render::groundcover::GroundCoverResidency,
    pub(super) collect: &'a mut crate::render::groundcover::GroundCoverCollectScratch,
    pub(super) cells: &'a mut Vec<byroredux_renderer::vulkan::groundcover::GpuGroundCoverCell>,
    pub(super) chunks: &'a mut Vec<byroredux_renderer::vulkan::groundcover::GpuGroundCoverChunk>,
    pub(super) species: &'a mut Vec<byroredux_renderer::vulkan::groundcover::GpuGroundCoverSpecies>,
    pub(super) species_table: &'a mut Vec<u32>,
    pub(super) species_table_signature: &'a mut u64,
    pub(super) disturbers: &'a mut Vec<byroredux_renderer::vulkan::groundcover::GpuGroundCoverDisturber>,
    pub(super) detail_atlas: &'a mut Option<(u32, u64)>,
    pub(super) truncation_logged: &'a mut bool,
    pub(super) debug_points: bool,
    pub(super) off: bool,
}

/// #4413 — hand the ground-cover model tier this frame's records, selection
/// table and template shapes. Runs every frame the tier exists, so a frame
/// without authored cover (an interior, `--groundcover-off`) clears it.
// One caller (render_one_frame) handing its own locals through; the
// arguments are the frame's mutable ground-cover state in slot order and
// a struct would only rename them (#5849).
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_groundcover_models(
    world: &byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::vulkan::context::VulkanContext,
    template_draws: &mut [(u32, byroredux_renderer::vulkan::context::DrawCommand)],
    records: &mut Vec<byroredux_renderer::vulkan::groundcover_models::GpuGroundCoverModelRecord>,
    table: &mut Vec<u32>,
    cell_covers: &[crate::render::groundcover::CellCoverMasks],
    records_key: &mut Option<crate::render::groundcover::GroundCoverModelRecordsKey>,
    off: bool,
) {
    use byroredux_renderer::vulkan::groundcover_models::GroundCoverModelFrame;
    if ctx.exterior.groundcover_models.is_none() {
        return;
    }
    let spacing = if off {
        records.clear();
        table.clear();
        *records_key = None;
        None
    } else {
        // #4922 — re-derived only when the installed cover changes;
        // #4906 — or when the placeable set changes (shapes streamed in or
        // a model failed), because the selection table weights by it.
        crate::render::groundcover::collect_groundcover_model_records(
            world,
            template_draws,
            records,
            table,
            records_key,
        )
    };
    // #4906 — `table` is the tier's selection buffer: the per-record weights
    // (cached with the records) then this frame's per-cell cover masks, in
    // `gcCells[]` order. Rebuilt past the weights every frame, because the
    // resident cell set is not part of the records' key.
    table.truncate(byroredux_renderer::shader_constants::GROUNDCOVER_MODEL_COVER_REGION as usize);
    if spacing.is_some() {
        for masks in cell_covers {
            table.extend_from_slice(masks);
        }
    }
    // Shapes grouped by record, each record's shapes in spawn order. Passed
    // to the tier as is — no per-frame adapter Vec (#4922).
    template_draws.sort_unstable_by_key(|(record, draw)| (*record, draw.entity_id));
    ctx.prepare_groundcover_models(&GroundCoverModelFrame {
        records,
        selection: table,
        shapes: if spacing.is_some() { template_draws } else { &[] },
        grid_spacing: spacing.unwrap_or(0.0),
        // #6027 — authored texture→grass links put the densities in the
        // affinities already: the field must not apply them a second time.
        authored_density_in_pick: crate::render::groundcover::authored_cover_is_localised(world),
    });
}

/// EXAL ground cover (#4054/#4055): collect this frame's chunks, species,
/// disturbers and wind, then hand the scatter its input.
///
/// Extracted from `render_one_frame` under #4342.
pub(super) fn collect_and_prepare_groundcover(
    world: &byroredux_core::ecs::World,
    ctx: &mut byroredux_renderer::vulkan::context::VulkanContext,
    frame: &crate::render::RenderFrameView,
    gc: GroundCoverScratch<'_>,
) {
    if ctx.exterior.groundcover.is_some() && !gc.off {
        let groundcover_dt = world.try_resource::<DeltaTime>().map_or(0.0, |dt| dt.0);
        // The horizontal half field of view the view wedge is cut from:
        // `tan(h/2) = tan(v/2) * aspect`.
        let (render_width, render_height) = ctx.swapchain_extent();
        let aspect = render_width as f32 / (render_height as f32).max(1.0);
        let half_fov_x = ((frame.camera_fov_y * 0.5).tan() * aspect).atan();
        let chunks_truncated = crate::render::groundcover::collect_groundcover_frame(
            world,
            &ctx.mesh_registry,
            byroredux_core::math::Vec3::from_array(frame.camera_pos),
            byroredux_core::math::Vec3::from_array(frame.cam_forward),
            half_fov_x,
            groundcover_dt,
            gc.residency,
            gc.collect,
            gc.cells,
            gc.chunks,
        );
        if chunks_truncated != 0 {
            if !*gc.truncation_logged {
                log::warn!(
                    target: "engine::groundcover",
                    "ground-cover cell table overflow: {chunks_truncated} resident chunks were not published; \
                     this is a capacity fault, not normal residency-ring fill-in"
                );
                *gc.truncation_logged = true;
            }
        } else {
            *gc.truncation_logged = false;
        }
        // #4057 — the per-weather grass dimmer, read live each frame
        // from the slot `weather_system` writes it into. Absent (every
        // non-Oblivion game, and any frame before weather resolves) is
        // neutral, not zero.
        let dimmer = world
            .try_resource::<GroundCoverDimmer>()
            .map(|d| *d)
            .unwrap_or(GroundCoverDimmer::NEUTRAL);
        publish_groundcover_detail_atlas(world, gc.detail_atlas, ctx);
        crate::render::groundcover::collect_groundcover_species(
            world,
            dimmer,
            gc.species,
        );
        // §7 — built from the same palette, in the same order and
        // truncation, so every entry names a species just collected.
        // #4609 — the table changes only with the palette or climate, so
        // the weights + sort rebuild run only when the O(species)
        // signature moves, not every frame (interiors included).
        let table_signature =
            crate::render::groundcover::groundcover_species_table_signature(world);
        if *gc.species_table_signature != table_signature {
            crate::render::groundcover::collect_groundcover_species_table(
                world,
                gc.species_table,
            );
            *gc.species_table_signature = table_signature;
        }
        // #4058 — §12.4's disturbers. Collected here rather than in
        // `build_render_data` for the same reason the chunks are: this
        // is where the frame's camera position is settled, and the
        // list is culled and sorted against it.
        crate::render::groundcover::collect_groundcover_disturbers(
            world,
            byroredux_core::math::Vec3::from_array(frame.camera_pos),
            gc.collect,
            gc.disturbers,
        );
        let frame_dt = world.try_resource::<DeltaTime>().map_or(0.0, |dt| dt.0);
        let wind = world
            .try_resource::<WindField>()
            .map(|w| *w)
            .unwrap_or(WindField::CALM);
        let time_seconds = world
            .try_resource::<byroredux_core::ecs::TotalTime>()
            .map_or(0.0, |t| t.0);
        // §6 keys blade widening to *projected pixel size*, not
        // distance: a blade narrower than a pixel flickers rather than
        // antialiasing, and thin high-contrast geometry is the case
        // TAA handles worst. That makes the widening resolution- and
        // FOV-dependent, so the factor has to come from the live
        // projection — a constant would be correct at exactly one
        // setting and shimmer at every other.
        let (_, render_height) = ctx.swapchain_extent();
        let pixels_per_unit_at_unit_depth =
            render_height as f32 * 0.5 / (frame.camera_fov_y * 0.5).tan().max(1.0e-4);
        let input = byroredux_renderer::vulkan::groundcover::GroundCoverFrame {
            cells: gc.cells,
            chunks: gc.chunks,
            species: gc.species,
            species_table: gc.species_table,
            camera_pos: frame.camera_pos,
            render_origin: frame.render_origin,
            wind: [
                wind.direction[0],
                wind.direction[1],
                wind.speed,
                wind.gust_amplitude,
            ],
            gust_frequency: wind.gust_frequency,
            time_seconds,
            pixels_per_unit_at_unit_depth,
            debug_points: gc.debug_points,
            disturbers: gc.disturbers,
            delta_seconds: frame_dt,
            chunks_truncated,
        };
        ctx.prepare_groundcover(&input);
    } else if ctx.exterior.groundcover.is_some() {
        // `--groundcover-off`. An empty chunk list is what `prepare`
        // already treats as "nothing to scatter", so the off switch is
        // the same code path an interior takes — no second branch in
        // the renderer that could drift from the live one.
        gc.cells.clear();
        gc.chunks.clear();
        gc.residency.clear();
        *gc.truncation_logged = false;
        gc.species.clear();
        let input = byroredux_renderer::vulkan::groundcover::GroundCoverFrame {
            cells: gc.cells,
            chunks: gc.chunks,
            species: gc.species,
            species_table: gc.species_table,
            camera_pos: frame.camera_pos,
            render_origin: frame.render_origin,
            wind: [0.0, 0.0, 0.0, 0.0],
            gust_frequency: 0.0,
            time_seconds: 0.0,
            pixels_per_unit_at_unit_depth: 1.0,
            debug_points: false,
            // `--groundcover-off` also stops the interaction field, so
            // the off switch really is off — no compute dispatch, no
            // trail decaying behind a feature that is not drawing.
            disturbers: &[],
            delta_seconds: 0.0,
            chunks_truncated: 0,
        };
        ctx.prepare_groundcover(&input);
    }
}

/// Resident exterior terrain cells for the §11.1 sampling bench (#4052).
///
/// This IS path A's "chunk-to-instance association" on the host side: a
/// ground-cover chunk finds its terrain vertices through the covering cell's
/// `GpuInstance.vertex_offset`, and nothing recorded which exterior cell a
/// terrain entity covered until `TerrainCellOrigin` landed. The mesh handle
/// travels rather than a resolved offset — `MeshRegistry` compacts, so the
/// renderer resolves it at dispatch time against the live registry.
///
/// Sorted by origin so the chunk records (and therefore path B's array
/// layers) are stable frame to frame: an unsorted ECS iteration order would
/// re-key the layers whenever the resident set changed, forcing a re-bake
/// that measured nothing but the shuffle.
fn collect_groundcover_bench_cells(
    world: &byroredux_core::ecs::World,
) -> Vec<byroredux_renderer::vulkan::context::GroundcoverBenchCellHandle> {
    use byroredux_core::ecs::MeshHandle;
    use byroredux_renderer::vulkan::context::GroundcoverBenchCellHandle;

    let Some(origin_q) = world.query::<crate::components::TerrainCellOrigin>() else {
        return Vec::new();
    };
    let Some(mesh_q) = world.query::<MeshHandle>() else {
        return Vec::new();
    };
    let mut cells: Vec<GroundcoverBenchCellHandle> = origin_q
        .iter()
        .filter_map(|(entity, origin)| {
            mesh_q.get(entity).map(|mesh| GroundcoverBenchCellHandle {
                origin_xz: origin.origin_xz,
                mesh_id: mesh.0,
            })
        })
        .collect();
    cells.sort_by(|a, b| {
        a.origin_xz[0]
            .total_cmp(&b.origin_xz[0])
            .then(a.origin_xz[1].total_cmp(&b.origin_xz[1]))
    });
    cells
}
