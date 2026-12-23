//! Per-cell reference loading: walk PlacedRefs, expand PKIN/SCOL
//! containers, parse NIFs/SPTs through the registry cache, and dispatch
//! to `spawn_placed_instances` for actual entity creation.
//!
//! The bulk of cell load time lives here — parsing NIFs (cache miss
//! path), expanding container placements, resolving base records,
//! and committing the per-cell NifImportRegistry deltas.

use byroredux_core::ecs::components::water::{WaterCurrentVolume, WaterFlow, WaterVolume};
use byroredux_core::ecs::components::FormIdComponent;
use byroredux_core::ecs::{EntityId, GlobalTransform, Transform, World};
use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
use byroredux_core::math::{Quat, Vec3};
use byroredux_plugin::esm;
use byroredux_renderer::VulkanContext;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::asset_provider::{MaterialProvider, TextureProvider};
use crate::components::VisibleWhenDistant;
use crate::npc_spawn::{NpcSpawnJob, NpcSpawnProgress};

use crate::zup_yup::euler_zup_to_quat_yup_refr;
use super::load_order::{self, plugin_for_form_id, LoadOrder};
use super::nif_import_registry::{canonical_model_path_key, CachedNifImport, NifImportRegistry};
use super::refr::{
    build_refr_texture_overlay, build_refr_texture_overlay_over, expand_pkin_placements,
    expand_scol_placements_if, scol_cm_path, RefrTextureOverlay, SynthPlacement,
};
use super::spawn::spawn_placed_instances;
use super::FrameTimeBudget;

mod attach;
/// The ObScript dialect a game's extender calls decode in, for the preflight's eager script scan (LMC-SCR-005).
pub(crate) use attach::obscript_dialect_for;
mod import;

use attach::{attach_script_for_refr, trigger_volume_from_phantom, trigger_volume_from_primitive};
// M47.2 — also the barter menu's stand-in for an unloaded merchant chest.
pub(crate) use attach::{attach_container_inventory, authored_container_inventory};
// Re-exported (not just `use`d) so the sibling `spawn` module can share this
// helper instead of duplicating its body (D22-3 / #2121).
pub(crate) use attach::attach_light_flicker_if_needed;
// Re-exported so the sibling `partial` module (streaming-worker drain path)
// can populate `furniture` the same way the
// synchronous import path does, instead of hardcoding `None` for data it
// already has the `&NifScene` to compute (#3072 / #3074).
pub(crate) use attach::{furniture_component, stamp_authored_furniture};
pub(super) use import::parse_and_import_nif_pub;
pub(crate) use import::read_spt;
// The streaming worker's cache-fill path applies the same root rule.
pub(crate) use import::{placement_replaces_model_root, prepare_placed_model_scene};
// Consumed only by the sibling `attach_points_spawn_tests` (#[cfg(test)]);
// gate the re-export so it isn't an unused import in the non-test build.
#[cfg(test)]
pub(crate) use attach::{attach_points_component, child_attach_connections_component};
use import::parse_and_import_nif;

pub(super) struct RefLoadResult {
    pub(super) entity_count: usize,
    /// The cell's chosen spawn point — the first door's own placement if the
    /// cell has one (a guaranteed walkable threshold), else the bounding-box
    /// centroid of every placed REFR, else world origin for an empty cell.
    /// See the `door_pos` local in [`load_references`] for the precedence
    /// rationale.
    pub(super) center: Vec3,
}

/// Owned continuation for the placed-reference phase of a cell load.
///
/// Every field that used to live on `load_references`' stack lives here so
/// exterior streaming can return to the main loop between REFRs without
/// duplicating the interior/reference pipeline.
/// One SCOL/PKIN REFR's expanded child placements plus the shared texture
/// overlay that applies to all of them: a [`SynthPlacement`] per child (a
/// pack-in template child carrying its own swaps gets its own overlay at
/// spawn, #6260). Named so `ReferenceLoadJob`'s resume cache doesn't trip
/// `clippy::type_complexity` (#2409 / TD1-006).
pub(super) type SynthChildPlan = (Vec<SynthPlacement>, Option<RefrTextureOverlay>);

pub(super) struct ReferenceLoadJob {
    next_ref: usize,
    /// Next synthetic child inside the current SCOL/PKIN-expanded REFR.
    next_synth: usize,
    /// Cached SCOL/PKIN child-placement expansion + shared texture overlay
    /// for the REFR currently at `next_ref`. `None` until first computed
    /// for this REFR, and cleared again once `next_ref` advances. A budget
    /// yield partway through a REFR's `synth_refs` resumes from this cache
    /// instead of re-walking `scol.parts`/`.placements` and recomposing
    /// every child transform from scratch (#2277 / PERF-D7-03).
    current_ref_synth: Option<SynthChildPlan>,
    /// Sub-REFR continuation for an actor whose NIF bundle spans frames.
    active_npc: Option<NpcSpawnJob>,
    cache_hits_at_entry: u64,
    cache_misses_at_entry: u64,
    cache_size_at_entry: usize,
    door_pos: Option<Vec3>,
    enable_skipped: u32,
    absorbed_skipped: u32,
    absorbed_interactive_retained: u32,
    npc_pending: u32,
    npc_pending_sample: Vec<u32>,
    idle_pool: Vec<u32>,
    accum: RefLoadAccum,
}

pub(super) enum ReferenceLoadProgress {
    Pending(Box<ReferenceLoadJob>),
    Complete(RefLoadResult),
}

impl ReferenceLoadJob {
    /// Test-only continuation carrying nothing but the staged clip
    /// handles [`Self::cancel`] is responsible for. Every other field is
    /// at its start-of-cell value, so the job is inert apart from the
    /// release path under test (#3377).
    #[cfg(test)]
    pub(super) fn with_pending_clip_handles(
        pending_clip_handles: HashMap<String, u32>,
    ) -> Box<Self> {
        let mut accum = RefLoadAccum::new();
        accum.pending_clip_handles = pending_clip_handles;
        Box::new(ReferenceLoadJob {
            next_ref: 0,
            next_synth: 0,
            current_ref_synth: None,
            active_npc: None,
            cache_hits_at_entry: 0,
            cache_misses_at_entry: 0,
            cache_size_at_entry: 0,
            door_pos: None,
            enable_skipped: 0,
            absorbed_skipped: 0,
            absorbed_interactive_retained: 0,
            npc_pending: 0,
            npc_pending_sample: Vec::new(),
            idle_pool: Vec::new(),
            accum,
        })
    }

    /// Release clip handles registered by cache-miss REFRs that never reached
    /// the end-of-cell cache commit because streaming cancelled the cell.
    pub(super) fn cancel(self, world: &World) {
        if self.accum.pending_clip_handles.is_empty() {
            return;
        }
        let mut clip_reg = world.resource_mut::<byroredux_core::animation::AnimationClipRegistry>();
        for handle in self.accum.pending_clip_handles.into_values() {
            clip_reg.release(handle);
        }
    }
}

