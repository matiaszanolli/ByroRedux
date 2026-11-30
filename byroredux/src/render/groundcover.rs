//! EXAL ground cover — the host half of the per-frame scatter input (#4054).
//!
//! §4 makes the 512-unit chunk the unit of dispatch, culling and LOD
//! selection. This walks the resident exterior terrain cells, subdivides each
//! into its 8×8 chunk grid, culls to the ground-cover radius, and produces the
//! two record arrays the scatter reads.
//!
//! The `GpuInstance.vertex_offset` locator is resolved here, every frame,
//! against the live `MeshRegistry` — never cached. #4052 settled that path
//! (read the global vertex SSBO directly rather than baking an attribute
//! texture) and the registry compacts, so a cached offset would silently point
//! into another mesh's vertices and grow grass out of a rock.

// #4607 — this file is the per-frame render path: every hashed collection
// here is FxHash end to end per the #2923 hot-path rule, and the
// per-frame intermediates live in caller/`GroundCoverResidency`-owned
// scratch (cleared, not reallocated) instead of fresh locals.
use rustc_hash::{FxHashMap, FxHashSet};

use byroredux_core::ecs::components::groundcover::{GroundCoverDimmer, GroundCoverPalette};
use byroredux_core::ecs::{MeshHandle, World};
use byroredux_core::math::Vec3;
use byroredux_renderer::shader_constants::{
    GROUNDCOVER_BLADES_PER_POINT, GROUNDCOVER_CHUNKS_PER_CELL_SIDE, GROUNDCOVER_CHUNK_UNITS, GROUNDCOVER_DETAIL_ATLAS_EDGE,
    GROUNDCOVER_DRAW_DISTANCE, GROUNDCOVER_INTERACTION_MAX_DISTURBERS,
    GROUNDCOVER_INTERACTION_HALF_LIFE_SECONDS, GROUNDCOVER_INTERACTION_UNITS,
    GROUNDCOVER_MAX_CHUNKS, GROUNDCOVER_MODEL_COVER_CELL_WORDS, GROUNDCOVER_MODEL_COVER_MASK_WORDS,
    GROUNDCOVER_MODEL_COVER_REGION, GROUNDCOVER_MODEL_MAX_RECORDS, TERRAIN_SPLAT_LAYERS,
};
use byroredux_renderer::vulkan::groundcover::{
    GpuGroundCoverCell, GpuGroundCoverChunk, GpuGroundCoverDisturber, GpuGroundCoverSpecies,
    CHUNKS_PER_CELL, MAX_GROUNDCOVER_CELLS, MAX_GROUNDCOVER_SPECIES,
};
use byroredux_renderer::MeshRegistry;

use crate::components::{TerrainCellOrigin, TerrainCoverInputs};

/// Half-diagonal of a chunk's XZ footprint — the radius of the sphere that
/// bounds it horizontally. Used to keep the distance cull conservative: a
/// chunk whose *centre* is past the draw distance can still have a near corner
/// inside it, and culling on the centre alone eats a visible wedge out of the
/// far edge of the field.
const CHUNK_BOUND_RADIUS: f32 = GROUNDCOVER_CHUNK_UNITS * std::f32::consts::FRAC_1_SQRT_2;

/// Chunks closer than this are resident whatever the camera faces: the ground
/// at the player's feet, which the bottom of the frame shows when looking down
/// and which a quick turn reaches first. Deliberately small — grass behind the
/// camera is never drawn.
const VIEW_NEAR_RADIUS: f32 = 1.5 * CHUNK_BOUND_RADIUS;
/// Extra half-angle past the horizontal field of view a chunk may sit at and
/// still be resident. This is the cache: a small turn finds its chunks already
/// scattered (and past their grow-in) instead of placing them in view. Kept
/// narrow on purpose — every degree of margin is scatter work for grass nobody
/// is looking at.
const VIEW_MARGIN_RADIANS: f32 = 20.0 * std::f32::consts::PI / 180.0;
/// Widest half-angle the wedge may take whatever the FOV (an ultrawide or a
/// user-raised FOV), so the resident set is bounded by `GROUNDCOVER_MAX_CHUNKS`
/// (`chunk_cap_covers_every_chunk_in_reach`). Past it the lateral edge of a
/// very wide view loses its far grass rather than the ring overflowing.
const VIEW_MAX_HALF_ANGLE: f32 = 90.0 * std::f32::consts::PI / 180.0;
/// When the camera looks (nearly) straight up or down its horizontal facing is
/// meaningless; every chunk inside this radius is wanted instead (a downward
/// view sees only the ground near the player, an upward one none at all).
const VIEW_VERTICAL_RADIUS: f32 = 2500.0;
/// `|forward.xz|` below this counts as looking vertically.
const VIEW_VERTICAL_FORWARD_XZ: f32 = 0.25;

/// Is a chunk in the camera's view wedge?
///
/// `forward_xz` is the camera's forward projected onto the ground plane (any
/// length), `to_chunk` the horizontal offset to the chunk's centre and
/// `half_fov_x` the horizontal half field of view. A chunk is wanted when its
/// bearing is within `half_fov_x + VIEW_MARGIN_RADIANS` (capped at
/// `VIEW_MAX_HALF_ANGLE`) of forward, widened by the angle the chunk's own
/// bounding disc subtends so a chunk with one corner in view is kept; and
/// always when inside `VIEW_NEAR_RADIUS`.
fn chunk_in_view_wedge(forward_xz: [f32; 2], to_chunk: [f32; 2], half_fov_x: f32) -> bool {
    let distance = (to_chunk[0] * to_chunk[0] + to_chunk[1] * to_chunk[1]).sqrt();
    if distance <= VIEW_NEAR_RADIUS {
        return true;
    }
    let forward_len = (forward_xz[0] * forward_xz[0] + forward_xz[1] * forward_xz[1]).sqrt();
    if forward_len < VIEW_VERTICAL_FORWARD_XZ {
        return distance <= VIEW_VERTICAL_RADIUS;
    }
    let cos_bearing =
        (forward_xz[0] * to_chunk[0] + forward_xz[1] * to_chunk[1]) / (forward_len * distance);
    let bearing = cos_bearing.clamp(-1.0, 1.0).acos();
    let allowance = (half_fov_x + VIEW_MARGIN_RADIANS).min(VIEW_MAX_HALF_ANGLE);
    let chunk_half_width = (CHUNK_BOUND_RADIUS / distance).min(1.0).asin();
    bearing <= allowance + chunk_half_width
}

/// A chunk that survived the distance and behind-camera culls, before the
/// per-frame caps are applied.
#[derive(Clone, Copy)]
pub(crate) struct ChunkCandidate {
    /// Position in the cull walk — origin-sorted cell, then row, then column.
    /// Survivors are emitted in this order, so a frame that stays under the
    /// cap produces exactly the chunk list it always did.
    order: usize,
    /// Index into the origin-sorted resident cell list.
    cell: usize,
    base_xz: [f32; 2],
    /// Horizontal camera distance to the chunk centre, as the cull measured it.
    horizontal: f32,
    /// Whether a freshly placed slot grows in from zero height. True only when
    /// the chunk's terrain cell was NOT resident last frame (a streamed-in cell
    /// or a teleport, where grass popping in is the artefact being masked); a
    /// chunk that merely turns into the view wedge in an already-resident cell
    /// appears at full height.
    grow_in: bool,
}

/// Identity of a resident chunk.  The base coordinate is integral in normal
/// terrain generation, but its bit representation is the actual renderer
/// identity: it is exactly what `chunk_seed` and the GPU record use.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
struct ChunkKey {
    x: u32,
    z: u32,
}

impl ChunkKey {
    fn from_base(base_xz: [f32; 2]) -> Self {
        Self {
            x: base_xz[0].to_bits(),
            z: base_xz[1].to_bits(),
        }
    }
}

/// Camera-centred ground-cover residency ring.
///
/// The blade SSBO is partitioned into equal slabs by the chunk record index.
/// Keeping a chunk in the same slot while it remains in the ring therefore
/// keeps its slab ownership stable; only eviction releases a slab.  The ring
/// itself is host-side because terrain-cell streaming is host-side too.
#[derive(Default)]
pub(crate) struct GroundCoverResidency {
    slots: Vec<Option<ChunkKey>>,
    entry_progress: Vec<f32>,
    /// #4607 — reconcile's intermediates, cleared on entry each frame so
    /// their allocations persist instead of rebuilding per exterior frame.
    desired: FxHashMap<ChunkKey, ChunkCandidate>,
    resident: FxHashSet<ChunkKey>,
    pending: Vec<(ChunkKey, ChunkCandidate)>,
    /// #4798 — the per-frame reconcile output itself is a persistent
    /// field: `reconcile` returns a borrow of it, so the caller's ~5 KB
    /// `Vec` is no longer a fresh allocation every exterior frame.
    placements: Vec<(usize, ChunkCandidate)>,
}

impl GroundCoverResidency {
    /// Start a fresh worldspace ring.  The next collection fills it through
    /// the normal placement budget rather than issuing a one-frame burst.
    pub(crate) fn clear(&mut self) {
        self.slots.clear();
        self.entry_progress.clear();
    }

    fn ensure_slot_count(&mut self) {
        // The ring holds the VIEW WEDGE's chunks, not a disc: its size is the
        // fixed GPU arena's slot count, bounded against the widest wedge by
        // `chunk_cap_covers_every_chunk_in_reach`.
        let required = GROUNDCOVER_MAX_CHUNKS as usize;
        self.slots.resize(required, None);
        self.entry_progress.resize(required, 0.0);
    }

    /// Reconcile ring slots with this frame's camera-centred desired set.
    ///
    /// The placement budget is the plan's cited starting value (24 chunks per
    /// frame): a teleport fills in over several frames instead of forcing one
    /// large scatter dispatch.  Existing residents are never re-slotted.
    fn reconcile(
        &mut self,
        candidates: &[ChunkCandidate],
        delta_seconds: f32,
    ) -> Vec<(usize, ChunkCandidate)> {
        const PLACEMENTS_PER_FRAME: usize = 24;

        self.ensure_slot_count();
        // #4607 — scratch fields, cleared (not reallocated) each frame.
        // #4798 — the old `wanted` key set was a duplicate of `desired`'s
        // key set (~135 inserts + lookups per frame); the eviction check
        // below reads `desired` directly.
        let desired = &mut self.desired;
        desired.clear();
        desired.extend(
            candidates
                .iter()
                .map(|candidate| (ChunkKey::from_base(candidate.base_xz), *candidate)),
        );

        for (index, slot) in self.slots.iter_mut().enumerate() {
            if slot.is_some_and(|key| !desired.contains_key(&key)) {
                *slot = None;
                self.entry_progress[index] = 0.0;
            }
        }

        // Reuse the cited interaction-field half-life as the bounded entry
        // ramp: it is already the renderer's established short temporal
        // response. New slots stay at zero until after this advance.
        let step = delta_seconds.clamp(0.0, 0.25) / GROUNDCOVER_INTERACTION_HALF_LIFE_SECONDS;
        for (slot, progress) in self.slots.iter().zip(&mut self.entry_progress) {
            if slot.is_some() {
                *progress = (*progress + step).min(1.0);
            }
        }

        let resident = &mut self.resident;
        resident.clear();
        resident.extend(self.slots.iter().flatten().copied());
        let pending = &mut self.pending;
        pending.clear();
        pending.extend(
            desired
                .iter()
                .filter(|(key, _)| !resident.contains(key))
                .map(|(key, candidate)| (*key, *candidate)),
        );
        pending.sort_by(|a, b| {
            a.1.horizontal
                .total_cmp(&b.1.horizontal)
                .then(a.1.order.cmp(&b.1.order))
        });

        let mut pending = pending.iter().copied();
        let mut placed = 0usize;
        for (slot_index, slot) in self.slots.iter_mut().enumerate() {
            if placed == PLACEMENTS_PER_FRAME {
                break;
            }
            if slot.is_none() {
                if let Some((key, candidate)) = pending.next() {
                    *slot = Some(key);
                    self.entry_progress[slot_index] = if candidate.grow_in { 0.0 } else { 1.0 };
                    placed += 1;
                } else {
                    break;
                }
            }
        }

        // #4798 — the output fills the persistent `placements` field and is
        // handed out with `mem::take`, so the caller's ~5 KB per-frame `Vec`
        // allocation is gone; the caller hands the buffer back through
        // [`Self::restore_placements`] when it is done reading it, keeping
        // the allocation across frames.
        self.placements.clear();
        self.placements.extend(
            self.slots
                .iter()
                .enumerate()
                .filter_map(|(slot, key)| {
                    let key = (*key)?;
                    // A slot can only contain a key from `desired`: stale
                    // slots were evicted above, and newly placed keys came
                    // from it.
                    desired
                        .get(&key)
                        .copied()
                        .map(|candidate| (slot, candidate))
                }),
        );
        std::mem::take(&mut self.placements)
    }

    /// #4798 — hand a [`Self::reconcile`] output buffer back so its
    /// allocation serves the next frame instead of being dropped.
    fn restore_placements(&mut self, placements: Vec<(usize, ChunkCandidate)>) {
        self.placements = placements;
    }

