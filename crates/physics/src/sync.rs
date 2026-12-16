//! `physics_sync_system` — per-tick bridge between ECS and Rapier.
//!
//! Runs after `transform_propagation_system` so that `GlobalTransform`
//! is fresh for Phase 1 spawning and Phase 2 kinematic pushes. Walks
//! four phases plus a 2.5 buoyancy hook:
//!
//! 1. **Register** new entities: `(CollisionShape, RigidBodyData,
//!    GlobalTransform)` without `RapierHandles` → build & insert
//!    Rapier body + collider, attach `RapierHandles`.
//! 2. **Push kinematic** transforms: keyframed bodies track the ECS
//!    `GlobalTransform` via `set_next_kinematic_position`. A body the
//!    `PrePhysics` blocking pass ([`pose_blocking_colliders`], #8044) moved to
//!    its layer-2 pose for the sweeps is put back first, so the step derives
//!    its velocity from the pose it had last tick.
//!
//! 2.5. **Buoyancy** (`crate::water::apply_buoyancy`, WATAL Phase 2):
//!    Archimedes lift + submerged damping on dynamic bodies inside a
//!    `WaterVolume`. **Its position is the correctness property** — forces
//!    have to be applied before the step that integrates them, so moving it
//!    after phase 3 makes lift lag a frame and reads as a water bug, not an
//!    ordering bug. Numbered 2.5 rather than renumbering 3/4 because it is a
//!    hook into an existing sequence, and it carries its own labelled
//!    `BYRO_PROFILE` bracket (`buoyancy=`).
//! 3. **Step**: drain the fixed-timestep accumulator.
//! 4. **Pull dynamic** transforms back into ECS `Transform` (dynamic
//!    bodies only — static/keyframed are driven the other way).
//!
//! The system early-returns when no `PhysicsWorld` resource is present. That
//! covers test fixtures and embedders that omit it — **not** a loose-NIF
//! viewer opt-out: the shipping binary inserts `PhysicsWorld`
//! unconditionally (`byroredux/src/boot/world.rs`; `boot/schedule/` only
//! registers this system), so every path including `cargo run -- mesh.nif`
//! runs the full tick (#2880).

use byroredux_core::ecs::components::collision::{CollisionShape, MotionType, RigidBodyData};
use byroredux_core::ecs::components::{
    FormIdComponent, GlobalTransform, Parent, PhysicsSourceForm, RenderLayer, Transform,
};
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::world::World;
use byroredux_core::form_id::{FormId, FormIdPool};
use rapier3d::prelude::{ColliderBuilder, Pose, RigidBodyBuilder, RigidBodyHandle, RigidBodyType};
use rayon::iter::{IntoParallelIterator, ParallelIterator};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use crate::components::{ActorBoneCollider, RapierHandles};
use crate::config::ContactConfig;
use crate::convert::{collision_shape_geometry, pose_from_trs, ShapeGeometry};
use crate::world::{PhysicsWorld, ShapeKey};

/// Helper for systems that don't depend on rapier3d: set the linear
/// velocity of an ECS-tracked body by `EntityId`. Returns `false` if the
/// entity has no physics handle yet.
pub fn set_linear_velocity(world: &World, entity: EntityId, velocity: glam::Vec3) -> bool {
    let handles = match world
        .query::<RapierHandles>()
        .and_then(|q| q.get(entity).copied())
    {
        Some(h) => h,
        None => return false,
    };
    // Wake discipline and the newcomer spawn-sleep handoff live on the
    // method, beside the other motion starters (#6324).
    world
        .resource_mut::<PhysicsWorld>()
        .set_linear_velocity(handles.body, velocity)
}

/// M28.5 — queue the next kinematic translation on a body by ECS
/// `EntityId`. Used by `byroredux::systems::character_controller_system`
/// to push the post-KCC-corrected position into Rapier so other
/// bodies' queries see the player at the right spot.
///
/// Mirrors [`set_linear_velocity`]'s shape — opaque to callers that
/// don't depend on rapier3d directly. Returns `false` if the entity
/// has no physics handle yet.
pub fn set_kinematic_translation(world: &World, entity: EntityId, translation: glam::Vec3) -> bool {
    let handles = match world
        .query::<RapierHandles>()
        .and_then(|q| q.get(entity).copied())
    {
        Some(h) => h,
        None => return false,
    };
    let mut pw = world.resource_mut::<PhysicsWorld>();
    let Some(body) = pw.bodies.get_mut(handles.body) else {
        return false;
    };
    let target = translation;
    // Only wake on actual movement. The character controller pushes the
    // player capsule every frame to track the camera — even in fly mode and
    // even when standing still — so an unconditional wake here pins the
    // simulation awake forever (the static-scene fast path never engages).
    // A no-op re-target leaves the body's kinematic velocity at zero anyway.
    let moved = (target - body.translation()).length_squared() > 1e-4;
    body.set_next_kinematic_translation(target);
    if moved {
        pw.wake();
    }
    true
}

/// Scheduler-compatible physics tick. Place after transform propagation.
pub fn physics_sync_system(world: &World, dt: f32) {
    if world.try_resource::<PhysicsWorld>().is_none() {
        return;
    }

    // `BYRO_PROFILE=1` logs a per-phase breakdown so the dominant phase
    // can be localized without guessing (Phase 1 collect/register, 2
    // push-kinematic, 2.5 buoyancy, 3 Rapier step, 4 pull-dynamic). Silent
    // otherwise.
    let profile = PROFILE_PHASES.get();
    let t = |on: bool| on.then(std::time::Instant::now);
    let ms = |s: Option<std::time::Instant>| s.map(|i| i.elapsed().as_secs_f32() * 1000.0);

    // Build list of newcomers while holding only read locks on the
    // relevant storages. We collect to a Vec so Phase 1 can release the
    // read locks before acquiring write locks on PhysicsWorld + RapierHandles.
    let s1 = t(profile);
    let newcomers = collect_newcomers(world);
    let n_new = newcomers.len();
    if !newcomers.is_empty() {
        register_newcomers(world, newcomers);
    }
    let ms1 = ms(s1);

    // Phase 2: push kinematic poses.
    let s2 = t(profile);
    push_kinematic(world);
    let ms2 = ms(s2);

    // Phase 2.5: water buoyancy (WATAL Phase 2). Applies Archimedes lift +
    // submerged damping to dynamic bodies inside a `WaterVolume`, BEFORE the
    // step integrates them. Wake-disciplined (see `crate::water`) so it
    // never pins the static-scene fast path. No-op when no `WaterPlane`
    // entities exist (the loose-NIF demo / interior-without-water path).
    let s25 = t(profile);
    // The newcomer latch lets the buoyancy phase still float a body that
    // streamed in already submerged (spawned asleep) on its very first frame —
    // the one case its quiesced-scene fast path must not skip. It is set by
    // every registration, this tick's and the exclusive helper's (#7278).
    let had_newcomers = world.resource_mut::<PhysicsWorld>().take_newcomers_since_buoyancy();
    crate::water::apply_buoyancy(world, had_newcomers);
    let ms25 = ms(s25);

    // Phase 3: step.
    let s3 = t(profile);
    let steps = {
        let mut pw = world.resource_mut::<PhysicsWorld>();
        pw.step(dt)
    };
    if steps > 1 {
        log::trace!("physics: {steps} substeps consumed");
    }
    let ms3 = ms(s3);

    // Phase 4: pull dynamic transforms back into ECS.
    let s4 = t(profile);
    pull_dynamic(world);
    let ms4 = ms(s4);

    if profile {
        // #3975 / #5563 — `kin` here is the ACTIVE kinematic count, not the
        // live total: rapier 0.36 sleeps idle kinematics (exactly-zero
        // velocities for ~0.5 s), so it reads 0 in a settled cell.
        let (awake_dyn, kin) = world.resource::<PhysicsWorld>().active_island_counts();
        log::info!(
            "physics_sync phases: collect/register={:.2}ms (new={}) push_kin={:.2}ms buoyancy={:.2}ms step={:.2}ms({} substeps) pull_dyn={:.2}ms | awake dyn={} active kinematic={}",
            ms1.unwrap_or(0.0),
            n_new,
            ms2.unwrap_or(0.0),
            ms25.unwrap_or(0.0),
            ms3.unwrap_or(0.0),
            steps,
            ms4.unwrap_or(0.0),
            awake_dyn,
            kin,
        );
    }

    // #1698 — opt-in awake-faller diagnostic (separate from BYRO_PROFILE so a
    // root-cause run can name the clutter behind a cell-entry settle storm
    // without the per-phase spam).
    if PROFILE_FALLERS.get() {
        dump_awake_fallers(world);
    }
}

/// Register pending ECS collision rows in Rapier and refresh its query BVH.
///
/// This is the narrow pre-query bootstrap for cold-start spawn probing,
/// cell-transition arrival grounding, and the exclusive `combat.approach`
/// debug command. It deliberately does **not** push kinematics, apply
/// buoyancy, step simulation, or pull dynamic transforms; callers that only
/// need newly loaded colliders must not invoke a zero-dt full physics tick.
///
/// # Exclusivity
///
/// Although [`World`] uses interior mutability, this function writes
/// `RapierHandles` and `PhysicsWorld`. Call it only while the scheduler is not
/// running or from an exclusive system/command. Scheduled per-frame work must
/// use [`physics_sync_system`] with its declared access set (#3267).
///
/// # Freshness
///
/// Phase 1 reads `GlobalTransform` as world truth — it is where the body's
/// spawn isometry and the collider's baked scale both come from — and
/// registration is one-shot, so a stale read is *permanent* for that entity.
/// [`physics_sync_system`] gets freshness for free from stage order
/// (`PostUpdate` precedes `Physics`); this entry point runs outside the
/// scheduler and had no such guarantee. Callers were spawning
/// collision-carrying NIF nodes and registering them in the same breath, with
/// every `GlobalTransform` still at the producer's `IDENTITY` seed — colliders
/// stranded at the world origin at scale 1.0 (#3960).
///
/// So it propagates itself rather than asking callers to remember: the same
/// exclusive access that makes the Rapier writes legal makes this legal too.
/// Propagation is a pure function of `Transform` + `Parent`, so running it here
/// is idempotent with the scheduled pass.
pub fn register_newcomers_and_refresh_queries(world: &World) -> usize {
    if world.try_resource::<PhysicsWorld>().is_none() {
        return 0;
    }

    // Propagation runs first inside `register_pending_newcomers`, before any
    // query handle is taken: it acquires Transform / GlobalTransform / Parent /
    // Children itself, and nesting that inside `collect_newcomers`'
    // acquisitions would present the lock-order detector with a fresh edge
    // (#313).
    let registered = register_pending_newcomers(world);
    world.resource_mut::<PhysicsWorld>().update_query_pipeline();
    registered
}

/// [`register_newcomers_and_refresh_queries`] without the whole-set query
/// refresh: the same propagation and registration, so every collision entity
/// has its `RapierHandles`, but the new colliders' leaves are only queued
/// ([`PhysicsWorld::queue_query_refresh`]) for the next step, as in per-frame
/// registration (#2864).
///
/// For a caller that needs the handles and no scene query before the next
/// step: `unload_cells` (#6632) registers so that the victims' bodies can be
/// released, then removes them. The refresh re-leafs every enabled collider,
/// about 1 ms at 16 000 bodies, which that caller does not use (#7962).
pub fn register_pending_newcomers(world: &World) -> usize {
    if world.try_resource::<PhysicsWorld>().is_none() {
        return 0;
    }
    byroredux_core::ecs::systems::make_transform_propagation_system()(world, 0.0);

    let newcomers = collect_newcomers(world);
    let registered = newcomers.len();
    if !newcomers.is_empty() {
        register_newcomers(world, newcomers);
    }
    registered
}

/// `BYRO_PROFILE` — per-phase timing breakdown.
///
/// #2881 — read once per process, not once per frame. The previous
/// `std::env::var_os(...)` call sites carried the comment "zero cost when the
/// flag is unset", which describes the *branch*, not the lookup: `var_os`
/// takes the process-wide environ lock on every call and allocates an
/// `OsString` on a hit, regardless of the value. Both flags are read on the
/// per-tick path, so that ran twice a frame forever.
///
/// Caching also makes the flags honest: a diagnostic that could flip
/// mid-session would produce a log with an unannounced gap in it.
static PROFILE_PHASES: EnvFlag = EnvFlag::new("BYRO_PROFILE");

/// `BYRO_PROFILE_FALLERS` — one-shot awake-faller dump. See
/// [`PROFILE_PHASES`] for why this is cached (#2881).
static PROFILE_FALLERS: EnvFlag = EnvFlag::new("BYRO_PROFILE_FALLERS");

/// An environment flag looked up the first time it is asked and never again.
/// The variable name and its cache are one value, so a flag cannot read
/// another flag's variable or share its cache (#7014); the cache is this
/// type's property, tested on its own (#6689).
struct EnvFlag {
    name: &'static str,
    cell: OnceLock<bool>,
}

impl EnvFlag {
    const fn new(name: &'static str) -> Self {
        Self { name, cell: OnceLock::new() }
    }

    /// Whether the variable is set, as it was at the first call.
    fn get(&self) -> bool {
        self.get_with(|name| std::env::var_os(name).is_some())
    }

    /// [`get`](Self::get) with the lookup supplied, so the once-only cache can be tested
    /// without editing the process environment (which is `unsafe` since edition 2024).
    fn get_with(&self, is_set: impl FnOnce(&str) -> bool) -> bool {
        *self.cell.get_or_init(|| is_set(self.name))
    }
}

// ── #1698 awake-faller diagnostic ───────────────────────────────────────

/// Only fire the dump once at least this many dynamic bodies are awake, so
/// it captures a genuine cell-entry settle storm rather than incidental
/// startup motion. Diagnostic trigger only — never affects simulation.
const AWAKE_FALLER_DUMP_FLOOR: usize = 16;

/// Process one-shot: the diagnostic dumps a single time so the 28 s storm
/// doesn't flood the log every frame.
static AWAKE_FALLERS_DUMPED: AtomicBool = AtomicBool::new(false);

/// One awake dynamic body, resolved to its identifying ECS data.
#[derive(Clone)]
struct FallerEntry {
    entity: String,
    y: f32,
    vy: f32,
    /// Stable local form id (xEdit-resolvable), when the entity carries a
    /// resolvable `FormIdComponent`.
    form: Option<u32>,
    /// `RenderLayer` label (`Clutter` / `Arch` / …), when present.
    layer: Option<&'static str>,
}

/// Sort by most-negative vertical velocity (worst free-fallers first) and
/// take the first `n`. A large negative `vy` ⇒ free-falling with no collider
/// beneath it (the #1698 coverage gap); `vy ≈ 0` ⇒ jittering in a
/// spawn-interpenetration pile. Pure, so it's unit-testable.
fn worst_fallers(mut entries: Vec<FallerEntry>, n: usize) -> Vec<FallerEntry> {
    entries.sort_by(|a, b| a.vy.partial_cmp(&b.vy).unwrap_or(std::cmp::Ordering::Equal));
    entries.truncate(n);
    entries
}

/// #1698 — pick the `FormId` to resolve for one awake body: prefer a
/// `FormIdComponent` the entity happens to carry directly (e.g. a future
/// physics-on-render-entity path) over the diagnostic-only
/// `PhysicsSourceForm` backlink that today's bhk-collision spawn path
/// attaches instead. Each lookup returns an owned value before taking
/// another storage lock (#7474).
fn diagnostic_source_form(world: &World, entity: EntityId) -> Option<FormId> {
    let direct = world.get::<FormIdComponent>(entity).map(|form| form.0);
    direct.or_else(|| world.get::<PhysicsSourceForm>(entity).map(|form| form.0))
}

fn render_layer_label(l: RenderLayer) -> &'static str {
    match l {
        RenderLayer::Architecture => "Arch",
        RenderLayer::Clutter => "Clutter",
        RenderLayer::Actor => "Actor",
        RenderLayer::Decal => "Decal",
    }
}

