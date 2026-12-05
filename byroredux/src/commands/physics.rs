//! Physics query-surface diagnostics.
//!
//! `phys.census` answers "what collision is under *this* point" and
//! `phys.stats` answers "is the simulation awake, and where is its static
//! geometry" — both from a live engine over `byro-dbg`.
//!
//! #2876 — `PhysicsWorld`'s whole query surface (`colliders_near_xz`,
//! `static_colliders_aabb`, `cast_capsule_down*`, `body_count`,
//! `active_island_counts`) previously had zero console exposure, and the collider
//! census that consumes it was gated behind a single `if floor_probe_failed`
//! inside `setup_scene`'s door-teleport branch. That is the wrong moment: a
//! missing floor is noticed by falling through it somewhere in the cell, not
//! by reading a frame-0 log about the door. Same defect class as #518
//! (`tex.missing` / `mesh.cache` unreachable from `byro-dbg`).
//!
//! Both commands are pure reads of an already-`pub` API; `water.contacts` is
//! the existing template for a physics-reading command.

use super::shared::*;
use byroredux_physics::{CharacterController, PhysicsWorld};

/// Resolve the reference point a bare `phys.census` censuses: the player
/// body if one exists, else the active camera. Also returns the player
/// entity when that's the branch taken, so the caller can resolve its
/// `RapierHandles` body for `excluded_body` (#3965) — the camera branch has
/// no exclusion to make (a camera carries no collider).
///
/// The player is preferred deliberately — the operator runs this command
/// *because* the thing that fell through the floor is the player, and in
/// Character mode the camera sits `eye_height` above the body.
fn reference_point(world: &World) -> Option<(&'static str, Vec3, Option<EntityId>)> {
    if let Some(reference) = crate::systems::PlayerEntity::get(world).and_then(|player| {
        world
            .get::<GlobalTransform>(player)
            .map(|transform| ("player", transform.translation, Some(player)))
    }) {
        return Some(reference);
    }
    let camera = world
        .try_resource::<ActiveCamera>()
        .map(|active| active.0)?;
    world
        .get::<GlobalTransform>(camera)
        .map(|transform| ("camera", transform.translation, None))
}

/// Census the colliders in a vertical column — the "why is there no floor
/// here" diagnostic.
pub(crate) struct PhysCensusCommand;

impl ConsoleCommand for PhysCensusCommand {
    fn name(&self) -> &str {
        "phys.census"
    }

    fn description(&self) -> &str {
        "Census colliders in a column: phys.census [x z [radius]] (defaults to the player/camera)"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        if world.try_resource::<PhysicsWorld>().is_none() {
            return CommandOutput::error("phys.census: no PhysicsWorld resource");
        }
        let fields: Vec<&str> = args.split_whitespace().collect();
        let parse = |raw: &str, what: &str| {
            raw.parse::<f32>()
                .ok()
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("phys.census: {what} must be a finite number, got `{raw}`"))
        };

        // Argument shape is validated BEFORE resolving a reference point, so
        // a typo reports the typo rather than "no camera" — the reference is
        // only needed when XZ was omitted.
        //
        // `[x z]` overrides XZ only. Y stays the reference height because the
        // census sorts by distance from it and re-sweeps downward from it —
        // an operator naming a column has no reason to also guess its height.
        let explicit_xz = match fields.as_slice() {
            [] => None,
            [_] => {
                return CommandOutput::error("phys.census: expected `phys.census [x z [radius]]`")
            }
            [raw_x, raw_z, ..] => match (parse(raw_x, "x"), parse(raw_z, "z")) {
                (Ok(x), Ok(z)) => Some((x, z)),
                (Err(error), _) | (_, Err(error)) => return CommandOutput::error(error),
            },
        };
        let radius = match fields.get(2) {
            Some(raw) => match parse(raw, "radius") {
                Ok(radius) if radius > 0.0 => radius,
                Ok(_) => return CommandOutput::error("phys.census: radius must be positive"),
                Err(error) => return CommandOutput::error(error),
            },
            None => crate::scene::SPAWN_CENSUS_RADIUS_BU,
        };