    fn entry_progress(&self, slot: usize) -> f32 {
        self.entry_progress.get(slot).copied().unwrap_or(0.0)
    }
}

/// Fit the culled chunk list to `cap`: keep the nearest chunks, then restore
/// walk order among the survivors. Returns how many were dropped (#4338).
///
/// Nearest-first for the reason the disturber list is sorted: whatever falls
/// off the end is lost, and losing the far rim of the field is the only
/// truncation that reads as distance. Walk order alone drops by cell origin —
/// west to east — so the grass on one side of the camera went instead.
#[cfg(test)]
fn keep_nearest_chunks(candidates: &mut Vec<ChunkCandidate>, cap: usize) -> u32 {
    if candidates.len() <= cap {
        return 0;
    }
    let dropped = candidates.len() - cap;
    candidates.sort_by(|a, b| {
        a.horizontal
            .total_cmp(&b.horizontal)
            .then(a.order.cmp(&b.order))
    });
    candidates.truncate(cap);
    candidates.sort_unstable_by_key(|candidate| candidate.order);
    dropped as u32
}

/// #5176 — write the model tier's LAYOUT visiting order: record `o` names the
/// `o`-th nearest chunk, active chunks by horizontal camera distance, vacant
/// slots last, slot index breaking ties. LAYOUT hands each record's plants
/// their instance ranks in this order and an over-budget grant keeps the
/// lowest ranks, so the cap thins the farthest chunks first instead of
/// whichever residency slots happen to come last.
fn assign_nearest_first_layout_order(chunks: &mut [GpuGroundCoverChunk], order: &mut [(f32, u32)]) {
    debug_assert_eq!(chunks.len(), order.len());
    order.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    for (chunk, &(_, slot)) in chunks.iter_mut().zip(order.iter()) {
        chunk.layout_order = slot;
    }
}

/// #4607 — the per-frame collection intermediates, caller-owned and
/// cleared on entry so their allocations persist across exterior frames
/// (the same pattern the output Vecs already follow).
#[derive(Default)]
pub(crate) struct GroundCoverCollectScratch {
    pub(crate) resident_cells: Vec<(EntityCell, [f32; 2])>,
    pub(crate) candidates: Vec<ChunkCandidate>,
    pub(crate) emitted: FxHashMap<usize, u32>,
    pub(crate) disturber_found: Vec<(f32, GpuGroundCoverDisturber)>,
    /// The actor behind each `disturber_found` row, so the capsule radius is read
    /// after the `GlobalTransform` guard is dropped (#3260 lock order).
    pub(crate) disturber_entities: Vec<byroredux_core::ecs::EntityId>,
    /// #5176 — (horizontal camera distance, slot) per chunk record, sorted
    /// into [`GpuGroundCoverChunk::layout_order`].
    pub(crate) layout_order: Vec<(f32, u32)>,
    /// #4906 — the model tier's cover masks, one entry per emitted cell, in
    /// the same order as the `cells` output (the shader indexes both with
    /// `GroundCoverChunk.cellIndex`).
    pub(crate) cell_covers: Vec<CellCoverMasks>,
    /// #4906 — the installed [`AuthoredCover`]'s record FormIDs (FormID
    /// order, capped at the tier's record limit), so the per-cell mask build
    /// resolves a `GNAM` FormID to a record index without holding the
    /// resource.
    ///
    /// [`AuthoredCover`]: byroredux_core::ecs::components::groundcover::AuthoredCover
    pub(crate) cover_form_ids: Vec<u32>,
    /// Terrain-cell origins (bit patterns) resident on the previous frame, and
    /// this frame's being built — a chunk grows in only in a cell that was not
    /// there before (`ChunkCandidate::grow_in`).
    pub(crate) previous_cells: FxHashSet<[u32; 2]>,
    pub(crate) current_cells: FxHashSet<[u32; 2]>,
}

/// #4906 — the authored records one cell's ground lists, as the model
/// shader's per-lane bitsets.
///
/// `form_ids` is the installed cover's record FormIDs in record order (FormID
/// order, so a binary search resolves a `GNAM` entry to its record index);
/// lane 0 takes the BTXT base's list and lane `i + 1` splat layer `i`'s —
/// the order the vertex splat lanes use. A `GNAM` entry that names no placeable
/// record (a `GRAS` the translate dropped, or past the tier's record limit)
/// sets nothing.
///
/// When the load order authors no texture→grass link at all (`localised ==
/// false`) every lane names every record, which makes the shader's choice the
/// climate-only global mix rather than growing nothing.
pub(crate) fn cover_masks_for_cell(
    form_ids: &[u32],
    localised: bool,
    base: &[u32],
    layers: &[Vec<u32>; TERRAIN_SPLAT_LAYERS as usize],
) -> CellCoverMasks {
    const WORDS: usize = GROUNDCOVER_MODEL_COVER_MASK_WORDS as usize;
    let mut masks: CellCoverMasks = [0; GROUNDCOVER_MODEL_COVER_CELL_WORDS as usize];
    let count = form_ids.len().min(GROUNDCOVER_MODEL_MAX_RECORDS as usize);
    if !localised {
        for lane in masks.as_chunks_mut::<WORDS>().0 {
            for record in 0..count {
                lane[record / 32] |= 1 << (record % 32);
            }
        }
        return masks;
    }
    let lists = std::iter::once(base).chain(layers.iter().map(Vec::as_slice));
    for (lane, list) in masks.as_chunks_mut::<WORDS>().0.iter_mut().zip(lists) {
        for grass in list {
            if let Ok(record) = form_ids[..count].binary_search(grass) {
                lane[record / 32] |= 1 << (record % 32);
            }
        }
    }
    masks
}

/// Whether the installed [`AuthoredCover`] carries texture→grass links
/// (`localised`), so the model tier's cell affinities already hold the authored
/// densities and its placement field must not apply the affinity again (#6027).
///
/// [`AuthoredCover`]: byroredux_core::ecs::components::groundcover::AuthoredCover
pub(crate) fn authored_cover_is_localised(world: &World) -> bool {
    world
        .try_resource::<byroredux_core::ecs::components::groundcover::AuthoredCover>()
        .is_some_and(|authored| authored.localised)
}

/// Collect this frame's ground-cover scatter input.
///
/// `cells` and `chunks` are caller-owned scratch, cleared on entry so their
/// allocations persist across frames — the same pattern `draw_commands` and
/// the light buffers use.
///
/// Returns only cell-table overflow for `GroundCoverStats::chunks_truncated`.
/// The GPU blade arena remains statically sized, but its slots are now owned
/// by [`GroundCoverResidency`] instead of by a per-frame nearest-chunk cap.
#[allow(clippy::too_many_arguments)] // Caller-owned per-frame scratch plus frame inputs.
pub(crate) fn collect_groundcover_frame(
    world: &World,
    mesh_registry: &MeshRegistry,
    camera_pos: Vec3,
    camera_forward: Vec3,
    half_fov_x: f32,
    delta_seconds: f32,
    residency: &mut GroundCoverResidency,
    scratch: &mut GroundCoverCollectScratch,
    cells: &mut Vec<GpuGroundCoverCell>,
    chunks: &mut Vec<GpuGroundCoverChunk>,
) -> u32 {
    cells.clear();
    chunks.clear();
    scratch.cell_covers.clear();
    // #4906 — copy the cover's FormID index out under a short-lived resource
    // guard, before any component query is taken, so no lock nests.
    let localised = {
        scratch.cover_form_ids.clear();
        match world.try_resource::<byroredux_core::ecs::components::groundcover::AuthoredCover>() {
            Some(authored) => {
                scratch.cover_form_ids.extend(
                    authored
                        .records
                        .iter()
                        .take(GROUNDCOVER_MODEL_MAX_RECORDS as usize)
                        .map(|record| record.form_id),
                );
                authored.localised
            }
            None => false,
        }
    };
    let cover_form_ids = &scratch.cover_form_ids;
    let resident = &mut scratch.resident_cells;
    let candidates = &mut scratch.candidates;
    resident.clear();
    candidates.clear();

    let (Some(origin_q), Some(cover_q), Some(mesh_q)) = (
        world.query::<TerrainCellOrigin>(),
        world.query::<TerrainCoverInputs>(),
        world.query::<MeshHandle>(),
    ) else {
        scratch.previous_cells.clear();
        return 0;
    };

    // Sorted by origin so the cell indices chunk records point at are stable
    // frame to frame. ECS iteration order is not, and an unstable index would
    // re-key every chunk whenever the resident set changed — which is
    // invisible in a still frame and shows up as the whole field reshuffling
    // when a cell streams in.
    for (entity, origin) in origin_q.iter() {
        let (Some(cover), Some(mesh)) = (cover_q.get(entity), mesh_q.get(entity)) else {
            continue;
        };
        // #7562 — a streamed-in cell whose vertices are not in the bound
        // global buffer yet has an offset past its end, which the scatter and
        // model passes would read out of bounds. It joins when the rebuild
        // lands.
        let Some(gpu_mesh) = mesh_registry
            .get(mesh.0)
            .filter(|_| mesh_registry.is_geometry_resident(mesh.0))
        else {
            continue;
        };
        resident.push((
            EntityCell {
                origin_xz: origin.origin_xz,
                vertex_offset: gpu_mesh.global_vertex_offset,
                water_y: cover.water_y,
                layer_affinity: cover.layer_affinity,
                base_affinity: cover.base_affinity,
                terrain_tile_slot: cover.terrain_tile_slot,
                base_diffuse_index: cover.base_diffuse_index,
                layer_grass_colour: cover.layer_grass_colour,
                base_grass_colour: cover.base_grass_colour,
                cover_masks: cover_masks_for_cell(
                    cover_form_ids,
                    localised,
                    &cover.base_authored_grass,
                    &cover.authored_grass,
                ),
            },
            origin.origin_xz,
        ));
    }
    resident.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]).then(a.1[1].total_cmp(&b.1[1])));

    let max_dist = GROUNDCOVER_DRAW_DISTANCE + CHUNK_BOUND_RADIUS;
    let forward_xz = [camera_forward.x, camera_forward.z];
    scratch.current_cells.clear();
    for (cell_ordinal, (cell, _)) in resident.iter().enumerate() {
        let cell_key = [cell.origin_xz[0].to_bits(), cell.origin_xz[1].to_bits()];
        scratch.current_cells.insert(cell_key);
        let grow_in = !scratch.previous_cells.contains(&cell_key);
        for cz in 0..GROUNDCOVER_CHUNKS_PER_CELL_SIDE {
            for cx in 0..GROUNDCOVER_CHUNKS_PER_CELL_SIDE {
                // +X and −Z from the cell origin, matching the terrain grid's
                // row direction.
                let base_xz = [
                    cell.origin_xz[0] + cx as f32 * GROUNDCOVER_CHUNK_UNITS,
                    cell.origin_xz[1] - cz as f32 * GROUNDCOVER_CHUNK_UNITS,
                ];
                let centre = Vec3::new(
                    base_xz[0] + GROUNDCOVER_CHUNK_UNITS * 0.5,
                    camera_pos.y,
                    base_xz[1] - GROUNDCOVER_CHUNK_UNITS * 0.5,
                );
                let to_chunk = centre - camera_pos;
                // Horizontal distance only. Ground cover sits on the terrain,
                // and a hilltop cell 800 units below the camera is not further
                // away in the sense the draw distance means — culling on the
                // 3-D distance would strip the field off every valley floor
                // seen from a ridge, which is exactly the view that shows it.
                let horizontal = Vec3::new(to_chunk.x, 0.0, to_chunk.z).length();
                if horizontal > max_dist {
                    continue;
                }
                // Only what is in front of the camera: a chunk behind it is not
                // scattered, slotted or drawn.
                if !chunk_in_view_wedge(forward_xz, [to_chunk.x, to_chunk.z], half_fov_x) {
                    continue;
                }
                candidates.push(ChunkCandidate {
                    order: candidates.len(),
                    cell: cell_ordinal,
                    base_xz,
                    horizontal,
                    grow_in,
                });
            }
        }
    }
    // The residency ring owns the fixed GPU slabs.  Do not retain the old
    // nearest-first truncation here: it still made a teleport or a larger
    // draw radius silently drop coverage at one edge instead of queuing it.
    // #4798 — `residents` is the residency's persistent buffer (taken, not
    // fresh), handed back at the end of this function.
    let residents = residency.reconcile(candidates, delta_seconds);
    let mut truncated = 0;

    // A cell contributes nothing if none of its chunks survive, so the cell
    // record is only emitted once one does — otherwise a 49-cell ring would
    // fill the 128-cell cap with cells whose chunks are all a kilometre behind
    // the camera. #4607 — survivors arrive in SLOT order (reconcile walks
    // the residency ring, not the candidates), so one cell's chunks are NOT
    // contiguous and any earlier emitted cell can match: a real map, not the
    // last-cell fast path the pre-ring comment described.
    let emitted = &mut scratch.emitted;
    emitted.clear();
    // Preserve the residency slot as the GPU record index.  Compacting this
    // list would make a hole at (say) slot 3 move slot 4's chunk into slab 3,
    // defeating the ring's no-move ownership guarantee.  Inactive records
    // are explicitly skipped by scatter and retain an empty indirect draw.
    let slot_count = residents
        .iter()
        .map(|(slot, _)| *slot + 1)
        .max()
        .unwrap_or(0);
    chunks.resize(slot_count, GpuGroundCoverChunk::default());
    // #5176 — vacant and truncated slots sort last.
    let layout_order = &mut scratch.layout_order;
    layout_order.clear();
    layout_order.extend((0..slot_count as u32).map(|slot| (f32::INFINITY, slot)));
    for (slot, candidate) in residents.iter().copied() {
        let index = match emitted.get(&candidate.cell).copied() {
            Some(index) => index,
            None => {
                if cells.len() >= MAX_GROUNDCOVER_CELLS {
                    truncated += 1;
                    continue;
                }
                let cell = &resident[candidate.cell].0;
                cells.push(GpuGroundCoverCell {
                    origin_xz: cell.origin_xz,
                    vertex_offset: cell.vertex_offset,
                    pad0: 0,
                    affinity0: [
                        cell.layer_affinity[0],
                        cell.layer_affinity[1],
                        cell.layer_affinity[2],
                        cell.layer_affinity[3],
                    ],
                    affinity1: [
                        cell.layer_affinity[4],
                        cell.layer_affinity[5],
                        cell.layer_affinity[6],
                        cell.layer_affinity[7],
                    ],
                    water_y: cell.water_y,
                    // #4903 — the BTXT base's own affinity: starts the
                    // density field's ordered mix in `byroGcAffinity`.
                    base_affinity: cell.base_affinity,
                    // §12.3's ground-colour coupling reads the cell's layer
                    // diffuse indices from the terrain-tile SSBO through
                    // this slot (#4056). u32::MAX = no splat terrain.
                    terrain_tile_slot: cell.terrain_tile_slot,
                    // #5174 — couples blades to the base on cells with no
                    // tile (a base and no ATXT paint).
                    base_diffuse_index: cell.base_diffuse_index,
                    layer_grass_colour0: cell.layer_grass_colour[0],
                    layer_grass_colour1: cell.layer_grass_colour[1],
                    layer_grass_colour2: cell.layer_grass_colour[2],
                    layer_grass_colour3: cell.layer_grass_colour[3],
                    layer_grass_colour4: cell.layer_grass_colour[4],
                    layer_grass_colour5: cell.layer_grass_colour[5],
                    layer_grass_colour6: cell.layer_grass_colour[6],
                    layer_grass_colour7: cell.layer_grass_colour[7],
                    base_grass_colour: cell.base_grass_colour,
                });
                scratch.cell_covers.push(cell.cover_masks);
                let index = (cells.len() - 1) as u32;
                emitted.insert(candidate.cell, index);
                index
            }
        };
        chunks[slot] = GpuGroundCoverChunk {
            base_xz: candidate.base_xz,
            cell_index: index,
            seed: chunk_seed(candidate.base_xz),
            active: 1,
            entry_progress: residency.entry_progress(slot),
            layout_order: 0,
            pad: 0,
        };
        layout_order[slot].0 = candidate.horizontal;
    }
    assign_nearest_first_layout_order(chunks, layout_order);
    debug_assert!(chunks.len() <= GROUNDCOVER_MAX_CHUNKS as usize);
    debug_assert!(cells.len() <= MAX_GROUNDCOVER_CELLS);
    let _ = CHUNKS_PER_CELL;
    residency.restore_placements(residents);
    // This frame's resident cells are next frame's "already there" set.
    std::mem::swap(&mut scratch.previous_cells, &mut scratch.current_cells);
    truncated
}