/// #1698 — name the awake dynamic bodies behind a Dragonsreach-style
/// settle storm. Implements the curated ISSUE.md's "log entity→base-form
/// for awake fallers" next step: the form ids let a runtime session resolve
/// the specific STAT/FURN/clutter whose bhk or synth-trimesh collision isn't
/// materializing (the root-cause coverage gap the anti-spiral substep budget
/// only mitigates). Gated by `BYRO_PROFILE_FALLERS`, one-shot, pure logging.
fn dump_awake_fallers(world: &World) {
    use rapier3d::prelude::RigidBodyHandle;

    // Snapshot everything `PhysicsWorld` alone can answer (awake handles +
    // their y/vy), then drop the guard before opening any ECS storage.
    // Gather owned form IDs a storage at a time, then acquire FormIdPool
    // for resolution (#3266, #7474).
    // every other site in this crate (`push_kinematic`, `pull_dynamic`,
    // `apply_buoyancy`) acquires `RapierHandles` before `PhysicsWorld`;
    // holding `PhysicsWorld` underneath `RapierHandles` here was the
    // opposite order (#2136).
    let body_snapshots: Vec<(RigidBodyHandle, f32, f32)> = {
        let pw = world.resource::<PhysicsWorld>();
        let awake: Vec<RigidBodyHandle> = pw
            .islands
            .active_bodies()
            .filter(|h| pw.bodies.get(*h).is_some_and(|b| b.is_dynamic()))
            .collect();
        if awake.len() < AWAKE_FALLER_DUMP_FLOOR {
            return; // not a storm yet — don't consume the one-shot
        }
        if AWAKE_FALLERS_DUMPED.swap(true, Ordering::Relaxed) {
            return; // already dumped once this process
        }
        awake
            .iter()
            .filter_map(|h| {
                pw.bodies
                    .get(*h)
                    .map(|body| (*h, body.translation().y, body.linvel().y))
            })
            .collect()
    };

    // Invert RapierHandles (entity → body) into body → entity for lookup.
    let mut body_to_entity: HashMap<RigidBodyHandle, EntityId> = HashMap::new();
    if let Some(hq) = world.query::<RapierHandles>() {
        for (entity, h) in hq.iter() {
            body_to_entity.insert(h.body, entity);
        }
    }
    let mut unresolved_entries: Vec<(FallerEntry, Option<FormId>)> =
        Vec::with_capacity(body_snapshots.len());
    let (mut vy_min, mut vy_max) = (f32::INFINITY, f32::NEG_INFINITY);
    for (h, y, vy) in &body_snapshots {
        let vy = *vy;
        vy_min = vy_min.min(vy);
        vy_max = vy_max.max(vy);
        let entity = body_to_entity.get(h).copied();
        let layer = entity
            .and_then(|e| world.get::<RenderLayer>(e).map(|layer| render_layer_label(*layer)));
        let source_form = entity.and_then(|e| diagnostic_source_form(world, e));
        unresolved_entries.push((
            FallerEntry {
                entity: entity.map(|e| e.to_string()).unwrap_or_else(|| "?".into()),
                y: *y,
                vy,
                form: None,
                layer,
            },
            source_form,
        ));
    }
    let pool = world.try_resource::<FormIdPool>();
    let entries: Vec<FallerEntry> = unresolved_entries
        .into_iter()
        .map(|(mut entry, source_form)| {
            entry.form =
                source_form.and_then(|fid| pool.as_ref()?.local_of(fid));
            entry
        })
        .collect();

    let total = entries.len();
    let worst = worst_fallers(entries, 24);
    log::warn!(
        "#1698 awake-faller dump: {total} awake dynamic bodies, vy range [{vy_min:.0}, {vy_max:.0}] \
         BU/s. Worst {} by downward velocity (large -vy = free-falling with no collider beneath; \
         vy≈0 = spawn-interpenetration jitter pile). Resolve the form ids in xEdit to find the \
         STAT/FURN/clutter whose collision isn't materializing:",
        worst.len(),
    );
    for f in &worst {
        log::warn!(
            "  entity {} layer={} form={} y={:.0} vy={:.0}",
            f.entity,
            f.layer.unwrap_or("?"),
            f.form
                .map(|id| format!("{id:#08X}"))
                .unwrap_or_else(|| "?".into()),
            f.y,
            f.vy,
        );
    }
}

/// Number of nearby colliders named individually by
/// [`dump_spawn_collider_census`]. A vestibule is a handful of architecture
/// pieces; anything past this is a wall of log that hides the answer.
///
/// Safe to truncate at because the entries are ordered by distance from the
/// probe height (#2875) — the cut falls on the far end of the column, not on
/// the floor. Before that fix the ordering was absolute-Y descending, so in
/// any two-storey interior these 24 slots went to roof beams and the upper
/// landing while the spawn-height geometry landed in the "omitted" tail.
const SPAWN_CENSUS_DETAIL_CAP: usize = 24;

/// Collision-authoring totals, forwarded into the census so a `0 total`
/// column can name its cause (#2874).
///
/// Summed by the caller over a scope it chooses. Today's live callers feed
/// the PROCESS-LIFETIME import registry (every cached NIF this session, up
/// to the LRU cap — `collision_authoring_totals_registry_wide`), NOT the
/// probed column: #4684. The census wording reflects that scope and no
/// longer claims a column-level drop from it. A column-scoped sum — over
/// placement roots whose bounds intersect the probe, joined to their cache
/// keys — is what would license the strong verdict again. Without them the census's `0 total` bucket conflates
/// "nothing was authored" with "N classic shapes were authored and every one
/// was dropped in translation", which is exactly the distinction that summary
/// was built to remove (`docs/engine/physics.md`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpawnCensusAuthoring {
    /// `BhkCollisionObject` chains — decodable classic Havok.
    pub classic: u32,
    /// `BhkNPCollisionObject` — FO4+ packed Havok, payload still opaque.
    pub new_physics: u32,
    /// `BhkPCollisionObject` — Skyrim+ phantom / trigger volumes.
    pub phantom: u32,
    /// `bhkPlaneShape` blocks — parsed, deliberately dropped with no
    /// collider (#1334 / #4407: the one vanilla SSE instance's
    /// alpha-tested render mesh is rejected by the trimesh fallback, so
    /// nothing covers the placement). Folded into these totals so the
    /// census can name that cause instead of the drop being invisible.
    pub plane_shapes: u32,
}

/// Everything [`dump_spawn_collider_census`] needs about the spawn probe that
/// failed, so the diagnostic can reproduce the sweep instead of guessing at
/// its geometry.
#[derive(Debug, Clone, Copy)]
pub struct SpawnCensusProbe {
    /// Probe XZ — the column to census.
    pub x: f32,
    /// Probe height. Both the census sort key and the origin of the
    /// unfiltered re-sweep.
    pub y: f32,
    pub z: f32,
    /// Column half-width, BU.
    pub radius: f32,
    /// Capsule the failing rungs swept, so the re-sweep matches them.
    pub capsule_half_height: f32,
    pub capsule_radius: f32,
    pub max_distance: f32,
    /// Walkability threshold the rungs applied to `normal1.y`.
    pub min_walkable_normal_y: f32,
    /// Cell-wide authoring totals; `None` when the caller has no NIF cache to
    /// sum (a synthetic World, or the loose-NIF path).
    pub authoring: Option<SpawnCensusAuthoring>,
    /// #3965 (PHYS-D7-2026-09-06-01) — the body the re-sweep must exclude,
    /// exactly as [`crate::world::PhysicsWorld::cast_ray_down`]'s doc
    /// requires: mandatory whenever the origin can lie inside a body, e.g.
    /// the player's own kinematic capsule. The boot-time caller
    /// (`dump_spawn_collider_census`, before any capsule is spawned) passes
    /// `None`; a live caller whose origin is the player's own position (the
    /// `phys.census` console command) MUST resolve and pass
    /// `Some(player_body)`, or the re-sweep can self-hit and report a
    /// phantom `time_of_impact = 0` surface at the player's own capsule.
    pub excluded_body: Option<rapier3d::prelude::RigidBodyHandle>,
}

/// Verdict of the unfiltered re-sweep run on the census path (#2874).
///
/// `cast_capsule_down_onto_walkable_surface` returns `None` for both "hit
/// nothing" and "hit something too steep to stand on", so the three-rung
/// ladder cannot report which happened. Re-running through
/// `cast_capsule_down_surface_and_normal` recovers the normal it discarded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpawnProbeVerdict {
    /// The swept capsule met nothing at all within `max_distance`.
    NoHit,
    /// It met a surface whose slope failed the walkable test — the spawn was
    /// blocked by a ramp/wall, NOT by a missing or mis-transformed collider.
    RejectedNonWalkable { surface_y: f32, normal_y: f32 },
    /// It met a walkable surface. Reaching this from the all-rungs-missed
    /// path means the census probe and the spawn rungs disagree (different
    /// origin, capsule, or a query pipeline refreshed in between).
    Walkable { surface_y: f32, normal_y: f32 },
}

impl SpawnProbeVerdict {
    fn classify(hit: Option<(f32, f32)>, min_walkable_normal_y: f32) -> Self {
        match hit {
            None => Self::NoHit,
            Some((surface_y, normal_y)) => {
                if normal_y.abs() >= min_walkable_normal_y.clamp(0.0, 1.0) {
                    Self::Walkable {
                        surface_y,
                        normal_y,
                    }
                } else {
                    Self::RejectedNonWalkable {
                        surface_y,
                        normal_y,
                    }
                }
            }
        }
    }
}

/// One line of a spawn-column census (#2202). Pure data so the grouping is
/// unit-testable without a live `World`.
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnCensusEntry {
    pub body_type: &'static str,
    pub is_sensor: bool,
    /// The collider's shape kind (`TriMesh`, `Cuboid`, ...).
    pub shape: &'static str,
    /// #3967 (PHYS-D7-2026-09-06-03) — the FULL 3-D AABB, not just its Y
    /// range. The pre-fix `center_y`/`min_y`/`max_y` triple discarded the X
    /// and Z extents `colliders_near_xz` already computes, so a collider
    /// four times too wide in X/Z and correct in Y (the confirmed XSCL²
    /// scale-drift class, PHYS-D1-2026-09-06-01) was byte-identical in this
    /// entry to a correctly-scaled one.
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
    pub entity: Option<String>,
    pub form: Option<u32>,
    pub layer: Option<&'static str>,
    /// #3967 — the owning placement's `GlobalTransform::scale`, so an
    /// oversized/undersized collider has an expected-value reference to
    /// compare against. `None` when the collider has no resolved owning
    /// entity (an orphan, or the body-to-entity lookup missed).
    pub scale: Option<f32>,
}

impl SpawnCensusEntry {
    /// AABB centre Y — the "is there anything at floor height here?" number.
    /// Kept as a method (not a stored field) now that the full AABB is
    /// carried, so there's one source of truth instead of two numbers that
    /// could disagree.
    pub fn center_y(&self) -> f32 {
        0.5 * (self.aabb_min[1] + self.aabb_max[1])
    }
}

/// Tally of a census by parent body type, in the order the #2202
/// candidate table reads. Pure, so it's unit-testable.
///
/// Returns `(fixed, dynamic, kinematic, sensors, orphan)`.
fn census_tally(entries: &[SpawnCensusEntry]) -> (usize, usize, usize, usize, usize) {
    let mut t = (0usize, 0usize, 0usize, 0usize, 0usize);
    for e in entries {
        if e.is_sensor {
            t.3 += 1;
        }
        match e.body_type {
            "Fixed" => t.0 += 1,
            "Dynamic" => t.1 += 1,
            "KinematicPos" | "KinematicVel" => t.2 += 1,
            _ => t.4 += 1,
        }
    }
    t
}

/// Boot-time sink for [`spawn_collider_census_report`] — emits the same
/// report through `log::warn!`.
///
/// #2876 — the report body moved into `spawn_collider_census_report` so the
/// `phys.census` console command can render the identical text. This
/// diagnostic used to be reachable only from `setup_scene`'s frame-0
/// door-teleport branch, which is never the situation an operator is in: a
/// missing floor is noticed by falling through it, not by reading boot logs.
pub fn dump_spawn_collider_census(world: &World, probe: SpawnCensusProbe) {
    for line in spawn_collider_census_report(world, probe) {
        log::warn!("{line}");
    }
}

