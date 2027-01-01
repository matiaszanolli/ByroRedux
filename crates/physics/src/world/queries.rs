//! `PhysicsWorld` queries and character motion (TD1-2026-10-05-01 / #5311).
//!
//! Split from `world.rs`: `cast_ray*`, `cast_ray_corridor`,
//! `line_of_sight_blocked`, the capsule probes, `colliders_near_xz`,
//! `static_colliders_aabb`, and `move_character`, plus the
//! `CharacterMove*` parameter/result types they own.

use rapier3d::prelude::*;

use super::{BodyMotion, NearbyCollider, PhysicsRayHit, PhysicsWorld, solid_probe_filter};

/// Result of a [`PhysicsWorld::move_character`] step. Mirrors Rapier's
/// `EffectiveCharacterMovement` but with engine-side types so callers
/// don't pull in `rapier3d::prelude::*`. See M28.5.
#[derive(Debug, Clone, Copy)]
pub struct CharacterMoveResult {
    /// Effective translation in engine world-space (Y-up). Apply this
    /// to the character body's Transform + queue as the kinematic
    /// next-translation.
    pub translation: byroredux_core::math::Vec3,
    /// Whether the character ended the step touching the ground.
    /// Read by the controller system to gate jump triggers + zero
    /// vertical velocity on landing.
    pub grounded: bool,
    /// Whether the character is currently sliding down a steep slope
    /// (slope > `max_slope_climb_deg`). Not consumed today; surfaced
    /// for future stamina / damage hooks.
    pub is_sliding_down_slope: bool,
}

/// A hit reported by Rapier during the character's movement sweep.
#[derive(Debug, Clone, Copy)]
pub struct CharacterSweepHit {
    pub collider: (u32, u32),
    pub body: Option<RigidBodyHandle>,
    pub shape: &'static str,
    pub actor_bone: bool,
    pub dynamic: bool,
    pub collider_position: byroredux_core::math::Vec3,
    pub collider_rotation: byroredux_core::math::Quat,
    pub normal: byroredux_core::math::Vec3,
    pub distance: f32,
}

/// Movement-step parameters for [`PhysicsWorld::move_character`]. Pure
/// data so the engine-side controller stays decoupled from
/// `rapier3d::control::KinematicCharacterController` field layout.
#[derive(Debug, Clone, Copy)]
pub struct CharacterMoveParams {
    /// Capsule half-height (Y-axis), excludes caps. BU.
    pub capsule_half_height: f32,
    /// Capsule radius. BU.
    pub capsule_radius: f32,
    /// Current body position in engine world-space (Y-up).
    pub position: byroredux_core::math::Vec3,
    /// Desired translation for this step (engine world-space).
    /// Caller is responsible for combining horizontal motion with
    /// gravity-integrated vertical motion into a single vector.
    pub desired_translation: byroredux_core::math::Vec3,
    /// Time-step (seconds) for ground-detection friction.
    pub dt: f32,
    /// Max climbable slope, degrees. KCC default 50°.
    pub max_slope_climb_deg: f32,
    /// Auto-step max height, BU. KCC default 32 BU (~46 cm — covers
    /// canonical Bethesda stairs).
    pub step_height: f32,
    /// Auto-step minimum platform width (tread depth). BU. Rapier only
    /// steps up when the surface above the obstacle is at least this
    /// wide. Smaller = more permissive. 8 BU handles FNV doorsteps
    /// whose treads are often 8-16 BU deep; using capsule_radius here
    /// blocks autostep on narrow thresholds.
    pub step_min_width: f32,
    /// Ground-snap distance, BU. Holds the character on terrain
    /// rolls without per-step bouncing.
    pub snap_to_ground: f32,
    /// Optional rapier collider handle to exclude from the
    /// shapecast — pass the character's own collider here so the
    /// KCC doesn't self-hit.
    pub exclude_collider: Option<rapier3d::prelude::ColliderHandle>,
    /// Optional interaction-group mask for the shapecast. `None` keeps the
    /// default (collide with everything not excluded otherwise). M42.10 —
    /// NPC locomotion passes [`actor_move_interaction_groups`] here: like
    /// the `cast_ray_down` self-hit problem (#2873), each bone is a
    /// separate body, so a single `exclude_collider` can never cover the
    /// walker's own bones — they all carry [`ACTOR_BONE_GROUP`] and the
    /// group is masked wholesale, which masks EVERY actor's bones (NPCs
    /// ghost through NPCs; #4690). Dynamics stay included in the sweep,
    /// but `move_character` applies no collision impulses to them: a
    /// walker is blocked by clutter it cannot push or step over.
    pub filter_groups: Option<rapier3d::prelude::InteractionGroups>,
    /// `KinematicCharacterController.offset` distance in BU. Sourced
    /// from `ContactConfig::kcc_offset_bu` by the controller system;
    /// surfaced as a param so `move_character` stays pure (no resource
    /// lookups on PhysicsWorld). Wider keeps the capsule from grazing
    /// TriMesh edges; narrower lets the player fit tighter clearances.
    pub kcc_offset_bu: f32,
}

impl PhysicsWorld {
    /// #5743 — downward reach the Wave-4 footstep consumer passes, started
    /// at the walker's capsule *centre*: comfortably past the player
    /// capsule's centre height (`capsule_y(46.0, 18.0)` → 64 BU above the
    /// feet) so the ray reaches the floor. A taller capsule or a different
    /// kinematic origin silently reads `None` and takes the default sound;
    /// `footstep_probe_reach_clears_the_player_capsule_centre` pins the
    /// margin. (`byroredux/src/systems/audio.rs` is the production caller.)
    pub const FOOTSTEP_SURFACE_PROBE_REACH: f32 = 128.0;