/// Collect this frame's §12.4 interaction disturbers (#4058), nearest first.
///
/// # Which entities feed the field
///
/// **Every live actor** — anything carrying [`ActorValues`] and a world
/// transform, the player included. The issue left this open as a cost/quality
/// trade; the two alternatives it named lose for reasons that do not need a
/// render to see:
///
/// - *Player only* would make the world feel dead the moment an NPC walked
///   past you through the same grass and left none of it moved. The whole
///   point of the term is that the stratum reacts to the world, not to the
///   camera.
/// - *All physics bodies* would spend the budget on every dropped bottle and
///   every settled prop, most of which never move again and none of which the
///   eye is tracking. A disturber costs one loop iteration per field texel.
///
/// Actors are what the eye follows, and an actor's motion through grass is the
/// only motion that reads as motion. The remaining refinements — a cart, a
/// rolling boulder, a spell effect — are entities that would each want their
/// own radius anyway, so they are additions to this list rather than reasons
/// to have picked a different one.
///
/// # Radius
///
/// The actor's own character-controller capsule when it has one, and
/// [`CharacterController::HUMAN`]'s radius when it does not — a canonical
/// constant that already describes a vanilla actor capsule (36 units wide),
/// not a number invented here.
pub(crate) fn collect_groundcover_disturbers(
    world: &World,
    camera_pos: Vec3,
    scratch: &mut GroundCoverCollectScratch,
    out: &mut Vec<GpuGroundCoverDisturber>,
) {
    use byroredux_core::ecs::components::{ActorValues, GlobalTransform};
    out.clear();
    // Anything past this cannot reach a texel of the field, so it would cost a
    // per-texel loop iteration to contribute exactly zero. The cull uses the
    // largest radius, so it does not need the actor's own.
    let reach = GROUNDCOVER_INTERACTION_UNITS * 0.5 + MAX_DISTURBER_RADIUS;
    let found = &mut scratch.disturber_found;
    let entities = &mut scratch.disturber_entities;
    found.clear();
    entities.clear();
    {
        let (Some(actor_q), Some(xform_q)) = (
            world.query::<ActorValues>(),
            world.query::<GlobalTransform>(),
        ) else {
            return;
        };
        for (entity, _) in actor_q.iter() {
            let Some(xform) = xform_q.get(entity) else {
                continue;
            };
            let pos = xform.translation;
            let dx = pos.x - camera_pos.x;
            let dz = pos.z - camera_pos.z;
            // Horizontal only, for the same reason the chunk cull is horizontal:
            // an actor on a ledge above the camera is standing in grass the camera
            // can see, and a 3-D distance would drop it.
            let dist_sq = dx * dx + dz * dz;
            if dist_sq > reach * reach {
                continue;
            }
            found.push((
                dist_sq,
                GpuGroundCoverDisturber {
                    world_xz: [pos.x, pos.z],
                    radius: DEFAULT_DISTURBER_RADIUS,
                    strength: 1.0,
                },
            ));
            entities.push(entity);
        }
    }
    // The capsule radius, read with the `GlobalTransform` guard dropped:
    // `character_controller_system` holds `CharacterController` → `Transform` and
    // propagation `Transform` → `GlobalTransform`, so holding `GlobalTransform`
    // while reading `CharacterController` closes a cycle (#3260).
    if let Some(controller_q) = world.query::<byroredux_physics::CharacterController>() {
        for ((_, disturber), entity) in found.iter_mut().zip(entities.iter()) {
            if let Some(cc) = controller_q.get(*entity) {
                disturber.radius = cc.radius;
            }
        }
    }
    for (_, disturber) in found.iter_mut() {
        disturber.radius = disturber.radius.clamp(1.0, MAX_DISTURBER_RADIUS);
    }
    // Nearest first, because the renderer truncates at
    // `GROUNDCOVER_INTERACTION_MAX_DISTURBERS` and the ones nearest the camera
    // are the ones whose trails are legible.
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.extend(
        found
            .iter()
            .take(GROUNDCOVER_INTERACTION_MAX_DISTURBERS as usize)
            .map(|(_, d)| *d),
    );
}

/// Fallback disturber radius — a vanilla actor capsule.
const DEFAULT_DISTURBER_RADIUS: f32 = byroredux_physics::CharacterController::HUMAN.radius;

/// Ceiling on an authored capsule radius, so a mod's giant does not open a
/// channel wider than the field can represent.
const MAX_DISTURBER_RADIUS: f32 = 256.0;

/// A resident cell's scatter inputs, before chunking.
pub(crate) struct EntityCell {
    origin_xz: [f32; 2],
    vertex_offset: u32,
    water_y: f32,
    /// Sized from the splat constant like [`TerrainCoverInputs`]'s own array
    /// (#5173) — the two must stay the same width by construction.
    layer_affinity: [f32; TERRAIN_SPLAT_LAYERS as usize],
    /// The BTXT base's own affinity — starts the density field's ordered
    /// mix (#4903).
    base_affinity: f32,
    /// §12.3's terrain-tile slot for the layer diffuse indices (#4056),
    /// `u32::MAX` when the cell has no splat terrain.
    terrain_tile_slot: u32,
    /// The BTXT base diffuse handle, 0 when unresolved (#5174).
    base_diffuse_index: u32,
    /// Grass colour per lane / for the base (linear RGB, `a` = known).
    layer_grass_colour: [[f32; 4]; TERRAIN_SPLAT_LAYERS as usize],
    base_grass_colour: [f32; 4],
    /// #4906 — which authored records each lane's textures list; the model
    /// tier's per-cell slice of the selection buffer.
    cover_masks: CellCoverMasks,
}

/// One cell's authored-record masks, laid out exactly as the model shader
/// reads them from the selection buffer: `GROUNDCOVER_MODEL_COVER_LANES`
/// lanes (the BTXT base, then each splat layer) of
/// `GROUNDCOVER_MODEL_COVER_MASK_WORDS` words, bit `r` naming record `r`.
pub(crate) type CellCoverMasks = [u32; GROUNDCOVER_MODEL_COVER_CELL_WORDS as usize];

/// CPU payload for the bindless Tier-3 detail atlas. Its rows are generated
/// from the active engine species rather than guessed from GRAS card assets:
/// the palette deliberately owns the blade identity (§12.12).
pub(crate) struct GroundCoverDetailAtlas {
    pub(crate) pixels: Vec<u8>,
    pub(crate) species_count: u32,
    pub(crate) signature: u64,
}

/// #4609 — the atlas cache key plus species count, computed in O(species):
/// the same hash `build_groundcover_detail_atlas` derives (count + every
/// gradient channel's bits) but WITHOUT running the per-texel pixel build.
/// `publish_groundcover_detail_atlas` compares this against the published
/// atlas's signature first, so the steady-state frame never allocates the
/// pixel buffer or runs the ~768 `powf` calls (≈24.6K at the 32-species
/// cap) only to throw the pixels away.
pub(crate) fn groundcover_detail_atlas_signature(world: &World) -> (u64, u32) {
    use byroredux_core::ecs::components::groundcover::GroundCoverSpecies;

    let fallback = [GroundCoverSpecies::DEFAULT_TEMPERATE];
    let palette = world.try_resource::<GroundCoverPalette>();
    let species: &[GroundCoverSpecies] = match palette.as_ref() {
        Some(p) if !p.species.is_empty() => &p.species,
        _ => &fallback,
    };
    let count = species.len().min(MAX_GROUNDCOVER_SPECIES);
    let mut signature = count as u64;
    for species in species.iter().take(count) {
        for channel in species.colour_gradient.iter().flatten() {
            signature = signature.rotate_left(7) ^ u64::from(channel.to_bits());
        }
    }
    (signature, count as u32)
}