// #6714 — the RT precision ceiling lives in `components::render`, where the render collector's fog-volume
// clamp reads it; this path stays valid for the cell loader.
pub(crate) use crate::components::RT_ABSOLUTE_PRECISION_CEILING;

/// Whether a precombined CSG bake may replace this REFR entirely.
///
/// Only render-only static geometry is safe to erase from the ECS. FURN,
/// CONT, ACTI, TERM, and MSTT records carry interaction, inventory, scripts,
/// furniture markers, or runtime motion that the flattened CSG cannot
/// preserve, so dropping the REFR costs their gameplay identity. SCOL is also
/// render-only once expanded into its baked static geometry.
///
/// #2699 is closed by the #5484 census: the skip set is now the XCRI pair
/// tail, and it is 100% STAT/SCOL (959,238 refs across Fallout4.esm + DLCs;
/// XCRI ∩ XPRI = 0). Interactive types never enter it, so the "is the
/// furniture baked?" question this gate used to hedge — and the pre-#5484
/// XPRI-fed skip set that DID suppress 21,769 interactive REFRs' statics
/// wrongly — cannot arise from this data. The type filter stays as defence
/// in depth: a mod hand-authoring an XCRI entry for a FURN keeps its
/// runtime identity and merely double-draws.
pub(crate) fn precombine_can_replace_record(record_type: Option<byroredux_plugin::RecordType>) -> bool {
    matches!(
        record_type,
        Some(byroredux_plugin::RecordType::STAT | byroredux_plugin::RecordType::SCOL)
    )
}

/// The per-REFR skips ahead of any spawn work in
/// [`load_references_budgeted`]: whether `placed_ref` is left out of this
/// cell's load. Moved out of the loop to keep it within its size pin (#5096).
fn skipped_before_spawn(
    job: &mut ReferenceLoadJob,
    world: &World,
    index: &esm::cell::EsmCellIndex,
    placed_ref: &esm::cell::PlacedRef,
    absorbed_refs: &std::collections::HashSet<u32>,
) -> bool {
    // XCT-LOC-002 — an actor that has moved to another space is spawned there
    // by the relocation step, at its ledger pose, never by its home cell's list.
    if super::relocated::skipped_at_home(world, placed_ref.form_id) {
        return true;
    }
    // #1188 / #5484 — FO4+ PreCombined absorption skip. This REFR's XCRI pair
    // says the bake tool folded its geometry into the `_oc.nif` for that
    // pair's hash, and the precombined-spawn pass (earlier in this load)
    // confirmed that bake drew geometry. Filtering here prevents double
    // geometry.
    if absorbed_refs.contains(&placed_ref.form_id) {
        let record_type = index
            .statics
            .get(&placed_ref.base_form_id)
            .map(|object| object.record_type);
        if precombine_can_replace_record(record_type) {
            job.absorbed_skipped += 1;
            return true;
        }
        job.absorbed_interactive_retained += 1;
    }
    false
}

#[cfg(test)]
mod precombine_absorption_tests {
    use super::precombine_can_replace_record;
    use byroredux_plugin::RecordType;

    #[test]
    fn only_render_only_records_are_fully_replaced_by_csg() {
        assert!(precombine_can_replace_record(Some(RecordType::STAT)));
        assert!(precombine_can_replace_record(Some(RecordType::SCOL)));

        for interactive in [
            RecordType::MSTT,
            RecordType::FURN,
            RecordType::CONT,
            RecordType::ACTI,
            RecordType::TERM,
            RecordType::DOOR,
        ] {
            assert!(
                !precombine_can_replace_record(Some(interactive)),
                "{} must retain its individual runtime identity",
                interactive.as_str(),
            );
        }
        assert!(!precombine_can_replace_record(None));
    }
}

/// Returns the cell's largest absolute world-coordinate magnitude when
/// it reaches [`RT_ABSOLUTE_PRECISION_CEILING`], else `None`. `None` for
/// an empty cell (bounds still `±INF`). Pure helper so the cell-load
/// guard is unit-testable without the full loader. See #1495.
fn worldspace_extent_over_rt_ceiling(bounds_min: Vec3, bounds_max: Vec3) -> Option<f32> {
    if !bounds_min.x.is_finite() {
        return None; // empty cell — no placements accumulated into bounds
    }
    let extent = bounds_min.abs().max(bounds_max.abs()).max_element();
    (extent >= RT_ABSOLUTE_PRECISION_CEILING).then_some(extent)
}

/// Shared reference-loading pipeline: resolve base forms, load NIFs, spawn entities.
///
/// `load_order` holds the global plugin basenames (lowercase) — used
/// only to enrich the loud-fail diagnostic when a REFR's
/// `base_form_id` doesn't resolve. Pass `&[]` for legacy single-plugin
/// callers; the cell loader entry points (`load_cell_with_masters`,
/// `load_exterior_cells_with_masters`) thread the real load order.
/// See M46.0 / #561.
#[tracing::instrument(
    name = "load_references",
    skip_all,
    fields(ref_count = refs.len(), actor_count = record_index.npcs.len() + record_index.creatures.len(), race_count = races.len(), game = ?game, label = label),
)]
#[allow(clippy::too_many_arguments)] // Cell reference loader: the record indexes, world, GPU context and providers are separate caller-owned borrows.
pub(super) fn load_references(
    refs: &[esm::cell::PlacedRef],
    index: &esm::cell::EsmCellIndex,
    record_index: &byroredux_plugin::esm::records::EsmIndex,
    races: &HashMap<u32, byroredux_plugin::esm::records::RaceRecord>,
    game: byroredux_plugin::esm::reader::GameKind,
    // #7948 — the references are an interior cell's (`PlacementCtx::interior`).
    interior: bool,
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
    label: &str,
    load_order: &LoadOrder,
    // #1188 / #5484 — FO4+ PreCombined baked REFR form IDs (the XCRI
    // pair refs whose `_oc.nif` bake actually spawned; see
    // `effective_absorbed_refs`). Skip placement for any REFR in this
    // set: the CK's bake tool already folded its geometry into a
    // `meshes\precombined\<cell>_<hash>_oc.nif` file that the
    // precombined spawn step (earlier in this load) brought in.
    // Spawning here would produce double geometry + z-fighting on
    // every wall / floor / ceiling.
    absorbed_refs: &std::collections::HashSet<u32>,
) -> RefLoadResult {
    let mut budget = FrameTimeBudget::unlimited();
    match load_references_budgeted(
        refs,
        index,
        record_index,
        races,
        game,
        interior,
        world,
        ctx,
        tex_provider,
        mat_provider,
        label,
        load_order,
        absorbed_refs,
        None,
        &mut budget,
    ) {
        ReferenceLoadProgress::Complete(result) => result,
        ReferenceLoadProgress::Pending(_) => {
            unreachable!("an unlimited reference-load budget cannot yield")
        }
    }
}

/// Whether the loaded cell that created or newly enabled references spawn
/// into is an interior, for [`load_references`]' `interior` argument. The
/// cell's lighting is installed before any of its references spawn.
pub(super) fn loaded_cell_is_interior(world: &World) -> bool {
    world
        .try_resource::<crate::components::CellLightingRes>()
        .is_some_and(|lighting| lighting.is_interior)
}