    /// A scene-query view over the broad phase's BVH, restricted by
    /// `filter`. Since rapier 0.27 the query pipeline is this borrowed view,
    /// not a separately-maintained tree: it sees exactly the colliders the
    /// broad phase indexes — everything as of the last step, plus whatever
    /// [`Self::update_query_pipeline`] / the queued-leaf refresh inserted
    /// since.
    pub fn queries<'a>(&'a self, filter: QueryFilter<'a>) -> QueryPipeline<'a> {
        self.broad_phase.as_query_pipeline(
            self.narrow_phase.query_dispatcher(),
            &self.bodies,
            &self.colliders,
            filter,
        )
    }

    /// Bring scene queries up to date with the whole `ColliderSet`.
    ///
    /// `pipeline.step()` maintains the query BVH as a side-effect of each
    /// physics tick, but newly-inserted colliders are invisible to
    /// `cast_ray` / `intersect_shape` / etc. until the next step runs. M28.5
    /// character spawn needs to ray-cast the floor BEFORE the first physics
    /// tick (the spawn position depends on the result), so this is called
    /// explicitly after newcomer registration.
    ///
    /// Inserts (or refreshes) every enabled collider's leaf through
    /// `BroadPhaseBvh::set_aabb`, which leaves an unchanged leaf alone, so it
    /// is correct after any mutation — including tests that insert colliders
    /// straight into the set. Per-frame registration uses the targeted
    /// [`Self::queue_query_refresh`] instead.
    pub fn update_query_pipeline(&mut self) {
        let handles: Vec<ColliderHandle> = self.colliders.iter_enabled().map(|(h, _)| h).collect();
        for handle in handles {
            self.set_query_leaf(handle);
        }
        self.pending_query_leaves.clear();
    }

    /// Queue freshly-inserted colliders for the scene-query BVH. The next
    /// pipeline step inserts them as part of its broad-phase update; a frame
    /// that steps nothing inserts exactly these at the end of
    /// [`Self::step`] (#2864: registration never pays for the whole set).
    pub fn queue_query_refresh(&mut self, colliders: impl IntoIterator<Item = ColliderHandle>) {
        self.pending_query_leaves.extend(colliders);
    }

    /// Insert the queued leaves (see [`Self::queue_query_refresh`]).
    pub(super) fn insert_pending_query_leaves(&mut self) {
        let pending = std::mem::take(&mut self.pending_query_leaves);
        for &handle in &pending {
            self.set_query_leaf(handle);
        }
        // Hand the allocation back for the next streaming frame.
        self.pending_query_leaves = pending;
        self.pending_query_leaves.clear();
    }

    /// Write one collider's current AABB into the broad phase's BVH, the
    /// same AABB the step's own broad-phase update would compute. A removed,
    /// disabled or non-finite collider is skipped: the BVH must never hold a
    /// NaN leaf, and rapier drops removed/disabled leaves at its next update.
    pub(super) fn set_query_leaf(&mut self, handle: ColliderHandle) {
        let Some(collider) = self.colliders.get(handle) else {
            return;
        };
        if !collider.is_enabled() {
            return;
        }
        let aabb = collider.compute_broad_phase_aabb(&self.integration_parameters, &self.bodies);
        if aabb.mins.is_finite() && aabb.maxs.is_finite() {
            self.broad_phase
                .set_aabb(&self.integration_parameters, handle, aabb);
        }
    }

    /// Cast a downward ray from `origin` and return the Y-coordinate
    /// of the first solid hit (the highest solid surface below the
    /// ray's start point), if any. Used by M28.5 character spawn to
    /// place the body on the actual floor rather than at
    /// `aabb.max.y + N` which lands on the building's exterior roof
    /// — that roof has structural gaps the KCC can slip through.
    ///
    /// Ranges over fixed (static) colliders only. `max_distance` is
    /// in BU; pass the AABB height + slack.
    ///
    /// **Caller must have called [`update_query_pipeline`](Self::update_query_pipeline)**
    /// (or stepped) since the last collider insertion, otherwise the BVH
    /// lacks those colliders and the ray reports no hit on them.
    ///
    /// Returns the world-space Y of the hit; the caller adds capsule
    /// `half_height + offset` to place the capsule centre above the
    /// surface.
    ///
    /// `excluded_body` must be passed whenever the origin can lie inside a
    /// body — the player capsule, or an actor's own keyframed ragdoll bones.
    /// `exclude_dynamic()` does NOT cover those: both are
    /// `KinematicPositionBased`, and with `solid = true` rapier returns an
    /// impact at `toi = 0` for a ray starting inside a shape, which always
    /// wins the closest-hit search. The parameter is deliberately mandatory
    /// (rather than a defaulted sibling method) so every call site has to
    /// decide — a silent self-hit is invisible, since the returned
    /// `origin.y` is exactly what most callers use as their fallback (#2859).
    ///
    /// A live actor's keyframed ragdoll bones need no handle here: they carry
    /// [`ACTOR_BONE_GROUP`] and are masked out wholesale by
    /// [`ground_probe_groups`] (#2873). That matters because each bone is a
    /// separate body — `excluded_body` could never cover all ~18 of them.
    pub fn cast_ray_down(
        &self,
        origin: byroredux_core::math::Vec3,
        max_distance: f32,
        excluded_body: Option<rapier3d::prelude::RigidBodyHandle>,
    ) -> Option<f32> {
        use rapier3d::prelude::*;
        let ray = Ray::new(origin, Vector::NEG_Y);
        // Restrict to fixed, non-sensor geometry — we don't want to spawn the
        // player standing on a dropped barrel, nor on a non-collidable marker
        // (#3116). See `solid_probe_filter`.
        let mut filter = solid_probe_filter();
        if let Some(body) = excluded_body {
            filter = filter.exclude_rigid_body(body);
        }
        self.queries(filter)
            .cast_ray(&ray, max_distance, /* solid = */ true)
            .map(|(_handle, toi)| origin.y - toi)
    }