/// Build one repeatable texture row per palette species. RGB is the species'
/// own base/tip gradient. Alpha is a small deterministic blade silhouette:
/// terrain consumes it as compact height detail while Tier 2 uses the same
/// palette-owned rows as clump-card cutouts. `d_ground`, evaluated in the
/// terrain fragment, remains the sole density authority.
///
/// #4609 — only called when [`groundcover_detail_atlas_signature`] reports a
/// palette change (or to build the very first atlas); the steady-state
/// frame compares signatures and reuses the published image in place.
pub(crate) fn build_groundcover_detail_atlas(world: &World) -> GroundCoverDetailAtlas {
    use byroredux_core::ecs::components::groundcover::GroundCoverSpecies;

    let fallback = [GroundCoverSpecies::DEFAULT_TEMPERATE];
    let palette = world.try_resource::<GroundCoverPalette>();
    let species: &[GroundCoverSpecies] = match palette.as_ref() {
        Some(p) if !p.species.is_empty() => &p.species,
        _ => &fallback,
    };
    let count = species.len().min(MAX_GROUNDCOVER_SPECIES);
    let edge = GROUNDCOVER_DETAIL_ATLAS_EDGE as usize;
    let mut pixels = vec![0u8; edge * edge * count * 4];
    let mut signature = count as u64;
    for (species_index, species) in species.iter().take(count).enumerate() {
        for channel in species.colour_gradient.iter().flatten() {
            signature = signature.rotate_left(7) ^ u64::from(channel.to_bits());
        }
        for y in 0..edge {
            for x in 0..edge {
                // Integer-only checker phase: immutable texture detail must
                // never use time or frame state, for the same reason the
                // blade seed cannot (§3's AMD determinism requirement).
                let bit = ((x.wrapping_mul(13) ^ y.wrapping_mul(17) ^ species_index) & 1) as f32;
                let colour = [0, 1, 2].map(|channel| {
                    species.colour_gradient[0][channel]
                        + (species.colour_gradient[1][channel]
                            - species.colour_gradient[0][channel])
                            * bit
                });
                let texel = ((species_index * edge + y) * edge + x) * 4;
                // The palette is display-space, so the 8-bit texel IS the value;
                // the sRGB texture format decodes it on sample, giving the same
                // linear albedo the blade species table is uploaded with.
                for channel in 0..3 {
                    pixels[texel + channel] = (colour[channel].clamp(0.0, 1.0) * 255.0).round() as u8;
                }
                // (Historically the removed clump-card tier sampled this
                // atlas; af8323881's segment ladder no longer does.)
                // Four narrow full-height strokes are derived from Outerra's
                // already-cited `GROUNDCOVER_BLADES_PER_POINT`, so the alpha
                // lane is a deterministic grass silhouette rather than the
                // old checker that only served Tier 3 normal detail. The
                // terrain still reads it as a compact local height field.
                let blade_count = GROUNDCOVER_BLADES_PER_POINT as usize;
                let lane = x * blade_count / edge;
                let lane_start = lane * edge / blade_count;
                let lane_width = (edge / (blade_count * blade_count)).max(1);
                let lane_centre = lane_start + edge / (blade_count * 2);
                let left = lane_centre.saturating_sub(lane_width / 2);
                let right = (left + lane_width).min(edge);
                pixels[texel + 3] = if x >= left && x < right { u8::MAX } else { 0 };
            }
        }
    }
    GroundCoverDetailAtlas {
        pixels,
        species_count: count as u32,
        signature,
    }
}

/// sRGB electro-optical transfer: decode a display-space palette channel to
/// linear light. The palette colours are authored the way an artist picks them
/// (see `GroundCoverSpecies::colour_gradient`), so every GPU-bound use goes
/// through this — the blade species table here and, via the sRGB atlas format,
/// the terrain's grass-detail layer.
pub(crate) fn srgb_to_linear(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// Scramble seed for a chunk's candidate sequence.
///
/// §4 requires blade placement stable frame to frame **and across sessions** —
/// a blade must not move when the camera does, or when the cell is unloaded
/// and reloaded. So this is a hash of the chunk's world position and nothing
/// else: no frame index, no entity id, no iteration order.
fn chunk_seed(base_xz: [f32; 2]) -> u32 {
    let mut h = base_xz[0].to_bits() ^ base_xz[1].to_bits().rotate_left(16);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7FEB_352D);
    h ^= h >> 15;
    h = h.wrapping_mul(0x846C_A68B);
    h ^= h >> 16;
    h
}

/// Flatten the resolved palette into the GPU species array, applying the live
/// per-weather grass dimmer.
///
/// `GroundCoverPalette::resolve` guarantees at least one entry, so the shader
/// has no empty-palette branch to get wrong; this preserves that by falling
/// back to the built-in default if the resource is somehow absent (an interior
/// frame that reached here, say).
///
/// # Why the dimmer is applied here and not in the palette
///
/// [`GroundCoverDimmer`] is Oblivion's `WTHR.HNAM.grassDimmer` — a per-weather
/// colour multiplier the source engine applies at the grass-generator stage,
/// before scene lighting. Folding it into `GroundCoverPalette` would freeze it
/// at whichever weather was active when the worldspace was entered, because
/// that is the one time the palette resolves. This function runs every frame
/// off the live resource `weather_system` writes, which is the same slot
/// `WindField` rides, so a `WTHR` cross-fade moves the sward's tint with it.
///
/// It multiplies **every** authored colour, transmission included: it is a
/// property of the light the weather is passing, not of the reflectance, so
/// dimming what a blade reflects while leaving what it transmits alone would
/// make backlit grass brighten relative to its surroundings under overcast.
pub(crate) fn collect_groundcover_species(
    world: &World,
    dimmer: GroundCoverDimmer,
    out: &mut Vec<GpuGroundCoverSpecies>,
) {
    use byroredux_core::ecs::components::groundcover::GroundCoverSpecies;
    out.clear();
    let fallback = [GroundCoverSpecies::DEFAULT_TEMPERATE];
    let palette = world.try_resource::<GroundCoverPalette>();
    let species: &[GroundCoverSpecies] = match palette.as_ref() {
        Some(p) if !p.species.is_empty() => &p.species,
        _ => &fallback,
    };
    let k = dimmer.0;
    for s in species.iter().take(MAX_GROUNDCOVER_SPECIES) {
        out.push(GpuGroundCoverSpecies {
            size_range: [
                s.height_range.0,
                s.height_range.1,
                s.width_range.0,
                s.width_range.1,
            ],
            base_colour: [
                srgb_to_linear(s.colour_gradient[0][0]) * k,
                srgb_to_linear(s.colour_gradient[0][1]) * k,
                srgb_to_linear(s.colour_gradient[0][2]) * k,
                s.bend_stiffness,
            ],
            tip_colour: [
                srgb_to_linear(s.colour_gradient[1][0]) * k,
                srgb_to_linear(s.colour_gradient[1][1]) * k,
                srgb_to_linear(s.colour_gradient[1][2]) * k,
                // §12.3's ground-coupling weight. Landed with the canonical
                // type in #4056; older palettes read the type's default.
                s.ground_coupling,
            ],
            transmission_sheen: [
                srgb_to_linear(s.transmission_colour[0]) * k,
                srgb_to_linear(s.transmission_colour[1]) * k,
                srgb_to_linear(s.transmission_colour[2]) * k,
                // §12.6's sheen amount is a *lobe strength*, not a colour —
                // the dimmer must not scale it, or an overcast weather would
                // also flatten the silvering that overcast light produces.
                s.sheen,
            ],
            blade_length: [s.blade_length_mean, s.blade_length_cv, 0.0, 0.0],
        });
    }
}

/// Build the scatter's species selection table from the palette's climate
/// weights (§7).
///
/// `GroundCoverSpecies::climate_weight` was resolved at the translate boundary
/// and then never read: the scatter picked `hash % species_count`, so every
/// species in the load order was equally likely everywhere — Skyrim's
/// underwater kelp on dry tundra as often as the tundra grass. The weight in
/// the palette's own climate is the selection probability §7 specifies.
///
/// Indexed in the same order and truncated at the same
/// [`MAX_GROUNDCOVER_SPECIES`] as [`collect_groundcover_species`], so a table
/// entry always names a species the GPU buffer holds.
///
/// #4609 — the result changes only with the palette or the palette's
/// climate, so the caller gates the rebuild on
/// [`groundcover_species_table_signature`] (O(species)) instead of paying
/// the weights `Vec` + selection sort every frame.
pub(crate) fn collect_groundcover_species_table(world: &World, out: &mut Vec<u32>) {
    out.clear();
    let weights: Vec<f32> = match world.try_resource::<GroundCoverPalette>() {
        Some(palette) if !palette.species.is_empty() => palette
            .species
            .iter()
            .take(MAX_GROUNDCOVER_SPECIES)
            .map(|s| s.climate_weight.weight_for(palette.climate))
            .collect(),
        // Matches `collect_groundcover_species`' single built-in fallback.
        _ => vec![1.0],
    };
    out.extend_from_slice(&species_selection_table(&weights));
}

/// #4609 — O(species) cache key for [`collect_groundcover_species_table`]:
/// every species' climate weight bits plus the palette's own climate, the
/// exact inputs the selection table derives from. A `None`/empty palette
/// hashes as the single built-in fallback it produces.
pub(crate) fn groundcover_species_table_signature(world: &World) -> u64 {
    let mut signature = 0x9E37_79B9_7F4A_7C15u64;
    match world.try_resource::<GroundCoverPalette>() {
        Some(palette) if !palette.species.is_empty() => {
            signature ^= palette.climate as u64;
            for species in palette.species.iter().take(MAX_GROUNDCOVER_SPECIES) {
                let w = &species.climate_weight;
                for value in [w.temperate, w.arid, w.alpine, w.wetland] {
                    signature = signature.rotate_left(9) ^ u64::from(value.to_bits());
                }
            }
        }
        // Matches `collect_groundcover_species_table`'s single built-in
        // fallback: the table is the constant [1.0].
        _ => signature ^= u64::MAX,
    }
    signature
}

/// #4922 — what [`collect_groundcover_model_records`]' outputs were last
/// derived from: the cover's generation and the blade palette's tallest blade
/// (the reach records without an authored height inherit).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GroundCoverModelRecordsKey {
    generation: u64,
    blade_reach_bits: u32,
    /// #4906 — which records have loaded shapes this frame, one exact bit
    /// per record (#5175: a rotate-xor fold aliased records k and k+64). The
    /// table weights by placeability, so shapes streaming in (or a record's
    /// model failing to load) must re-derive the table, not just a new
    /// cover generation.
    placeable: u128,
    /// #4921 — which records draw foliage (and so lean in the wind), one exact
    /// bit per record like `placeable`. Derived from the same draws, so it
    /// moves with them; keyed on its own so the flags can never go stale.
    foliage: u128,
}

// #5175 — the placeable key holds one bit per record the model tier can draw.
const _: () =
    assert!(byroredux_renderer::shader_constants::GROUNDCOVER_MODEL_MAX_RECORDS <= u128::BITS);

/// #4906 / #5175 — bit `r` set when record `r` (< `count`) produced template
/// draws this frame. Exact, and allocation-free on the per-frame path.
fn placeable_record_bits(records: impl IntoIterator<Item = u32>, count: usize) -> u128 {
    records
        .into_iter()
        .filter(|&record| (record as usize) < count)
        .fold(0, |bits, record| bits | 1u128 << record)
}

/// #4921 — whether a template shape is foliage: alpha-tested, and not a decal.
///
/// Cutout is how every card, frond and clump of grass is authored; a rock, a
/// boulder or a log is opaque. The flag comes from the shape's own render state
/// rather than the model's name, so a mod's plant is classified like a vanilla
/// one. A flat decal (a leaf litter patch, laid on the ground) is cutout too but
/// has no height to lean: tilting it about its root would lift one edge off the
/// ground, so it stays put.
fn is_foliage_shape(alpha_threshold: f32, is_decal: bool) -> bool {
    alpha_threshold > 0.0 && !is_decal
}

/// #4921 — bit `r` set when any template shape of record `r` (< `count`) is
/// foliage. Same shape as [`placeable_record_bits`]: exact, allocation-free.
fn foliage_record_bits(shapes: impl IntoIterator<Item = (u32, bool)>, count: usize) -> u128 {
    shapes
        .into_iter()
        .filter(|&(record, foliage)| foliage && (record as usize) < count)
        .fold(0, |bits, (record, _)| bits | 1u128 << record)
}