/// Advance the shared reference loader until the cooperative deadline expires.
///
/// A normal synthetic placement is the atomic progress unit. SCOL/PKIN
/// expansions can yield between children, and NPC children can additionally
/// yield between their skeleton/body/head/armor NIFs. The first unit is always
/// admitted by [`FrameTimeBudget`], preserving deterministic ordering and
/// forward progress when an individual NIF itself exceeds the target.
#[allow(clippy::too_many_arguments)]
pub(super) fn load_references_budgeted(
    refs: &[esm::cell::PlacedRef],
    index: &esm::cell::EsmCellIndex,
    record_index: &byroredux_plugin::esm::records::EsmIndex,
    races: &HashMap<u32, byroredux_plugin::esm::records::RaceRecord>,
    game: byroredux_plugin::esm::reader::GameKind,
    // #7948 — the references are an interior cell's (`PlacementCtx::interior`).
    interior: bool,
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    mut mat_provider: Option<&mut MaterialProvider>,
    label: &str,
    load_order: &LoadOrder,
    absorbed_refs: &std::collections::HashSet<u32>,
    job: Option<Box<ReferenceLoadJob>>,
    budget: &mut FrameTimeBudget,
) -> ReferenceLoadProgress {
    // #5223/#5248 — FO3/FNV's script-killed corpses (dismember-trigger
    // links + kill-on-load base scripts). FormIDs are global, but a
    // trigger and its target never share one of these calls: the
    // persistent CELL applies with `local_refs`, each grid cell with its
    // own `cell.references` — so the per-call computation #5223 shipped
    // missed every exterior trigger → persistent-target link (29
    // live-base FO3 corpses). Compute over every cell ONCE per load
    // order, cache as a resource, consult from every apply — computed
    // before the job branch so a resumed job reads the same set.
    // #5304 — the load order is what proves a matching SCPT is
    // vanilla-defined (exact EDID + defining-plugin gate) rather than a
    // mod name-alike or an override of a vanilla script.
    // SAVE-2 — drop the load-order-resolved caches built under a different load order before anything below
    // reads them: a live load can re-parse the save's masters and move every slot.
    load_order::discard_stale_load_order_caches(world, load_order);
    let cached = world
        .try_resource::<super::reference_state::ScriptKilledCorpseForms>()
        .map(|killed| Arc::clone(&killed.0));
    let script_killed_corpses = cached.unwrap_or_else(|| {
        let killed = super::reference_state::script_killed_corpse_forms_for_load_order(
            record_index,
            load_order,
        );
        let shared = Arc::new(killed);
        world.insert_resource(super::reference_state::ScriptKilledCorpseForms(Arc::clone(
            &shared,
        )));
        shared
    });
    let mut job = if let Some(job) = job {
        job
    } else {
        // CHARAL: build the per-game derived-stat ruleset once (idempotent across
        // cells) so `GetActorValue` can compute actor-general derived stats (Carry
        // Weight, Melee Damage, …) for actors that don't carry the value directly.
        if world
            .try_resource::<byroredux_core::character::CharacterRuleset>()
            .is_none()
            && let Some(rs) = crate::npc_spawn::build_character_ruleset(record_index) {
                world.insert_resource(rs);
            }
        if world.try_resource::<byroredux_core::character::regen::PoolRegenConfig>().is_none()
            && let Some(regen) = record_index
                .character_rules
                .build_tes_pool_regen(|name| record_index.actor_value_form_id(name), |name| record_index.game_setting_float(name))
        {
                world.insert_resource(regen);
            }
        // #6350 — same idempotent-once construction for the VATS tuning
        // model and the ActionPoints regen lane. Nothing is inserted on
        // non-Fallout loads (the builder returns None there), and a
        // Fallout load whose ActionPoints AVIF failed to resolve still
        // gets the model — regen alone stays inert, the degraded rule.
        if world
            .try_resource::<byroredux_core::character::VatsModel>()
            .is_none()
            && let Some((model, regen)) = crate::npc_spawn::build_vats_model(record_index) {
                world.insert_resource(model);
                world.insert_resource(regen);
            }
        // VATS-LIMB-006/-011 - the crippled-limb effects, beside the VATS model: present only where the profile
        // seeds body conditions (FO3/FNV), idempotent-once like the rest.
        if world.try_resource::<crate::limbs::LimbEffects>().is_none()
            && let Some(effects) = crate::limbs::build_limb_effects(record_index) {
                world.insert_resource(effects);
            }
        // #3092 — same idempotent-once construction for the Melee Damage
        // AVIF id `byroredux/src/combat.rs`'s `attack_damage` needs to look
        // the CharacterRuleset row above back up at combat time. Absent on
        // any game that authors no `MeleeDamage` AVIF (FO4, TES) — combat
        // just sees no config and swings at the flat baseline, same as
        // before this fix.
        if world
            .try_resource::<byroredux_core::character::MeleeDamageConfig>()
            .is_none()
            && let Some(config) = crate::npc_spawn::build_melee_damage_config(record_index) {
                world.insert_resource(config);
            }
        // Process-lifetime cache of parsed-and-imported NIF scene data
        // (`NifImportRegistry`, #381). Each unique mesh is parsed exactly
        // once across the entire process — subsequent placements of the
        // same model in this cell *and* later cells reuse the shared
        // `Arc` and only pay the per-reference spawn cost (vertex upload,
        // texture resolve, entity insertion). A `None` entry records a
        // mesh that failed to parse — we skip subsequent placements of
        // the same model silently. Per-cell hit/miss accounting (the
        // numbers logged at end-of-cell) is computed against the lifetime
        // counters by snapshotting them at entry.
        let (cache_hits_at_entry, cache_misses_at_entry, cache_size_at_entry) = {
            let reg = world.resource::<NifImportRegistry>();
            (reg.core.hits(), reg.core.misses(), reg.len())
        };
        // First door REFR's own placement in THIS cell (not its XTEL
        // destination) — a strictly better spawn-point candidate than the raw
        // bounding-box centroid below. A door is always placed on a walkable
        // threshold; the centroid of every placed REFR (statics, NPCs, invisible
        // trigger volumes, far-flung markers) has no such guarantee and can land
        // inside a wall, a stairwell void, or genuinely outside the interior
        // shell for L-shaped/multi-wing cells — the reported "spawns at random
        // points, sometimes outside the interior" bug. See the `center` doc
        // comment on `RefLoadResult`/`CellLoadResult`.
        let door_pos: Option<Vec3> = None;
        let enable_skipped = 0u32;
        // #1188 — count REFRs skipped because the CK baked them into a
        // precombined `_oc.nif`. Surfaced in the end-of-cell summary so an
        // operator can spot a missing precombined-spawn step (would manifest
        // as "absorbed=N but baked=0" in the summary below).
        let absorbed_skipped = 0u32;
        let absorbed_interactive_retained = 0u32;
        // `npc_pending` was the Phase 0/2 telemetry for pre-baked-FaceGen
        // games waiting on Phase 4's spawn path — kept (unused after
        // Phase 4 wired) so the cell summary's "0 ACHR refs ... pending"
        // line stays a coherent zero rather than disappearing entirely.
        // M41.0 lands every supported game on a real spawn function;
        // if a future game variant doesn't satisfy either predicate,
        // these fall back to the original telemetry shape.
        let npc_pending: u32 = 0;
        let npc_pending_sample: Vec<u32> = Vec::with_capacity(8);

        // M41.0 Phase 2 + M41.5 Phase A — resolve the shared per-cell idle
        // pool once before the REFR loop; it is threaded through every
        // `NpcSpawnJob::runtime` call, where each NPC picks + phase-desyncs its
        // own handle. `load_idle_pool` is path-keyed memoised (#790), so
        // re-entry across cell loads is a HashMap hit — neither the BSA
        // extract nor `AnimationClipRegistry::add` runs a second time for
        // the same `kf_path`. Returns an empty pool when the game is on the
        // Havok-animation track (Skyrim+/FO4+) or the KF isn't archived —
        // those NPCs just spawn without an animation player. Gender variation
        // is collapsed: FNV vanilla ships only `_male\idle.kf` and uses it
        // for both genders. The `Gender` argument was dropped from these
        // resolvers in #1117 / TD8-018; re-introduce it when a game variant
        // actually ships separate clips.
        let idle_pool = if game.has_kf_animations() {
            crate::npc_spawn::load_idle_pool(world, tex_provider, game)
        } else {
            Vec::new()
        };

        // M42.10 — warm the registry with the shared humanoid walk clip so
        // each spawn job's finalize path lookup
        // (`humanoid_walk_kf_path` → `AnimationClipRegistry::get_by_path`)
        // hits. Path-keyed memoised like the idle pool; a `None` here (not
        // archived) simply means NPCs spawn without a walk cycle.
        if game.has_kf_animations() {
            crate::npc_spawn::load_walk_clips(world, tex_provider, game);
        }

        // M42.1 — resolve the sit-enter clip (handle, duration) once per cell
        // (archive provider available here; `sandbox_seat_system` has none) into
        // the `SandboxSitClip` resource. `None` for Skyrim+/Havok games → those
        // actors are not seated.
        let sit_clip = crate::npc_spawn::load_sit_clip(world, tex_provider, game);
        if let Some(mut r) = world.try_resource_mut::<crate::components::SandboxSitClip>() {
            r.0 = sit_clip;
        }
        // AIP-SIT-002 — and the lying-down enter clips a sleeper on a bed holds instead of the sit pose.
        let sleep_clips = crate::npc_spawn::load_sleep_clips(world, tex_provider, game);
        if let Some(mut r) = world.try_resource_mut::<crate::components::SleepEnterClips>() {
            *r = sleep_clips;
        }

        // AIP-UW-006 — resolve the crouched reload clips (one per FO3/FNV weapon animation class) once per
        // cell into the `SneakReloadClips` resource, which `use_weapon_system` reads for Crouch To Reload.
        let sneak_reload = crate::npc_spawn::load_sneak_reload_clips(world, tex_provider, game);
        if let Some(mut r) = world.try_resource_mut::<crate::components::SneakReloadClips>() {
            *r = sneak_reload;
        }

        // #2147 / ECS-2507-01 — prune reservations whose furniture is gone,
        // rather than clearing the whole set.
        //
        // This ran once per cell, and the exterior grid path calls
        // `load_references` per `(gx, gy)` — 49 wholesale clears on `--radius 3`,
        // and again for every cell streamed in at a boundary crossing while
        // previously-loaded cells and their seated actors are still resident.
        // `Seated` is a one-shot terminal marker, so an actor that already sat
        // never re-asserts its claim: the clear released seats that were still
        // physically occupied, and the next unseated actor within
        // `SEAT_SEARCH_RADIUS` could claim the same `(furniture, marker)`.
        //
        // The old comment justified the clear with "entity ids reset on unload".
        // They don't — `World::despawn` documents that IDs are never reclaimed
        // (#372) and `next_entity` only grows, so a stale entry can never alias a
        // *new* furniture entity. The clear was only bounding set growth, at the
        // cost of the per-marker exclusivity the resource exists to provide.
        //
        prune_seat_reservations(world);

        Box::new(ReferenceLoadJob {
            next_ref: 0,
            next_synth: 0,
            current_ref_synth: None,
            active_npc: None,
            cache_hits_at_entry,
            cache_misses_at_entry,
            cache_size_at_entry,
            door_pos,
            enable_skipped,
            absorbed_skipped,
            absorbed_interactive_retained,
            npc_pending,
            npc_pending_sample,
            idle_pool,
            accum: RefLoadAccum::new(),
        })
    };

    // Per-call NIF-cache accumulators (this_call_hits / misses / pending_new
    // / pending_hits / pending_clip_handles) live on `accum` and are committed
    // to `NifImportRegistry` in a single `resource_mut` borrow after the loop
    // rather than a write lock per REFR (#523 / #635 / #544). See the
    // `RefLoadAccum` field docs for each one's role.
    let cell = CellLoadCtx {
        index,
        record_index,
        game,
        tex_provider,
        load_order,
        interior,
    };
    while job.next_ref < refs.len() {
        if budget.should_yield() {
            return ReferenceLoadProgress::Pending(job);
        }
        let placed_ref = &refs[job.next_ref];
        if skipped_before_spawn(&mut job, world, index, placed_ref, absorbed_refs) {
            job.next_ref += 1;
            budget.complete_unit();
            continue;
        }

        // Convert the outer REFR's placement (Z-up Bethesda → Y-up
        // renderer). For normal REFRs this is the spawn transform; for
        // SCOL REFRs it's the parent transform the child placements
        // compose against. #1617 — route through the coord SoT
        // (`zup_to_yup_pos`) rather than an inline `(x, z, -y)` so a future
        // change to the canonical swap can't silently skip this hot REFR
        // placement path. Bit-identical to the old inline form.
        let outer_pos = Vec3::from_array(byroredux_core::math::coord::zup_to_yup_pos(
            placed_ref.position,
        ));
        let outer_rot = euler_zup_to_quat_yup_refr(
            placed_ref.rotation[0],
            placed_ref.rotation[1],
            placed_ref.rotation[2],
        );
        let outer_scale = placed_ref.scale;

        // A REFR carrying an XTEL payload is a door — remember the FIRST
        // one's own placement as the spawn-point candidate (see the
        // `door_pos` declaration above). Deliberately the first in load
        // order, not "the" entrance — this loader has no notion of which
        // door the player narratively used, so any door in this cell is a
        // guaranteed-walkable improvement over the bounding-box centroid.
        if job.door_pos.is_none() && placed_ref.teleport.is_some() {
            job.door_pos = Some(outer_pos);
        }

        // #2277 / PERF-D7-03 — a budget yield partway through a large
        // SCOL/PKIN's `synth_refs` stashes the already-expanded list (and
        // its shared overlay) on `job.current_ref_synth`; reuse it here
        // instead of re-expanding from scratch on the resumed tick.
        let (synth_refs, refr_overlay) = expand_reference_children(
            &mut job,
            tex_provider,
            index,
            load_order,
            placed_ref,
            outer_pos,
            outer_rot,
            outer_scale,
        );

        // #2026 / SCR-D7-NEW2-01 — the outer REFR's own VMAD
        // (`placed_ref.script_instance`) is a property of that single
        // REFR, not of each synthetic child a SCOL/PKIN expansion fans
        // it out into. Attach it only to the first child; the remaining
        // N-1 pass `None` so a VMAD-scripted SCOL/PKIN's behavior
        // (including the `OnCellLoadEvent` that follows a successful
        // attach) instantiates once per REFR, not once per decorative
        // piece. Mirrors the texture-overlay sharing above (#584) in
        // spirit — one REFR-level property, applied once — but VMAD
        // attachment is behavioral, not visual, so it goes to a single
        // child instead of being broadcast to all of them.
        // #4327 — one `Disable()` check per REFR, ahead of every spawn
        // branch. Only the static-mesh path reached `spawn_placed_instances`'
        // gate; the actor job, trigger volumes and LIGH/fxlight placements
        // bypassed it, so a disabled NPC, trigger or light came back in full
        // on the next load. A disabled REFR keeps its identity and scripts —
        // as a disabled mesh placement keeps its root — but spawns no content.
        //
        // #4813 — the authored "Initially Disabled" flag is the default a
        // scripted `Enable()` overrides. #6077 — an `XESP` child's state is
        // its parent's, resolved through the load order's table (the parent
        // may live in another cell); the child's own flag is inert. A child
        // its parent disables keeps its root, identity and scripts like any
        // disabled REFR, instead of the pre-#6077 skip that assumed every
        // parent enabled (56% of FNV's children spawned in the wrong state).
        let placement_disabled = super::spawn::reference_is_disabled(
            world,
            placed_ref.form_id,
            placed_ref.initially_disabled,
            placed_ref.enable_parent,
        );
        if placement_disabled && placed_ref.enable_parent.is_some() {
            job.enable_skipped += 1;
        }
        let synth_count = synth_refs.len();
        let mut synth_idx = job.next_synth;
        while synth_idx < synth_count {
            if budget.should_yield() {
                job.current_ref_synth = Some((synth_refs, refr_overlay));
                return ReferenceLoadProgress::Pending(job);
            }
            let (child_form_id, ref_pos, ref_rot, ref_scale) = {
                let (form_id, pos, rot, scale, _) = &synth_refs[synth_idx];
                (*form_id, *pos, *rot, *scale)
            };

            // #7811 — a reference to a leveled list loads as the actor it generated.
            let spawn = super::leveled_actor::actor_spawn(world, record_index, placed_ref, child_form_id, !placement_disabled);
            let child_form_id = spawn.base;

            if let Some(npc) = record_index.actor(child_form_id) {
                let (record, script_base) = spawn.with_template(record_index, npc);
                match advance_actor_synth(
                    &mut job,
                    world,
                    ctx,
                    tex_provider,
                    &mut mat_provider,
                    record_index,
                    races,
                    game,
                    load_order,
                    &script_killed_corpses,
                    budget,
                    placed_ref,
                    &record,
                    child_form_id,
                    script_base,
                    ref_pos,
                    ref_rot,
                    ref_scale,
                    synth_idx,
                    placement_disabled,
                ) {
                    ActorSynthStep::Yield => {
                        job.current_ref_synth = Some((synth_refs, refr_overlay));
                        return ReferenceLoadProgress::Pending(job);
                    }
                    ActorSynthStep::Next => {
                        synth_idx += 1;
                        continue;
                    }
                }
            }

            let refr_script_instance = refr_script_instance_for_synth_child(
                synth_idx,
                placed_ref.script_instance.as_ref(),
            );
            // #6260 — a pack-in template child that authors its own XMSP /
            // XLMS gets the outer overlay with its swaps layered beneath the
            // outer REFR's; every other child shares `refr_overlay`.
            let child_swaps = &synth_refs[synth_idx].4;
            let child_overlay = if child_swaps.is_empty() {
                None
            } else {
                build_refr_texture_overlay_over(placed_ref, child_swaps, index)
            };
            spawn_synth_child(
                &mut job.accum,
                world,
                ctx,
                &cell,
                mat_provider.as_deref_mut(),
                placed_ref,
                if child_overlay.is_some() {
                    &child_overlay
                } else {
                    &refr_overlay
                },
                child_form_id,
                ref_pos,
                ref_rot,
                ref_scale,
                refr_script_instance,
                synth_idx == 0,
                placement_disabled,
            );
            job.next_synth = synth_idx + 1;
            budget.complete_unit();
            synth_idx += 1;
        }
        job.next_ref += 1;
        job.next_synth = 0;
        job.current_ref_synth = None;
        if synth_count == 0 {
            budget.complete_unit();
        }
    }
    complete_reference_load(job, game, world, ctx, label, load_order)
}