        // A reference is still wanted even with explicit XZ: its Y is the
        // sweep origin. Falling back to y=0 when there is none keeps an
        // explicit `phys.census <x> <z>` usable on a world with no rig.
        let reference_point = reference_point(world);
        let (origin_label, reference, player_entity) = match (reference_point, explicit_xz) {
            (Some(found), _) => found,
            (None, Some(_)) => ("y=0 (no rig)", Vec3::ZERO, None),
            (None, None) => {
                return CommandOutput::error(
                    "phys.census: no player or active camera to census around — pass an \
                     explicit `phys.census <x> <z>`",
                )
            }
        };
        let (x, z, source) = match explicit_xz {
            Some((x, z)) => (x, z, "argument"),
            None => (reference.x, reference.z, origin_label),
        };

        // #3965 (PHYS-D7-2026-09-06-01) — resolve the player's own body
        // BEFORE the sweep, the same way `probe_walkable_floor_near`
        // (`scene.rs`) does: query `RapierHandles` and drop the guard first,
        // rather than holding it across the `PhysicsWorld` lock the report
        // takes internally. When the census is centred on the player (the
        // common case — `origin_label == "player"`), the probe capsule
        // overlaps the player's own capsule at the sweep origin; without
        // excluding it, the re-sweep can self-hit and report a phantom
        // floor at the player's own body instead of the real one beneath it.
        let excluded_body = player_entity.and_then(|entity| {
            world
                .query::<byroredux_physics::RapierHandles>()
                .and_then(|handles| handles.get(entity).map(|h| h.body))
        });

        // #3966 (PHYS-D7-2026-09-06-02) — the NIF import cache IS a live
        // world resource (same read the boot-time `dump_spawn_collider_census`
        // caller in `scene.rs` uses), not something only available at boot;
        // a hard-coded `None` here disabled the classic/new_physics/phantom
        // three-way split #2874 built specifically for this command.
        let authoring = world
            .try_resource::<crate::cell_loader::NifImportRegistry>()
            .map(|registry| registry.collision_authoring_totals_registry_wide());

        // Same capsule and walkability threshold the spawn rungs sweep with,
        // so a live census is directly comparable with the boot-time one.
        let controller = CharacterController::HUMAN;
        let probe = byroredux_physics::SpawnCensusProbe {
            x,
            y: reference.y + crate::scene::floor_probe_lift(controller),
            z,
            radius,
            capsule_half_height: controller.half_height,
            capsule_radius: controller.radius,
            max_distance: crate::scene::FLOOR_PROBE_CLEARANCE_BU
                + crate::scene::FLOOR_PROBE_REACH_BELOW_DOOR_BU,
            min_walkable_normal_y: crate::scene::min_walkable_normal_y(controller),
            authoring,
            excluded_body,
        };

        let mut lines = vec![format!(
            "Collider census at XZ ({x:.1}, {z:.1}) ±{radius:.0} BU \
             (origin: {source}, y={:.1})",
            reference.y
        )];
        lines.extend(byroredux_physics::spawn_collider_census_report(
            world, probe,
        ));
        CommandOutput::lines(lines)
    }
}

/// Simulation-wide body/collider counts and the static-geometry bounds.
pub(crate) struct PhysStatsCommand;

impl ConsoleCommand for PhysStatsCommand {
    fn name(&self) -> &str {
        "phys.stats"
    }