/// #4413 — the authored-model tier's records and record-selection table for
/// this frame, from the worldspace's [`AuthoredCover`]. Returns the candidate
/// grid spacing, or `None` (and empty outputs) when the worldspace has no
/// authored cover.
///
/// #4922 — `records` and `table` persist across frames and are re-derived
/// only when `key` no longer matches the installed cover: they change with
/// the worldspace, not the frame, and re-deriving allocated five Vecs a
/// frame. A cover past `GROUNDCOVER_MODEL_MAX_RECORDS` logs its dropped
/// records once per derivation (#4920) instead of truncating silently.
///
/// Each record's cover-test reach is its tallest scaled instance: its authored
/// height scaled by its full height variation, or — for the records that
/// author no height — the blade palette's tallest blade, the reach the blade
/// scatter already uses.
///
/// [`AuthoredCover`]: byroredux_core::ecs::components::groundcover::AuthoredCover
pub(crate) fn collect_groundcover_model_records(
    world: &World,
    draws: &[(u32, byroredux_renderer::vulkan::context::DrawCommand)],
    records: &mut Vec<byroredux_renderer::vulkan::groundcover_models::GpuGroundCoverModelRecord>,
    table: &mut Vec<u32>,
    key: &mut Option<GroundCoverModelRecordsKey>,
) -> Option<f32> {
    use byroredux_core::ecs::components::groundcover::AuthoredCover;
    use byroredux_renderer::shader_constants::{
        GROUNDCOVER_MODEL_RECORD_FLAG_FIT_TO_SLOPE, GROUNDCOVER_MODEL_RECORD_FLAG_SWAYS,
        GROUNDCOVER_MODEL_RECORD_FLAG_UNIFORM_SCALING,
    };
    use byroredux_renderer::vulkan::groundcover_models::GpuGroundCoverModelRecord;
    let Some(cover) = world.try_resource::<AuthoredCover>() else {
        records.clear();
        table.clear();
        *key = None;
        return None;
    };
    let blade_reach = world
        .try_resource::<GroundCoverPalette>()
        .map(|palette| {
            palette
                .species
                .iter()
                .map(|s| s.height_range.1)
                .fold(0.0_f32, f32::max)
        })
        .unwrap_or(0.0);
    // #4906 — a record is placeable only when its model produced template
    // draws this frame; unplaceable records (model failed to load, or not
    // streamed in yet) must not keep a selection-table share, or they thin
    // every record that does place.
    let count_ahead = cover.records.len().min(
        byroredux_renderer::shader_constants::GROUNDCOVER_MODEL_MAX_RECORDS as usize,
    );
    let placeable = placeable_record_bits(draws.iter().map(|(record, _)| *record), count_ahead);
    let foliage = foliage_record_bits(
        draws
            .iter()
            .map(|(record, draw)| (*record, is_foliage_shape(draw.alpha_threshold, draw.is_decal))),
        count_ahead,
    );
    let current = GroundCoverModelRecordsKey {
        generation: cover.generation,
        blade_reach_bits: blade_reach.to_bits(),
        placeable,
        foliage,
    };
    if *key == Some(current) {
        return Some(cover.grid_spacing);
    }
    records.clear();
    table.clear();
    let max = byroredux_renderer::shader_constants::GROUNDCOVER_MODEL_MAX_RECORDS as usize;
    let count = cover.records.len().min(max);
    if cover.records.len() > max {
        log::warn!(
            "ground-cover model tier: the worldspace authors {} placeable GRAS records; \
             only the first {max} (FormID order) can draw — {} dropped",
            cover.records.len(),
            cover.records.len() - max,
        );
    }
    let used = &cover.records[..count];
    records.extend(used.iter().enumerate().map(|(index, record)| {
        let mut flags = 0;
        if foliage >> index & 1 != 0 {
            flags |= GROUNDCOVER_MODEL_RECORD_FLAG_SWAYS;
        }
        if record.uniform_scaling {
            flags |= GROUNDCOVER_MODEL_RECORD_FLAG_UNIFORM_SCALING;
        }
        if record.fit_to_slope {
            flags |= GROUNDCOVER_MODEL_RECORD_FLAG_FIT_TO_SLOPE;
        }
        GpuGroundCoverModelRecord {
            density: record.density,
            water_rule: record.water_rule.gpu_code(),
            water_distance: record.water_distance,
            height_range: record.height_range,
            position_range: record.position_range,
            flags,
            shape_first: 0,
            shape_count: 0,
            cover_reach: record
                .nominal_height
                .map_or(blade_reach, |h| h * (1.0 + record.height_range)),
            pad0: 0,
            pad1: 0,
            pad2: 0,
        }
    }));
    // #4906 — the shader picks a record per lattice candidate from the ones
    // the ground there lists (`gcPickLocalRecord`), so the host's share of the
    // selection is each record's climate-weighted DENSITY, placeable records
    // only. The authored density itself stays in the record: the shader forms
    // each lane's union rate from it.
    let weights = record_selection_weights(
        used.iter().map(|record| {
            (
                record.climate_weight.weight_for(cover.climate),
                record.density,
            )
        }),
        |index| placeable >> index & 1 != 0,
    );
    table.resize(GROUNDCOVER_MODEL_COVER_REGION as usize, 0);
    for (slot, weight) in table.iter_mut().zip(weights) {
        *slot = weight.to_bits();
    }
    *key = Some(current);
    Some(cover.grid_spacing)
}

/// #4906 — the per-record selection weights for one cover.
///
/// `records` yields `(climate_weight, authored_density)` per record in cover
/// order; `can_place(index)` says whether that record's model drew this
/// frame. The weight is `climate × density` for placeable records with both
/// positive, else 0 — an unplaceable record must not take a share of what the
/// ground lists (a model that failed to load would thin every record that
/// does place), and a zero-density record must not take one either. When no
/// record holds a share (a climate that says nothing about any of them) the
/// weight falls back to the density alone, the neutral outcome the scatter
/// had before climate was read.
pub(crate) fn record_selection_weights(
    records: impl Iterator<Item = (f32, f32)>,
    can_place: impl Fn(usize) -> bool,
) -> Vec<f32> {
    let records: Vec<(f32, f32)> = records.collect();
    let valid = |x: f32| x.is_finite() && x > 0.0;
    let weights: Vec<f32> = records
        .iter()
        .enumerate()
        .map(|(index, &(climate, density))| {
            if can_place(index) && valid(climate) && valid(density) {
                climate * density
            } else {
                0.0
            }
        })
        .collect();
    if weights.iter().any(|&w| w > 0.0) {
        return weights;
    }
    records
        .iter()
        .enumerate()
        .map(|(index, &(_, density))| {
            if can_place(index) && valid(density) {
                density
            } else {
                0.0
            }
        })
        .collect()
}