/// What the actor part of a synthetic child asks the reference loop to do next.
enum ActorSynthStep {
    /// The frame budget ran out mid-actor: stash the expansion and yield.
    Yield,
    /// This synthetic child is finished (spawned, skipped or disabled): advance.
    Next,
}

/// Advance one actor (`NPC_` / `CREA`) synthetic child of the reference being
/// loaded: spawn it whole, or step its resumable body / head / armor job, and
/// stamp the canonical identity, corpse state and scripts on its root. Moved
/// verbatim out of [`load_references_budgeted`]'s loop (#6143); the yield and
/// advance exits that used to `return` / `continue` there are the
/// [`ActorSynthStep`] this returns.
#[allow(clippy::too_many_arguments)]
fn advance_actor_synth(
    job: &mut ReferenceLoadJob,
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    mat_provider: &mut Option<&mut MaterialProvider>,
    record_index: &byroredux_plugin::esm::records::EsmIndex,
    races: &HashMap<u32, byroredux_plugin::esm::records::RaceRecord>,
    game: byroredux_plugin::esm::reader::GameKind,
    load_order: &LoadOrder,
    script_killed_corpses: &std::collections::HashSet<u32>,
    budget: &mut FrameTimeBudget,
    placed_ref: &esm::cell::PlacedRef,
    npc: &byroredux_plugin::esm::records::NpcRecord,
    child_form_id: u32,
    // The record whose script the actor runs: itself, or its list's template.
    script_base: u32,
    ref_pos: Vec3,
    ref_rot: Quat,
    ref_scale: f32,
    synth_idx: usize,
    placement_disabled: bool,
) -> ActorSynthStep {
// EXAL sub-REFR continuation: an actor is a bundle of top-level
// NIFs, not one indivisible placement.  Keep its skeleton map and
// placement root alive across frames, advancing one body/head/
// armor part at a time.  Synchronous interiors drive this exact
// job with an unlimited budget through `load_references`.
// #2567 (OBL-D3-01) — `record_index.actor` covers `NPC_` **and**
// `CREA`. This site used to read the `npcs` map alone, so every
// placed creature (a placed `ACRE` — Oblivion/FO3/FNV — or an
// `ACHR`→`CREA`)
// missed the actor pipeline entirely and fell through to the
// static-mesh path below — which rendered the creature's MODL, i.e.
// its bare skeleton, and never animated it.
    if placement_disabled {
        // #4327 — no NPC job (body, armor, skeleton, collision):
        // the canonical identity and scripts only. A scripted `Enable()`
        // builds the actor into this root (#7465, `cell_loader::enabled`).
        if synth_idx == 0 {
            let entity = super::enabled::spawn_withheld_actor(
                world, placed_ref, load_order, ref_pos, ref_rot, ref_scale,
            );
            attach_identity_reference_script(
                world,
                entity,
                script_base,
                record_index,
                refr_script_instance_for_synth_child(
                    synth_idx,
                    placed_ref.script_instance.as_ref(),
                ),
                &mut job.accum,
            );
            job.accum.entity_count += 1;
        }
        job.next_synth = synth_idx + 1;
        budget.complete_unit();
        return ActorSynthStep::Next;
    }
    if job.active_npc.is_none() {
        job.accum.bounds_min = job.accum.bounds_min.min(ref_pos);
        job.accum.bounds_max = job.accum.bounds_max.max(ref_pos);
        // #4092 (D5-01) — resolve `Use Traits` before reading
        // race, the same source `stamp_character_components`'s
        // `Background` already uses. A shell whose own `RNAM`
        // disagrees with its template's was handing
        // `NpcSpawnJob::runtime` the wrong `RaceRecord`, and a
        // race miss returns `Vec::new()` from
        // `resolve_armor_meshes` — the same "invisible or
        // wrong-race body" failure #1ee804c2/#3714 fixed for
        // FormID remapping.
        let traits_terminal = byroredux_plugin::equip::resolve_inherited_traits(
            npc,
            byroredux_plugin::esm::records::effective_actor_level(npc),
            record_index,
        );
        let resolved_race_form_id = traits_terminal.race_form_id;
        if synth_idx == 0 {
            super::enabled::hand_root_to_actor_build(world, placed_ref.form_id);
        }
        job.active_npc = if game.has_runtime_facegen_recipe() {
            Some(NpcSpawnJob::runtime(
                npc,
                races.get(&resolved_race_form_id),
                game,
                ref_pos,
                ref_rot,
                ref_scale,
            ))
        } else if game.uses_prebaked_facegen() {
            // #6113 — the FaceGen files belong to the Use-Traits
            // terminal, so the plugin segment of their path is its
            // owner's, not the placed shell's.
            let plugin =
                load_order::plugin_for_form_id(traits_terminal.form_id, load_order)
                    .unwrap_or("");
            Some(NpcSpawnJob::prebaked(
                npc, game, plugin, ref_pos, ref_rot, ref_scale,
            ))
        } else {
            None
        };
    }

    let Some(active_npc) = job.active_npc.as_mut() else {
        job.next_synth = synth_idx + 1;
        budget.complete_unit();
        return ActorSynthStep::Next;
    };
    match active_npc.advance(
        world,
        ctx,
        tex_provider,
        mat_provider.as_deref_mut(),
        &job.idle_pool,
        record_index,
        budget,
    ) {
        NpcSpawnProgress::Pending => {
            return ActorSynthStep::Yield;
        }
        NpcSpawnProgress::Complete(result) => {
            job.accum.npc_spawn_wall += result.work_wall;
            if let Some(root) = result.root {
                // Actor jobs build their own placement root rather
                // than routing through `spawn_placed_instances`, so
                // stamp the canonical ACHR identity and the three
                // fields Skyrim quest-alias resolution consumes.
                if synth_idx == 0 {
                    stamp_quest_reference(world, root, placed_ref, load_order);
                    // M43 — the Story Manager's `OAAT` (Actor Attach).
                    // #6717 — stays a call into `systems`: it raises a Story Manager event against the
                    // live `SmTree`, runtime behaviour owned by `story_events`, not translation.
                    crate::systems::story_events::raise_actor_attach_story_event(world, root);
                    // #4814 — an authored corpse ("Starts Dead"):
                    // dead from its first frame, through the same
                    // death teardown a parked `dead` row takes in
                    // `reference_state::restore` above, so its
                    // AI never runs and it is a loot source.
                    // #5013 — Oblivion marks the corpse on the
                    // BASE actor (NPC_/CREA header bit 0x80000),
                    // not the placement, so the resolved record
                    // ORs its flag in here.
                    if placed_ref.starts_dead
                        || npc.starts_dead
                        || script_killed_corpses.contains(&placed_ref.form_id)
                    {
                        // #5015 — an authored corpse lies as
                        // posed: park the `XRGD` pose for the
                        // death reconciliation to apply. #6252 —
                        // on FO3/FNV the corpse is the base's; the
                        // rig decides whether it applies (#6490).
                        if crate::ragdoll_pose::parks_authored_pose(
                            placed_ref.starts_dead,
                            npc.starts_dead,
                            &placed_ref.ragdoll_pose,
                        ) {
                            world.insert(
                                root,
                                crate::ragdoll_pose::AuthoredRagdollPose::new(
                                    placed_ref.ragdoll_pose.clone(), placed_ref.rotation,
                                ),
                            );
                        }
                        super::reference_state::apply_starts_dead(world, root, record_index);
                    }
                    // #5017 — FO4+ dormant robots and turrets.
                    if placed_ref.starts_unconscious {
                        super::reference_state::apply_starts_unconscious(world, root);
                    }
                    if let Some(mut identities) =
                        world.query_mut::<byroredux_scripting::SceneAliasCandidate>()
                        && let Some(identity) = identities.get_mut(root) {
                            // A placed ACHR may reference an LVLN. Papyrus
                            // GetActorBase observes the resolved NPC_, which is
                            // the synthesized child selected above.
                            identity.base_form_id = child_form_id;
                        }
                }
                // #2662 — actor jobs bypass `spawn_synth_child`
                // entirely, so without this they never reached
                // `attach_script_for_refr`: the `npcs` arm of
                // `base_record_script_instance` was unreachable
                // from the live attach path and the placed
                // `ACHR`'s own VMAD was never consumed. Use the
                // same per-synth-child gate the static path uses,
                // so the REFR-own VMAD binds to child 0 only and
                // the additive REFR-then-base merge is identical.
                // #3016 — the call itself stays ungated: this
                // already matched the shared policy documented
                // on `attach_quest_reference_script`.
                attach_quest_reference_script(
                    world,
                    root,
                    script_base,
                    record_index,
                    refr_script_instance_for_synth_child(
                        synth_idx,
                        placed_ref.script_instance.as_ref(),
                    ),
                    &mut job.accum,
                );
                job.accum.npc_spawned += 1;
                if job.accum.npc_spawned_sample.len() < 8
                    && !job.accum.npc_spawned_sample.contains(&child_form_id)
                {
                    job.accum.npc_spawned_sample.push(child_form_id);
                }
                job.accum.entity_count += 1;
            }
            job.active_npc = None;
            job.next_synth = synth_idx + 1;
        }
    }
    ActorSynthStep::Next
}