/// #2202 — census every collider in the vertical column around a spawn XZ,
/// grouped by parent body type and resolved back to the placement form that
/// produced it.
///
/// The discriminating diagnostic the issue asks for as its first step. When
/// the door-spawn floor probe misses on all three rungs, the existing logs
/// cannot tell these apart:
///
/// - colliders present, all Dynamic → the floor is authored non-Fixed, so
///   `QueryFilter::exclude_dynamic` hid it from the probe and
///   `static_colliders_aabb`'s Fixed-only count hid it from the sanity log;
/// - colliders present, Fixed, wrong Y → a transform/scale composition bug,
///   not a missing collider;
/// - no colliders in the column but the owning REFR resolves → the shape
///   dropped during import while a sibling shape in the same NIF kept
///   `cached.collisions` non-empty, which suppresses the synthesized-trimesh
///   fallback (that gate is per-NIF, `spawn.rs`, while the fallback itself is
///   per-sub-mesh);
/// - nothing at all → a REFR-level gap, upstream of collision entirely.
///
/// Pure reads, no state change — `PhysicsWorld`'s query surface plus the ECS
/// rows that name the colliders it finds. Same lock-order discipline as
/// `dump_awake_fallers` (#2136): snapshot everything `PhysicsWorld` can
/// answer, drop the guard, then open ECS storages.
///
/// Returned as lines rather than logged so both sinks render identical
/// text: [`dump_spawn_collider_census`] on the boot-time all-rungs-missed
/// path, and the `phys.census` console command on demand (#2876).
///
/// `probe` is the failed spawn probe itself: the XZ column to census, the Y
/// the floor was expected near, and the capsule the three rungs swept. It
/// drives three things the pre-fix census could not do (#2874 / #2875) —
/// ordering the column by distance from the probe rather than by absolute
/// world Y, re-running the sweep *unfiltered* so a walkability rejection is
/// distinguishable from a genuine miss, and (via `authoring`) splitting
/// "no collider authored" from "authored but dropped in translation".
pub fn spawn_collider_census_report(world: &World, probe: SpawnCensusProbe) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let SpawnCensusProbe {
        x,
        y: probe_y,
        z,
        radius,
        capsule_half_height,
        capsule_radius,
        max_distance,
        min_walkable_normal_y,
        authoring,
        excluded_body,
    } = probe;
    // Same lock-order discipline as `dump_awake_fallers` (#2136 / #3266):
    // snapshot each resource, drop its guard, then open ECS storages. No
    // resource acquisition is allowed while those storage guards are live.
    let (nearby, verdict) = {
        let pw = world.resource::<PhysicsWorld>();
        let nearby = pw.colliders_near_xz(x, probe_y, z, radius);
        // Re-run the rungs' own sweep WITHOUT the walkability filter, so the
        // normal `cast_capsule_down_onto_walkable_surface` discards is
        // available to the log (#2874).
        let hit = pw.cast_capsule_down_surface_and_normal(
            byroredux_core::math::Vec3::new(x, probe_y, z),
            capsule_half_height,
            capsule_radius,
            max_distance,
            excluded_body,
        );
        (
            nearby,
            SpawnProbeVerdict::classify(hit, min_walkable_normal_y),
        )
    };

    let mut body_to_entity: HashMap<rapier3d::prelude::RigidBodyHandle, EntityId> = HashMap::new();
    if let Some(hq) = world.query::<RapierHandles>() {
        for (entity, h) in hq.iter() {
            body_to_entity.insert(h.body, entity);
        }
    }
    // Copy each row without overlapping storage guards. The per-frame
    // collector already takes GlobalTransform before RenderLayer (#7474).
    let unresolved_entries = nearby
        .iter()
        .map(|n| {
            let entity = n.body.and_then(|h| body_to_entity.get(&h).copied());
            let source_form = entity.and_then(|e| diagnostic_source_form(world, e));
            let layer = entity.and_then(|e| {
                world.get::<RenderLayer>(e).map(|layer| render_layer_label(*layer))
            });
            // #3967 — the entity's placement scale gives the expected
            // reference when the collider's measured extents are wrong.
            let scale = entity.and_then(|e| world.get::<GlobalTransform>(e).map(|t| t.scale));
            (
                SpawnCensusEntry {
                    body_type: n.body_type,
                    is_sensor: n.is_sensor,
                    shape: n.shape,
                    aabb_min: n.aabb_min,
                    aabb_max: n.aabb_max,
                    entity: entity.map(|e| e.to_string()),
                    form: None,
                    layer,
                    scale,
                },
                source_form,
            )
        })
        .collect::<Vec<_>>();
    let pool = world.try_resource::<FormIdPool>();
    let entries = unresolved_entries
        .into_iter()
        .map(|(mut entry, source_form)| {
            entry.form =
                source_form.and_then(|fid| pool.as_ref()?.local_of(fid));
            entry
        })
        .collect::<Vec<_>>();

    let (fixed, dynamic, kinematic, sensors, orphan) = census_tally(&entries);
    // #2874 — the walkability arm the pre-fix summary was missing entirely.
    // It comes FIRST because when it fires, the column tallies below are a
    // red herring: there is a surface here, it is simply too steep to stand
    // on, and the old text would have steered the reader at "Fixed>0 at a
    // wrong Y ⇒ transform composition".
    match verdict {
        SpawnProbeVerdict::RejectedNonWalkable {
            surface_y,
            normal_y,
        } => out.push(format!(
            "#2874 unfiltered sweep from y={probe_y:.0} HIT y={surface_y:.1} with \
             normal_y={normal_y:.3} ⇒ REJECTED as non-walkable (min={min_walkable_normal_y:.3}). \
             The spawn is blocked by a slope, not by a missing or mis-transformed collider — \
             the collider census below is NOT the cause.",
        )),
        SpawnProbeVerdict::NoHit => out.push(format!(
            "#2874 unfiltered sweep from y={probe_y:.0} over {max_distance:.0} BU hit NOTHING \
             (walkability is not the cause; the column census below is).",
        )),
        SpawnProbeVerdict::Walkable {
            surface_y,
            normal_y,
        } => out.push(format!(
            "#2874 unfiltered sweep from y={probe_y:.0} hit a WALKABLE surface y={surface_y:.1} \
             normal_y={normal_y:.3} — the census probe and the spawn rungs disagree (different \
             origin/capsule, or the query pipeline was refreshed between them).",
        )),
    }
    // #2874 — split `0 total` into "nothing authored" vs "authored, dropped
    // in translation". #4684 (PHYS-D6-2026-09-21-01): the totals the live
    // callers feed are REGISTRY-WIDE (every cached NIF this session, up to
    // the LRU cap), not scoped to the probed column — so a nonzero total
    // next to an empty column used to be reported as an asserted
    // translation drop when it is equally an unstreamed cell, a terrain
    // gap, or the void outside an interior shell. The verdict now states
    // both numbers and their scope and refuses the drop claim; a
    // column-scoped sum (placement roots intersecting the column joined to
    // their cache keys) is what would earn it back.
    match authoring {
        Some(a) if entries.is_empty() && a.classic + a.new_physics + a.phantom > 0 => {
            out.push(format!(
                "#2874 …the column holds NO collider-bearing entities. Registry-wide authoring \
             totals (every cached NIF this session, NOT scoped to this column, #4684): \
             classic={} new_physics={} phantom={} plane={}. A translation drop in this column is \
             neither confirmed nor excluded by these numbers — an empty column is also what an \
             unstreamed cell, a terrain gap, or the void outside an interior shell looks like. \
             Check whether placements exist in this column before blaming translation. \
             (`new_physics>0` anywhere means FO4+ packed Havok whose payload is still opaque.)",
                a.classic, a.new_physics, a.phantom, a.plane_shapes,
            ))
        }
        Some(_) if entries.is_empty() => out.push(
            "#2874 …the column holds NO collider-bearing entities, and this session's \
             registry-wide authoring totals are zero (no cached NIF authored collision anywhere \
             this session) ⇒ genuinely non-colliding content or a REFR-level gap, NOT a \
             translation drop."
                .to_string(),
        ),
        Some(a) => out.push(format!(
            "#2874 registry-wide collision authoring totals (every cached NIF this session, NOT \
             column-scoped, #4684): classic={} new_physics={} phantom={} plane={} \
             (plane = parsed bhkPlaneShape dropped with no collider, #1334/#4407).",
            a.classic, a.new_physics, a.phantom, a.plane_shapes,
        )),
        None => out.push(
            "#2874 cell collision authoring unavailable (no NIF import cache) — `0 total` below \
             cannot be split into 'nothing authored' vs 'dropped in translation'."
                .to_string(),
        ),
    }
    out.push(format!(
        "#2202 spawn-column census at XZ ({x:.1}, {z:.1}) ±{radius:.0} BU around y={probe_y:.0}: \
         {} colliders (Fixed={fixed} Dynamic={dynamic} Kinematic={kinematic} orphan={orphan}, of \
         which {sensors} sensors). Fixed=0 with Dynamic>0 ⇒ the floor is authored non-Fixed and \
         both the spawn probe (exclude_dynamic) and the static census are blind to it; Fixed>0 \
         at a wrong Y ⇒ transform composition. Nearest {} by distance from the probe height:",
        entries.len(),
        entries.len().min(SPAWN_CENSUS_DETAIL_CAP),
    ));
    for e in entries.iter().take(SPAWN_CENSUS_DETAIL_CAP) {
        out.push(format!(
            "  {}{} {} entity={} form={} layer={} y=[{:.0}, {:.0}] centre={:.0} \
             extent=[{:.0}, {:.0}, {:.0}] scale={}",
            e.body_type,
            if e.is_sensor { " (sensor)" } else { "" },
            e.shape,
            e.entity.as_deref().unwrap_or("?"),
            e.form
                .map(|id| format!("{id:#08X}"))
                .unwrap_or_else(|| "?".into()),
            e.layer.unwrap_or("?"),
            e.aabb_min[1],
            e.aabb_max[1],
            e.center_y(),
            // #3967 — the two thirds of the AABB the old y-only render line
            // discarded. An oversized-in-X/Z collider (the confirmed XSCL²
            // scale-drift class, PHYS-D1-2026-09-06-01) was byte-identical
            // to a correctly-scaled one without this.
            e.aabb_max[0] - e.aabb_min[0],
            e.aabb_max[1] - e.aabb_min[1],
            e.aabb_max[2] - e.aabb_min[2],
            e.scale
                .map(|s| format!("{s:.2}"))
                .unwrap_or_else(|| "?".into()),
        ));
    }
    if entries.len() > SPAWN_CENSUS_DETAIL_CAP {
        out.push(format!(
            "  … {} further colliders omitted",
            entries.len() - SPAWN_CENSUS_DETAIL_CAP,
        ));
    }
    out
}

// ── Phase 1 ─────────────────────────────────────────────────────────────

/// Snapshot of one entity to register in Rapier.
///
/// One unified path: every newcomer carries the engine `CollisionShape`,
/// `RigidBodyData` (with motion type), and `GlobalTransform`. The
/// rotation-lock decision is derived from `motion_type` — character
/// kinematic bodies (and only those) lock rotations, everything else
/// follows the body data verbatim.
struct Newcomer {
    entity: EntityId,
    shape: CollisionShape,
    body_data: RigidBodyData,
    global: GlobalTransform,
    /// Entity carries [`ActorBoneCollider`] — its colliders join
    /// [`crate::ACTOR_BONE_GROUP`] so ground probes skip them (#2873).
    is_actor_bone: bool,
}

impl Newcomer {
    fn body_type(&self) -> RigidBodyType {
        motion_type_to_rapier(self.body_data.motion_type)
    }

    fn lock_rotations(&self) -> bool {
        matches!(self.body_data.motion_type, MotionType::CharacterKinematic)
    }
}

fn collect_newcomers(world: &World) -> Vec<Newcomer> {
    let mut out = Vec::new();
    // Resource and component locks never overlap. Keep the existing component
    // acquisition order shared with push_kinematic.
    let registered_generations = world.try_resource::<PhysicsWorld>()
        .and_then(|pw| pw.registered_shape_generations);

    // #2867 — this check used to live at the BOTTOM of `register_newcomers`,
    // *after* every newcomer's body and colliders had already been committed
    // to Rapier. Missing storage there meant returning with live solver
    // objects and no ECS row pointing at them: `release_victim_rapier_bodies`
    // walks `RapierHandles`/`Ragdoll` rows, so nothing could ever free them.
    // Worse, the skip below is gated on the same query, so the identical
    // newcomer set — full `TriMesh` vertex/index clones included — was
    // re-collected and re-inserted every single frame, unbounded (the #1520
    // leak shape on a different trigger). Refusing to collect at all keeps
    // the miss path from reaching the solver, and stops the re-collect with
    // the same edit.
    let Some(handles_q) = world.query::<RapierHandles>() else {
        log::error!(
            "RapierHandles storage missing — call World::register::<RapierHandles>() \
             during setup before running physics_sync_system. No colliders will be \
             registered this frame (registering them would leak into Rapier with no \
             ECS handle to free them by)."
        );
        return out;
    };

    let (Some(shape_q), Some(body_q)) = (
        world.query::<CollisionShape>(),
        world.query::<RigidBodyData>(),
    ) else {
        return out;
    };

    // Equal counts alone do not prove equal entity sets: a stale handle can
    // coexist with a new shape. Reuse only a previous full membership check,
    // with generations that also detect remove/insert at unchanged counts.
    let generations = (
        shape_q.storage().structural_generation(),
        handles_q.storage().structural_generation(),
    );
    if registered_generations == Some(generations) {
        return out;
    }

    // Acquired last — matches `push_kinematic`'s Handles → Body → Global
    // order so the two functions never present the lock-order detector
    // with opposite edges for the same pair (#313).
    let Some(gq) = world.query::<GlobalTransform>() else {
        return out;
    };

    // Optional — a World with no live actors never registers the storage.
    let bone_q = world.query::<ActorBoneCollider>();

    let mut all_registered = true;
    for (entity, shape) in shape_q.iter() {
        if handles_q.contains(entity) {
            continue;
        }
        // Do not cache an incomplete entity: its body or transform may arrive
        // later without changing shape/handle membership.
        all_registered = false;
        let Some(body_data) = body_q.get(entity) else {
            continue;
        };
        let Some(global) = gq.get(entity) else {
            continue;
        };
        out.push(Newcomer {
            entity,
            shape: shape.clone(),
            body_data: body_data.clone(),
            global: *global,
            is_actor_bone: bone_q.as_ref().is_some_and(|q| q.contains(entity)),
        });
    }

    if all_registered {
        drop((bone_q, gq, body_q, shape_q, handles_q));
        if let Some(mut pw) = world.try_resource_mut::<PhysicsWorld>() {
            pw.registered_shape_generations = Some(generations);
        }
    }

    out
}

fn motion_type_to_rapier(m: MotionType) -> RigidBodyType {
    match m {
        MotionType::Static => RigidBodyType::Fixed,
        MotionType::Keyframed | MotionType::CharacterKinematic => {
            RigidBodyType::KinematicPositionBased
        }
        MotionType::Dynamic => RigidBodyType::Dynamic,
    }
}