    /// Surface material of the solid ground below `origin`, read from the
    /// hit collider's Havok material u32 (packed into its user-data at
    /// registration — see [`RigidBodyData::surface_material`]). Same
    /// fixed/non-sensor filter and query-pipeline refresh contract as
    /// [`Self::cast_ray_down`]. `None` when nothing solid is in range;
    /// the consumer falls back to its default sound. The Wave-4
    /// surface-aware footstep consumer calls this at footstep cadence
    /// (~2–4 Hz per walker), never per frame.
    ///
    /// `excluded_body` carries the same mandatory-decision contract as
    /// [`Self::cast_ray_down`]'s (#2859): a footstep's origin is the
    /// walker's `GlobalTransform`, i.e. the CENTRE of its own
    /// `KinematicPositionBased` capsule, and a solid ray starting inside a
    /// shape reports an impact at `toi = 0` on it. `solid_probe_filter`
    /// excludes dynamics, sensors and actor bones but not that capsule, so
    /// without the exclusion every player footstep read the capsule's own
    /// material (0 = STONE) instead of the floor's (#5545).
    pub fn surface_material_under(
        &self,
        origin: byroredux_core::math::Vec3,
        max_distance: f32,
        excluded_body: Option<rapier3d::prelude::RigidBodyHandle>,
    ) -> Option<u32> {
        use rapier3d::prelude::*;
        let ray = Ray::new(origin, Vector::NEG_Y);
        let mut filter = solid_probe_filter();
        if let Some(body) = excluded_body {
            filter = filter.exclude_rigid_body(body);
        }
        let (collider, _toi) = self
            .queries(filter)
            .cast_ray(&ray, max_distance, /* solid = */ true)?;
        Some(self.colliders.get(collider)?.user_data as u32)
    }

    /// Cast a normalized gameplay ray against solid colliders.
    ///
    /// Sensors are excluded because trigger volumes do not obstruct sight.
    /// `excluded_body` is normally the player capsule: a camera ray can begin
    /// inside that body, which would otherwise return an immediate self-hit.
    /// The query pipeline must have been refreshed after collider insertion,
    /// matching [`cast_ray_down`](Self::cast_ray_down)'s contract.
    pub fn cast_ray(
        &self,
        origin: byroredux_core::math::Vec3,
        direction: byroredux_core::math::Vec3,
        max_distance: f32,
        excluded_body: Option<rapier3d::prelude::RigidBodyHandle>,
    ) -> Option<PhysicsRayHit> {
        if max_distance <= 0.0 || !max_distance.is_finite() {
            return None;
        }
        let direction = direction.normalize_or_zero();
        if direction.length_squared() == 0.0 {
            return None;
        }

        let ray = Ray::new(origin, direction);
        let mut filter = QueryFilter::default().exclude_sensors();
        if let Some(body) = excluded_body {
            filter = filter.exclude_rigid_body(body);
        }
        self.queries(filter)
            .cast_ray(&ray, max_distance, /* solid = */ true)
            .map(|(collider, distance)| PhysicsRayHit {
                body: self.colliders.get(collider).and_then(|hit| hit.parent()),
                distance,
            })
    }

    /// #5160 — a swept melee corridor: the same query surface as
    /// [`cast_ray`] (query pipeline, sensors excluded, optional own-body
    /// exclusion), but the ray is widened to a ball of `corridor_radius`
    /// because a swing sweeps a volume, not a line.
    ///
    /// Authored actor bone colliders are small boxes — measured 16-18 BU on
    /// FNV humanoids — so a zero-width ray can thread the gaps between them
    /// even with the aim centred on the actor: observed as a guaranteed
    /// `melee swing missed` from a textbook approach pose (p2-melee-core on
    /// `GSSettlercm`, 2026-10-01, where a 1.6° pitch difference decided
    /// hit vs thread-the-gap). Damage is actor-level, so the corridor is
    /// the honest target volume; per-bone fidelity is unaffected — the
    /// corridor still resolves through the actor's own bone colliders.
    pub fn cast_ray_corridor(
        &self,
        origin: byroredux_core::math::Vec3,
        direction: byroredux_core::math::Vec3,
        max_distance: f32,
        corridor_radius: f32,
        excluded_body: Option<rapier3d::prelude::RigidBodyHandle>,
    ) -> Option<PhysicsRayHit> {
        let mut filter = QueryFilter::default().exclude_sensors();
        if let Some(body) = excluded_body {
            filter = filter.exclude_rigid_body(body);
        }
        self.cast_ray_corridor_filtered(origin, direction, max_distance, corridor_radius, filter)
    }