/// Quantise relative weights into the scatter's fixed-size selection table.
///
/// Largest-remainder apportionment, after reserving one entry for every
/// species with a positive weight: quantisation to 1/256 must not silently
/// drop a species the palette says grows here, and a pure proportional round
/// would do exactly that to any share under 1/512. Non-positive or
/// non-finite weights get no entries. If no weight is positive the table is
/// uniform, which is what the scatter did before weights were read — the
/// neutral outcome for a palette that says nothing.
fn species_selection_table(
    weights: &[f32],
) -> [u32; byroredux_renderer::shader_constants::GROUNDCOVER_SPECIES_TABLE_SIZE as usize] {
    const SIZE: usize =
        byroredux_renderer::shader_constants::GROUNDCOVER_SPECIES_TABLE_SIZE as usize;
    let mut table = [0u32; SIZE];
    let count = weights.len().min(SIZE);
    if count == 0 {
        return table;
    }
    let clean: Vec<f64> = weights[..count]
        .iter()
        .map(|&w| {
            if w.is_finite() && w > 0.0 {
                f64::from(w)
            } else {
                0.0
            }
        })
        .collect();
    let total: f64 = clean.iter().sum();
    if total <= 0.0 {
        for (i, slot) in table.iter_mut().enumerate() {
            *slot = (i % count) as u32;
        }
        return table;
    }
    let positive = clean.iter().filter(|&&w| w > 0.0).count();
    let spare = (SIZE - positive) as f64;
    let quotas: Vec<f64> = clean.iter().map(|w| w / total * spare).collect();
    let mut counts: Vec<usize> = clean
        .iter()
        .zip(&quotas)
        .map(|(&w, &q)| if w > 0.0 { 1 + q.floor() as usize } else { 0 })
        .collect();
    let mut remaining = SIZE - counts.iter().sum::<usize>();
    let mut order: Vec<usize> = (0..count).filter(|&i| clean[i] > 0.0).collect();
    // Largest fractional part first; index breaks ties so the table is
    // identical across runs.
    order.sort_by(|&a, &b| {
        (quotas[b] - quotas[b].floor())
            .total_cmp(&(quotas[a] - quotas[a].floor()))
            .then(a.cmp(&b))
    });
    for &i in order.iter().cycle() {
        if remaining == 0 {
            break;
        }
        counts[i] += 1;
        remaining -= 1;
    }
    let mut cursor = 0;
    for (species, &n) in counts.iter().enumerate() {
        for slot in &mut table[cursor..cursor + n] {
            *slot = species as u32;
        }
        cursor += n;
    }
    table
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #5176 — the model tier's LAYOUT order is a permutation of every
    /// uploaded chunk record: nearest active chunk first, vacant slots last,
    /// slot index breaking distance ties.
    #[test]
    fn layout_order_is_a_nearest_first_permutation() {
        let mut chunks = vec![GpuGroundCoverChunk::default(); 5];
        // Slot 1 is vacant (∞); slots 0 and 4 tie.
        let mut order = vec![
            (300.0, 0),
            (f32::INFINITY, 1),
            (50.0, 2),
            (900.0, 3),
            (300.0, 4),
        ];
        assign_nearest_first_layout_order(&mut chunks, &mut order);
        let visit: Vec<u32> = chunks.iter().map(|chunk| chunk.layout_order).collect();
        assert_eq!(visit, vec![2, 0, 4, 3, 1]);
    }

    /// #4921 — the lean flag follows the shape's own render state: a cutout,
    /// non-decal shape is foliage; an opaque rock and a cutout ground decal are not.
    #[test]
    fn foliage_is_alpha_tested_and_not_a_decal() {
        assert!(is_foliage_shape(0.5, false), "a cutout card sways");
        assert!(!is_foliage_shape(0.0, false), "an opaque rock stays rigid");
        assert!(!is_foliage_shape(0.5, true), "a ground decal has no height to lean");
        // One foliage shape makes the record foliage; other shapes of it do not unmake it.
        assert_eq!(
            foliage_record_bits([(2, true), (2, false), (5, false), (7, true)], 6),
            1 << 2,
            "record 7 is past the count, record 5 has no foliage shape"
        );
        assert_eq!(foliage_record_bits([], 6), 0);
    }

    /// #5175 — the records key is exact: records k and k+64 flipping
    /// together, or a full 128-record cover going from none to all
    /// placeable, must change it (the old rotate-xor fold mapped both to the
    /// same value, so the selection table went stale). Out-of-range records
    /// never set a bit.
    #[test]
    fn placeable_key_distinguishes_every_record() {
        let max = byroredux_renderer::shader_constants::GROUNDCOVER_MODEL_MAX_RECORDS as usize;
        assert_ne!(
            placeable_record_bits([0], max),
            placeable_record_bits([64], max)
        );
        assert_ne!(
            placeable_record_bits([], max),
            placeable_record_bits([0, 64], max)
        );
        assert_ne!(
            placeable_record_bits([], max),
            placeable_record_bits(0..max as u32, max)
        );
        assert_eq!(placeable_record_bits([3, 9], 4), 1 << 3);
        let all = placeable_record_bits(0..max as u32, max);
        assert_eq!(all.count_ones() as usize, max);
    }

    fn shares(table: &[u32], species: usize) -> Vec<usize> {
        let mut out = vec![0; species];
        for &s in table {
            out[s as usize] += 1;
        }
        out
    }

    /// §7: selection probability is the climate weight. A table that fills
    /// every entry and splits them in proportion is that probability at the
    /// scatter's 8-bit resolution.
    #[test]
    fn species_table_is_proportional_to_weight() {
        let table = species_selection_table(&[2.0, 0.4, 0.1]);
        let s = shares(&table, 3);
        assert_eq!(s.iter().sum::<usize>(), 256);
        // 2.0 / 2.5 of the 253 unreserved entries plus its reserved one.
        assert!((s[0] as f64 - (1.0 + 253.0 * 0.8)).abs() <= 1.0, "{s:?}");
        assert!((s[1] as f64 - (1.0 + 253.0 * 0.16)).abs() <= 1.0, "{s:?}");
        assert!((s[2] as f64 - (1.0 + 253.0 * 0.04)).abs() <= 1.0, "{s:?}");
    }

    /// Quantisation must not erase a species the palette says belongs here,
    /// however small its share.
    #[test]
    fn species_table_keeps_every_positive_weight() {
        let mut weights = vec![1000.0];
        weights.extend(std::iter::repeat_n(0.001, 20));
        let s = shares(&species_selection_table(&weights), weights.len());
        assert!(s.iter().all(|&n| n >= 1), "{s:?}");
        assert_eq!(s.iter().sum::<usize>(), 256);
    }

    /// Zero, negative and non-finite weights mean "never here", and a palette
    /// with no positive weight at all falls back to uniform selection.
    #[test]
    fn species_table_ignores_unusable_weights_and_falls_back_to_uniform() {
        let s = shares(&species_selection_table(&[0.0, 3.0, f32::NAN, -1.0]), 4);
        assert_eq!(s, vec![0, 256, 0, 0]);
        let s = shares(&species_selection_table(&[0.0, 0.0]), 2);
        assert_eq!(s, vec![128, 128]);
    }

    /// #4922 — the model tier's records and table depend on the installed
    /// cover, not the frame. A matching key must leave both untouched (no
    /// re-derivation, no allocation); a new cover generation re-derives; an
    /// uninstalled cover clears everything.
    #[test]
    fn model_records_rederive_only_when_the_cover_changes() {
        use byroredux_core::ecs::components::groundcover::{
            AuthoredCover, AuthoredCoverRecord, Climate, ClimateWeights, CoverWaterRule,
        };
        let cover = |density: f32| AuthoredCover {
            records: vec![AuthoredCoverRecord {
                form_id: 0x1234,
                editor_id: "GrassTest".into(),
                model_path: r"landscape\grass\test.nif".into(),
                climate_weight: ClimateWeights::default(),
                density,
                water_rule: CoverWaterRule::AboveAtLeast,
                water_distance: 0.0,
                height_range: 0.2,
                position_range: 16.0,
                uniform_scaling: false,
                fit_to_slope: true,
                nominal_height: None,
                mean_colour: None,
            }],
            grid_spacing: 80.0,
            climate: Climate::Temperate,
            localised: false,
            generation: AuthoredCover::next_generation(),
        };
        let mut world = World::new();
        world.insert_resource(cover(0.5));
        let (mut records, mut table, mut key) = (Vec::new(), Vec::new(), None);

        assert_eq!(
            collect_groundcover_model_records(&world, &[], &mut records, &mut table, &mut key),
            Some(80.0)
        );
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].density, 0.5);
        assert!(key.is_some());

        // Same cover: nothing re-derived. A sentinel written into the outputs
        // survives, which it could not if the lists were rebuilt.
        records[0].density = -1.0;
        let capacity = table.capacity();
        assert_eq!(
            collect_groundcover_model_records(&world, &[], &mut records, &mut table, &mut key),
            Some(80.0)
        );
        assert_eq!(records[0].density, -1.0, "a matching key must not re-derive");
        assert_eq!(table.capacity(), capacity);

        // A newly installed cover is a new generation: re-derived.
        world.insert_resource(cover(0.75));
        collect_groundcover_model_records(&world, &[], &mut records, &mut table, &mut key);
        assert_eq!(records[0].density, 0.75);

        // No cover: cleared, and the key forgotten.
        world.remove_resource::<AuthoredCover>();
        assert_eq!(
            collect_groundcover_model_records(&world, &[], &mut records, &mut table, &mut key),
            None
        );
        assert!(records.is_empty() && table.is_empty() && key.is_none());
    }

    /// The weights are `climate × authored density`, so the authored MIX
    /// survives (EXT-D3-2026-10-02-01's FNV figures): arid grass at 0.40 /
    /// 0.25 and the Strip's deliberately sparse 0.03 / 0.04 must not be
    /// flattened to a common share.
    #[test]
    fn weights_keep_the_authored_climate_density_mix() {
        let records = [(2.0, 0.40), (2.0, 0.25), (2.0, 0.03), (2.0, 0.04), (0.4, 0.20)];
        let weights = record_selection_weights(records.iter().copied(), |_| true);
        let total: f32 = weights.iter().sum();
        let share = |i: usize| weights[i] / total;
        // 0.40 : 0.03 stays 13.3 : 1, not 1 : 1.
        assert!((weights[0] / weights[2] - 0.40 / 0.03).abs() < 1.0e-3);
        assert!(share(0) > share(1) && share(1) > share(3) && share(3) > share(2));
    }

    /// Unplaceable, zero-density, zero-climate and non-finite records hold no
    /// weight; a cover where none does falls back to the placeable densities.
    #[test]
    fn records_without_a_share_hold_no_weight() {
        let records = [(1.0, 0.5), (1.0, 0.9), (0.0, 0.9), (1.0, 0.0), (1.0, f32::NAN)];
        let weights = record_selection_weights(records.iter().copied(), |i| i != 1);
        assert_eq!(weights, vec![0.5, 0.0, 0.0, 0.0, 0.0]);

        // No record has a climate share: density alone, placeable only.
        let flat = [(0.0, 0.5), (0.0, 0.25), (0.0, 0.0)];
        let weights = record_selection_weights(flat.iter().copied(), |i| i != 1);
        assert_eq!(weights, vec![0.5, 0.0, 0.0]);

        // Nothing placeable: nothing weighs anything.
        let weights = record_selection_weights(records.iter().copied(), |_| false);
        assert!(weights.iter().all(|&w| w == 0.0));
    }

    /// #4906 — a `GNAM` FormID resolves to its record's bit in the lane that
    /// lists it: base is lane 0, splat layer `i` is lane `i + 1`. Entries
    /// that name no placeable record set nothing.
    #[test]
    fn cover_masks_put_each_lists_records_in_that_lanes_bits() {
        const WORDS: usize = GROUNDCOVER_MODEL_COVER_MASK_WORDS as usize;
        // FormID-sorted, as `resolve_authored_cover` keeps them; record 40
        // lands in the mask's second word.
        let mut form_ids: Vec<u32> = (0..40).map(|i| 0x100 + i).collect();
        form_ids.push(0x9000);
        let mut layers: [Vec<u32>; TERRAIN_SPLAT_LAYERS as usize] = Default::default();
        layers[2] = vec![0x101, 0x9000, 0xDEAD]; // 0xDEAD is no record
        let masks = cover_masks_for_cell(&form_ids, true, &[0x100], &layers);

        let lane = |n: usize| &masks[n * WORDS..(n + 1) * WORDS];
        assert_eq!(lane(0), &[1, 0, 0, 0], "base lists record 0");
        assert_eq!(lane(3), &[1 << 1, 1 << (40 - 32), 0, 0], "layer 2 is lane 3");
        for empty in [1, 2, 4, 5, 6, 7, 8] {
            assert!(lane(empty).iter().all(|&w| w == 0), "lane {empty}");
        }
    }

    /// #6027 — the model tier is told to apply the authored density once only
    /// when the installed cover is localised (its affinities then hold the
    /// densities already); an unlocalised cover or none keeps the keyword field.
    #[test]
    fn the_model_tier_drops_the_affinity_only_for_a_localised_cover() {
        use byroredux_core::ecs::components::groundcover::{AuthoredCover, Climate};
        let cover = |localised| AuthoredCover {
            records: Vec::new(),
            grid_spacing: 80.0,
            climate: Climate::Arid,
            localised,
            generation: 1,
        };
        let mut world = World::new();
        assert!(!authored_cover_is_localised(&world), "no cover installed");
        world.insert_resource(cover(false));
        assert!(!authored_cover_is_localised(&world));
        world.insert_resource(cover(true));
        assert!(authored_cover_is_localised(&world));
    }

    /// A load order with no texture→grass links places every record by
    /// climate everywhere: every lane names every record, none past the count.
    #[test]
    fn unlocalised_cover_masks_name_every_record_in_every_lane() {
        const WORDS: usize = GROUNDCOVER_MODEL_COVER_MASK_WORDS as usize;
        let form_ids: Vec<u32> = (0..33).collect();
        let layers: [Vec<u32>; TERRAIN_SPLAT_LAYERS as usize] = Default::default();
        let masks = cover_masks_for_cell(&form_ids, false, &[], &layers);
        for lane in masks.as_chunks::<WORDS>().0 {
            assert_eq!(lane, &[u32::MAX, 1, 0, 0]);
        }
        // Records past the tier limit never get a bit.
        let many: Vec<u32> = (0..300).collect();
        let masks = cover_masks_for_cell(&many, false, &[], &layers);
        assert!(masks.as_chunks::<WORDS>().0.iter().all(|lane| *lane == [u32::MAX; WORDS]));
    }

    /// The shader's per-candidate arithmetic (`gcPickLocalRecord`), mirrored
    /// on the CPU to pin the intended coverage: each lane contributes its
    /// share of the ground times the independent-grids union of its records'
    /// densities, split between its records by weight. Not the shader — a
    /// change there must be made here too — but the numbers it must produce.
    fn local_coverage(lanes: &[(f32, &[(f32, f32)])]) -> (f32, Vec<f32>) {
        // lanes: (ground share, [(weight, density)] per listed record)
        let mut accept = 0.0;
        let mut per_record = Vec::new();
        for &(share, records) in lanes {
            let total: f32 = records.iter().map(|r| r.0).sum();
            let miss: f32 = records.iter().map(|r| 1.0 - r.1).product();
            let rate = if total > 0.0 { share * (1.0 - miss) } else { 0.0 };
            accept += rate;
            per_record.extend(records.iter().map(|r| rate * r.0 / total));
        }
        (accept, per_record)
    }

    #[test]
    fn local_selection_follows_the_ground_and_the_authored_union() {
        // Pure ground listing two 30 % grasses grows the union, 51 %, split
        // by weight.
        let two = [(1.0, 0.3), (1.0, 0.3)];
        let (accept, parts) = local_coverage(&[(1.0, &two)]);
        assert!((accept - 0.51).abs() < 1.0e-6);
        assert!((parts[0] - 0.255).abs() < 1.0e-6 && (parts[1] - 0.255).abs() < 1.0e-6);

        // Half the ground painted over a texture that lists nothing grows
        // half that, and the unlisted half's grass cannot bleed in.
        let (accept, _) = local_coverage(&[(0.5, &two), (0.5, &[])]);
        assert!((accept - 0.255).abs() < 1.0e-6);

        // Ground that lists nothing grows no authored plants at all.
        let (accept, parts) = local_coverage(&[(1.0, &[])]);
        assert_eq!((accept, parts.len()), (0.0, 0));

        // A lone record keeps exactly its authored density on pure ground.
        let (accept, _) = local_coverage(&[(1.0, &[(1.0, 0.4)])]);
        assert!((accept - 0.4).abs() < 1.0e-6);
    }

    /// The table is sized to the scatter's 8 hash bits; anything else leaves
    /// entries unreachable or indexes past the end.
    #[test]
    fn species_table_matches_the_scatter_hash_bits() {
        assert_eq!(
            byroredux_renderer::shader_constants::GROUNDCOVER_SPECIES_TABLE_SIZE,
            1 << 8
        );
    }

    /// §4 requires placement stable frame to frame and across sessions. The
    /// seed is what guarantees it, so it must be a pure function of the
    /// chunk's world position — nothing else is stable across a reload.
    #[test]
    fn chunk_seed_is_positional_and_stable() {
        let a = chunk_seed([4096.0, -8192.0]);
        assert_eq!(a, chunk_seed([4096.0, -8192.0]));
        assert_ne!(a, chunk_seed([4608.0, -8192.0]));
        assert_ne!(a, chunk_seed([4096.0, -8704.0]));
        // Neighbouring chunks must not collide, or two adjacent chunks draw
        // the identical point set and the seam reads as a mirror line.
        let mut seen = std::collections::HashSet::new();
        for cz in 0..8 {
            for cx in 0..8 {
                let base = [cx as f32 * 512.0, -(cz as f32) * 512.0];
                assert!(seen.insert(chunk_seed(base)), "seed collision at {base:?}");
            }
        }
    }

    /// #4338 — the chunk cap must hold every chunk the view-wedge cull can
    /// keep at the shipped chunk size and draw distance. The widest wedge the
    /// cull allows is `VIEW_MAX_HALF_ANGLE` either side of forward (a sector of
    /// radius reach = draw distance + two chunk bound radii) plus the all-round
    /// near disc; footprints do not overlap, so area over one footprint bounds
    /// the count (~475 today). It fails here rather than silently dropping
    /// chunks at runtime.
    #[test]
    fn chunk_cap_covers_every_chunk_in_reach() {
        let reach = GROUNDCOVER_DRAW_DISTANCE + 2.0 * CHUNK_BOUND_RADIUS;
        let footprint = GROUNDCOVER_CHUNK_UNITS * GROUNDCOVER_CHUNK_UNITS;
        let sector = VIEW_MAX_HALF_ANGLE * reach * reach / footprint; // 2θ/2 · r²
        let near_disc = std::f32::consts::PI
            * (VIEW_NEAR_RADIUS + 2.0 * CHUNK_BOUND_RADIUS).powi(2)
            / footprint;
        let bound = (sector + near_disc).ceil() as u32;
        assert!(
            bound <= GROUNDCOVER_MAX_CHUNKS,
            "up to {bound} chunks can survive the view-wedge cull, but \
             GROUNDCOVER_MAX_CHUNKS is {GROUNDCOVER_MAX_CHUNKS} — raise the cap (and \
             the blade buffer with it) alongside the chunk size, draw distance or \
             widest wedge"
        );
        // The wedge is the point: a full disc at this reach would not fit.
        let disc = (std::f32::consts::PI * reach * reach / footprint).ceil() as u32;
        assert!(
            disc > GROUNDCOVER_MAX_CHUNKS,
            "the ring is sized for a wedge; if a full disc fits, the wedge cull is \
             no longer what bounds it"
        );
    }

    /// The view wedge keeps what is in front and drops what is behind.
    #[test]
    fn view_wedge_keeps_front_and_drops_behind() {
        let forward = [0.0, 1.0]; // +Z
        let half_fov = 50.0_f32.to_radians();
        // Straight ahead at any distance.
        assert!(chunk_in_view_wedge(forward, [0.0, 3000.0], half_fov));
        assert!(chunk_in_view_wedge(forward, [0.0, 7900.0], half_fov));
        // Directly behind, beyond the feet disc.
        assert!(!chunk_in_view_wedge(forward, [0.0, -3000.0], half_fov));
        assert!(!chunk_in_view_wedge(forward, [200.0, -2000.0], half_fov));
        // The feet disc is wanted whatever the camera faces.
        assert!(chunk_in_view_wedge(forward, [0.0, -(VIEW_NEAR_RADIUS - 1.0)], half_fov));
        // Just past the frustum edge, inside the cache margin: resident.
        let at = |deg: f32, d: f32| [d * deg.to_radians().sin(), d * deg.to_radians().cos()];
        assert!(chunk_in_view_wedge(forward, at(50.0 + 10.0, 4000.0), half_fov));
        // Well past edge + margin (and the chunk's own width): dropped.
        assert!(!chunk_in_view_wedge(forward, at(50.0 + 20.0 + 15.0, 4000.0), half_fov));
        assert!(!chunk_in_view_wedge(forward, at(120.0, 4000.0), half_fov));
    }

    /// An ultrawide / raised FOV may not grow the wedge past the capped
    /// half-angle, or the resident set would outgrow the ring.
    #[test]
    fn view_wedge_is_capped_for_very_wide_views() {
        let half_fov = 150.0_f32.to_radians();
        let at = |deg: f32, d: f32| [d * deg.to_radians().sin(), d * deg.to_radians().cos()];
        let cap = VIEW_MAX_HALF_ANGLE.to_degrees();
        assert!(chunk_in_view_wedge([0.0, 1.0], at(cap - 1.0, 6000.0), half_fov));
        assert!(!chunk_in_view_wedge([0.0, 1.0], at(cap + 12.0, 6000.0), half_fov));
    }

    /// Looking straight up or down the horizontal facing is meaningless: the
    /// near ground is wanted all round, and nothing far.
    #[test]
    fn view_wedge_falls_back_to_a_disc_when_looking_vertically() {
        let half_fov = 50.0_f32.to_radians();
        let down = [0.0, 0.0];
        assert!(chunk_in_view_wedge(down, [-1500.0, -1500.0], half_fov));
        assert!(!chunk_in_view_wedge(down, [0.0, VIEW_VERTICAL_RADIUS + 300.0], half_fov));
    }

    /// A chunk grows in only when its cell is new; one that turns into view in
    /// an already-resident cell appears at full height.
    #[test]
    fn only_chunks_of_new_cells_grow_in() {
        let mut ring = GroundCoverResidency::default();
        let candidate = |order: usize, grow_in: bool| ChunkCandidate {
            order,
            cell: 0,
            base_xz: [order as f32 * 512.0, 0.0],
            horizontal: order as f32,
            grow_in,
        };
        let placed = ring.reconcile(&[candidate(0, true), candidate(1, false)], 0.0);
        let progress = |order: usize| {
            let slot = placed
                .iter()
                .find_map(|(slot, c)| (c.order == order).then_some(*slot))
                .unwrap();
            ring.entry_progress(slot)
        };
        assert_eq!(progress(0), 0.0, "a new cell's chunk grows in");
        assert_eq!(progress(1), 1.0, "a chunk turning into view does not regrow");
    }

    /// #4338 — over the cap, the farthest chunks go, and the survivors keep
    /// walk order so the chunk list is unchanged on frames under the cap.
    #[test]
    fn chunk_cap_keeps_the_nearest_chunks_in_walk_order() {
        let candidate = |order: usize, cell: usize, horizontal: f32| ChunkCandidate {
            order,
            cell,
            base_xz: [order as f32, 0.0],
            horizontal,
            grow_in: true,
        };
        // Walk order is cell origin, so a west-side cell's far chunks come
        // first when the camera stands to the east — exactly what a walk-order
        // cut used to keep.
        let mut over = vec![
            candidate(0, 0, 900.0),
            candidate(1, 0, 100.0),
            candidate(2, 1, 800.0),
            candidate(3, 1, 200.0),
            candidate(4, 2, 300.0),
        ];
        assert_eq!(keep_nearest_chunks(&mut over, 3), 2);
        assert_eq!(
            over.iter().map(|c| c.order).collect::<Vec<_>>(),
            vec![1, 3, 4],
            "the nearest three, back in walk order"
        );

        let mut under = vec![candidate(0, 0, 5.0), candidate(1, 0, 1.0)];
        assert_eq!(keep_nearest_chunks(&mut under, 3), 0);
        assert_eq!(
            under.iter().map(|c| c.order).collect::<Vec<_>>(),
            vec![0, 1],
            "under the cap nothing is dropped or reordered"
        );
    }

    /// #4338 — the structural fix is a fixed-slot ring, not a different
    /// ordering for the old cap. A cold ring takes the documented 24-chunk
    /// placement budget, then keeps those slot assignments while admitting
    /// more work on the next frame.
    #[test]
    fn residency_ring_places_in_budget_and_never_moves_residents() {
        let candidate = |order: usize, horizontal: f32| ChunkCandidate {
            order,
            cell: 0,
            base_xz: [order as f32 * GROUNDCOVER_CHUNK_UNITS, 0.0],
            horizontal,
            grow_in: true,
        };
        let candidates: Vec<_> = (0..60)
            .map(|order| candidate(order, order as f32))
            .collect();
        let mut ring = GroundCoverResidency::default();
        let first = ring.reconcile(&candidates, 0.0);
        assert_eq!(first.len(), 24, "cold ring obeys the placement budget");
        let first_slots: Vec<_> = first
            .iter()
            .map(|(slot, chunk)| (*slot, ChunkKey::from_base(chunk.base_xz)))
            .collect();

        let second = ring.reconcile(&candidates, 0.0);
        assert_eq!(second.len(), 48, "the next frame admits another budget");
        for (slot, key) in first_slots {
            assert_eq!(ring.slots[slot], Some(key), "resident chunk moved slots");
        }
    }

    #[test]
    fn residency_ring_grows_existing_slots_but_not_newly_placed_ones() {
        let candidate = |order: usize| ChunkCandidate {
            order,
            cell: 0,
            base_xz: [order as f32 * GROUNDCOVER_CHUNK_UNITS, 0.0],
            horizontal: order as f32,
            grow_in: true,
        };
        let candidates: Vec<_> = (0..25).map(candidate).collect();
        let mut ring = GroundCoverResidency::default();
        let first = ring.reconcile(&candidates[..24], 0.0);
        let existing_slot = first[0].0;
        assert_eq!(ring.entry_progress(existing_slot), 0.0);

        let second = ring.reconcile(&candidates, GROUNDCOVER_INTERACTION_HALF_LIFE_SECONDS);
        assert!(
            (ring.entry_progress(existing_slot)
                - (0.25 / GROUNDCOVER_INTERACTION_HALF_LIFE_SECONDS))
                .abs()
                < f32::EPSILON
        );
        let new_slot = second
            .iter()
            .find_map(|(slot, candidate)| (candidate.order == 24).then_some(*slot))
            .expect("the next placement budget must admit the 25th candidate");
        assert_eq!(ring.entry_progress(new_slot), 0.0);
    }

    #[test]
    fn residency_ring_capacity_is_the_wedge_arena() {
        let mut ring = GroundCoverResidency::default();
        ring.ensure_slot_count();
        assert_eq!(ring.slots.len(), GROUNDCOVER_MAX_CHUNKS as usize);
    }

    /// The cull radius has to bound the chunk, not its centre: a chunk whose
    /// centre is just past the draw distance still has a near corner inside
    /// it, and culling on the centre eats a visible wedge out of the far edge.
    #[test]
    fn chunk_bound_radius_covers_the_footprint() {
        let half_diagonal = (2.0f32).sqrt() * GROUNDCOVER_CHUNK_UNITS * 0.5;
        assert!(
            CHUNK_BOUND_RADIUS >= half_diagonal - 1.0e-3,
            "{CHUNK_BOUND_RADIUS} must bound a {GROUNDCOVER_CHUNK_UNITS}-unit chunk's \
             half-diagonal {half_diagonal}"
        );
    }

    /// #4609 — the O(species) cache keys must agree with the values they
    /// gate: the atlas signature equals the built atlas's own signature on
    /// both the fallback palette and a resolved multi-species one, and the
    /// species-table signature is stable across consecutive reads but
    /// moves when the palette's climate weights change. If the cheap key
    /// drifts from the expensive build's own signature, a changed palette
    /// would publish stale pixels forever.
    #[test]
    fn groundcover_cache_keys_agree_with_the_builds_they_gate() {
        let world = World::new();
        let (signature, count) = groundcover_detail_atlas_signature(&world);
        let atlas = build_groundcover_detail_atlas(&world);
        assert_eq!(count, atlas.species_count);
        assert_eq!(signature, atlas.signature, "fallback palette key drift");

        let mut palette_world = World::new();
        palette_world.insert_resource(GroundCoverPalette::resolve(
            Vec::new(),
            byroredux_core::ecs::components::groundcover::Climate::Arid,
        ));
        let (signature, count) = groundcover_detail_atlas_signature(&palette_world);
        let atlas = build_groundcover_detail_atlas(&palette_world);
        assert_eq!(count, atlas.species_count);
        assert_eq!(signature, atlas.signature, "resolved palette key drift");

        let first = groundcover_species_table_signature(&world);
        let second = groundcover_species_table_signature(&world);
        assert_eq!(first, second, "the table key must be stable per palette");

        let mut changed = World::new();
        let mut species = vec![byroredux_core::ecs::components::groundcover::GroundCoverSpecies::DEFAULT_TEMPERATE];
        species[0].climate_weight.temperate = 0.5;
        changed.insert_resource(byroredux_core::ecs::components::groundcover::GroundCoverPalette {
            species,
            climate: byroredux_core::ecs::components::groundcover::Climate::Temperate,
        });
        assert_ne!(
            groundcover_species_table_signature(&changed),
            groundcover_species_table_signature(&world),
            "a changed climate weight must move the table key"
        );
    }

    /// An empty palette would index `gcSpecies[0]` out of bounds in the blade
    /// shader. `GroundCoverPalette::resolve` already guarantees non-empty;
    /// this pins that the collection preserves the guarantee even with no
    /// resource installed at all.
    #[test]
    fn species_collection_is_never_empty() {
        let world = World::new();
        let mut out = Vec::new();
        collect_groundcover_species(&world, GroundCoverDimmer::NEUTRAL, &mut out);
        assert_eq!(out.len(), 1);
        assert!(out[0].size_range[1] >= out[0].size_range[0]);
    }

    #[test]
    fn tier3_detail_atlas_is_palette_sized_and_carries_height_detail() {
        let world = World::new();
        let atlas = build_groundcover_detail_atlas(&world);
        let edge = GROUNDCOVER_DETAIL_ATLAS_EDGE as usize;
        assert_eq!(atlas.species_count, 1);
        assert_eq!(atlas.pixels.len(), edge * edge * 4);
        assert!(atlas.pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 0));
        assert!(atlas
            .pixels
            .as_chunks::<4>().0.iter()
            .any(|pixel| pixel[3] == u8::MAX));
        // Tier 2 relies on this being a blade silhouette rather than the old
        // checker alpha: every occupied lane extends continuously up a row.
        let first_row_alpha: Vec<u8> = (0..edge)
            .map(|x| atlas.pixels[x * 4 + 3])
            .collect();
        for y in 1..edge {
            let row_alpha: Vec<u8> = (0..edge)
                .map(|x| atlas.pixels[(y * edge + x) * 4 + 3])
                .collect();
            assert_eq!(row_alpha, first_row_alpha);
        }

        let mut palette_world = World::new();
        palette_world.insert_resource(GroundCoverPalette::resolve(
            vec![
                byroredux_core::ecs::components::groundcover::GroundCoverSpecies::DEFAULT_TEMPERATE,
                byroredux_core::ecs::components::groundcover::GroundCoverSpecies::DEFAULT_ARID,
            ],
            byroredux_core::ecs::components::groundcover::Climate::Temperate,
        ));
        let two = build_groundcover_detail_atlas(&palette_world);
        assert_eq!(two.species_count, 2);
        assert_eq!(two.pixels.len(), edge * edge * 2 * 4);
        assert_ne!(two.signature, atlas.signature);
    }

    /// The grass dimmer has to reach the GPU record every frame, or a `WTHR`
    /// cross-fade leaves the sward tinted for whichever weather happened to be
    /// active when the worldspace resolved its palette (#4057).
    #[test]
    fn grass_dimmer_scales_every_authored_colour_but_not_the_sheen() {
        let world = World::new();
        let mut neutral = Vec::new();
        let mut dimmed = Vec::new();
        collect_groundcover_species(&world, GroundCoverDimmer::NEUTRAL, &mut neutral);
        collect_groundcover_species(&world, GroundCoverDimmer(0.5), &mut dimmed);
        for c in 0..3 {
            assert!((dimmed[0].base_colour[c] - neutral[0].base_colour[c] * 0.5).abs() < 1.0e-6);
            assert!((dimmed[0].tip_colour[c] - neutral[0].tip_colour[c] * 0.5).abs() < 1.0e-6);
            assert!(
                (dimmed[0].transmission_sheen[c] - neutral[0].transmission_sheen[c] * 0.5).abs()
                    < 1.0e-6
            );
        }
        // The `.w` lanes are not colours: bend stiffness, ground coupling and
        // the sheen lobe strength all have to survive the multiply untouched.
        assert_eq!(dimmed[0].base_colour[3], neutral[0].base_colour[3]);
        assert_eq!(dimmed[0].tip_colour[3], neutral[0].tip_colour[3]);
        assert_eq!(
            dimmed[0].transmission_sheen[3],
            neutral[0].transmission_sheen[3]
        );
    }

    /// #6201 — the species' average blade length and spread reach the GPU
    /// record, in the lanes the blade shader reads.
    #[test]
    fn species_collection_carries_the_blade_length_distribution() {
        let world = World::new();
        let mut out = Vec::new();
        collect_groundcover_species(&world, GroundCoverDimmer::NEUTRAL, &mut out);
        let species = byroredux_core::ecs::components::groundcover::GroundCoverSpecies::DEFAULT_TEMPERATE;
        assert!(out.iter().all(|gpu| gpu.blade_length
            == [species.blade_length_mean, species.blade_length_cv, 0.0, 0.0]));
    }

    /// §12.3's per-species ground-coupling weight must reach the GPU record
    /// lane the blade fragment shader reads (`tipColour.a`) — the blending
    /// toward the terrain albedo is authored per species, and a default of
    /// zero would silently pin every sward to the species gradient (#4056).
    /// The fallback palette's own coupling weight is the expected value here.
    #[test]
    fn species_table_carries_the_ground_coupling_weight() {
        let world = World::new();
        let mut out = Vec::new();
        collect_groundcover_species(&world, GroundCoverDimmer::NEUTRAL, &mut out);
        let fallback = byroredux_core::ecs::components::groundcover::GroundCoverSpecies::DEFAULT_TEMPERATE;
        assert!((out[0].tip_colour[3] - fallback.ground_coupling).abs() < 1.0e-6);

        let mut palette_world = World::new();
        let mut species = fallback;
        species.ground_coupling = 0.7;
        palette_world.insert_resource(
            byroredux_core::ecs::components::groundcover::GroundCoverPalette {
                species: vec![species],
                climate: byroredux_core::ecs::components::groundcover::Climate::Temperate,
            },
        );
        let mut out = Vec::new();
        collect_groundcover_species(&palette_world, GroundCoverDimmer(0.5), &mut out);
        assert!(
            (out[0].tip_colour[3] - 0.7).abs() < 1.0e-6,
            "an authored coupling weight must survive the dimmer unchanged"
        );
    }

    /// §12.4's disturber list is the actors, nearest first, capped. The cap
    /// is why the sort matters: an unsorted list truncated at 64 would drop
    /// whichever actors the ECS happened to iterate last, which is not stable
    /// between frames — so a distant crowd could evict the actor standing next
    /// to you, and their trail would flicker in and out (#4058).
    #[test]
    fn disturbers_are_actors_sorted_by_horizontal_distance() {
        use byroredux_core::ecs::components::{ActorValues, GlobalTransform};
        let mut world = World::new();
        // Three actors at increasing horizontal distance, plus one entity with
        // a transform but no ActorValues (a prop) that must not appear.
        for (i, x) in [900.0f32, 100.0, 400.0].into_iter().enumerate() {
            let e = world.spawn();
            world.insert(e, ActorValues::from_pairs([(7, 5.0 + i as f32)]));
            world.insert(
                e,
                GlobalTransform {
                    translation: Vec3::new(x, 0.0, 0.0),
                    ..GlobalTransform::IDENTITY
                },
            );
        }
        let prop = world.spawn();
        world.insert(
            prop,
            GlobalTransform {
                translation: Vec3::new(50.0, 0.0, 0.0),
                ..GlobalTransform::IDENTITY
            },
        );

        let mut out = Vec::new();
        collect_groundcover_disturbers(
            &world,
            Vec3::ZERO,
            &mut GroundCoverCollectScratch::default(),
            &mut out,
        );
        assert_eq!(out.len(), 3, "the prop must not disturb anything");
        assert_eq!(out[0].world_xz[0], 100.0);
        assert_eq!(out[1].world_xz[0], 400.0);
        assert_eq!(out[2].world_xz[0], 900.0);
        // No CharacterController on any of them, so each takes the vanilla
        // actor capsule rather than a number invented at the call site.
        assert_eq!(out[0].radius, DEFAULT_DISTURBER_RADIUS);
    }

    /// `character_controller_system` holds `CharacterController` while it reads `Transform`, and
    /// propagation holds `Transform` while it writes `GlobalTransform`. A gather that holds
    /// `GlobalTransform` while it reads `CharacterController` closes that cycle (#3260;
    /// `camera_follow_system` drops its `GlobalTransform` guard first for the same reason). No disturber
    /// fixture had a `CharacterController`, so the lock-order lane (`BYRO_LOCK_ORDER_CHECK=1`) never saw
    /// it. The two edges are taken here the way those systems take them, then the field is gathered.
    #[test]
    fn the_disturber_gather_reads_controllers_after_dropping_global_transform() {
        use byroredux_core::ecs::components::{ActorValues, GlobalTransform, Transform};
        use byroredux_physics::CharacterController;
        let mut world = World::new();
        let actor = world.spawn();
        world.insert(actor, ActorValues::from_pairs([(7, 5.0)]));
        world.insert(actor, Transform::IDENTITY);
        world.insert(actor, GlobalTransform { translation: Vec3::new(100.0, 0.0, 0.0), ..GlobalTransform::IDENTITY });
        let wide = CharacterController { radius: 40.0, ..CharacterController::HUMAN };
        world.insert(actor, wide);
        {
            // `character_controller_system`: `CharacterController` held, then `Transform`.
            let controllers = world.query::<CharacterController>();
            let _transforms = world.query::<Transform>();
            drop(controllers);
        }
        {
            // Propagation: `Transform` held, then `GlobalTransform`.
            let transforms = world.query::<Transform>();
            let _globals = world.query::<GlobalTransform>();
            drop(transforms);
        }
        let mut out = Vec::new();
        collect_groundcover_disturbers(&world, Vec3::ZERO, &mut GroundCoverCollectScratch::default(), &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].radius, 40.0f32.clamp(1.0, MAX_DISTURBER_RADIUS), "the actor's own capsule");
    }

    /// An actor far enough out cannot reach a texel of the field, so it would
    /// cost a per-texel loop iteration to contribute exactly zero.
    #[test]
    fn distant_actors_are_culled_from_the_field() {
        use byroredux_core::ecs::components::{ActorValues, GlobalTransform};
        let mut world = World::new();
        let far = world.spawn();
        world.insert(far, ActorValues::from_pairs([(7, 5.0)]));
        world.insert(
            far,
            GlobalTransform {
                translation: Vec3::new(GROUNDCOVER_INTERACTION_UNITS * 2.0, 0.0, 0.0),
                ..GlobalTransform::IDENTITY
            },
        );
        // Vertically distant but horizontally close: an actor on a ledge above
        // the camera is standing in grass the camera can see, and culling on
        // 3-D distance would drop it — the same reason the chunk cull is
        // horizontal.
        let above = world.spawn();
        world.insert(above, ActorValues::from_pairs([(7, 5.0)]));
        world.insert(
            above,
            GlobalTransform {
                translation: Vec3::new(64.0, 5000.0, 0.0),
                ..GlobalTransform::IDENTITY
            },
        );

        let mut out = Vec::new();
        collect_groundcover_disturbers(
            &world,
            Vec3::ZERO,
            &mut GroundCoverCollectScratch::default(),
            &mut out,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].world_xz, [64.0, 0.0]);
    }

    /// §12.1 supersedes §7's baked dark base. If the gradient still carried a
    /// stand-in for self-shadowing the two would compound and the base of
    /// every blade would go black under the real occlusion term.
    #[test]
    fn the_default_gradients_no_longer_bake_a_self_shadow() {
        use byroredux_core::ecs::components::groundcover::GroundCoverSpecies;
        for sp in [
            GroundCoverSpecies::DEFAULT_TEMPERATE,
            GroundCoverSpecies::DEFAULT_ARID,
        ] {
            let lum = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            let base = lum(sp.colour_gradient[0]);
            let tip = lum(sp.colour_gradient[1]);
            assert!(
                base > tip * 0.7,
                "base {base} is still a darkened tip {tip} — §12.1 now computes \
                 that term and the two would compound (#4057)"
            );
            assert!(base < tip, "the sheath is still paler than the lamina");
        }
    }

    /// #4056 — §12.3's blade-side terrain UV formula must reproduce the UV
    /// `cell_loader/terrain.rs` authored the terrain vertices with, or the
    /// ground colour a blade couples to is sampled from the wrong texel —
    /// plausible-looking, wrong, and only visible as a colour mismatch
    /// against the terrain behind the blade (the exact failure class
    /// `terrain_sample.glsl`'s grid-mapping block warns about, mirrored row
    /// included). The blade vertex shader can't be executed here, so both
    /// formulas are transliterated and compared over a world-position sweep
    /// of one cell; the shader reads the same constants from
    /// `shader_constants.glsl`, whose values come from the same core items
    /// this test uses.
    #[test]
    fn groundcover_terrain_uv_matches_terrain_rs() {
        use byroredux_core::math::coord::{
            EXTERIOR_CELL_UNITS, LAND_GRID_VERTS, LAND_TEXTURE_TILES_PER_CELL,
            LAND_VERTEX_SPACING,
        };

        let origin = [16384.0_f32, -8192.0_f32];
        let tiles = LAND_TEXTURE_TILES_PER_CELL;
        // The authoring formula, verbatim from `cell_loader/terrain.rs`'s
        // vertex loop: `u = col/(GRID-1) * tiles`,
        // `v = (1 - row/(GRID-1)) * tiles`, row/col the grid indices.
        let authored = |wx: f32, wz: f32| {
            let col = (wx - origin[0]) / LAND_VERTEX_SPACING;
            let row = (origin[1] - wz) / LAND_VERTEX_SPACING;
            (
                col / (LAND_GRID_VERTS as f32 - 1.0) * tiles,
                (1.0 - row / (LAND_GRID_VERTS as f32 - 1.0)) * tiles,
            )
        };
        // The blade shader's reconstruction: world position scaled out of the
        // cell size, with the row axis' world-Z opposition folded into the
        // `+ tiles` offset.
        let blade_shader = |wx: f32, wz: f32| {
            (
                (wx - origin[0]) * (tiles / EXTERIOR_CELL_UNITS),
                (wz - origin[1]) * (tiles / EXTERIOR_CELL_UNITS) + tiles,
            )
        };

        // Every grid vertex plus off-grid bilinear positions: the terrain
        // sample the blade takes is at an arbitrary base, not a vertex.
        for step in 0..=64u32 {
            let t = step as f32 / 64.0;
            let wx = origin[0] + t * EXTERIOR_CELL_UNITS * 0.75;
            let wz = origin[1] - t * EXTERIOR_CELL_UNITS * 0.6;
            let (au, av) = authored(wx, wz);
            let (bu, bv) = blade_shader(wx, wz);
            assert!(
                (au - bu).abs() < 1.0e-4 && (av - bv).abs() < 1.0e-4,
                "blade UV {bu:.6},{bv:.6} diverges from the authored {au:.6},{av:.6} \
                 at world {wx},{wz}"
            );
        }
    }

    /// #7562 — the scatter and model passes read each cell's vertices from the
    /// bound global buffer, so a cell the geometry rebuild has not reached is
    /// not published.
    #[test]
    fn a_non_resident_terrain_cell_is_not_published_to_the_scatter() {
        let src = byroredux_core::source_scan::production_text_or_whole(include_str!("groundcover.rs"));
        let body = &src[src.find("pub(crate) fn collect_groundcover_frame(").expect("the collector")..];
        let gate = body
            .find(".filter(|_| mesh_registry.is_geometry_resident(mesh.0))")
            .expect("the cell walk must gate on geometry residency");
        let offset = body
            .find("vertex_offset: gpu_mesh.global_vertex_offset,")
            .expect("the cell record must still carry the offset");
        assert!(gate < offset);
    }
}
#[cfg(test)]
mod palette_decode_tests {
    use super::srgb_to_linear;