/// Expand the reference being loaded into its synthetic children and the
/// texture overlay they share: reuse the plan a budget yield stashed on the job
/// (#2277), else build the overlay once (#584) and fan the REFR out through
/// PKIN (#589), SCOL (#585) or the single default placement. (#6143, split out
/// of [`load_references_budgeted`].)
#[allow(clippy::too_many_arguments)]
fn expand_reference_children(
    job: &mut ReferenceLoadJob,
    tex_provider: &TextureProvider,
    index: &esm::cell::EsmCellIndex,
    load_order: &LoadOrder,
    placed_ref: &esm::cell::PlacedRef,
    outer_pos: Vec3,
    outer_rot: Quat,
    outer_scale: f32,
) -> SynthChildPlan {
    match job.current_ref_synth.take() {
        Some(cached) => cached,
        None => {
            // Build per-REFR texture overlay once. Shared across every
            // synthetic SCOL child — FO4 REFRs that overlay textures at
            // the SCOL level apply the same swap to every child
            // placement. #584.
            let refr_overlay = build_refr_texture_overlay(placed_ref, index);

            // Compose REFR expansion from composite-record helpers:
            //   1. PKIN (#589) — Pack-In bundle fans out to one synth per
            //      `CNAM` content at the outer transform.
            //   2. SCOL (#585) — Static Collection fans out to one synth
            //      per `ONAM/DATA` placement when no cached `CM*.NIF`.
            //   3. Default — single synth at the outer transform.
            //
            // First expander that fires wins; `expand_scol_placements`
            // already returns the single-entry default when the base
            // form isn't a SCOL, so the chain closes cleanly.
            let synth_refs = expand_pkin_placements(
                placed_ref.base_form_id,
                outer_pos,
                outer_rot,
                outer_scale,
                index,
            )
            .unwrap_or_else(|| {
                // #5523 — a SCOL whose combined mesh is in no archive
                // (neither its authored MODL nor the derived
                // `scol\<owner>\cm<id>.nif`) expands into its parts
                // instead of spawning nothing.
                expand_scol_placements_if(
                    placed_ref.base_form_id,
                    outer_pos,
                    outer_rot,
                    outer_scale,
                    index,
                    &|scol| {
                        scol_cm_path(scol, index, load_order, &|path| {
                            tex_provider.has_mesh(path)
                        })
                        .is_none()
                    },
                )
            });
            (synth_refs, refr_overlay)
        }
    }
}