    fn description(&self) -> &str {
        "Physics body/collider counts, awake islands, and static-collider bounds"
    }

    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        let Some(pw) = world.try_resource::<PhysicsWorld>() else {
            return CommandOutput::error("phys.stats: no PhysicsWorld resource");
        };
        let bodies = pw.body_count();
        // #3975 / #5563 — the kinematic half is the ACTIVE count, not the
        // live total: rapier 0.36 sleeps a kinematic body whose velocities
        // are exactly zero, so an idle keyframed body (a door, clutter, an
        // idle player capsule) drops out about half a second after its last
        // move. The live total is printed beside it so the two cannot be
        // mistaken for each other (O(bodies), fine for an on-demand command).
        let (awake_dynamic, active_kinematic) = pw.active_island_counts();
        let live_kinematic = pw.live_kinematic_count();
        let statics = pw.static_colliders_aabb();
        let pending = pw.pending_wake();
        // #4683 — solver-explosion recovery is invisible in post-recovery
        // state; the counter is the only signal a gate or operator can read.
        // #5127 — `total` counts recovery events, the per-frame figure
        // counts restored bodies; the labels carry the unit.
        let (recoveries_total, bodies_restored_last_frame, parked) = pw.recovery_counts();
        // #5161 — keyframe refusals are the keyframed-bone counterpart of the
        // recovery counters above: insane animation-authored targets kept out
        // of Rapier before they can fling the bone. (The bound dates from
        // rapier 0.22, when the same targets panicked the multi-SAP broad
        // phase; it still contains corrupt data under 0.36's BVH broad
        // phase.) Seed refusals are the ragdoll-attach counterpart: insane
        // seeds rejected before `build_ragdoll` creates an articulation on
        // them.
        let keyframe_refused = pw.keyframe_targets_refused_total();
        let seed_refused = pw.ragdoll_seed_refusals_total();
        let velocity_clamps = pw.velocity_clamps_total();
        // #5246 — third-offence articulation detaches: the escalation end
        // of the clamp ladder, one line per persistently exploding rig.
        let explosive_detaches = pw.explosive_detaches_total();
        // rapier 0.36 fills PhysicsPipeline::counters by default, but the
        // trio mixes populations (#5564): `pairs` is the whole narrow-phase
        // graph (sleeping and non-touching pairs included), `contacts` and
        // `constraints` are the awake island only, and `constraints` never
        // counts a multibody (ragdoll) joint — so the live multibody count
        // is printed beside them.
        let (contact_pairs, contacts, constraints) = pw.contact_counts();
        let multibody_joints = pw.multibody_joint_count();
        drop(pw);

        let mut lines = vec![
            format!("Physics stats: bodies={bodies}"),
            format!(
                "  awake dynamic={awake_dynamic} · active kinematic={active_kinematic} \
                 (live kinematic={live_kinematic}) · pending_wake={pending}"
            ),
            format!(
                "  recoveries: total={recoveries_total} bodies_restored_last_frame={bodies_restored_last_frame} \
                 parked_pre_broken={parked}"
            ),
            format!("  keyframe refusals: total={keyframe_refused}"),
            format!("  ragdoll seed refusals: total={seed_refused}"),
            format!("  velocity clamps: total={velocity_clamps}"),
            format!("  explosive detaches: total={explosive_detaches}"),
            format!(
                "  contacts (last step): narrow-phase pairs (all)={contact_pairs} · \
                 awake-island contacts={contacts} · \
                 constraints (manifolds + impulse joints)={constraints} · \
                 multibody joints (live)={multibody_joints}"
            ),
        ];
        // `awake_dynamic == 0 && !pending_wake` is exactly the static-scene
        // fast path's condition, so surfacing both together tells the
        // operator whether `step` is running at all before they read
        // anything else as a physics result.
        if awake_dynamic == 0 && !pending {
            lines.push(
                "  → quiesced: `step` is taking the static-scene fast path (0 substeps/frame)"
                    .to_string(),
            );
        }
        match statics {
            Some((min, max, count)) => lines.push(format!(
                "  static colliders: {count} spanning x=[{:.0}, {:.0}] y=[{:.0}, {:.0}] \
                 z=[{:.0}, {:.0}]",
                min[0], max[0], min[1], max[1], min[2], max[2],
            )),
            None => lines.push(
                "  static colliders: NONE — nothing fixed is registered, so every ground \
                 probe in this cell will miss"
                    .to_string(),
            ),
        }
        CommandOutput::lines(lines)
    }
}