    /// [`Self::cast_ray_corridor`] over parented bodies accepted by `allow` (a
    /// projectile sweeps solid geometry with a thin ray and actors with a wider
    /// corridor: a corridor as wide as a bone box would start inside the wall a
    /// launcher is mounted in). Parentless colliders remain eligible because no
    /// body handle exists for `allow` to reject.
    pub fn cast_ray_corridor_where(
        &self,
        origin: byroredux_core::math::Vec3,
        direction: byroredux_core::math::Vec3,
        max_distance: f32,
        corridor_radius: f32,
        allow: &dyn Fn(rapier3d::prelude::RigidBodyHandle) -> bool,
    ) -> Option<PhysicsRayHit> {
        let include = |_: ColliderHandle, collider: &Collider| {
            collider.parent().is_none_or(allow)
        };
        let filter = QueryFilter::default().exclude_sensors().predicate(&include);
        self.cast_ray_corridor_filtered(origin, direction, max_distance, corridor_radius, filter)
    }

    fn cast_ray_corridor_filtered(
        &self,
        origin: byroredux_core::math::Vec3,
        direction: byroredux_core::math::Vec3,
        max_distance: f32,
        corridor_radius: f32,
        filter: QueryFilter<'_>,
    ) -> Option<PhysicsRayHit> {
        if max_distance <= 0.0 || !max_distance.is_finite() {
            return None;
        }
        let direction = direction.normalize_or_zero();
        if direction.length_squared() == 0.0 {
            return None;
        }

        let queries = self.queries(filter);
        if corridor_radius <= 0.0 {
            let ray = Ray::new(origin, direction);
            return queries
                .cast_ray(&ray, max_distance, true)
                .map(|(collider, distance)| PhysicsRayHit {
                    body: self.colliders.get(collider).and_then(|hit| hit.parent()),
                    distance,
                });
        }

        use rapier3d::parry::query::ShapeCastOptions;
        let shape = Ball::new(corridor_radius);
        let pos = Pose::from_translation(origin);
        queries
            .cast_shape(
                &pos,
                direction,
                &shape,
                ShapeCastOptions {
                    target_distance: 0.0,
                    stop_at_penetration: false,
                    max_time_of_impact: max_distance,
                    compute_impact_geometry_on_penetration: false,
                },
            )
            .map(|(collider, hit)| PhysicsRayHit {
                body: self.colliders.get(collider).and_then(|hit| hit.parent()),
                distance: hit.time_of_impact,
            })
    }

    /// #4414 — does solid world geometry block the straight line `from → to`?
    ///
    /// The sight test ambient faction hostility gates an attack on. Uses the
    /// same [`solid_probe_filter`] as every solid-world probe: fixed,
    /// non-sensor geometry with every actor's bones masked, so neither the
    /// two actors nor a bystander between them occlude — walls, floors and
    /// fixed props do. `excluded_body` is the player capsule, a kinematic
    /// body `exclude_dynamic` does not cover, which a ray aimed at the
    /// player would otherwise always hit. Same **caller must have called
    /// [`update_query_pipeline`](Self::update_query_pipeline)** contract as
    /// the other probes.
    pub fn line_of_sight_blocked(
        &self,
        from: byroredux_core::math::Vec3,
        to: byroredux_core::math::Vec3,
        excluded_body: Option<rapier3d::prelude::RigidBodyHandle>,
    ) -> bool {
        let delta = to - from;
        let distance = delta.length();
        if distance <= 0.0 || !distance.is_finite() {
            return false;
        }
        self.solid_ray_distance(from, delta / distance, distance, excluded_body).is_some()
    }

    /// The distance along the unit vector `direction` from `from` to the first solid world geometry within
    /// `max_distance`, `None` when nothing is that close. What counts as solid, `excluded_body` and the
    /// [`update_query_pipeline`](Self::update_query_pipeline) contract are
    /// [`line_of_sight_blocked`](Self::line_of_sight_blocked)'s.
    pub fn solid_ray_distance(
        &self,
        from: byroredux_core::math::Vec3,
        direction: byroredux_core::math::Vec3,
        max_distance: f32,
        excluded_body: Option<rapier3d::prelude::RigidBodyHandle>,
    ) -> Option<f32> {
        let ray = Ray::new(from, direction);
        let mut filter = solid_probe_filter();
        if let Some(body) = excluded_body {
            filter = filter.exclude_rigid_body(body);
        }
        self.queries(filter)
            .cast_ray(&ray, max_distance, /* solid = */ true)
            .map(|(_, distance)| distance)
    }

    /// Whether the first solid thing on the segment `from`→`to` is a **movable** (dynamic) body: a barrel,
    /// a crate, a dropped weapon. This is the "movable object" a UseWeapon package's Hold Fire When
    /// Blocked yields to (GECK, AIP-UW-003). A wall or fixed prop in the way is not a movable blocker,
    /// and neither is a kinematic body such as an actor, so the answer differs from
    /// [`line_of_sight_blocked`](Self::line_of_sight_blocked) on both counts. `excluded_bodies` are every
    /// body of the shooter and the target, whose own colliders must not count: a ragdolled actor is many
    /// dynamic bodies, so the caller passes all of them, not one handle per actor (#7013). Same **caller must have called
    /// [`update_query_pipeline`](Self::update_query_pipeline)** contract as the other probes.
    pub fn movable_body_blocks_line(
        &self,
        from: byroredux_core::math::Vec3,
        to: byroredux_core::math::Vec3,
        excluded_bodies: &[rapier3d::prelude::RigidBodyHandle],
    ) -> bool {
        let delta = to - from;
        let distance = delta.length();
        if distance <= 0.0 || !distance.is_finite() {
            return false;
        }
        let ray = Ray::new(from, delta / distance);
        let skip = |_: ColliderHandle, collider: &Collider| {
            !collider
                .parent()
                .is_some_and(|body| excluded_bodies.contains(&body))
        };
        let filter = QueryFilter::default().exclude_sensors().predicate(&skip);
        self.queries(filter)
            .cast_ray(&ray, distance, /* solid = */ true)
            .and_then(|(collider, _)| self.colliders.get(collider)?.parent())
            .and_then(|body| self.bodies.get(body))
            .is_some_and(|body| body.is_dynamic())
    }