fn register_newcomers(world: &World, newcomers: Vec<Newcomer>) {
    // Snapshot `ContactConfig` once per batch. Defaults if missing — the
    // resource is optional for backwards compatibility with embedders
    // that don't insert it explicitly. (See `byroredux::scene` for the
    // engine-side install.)
    let cfg = world
        .try_resource::<ContactConfig>()
        .map(|r| *r)
        .unwrap_or_default();

    // Convert each engine shape into a flat list of Rapier parts.
    // Compounds are fully flattened and TriMeshes surface as their
    // own parts — attaching one collider per part is Rapier's
    // idiomatic path for mixed-composite compositions (#373, which
    // eliminated the 9,555/30s parry3d panic storm the previous
    // single-compound path produced on exterior cells).
    // #2860 — `GlobalTransform::scale` must be baked into the shape here.
    // Rapier's body isometry below carries translation + rotation only, so
    // this is the last point at which the placement's uniform scale can
    // reach the collider at all; dropping it gave every scaled REFR a
    // collider of the authored size (a 2× rock's collider half the visible
    // stone) while `compose_trs` still spread its parts apart.
    //
    // Conversion is nearly all of registration's cost — building each
    // TriMesh's BVH and edge topology took 851 of 859 ms registering the
    // 15 941 bodies of FO4 Commonwealth 0,0 r1, and 21–24 ms of each
    // streaming frame that brought in 150–260 more — and it reads only its
    // own newcomer, so it runs across the rayon pool. Insertion below stays
    // serial and in newcomer order, handing Rapier the same sequence of
    // bodies and colliders as a serial loop would.
    //
    // Placements of equal geometry at one scale build one set of shapes
    // between them (MRS-COL-001): the key walks each newcomer's shape across
    // the pool, a key a live body already holds is reused, and each remaining
    // key is built once. Only the surface materials differ per placement, and
    // they ride the colliders, not the shapes.
    let keyed: Vec<(Newcomer, ShapeKey)> = newcomers
        .into_par_iter()
        .map(|n| {
            let key = ShapeKey::of(&n.shape, n.global.scale, &cfg);
            (n, key)
        })
        .collect();
    let mut geometry: HashMap<ShapeKey, ShapeGeometry> = HashMap::new();
    {
        let mut pw = world.resource_mut::<PhysicsWorld>();
        pw.shape_cache.sweep();
        for (_, key) in &keyed {
            if !geometry.contains_key(key)
                && let Some(found) = pw.shape_cache.get(key)
            {
                geometry.insert(*key, found);
            }
        }
    }
    let mut missing: Vec<(ShapeKey, &CollisionShape, f32)> = Vec::new();
    let mut queued: std::collections::HashSet<ShapeKey> = std::collections::HashSet::new();
    for (n, key) in &keyed {
        if !geometry.contains_key(key) && queued.insert(*key) {
            missing.push((*key, &n.shape, n.global.scale));
        }
    }
    let built: Vec<(ShapeKey, ShapeGeometry)> = missing
        .into_par_iter()
        .map(|(key, shape, scale)| (key, collision_shape_geometry(shape, scale, &cfg)))
        .collect();
    {
        let mut pw = world.resource_mut::<PhysicsWorld>();
        for (key, built) in &built {
            pw.shape_cache.insert(*key, built);
        }
        pw.shape_cache.note_placements(keyed.len());
    }
    geometry.extend(built);
    // Per-part surface materials: the NIF import supplies the leaf-aligned
    // sequence (`part_surface_materials`); a body without one falls back to
    // its body-level material for every part.
    let converted: Vec<_> = keyed
        .into_iter()
        .map(|(n, key)| {
            let parts = geometry[&key].with_materials(n.body_data.surface_material, &n.body_data.part_surface_materials);
            (n, parts)
        })
        .collect();

    let mut pw = world.resource_mut::<PhysicsWorld>();
    let contact_force_events_enabled = pw.contact_force_events_enabled();

    let mut registered: Vec<(EntityId, RapierHandles)> = Vec::with_capacity(converted.len());

    for (n, parts) in converted {
        // #3067 (PHYS-D3-2026-08-16-04) — `collision_shape_to_parts` always
        // yields at least one part: every `CollisionShape` variant pushes
        // unconditionally, and its own `out.is_empty()` fallback (a tiny
        // ball, #3066) covers the degenerate-shape case. An empty `parts`
        // here would mean that producer contract broke, not a legitimate
        // "nothing to register" case — state the invariant instead of
        // silently skipping the newcomer.
        debug_assert!(
            !parts.is_empty(),
            "collision_shape_to_parts must never return zero parts (see its own \
             out.is_empty() fallback) — a newcomer would silently register with \
             no collider"
        );

        let body_type = n.body_type();
        let lock_rotations = n.lock_rotations();

        let mut body_builder = RigidBodyBuilder::new(body_type)
            .pose(pose_from_trs(n.global.translation, n.global.rotation))
            .linear_damping(n.body_data.linear_damping)
            .angular_damping(n.body_data.angular_damping);
        if lock_rotations {
            body_builder = body_builder.lock_rotations();
        }
        // EXTERIOR-FREEZE FIX: spawn dynamic bodies ASLEEP. A streamed cell's
        // dynamic content — above all each NPC's 18-bone RagdollTemplate —
        // would otherwise free-fall (no terrain collider beneath it), never
        // rest, never sleep, and pin `physics_sync_system`'s step over thousands
        // of awake bodies. Measured: a single Skyrim-exterior streaming frame
        // hit `atw_scheduler=3005ms` with ~3000 awake dynamics (the "renderer
        // freezes in exteriors" report; the near-water device-loss was a
        // downstream symptom of these multi-second stalls — `docs/engine/watal.md`
        // §0). A live actor's ragdoll is inert until death anyway, and placed
        // clutter is authored resting, so asleep is the correct spawn state.
        // Rapier auto-wakes a sleeping body on contact or applied force, so
        // player interaction and WATAL buoyancy still engage it.
        if matches!(body_type, RigidBodyType::Dynamic) {
            body_builder = body_builder.sleeping(true);
        }
        let body = body_builder.build();
        let body_handle = pw.bodies.insert(body);
        // #5544 — rapier 0.36's begin-touch strong-wake wakes this body on
        // the first stepping frame's narrow phase; `step` re-sleeps it (and
        // drops its settle crossings) once that frame has run, restoring
        // the contract the comment above describes.
        if matches!(body_type, RigidBodyType::Dynamic) {
            let t = n.global.translation;
            pw.spawn_sleep_pending
                .push((body_handle, rapier3d::prelude::Vector::new(t.x, t.y, t.z)));
        }
        // #4682 — index dynamics for the per-substep recovery snapshot.
        if matches!(body_type, RigidBodyType::Dynamic) {
            pw.dynamic_bodies.push(body_handle);
        }

        // Split-borrow: destructure to avoid "&mut pw twice" through field access.
        let PhysicsWorld {
            ref mut bodies,
            ref mut colliders,
            ..
        } = *pw;

        // Distribute mass across parts so the total matches the body's
        // configured mass — Rapier sums collider masses on insertion.
        // Friction/restitution copy onto every collider identically.
        let part_mass = n.body_data.mass.max(0.0) / parts.len() as f32;
        let contact_skin = cfg.default_contact_skin_bu.max(0.0);
        let mut first_collider_handle: Option<rapier3d::prelude::ColliderHandle> = None;
        let mut inserted: Vec<rapier3d::prelude::ColliderHandle> = Vec::with_capacity(parts.len());
        // #2873 — label a live actor's ragdoll-bone colliders so downward
        // floor probes can mask them out. Membership only: the filter half
        // stays `Group::ALL`, so the bones still collide with everything
        // they did before; this changes what *queries* see, not the solver.
        let groups = if n.is_actor_bone {
            rapier3d::prelude::InteractionGroups::new(
                crate::ACTOR_BONE_GROUP,
                rapier3d::prelude::Group::ALL,
                rapier3d::prelude::InteractionTestMode::And,
            )
        } else {
            rapier3d::prelude::InteractionGroups::all()
        };
        for (iso, shape, surface_material) in parts {
            // Havok-parity coefficient combine: see
            // `config::CONTACT_COEFFICIENT_COMBINE_RULE`.
            // Wave 4 clutter impacts: dynamic bodies subscribe their
            // contact pairs to rapier's force-threshold events (the pair
            // flag is a union, so a dynamic-vs-static pair generates from
            // the dynamic side alone — resting statics stay
            // unsubscribed). The threshold stays rapier's 0.0 default;
            // the consumer gates on force magnitude.
            let active_events = crate::world::contact_force_active_events(
                contact_force_events_enabled,
                matches!(body_type, RigidBodyType::Dynamic),
            );
            let collider = ColliderBuilder::new(shape)
                .position(iso)
                .friction(n.body_data.friction)
                .restitution(n.body_data.restitution)
                .friction_combine_rule(crate::config::CONTACT_COEFFICIENT_COMBINE_RULE)
                .restitution_combine_rule(crate::config::CONTACT_COEFFICIENT_COMBINE_RULE)
                .active_events(active_events)
                // The authored Havok surface material rides the collider
                // (user-data dies with it) for the surface-aware footstep
                // query — `surface_material_under`. Rapier's user-data is
                // u128; the material rides it whole as a u32 (the full
                // per-game Havok id since #5542 — Skyrim's are CRC32s,
                // not byte-sized). Per-part: each
                // part carries its own leaf's material when the NIF authored
                // per-child materials, else the body-level value.
                .user_data(u128::from(surface_material))
                .mass(part_mass)
                .contact_skin(contact_skin)
                .collision_groups(groups)
                // #2549 — a body authored on Havok's non-collidable layer
                // (RigidBodyData::collidable = false) still gets a real
                // collider (queryable, e.g. for a future trigger-volume
                // consumer) but must not physically block the player/NPCs
                // or intercept gameplay rays — a sensor gives exactly that:
                // present in the solver, no contact response, and (per
                // `gameplay_ray_ignores_trigger_sensors` in world.rs)
                // already excluded from ray queries elsewhere in this crate.
                .sensor(!n.body_data.collidable)
                .build();
            let handle = colliders.insert_with_parent(collider, body_handle, bodies);
            if first_collider_handle.is_none() {
                first_collider_handle = Some(handle);
            }
            inserted.push(handle);
        }
        pw.queue_query_refresh(inserted);
        pw.note_newcomers_registered();

        registered.push((
            n.entity,
            RapierHandles {
                body: body_handle,
                // The first collider is the representative handle the
                // ECS keeps a reference to — Rapier owns the rest of
                // the parts through the parent body relationship.
                collider: first_collider_handle.expect("at least one part was appended above"),
            },
        ));
    }

    // The new colliders reach the scene-query BVH at the physics boundary:
    // the step's broad-phase update inserts them, or — on a frame that steps
    // nothing — `step` inserts exactly the leaves queued above. Never a pass
    // over the whole collider set on a streaming frame (#2864).

    drop(pw);

    // Attach RapierHandles components. The ECS Query API doesn't expose
    // per-entity insert through a QueryWrite on a previously-unknown
    // entity, so we need mutable access to the World. But systems only
    // get `&World`. We work around this by pre-registering storage and
    // going through the QueryWrite::insert path, which IS available.
    if !registered.is_empty() {
        // #2867 — a defensive net, not the gate. The gate is in
        // `collect_newcomers`: reaching here with a non-empty batch means the
        // storage existed when the batch was collected, and nothing between
        // then and now can remove it. Keep the arm anyway, but note that by
        // this point the bodies and colliders are already in the solver — if
        // this ever fires, the batch leaks. Any future edit that wants to
        // reject a newcomer for a storage reason must do it before the
        // `pw.bodies.insert` above, not here.
        let mut handles_q = match world.query_mut::<RapierHandles>() {
            Some(q) => q,
            None => {
                log::error!(
                    "RapierHandles storage disappeared between collection and registration — \
                     {} bodies are now orphaned in Rapier with no ECS handle to free them by",
                    registered.len(),
                );
                return;
            }
        };
        for (entity, handles) in registered {
            handles_q.insert(entity, handles);
        }
    }
}

// ── Phase 2 ─────────────────────────────────────────────────────────────

/// Every keyframed body with its current ECS `GlobalTransform` as a Rapier pose,
/// or `None` when a storage is missing. Snapshotted before the `PhysicsWorld`
/// resource guard is taken: the storage guards must not overlap it (#2404).
fn keyframed_targets(world: &World) -> Option<Vec<(RigidBodyHandle, Pose)>> {
    let handles_q = world.query::<RapierHandles>()?;
    let body_q = world.query::<RigidBodyData>()?;
    let global_q = world.query::<GlobalTransform>()?;

    let mut targets = Vec::new();
    for (entity, handles) in handles_q.iter() {
        let Some(body_data) = body_q.get(entity) else {
            continue;
        };
        if body_data.motion_type != MotionType::Keyframed {
            continue;
        }
        let Some(g) = global_q.get(entity) else {
            continue;
        };
        targets.push((handles.body, pose_from_trs(g.translation, g.rotation)));
    }
    Some(targets)
}

/// Whether a keyframed body at `cur` needs re-targeting to `target`. Idle bodies
/// are left alone: re-pushing one every frame gives it a near-zero but nonzero
/// kinematic velocity (see `push_kinematic`).
fn keyframe_pose_changed(cur: &Pose, target: &Pose) -> bool {
    let dt = (cur.translation - target.translation).length();
    let dr = cur.rotation.angle_between(target.rotation);
    dt * dt > 1e-6 || dr > 1e-5
}

/// #8044 — pose the keyframed bodies at their layer-2 `GlobalTransform` NOW, for
/// the `PrePhysics` sweeps (MOT-SIM-007): the player's character controller and
/// the NPC movers query the colliders as they stand, and `push_kinematic` only
/// sets a target Rapier applies at the step, after them. Moves the body, its
/// colliders and their query leaves; [`push_kinematic`] puts each body back
/// before its own push, so the step's kinematic velocities do not change.
///
/// Same filter as `push_kinematic` (a changed pose; idle bodies stay read-only),
/// but an insane target is skipped without being counted: the real push counts
/// the refusal once. Returns the number of bodies posed.
pub fn pose_blocking_colliders(world: &World) -> usize {
    let Some(mut targets) = keyframed_targets(world) else {
        return 0;
    };
    let mut pw = world.resource_mut::<PhysicsWorld>();
    // Judge "changed" against the true pose, not one a pass earlier this tick posed.
    pw.restore_blocking_bodies();
    targets.retain(|(handle, target)| {
        PhysicsWorld::keyframe_target_is_sane(target)
            && pw
                .bodies
                .get(*handle)
                .is_some_and(|body| keyframe_pose_changed(body.position(), target))
    });
    pw.pose_blocking_bodies(&targets)
}

/// Push kinematic (keyframed) bodies to their current ECS `GlobalTransform`.
/// Run from `physics_sync_system`, so Rapier moves them at the step and derives
/// their kinematic velocity from last tick's pose to this one. The `PrePhysics`
/// blocking pass is [`pose_blocking_colliders`].
pub fn push_kinematic(world: &World) {
    let Some(targets) = keyframed_targets(world) else {
        return;
    };

    let mut pw = world.resource_mut::<PhysicsWorld>();
    // #8044 — a body the blocking pass moved goes back to last tick's pose before it is compared and
    // re-targeted: its velocity must come from there to the final pose, as it did before that pass existed.
    pw.restore_blocking_bodies();
    let mut pushed = false;
    for (body_handle, target) in targets {
        if let Some(body) = pw.bodies.get(body_handle) {
            let cur = *body.position();
            // Only re-target a keyframed body whose pose actually changed.
            // Re-pushing an idle body (a closed door) every frame gives it a
            // (near-zero but nonzero) kinematic velocity, keeping the solver
            // busy and the `pending_wake` gate engaged — so it would pin the
            // whole simulation awake. Skipping the no-op push leaves its
            // velocity at exactly zero (the solver skips it) and lets the
            // static-scene fast path engage. See `PhysicsWorld::step`.
            if keyframe_pose_changed(&cur, &target) {
                // #5161 — refuse an insane target before it reaches Rapier.
                // A keyframed bone's ECS pose is animation-authored; when the
                // animation goes insane-but-finite, the kinematic velocity
                // Rapier derives from the target ((target − current)/dt)
                // flings the bone across the world — not a recoverable
                // solve. (Filed against rapier 0.22, where the same derived
                // velocity inflated the collider's predictive AABB past the
                // multi-SAP grid boundary and panicked the broad phase; the
                // BVH broad phase no longer panics, but the derived velocity
                // is still insane.) The per-substep recovery cannot catch
                // this: it snapshots Dynamic bodies only, and live actor
                // bones are keyframed. Leaving the body at its last accepted
                // pose is the same terminal state the other recovery paths
                // produce.
                if !pw.accept_keyframe_target(body_handle, &target) {
                    continue;
                }
                // Mutable access alone adds this body to Rapier's modified
                // list. Idle keyframes must remain read-only, including when
                // another moving body makes the pipeline step this frame.
                let body = pw
                    .bodies
                    .get_mut(body_handle)
                    .expect("kinematic body was just read under exclusive set access");
                body.set_next_kinematic_position(target);
                pushed = true;
            }
        }
    }
    // A keyframed body got a fresh target — re-engage the pipeline step so
    // it actually moves even if the rest of the scene is asleep.
    if pushed {
        pw.wake();
    }
}

// ── Phase 4 ─────────────────────────────────────────────────────────────

fn pull_dynamic(world: &World) {
    let Some(handles_q) = world.query::<RapierHandles>() else {
        return;
    };
    let Some(body_q) = world.query::<RigidBodyData>() else {
        return;
    };

    // Snapshot the storage-side identity first, then release those guards
    // before touching PhysicsWorld (#2404).
    let mut dynamic_handles = Vec::new();
    for (entity, handles) in handles_q.iter() {
        let Some(body_data) = body_q.get(entity) else {
            continue;
        };
        if body_data.motion_type == MotionType::Dynamic {
            dynamic_handles.push((entity, handles.body));
        }
    }
    // #2135 — the `RapierHandles`/`RigidBodyData` read guards are dropped
    // here, before the `Transform` write lock is ever taken below (`updates`
    // carries everything the write pass needs). `character_controller_system`
    // acquires the reverse pair — a `Transform` read held across
    // `RapierHandles` — so a `Transform` write ever overlapping a live
    // `RapierHandles`/`RigidBodyData` read here would be the ABBA edge
    // against it.
    drop(handles_q);
    drop(body_q);

    // Read Rapier poses with no ECS storage guard alive.
    let mut body_states = Vec::with_capacity(dynamic_handles.len());
    {
        let pw = world.resource::<PhysicsWorld>();
        for (entity, handle) in dynamic_handles {
            let Some(body) = pw.bodies.get(handle) else {
                continue;
            };
            let iso = *body.position();
            body_states.push((
                entity,
                iso.translation,
                iso.rotation,
                body.is_sleeping(),
            ));
        }
    }

    // Build a list of (entity, new local translation, new local rotation)
    // before taking the Transform write lock.
    //
    // #3303 — this used to be one pass holding `Parent`, `GlobalTransform`,
    // and `Transform` together. That established `GlobalTransform ->
    // Transform`; `make_transform_propagation_system` already establishes
    // the canonical reverse (`Transform -> GlobalTransform`, `docs/engine/
    // ecs.md:597`), so the two closed a live lock-order cycle. Split into
    // two sequential passes — parent-relative resolution first (`Parent` +
    // `GlobalTransform`), sleeping-skip check second (`Transform` alone) —
    // so `global_q` is dropped before `transform_q` is ever acquired. See
    // `pull_dynamic_does_not_close_transform_global_transform_lock_cycle`.
    let resolved: Vec<(EntityId, glam::Vec3, glam::Quat, bool)> = {
        // #2866 — Rapier's pose is WORLD-space by construction (Phase 1 seeds
        // the body from `GlobalTransform`), but the write target below is the
        // entity's LOCAL `Transform`. For a root those coincide; for a
        // parented body they do not, and the next propagation pass composes
        // `parent_global ∘ local`, applying the parent chain a second time —
        // the body renders offset from where it simulates, by exactly the
        // parent transform. `load_nif_scene_hierarchical` produces precisely
        // this shape (a non-root `NiNode` carrying a Dynamic `bhkCollisionObject`
        // under a non-identity parent chain), so `cargo run -- mesh.nif` reaches
        // it. Divide the parent back out instead of restricting the loader.
        let parent_q = world.query::<Parent>();
        let global_q = world.query::<GlobalTransform>();
        body_states
            .into_iter()
            .map(|(entity, translation, rotation, sleeping)| {
                // A parent that has no `GlobalTransform` cannot be divided out;
                // propagation `continue`s on that same case, so the child's global
                // is never recomposed either and the world pose stays correct.
                let parent_global = parent_q
                    .as_ref()
                    .and_then(|pq| pq.get(entity))
                    .and_then(|parent| global_q.as_ref().and_then(|gq| gq.get(parent.0)));
                let (translation, rotation) = match parent_global {
                    Some(parent_global) => {
                        GlobalTransform::local_from_world(parent_global, translation, rotation)
                    }
                    None => (translation, rotation),
                };
                (entity, translation, rotation, sleeping)
            })
            .collect()
    };
    // `parent_q`/`global_q` dropped above, before `transform_q` below.

    let mut updates: Vec<(EntityId, glam::Vec3, glam::Quat)> = Vec::new();
    {
        // Read-only, and never overlaps the write guard taken further down —
        // `transform_propagation_system` holds `Transform` while acquiring
        // `Parent`/`GlobalTransform`, so holding this across the write lock
        // below would be the reverse edge (#2135).
        let transform_q = world.query::<Transform>();
        for (entity, translation, rotation, sleeping) in resolved {
            // Dynamic newcomers and settled clutter are intentionally spawned
            // asleep. Once ECS already matches Rapier, avoid handing out a
            // mutable Transform (and arming its dirty bit) every frame. Keep
            // the initial pull when registration seeded a different pose.
            if sleeping
                && transform_q.as_ref().is_some_and(|tq| {
                    tq.get(entity).is_some_and(|t| {
                        (t.translation - translation).length_squared() <= 1e-8
                            && t.rotation.dot(rotation).abs() >= 1.0 - 1e-6
                    })
                })
            {
                continue;
            }
            updates.push((entity, translation, rotation));
        }
    }

    // The `RapierHandles`/`RigidBodyData` read guards are already dropped
    // (see the #2135 note above) — nothing here holds them across this
    // `Transform` write.
    if updates.is_empty() {
        return;
    }

    let Some(mut tq) = world.query_mut::<Transform>() else {
        return;
    };
    for (entity, pos, rot) in updates {
        if let Some(t) = tq.get_mut(entity) {
            t.translation = pos;
            t.rotation = rot;
        }
    }
}