/// Minimum number of queued DDS textures worth a synchronous submit/fence
/// round trip at a cooperative yield. Phase and cell completion still force a
/// flush regardless of count. FO4 boundary traces showed 145 post-bootstrap
/// flushes for only ~550 new textures (typically 3–17 per batch); accumulating
/// up to this threshold avoids those tiny serial submissions.
///
/// #4197 — a count is not a memory bound: 64 × a 4K BC7 mip chain is ~1.4 GB
/// of queued bytes, 64 × a 512² BC1 is ~11 MB. A yield therefore also flushes
/// once the queue reaches `MAX_UPLOAD_BATCH_BYTES`, and the flush itself splits
/// whatever it drains into sub-batches of that size, so the forced flushes are
/// bounded too.
const YIELDED_TEXTURE_UPLOAD_BATCH_MIN: usize = 64;

fn should_flush_pending_cell_textures(
    pending_uploads: usize,
    pending_bytes: u64,
    force: bool,
) -> bool {
    pending_uploads > 0
        && (force
            || pending_uploads >= YIELDED_TEXTURE_UPLOAD_BATCH_MIN
            || pending_bytes >= byroredux_renderer::texture_registry::MAX_UPLOAD_BATCH_BYTES)
}

/// Flush textures accumulated by a completed reference phase or cell.
pub(super) fn flush_pending_cell_textures(ctx: &mut VulkanContext) {
    flush_pending_cell_textures_inner(ctx, true);
}