    /// Like [`cast_ray_down`](Self::cast_ray_down), but sweeps a capsule of
    /// the given dimensions instead of a zero-width ray. A bare ray can pass
    /// clean through a gap beside a sloped or narrow piece of architecture
    /// that a real capsule of nonzero radius would still clip — #2013 traced
    /// exactly this gap: the M28.5 door-spawn nudge picks an XZ a fixed
    /// distance into the room, and a ray straight down from that single
    /// point can miss the actual walkable floor a capsule spawned there
    /// would rest on (or, conversely, clip a sloped decoration a bare ray
    /// slips past — either way the ray and the KCC's own shape disagree).
    ///
    /// Returns the world-space Y of the surface a capsule of this size would
    /// rest on (equivalent contract to `cast_ray_down`: the caller still adds
    /// `half_height + radius + offset` to place the capsule centre above it).
    ///
    /// Same **caller must have called [`update_query_pipeline`]** and
    /// fixed-bodies-only caveats as `cast_ray_down`.
    ///
    /// **No walkable-normal screen.** As of #3971 this form has no production
    /// caller left: the spawn ladder, the door-arrival ladder and `phys.census`
    /// use [`cast_capsule_down_onto_walkable_surface`] (#2193), and the
    /// character controller's per-frame ground probe moved to
    /// [`cast_capsule_down_surface_and_normal`] so it can screen the half of
    /// its answer that feeds `is_grounded` while keeping the raw hit for its
    /// anti-drift correction. A new floor probe almost certainly wants one of
    /// those two rather than this.
    ///
    /// [`cast_capsule_down_onto_walkable_surface`]: Self::cast_capsule_down_onto_walkable_surface
    /// [`cast_capsule_down_surface_and_normal`]: Self::cast_capsule_down_surface_and_normal
    pub fn cast_capsule_down(
        &self,
        origin: byroredux_core::math::Vec3,
        capsule_half_height: f32,
        capsule_radius: f32,
        max_distance: f32,
        excluded_body: Option<rapier3d::prelude::RigidBodyHandle>,
    ) -> Option<f32> {
        self.cast_capsule_down_surface_and_normal(
            origin,
            capsule_half_height,
            capsule_radius,
            max_distance,
            excluded_body,
        )
        .map(|(surface_y, _)| surface_y)
    }

    /// Capsule floor probe that rejects walls and other non-walkable hits.
    ///
    /// A vertical capsule sweep can hit nearby door frames or shell walls
    /// before its bottom reaches the floor. Those hits have a near-horizontal
    /// normal and must not be used as a character spawn surface (#2193).
    /// Normal orientation is deliberately ignored: legacy Havok architecture
    /// can be consistently inward-wound, but its geometric slope is still a
    /// valid basis for deciding whether a surface is walkable.
    pub fn cast_capsule_down_onto_walkable_surface(
        &self,
        origin: byroredux_core::math::Vec3,
        capsule_half_height: f32,
        capsule_radius: f32,
        max_distance: f32,
        min_walkable_normal_y: f32,
        excluded_body: Option<rapier3d::prelude::RigidBodyHandle>,
    ) -> Option<f32> {
        self.cast_capsule_down_surface_and_normal(
            origin,
            capsule_half_height,
            capsule_radius,
            max_distance,
            excluded_body,
        )
        .and_then(|(surface_y, normal_y)| {
            (normal_y.abs() >= min_walkable_normal_y.clamp(0.0, 1.0)).then_some(surface_y)
        })
    }

    /// The unfiltered form of [`cast_capsule_down_onto_walkable_surface`]:
    /// returns `(surface_y, normal1.y)` for the first hit, walkable or not.
    ///
    /// Public because the walkable wrapper collapses two very different
    /// outcomes into `None` — "the swept capsule hit nothing" and "it hit
    /// something whose slope failed the walkable test" — and a spawn that
    /// misses every rung needs to tell those apart. Re-running the probe
    /// through this entry point on the failure path is what lets
    /// `dump_spawn_collider_census` report *"unfiltered sweep hit y=… with
    /// normal_y=… → REJECTED as non-walkable"* instead of mis-attributing a
    /// 60° ramp to a transform-composition bug (#2874).
    ///
    /// [`cast_capsule_down_onto_walkable_surface`]: Self::cast_capsule_down_onto_walkable_surface
    pub fn cast_capsule_down_surface_and_normal(
        &self,
        origin: byroredux_core::math::Vec3,
        capsule_half_height: f32,
        capsule_radius: f32,
        max_distance: f32,
        excluded_body: Option<rapier3d::prelude::RigidBodyHandle>,
    ) -> Option<(f32, f32)> {
        use rapier3d::parry::query::ShapeCastOptions;
        use rapier3d::prelude::*;
        let shape = character_capsule(capsule_half_height, capsule_radius);
        let pos = Pose::from_translation(origin);
        let mut filter = solid_probe_filter();
        if let Some(body) = excluded_body {
            filter = filter.exclude_rigid_body(body);
        }
        self.queries(filter)
            .cast_shape(
                &pos,
                Vector::NEG_Y,
                &shape,
                ShapeCastOptions {
                    target_distance: 0.0,
                    stop_at_penetration: false,
                    max_time_of_impact: max_distance,
                    compute_impact_geometry_on_penetration: true,
                },
            )
            .map(|(_handle, hit)| {
                (
                    origin.y - hit.time_of_impact - capsule_half_height - capsule_radius,
                    hit.normal1.y,
                )
            })
    }