#[cfg(test)]
mod phase_sync_tests {
    use super::{collect_newcomers, physics_sync_system, register_newcomers_and_refresh_queries};
    use crate::components::RapierHandles;
    use crate::world::PhysicsWorld;
    use byroredux_core::ecs::components::collision::{CollisionShape, MotionType, RigidBodyData};
    use byroredux_core::ecs::components::{GlobalTransform, Parent, Transform};
    use byroredux_core::ecs::world::World;
    use glam::{Quat, Vec3};

    fn dynamic_body() -> RigidBodyData {
        RigidBodyData {
            motion_type: MotionType::Dynamic,
            ..Default::default()
        }
    }

    /// #2549 — a body authored on Havok's non-collidable layer
    /// (`RigidBodyData::collidable = false`) must register as a Rapier
    /// sensor: present in the solver (queryable), but no contact
    /// response — a real collider that no longer physically blocks
    /// movement, closing the gap `havok_filter` being parsed and never
    /// consumed left open (the body used to spawn as an ordinary solid
    /// collider regardless of its authored layer).
    #[test]
    fn noncollidable_body_registers_as_a_sensor() {
        let mut world = physics_world();
        let entity = world.spawn();
        world.insert(entity, Transform::IDENTITY);
        world.insert(
            entity,
            GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0),
        );
        world.insert(entity, unit_box());
        world.insert(
            entity,
            RigidBodyData {
                collidable: false,
                surface_material: 0,
                part_surface_materials: Box::new([]),
                ..RigidBodyData::static_body()
            },
        );

        physics_sync_system(&world, 0.0);