/// M39 TXS-TEL-002 — record a finished cell load's floor-ready time (its last
/// texture flush has run; `started` is taken after its record parse) and log
/// it beside the load's other phase timings.
pub(super) fn record_cell_textures_ready(
    ctx: &mut VulkanContext,
    started: std::time::Instant,
    label: &str,
) {
    if let Some(ms) = ctx.texture_registry.record_cell_load_ready(started) {
        use byroredux_core::settings::builtin::TextureStreamingMode as Streaming;
        let mode = match ctx.texture_registry.streaming() {
            Streaming::Off => "full chains",
            Streaming::Auto => "floors for BA2 DX10",
            Streaming::On => "floors",
        };
        log::info!("  Cell '{label}' textures ready ({mode}) in {ms:.2} ms");
    }
}

/// Flush a yielded slice only after enough DDS work has accumulated to
/// amortize one command-buffer submit and fence wait.
pub(super) fn flush_pending_cell_textures_on_yield(ctx: &mut VulkanContext) {
    flush_pending_cell_textures_inner(ctx, false);
}

fn flush_pending_cell_textures_inner(ctx: &mut VulkanContext, force: bool) {
    let pending_uploads = ctx.texture_registry.pending_dds_upload_count();
    let pending_bytes = ctx.texture_registry.pending_dds_upload_bytes();
    if !should_flush_pending_cell_textures(pending_uploads, pending_bytes, force) {
        return;
    }
    crate::asset_provider::flush_queued_texture_uploads(ctx, "Cell");
}

#[cfg(test)]
mod texture_flush_policy_tests {
    use super::{should_flush_pending_cell_textures, YIELDED_TEXTURE_UPLOAD_BATCH_MIN};

    #[test]
    fn yielded_slices_accumulate_until_the_batch_threshold() {
        assert!(!should_flush_pending_cell_textures(0, 0, false));
        assert!(!should_flush_pending_cell_textures(
            YIELDED_TEXTURE_UPLOAD_BATCH_MIN - 1,
            1024,
            false,
        ));
        assert!(should_flush_pending_cell_textures(
            YIELDED_TEXTURE_UPLOAD_BATCH_MIN,
            1024,
            false,
        ));
    }

    #[test]
    fn completion_forces_any_nonempty_texture_batch() {
        assert!(!should_flush_pending_cell_textures(0, 0, true));
        assert!(should_flush_pending_cell_textures(1, 1024, true));
    }

    /// #4197 — the count threshold is a floor, not a memory bound: a few
    /// 4K BC7 textures reach the per-submit staging bound long before 64
    /// textures do, so a yield must flush on bytes as well.
    #[test]
    fn yielded_slices_flush_once_queued_bytes_reach_the_staging_bound() {
        let bound = byroredux_renderer::texture_registry::MAX_UPLOAD_BATCH_BYTES;
        assert!(!should_flush_pending_cell_textures(6, bound - 1, false));
        assert!(should_flush_pending_cell_textures(6, bound, false));
    }
}