    /// The palette is display-space; the decode is the standard sRGB EOTF.
    #[test]
    fn palette_channels_decode_with_the_srgb_transfer() {
        assert_eq!(srgb_to_linear(0.0), 0.0);
        assert!((srgb_to_linear(1.0) - 1.0).abs() < 1.0e-6);
        // The arid tip's green, 0.46, was used raw as albedo (2-3x real grass
        // reflectance); decoded it is ~0.179.
        assert!((srgb_to_linear(0.46) - 0.1790).abs() < 1.0e-3);
        assert!((srgb_to_linear(0.5) - 0.2140).abs() < 1.0e-3);
        // The linear segment near black.
        assert!((srgb_to_linear(0.02) - 0.02 / 12.92).abs() < 1.0e-7);
        // Out-of-range input is clamped, never NaN into the GPU table.
        assert_eq!(srgb_to_linear(-1.0), 0.0);
        assert!((srgb_to_linear(7.0) - 1.0).abs() < 1.0e-6);
    }

    /// The detail atlas texel is the display value itself (the sRGB texture
    /// decodes it on sample), so the terrain's grass layer and the blades end
    /// up with the same linear colour.
    #[test]
    fn detail_atlas_texels_store_display_values() {
        use byroredux_core::ecs::World;
        let atlas = super::build_groundcover_detail_atlas(&World::new());
        let temperate = byroredux_core::ecs::components::groundcover::GroundCoverSpecies::DEFAULT_TEMPERATE;
        let base = temperate.colour_gradient[0];
        let tip = temperate.colour_gradient[1];
        let expected = |c: [f32; 3]| c.map(|v| (v * 255.0).round() as u8);
        let texels: std::collections::HashSet<[u8; 3]> = atlas
            .pixels
            .as_chunks::<4>().0.iter()
            .map(|p| [p[0], p[1], p[2]])
            .collect();
        assert!(texels.contains(&expected(base)) && texels.contains(&expected(tip)));
    }
}