        let h = world
            .query::<RapierHandles>()
            .unwrap()
            .get(entity)
            .copied()
            .expect("body must register");
        let pw = world.resource::<PhysicsWorld>();
        let collider = pw
            .colliders
            .get(h.collider)
            .expect("collider must exist in the solver");
        assert!(
            collider.is_sensor(),
            "collidable=false must produce a sensor collider, not a solid one"
        );
    }

    /// Companion negative guard — the ordinary (collidable) case must
    /// NOT be a sensor, the ubiquitous default every other test in this
    /// module implicitly relies on.
    #[test]
    fn collidable_body_does_not_register_as_a_sensor() {
        let mut world = physics_world();
        let entity = world.spawn();
        world.insert(entity, Transform::IDENTITY);
        world.insert(
            entity,
            GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0),
        );
        world.insert(entity, unit_box());
        world.insert(entity, RigidBodyData::static_body());

        physics_sync_system(&world, 0.0);

        let h = world
            .query::<RapierHandles>()
            .unwrap()
            .get(entity)
            .copied()
            .expect("body must register");
        let pw = world.resource::<PhysicsWorld>();
        let collider = pw.colliders.get(h.collider).expect("collider must exist");
        assert!(!collider.is_sensor());
    }

    /// #7962 — `unload_cells` needs the handles and no scene query, so it
    /// registers without the whole-set query refresh; the leaf is queued for
    /// the next step.
    #[test]
    fn pending_registration_attaches_handles_and_leaves_the_leaf_queued() {
        let mut world = physics_world();
        let entity = world.spawn();
        world.insert(entity, Transform::IDENTITY);
        world.insert(
            entity,
            GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0),
        );
        world.insert(entity, unit_box());
        world.insert(entity, RigidBodyData::static_body());

        assert_eq!(super::register_pending_newcomers(&world), 1);
        assert!(
            world.query::<RapierHandles>().unwrap().get(entity).is_some(),
            "the victims' bodies must be findable for release"
        );
        assert_eq!(super::register_pending_newcomers(&world), 0, "idempotent");
    }

    /// #3267 — probe bootstrapping has a narrow API: register newcomers and
    /// refresh Rapier's query BVH without running kinematic push, buoyancy,
    /// simulation, or dynamic pull phases.
    #[test]
    fn newcomer_query_bootstrap_registers_and_refreshes_without_a_full_tick() {
        let mut world = physics_world();
        let entity = world.spawn();
        world.insert(entity, Transform::IDENTITY);
        world.insert(
            entity,
            GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0),
        );
        world.insert(entity, unit_box());
        world.insert(entity, RigidBodyData::static_body());

        assert_eq!(register_newcomers_and_refresh_queries(&world), 1);
        assert!(
            world
                .query::<RapierHandles>()
                .unwrap()
                .get(entity)
                .is_some(),
            "bootstrap must attach the Rapier handle row"
        );
        assert_eq!(
            world
                .resource::<PhysicsWorld>()
                .colliders_near_xz(0.0, 0.0, 0.0, 10.0)
                .len(),
            1,
            "bootstrap must refresh the query BVH so probes see the collider immediately"
        );
    }


    /// #5544 — rapier 0.36's begin-touch strong-wake wakes every
    /// authored-resting dynamic newcomer on its first stepping frame (0.22
    /// left a brand-new collider asleep: no collision-graph index for the
    /// user-change wake). The audit's probe measured 50 resting boxes all
    /// awake for rapier's ~1 s sleep timer after one unrelated wake, each
    /// emitting a high-force `started` crossing. The explicit re-sleep
    /// restores the spawn-asleep contract: after the first stepping frame,
    /// a newcomer still at its spawn pose is asleep again and its settle
    /// crossings are dropped.
    #[test]
    fn spawned_asleep_clutter_resleeps_after_its_first_stepping_frame() {
        let mut world = physics_world();
        // A fixed floor and a dynamic box resting on it, streamed in
        // through the production registration path.
        let floor = world.spawn();
        world.insert(
            floor,
            GlobalTransform::new(Vec3::new(0.0, -1.0, 0.0), Quat::IDENTITY, 1.0),
        );
        world.insert(
            floor,
            CollisionShape::Cuboid {
                half_extents: Vec3::new(50.0, 1.0, 50.0),
            },
        );
        world.insert(floor, RigidBodyData::static_body());
        let clutter = world.spawn();
        world.insert(
            clutter,
            GlobalTransform::new(Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, 1.0),
        );
        world.insert(clutter, unit_box());
        world.insert(
            clutter,
            RigidBodyData {
                motion_type: MotionType::Dynamic,
                mass: 10.0,
                ..RigidBodyData::static_body()
            },
        );

        // A fresh world arms one step on its first frame, so this call is
        // both the streaming frame and the first stepping frame: the
        // begin-touch strong-wake fires here, and the post-loop re-sleep
        // answers it in the same step. The island set catches up over at
        // most a couple more frames.
        physics_sync_system(&world, crate::world::PHYSICS_DT);
        let mut settled = false;
        for _ in 0..4 {
            let (awake_dyn, _) = world.resource::<PhysicsWorld>().active_island_counts();
            if awake_dyn == 0 {
                settled = true;
                break;
            }
            physics_sync_system(&world, crate::world::PHYSICS_DT);
        }
        assert!(
            settled,
            "the newcomer must re-sleep after its first stepping frame, not ride the \
             strong-wake for rapier's sleep timer (pre-fix it stays awake ~1 s)"
        );
        // And its settle crossings never reached the impact consumer.
        assert!(
            world
                .resource_mut::<PhysicsWorld>()
                .take_contact_force_events()
                .is_empty(),
            "an authored-resting item's first-step contact is not an impact"
        );
    }

    /// #5552 — the Havok-parity contact combine rule is a property of EVERY
    /// collider `register_newcomers` builds, and it is what makes the rule
    /// effective at all: `GeometricMean` wins rapier's combine-rule priority,
    /// so losing it at this producer reverts every clutter-on-architecture and
    /// clutter-on-terrain pair to `Average` (a restitution-0 body rebounds at
    /// 0.4 off a 0.8 floor) while `restitution_zero_body_does_not_bounce_on_
    /// restitution_floor`, which builds its colliders by hand, stays green.
    /// Registers one body of each motion type, a multi-part compound and a
    /// trimesh through the production path and checks every inserted collider.
    #[test]
    fn every_registered_collider_carries_the_havok_contact_combine_rule() {
        use rapier3d::prelude::CoefficientCombineRule::GeometricMean;

        let mut world = physics_world();
        let compound = CollisionShape::Compound {
            children: vec![
                (Vec3::ZERO, Quat::IDENTITY, Box::new(CollisionShape::Ball { radius: 1.0 })),
                (Vec3::new(5.0, 0.0, 0.0), Quat::IDENTITY, Box::new(unit_box())),
            ],
        };
        let trimesh = CollisionShape::TriMesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(0.0, 0.0, 10.0),
                Vec3::new(10.0, 0.0, 10.0),
            ].into(),
            indices: vec![[0, 1, 2], [1, 3, 2]].into(),
        };
        let cases = [
            (MotionType::Static, unit_box()),
            (MotionType::Dynamic, compound),
            (MotionType::Keyframed, unit_box()),
            (MotionType::Static, trimesh),
        ];
        for (i, (motion_type, shape)) in cases.into_iter().enumerate() {
            let pos = Vec3::new(i as f32 * 100.0, 0.0, 0.0);
            let e = world.spawn();
            world.insert(e, Transform::new(pos, Quat::IDENTITY, 1.0));
            world.insert(e, GlobalTransform::new(pos, Quat::IDENTITY, 1.0));
            world.insert(e, shape);
            world.insert(
                e,
                RigidBodyData {
                    motion_type,
                    mass: if motion_type == MotionType::Dynamic { 5.0 } else { 0.0 },
                    ..RigidBodyData::static_body()
                },
            );
        }
        assert_eq!(register_newcomers_and_refresh_queries(&world), 4);

        let physics = world.resource::<PhysicsWorld>();
        let colliders: Vec<_> = physics.colliders.iter().collect();
        assert!(
            colliders.len() >= 5,
            "the compound contributes two parts: got {} colliders",
            colliders.len()
        );
        for (handle, collider) in colliders {
            assert_eq!(
                collider.friction_combine_rule(),
                GeometricMean,
                "collider {handle:?} lost the friction combine rule"
            );
            assert_eq!(
                collider.restitution_combine_rule(),
                GeometricMean,
                "collider {handle:?} lost the restitution combine rule"
            );
        }
    }

    /// A placed body with a trimesh/compound shape at `scale`, its surface
    /// material set to `material`.
    fn place(world: &mut World, shape: &CollisionShape, x: f32, scale: f32, material: u32) -> byroredux_core::ecs::storage::EntityId {
        let pos = Vec3::new(x, 0.0, 0.0);
        let e = world.spawn();
        world.insert(e, Transform::new(pos, Quat::IDENTITY, scale));
        world.insert(e, GlobalTransform::new(pos, Quat::IDENTITY, scale));
        world.insert(e, shape.clone());
        world.insert(e, RigidBodyData { surface_material: material, ..RigidBodyData::static_body() });
        e
    }

    fn quad_mesh() -> CollisionShape {
        CollisionShape::TriMesh {
            vertices: vec![Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 10.0), Vec3::new(10.0, 0.0, 10.0)].into(),
            indices: vec![[0, 1, 2], [1, 3, 2]].into(),
        }
    }

    /// The shapes `entity`'s body holds, as `(address, surface material)` per part.
    fn held_shapes(world: &World, entity: byroredux_core::ecs::storage::EntityId) -> Vec<(usize, u128)> {
        let body = world.get::<RapierHandles>(entity).expect("registered").body;
        let physics = world.resource::<PhysicsWorld>();
        physics.bodies[body]
            .colliders()
            .iter()
            .map(|&handle| {
                let collider = &physics.colliders[handle];
                (std::sync::Arc::as_ptr(&collider.shared_shape().0) as *const () as usize, collider.user_data)
            })
            .collect()
    }

    /// MRS-COL-001, MRS-G-003 — placements of one shape at one scale hold one
    /// set of shapes between them, authored (a compound here) and fallback
    /// (a trimesh) alike; a different scale is a different key; what differs
    /// per placement, the surface material, rides the collider.
    #[test]
    fn colliders_share_one_shape_per_key() {
        let mut world = physics_world();
        let compound = CollisionShape::Compound {
            children: vec![
                (Vec3::ZERO, Quat::IDENTITY, Box::new(CollisionShape::Ball { radius: 1.0 })),
                (Vec3::new(5.0, 0.0, 0.0), Quat::IDENTITY, Box::new(unit_box())),
            ],
        };
        let mesh = quad_mesh();
        let (a, b) = (place(&mut world, &mesh, 0.0, 1.0, 3), place(&mut world, &mesh, 50.0, 1.0, 7));
        let doubled = place(&mut world, &mesh, 100.0, 2.0, 3);
        let (c1, c2) = (place(&mut world, &compound, 200.0, 1.0, 0), place(&mut world, &compound, 300.0, 1.0, 0));
        assert_eq!(register_newcomers_and_refresh_queries(&world), 5);

        let (a, b, doubled) = (held_shapes(&world, a), held_shapes(&world, b), held_shapes(&world, doubled));
        assert_eq!((a.len(), b.len(), doubled.len()), (1, 1, 1));
        assert_eq!(a[0].0, b[0].0, "equal key, one shape");
        assert_ne!(a[0].0, doubled[0].0, "a scale of 2 is another key");
        assert_eq!((a[0].1, b[0].1), (3, 7), "each body keeps its own surface material");
        let (c1, c2) = (held_shapes(&world, c1), held_shapes(&world, c2));
        assert_eq!(c1.len(), 2);
        assert_eq!(c1.iter().map(|part| part.0).collect::<Vec<_>>(), c2.iter().map(|part| part.0).collect::<Vec<_>>());

        let census = world.resource::<PhysicsWorld>().shape_census();
        assert_eq!(census.colliders, 7);
        assert_eq!(census.shapes_held, 4, "two trimeshes and one compound's two parts");
        assert_eq!((census.placements, census.shape_builds), (5, 3));
    }

    /// MRS-COL-001 — the key is what the shape is built from, so a later
    /// batch reuses what a live body already holds.
    #[test]
    fn a_later_batch_reuses_a_shape_a_live_body_holds() {
        let mut world = physics_world();
        let mesh = quad_mesh();
        let first = place(&mut world, &mesh, 0.0, 1.0, 0);
        assert_eq!(register_newcomers_and_refresh_queries(&world), 1);
        let second = place(&mut world, &mesh, 50.0, 1.0, 0);
        assert_eq!(register_newcomers_and_refresh_queries(&world), 1);
        assert_eq!(held_shapes(&world, first)[0].0, held_shapes(&world, second)[0].0);
        assert_eq!(world.resource::<PhysicsWorld>().shape_census().shape_builds, 1);
    }

    /// MRS-COL-003 — a shared shape goes with its last body: the cache must
    /// not hold the geometry a cell unload meant to release, and a shape
    /// placed again afterwards is built again.
    #[test]
    fn a_shared_shape_is_released_with_its_last_body() {
        let mut world = physics_world();
        let mesh = quad_mesh();
        let (a, b) = (place(&mut world, &mesh, 0.0, 1.0, 0), place(&mut world, &mesh, 50.0, 1.0, 0));
        assert_eq!(register_newcomers_and_refresh_queries(&world), 2);
        let handles = |entity| world.get::<RapierHandles>(entity).expect("registered").body;
        let (body_a, body_b) = (handles(a), handles(b));
        let shape = {
            let physics = world.resource::<PhysicsWorld>();
            let collider = &physics.colliders[physics.bodies[body_a].colliders()[0]];
            std::sync::Arc::downgrade(&collider.shared_shape().0)
        };
        assert_eq!(shape.strong_count(), 2, "two colliders, one shape");

        assert!(world.resource_mut::<PhysicsWorld>().remove_body(body_a));
        assert_eq!(shape.strong_count(), 1, "the other body still holds it");
        assert!(world.resource_mut::<PhysicsWorld>().remove_body(body_b));
        assert_eq!(shape.strong_count(), 0, "the last body took the shape with it");
        assert_eq!(world.resource::<PhysicsWorld>().shape_census().shapes_held, 0);

        let again = place(&mut world, &mesh, 0.0, 1.0, 0);
        assert_eq!(register_newcomers_and_refresh_queries(&world), 1);
        assert_eq!(held_shapes(&world, again).len(), 1);
        assert_eq!(world.resource::<PhysicsWorld>().shape_census().shape_builds, 2, "rebuilt, not resurrected");
    }

        fn unit_box() -> CollisionShape {
        CollisionShape::Cuboid {
            half_extents: Vec3::splat(1.0),
        }
    }

    /// Everything `physics_sync_system` touches, minus `RapierHandles` — the
    /// storage whose absence #2867 is about.
    fn world_without_handles_storage() -> World {
        let mut world = World::new();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<Parent>();
        world.register::<CollisionShape>();
        world.register::<RigidBodyData>();
        world.insert_resource(PhysicsWorld::new());
        world
    }

    fn physics_world() -> World {
        let mut world = world_without_handles_storage();
        world.register::<RapierHandles>();
        world
    }

    /// Regression for #3960. `register_newcomers_and_refresh_queries` is a
    /// second entry into Phase 1 that runs outside the scheduler, so it never
    /// inherited `physics_sync_system`'s "PostUpdate ran first" guarantee.
    /// The live callers (`scene.rs`'s cold-start spawn probe, the
    /// cell-transition arrival grounding, `combat.approach`) all spawn
    /// collision-carrying entities and register them in the same breath.
    ///
    /// Registration is one-shot — `collect_newcomers` skips anything already
    /// holding `RapierHandles`, and the collider *shape* (where scale lives)
    /// is never rebuilt for any motion type — so a stale `GlobalTransform`
    /// read here is permanent, not a one-frame blip.
    ///
    /// The child below carries the producer's `GlobalTransform::IDENTITY`
    /// seed at call time. Pre-fix the collider registered a 1×1×1 box at the
    /// world origin; it must instead land at the composed pose, scale
    /// included.
    #[test]
    fn bootstrap_registration_propagates_before_reading_global_transforms() {
        use byroredux_core::ecs::components::Children;

        let mut world = physics_world();
        world.insert_resource(PhysicsWorld::new());

        let root = world.spawn();
        world.insert(
            root,
            Transform::new(Vec3::new(100.0, 0.0, 200.0), Quat::IDENTITY, 2.0),
        );
        world.insert(
            root,
            GlobalTransform::new(Vec3::new(100.0, 0.0, 200.0), Quat::IDENTITY, 2.0),
        );

        let child = world.spawn();
        world.insert(child, Transform::new(Vec3::ZERO, Quat::IDENTITY, 1.0));
        // Exactly what `nif_loader`/`spawn` hand the ECS before any
        // propagation pass has run.
        world.insert(child, GlobalTransform::IDENTITY);
        world.insert(
            child,
            CollisionShape::Cuboid {
                half_extents: Vec3::splat(1.0),
            },
        );
        world.insert(child, RigidBodyData::static_body());
        world.insert(child, Parent(root));
        world.insert(root, Children(vec![child]));

        assert_eq!(register_newcomers_and_refresh_queries(&world), 1);

        let physics = world.resource::<PhysicsWorld>();
        // Search around the *composed* position. A collider left at the
        // origin is 223 units away and simply will not be here.
        let nearby = physics.colliders_near_xz(100.0, 0.0, 200.0, 8.0);
        assert_eq!(
            nearby.len(),
            1,
            "collider must register at the composed world pose, not the origin"
        );
        let aabb = &nearby[0];
        // Position: composed translation, not `Vec3::ZERO`.
        assert!(
            (aabb.aabb_min[0] - 98.0).abs() < 1e-3 && (aabb.aabb_max[0] - 102.0).abs() < 1e-3,
            "x extent must straddle the composed x=100: {aabb:?}"
        );
        assert!(
            (aabb.aabb_min[2] - 198.0).abs() < 1e-3 && (aabb.aabb_max[2] - 202.0).abs() < 1e-3,
            "z extent must straddle the composed z=200: {aabb:?}"
        );
        // Scale: the propagated 2.0, baked into the shape by
        // `collision_shape_to_parts`. An identity-seeded read gives 1.0 and a
        // half-width of 1.0 instead of 2.0.
        assert!(
            (aabb.aabb_max[1] - aabb.aabb_min[1] - 4.0).abs() < 1e-3,
            "y extent must be 2 x (1.0 authored x 2.0 placement): {aabb:?}"
        );
    }

    /// #2866 — Rapier's pose is world-space, the write target is the LOCAL
    /// `Transform`. A parented dynamic body must have its parent chain divided
    /// back out, or `transform_propagation_system` composes it a second time
    /// and the body renders a whole parent transform away from where it
    /// simulates. Pre-fix this stored the raw world pose, so the child's local
    /// came back as the world `(30, 0, 0)` rather than the local `(5, 0, 0)`.
    ///
    /// `dt = 0` so the solver cannot advance the body: the pose the pull reads
    /// back is exactly the pose registration seeded, which makes the assertion
    /// about the local/world contract alone rather than about integration.
    #[test]
    fn parented_dynamic_body_pulls_back_a_local_not_world_transform() {
        let mut world = physics_world();

        // Parent: translated, rotated a quarter turn about Y, scaled 2x — so a
        // pass that drops any one of the three still fails.
        let parent_global = GlobalTransform::new(
            Vec3::new(20.0, 5.0, -3.0),
            Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
            2.0,
        );
        let parent = world.spawn();
        world.insert(parent, Transform::IDENTITY);
        world.insert(parent, parent_global);

        let local_translation = Vec3::new(5.0, 0.0, 0.0);
        let child_global =
            GlobalTransform::compose(&parent_global, local_translation, Quat::IDENTITY, 1.0);
        let child = world.spawn();
        world.insert(child, Transform::IDENTITY);
        world.insert(child, child_global);
        world.insert(child, Parent(parent));
        world.insert(child, unit_box());
        world.insert(child, dynamic_body());

        physics_sync_system(&world, 0.0);

        let transforms = world.query::<Transform>().unwrap();
        let local = transforms.get(child).copied().unwrap();
        assert!(
            (local.translation - local_translation).length() < 1e-2,
            "child local Transform is {:?}, want the LOCAL {:?} — a world-space \
             pose here gets the parent chain applied twice by propagation",
            local.translation,
            local_translation,
        );

        // The round trip is what actually matters: recomposing the stored
        // local under the parent must land back on the simulated world pose.
        let recomposed =
            GlobalTransform::compose(&parent_global, local.translation, local.rotation, 1.0);
        assert!((recomposed.translation - child_global.translation).length() < 1e-2);
    }

    /// A parentless dynamic body still receives the raw world pose — the
    /// fallback must not perturb the far more common root case.
    #[test]
    fn root_dynamic_body_still_pulls_back_the_world_pose() {
        let mut world = physics_world();
        let seed = Vec3::new(11.0, 22.0, 33.0);
        let entity = world.spawn();
        world.insert(entity, Transform::IDENTITY);
        world.insert(entity, GlobalTransform::new(seed, Quat::IDENTITY, 1.0));
        world.insert(entity, unit_box());
        world.insert(entity, dynamic_body());

        physics_sync_system(&world, 0.0);

        let transforms = world.query::<Transform>().unwrap();
        assert!((transforms.get(entity).unwrap().translation - seed).length() < 1e-2);
    }

    /// #3303 — recreate the `Transform -> GlobalTransform` order
    /// `make_transform_propagation_system` establishes in production, then
    /// drive `pull_dynamic` (via `physics_sync_system`'s Phase 4) on a
    /// parented dynamic body — the one shape that makes `pull_dynamic` read
    /// both `Parent`/`GlobalTransform` and `Transform`. Under the CI
    /// lock-order detector, `pull_dynamic` acquiring `GlobalTransform` while
    /// `Transform` is (from this thread's perspective) already known to
    /// precede it would close the reverse edge and panic here.
    #[test]
    fn pull_dynamic_does_not_close_transform_global_transform_lock_cycle() {
        if std::env::var_os("BYRO_LOCK_ORDER_CHECK").as_deref() != Some(std::ffi::OsStr::new("1")) {
            return;
        }

        let mut world = physics_world();

        let parent_global = GlobalTransform::new(Vec3::new(1.0, 2.0, 3.0), Quat::IDENTITY, 1.0);
        let parent = world.spawn();
        world.insert(parent, Transform::IDENTITY);
        world.insert(parent, parent_global);

        let child_global = GlobalTransform::compose(
            &parent_global,
            Vec3::new(5.0, 0.0, 0.0),
            Quat::IDENTITY,
            1.0,
        );
        let child = world.spawn();
        world.insert(child, Transform::IDENTITY);
        world.insert(child, child_global);
        world.insert(child, Parent(parent));
        world.insert(child, unit_box());
        world.insert(child, dynamic_body());

        // Transform -> GlobalTransform (transform propagation's order).
        {
            let _transform = world.query::<Transform>().unwrap();
            let _global = world.query::<GlobalTransform>().unwrap();
        }

        physics_sync_system(&world, 0.0);
    }

    /// #2867 — with `RapierHandles` storage missing there is no way to record
    /// a handle, so nothing may reach the solver: an inserted body would be
    /// unreachable from `release_victim_rapier_bodies` (which walks
    /// `RapierHandles`/`Ragdoll` rows) and therefore unfreeable. Pre-fix the
    /// bodies and colliders went in first and the check ran forty lines later.
    ///
    /// Ticking repeatedly is the load-bearing half: the newcomer skip is gated
    /// on the same missing query, so the pre-fix path re-collected and
    /// re-inserted the identical batch every frame, unbounded.
    #[test]
    fn missing_handles_storage_registers_nothing_and_does_not_accumulate() {
        let mut world = world_without_handles_storage();
        for index in 0..4 {
            let entity = world.spawn();
            world.insert(entity, Transform::IDENTITY);
            world.insert(
                entity,
                GlobalTransform::new(
                    Vec3::new(index as f32 * 10.0, 0.0, 0.0),
                    Quat::IDENTITY,
                    1.0,
                ),
            );
            world.insert(entity, unit_box());
            world.insert(entity, dynamic_body());
        }

        for tick in 1..=8 {
            physics_sync_system(&world, 1.0 / 60.0);
            let pw = world.resource::<PhysicsWorld>();
            assert_eq!(
                (pw.bodies.len(), pw.colliders.len()),
                (0, 0),
                "tick {tick}: bodies/colliders reached the solver with no ECS row to free them by",
            );
        }
    }

    /// The same scene with the storage registered must still register
    /// normally — the #2867 guard rejects only the misconfigured case, and
    /// registers each newcomer exactly once across repeated ticks.
    #[test]
    fn registered_handles_storage_admits_each_newcomer_exactly_once() {
        let mut world = physics_world();
        for index in 0..4 {
            let entity = world.spawn();
            world.insert(entity, Transform::IDENTITY);
            world.insert(
                entity,
                GlobalTransform::new(
                    Vec3::new(index as f32 * 10.0, 0.0, 0.0),
                    Quat::IDENTITY,
                    1.0,
                ),
            );
            world.insert(entity, unit_box());
            world.insert(entity, dynamic_body());
        }

        for _ in 0..8 {
            physics_sync_system(&world, 1.0 / 60.0);
        }

        let pw = world.resource::<PhysicsWorld>();
        assert_eq!(pw.bodies.len(), 4, "one body per newcomer, registered once");
        assert_eq!(pw.colliders.len(), 4);
        assert!(pw.registered_shape_generations.is_some());
    }

    #[test]
    fn newcomer_cache_detects_membership_changes_even_when_counts_match() {
        let mut world = physics_world();
        let old = world.spawn();
        world.insert(old, Transform::IDENTITY);
        world.insert(old, GlobalTransform::IDENTITY);
        world.insert(old, unit_box());
        world.insert(old, RigidBodyData::static_body());
        assert_eq!(register_newcomers_and_refresh_queries(&world), 1);
        assert!(collect_newcomers(&world).is_empty());
        assert!(world.resource::<PhysicsWorld>().registered_shape_generations.is_some());

        // One stale handle and one new shape: row counts still match, but
        // the newcomer must be found on both registration entry paths.
        world.remove::<CollisionShape>(old);
        let new = world.spawn();
        world.insert(new, Transform::IDENTITY);
        world.insert(new, GlobalTransform::IDENTITY);
        world.insert(new, unit_box());
        world.insert(new, RigidBodyData::static_body());
        let newcomers = collect_newcomers(&world);
        assert_eq!(newcomers.len(), 1);
        assert_eq!(newcomers[0].entity, new);
        assert_eq!(register_newcomers_and_refresh_queries(&world), 1);
        assert!(collect_newcomers(&world).is_empty());

        world.remove::<RapierHandles>(new);
        let newcomers = collect_newcomers(&world);
        assert_eq!(newcomers.len(), 1);
        assert_eq!(newcomers[0].entity, new);
    }

    #[test]
    fn newcomer_cache_does_not_hide_late_body_or_transform_components() {
        let mut world = physics_world();
        let entity = world.spawn();
        world.insert(entity, unit_box());
        assert!(collect_newcomers(&world).is_empty());
        world.insert(entity, RigidBodyData::static_body());
        assert!(collect_newcomers(&world).is_empty());
        world.insert(entity, GlobalTransform::IDENTITY);
        let newcomers = collect_newcomers(&world);
        assert_eq!(newcomers.len(), 1);
        assert_eq!(newcomers[0].entity, entity);
    }
}

#[cfg(test)]
mod spawn_census_tests {
    use super::{census_tally, SpawnCensusEntry};

    fn entry(body_type: &'static str, is_sensor: bool) -> SpawnCensusEntry {
        SpawnCensusEntry {
            body_type,
            is_sensor,
            shape: "Cuboid",
            aabb_min: [-1.0, -1.0, -1.0],
            aabb_max: [1.0, 1.0, 1.0],
            entity: None,
            form: None,
            layer: None,
            scale: None,
        }
    }