    /// Test the final capsule placement, not just the supporting floor.
    /// Downward casts with `stop_at_penetration=false` can find floor while
    /// already inside a door. Use the same solid-world filter as floor probes
    /// (including kinematic architecture, excluding sensors and actor bones).
    /// The query pipeline must be current, as for the floor probes.
    pub fn capsule_overlaps_solid(
        &self,
        center: byroredux_core::math::Vec3,
        half_height: f32,
        radius: f32,
        excluded_body: Option<RigidBodyHandle>,
    ) -> bool {
        let shape = character_capsule(half_height, radius);
        let pos = Pose::from_translation(center);
        let mut filter = solid_probe_filter();
        if let Some(body) = excluded_body {
            filter = filter.exclude_rigid_body(body);
        }
        let queries = self.queries(filter);
        queries.intersect_shape(pos, &shape).next().is_some()
    }

    /// Prepare a sweep out of solids intersecting the capsule's narrow central
    /// column. Returns `None` if the column is clear. Otherwise the probe takes
    /// a destination center and tests the full capsule against all other solids.
    /// The caller still has to check that the destination clears the originals.
    pub fn capsule_escape_probe(
        &self,
        center: byroredux_core::math::Vec3,
        half_height: f32,
        radius: f32,
        column_radius: f32,
    ) -> Option<impl Fn(byroredux_core::math::Vec3) -> bool + '_> {
        use rapier3d::parry::query::ShapeCastOptions;

        let pos = Pose::from_translation(center);
        let column = character_capsule(half_height + radius - column_radius, column_radius);
        let embedded: Vec<_> = self
            .queries(solid_probe_filter())
            .intersect_shape(pos, &column)
            .map(|(handle, _)| handle)
            .collect();
        if embedded.is_empty() {
            return None;
        }