/// `phys.shapes` — the collision census of MRS-TEL-004: colliders, authored
/// and synthesized, distinct shape keys, the shapes the physics world holds,
/// the bytes of the engine's geometry copies and of the physics shapes, and
/// the trimesh build flags as built (MRS-COL-004).
pub(crate) struct PhysShapesCommand;
impl ConsoleCommand for PhysShapesCommand {
    fn name(&self) -> &str {
        "phys.shapes"
    }
    fn description(&self) -> &str {
        "Collision census: colliders, shape keys, shapes held, engine and physics shape bytes, trimesh flags (MRS-TEL-004)"
    }
    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        CommandOutput::line(crate::memory_report::collision::CollisionCensus::take(world).line())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn census_camera_fallback_releases_guards_between_lookups() {
        let mut world = World::new();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        let camera = world.spawn();
        let position = Vec3::new(1.0, 2.0, 3.0);
        world.insert(camera, GlobalTransform::new(position, Quat::IDENTITY, 1.0));
        world.insert_resource(ActiveCamera(camera));

        // Seed the frame-step and propagation orders (#7474).
        {
            let _camera = world.resource::<ActiveCamera>();
            let _transforms = world.query::<Transform>().unwrap();
        }
        {
            let _transforms = world.query::<Transform>().unwrap();
            let _globals = world.query::<GlobalTransform>().unwrap();
        }
        assert_eq!(reference_point(&world), Some(("camera", position, None)));
    }

    /// #4684 (PHYS-D6-2026-09-21-01) — the verdict must not claim a
    /// translation drop from registry-wide totals. A registry populated by
    /// an UNRELATED NIF (nonzero classic/new_physics/phantom totals) plus
    /// a genuinely empty probed column describes a terrain gap, an
    /// unstreamed cell, or interior void just as well as a drop — the
    /// pre-#4684 arm printed "DROPPED IN TRANSLATION" for exactly that
    /// shape.
    #[test]
    fn empty_column_with_registry_wide_totals_does_not_claim_a_translation_drop() {
        let mut world = World::new();
        world.register::<GlobalTransform>();
        world.insert_resource(PhysicsWorld::new());
        let mut registry = crate::cell_loader::NifImportRegistry::new();
        registry.test_support_seed_authoring("meshes\\unrelated\\somewhere_else.nif", 4, 2);
        world.insert_resource(registry);

        let out = PhysCensusCommand.execute(&world, "0 0");
        let joined = out.lines.join("\n");
        assert!(
            !joined.contains("DROPPED IN TRANSLATION"),
            "registry-wide totals next to an empty column must not be read as \
             a column-scoped translation drop (#4684); got: {joined}"
        );
        assert!(
            joined.contains("NOT scoped to this column"),
            "the totals line must state its (registry-wide) scope (#4684); \
             got: {joined}"
        );
        assert!(
            joined.contains("classic=4 new_physics=2"),
            "the populated totals must still be reported: {joined}"
        );
    }

    /// Regression for #3966 (PHYS-D7-2026-09-06-02). `phys.census` used to
    /// hard-code `authoring: None` with a comment claiming "the live path
    /// has no NIF import cache to sum" — false: `NifImportRegistry` is a
    /// live world resource, exactly like the boot-time caller
    /// (`scene.rs`'s `dump_spawn_collider_census` call) already reads. A
    /// world holding that resource must NOT get the "authoring unavailable"
    /// disclaimer.
    #[test]
    fn census_reads_the_live_nif_import_registry_instead_of_disclaiming_it() {
        let mut world = World::new();
        world.register::<GlobalTransform>();
        world.insert_resource(PhysicsWorld::new());
        world.insert_resource(crate::cell_loader::NifImportRegistry::new());

        // Explicit XZ so the command doesn't need a player/camera to
        // resolve a reference point — `authoring` is independent of that.
        let out = PhysCensusCommand.execute(&world, "0 0");
        let joined = out.lines.join("\n");
        assert!(
            !joined.contains("authoring unavailable"),
            "a world holding NifImportRegistry must not disclaim the \
             classic/new_physics/phantom split as unavailable (#3966); \
             got: {joined}"
        );
    }

    /// The disclaimer must still fire on a world with no cache at all (a
    /// synthetic/test World, or the loose-NIF path) — #3966 fixes a false
    /// premise, not the premise itself.
    #[test]
    fn census_still_disclaims_authoring_with_no_registry_present() {
        let mut world = World::new();
        world.register::<GlobalTransform>();
        world.insert_resource(PhysicsWorld::new());

        let out = PhysCensusCommand.execute(&world, "0 0");
        let joined = out.lines.join("\n");
        assert!(
            joined.contains("authoring unavailable"),
            "a world with no NifImportRegistry resource has genuinely no \
             cache to sum, so the disclaimer must still appear; got: {joined}"
        );
    }
}