/// Mutable accumulators threaded through the per-REFR spawn loop in
/// [`load_references`]. Bundled so the per-record-kind dispatch could be
/// split into [`spawn_synth_child`] without a 20-argument signature
/// (#2058). `door_pos` / `enable_skipped` / `absorbed_skipped` /
/// `npc_pending*` stay as loop-locals — they are set in the outer REFR
/// loop, never inside the per-child dispatch.
struct RefLoadAccum {
    /// Mesh-bearing entities spawned (return value + summary line).
    entity_count: usize,
    /// Running world-space AABB over every placed REFR; seeds the spawn point.
    bounds_min: Vec3,
    bounds_max: Vec3,
    /// REFR base forms missing from `index.statics` (+ bounded FormID sample).
    stat_miss: u32,
    stat_hit: u32,
    /// NIF/SPT files not found in the BSA archives (+ bounded path sample).
    nif_not_found: u32,
    nif_not_found_sample: Vec<String>,
    stat_miss_sample: Vec<u32>,
    /// NPC actors spawned via either FaceGen dispatch path (+ sample + wall time).
    npc_spawned: u32,
    npc_spawned_sample: Vec<u32>,
    npc_spawn_wall: std::time::Duration,
    /// M47.2 script-attach + trigger-volume telemetry.
    scripts_recognized: u32,
    trigger_volumes: u32,
    /// #1359 — CONT REFRs that received an `Inventory` component.
    containers_attached: u32,
    /// FO4+/FO76/Starfield packed-Havok compatibility coverage, counted per
    /// placement and emitted once in the cell summary.
    packed_collision_fallbacks: u32,
    unresolved_packed_collision: u32,
    /// #4198 — static-BLAS meshes submitted / admitted, summed over every
    /// placement's per-REFR batch so the cell summary carries a real
    /// per-cell figure.
    blas_requested: u32,
    blas_built: u32,
    /// #523 per-call NIF-cache hit/miss tallies, merged after the loop.
    this_call_hits: u64,
    this_call_misses: u64,
    /// #523 per-call parse/hit shadows + #544 clip handles, committed after the loop.
    pending_new: HashMap<String, Option<Arc<CachedNifImport>>>,
    /// Cache keys hit during this cell, for the end-of-load LRU touch.
    ///
    /// #3387 — a set, not a `Vec` pushed per placement. A cell with
    /// 2 000 static placements over 150 unique meshes used to hold ~1 850
    /// duplicate `String`s for the whole (resumable, possibly
    /// multi-frame) apply, then make `touch_keys` hash each duplicate
    /// again to rewrite the same ~150 slots — where only the last write
    /// per key survived anyway.
    pending_hits: HashSet<String>,
    pending_clip_handles: HashMap<String, u32>,
}

impl RefLoadAccum {
    fn new() -> Self {
        Self {
            entity_count: 0,
            bounds_min: Vec3::splat(f32::INFINITY),
            bounds_max: Vec3::splat(f32::NEG_INFINITY),
            stat_miss: 0,
            stat_hit: 0,
            nif_not_found: 0,
            nif_not_found_sample: Vec::with_capacity(5),
            stat_miss_sample: Vec::with_capacity(20),
            npc_spawned: 0,
            npc_spawned_sample: Vec::with_capacity(8),
            npc_spawn_wall: std::time::Duration::ZERO,
            scripts_recognized: 0,
            trigger_volumes: 0,
            containers_attached: 0,
            packed_collision_fallbacks: 0,
            unresolved_packed_collision: 0,
            blas_requested: 0,
            blas_built: 0,
            this_call_hits: 0,
            this_call_misses: 0,
            pending_new: HashMap::new(),
            pending_hits: HashSet::new(),
            pending_clip_handles: HashMap::new(),
        }
    }
}

/// Read-only per-cell context shared by every [`spawn_synth_child`] call.
/// Destructured verbatim at the top of the helper so the moved dispatch
/// body reads exactly as it did inline (#2058). All fields are `Copy`.
#[derive(Clone, Copy)]
struct CellLoadCtx<'a> {
    index: &'a esm::cell::EsmCellIndex,
    record_index: &'a byroredux_plugin::esm::records::EsmIndex,
    game: byroredux_plugin::esm::reader::GameKind,
    tex_provider: &'a TextureProvider,
    load_order: &'a LoadOrder,
    interior: bool,
}

/// #2147 / #2392 — drop seat reservations whose furniture or claiming actor
/// is gone, keeping claims only while the actor remains seated on that same
/// furniture.
///
/// Called once per `load_references`, i.e. once per cell. Extracted so the
/// cross-cell survival property is testable without the archive providers and
/// ESM index the full load path needs.
///
/// Snapshot `Furniture` and `Seated` before taking the resource write. This
/// matches `sandbox_seat_system`'s component-before-resource order, so the
/// pairs cannot form an ABBA cycle under the parallel scheduler.
fn prune_seat_reservations(world: &byroredux_core::ecs::World) {
    let live_furniture: std::collections::HashSet<byroredux_core::ecs::storage::EntityId> = world
        .query::<byroredux_core::ecs::components::Furniture>()
        .map(|q| q.iter().map(|(entity, _)| entity).collect())
        .unwrap_or_default();
    let seated_claimants: std::collections::HashMap<
        byroredux_core::ecs::storage::EntityId,
        byroredux_core::ecs::storage::EntityId,
    > = world
        .query::<byroredux_core::ecs::components::Seated>()
        .map(|q| {
            q.iter()
                .map(|(actor, seated)| (actor, seated.furniture))
                .collect()
        })
        .unwrap_or_default();
    if let Some(mut r) = world.try_resource_mut::<crate::components::SeatReservations>() {
        r.0.retain(|(furniture, _), claimant| {
            live_furniture.contains(furniture) && seated_claimants.get(claimant) == Some(furniture)
        });
    }
}

// Completion tail + synthetic-child spawn path (#2409 / TD1-006).
mod complete;
mod synth_child;
mod tree_geometry;
pub(crate) use tree_geometry::{
    grow_cell_variants, import_loose_spt, preview_snapshot, GrowingTrees, GrownTreeVariants,
    StagedVariant, TreePreview,
};
use complete::complete_reference_load;
use synth_child::{
    attach_identity_reference_script, attach_quest_reference_script,
    refr_script_instance_for_synth_child, spawn_synth_child, stamp_quest_reference,
};
// #2664 — the exterior persistent-cell loader spawns the same logical
// identity entity for a 3D-less persistent ACHR, so the one spawner is
// shared rather than copied.
pub(crate) use synth_child::{
    spawn_logical_quest_reference, spawn_logical_quest_reference_with_scripts,
};

// Tests live in sibling files by topic (#2409 / TD1-006).
#[cfg(test)]
mod attach_tests;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod seat_reservation_tests;
#[cfg(test)]
mod source_pin_tests;
#[cfg(test)]
mod synth_child_tests;
#[cfg(test)]
mod trigger_volume_tests;