    /// #2202 — the tally is what separates the four candidate mechanisms,
    /// so each family must land in its own bucket. Both kinematic variants
    /// collapse into one count: the spawn probe *can* see keyframed bodies
    /// (`havok_motion_type` maps raw 6 → Keyframed), so they are not part of
    /// the Dynamic blind spot the census exists to expose.
    #[test]
    fn tally_separates_the_four_candidate_families() {
        let entries = vec![
            entry("Fixed", false),
            entry("Fixed", false),
            entry("Dynamic", false),
            entry("KinematicPos", false),
            entry("KinematicVel", false),
            entry("orphan", false),
        ];
        assert_eq!(census_tally(&entries), (2, 1, 2, 0, 1));
    }

    /// Sensors are counted independently of body type — a trigger volume
    /// where the floor should be generates no contacts and is not a floor,
    /// so "Fixed=1" alone would be a misleading all-clear.
    #[test]
    fn sensors_are_counted_alongside_their_body_type() {
        let entries = vec![entry("Fixed", true), entry("Fixed", false)];
        let (fixed, dynamic, kinematic, sensors, orphan) = census_tally(&entries);
        assert_eq!((fixed, dynamic, kinematic, orphan), (2, 0, 0, 0));
        assert_eq!(sensors, 1);
    }

    /// The empty column — candidate (A)/(D) — tallies to all zeros rather
    /// than panicking or defaulting anything into a bucket.
    #[test]
    fn empty_census_tallies_to_zero() {
        assert_eq!(census_tally(&[]), (0, 0, 0, 0, 0));
    }
}

#[cfg(test)]
mod faller_diag_tests {
    use super::{diagnostic_source_form, worst_fallers, FallerEntry};
    use byroredux_core::ecs::World;
    use byroredux_core::ecs::components::{FormIdComponent, PhysicsSourceForm};
    use byroredux_core::form_id::{FormId, FormIdPair, FormIdPool, LocalFormId, PluginId};

    fn entry(vy: f32) -> FallerEntry {
        FallerEntry {
            entity: "e".into(),
            y: 0.0,
            vy,
            form: None,
            layer: None,
        }
    }

    /// #1698 — the diagnostic surfaces the worst free-fallers first: entries
    /// sort by most-negative vertical velocity, and `n` caps the dump size.
    #[test]
    fn worst_fallers_sorts_by_downward_velocity_and_caps() {
        let entries = vec![entry(-10.0), entry(-700.0), entry(0.5), entry(-100.0)];
        let worst = worst_fallers(entries, 2);
        assert_eq!(worst.len(), 2, "capped to n");
        assert_eq!(
            worst[0].vy, -700.0,
            "most-negative vy (fastest faller) first"
        );
        assert_eq!(worst[1].vy, -100.0);
    }

    /// Fewer entries than the cap returns them all, still sorted.
    #[test]
    fn worst_fallers_returns_all_when_under_cap() {
        let worst = worst_fallers(vec![entry(0.0), entry(-50.0)], 10);
        assert_eq!(worst.len(), 2);
        assert_eq!(worst[0].vy, -50.0);
    }

    fn fid(pool: &mut FormIdPool, local: u32) -> FormId {
        pool.intern(FormIdPair {
            plugin: PluginId::from_filename("Skyrim.esm"),
            local: LocalFormId(local),
        })
    }

    /// #1698 — the standalone bhk-collision entities this diagnostic exists
    /// for carry ONLY the `PhysicsSourceForm` backlink (no `FormIdComponent`
    /// — see that component's doc for why). The fallback must still resolve.
    #[test]
    fn falls_back_to_physics_source_form_when_no_direct_form_id() {
        let mut world = World::new();
        world.register::<PhysicsSourceForm>();
        let entity = world.spawn();
        let backlink = fid(&mut FormIdPool::new(), 0x0E283F);
        world.insert(entity, PhysicsSourceForm(backlink));
        assert_eq!(diagnostic_source_form(&world, entity), Some(backlink));
    }

    /// A future path might attach `FormIdComponent` directly to a physics
    /// entity (e.g. physics registered on the render entity itself) — that
    /// must win over any stale/coincidental backlink.
    #[test]
    fn prefers_direct_form_id_over_backlink() {
        let mut world = World::new();
        world.register::<FormIdComponent>();
        world.register::<PhysicsSourceForm>();
        let entity = world.spawn();
        let mut pool = FormIdPool::new();
        let direct = fid(&mut pool, 0x000014);
        let backlink = fid(&mut pool, 0x0E283F);
        world.insert(entity, FormIdComponent(direct));
        world.insert(entity, PhysicsSourceForm(backlink));
        assert_eq!(diagnostic_source_form(&world, entity), Some(direct));
    }

    /// Neither present (an unresolvable physics entity, e.g. a ragdoll bone)
    /// must resolve to `None`, not panic or fabricate an id.
    #[test]
    fn resolves_to_none_when_neither_present() {
        let mut world = World::new();
        let entity = world.spawn();
        assert_eq!(diagnostic_source_form(&world, entity), None);
    }
}

// ── #2873 / #2874 ───────────────────────────────────────────────────────

#[cfg(test)]
mod actor_bone_group_tests {
    use super::*;
    use crate::components::ActorBoneCollider;
    use crate::world::PhysicsWorld;
    use byroredux_core::ecs::components::collision::{CollisionShape, MotionType, RigidBodyData};
    use byroredux_core::ecs::components::{GlobalTransform, Parent, Transform};
    use byroredux_core::ecs::world::World;
    use glam::{Quat, Vec3};

    fn world() -> World {
        let mut world = World::new();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<Parent>();
        world.register::<CollisionShape>();
        world.register::<RigidBodyData>();
        world.register::<RapierHandles>();
        world.register::<ActorBoneCollider>();
        world.insert_resource(PhysicsWorld::new());
        world
    }

    fn spawn_bone(world: &mut World, tag: bool) -> EntityId {
        let e = world.spawn();
        world.insert(e, Transform::new(Vec3::ZERO, Quat::IDENTITY, 1.0));
        world.insert(e, GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0));
        world.insert(
            e,
            CollisionShape::Cuboid {
                half_extents: Vec3::splat(4.0),
            },
        );
        world.insert(
            e,
            RigidBodyData {
                motion_type: MotionType::Keyframed,
                ..Default::default()
            },
        );
        if tag {
            world.insert(e, ActorBoneCollider);
        }
        e
    }

    /// #2873 — registration must file a tagged bone's collider under
    /// `ACTOR_BONE_GROUP` (membership only, filter untouched) and leave an
    /// untagged body on the default groups, so ground probes discriminate
    /// between an actor's shoulder and the packed-Havok floor proxy.
    #[test]
    fn tagged_bones_register_into_the_actor_bone_group() {
        let mut world = world();
        let bone = spawn_bone(&mut world, true);
        let prop = spawn_bone(&mut world, false);

        physics_sync_system(&world, 0.0);

        let (bone_handle, prop_handle) = {
            let handles = world.query::<RapierHandles>().expect("storage");
            (
                handles.get(bone).copied().expect("registered bone"),
                handles.get(prop).copied().expect("registered prop"),
            )
        };
        let pw = world.resource::<PhysicsWorld>();
        let groups = |h: RapierHandles| {
            pw.colliders
                .get(h.collider)
                .expect("collider")
                .collision_groups()
        };

        assert_eq!(groups(bone_handle).memberships, crate::ACTOR_BONE_GROUP);
        assert_eq!(
            groups(bone_handle).filter,
            rapier3d::prelude::Group::ALL,
            "the mask is query-side only — contact generation must be unchanged"
        );
        assert_eq!(
            groups(prop_handle),
            rapier3d::prelude::InteractionGroups::all(),
            "an untagged keyframed body keeps the default groups"
        );
    }

    /// #2860 end-to-end: `GlobalTransform::scale` must survive the whole
    /// registration path, not just `collision_shape_to_parts` in isolation.
    /// No test exercised a non-unit scale through the collider boundary
    /// before, which is exactly why the drop was invisible to `cargo test`.
    #[test]
    fn placement_scale_reaches_the_registered_collider() {
        let mut world = world();
        let scaled = world.spawn();
        world.insert(scaled, Transform::new(Vec3::ZERO, Quat::IDENTITY, 2.0));
        world.insert(
            scaled,
            GlobalTransform::new(Vec3::new(100.0, 0.0, 0.0), Quat::IDENTITY, 2.0),
        );
        world.insert(
            scaled,
            CollisionShape::Cuboid {
                half_extents: Vec3::splat(10.0),
            },
        );
        world.insert(
            scaled,
            RigidBodyData {
                motion_type: MotionType::Static,
                ..Default::default()
            },
        );

        physics_sync_system(&world, 0.0);

        let h = world
            .query::<RapierHandles>()
            .expect("storage")
            .get(scaled)
            .copied()
            .expect("registered");
        let pw = world.resource::<PhysicsWorld>();
        let collider = pw.colliders.get(h.collider).expect("collider");
        let half = collider
            .shape()
            .as_cuboid()
            .expect("cuboid survived registration")
            .half_extents;
        assert_eq!(
            (half.x, half.y, half.z),
            (20.0, 20.0, 20.0),
            "a 2× placement must register a 2× collider"
        );
        // The body pose still carries translation + rotation only — the scale
        // lives in the shape, which is the whole point of baking it here.
        assert_eq!(pw.bodies.get(h.body).expect("body").translation().x, 100.0);
    }

    /// #2874 — `cast_capsule_down_onto_walkable_surface` collapses "hit
    /// nothing" and "hit something too steep" into a single `None`, which is
    /// what made the census mis-attribute a ramp to a transform bug. The
    /// verdict must keep them apart.
    #[test]
    fn probe_verdict_separates_a_miss_from_a_walkability_rejection() {
        assert_eq!(
            SpawnProbeVerdict::classify(None, 0.6),
            SpawnProbeVerdict::NoHit
        );
        assert_eq!(
            SpawnProbeVerdict::classify(Some((12.0, 0.45)), 0.6),
            SpawnProbeVerdict::RejectedNonWalkable {
                surface_y: 12.0,
                normal_y: 0.45,
            },
            "a 63° ramp is a rejection, not a missing collider"
        );
        assert_eq!(
            SpawnProbeVerdict::classify(Some((12.0, 0.98)), 0.6),
            SpawnProbeVerdict::Walkable {
                surface_y: 12.0,
                normal_y: 0.98,
            }
        );
        // Legacy Havok architecture can be inward-wound, so orientation is
        // deliberately ignored — matching the walkable wrapper's own contract.
        assert_eq!(
            SpawnProbeVerdict::classify(Some((12.0, -0.98)), 0.6),
            SpawnProbeVerdict::Walkable {
                surface_y: 12.0,
                normal_y: -0.98,
            }
        );
    }

    /// Regression for #3965 (PHYS-D7-2026-09-06-01). A kinematic capsule
    /// (the player's own body, `MotionType::Keyframed` — untagged, so
    /// `ground_probe_groups()`'s `ACTOR_BONE_GROUP` mask does not exclude it)
    /// in the swept column must NOT be reported as a hit when its handle is
    /// passed as `excluded_body`: with nothing else in the world, the
    /// re-sweep must report `NoHit`. Before the fix,
    /// `spawn_collider_census_report` hard-coded `None` regardless of what
    /// the caller passed, so a census run near the player's own position
    /// would always report a self-hit off the player's own capsule instead
    /// of the real floor beneath it.
    ///
    /// Uses a plain, unambiguous non-zero-`time_of_impact` hit (probe starts
    /// clear of the player capsule and sweeps down into it) rather than the
    /// exact-origin-overlap case the production bug report describes —
    /// that case is a documented floating-point knife-edge in parry's
    /// shape-cast (`stop_at_penetration: false` discards a `t=0` hit whose
    /// separating normal isn't unambiguously escaping), which does not
    /// reproduce deterministically enough to assert on. The `excluded_body`
    /// plumbing under test is identical either way.
    #[test]
    fn census_excluded_body_prevents_a_self_hit_on_the_players_own_capsule() {
        let mut world = world();
        let player = world.spawn();
        let py = 100.0;
        world.insert(
            player,
            Transform::new(Vec3::new(0.0, py, 0.0), Quat::IDENTITY, 1.0),
        );
        world.insert(
            player,
            GlobalTransform::new(Vec3::new(0.0, py, 0.0), Quat::IDENTITY, 1.0),
        );
        world.insert(
            player,
            CollisionShape::Capsule {
                half_height: 46.0,
                radius: 18.0,
            },
        );
        world.insert(
            player,
            RigidBodyData {
                motion_type: MotionType::Keyframed,
                ..Default::default()
            },
        );

        physics_sync_system(&world, 0.0);

        let player_body = world
            .query::<RapierHandles>()
            .expect("storage")
            .get(player)
            .copied()
            .expect("registered")
            .body;

        // Player capsule (half_height=46, radius=18) spans y=[py-64, py+64]
        // = [36, 164]. Start the probe capsule (same dims) clear above it —
        // span at t=0 is [probe_y-64, probe_y+64] = [186, 314], no overlap —
        // and sweep far enough down to reach it: bottom of the probe capsule
        // must travel from 186 down to 164 (the player capsule's top),
        // a toi of 22 BU, well inside max_distance.
        let probe_origin_y = py + 150.0;
        let base_probe = SpawnCensusProbe {
            x: 0.0,
            y: probe_origin_y,
            z: 0.0,
            radius: 32.0,
            capsule_half_height: 46.0,
            capsule_radius: 18.0,
            max_distance: 200.0,
            min_walkable_normal_y: 0.6,
            authoring: None,
            excluded_body: None,
        };

        // Without the exclusion, the sweep hits the player's own capsule —
        // NOT a NoHit.
        let unexcluded = spawn_collider_census_report(&world, base_probe);
        assert!(
            !unexcluded.iter().any(|line| line.contains("hit NOTHING")),
            "sanity check: with no exclusion the sweep must hit the \
             player's own capsule, or this test's geometry doesn't reproduce \
             the bug (got: {unexcluded:?})"
        );

        // With the player's own body excluded, nothing else is in the world,
        // so the re-sweep must report NoHit.
        let excluded = spawn_collider_census_report(
            &world,
            SpawnCensusProbe {
                excluded_body: Some(player_body),
                ..base_probe
            },
        );
        assert!(
            excluded.iter().any(|line| line.contains("hit NOTHING")),
            "excluding the player's own body must leave NOTHING for the \
             re-sweep to hit (#3965); got: {excluded:?}"
        );
    }

    /// Regression for #3967 (PHYS-D7-2026-09-06-03). A collider scaled 2×
    /// (the confirmed XSCL² scale-drift class, PHYS-D1-2026-09-06-01) must
    /// be DISTINGUISHABLE from a correctly-scaled one in the census render
    /// line: the pre-fix `y=[…] centre=…` triple was byte-identical for both,
    /// since it discarded the X/Z extents and never reported the owning
    /// placement's scale at all.
    #[test]
    fn census_reports_full_extent_and_scale_not_just_the_y_range() {
        let mut world = world();
        world.register::<RenderLayer>();
        let scaled = world.spawn();
        world.insert(scaled, RenderLayer::Clutter);
        // Authored half-extent 5 (a limb-sized prop); GlobalTransform scale
        // 2.0 — matching `ragdoll.rs`'s own `XSCL²` regression fixture,
        // which proved this same 2× drift class reaches the collider but
        // had no operator-facing surface that could see it (only a test).
        world.insert(scaled, Transform::new(Vec3::ZERO, Quat::IDENTITY, 2.0));
        world.insert(
            scaled,
            GlobalTransform::new(Vec3::new(0.0, 100.0, 0.0), Quat::IDENTITY, 2.0),
        );
        world.insert(
            scaled,
            CollisionShape::Cuboid {
                half_extents: Vec3::splat(5.0),
            },
        );
        world.insert(
            scaled,
            RigidBodyData {
                motion_type: MotionType::Static,
                ..Default::default()
            },
        );

        physics_sync_system(&world, 0.0);

        // The static-mesh collector takes this order. The census used to
        // close the reverse edge under BYRO_LOCK_ORDER_CHECK=1 (#7474).
        {
            let _globals = world.query::<GlobalTransform>().unwrap();
            let _layers = world.query::<RenderLayer>().unwrap();
        }

        let lines = spawn_collider_census_report(
            &world,
            SpawnCensusProbe {
                x: 0.0,
                y: 100.0,
                z: 0.0,
                radius: 32.0,
                capsule_half_height: 46.0,
                capsule_radius: 18.0,
                max_distance: 200.0,
                min_walkable_normal_y: 0.6,
                authoring: None,
                excluded_body: None,
            },
        );

        // A 2× scale on a half_extents=5 cuboid registers a 20 BU full
        // extent per axis (`placement_scale_reaches_the_registered_collider`
        // pins the same 2×10=20 half-extent one test up) — the census line
        // must report that, not just the Y range.
        assert!(
            lines
                .iter()
                .any(|line| line.contains("extent=[20, 20, 20]")),
            "the full 3-D extent must be reported, or an X/Z scale-drift \
             collider stays indistinguishable from a correct one (#3967); \
             got: {lines:?}"
        );
        assert!(
            lines.iter().any(|line| line.contains("layer=Clutter") && line.contains("scale=2.00")),
            "the owning placement's scale must be reported as the expected- \
             value reference (#3967); got: {lines:?}"
        );
    }

    // ── #8044 — the blocking pass moves the bone colliders for the sweeps ───

    /// A world with one registered bone (a 4 BU half-extent cuboid) at the origin, its collider in the query BVH.
    fn bone_world() -> (World, EntityId) {
        let mut world = world();
        let bone = spawn_bone(&mut world, true);
        physics_sync_system(&world, 0.0);
        world.resource_mut::<PhysicsWorld>().update_query_pipeline();
        (world, bone)
    }

    fn move_bone(world: &World, bone: EntityId, to: Vec3) {
        world
            .query_mut::<GlobalTransform>()
            .unwrap()
            .get_mut(bone)
            .unwrap()
            .translation = to;
    }

    /// Whether a ray cast down onto `at` (what the character sweeps and the support probe do) meets the bone.
    fn scene_queries_see_the_bone_at(world: &World, at: Vec3) -> bool {
        world
            .resource::<PhysicsWorld>()
            .cast_ray(at + Vec3::Y * 50.0, -Vec3::Y, 100.0, None)
            .is_some()
    }

    fn bone_body(world: &World, bone: EntityId) -> rapier3d::prelude::RigidBodyHandle {
        world.get::<RapierHandles>(bone).expect("registered bone").body
    }

    /// The defect: `push_kinematic` only sets a target Rapier applies at the step, so a sweep that runs before the
    /// step queries the bone where it stood last tick.
    #[test]
    fn a_plain_push_leaves_the_scene_queries_at_last_ticks_pose() {
        let (world, bone) = bone_world();
        let target = Vec3::new(100.0, 0.0, 0.0);
        move_bone(&world, bone, target);
        push_kinematic(&world);
        assert!(scene_queries_see_the_bone_at(&world, Vec3::ZERO));
        assert!(!scene_queries_see_the_bone_at(&world, target));
    }

    #[test]
    fn the_blocking_pass_moves_a_bone_collider_for_the_sweeps_before_the_step() {
        let (world, bone) = bone_world();
        let target = Vec3::new(100.0, 0.0, 0.0);
        assert!(scene_queries_see_the_bone_at(&world, Vec3::ZERO));
        assert!(!scene_queries_see_the_bone_at(&world, target));

        move_bone(&world, bone, target);
        assert_eq!(pose_blocking_colliders(&world), 1);
        assert!(scene_queries_see_the_bone_at(&world, target), "the sweep sees the bone at its sampled pose");
        assert!(!scene_queries_see_the_bone_at(&world, Vec3::ZERO), "and not where it stood last tick");
    }

    /// An idle bone is left read-only, like `push_kinematic` leaves it: posing it would flag it modified every tick.
    #[test]
    fn the_blocking_pass_leaves_an_idle_bone_alone() {
        let (world, _bone) = bone_world();
        assert_eq!(pose_blocking_colliders(&world), 0);
        assert!(scene_queries_see_the_bone_at(&world, Vec3::ZERO));
    }

    /// The step derives a keyframed bone's velocity from the pose it had last tick to the final pose. The blocking
    /// pass must not change that: `push_kinematic` puts the bone back first.
    #[test]
    fn the_blocking_pass_does_not_change_the_kinematic_velocity_the_step_derives() {
        let tick = |blocking: bool| {
            let (world, bone) = bone_world();
            move_bone(&world, bone, Vec3::new(30.0, 8.0, -12.0));
            if blocking {
                assert_eq!(pose_blocking_colliders(&world), 1);
            }
            physics_sync_system(&world, crate::world::PHYSICS_DT);
            let pw = world.resource::<PhysicsWorld>();
            let body = pw.bodies.get(bone_body(&world, bone)).expect("body");
            (body.position().translation, body.linvel())
        };
        let (plain_position, plain_velocity) = tick(false);
        let (posed_position, posed_velocity) = tick(true);
        assert!(plain_velocity.length() > 1.0, "the baseline bone moves: {plain_velocity:?}");
        assert_eq!(posed_position, plain_position, "the step lands the bone on the final pose either way");
        assert_eq!(posed_velocity, plain_velocity, "and derives the same velocity to get there");
    }

    /// `push_kinematic` returns a posed bone to its real pose before it targets the final one, and a second blocking
    /// pass in one tick restores before it poses, so neither keeps a posed pose as the "previous" one.
    #[test]
    fn the_push_restores_a_posed_bone_and_a_second_pass_keeps_the_true_previous_pose() {
        let (world, bone) = bone_world();
        let (first, second) = (Vec3::new(40.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 70.0));
        move_bone(&world, bone, first);
        assert_eq!(pose_blocking_colliders(&world), 1);
        move_bone(&world, bone, second);
        assert_eq!(pose_blocking_colliders(&world), 1);
        assert!(scene_queries_see_the_bone_at(&world, second));

        push_kinematic(&world);
        let pw = world.resource::<PhysicsWorld>();
        let body = pw.bodies.get(bone_body(&world, bone)).expect("body");
        assert_eq!(body.position().translation, Vec3::ZERO, "back at last tick's pose until the step");
        assert_eq!(body.next_position().translation, second, "targeting the final pose");
        drop(pw);
        assert!(scene_queries_see_the_bone_at(&world, Vec3::ZERO));
        assert!(!scene_queries_see_the_bone_at(&world, second));
    }

    /// #5161 — an insane target is refused. The blocking pass skips it without counting; the real push counts it, once.
    #[test]
    fn an_insane_target_is_counted_once_not_by_both_passes() {
        let (world, bone) = bone_world();
        move_bone(&world, bone, Vec3::new(3.0e11, 0.0, 0.0));
        assert_eq!(pose_blocking_colliders(&world), 0, "the insane pose is not posed");
        assert_eq!(world.resource::<PhysicsWorld>().keyframe_targets_refused_total(), 0);
        assert!(scene_queries_see_the_bone_at(&world, Vec3::ZERO), "the bone keeps its last accepted pose");

        push_kinematic(&world);
        assert_eq!(world.resource::<PhysicsWorld>().keyframe_targets_refused_total(), 1);
    }

}