        let shape = character_capsule(half_height, radius);
        Some(move |destination| {
            let other = |handle: ColliderHandle, _: &Collider| !embedded.contains(&handle);
            self.queries(solid_probe_filter().predicate(&other))
                .cast_shape(
                    &pos,
                    destination - center,
                    &shape,
                    ShapeCastOptions {
                        max_time_of_impact: 1.0,
                        // An obstacle touching only the shell still blocks motion
                        // into it, but the capsule can move away from it.
                        stop_at_penetration: false,
                        ..Default::default()
                    },
                )
                .is_none()
        })
    }

    /// The bodies whose solid colliders overlap any collider of `body` and pass
    /// `include` (sensors and `body` itself excluded), each once. The predicate
    /// runs before shape intersection, so callers can avoid narrow-phase work for
    /// irrelevant bodies. A shape-overlap query, so it finds a fixed or kinematic
    /// body's touching neighbours, which the narrow phase does not pair by
    /// default. The query pipeline must be current, as for the floor probes.
    pub fn bodies_overlapping_body_where(
        &self,
        body: RigidBodyHandle,
        include: &dyn Fn(RigidBodyHandle) -> bool,
    ) -> Vec<RigidBodyHandle> {
        let Some(rb) = self.bodies.get(body) else {
            return Vec::new();
        };
        let mut found: Vec<RigidBodyHandle> = Vec::new();
        for &collider in rb.colliders() {
            let Some(collider) = self.colliders.get(collider) else {
                continue;
            };
            if collider.is_sensor() {
                continue;
            }
            let predicate = |_: ColliderHandle, other: &Collider| {
                other.parent().is_some_and(include)
            };
            let filter = QueryFilter::default()
                .exclude_sensors()
                .exclude_rigid_body(body)
                .predicate(&predicate);
            let queries = self.queries(filter);
            for (_handle, other) in queries.intersect_shape(*collider.position(), collider.shape()) {
                if let Some(parent) = other.parent()
                    && !found.contains(&parent) {
                        found.push(parent);
                    }
            }
        }
        found
    }

    /// `body`'s world velocity and position, and its motion type as Skyrim numbers
    /// it (Dynamic 1, Keyframed 4, Fixed 5).
    pub fn body_motion(&self, body: RigidBodyHandle) -> Option<BodyMotion> {
        let rb = self.bodies.get(body)?;
        let velocity = rb.linvel();
        let position = rb.translation();
        Some(BodyMotion {
            velocity: byroredux_core::math::Vec3::new(velocity.x, velocity.y, velocity.z),
            position: byroredux_core::math::Vec3::new(position.x, position.y, position.z),
            motion_type: match rb.body_type() {
                RigidBodyType::Dynamic => 1,
                RigidBodyType::Fixed => 5,
                RigidBodyType::KinematicPositionBased | RigidBodyType::KinematicVelocityBased => 4,
                // A soft-frame body (rapier's multibody link frame) is driven, not simulated.
                _ => 4,
            },
        })
    }

    /// Diagnostic — compute the AABB of all static colliders in the
    /// world, plus the count. Returns `None` when there are no static
    /// colliders. Used by the M28.5 controller's one-shot "collider
    /// world overlaps character XZ?" sanity log.
    pub fn static_colliders_aabb(&self) -> Option<([f32; 3], [f32; 3], u32)> {
        use rapier3d::prelude::*;
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        let mut count = 0u32;
        for (_h, c) in self.colliders.iter() {
            // #3116 — a sensor sitting where the floor should be is not a
            // floor, so it must not count toward "the collision world is
            // populated". Mirrors the discrimination `NearbyCollider::is_sensor`
            // already carries (#2874).
            if c.is_sensor() {
                continue;
            }
            if let Some(parent) = c.parent()
                && let Some(rb) = self.bodies.get(parent)
                    && rb.body_type() == RigidBodyType::Fixed {
                        let aabb = c.compute_aabb();
                        min[0] = min[0].min(aabb.mins.x);
                        min[1] = min[1].min(aabb.mins.y);
                        min[2] = min[2].min(aabb.mins.z);
                        max[0] = max[0].max(aabb.maxs.x);
                        max[1] = max[1].max(aabb.maxs.y);
                        max[2] = max[2].max(aabb.maxs.z);
                        count += 1;
                    }
        }
        if count == 0 {
            None
        } else {
            Some((min, max, count))
        }
    }

    /// Diagnostic — every collider whose AABB overlaps the vertical column
    /// of half-width `radius` around `(x, z)`, whatever its body type
    /// (#2202).
    ///
    /// [`static_colliders_aabb`](Self::static_colliders_aabb) answers
    /// "is the collision world populated and does it overlap this cell?" —
    /// cell-wide bounds and a Fixed-only count. That reads healthy for a
    /// cell with 2560 fixed colliders and a hole exactly under the player's
    /// spawn, which is why it cannot discriminate between a collider that
    /// is absent, a collider that exists but is Dynamic (and so invisible
    /// to both that census and the `exclude_dynamic` spawn probe), and a
    /// collider that exists as Fixed but composed to the wrong Y.
    ///
    /// This one is deliberately unfiltered: the *point* is to see colliders
    /// the spawn probe cannot. Returned entries carry the parent body handle
    /// so the caller can resolve it back to an entity and its
    /// `PhysicsSourceForm`.
    ///
    /// Sorted by **distance from `probe_y`**, nearest first (#2875). The
    /// pre-fix ordering sorted by absolute AABB centre Y descending and took
    /// only the first N, which inverted the diagnostic: the question is "is
    /// there a floor at or below the spawn?", whose answer lives at the low
    /// end of the column, while a two-storey inn's roof beams and upper
    /// landing monopolise the high end. In the dense-interior case this
    /// census exists for, the evidence was exactly what got truncated away.
    pub fn colliders_near_xz(
        &self,
        x: f32,
        probe_y: f32,
        z: f32,
        radius: f32,
    ) -> Vec<NearbyCollider> {
        use rapier3d::prelude::*;
        let mut out = Vec::new();
        for (_h, c) in self.colliders.iter() {
            let aabb = c.compute_aabb();
            // Column overlap test — a wall whose AABB straddles the column
            // counts even if its centre is far away.
            if aabb.maxs.x < x - radius
                || aabb.mins.x > x + radius
                || aabb.maxs.z < z - radius
                || aabb.mins.z > z + radius
            {
                continue;
            }
            let parent = c.parent();
            let body_type = parent
                .and_then(|p| self.bodies.get(p))
                .map(|rb| match rb.body_type() {
                    RigidBodyType::Fixed => "Fixed",
                    RigidBodyType::Dynamic => "Dynamic",
                    RigidBodyType::KinematicPositionBased => "KinematicPos",
                    RigidBodyType::KinematicVelocityBased => "KinematicVel",
                    RigidBodyType::SoftFrame => "SoftFrame",
                })
                .unwrap_or("orphan");
            out.push(NearbyCollider {
                body: parent,
                body_type,
                is_sensor: c.is_sensor(),
                shape: shape_label(c.shape().shape_type()),
                aabb_min: [aabb.mins.x, aabb.mins.y, aabb.mins.z],
                aabb_max: [aabb.maxs.x, aabb.maxs.y, aabb.maxs.z],
            });
        }
        // Distance from the probe height, nearest first. Ties (a floor slab
        // and a ceiling slab equidistant from the probe) break downward, so
        // the one that could actually be a floor reads first.
        let distance = |c: &NearbyCollider| {
            let centre = 0.5 * (c.aabb_min[1] + c.aabb_max[1]);
            ((centre - probe_y).abs(), centre > probe_y)
        };
        out.sort_by(|a, b| {
            let (ad, a_above) = distance(a);
            let (bd, b_above) = distance(b);
            ad.partial_cmp(&bd)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a_above.cmp(&b_above))
        });
        out
    }

    /// Drive a kinematic character body forward one step using
    /// Rapier's `KinematicCharacterController` (M28.5). Returns the
    /// effective collide-and-slide-corrected motion + grounded status.
    ///
    /// Caller is responsible for:
    ///   1. Combining horizontal WASD-driven motion with vertical
    ///      gravity-integrated motion into `params.desired_translation`.
    ///   2. Applying `result.translation` to the character body's
    ///      `Transform` (engine-side) AND
    ///      `set_next_kinematic_translation` (Rapier-side) so the
    ///      simulation + ECS stay in lockstep.
    ///   3. Resetting `vertical_velocity` to 0 on `result.grounded`
    ///      transitions and to `jump_velocity` on jump triggers.
    pub fn move_character(&self, params: CharacterMoveParams) -> CharacterMoveResult {
        self.move_character_observing(params, |_| {})
    }

    /// Run the same movement query and observe its sweep hits in solver order.
    /// Support probes, ground snap, and penetration recovery use other queries.
    pub fn move_character_observing(
        &self,
        params: CharacterMoveParams,
        mut observe: impl FnMut(CharacterSweepHit),
    ) -> CharacterMoveResult {
        use rapier3d::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
        use rapier3d::prelude::*;

        // M28.5 KCC offset — at Skyrim's 70 BU/m scale, 0.5 BU
        // was only 7 mm of skin between the capsule and any surface,
        // letting the KCC's swept cast graze TriMesh edges and tunnel
        // through tiny gaps (Whiterun Bannered Mare floor planks have
        // ~1-2 BU vertex-gaps where adjacent collision triangles meet;
        // the 0.5 BU offset wasn't enough margin). The value lives on
        // `ContactConfig::kcc_offset_bu` (default 4 BU ≈ 5.7 cm) and
        // is plumbed through `CharacterMoveParams` so a single resource
        // edit can re-tune every character.
        //
        // Min slide angle: half-way between climb limit and 90° — once
        // the slope is steeper than this, the controller starts
        // sliding the character down instead of trying to hold pose.
        let controller = KinematicCharacterController {
            up: Vector::Y,
            offset: CharacterLength::Absolute(params.kcc_offset_bu.max(0.0)),
            slide: true,
            autostep: Some(CharacterAutostep {
                max_height: CharacterLength::Absolute(params.step_height.max(0.0)),
                min_width: CharacterLength::Absolute(params.step_min_width.max(0.1)),
                include_dynamic_bodies: false,
            }),
            max_slope_climb_angle: params.max_slope_climb_deg.to_radians(),
            min_slope_slide_angle: ((params.max_slope_climb_deg + 90.0) * 0.5).to_radians(),
            snap_to_ground: if params.snap_to_ground > 0.0 {
                Some(CharacterLength::Absolute(params.snap_to_ground))
            } else {
                None
            },
            ..Default::default()
        };

        let shape = character_capsule(params.capsule_half_height, params.capsule_radius);
        let pos = Pose::from_translation(params.position);
        let desired = params.desired_translation;

        // #3116 — sensors must be excluded here too. Rapier's
        // `KinematicCharacterController` does not add the flag for you: the
        // only mutation it makes to the caller's filter is
        // `filter.flags |= QueryFilterFlags::EXCLUDE_DYNAMIC` (rapier 0.36
        // `control/character_controller.rs:758`), and the sweep runs on the
        // query pipeline it is handed, filter included. Without this, every
        // Havok layer-15 body registered as a sensor since #2549 still walls
        // off the player — for the character controller that change was a
        // no-op, which is the exact bug #2549 was filed to fix.
        let base = QueryFilter::default().exclude_sensors();
        let base = match params.filter_groups {
            Some(groups) => base.groups(groups),
            None => base,
        };
        let filter = if let Some(exclude) = params.exclude_collider {
            base.exclude_collider(exclude)
        } else {
            base
        };

        let result = controller.move_shape(
            params.dt.max(1e-6),
            &self.queries(filter),
            &shape,
            &pos,
            desired,
            |collision| {
                let Some(collider) = self.colliders.get(collision.handle) else {
                    return;
                };
                let body = collider.parent();
                observe(CharacterSweepHit {
                    collider: collision.handle.into_raw_parts(),
                    body,
                    shape: shape_label(collider.shape().shape_type()),
                    actor_bone: collider.collision_groups().memberships == super::ACTOR_BONE_GROUP,
                    dynamic: body
                        .and_then(|body| self.bodies.get(body))
                        .is_some_and(RigidBody::is_dynamic),
                    collider_position: collider.position().translation,
                    collider_rotation: collider.position().rotation,
                    normal: collision.hit.normal1,
                    distance: collision.hit.time_of_impact,
                });
            },
        );

        CharacterMoveResult {
            translation: result.translation,
            grounded: result.grounded,
            is_sliding_down_slope: result.is_sliding_down_slope,
        }
    }
}