#[cfg(test)]
mod tick_documentation_tests {
    /// Regression for #2880. The module doc is the authoritative description
    /// of the tick, and it said "four phases" while the live sequence has
    /// five — `apply_buoyancy` runs as phase 2.5, between the kinematic push
    /// and the step. That omission matters because the phase's *position* is
    /// the correctness property: forces must be applied before the step that
    /// integrates them, so a future reorder would be checked against a doc
    /// that never mentioned the constraint.
    ///
    /// Source-inspection check (same pattern as `character::regen`'s
    /// doc-drift regressions) tying the doc to the call it describes.
    #[test]
    fn module_doc_covers_the_buoyancy_phase_and_its_ordering() {
        let src = crate::source_scan::production_text(include_str!("sync.rs"));
        let doc: String = src
            .lines()
            .take_while(|line| line.starts_with("//!"))
            .collect::<Vec<_>>()
            .join("\n");

        assert!(
            src.contains("crate::water::apply_buoyancy(world,"),
            "fixture precondition: the buoyancy phase is still called here"
        );
        // An *enumerated* entry, not merely the word somewhere in the prose:
        // the pre-fix doc listed 1-4 and mentioned water nowhere, and a fix
        // that only added a passing mention would leave the phase absent
        // from the list a reorder is checked against.
        let enumerated = doc
            .lines()
            .any(|line| line.starts_with("//! 2.5.") && line.to_lowercase().contains("buoyancy"));
        assert!(
            enumerated,
            "the tick doc must enumerate the 2.5 buoyancy phase in its phase \
             list — it is a real phase with its own BYRO_PROFILE bracket, \
             not an implementation detail of phase 3 (#2880)"
        );
        assert!(
            doc.contains("before the step"),
            "the doc must state WHY 2.5 precedes phase 3 — the ordering is \
             the correctness property, and a doc that only lists the phase \
             would not catch a reorder (#2880)"
        );
    }

    /// Companion for #2880. The doc claimed the `PhysicsWorld` early-return
    /// was "the loose-NIF viewer opt-out". It is not: the shipping binary
    /// inserts the resource unconditionally, so the premise hid a live code
    /// path from review. Pin the corrected wording.
    #[test]
    fn module_doc_does_not_claim_a_loose_nif_physics_opt_out() {
        let src = include_str!("sync.rs");
        let doc: String = src
            .lines()
            .take_while(|line| line.starts_with("//!"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            doc.contains("not** a loose-NIF"),
            "the early-return covers test fixtures and embedders; the doc \
             must not re-describe it as a viewer opt-out the shipping \
             binary does not have (#2880)"
        );
    }

    /// Regression for #2881. Both `BYRO_PROFILE*` probes ran
    /// `std::env::var_os` on the per-tick path while the adjacent comment
    /// claimed "zero cost when the flag is unset" — which describes the
    /// branch, not the lookup (`var_os` takes the environ lock and allocates
    /// on a hit regardless). Pin them to a once-per-process read.
    #[test]
    fn profile_flags_are_read_once_per_process_not_per_tick() {
        let src = include_str!("sync.rs");
        let system_start = src
            .find("pub fn physics_sync_system")
            .expect("the tick system is still here");
        let system_end = src[system_start..]
            .find("\n}\n")
            .expect("system body is delimited")
            + system_start;
        let system_body = &src[system_start..system_end];
        assert!(
            !system_body.contains("env::var"),
            "physics_sync_system must not probe the environment per tick — \
             hoist the flag into a cached `EnvFlag` like `PROFILE_PHASES` \
             (#2881)"
        );
    }

    /// The cache behind both flags, run: the first lookup reads the environment,
    /// a change afterwards is not seen, and a fresh flag reads it again. Replaces
    /// a search of the accessors' source for `OnceLock` (#6689).
    #[test]
    fn an_env_flag_is_read_once_and_then_cached() {
        const VAR: &str = "BYRO_TEST_ENV_FLAG_ONCE_6689";
        let flag = super::EnvFlag::new(VAR);
        assert!(
            !flag.get_with(|name| {
                assert_eq!(name, VAR, "the lookup is handed the variable the flag names");
                false
            }),
            "unset reads as false"
        );
        assert!(
            !flag.get_with(|_| unreachable!("a cached flag must not look the variable up again (#2881)")),
            "a flag that flipped mid-session must not be seen: the lookup is cached (#2881)"
        );
        assert!(
            super::EnvFlag::new(VAR).get_with(|_| true),
            "a fresh flag reads the variable it names"
        );
    }

    /// #7014 — each profile flag reads its own variable. The two are different
    /// variables, one a prefix of the other: a flag that named the other's would
    /// make `BYRO_PROFILE_FALLERS` inert or tie it to `BYRO_PROFILE`. The name and
    /// the cache are one `EnvFlag`, so the name a flag carries is the one it reads.
    #[test]
    fn each_profile_flag_reads_its_own_variable() {
        assert_eq!(super::PROFILE_PHASES.name, "BYRO_PROFILE");
        assert_eq!(super::PROFILE_FALLERS.name, "BYRO_PROFILE_FALLERS");
        assert!(!std::ptr::eq(&super::PROFILE_PHASES.cell, &super::PROFILE_FALLERS.cell));
    }

    /// #4997 — `register_newcomers` converts shapes across the rayon pool
    /// (ad1d53a11). That section is deadlock-free only while the closure
    /// touches no `World` and the calling thread holds no guard while it
    /// waits in `collect`: a pool thread blocking on a lock the caller holds
    /// is invisible to the lock-order detector (it records per-thread
    /// orders, not cross-thread waits), and rayon may run other jobs on the
    /// waiting thread. Pin the shape: `ContactConfig` copied out before the
    /// parallel map, no `world` inside it, `PhysicsWorld` taken after it.
    #[test]
    fn register_newcomers_parallel_section_holds_no_world_guard() {
        let src = include_str!("sync.rs");
        let production = crate::source_scan::production_text(src);
        let start = production
            .find("fn register_newcomers(")
            .expect("register_newcomers exists");
        let body = &production[start..];
        let body = &body[..body.find("\n}\n").expect("register_newcomers closes")];

        let cfg = body
            .find("try_resource::<ContactConfig>()")
            .expect("ContactConfig is snapshotted once per batch");
        let par = body
            .find(".into_par_iter()")
            .expect("shape conversion runs on the rayon pool");
        let collect = par
            + body[par..]
                .find(".collect();")
                .expect("the parallel map is collected");
        let physics = body
            .find("world.resource_mut::<PhysicsWorld>()")
            .expect("registration takes the PhysicsWorld write");
        assert!(
            cfg < par && body[cfg..par].contains(".map(|r| *r)"),
            "ContactConfig must be copied out (guard released) before the parallel map (#4997)"
        );
        let section = &body[par..collect];
        for forbidden in ["world", "resource", "query", ".get::<", "lock()"] {
            assert!(
                !section.contains(forbidden),
                "register_newcomers' rayon closure mentions `{forbidden}` — pool threads \
                 must not acquire ECS locks the caller may hold (#4997)"
            );
        }
        assert!(
            collect < physics,
            "the PhysicsWorld write must be taken after the parallel conversion is \
             collected, never held across it (#4997)"
        );
    }

    /// #3266 / #7474: both diagnostic paths stage owned FormIds before
    /// acquiring FormIdPool to resolve them.
    #[test]
    fn physics_diagnostics_resolve_forms_after_storage_guards_drop() {
        let src = include_str!("sync.rs");
        for (start_needle, end_needle) in [
            ("fn dump_awake_fallers(", "\n/// Number of nearby colliders"),
            ("pub fn spawn_collider_census_report(", "\n// ── Phase 1"),
        ] {
            let start = src.find(start_needle).expect("diagnostic function exists");
            let end = src[start..]
                .find(end_needle)
                .map(|off| start + off)
                .expect("diagnostic function has a stable following item");
            let body = &src[start..end];
            let source = body
                .find("diagnostic_source_form(world, e)")
                .expect("diagnostic stages the owned form ID");
            let pool = body
                .find("world.try_resource::<FormIdPool>()")
                .expect("diagnostic resolves runtime form IDs");
            assert!(
                source < pool,
                "{start_needle} must copy out form IDs before acquiring FormIdPool"
            );
            for component in ["RenderLayer", "GlobalTransform", "FormIdComponent", "PhysicsSourceForm"] {
                assert!(
                    !body.contains(&format!("query::<{component}>")),
                    "{start_needle} must read {component} per row without keeping a query guard"
                );
            }
            assert_eq!(
                body.matches("world.try_resource::<FormIdPool>()").count(),
                1,
                "{start_needle} must resolve the staged forms through one pool snapshot"
            );
        }
    }
}