/// The character / ground-probe capsule, by value. #4614 — the sweep and
/// overlap queries only need `&dyn Shape`, so the stack `Capsule` replaces
/// `SharedShape::capsule_y`, whose `Arc` was one heap allocation + free per
/// call: per walking NPC per tick since M42.10, plus the player and every
/// ground probe. Also the one place the capsule's extents are sanitised:
/// the same [`clamp_shape_extent`](crate::convert::clamp_shape_extent) every
/// collider primitive goes through, so a non-finite or absurdly large
/// extent (`CharacterController` is a saved component, so a corrupt save
/// reaches this) cannot hand parry an infinite segment (#4134).
pub(super) fn character_capsule(half_height: f32, radius: f32) -> rapier3d::parry::shape::Capsule {
    use crate::convert::clamp_shape_extent;
    rapier3d::parry::shape::Capsule::new_y(clamp_shape_extent(half_height), clamp_shape_extent(radius))
}

/// A stable label for a rapier shape kind, for census output.
fn shape_label(kind: rapier3d::parry::shape::ShapeType) -> &'static str {
    use rapier3d::parry::shape::ShapeType;
    match kind {
        ShapeType::Ball => "Ball",
        ShapeType::Cuboid => "Cuboid",
        ShapeType::Capsule => "Capsule",
        ShapeType::Segment => "Segment",
        ShapeType::Triangle => "Triangle",
        ShapeType::TriMesh => "TriMesh",
        ShapeType::Polyline => "Polyline",
        ShapeType::HeightField => "HeightField",
        ShapeType::Compound => "Compound",
        ShapeType::ConvexPolyhedron => "ConvexPolyhedron",
        ShapeType::Cylinder => "Cylinder",
        ShapeType::Cone => "Cone",
        ShapeType::RoundCuboid
        | ShapeType::RoundTriangle
        | ShapeType::RoundCylinder
        | ShapeType::RoundCone
        | ShapeType::RoundConvexPolyhedron => "Rounded",
        ShapeType::HalfSpace => "HalfSpace",
        _ => "Other",
    }
}
