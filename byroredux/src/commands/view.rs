//! Camera + selection / picking commands.
//!
//! `prid`, `cam.where`, `near`, `pick`, `cam.pos`, `cam.tp`,
//! `interaction.status`, `combat.status`, `combat.approach`, `input.press`,
//! `input.hold`, `input.look`,
//! `player.status`.

use super::shared::*;

/// `interaction.status` — inspect the camera-forward target and the last
/// canonical activation retained past transient event cleanup.
pub(crate) struct InteractionStatusCommand;
impl ConsoleCommand for InteractionStatusCommand {
    fn name(&self) -> &str {
        "interaction.status"
    }

    fn description(&self) -> &str {
        "Show the current interaction prompt and last activation result"
    }

    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        let target = world
            .try_resource::<crate::interaction::InteractionState>()
            .and_then(|state| state.target);
        let trace = world
            .try_resource::<crate::interaction::InteractionTrace>()
            .map(|trace| trace.clone())
            .unwrap_or_default();

        let mut lines = vec!["Interaction status:".to_string()];
        match target {
            Some(target) => {
                lines.push(format!(
                    "  target={} kind={:?} distance={:.2}",
                    target.entity, target.kind, target.distance
                ));
                lines.push(format!("  prompt=[E] {}", target.kind.verb()));
            }
            None => {
                lines.push("  target=none prompt=none".to_string());
                // A target-free status is otherwise opaque: it cannot tell
                // whether the cell supplied no teleport doors or whether a
                // camera/transform/bound disagreement missed an existing
                // door. Keep this bounded diagnostic in the command that
                // owns the smoke preflight rather than relying on a special
                // debug-only component registration.
                let ray = crate::interaction::camera_ray(world);
                lines.push(match ray {
                    Some((origin, direction)) => {
                        format!("  camera_ray origin={origin:?} direction={direction:?}")
                    }
                    None => "  camera_ray=none".to_string(),
                });
                if let Some((origin, direction)) = ray {
                    let excluded = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world)
                        .and_then(|entity| {
                            world
                                .get::<byroredux_physics::RapierHandles>(entity)
                                .map(|handles| handles.body)
                        });
                    for (label, distance) in [("candidate", 35.0), ("reach", 192.0)] {
                        let hit = world
                            .try_resource::<byroredux_physics::PhysicsWorld>()
                            .and_then(|physics| {
                                physics.cast_ray(origin, direction, distance, excluded)
                            });
                        lines.push(match hit {
                            Some(ref hit) => format!(
                                "  physics_ray_{label} hit={hit:?} owner={:?}",
                                crate::interaction::ray_hit_entity(world, hit)
                            ),
                            None => format!("  physics_ray_{label}=none"),
                        });
                    }
                }
                // Snapshot the bounded list before reading placement and source
                // components so this diagnostic adds no storage lock edges.
                let doors = world.query::<DoorTeleport>().map(|doors| {
                    let sample = doors
                        .iter()
                        .take(8)
                        .map(|(entity, _)| entity)
                        .collect::<Vec<_>>();
                    (sample, doors.len())
                });
                if let Some((sample, count)) = doors {
                    for entity in sample {
                        let position = world
                            .get::<GlobalTransform>(entity)
                            .map(|transform| transform.translation)
                            .or_else(|| {
                                world
                                    .get::<Transform>(entity)
                                    .map(|transform| transform.translation)
                            });
                        let bound = world.get::<WorldBound>(entity).map(|bound| *bound);
                        let hit_distance = match (ray, bound) {
                            (Some((origin, direction)), Some(bound)) => {
                                crate::interaction::ray_sphere_distance(origin, direction, bound)
                            }
                            _ => None,
                        };
                        let form = world
                            .get::<FormIdComponent>(entity)
                            .map(|form| format!("{:?}", form.0))
                            .unwrap_or_else(|| "none".to_string());
                        let physics_source = world
                            .get::<byroredux_core::ecs::components::PhysicsSourceForm>(entity)
                            .map(|form| format!("{:?}", form.0))
                            .unwrap_or_else(|| "none".to_string());
                        lines.push(format!(
                            "  door entity={entity} form={form} source={physics_source} pos={position:?} bound={bound:?} ray_hit={hit_distance:?}"
                        ));
                    }
                    lines.push(format!("  doors={count}"));
                }
            }
        }
        lines.push(format!("  activations={}", trace.activation_count));
        if let Some(last) = trace.last {
            lines.push(format!(
                "  last_target={} kind={:?} activator={} event_emitted={}",
                last.target.entity,
                last.target.kind,
                last.activator
                    .map(|entity| entity.to_string())
                    .unwrap_or_else(|| "none".to_string()),
                last.event_emitted,
            ));
            lines.push(format!("  outcome={}", last.outcome));
        } else {
            lines.push("  last_target=none".to_string());
        }
        CommandOutput::lines(lines)
    }
}

/// `input.press <action>` — queue one debug/smoke gameplay-key pulse.
///
/// The next Update tick maps the action's live keyboard binding through
/// `ActionBindings` and derives a normal pressed edge; this command never
/// invokes interaction or combat effects directly.
pub(crate) struct InputPressCommand;
impl ConsoleCommand for InputPressCommand {
    fn name(&self) -> &str {
        "input.press"
    }

    fn description(&self) -> &str {
        "Queue a one-frame gameplay input pulse (usage: input.press <action>)"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        match crate::interaction::queue_debug_action_press(world, args) {
            Ok(message) => CommandOutput::line(message),
            Err(error) => CommandOutput::line(format!("input.press: {error}")),
        }
    }
}

/// `combat.status [player]` — show timing plus the last resolved
/// attack/hit/death. NPCs strike too, so `player` narrows the hit and kill
/// counters and the last result to the player's own (#7801).
pub(crate) struct CombatStatusCommand;
impl ConsoleCommand for CombatStatusCommand {
    fn name(&self) -> &str {
        "combat.status"
    }

    fn description(&self) -> &str {
        "Show melee cooldown, counters, and the last combat result (`player`: the player's own)"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let player_only = match args.trim() {
            "" => false,
            "player" => true,
            _ => return CommandOutput::line("usage: combat.status [player]"),
        };
        let mut state = world
            .try_resource::<crate::combat::CombatState>()
            .map(|state| state.clone())
            .unwrap_or_default();
        if player_only {
            state.hits_landed = state.player_hits;
            state.kills = state.player_kills;
            state.last = state.player_last.take();
        }
        // #3709 — cooldown/blocking moved off `CombatState` onto
        // `MeleeState`, a per-combatant component. The console surface has
        // only the player to show, so it's looked up via `PlayerEntity`.
        let melee = crate::systems::PlayerEntity::get(world)
            .and_then(|player| {
                world
                    .query::<crate::combat::MeleeState>()?
                    .get(player)
                    .copied()
            });
        let cooldown_ready = melee.is_some_and(|melee| melee.cooldown_remaining <= 0.0);
        let melee = melee.unwrap_or_default();
        let oneshots_requested = world
            .try_resource::<byroredux_audio::AudioWorld>()
            .map(|audio| audio.oneshots_requested())
            .unwrap_or(0);
        let sounds = world
            .try_resource::<crate::systems::CombatSoundRequests>()
            .map(|counts| *counts)
            .unwrap_or_default();
        let mut lines = vec!["Combat status:".to_string()];
        lines.push(format!(
            "  cooldown={:.3} blocking={} attacks={} hits={} kills={} cooldown_ready={cooldown_ready} oneshots_requested={oneshots_requested} combat_sound_swing={} combat_sound_impact={} combat_sound_death_voice={}",
            melee.cooldown_remaining,
            melee.blocking,
            state.attacks_started,
            state.hits_landed,
            state.kills,
            sounds.swing,
            sounds.impact,
            sounds.death_voice,
        ));
        if let Some(last) = state.last {
            lines.push(format!(
                "  last_target={} incoming={:.1} damage={:.1} health_before={} health_after={} killed={}",
                last.target
                    .map(|entity| entity.to_string())
                    .unwrap_or_else(|| "none".to_owned()),
                last.incoming,
                last.damage,
                last.health_before
                    .map(|health| format!("{health:.1}"))
                    .unwrap_or_else(|| "none".to_owned()),
                last.health_after
                    .map(|health| format!("{health:.1}"))
                    .unwrap_or_else(|| "none".to_owned()),
                last.killed,
            ));
            lines.push(format!("  outcome={}", last.outcome));
        } else {
            lines.push("  last_target=none".to_owned());
        }
        CommandOutput::lines(lines)
    }
}

/// `combat.approach <entity|.>` — deterministic smoke-test positioning.
///
/// This command only moves the real character capsule and aims the normal
/// gameplay camera. It never emits a hit or mutates combat state; the attack
/// must still enter through `input.press attack` and the ordinary action,
/// ray-cast, event, damage, and death systems.
pub(crate) struct CombatApproachCommand;

/// The ring radii and the longest accepted swing ray, at a reach of [`crate::combat::MELEE_REACH_BU`]; each scales with
/// the approaching player's own reach ([`scaled_to_reach`]), which the load order's `fCombatDistance` and the weapon's
/// Reach set (LMC-SET-002), so a placement stays inside the swing whatever the game or weapon.
const COMBAT_APPROACH_RADII_BU: [f32; 3] = [120.0, 96.0, 144.0];
const COMBAT_APPROACH_ANGLE_STEPS: usize = 16;
pub(super) const COMBAT_APPROACH_MAX_RAY_BU: f32 = 176.0;

/// `distance`, stated at the reference reach, at `reach` instead.
pub(super) fn scaled_to_reach(distance: f32, reach: f32) -> f32 {
    distance * reach / crate::combat::MELEE_REACH_BU
}

pub(super) fn combat_approach_offsets(reach: f32) -> impl Iterator<Item = Vec3> {
    COMBAT_APPROACH_RADII_BU.into_iter().map(move |radius| scaled_to_reach(radius, reach)).flat_map(|radius| {
        (0..COMBAT_APPROACH_ANGLE_STEPS).map(move |step| {
            let angle = step as f32 * std::f32::consts::TAU / COMBAT_APPROACH_ANGLE_STEPS as f32;
            Vec3::new(angle.sin() * radius, 0.0, -angle.cos() * radius)
        })
    })
}

/// Does a swing thrown from `camera_pos` at `aim_pos` actually reach `target`?
///
/// `combat.approach` aims the gameplay camera, but the swing itself is an
/// ordinary camera ray: in a densely populated cell a bystander standing
/// between the approach point and the approached reference is what the ray
/// hits first. Ring candidates were previously accepted on walkable floor and
/// range alone, so an obstructed one could win and the swing would land on
/// whoever was in the way (#3423 — FNV `GSProspectorSaloonInterior`, where
/// `gssettlercm` stood between the player and the fixture's `gstrudy`).
///
/// Resolving the hit body the same way `combat_swing` does — Rapier body →
/// `RapierHandles` owner → [`ActorColliderOwner`] root — keeps this check
/// honest: it accepts a candidate only when the ray the swing will cast
/// resolves to the intended actor. A cell with no physics (command tests)
/// has nothing to occlude with, so it trivially passes.
pub(super) fn combat_approach_line_of_sight_reaches(
    world: &World,
    player: EntityId,
    target: EntityId,
    camera_pos: Vec3,
    aim_pos: Vec3,
) -> bool {
    let direction = aim_pos - camera_pos;
    let distance = direction.length();
    if distance <= 0.0 {
        return true;
    }

    // Same lock discipline as the swing: resolve body ownership BEFORE
    // acquiring `PhysicsWorld`, and never hold the two overlapping.
    //
    // #3580 — this comment used to sit under a `PhysicsWorld` guard bound to
    // a named local for the whole function body, so the `RapierHandles` and
    // `ActorColliderOwner` storages below were taken *underneath* it. That
    // recorded `PhysicsWorld -> RapierHandles` in `lock_tracker`'s single
    // TypeId graph (`World::try_resource` and `World::query` share it), which
    // closed a ring against two long-standing canonical edges:
    // `RapierHandles -> GlobalTransform` (`physics::sync::collect_newcomers`
    // / `push_kinematic`, documented in `docs/engine/ecs.md`) and
    // `GlobalTransform -> PhysicsWorld` (`ragdoll_writeback_system`). Every
    // other `PhysicsWorld` site in the tree takes storages first and drops
    // them first; this was the only inversion, and it turned the
    // lock-order detector step of the `cargo-test` CI job red.
    let (excluded_body, owners) = match world.query::<byroredux_physics::RapierHandles>() {
        Some(handles) => {
            let excluded = handles.get(player).map(|handles| handles.body);
            let owners = handles
                .iter()
                .map(|(entity, handles)| (entity, handles.body))
                .collect::<Vec<_>>();
            (excluded, owners)
        }
        None => (None, Vec::new()),
    };

    // Scoped to the cast alone: the guard is taken and dropped inside this
    // expression, so it never overlaps a storage guard. A cell with no
    // physics resource still trivially passes, as before.
    //
    // #5160 — the check casts the SAME corridor the swing itself casts, not
    // a zero-width line, so a candidate this check accepts is a candidate
    // the swing can actually land.
    let hit = match world.try_resource::<byroredux_physics::PhysicsWorld>() {
        Some(physics) => physics.cast_ray_corridor(
            camera_pos,
            direction,
            distance,
            crate::combat::MELEE_SWING_CORRIDOR_RADIUS_BU,
            excluded_body,
        ),
        None => return true,
    };
    let Some(hit_body) = hit.and_then(|hit| hit.body) else {
        // Nothing between the eye and the actor's head — the swing's own ray
        // will reach it.
        return true;
    };
    let Some(collider_entity) = owners
        .iter()
        .find_map(|(entity, body)| (*body == hit_body).then_some(*entity))
    else {
        return false;
    };
    let hit_root = world
        .get::<byroredux_physics::ActorColliderOwner>(collider_entity)
        .map(|owner| owner.0)
        .unwrap_or(collider_entity);
    hit_root == target
}

fn find_walkable_combat_approach(
    world: &World,
    player: EntityId,
    target: EntityId,
    target_pos: Vec3,
    controller: byroredux_physics::CharacterController,
) -> Option<(Vec3, f32)> {
    // DebugDrainSystem is Stage::Late exclusive, satisfying the narrow
    // registration helper's exclusivity contract (#3267).
    byroredux_physics::register_newcomers_and_refresh_queries(world);

    let reach = crate::combat::attack_reach_bu(world, player);
    combat_approach_offsets(reach).find_map(|offset| {
        let candidate = target_pos + offset;
        let surface_y = crate::scene::probe_walkable_floor_near(
            world,
            candidate.x,
            candidate.z,
            target_pos.y,
            controller,
            Some(player),
        )?;
        let body_pos = Vec3::new(
            candidate.x,
            crate::scene::character_spawn_center_y(world, surface_y, controller),
            candidate.z,
        );
        let camera_pos = body_pos + Vec3::Y * controller.eye_height;
        let aim_pos = target_pos + Vec3::Y * controller.eye_height * 1.15;
        if camera_pos.distance(aim_pos) > scaled_to_reach(COMBAT_APPROACH_MAX_RAY_BU, reach) {
            return None;
        }
        // Reject a ring position the swing's own ray cannot reach through
        // (#3423). Without this the first walkable candidate wins even when
        // a bystander occludes it.
        combat_approach_line_of_sight_reaches(world, player, target, camera_pos, aim_pos)
            .then_some((body_pos, surface_y))
    })
}

impl ConsoleCommand for CombatApproachCommand {
    fn name(&self) -> &str {
        "combat.approach"
    }

    fn description(&self) -> &str {
        "Place the character in melee range of an actor (usage: combat.approach <entity|.>)"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let Ok(target) = resolve_console_entity(world, args.trim()) else {
            return CommandOutput::line("combat.approach: usage: combat.approach <entity_id|.>");
        };
        if world
            .get::<byroredux_core::ecs::components::ActorVitals>(target)
            .is_none()
        {
            return CommandOutput::line(format!(
                "combat.approach: entity {target} is not a damageable actor"
            ));
        }
        let Some(target_pos) = world
            .get::<GlobalTransform>(target)
            .map(|transform| transform.translation)
        else {
            return CommandOutput::line(format!(
                "combat.approach: entity {target} has no GlobalTransform"
            ));
        };
        let Some(player) = crate::systems::PlayerEntity::get(world)
        else {
            return CommandOutput::line("combat.approach: no character player entity");
        };
        let Some(camera) = world.try_resource::<ActiveCamera>().map(|camera| camera.0) else {
            return CommandOutput::line("combat.approach: no active camera");
        };
        let controller = world
            .get::<byroredux_physics::CharacterController>(player)
            .map(|controller| *controller)
            .unwrap_or(byroredux_physics::CharacterController::HUMAN);

        // Keep the distance inside the player's melee reach. The frozen ambush
        // actor is not itself standing over architecture, so a live engine
        // searches a deterministic ring for a nearby authored floor and
        // rejects candidates whose vertical separation would put the actor
        // outside the attack ray. Resource-light command tests retain the
        // direct authored-height fallback.
        let authored_floor_pos =
            target_pos - Vec3::Z * scaled_to_reach(COMBAT_APPROACH_RADII_BU[0], crate::combat::attack_reach_bu(world, player));
        let (body_pos, floor_y) = if world
            .try_resource::<byroredux_physics::PhysicsWorld>()
            .is_some()
        {
            let Some(approach) =
                find_walkable_combat_approach(world, player, target, target_pos, controller)
            else {
                return CommandOutput::line(
                    "combat.approach: no unobstructed authored floor within grounded melee reach",
                );
            };
            approach
        } else {
            (
                authored_floor_pos + Vec3::Y * (controller.half_height + controller.radius),
                authored_floor_pos.y,
            )
        };
        let camera_pos = body_pos + Vec3::Y * controller.eye_height;
        let aim_pos = target_pos + Vec3::Y * controller.eye_height * 1.15;
        let (yaw, pitch) = look_at_yaw_pitch(camera_pos, aim_pos);
        let camera_rotation = crate::systems::camera_look_rotation(yaw, pitch);

        let Some(physics_synced) = crate::systems::place_character_body(
            world,
            player,
            body_pos,
            Some(Quat::IDENTITY),
        ) else {
            return CommandOutput::line("combat.approach: Transform storage unavailable");
        };
        {
            let Some(mut transforms) = world.query_mut::<Transform>() else {
                return CommandOutput::line("combat.approach: Transform storage unavailable");
            };
            let Some(camera_transform) = transforms.get_mut(camera) else {
                return CommandOutput::line(format!(
                    "combat.approach: camera entity {camera} has no Transform"
                ));
            };
            camera_transform.translation = camera_pos;
            camera_transform.rotation = camera_rotation;
        }
        if let Some(mut input) = world.try_resource_mut::<InputState>() {
            input.yaw = yaw;
            input.pitch = pitch;
        }

        CommandOutput::lines(vec![
            format!(
                "Character placed in melee range of entity {target} at ({:.2}, {:.2}, {:.2})",
                target_pos.x, target_pos.y, target_pos.z,
            ),
            format!(
                "  body=({:.2}, {:.2}, {:.2}) floor_y={floor_y:.2} distance={:.2} \
                 physics_synced={physics_synced}",
                body_pos.x,
                body_pos.y,
                body_pos.z,
                Vec3::new(body_pos.x, target_pos.y, body_pos.z).distance(target_pos),
            ),
        ])
    }
}

/// `input.hold <action> <frames>` — queue a bounded physical-key hold.
///
/// This is the traversal-smoke counterpart to [`InputPressCommand`]. It
/// resolves the action through the live keyboard bindings and lets the normal
/// action refresh plus character controller consume every held frame.
pub(crate) struct InputHoldCommand;
const MAX_HOLD_FRAMES: u32 = 10_000;

impl ConsoleCommand for InputHoldCommand {
    fn name(&self) -> &str {
        "input.hold"
    }

    fn description(&self) -> &str {
        "Hold a gameplay action for N frames (usage: input.hold forward 120)"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let mut parts = args.split_whitespace();
        let Some(action) = parts.next() else {
            return CommandOutput::line("usage: input.hold <action> <frames>");
        };
        let Some(frames) = parts.next().and_then(|value| value.parse::<u32>().ok()) else {
            return CommandOutput::line("usage: input.hold <action> <frames>");
        };
        if parts.next().is_some() || frames == 0 || frames > MAX_HOLD_FRAMES {
            return CommandOutput::line(format!(
                "input.hold: frames must be in 1..={MAX_HOLD_FRAMES}"
            ));
        }
        match crate::interaction::queue_debug_action_hold(world, action, frames) {
            Ok(message) => CommandOutput::line(message),
            Err(error) => CommandOutput::line(format!("input.hold: {error}")),
        }
    }
}

/// Bounded movement duration expressed in exact 1/60 s scheduler steps.
pub(crate) struct InputSimulatedHoldCommand;

impl ConsoleCommand for InputSimulatedHoldCommand {
    fn name(&self) -> &str {
        "input.hold.sim"
    }

    fn description(&self) -> &str {
        "Hold a gameplay action for a simulated duration, or read its completion status"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let mut words = args.split_whitespace();
        let Some(action) = words.next() else {
            return CommandOutput::line(crate::input_actions::simulated_input_status(world));
        };
        let steps = words.next().and_then(|word| word.parse::<u32>().ok());
        let Some(steps) = steps.filter(|steps| (1..=MAX_HOLD_FRAMES).contains(steps) && words.next().is_none()) else {
            return CommandOutput::error("usage: input.hold.sim <action> <1..10000 steps at 60 Hz>");
        };
        match crate::input_actions::queue_simulated_action_hold(world, action, steps) {
            Ok(message) => CommandOutput::line(message),
            Err(error) => CommandOutput::error(error),
        }
    }
}

/// `input.look <yaw-degrees> [pitch-degrees]` — set the gameplay look
/// accumulator used by both mouse look and character movement alignment.
///
/// This is a deterministic smoke-test frontend for the normal `InputState`
/// boundary. In character mode that is the whole job: `camera_follow_system`
/// derives the camera from the accumulator every tick. The fly camera only
/// consumes it while the mouse is captured, which a headless bench never is,
/// so in fly mode the active camera's rotation is written here as well —
/// the same pose `fly_camera_system` would produce, as `cam.tp` does. Without
/// it every fly-mode `input.look` in the water smoke was inert and each
/// capture kept the startup orientation. Translation is never touched.
pub(crate) struct InputLookCommand;
impl ConsoleCommand for InputLookCommand {
    fn name(&self) -> &str {
        "input.look"
    }

    fn description(&self) -> &str {
        "Set gameplay yaw/pitch in degrees (usage: input.look <yaw> [pitch])"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let mut parts = args.split_whitespace();
        let Some(yaw_degrees) = parts.next().and_then(|value| value.parse::<f32>().ok()) else {
            return CommandOutput::line("usage: input.look <yaw-degrees> [pitch-degrees]");
        };
        let pitch_degrees = match parts.next() {
            Some(value) => match value.parse::<f32>() {
                Ok(value) => value,
                Err(_) => {
                    return CommandOutput::line("usage: input.look <yaw-degrees> [pitch-degrees]");
                }
            },
            None => 0.0,
        };
        if parts.next().is_some() || !yaw_degrees.is_finite() || !pitch_degrees.is_finite() {
            return CommandOutput::line("usage: input.look <yaw-degrees> [pitch-degrees]");
        }
        let Some(mut input) = world.try_resource_mut::<InputState>() else {
            return CommandOutput::line("input.look: InputState resource not present");
        };
        input.yaw = yaw_degrees.to_radians();
        input.pitch = pitch_degrees.clamp(-89.0, 89.0).to_radians();
        let (yaw, pitch) = (input.yaw, input.pitch);
        drop(input);
        let fly_mode = world
            .try_resource::<crate::systems::PlayerMode>()
            .is_none_or(|mode| *mode != crate::systems::PlayerMode::Character);
        if fly_mode {
            let camera = world.try_resource::<ActiveCamera>().map(|active| active.0);
            if let (Some(camera), Some(mut tq)) = (camera, world.query_mut::<Transform>())
                && let Some(transform) = tq.get_mut(camera) {
                    transform.rotation = crate::systems::camera_look_rotation(yaw, pitch);
                }
        }
        CommandOutput::line(format!(
            "input.look: yaw={:.1}° pitch={:.1}°",
            yaw.to_degrees(),
            pitch.to_degrees(),
        ))
    }
}

/// `player.status` — report the grounded traversal state used by P1 smokes.
pub(crate) struct PlayerStatusCommand;
impl ConsoleCommand for PlayerStatusCommand {
    fn name(&self) -> &str {
        "player.status"
    }

    fn description(&self) -> &str {
        "Show player mode, body/camera positions, exterior grid, and grounding"
    }

    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        let mode = world
            .try_resource::<crate::systems::PlayerMode>()
            .map(|mode| *mode)
            .unwrap_or_default();
        let player = crate::systems::PlayerEntity::get(world);
        let camera_entity = world.try_resource::<ActiveCamera>().map(|active| active.0);
        let camera = camera_entity
            .and_then(|entity| world.get::<Transform>(entity))
            .map(|transform| transform.translation);
        let look = world
            .try_resource::<InputState>()
            .map(|input| (input.yaw.to_degrees(), input.pitch.to_degrees()));

        let mut lines = vec!["Player status:".to_string()];
        lines.push(format!(
            "  mode={mode:?} player={}",
            player
                .map(|entity| entity.to_string())
                .unwrap_or_else(|| "none".to_string())
        ));
        if let Some(player) = player {
            let body = world
                .get::<Transform>(player)
                .map(|transform| transform.translation);
            let controller = world.get::<byroredux_physics::CharacterController>(player);
            match (body, controller) {
                (Some(body), Some(controller)) => {
                    let grid = crate::streaming::world_pos_to_grid(body.x, body.z);
                    lines.push(format!(
                        "  body=({:.2}, {:.2}, {:.2}) grid=({},{}) grounded={} vertical_velocity={:.2}",
                        body.x,
                        body.y,
                        body.z,
                        grid.0,
                        grid.1,
                        controller.is_grounded,
                        controller.vertical_velocity,
                    ));
                }
                (Some(body), None) => lines.push(format!(
                    "  body=({:.2}, {:.2}, {:.2}) controller=none",
                    body.x, body.y, body.z
                )),
                (None, _) => lines.push("  body=none".to_string()),
            }
            // WATAL W1 — the traversal gate needs the walk/swim verdict, not
            // just the pose. Read from the same `WaterContact` the character
            // system publishes for the player and the same swimlevel
            // predicate it decides on, so this can never report a swim state
            // the controller disagrees with.
            lines.push(
                match (
                    world.get::<byroredux_physics::CharacterController>(player),
                    world.get::<byroredux_core::ecs::components::water::WaterContact>(player),
                ) {
                    (Some(controller), Some(contact)) => {
                        let half_span = controller.half_height + controller.radius;
                        format!(
                            "  water=({}) swimming={} depth={:.2} fraction={:.3} \
                         submerged={} breath={:.1} flow={}",
                            if contact.submerged_fraction > 0.0 {
                                "wet"
                            } else {
                                "dry"
                            },
                            crate::systems::depth_reaches_swimlevel(contact.depth, half_span),
                            contact.depth,
                            contact.submerged_fraction,
                            contact.head_submerged,
                            controller.breath_remaining,
                            contact
                                .flow
                                .map(|flow| format!(
                                    "[{:.3},{:.3},{:.3}]@{:.1}",
                                    flow.direction[0],
                                    flow.direction[1],
                                    flow.direction[2],
                                    flow.speed
                                ))
                                .unwrap_or_else(|| "none".to_string()),
                        )
                    }
                    // No contact row at all: the player has never touched water
                    // this session (the character system writes one on first
                    // contact and retains it thereafter).
                    _ => "  water=(never) swimming=false".to_string(),
                },
            );
        }
        lines.push(match camera {
            Some(camera) => format!(
                "  camera=({:.2}, {:.2}, {:.2})",
                camera.x, camera.y, camera.z
            ),
            None => "  camera=none".to_string(),
        });
        lines.push(match look {
            Some((yaw, pitch)) => format!("  look=(yaw={yaw:.1}°, pitch={pitch:.1}°)"),
            None => "  look=none".to_string(),
        });
        lines.push(format!(
            "  input_hold_frames_remaining={}",
            crate::interaction::injected_hold_frames_remaining(world)
        ));
        CommandOutput::lines(lines)
    }
}

/// `player.view [first|third]` — switch the player camera view, or report it
/// with no argument. Same toggle the V key drives (`toggle_third_person`);
/// the command form exists so smoke gates and byro-dbg sessions can drive
/// the third-person view without raw-key injection.
pub(crate) struct PlayerViewCommand;
impl ConsoleCommand for PlayerViewCommand {
    fn name(&self) -> &str {
        "player.view"
    }

    fn description(&self) -> &str {
        "Show or switch the player camera view (first|third)"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let arg = args.trim().to_ascii_lowercase();
        if arg.is_empty() {
            let view = world
                .try_resource::<crate::player_body::PlayerCameraView>()
                .map(|view| format!("{:?}", *view))
                .unwrap_or_else(|| "unset".to_string());
            return CommandOutput::line(format!("player.view: {view}"));
        }
        let view = match arg.as_str() {
            "first" | "firstperson" | "1" => crate::player_body::PlayerCameraView::FirstPerson,
            "third" | "thirdperson" | "3" => crate::player_body::PlayerCameraView::ThirdPerson,
            other => {
                return CommandOutput::error(format!(
                    "player.view: unknown view '{other}' (expected first|third)"
                ))
            }
        };
        crate::player_body::set_player_view(world, view);
        CommandOutput::line(format!("player.view: {view:?}"))
    }
}

/// `player.body` — report the P3 player-body attach: root entity, mesh
/// count, first-person-hidden count, camera view, skeleton, and the
/// `NpcEquipmentPart` ownership stamps `equipment_appearance_system` matches
/// equip events against. The P3 player-body smoke gate's main assertion
/// surface.
pub(crate) struct PlayerBodyCommand;
impl ConsoleCommand for PlayerBodyCommand {
    fn name(&self) -> &str {
        "player.body"
    }

    fn description(&self) -> &str {
        "Report the assembled player body (root, meshes, view, equipment parts)"
    }

    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        CommandOutput::line(crate::player_body::status_line(world))
    }
}

/// `prid <entity_id>` — pick a reference (Bethesda console heritage).
///
/// Sets the world-scoped [`SelectedRef`] to the given entity so that
/// follow-up commands operate on it by default. Today's consumers:
/// `inspect` (no args), `cam.tp` (no args). The natural workflow:
///
/// ```text
/// byro> entities Inventory          # list NPCs with equip state
/// byro> prid 42                     # pick one
/// byro> cam.tp                      # frame it
/// byro> inspect                     # dump every component on it
/// byro> skin.coverage               # read coverage against this view
/// ```
///
/// With no arg, `prid` prints the current selection (`SelectedRef`
/// resource state). The selection is not implicitly cleared on cell
/// unload, so after a streaming unload it can name an entity that no
/// longer exists and follow-up commands simply find nothing.
///
/// #3375 — this note used to say "a re-issued generational `EntityId`
/// could re-bind to a new entity". That hazard does not exist:
/// `EntityId` is a bare `u32` and ids are **never recycled**
/// (`World::spawn` is monotonic, `despawn` does not reclaim, #372), so a
/// stale selection goes dead rather than silently re-pointing. The sharp
/// edge is a dangling selection, which matches Bethesda's own `prid`
/// semantics; an explicit clear-on-unload pass is still worth having.
pub(crate) struct PridCommand;
impl ConsoleCommand for PridCommand {
    fn name(&self) -> &str {
        "prid"
    }
    fn description(&self) -> &str {
        "Pick a reference for follow-up commands (usage: prid <entity_id>)"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let trimmed = args.trim();
        if trimmed.is_empty() {
            let Some(sel) = world.try_resource::<SelectedRef>() else {
                return CommandOutput::line("SelectedRef resource not present");
            };
            return match sel.0 {
                None => CommandOutput::line("no entity selected (usage: prid <entity_id>)"),
                Some(entity) => {
                    let name = resolve_entity_name(world, entity);
                    drop(sel);
                    CommandOutput::line(match name {
                        Some(n) => format!("selected: entity {entity} ({n})"),
                        None => format!("selected: entity {entity}"),
                    })
                }
            };
        }
        let Ok(target) = trimmed.parse::<EntityId>() else {
            return CommandOutput::line(format!(
                "prid: failed to parse entity id from `{trimmed}`"
            ));
        };
        // Validate the entity exists. Transform is the closest thing
        // to "every entity has it" in this ECS — placement roots,
        // NPCs, bones, cameras all carry one. A bone with only a
        // hierarchy parent + Name (rare) would fail this check;
        // that's a deliberately conservative bar to keep `prid` from
        // accepting typos silently. Falls back to GlobalTransform to
        // catch the bone case.
        let has_transform = world
            .query::<Transform>()
            .map(|q| q.contains(target))
            .unwrap_or(false);
        let has_global = world
            .query::<GlobalTransform>()
            .map(|q| q.contains(target))
            .unwrap_or(false);
        if !has_transform && !has_global {
            return CommandOutput::line(format!(
                "prid: entity {target} has no Transform/GlobalTransform — \
                 does it exist? (use `entities` to list)"
            ));
        }
        let Some(mut sel) = world.try_resource_mut::<SelectedRef>() else {
            return CommandOutput::line("SelectedRef resource not present");
        };
        sel.0 = Some(target);
        drop(sel);
        let name = resolve_entity_name(world, target);
        CommandOutput::line(match name {
            Some(n) => format!("selected: entity {target} ({n})"),
            None => format!("selected: entity {target}"),
        })
    }
}
/// `cam.where` — print the active camera's world position + yaw/pitch.
///
/// Use to capture the current viewpoint before teleporting elsewhere
/// so you can return to it (`cam.pos x y z`). Pairs with `skin.
/// coverage` for documenting which viewpoint produced a given coverage
/// reading.
pub(crate) struct CamWhereCommand;
impl ConsoleCommand for CamWhereCommand {
    fn name(&self) -> &str {
        "cam.where"
    }
    fn description(&self) -> &str {
        "Print active camera position + yaw/pitch (radians)"
    }
    fn execute(&self, world: &World, _args: &str) -> CommandOutput {
        let Some(active) = world.try_resource::<ActiveCamera>() else {
            return CommandOutput::line("ActiveCamera resource not present");
        };
        let cam_entity = active.0;
        drop(active);
        let pos = world
            .query::<Transform>()
            .and_then(|q| q.get(cam_entity).map(|t| t.translation));
        let Some(pos) = pos else {
            return CommandOutput::line(format!("Camera entity {cam_entity} has no Transform"));
        };
        let (yaw, pitch) = if let Some(input) = world.try_resource::<InputState>() {
            (input.yaw, input.pitch)
        } else {
            (0.0, 0.0)
        };
        CommandOutput::lines(vec![
            format!("Camera entity: {}", cam_entity),
            format!("  position: ({:.2}, {:.2}, {:.2})", pos.x, pos.y, pos.z),
            format!("  yaw:      {:.4} rad ({:.1}°)", yaw, yaw.to_degrees()),
            format!("  pitch:    {:.4} rad ({:.1}°)", pitch, pitch.to_degrees()),
        ])
    }
}
/// `near [radius]` — list entities with `GlobalTransform` within
/// `radius` units of the active camera, sorted by distance ascending.
/// Default radius 300; the cap on the result list is 30 rows.
///
/// Use when there's no raycast picker and you need to identify the
/// REFR you're looking at — walk close to it, run `near 100`, eyeball
/// the closest hits for matching `texture_path` / `material_path` /
/// `Name`, then `prid <entity_id>` for the full inspect. The native
/// REFR rotation chain `(rx, ry, rz)` is NOT directly visible from
/// this command — for that, follow up with `prid` and then look up
/// the source REFR in the ESM via `dump_prospector_saloon_refrs`-
/// style tooling.
///
/// Output columns: distance, entity_id, `Name` (or `Material`-derived
/// label), texture/material path (whichever populated first), pos.
pub(crate) struct NearCommand;
impl ConsoleCommand for NearCommand {
    fn name(&self) -> &str {
        "near"
    }
    fn description(&self) -> &str {
        "List entities near the camera, sorted by distance (usage: near [radius=300])"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let radius: f32 = args.trim().parse().unwrap_or(300.0);
        let Some(active) = world.try_resource::<ActiveCamera>() else {
            return CommandOutput::line("ActiveCamera resource not present");
        };
        let cam_entity = active.0;
        drop(active);
        let cam_pos = world
            .query::<Transform>()
            .and_then(|q| q.get(cam_entity).map(|t| t.translation));
        let Some(cam_pos) = cam_pos else {
            return CommandOutput::line(format!("Camera entity {cam_entity} has no Transform"));
        };
        let Some(gtq) = world.query::<GlobalTransform>() else {
            return CommandOutput::line("GlobalTransform storage not present");
        };
        let r2 = radius * radius;
        let mut hits: Vec<(f32, EntityId, Vec3)> = Vec::new();
        for (entity, gt) in gtq.iter() {
            if entity == cam_entity {
                continue;
            }
            let pos = gt.translation;
            let d2 = (pos - cam_pos).length_squared();
            if d2 <= r2 {
                hits.push((d2.sqrt(), entity, pos));
            }
        }
        drop(gtq);
        hits.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        if hits.is_empty() {
            return CommandOutput::line(format!(
                "no entities within {:.1} units of camera ({:.1},{:.1},{:.1})",
                radius, cam_pos.x, cam_pos.y, cam_pos.z
            ));
        }
        let take_n = 30.min(hits.len());
        let mut lines = Vec::with_capacity(take_n + 2);
        lines.push(format!(
            "camera at ({:.1},{:.1},{:.1}) — {} entities within {:.1} units \
             (showing nearest {}):",
            cam_pos.x,
            cam_pos.y,
            cam_pos.z,
            hits.len(),
            radius,
            take_n
        ));
        lines.push(format!(
            "{:>7}  {:>6}  {:<28}  {:<48}  {}",
            "dist", "id", "name", "tex/mat path", "position"
        ));
        for (dist, entity, pos) in hits.iter().take(take_n) {
            let name_str = resolve_entity_name(world, *entity).unwrap_or_else(|| "-".to_string());
            let path = world
                .get::<Material>(*entity)
                .and_then(|m| {
                    m.texture_path
                        .as_deref()
                        .or(m.material_path.as_deref())
                        .map(|s| s.to_string())
                })
                .unwrap_or_default();
            lines.push(format!(
                "{:>7.1}  {:>6}  {:<28.28}  {:<48.48}  ({:>+6.1},{:>+6.1},{:>+6.1})",
                dist, entity, name_str, path, pos.x, pos.y, pos.z
            ));
        }
        CommandOutput::lines(lines)
    }
}
/// `pick [count]` — ray-cast from the active camera along its forward
/// direction and list entities whose `WorldBound` sphere the ray
/// intersects, sorted by ray-parameter (closest first). Default count
/// 10.
///
/// Use this to identify "the thing I'm looking at" without the noise
/// of `near` (which lists everything within a radial sphere). Pair
/// with `mesh.info <id>` for the full inspect on the top hit.
///
/// Caveat: matches against bounding spheres only — a hit at the
/// nearest sphere's edge can register before a small geometry inside
/// a bigger sphere. The first 2-3 hits are usually what you want.
pub(crate) struct PickCommand;
impl ConsoleCommand for PickCommand {
    fn name(&self) -> &str {
        "pick"
    }
    fn description(&self) -> &str {
        "Ray-cast from camera forward; list entities the ray pierces (usage: pick [count=10])"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let count: usize = args.trim().parse().unwrap_or(10);
        let Some(active) = world.try_resource::<ActiveCamera>() else {
            return CommandOutput::line("ActiveCamera resource not present");
        };
        let cam_entity = active.0;
        drop(active);
        let cam_pos = world
            .query::<Transform>()
            .and_then(|q| q.get(cam_entity).map(|t| t.translation));
        let Some(cam_pos) = cam_pos else {
            return CommandOutput::line(format!("Camera entity {cam_entity} has no Transform"));
        };
        // Camera forward derived from InputState (yaw, pitch) the way
        // fly_camera_system computes it: forward = R_y(yaw)·R_x(pitch)·-Z.
        let (yaw, pitch) = world
            .try_resource::<InputState>()
            .map(|i| (i.yaw, i.pitch))
            .unwrap_or((0.0, 0.0));
        let cy = yaw.cos();
        let sy = yaw.sin();
        let cp = pitch.cos();
        let sp = pitch.sin();
        // forward = R_y(yaw) * R_x(pitch) * (0,0,-1)
        // R_x(pitch) * (0,0,-1) = (0, sin(pitch), -cos(pitch))
        // R_y(yaw)   * (0, sin(pitch), -cos(pitch)) =
        //   ( -sin(yaw)·cos(pitch), sin(pitch), -cos(yaw)·cos(pitch) )
        let forward = Vec3::new(-sy * cp, sp, -cy * cp);

        // Tier 1: proper WorldBound sphere — counts as a real hit.
        // Tier 2: GlobalTransform-only fallback — many entities ship
        // with `WorldBound::default()` (zero center, zero radius) when
        // the NIF importer didn't surface a usable local sphere. We
        // still want those entities in the pick list, so we synthesise
        // a 32-unit sphere at the entity's GlobalTransform.translation
        // (1 m at FNV scale — wide enough to catch a wall the camera
        // is hugging, tight enough to avoid grabbing the whole room).
        // Synthetic hits are flagged with `~` in the radius column so
        // the operator knows they're approximate, not authored.
        const SYNTH_RADIUS: f32 = 32.0;

        let Some(gtq) = world.query::<GlobalTransform>() else {
            return CommandOutput::line(
                "GlobalTransform storage not present (no entities to test against)",
            );
        };

        // Ray r(t) = cam_pos + t · forward; sphere center c, radius R.
        // Intersect when |r(t) - c|² = R². Quadratic in t:
        //   a = forward·forward = 1
        //   b = 2 · (cam_pos - c) · forward
        //   c = |cam_pos - c|² - R²
        // disc = b² - 4·a·c. disc >= 0 → at least one real root; take
        // the smaller positive root as the hit distance.
        let mut hits: Vec<(f32, EntityId, Vec3, f32, bool)> = Vec::new();
        for (entity, gt) in gtq.iter() {
            if entity == cam_entity {
                continue;
            }
            // Prefer authored WorldBound when present + non-degenerate.
            let (center, radius, synthetic) = match world.get::<WorldBound>(entity) {
                Some(wb) if wb.radius > 0.0 => (wb.center, wb.radius, false),
                _ => (gt.translation, SYNTH_RADIUS, true),
            };
            let oc = cam_pos - center;
            let b = 2.0 * oc.dot(forward);
            let cc = oc.length_squared() - radius * radius;
            let disc = b * b - 4.0 * cc;
            if disc < 0.0 {
                continue;
            }
            let sqrt_disc = disc.sqrt();
            let t0 = (-b - sqrt_disc) * 0.5;
            let t1 = (-b + sqrt_disc) * 0.5;
            // Pick the closer non-negative root. If both negative, the
            // sphere is entirely behind the camera — skip.
            let t = if t0 >= 0.0 {
                t0
            } else if t1 >= 0.0 {
                // Camera inside sphere — still counts as a hit but at
                // t=0 (we're inside it right now).
                0.0
            } else {
                continue;
            };
            hits.push((t, entity, center, radius, synthetic));
        }
        drop(gtq);
        hits.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        if hits.is_empty() {
            return CommandOutput::line(format!(
                "no WorldBound spheres along ray from ({:.1},{:.1},{:.1}) dir ({:+.3},{:+.3},{:+.3})",
                cam_pos.x, cam_pos.y, cam_pos.z, forward.x, forward.y, forward.z
            ));
        }
        let take_n = count.min(hits.len()).max(1);
        let mut lines = Vec::with_capacity(take_n + 2);
        lines.push(format!(
            "ray from ({:.1},{:.1},{:.1}) dir ({:+.3},{:+.3},{:+.3}) — \
             {} hits (top {}):",
            cam_pos.x,
            cam_pos.y,
            cam_pos.z,
            forward.x,
            forward.y,
            forward.z,
            hits.len(),
            take_n
        ));
        lines.push(format!(
            "{:>7}  {:>6}  {:<28}  {:<48}  {:>7}  {}",
            "t", "id", "name", "tex/mat path", "r", "sphere center"
        ));
        for (t, entity, center, radius, synthetic) in hits.iter().take(take_n) {
            let name_str = resolve_entity_name(world, *entity).unwrap_or_else(|| "-".to_string());
            let path = world
                .get::<Material>(*entity)
                .and_then(|m| {
                    m.texture_path
                        .as_deref()
                        .or(m.material_path.as_deref())
                        .map(|s| s.to_string())
                })
                .unwrap_or_default();
            let radius_str = if *synthetic {
                format!("~{:.0}", radius)
            } else {
                format!("{:.1}", radius)
            };
            lines.push(format!(
                "{:>7.1}  {:>6}  {:<28.28}  {:<48.48}  {:>7}  ({:>+6.1},{:>+6.1},{:>+6.1})",
                t, entity, name_str, path, radius_str, center.x, center.y, center.z
            ));
        }
        CommandOutput::lines(lines)
    }
}
/// `cam.pos x y z` — teleport the active camera to an absolute world
/// position (renderer Y-up). Leaves rotation untouched.
///
/// `fly_camera_system` early-returns when the mouse isn't captured
/// (the default for `--bench-hold`), so the new position persists
/// across frames. With mouse capture active the camera still moves
/// relative to WASD input, so this command sets the *anchor* for that
/// frame's worth of input rather than locking the camera in place.
///
/// #3800 — that reasoning covers `PlayerMode::FlyCam` only. In
/// `Character` mode the camera is not its own owner:
/// `camera_follow_system` rewrites its `Transform` and `GlobalTransform`
/// from the player body every Late-stage tick, so a camera-only write
/// here never survived to a rendered frame while this command still
/// reported success. The teleport therefore carries the player body too
/// — see [`carry_player_body_to_camera`].
pub(crate) struct CamPosCommand;
impl ConsoleCommand for CamPosCommand {
    fn name(&self) -> &str {
        "cam.pos"
    }
    fn description(&self) -> &str {
        "Teleport camera to absolute world position (usage: cam.pos x y z)"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let parts: Vec<&str> = args.split_whitespace().collect();
        if parts.len() != 3 {
            return CommandOutput::line("usage: cam.pos <x> <y> <z>  (renderer Y-up coordinates)");
        }
        let parse = |s: &str| -> Option<f32> { s.parse::<f32>().ok() };
        let (Some(x), Some(y), Some(z)) = (parse(parts[0]), parse(parts[1]), parse(parts[2]))
        else {
            return CommandOutput::line(format!(
                "cam.pos: failed to parse coordinates from `{args}`"
            ));
        };
        let position = Vec3::new(x, y, z);
        if !byroredux_physics::PhysicsWorld::translation_is_sane(position) {
            return CommandOutput::error(format!("cam.pos: refusing invalid position {position:?}"));
        }
        let Some(active) = world.try_resource::<ActiveCamera>() else {
            return CommandOutput::line("ActiveCamera resource not present");
        };
        let cam_entity = active.0;
        drop(active);
        // Scoped so the Transform write guard is released before
        // `carry_player_body_to_camera` takes its own read + write guards
        // on the same storage.
        {
            let Some(mut tq) = world.query_mut::<Transform>() else {
                return CommandOutput::line("Transform storage not present");
            };
            let Some(transform) = tq.get_mut(cam_entity) else {
                return CommandOutput::line(format!("Camera entity {cam_entity} has no Transform"));
            };
            transform.translation = position;
        }
        if crate::systems::carry_player_body_to_camera(world) {
            CommandOutput::line(format!(
                "Camera + player body teleported to ({x:.2}, {y:.2}, {z:.2}) \
                 (Character mode — the body falls to the floor beneath it; \
                 `cam.fly on` first to place the camera freely)"
            ))
        } else {
            CommandOutput::line(format!("Camera teleported to ({x:.2}, {y:.2}, {z:.2})"))
        }
    }
}
/// `cam.fly [on|off]` — switch between the fly camera and the character
/// body at runtime, the console form of the F key. In `Character` mode
/// `cam.pos` carries the body, which falls back to the floor (and a
/// camera lowered into the ground is pushed back out), so a capture that
/// needs the camera in the air, or at grass height, turns the fly camera
/// on first. `off` snaps the body under the camera and is refused when
/// there is no body (a `--fly` / `--mesh` boot). No argument reports the
/// mode.
pub(crate) struct CamFlyCommand;
impl ConsoleCommand for CamFlyCommand {
    fn name(&self) -> &str {
        "cam.fly"
    }
    fn description(&self) -> &str {
        "Switch the fly camera on or off (usage: cam.fly [on|off])"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        use crate::systems::PlayerMode;
        let want = match args.trim() {
            "" => None,
            "on" => Some(PlayerMode::FlyCam),
            "off" => Some(PlayerMode::Character),
            _ => return CommandOutput::line("usage: cam.fly [on|off]"),
        };
        if let Some(want) = want
            && !crate::systems::set_player_mode(world, want)
        {
            return CommandOutput::error(format!(
                "cam.fly: could not switch to {want:?} (no PlayerMode, or no player body to snap)"
            ));
        }
        let mode = world.try_resource::<PlayerMode>().map(|m| *m);
        CommandOutput::line(match mode {
            Some(PlayerMode::FlyCam) => "cam.fly: on (FlyCam — cam.pos places the camera freely)",
            Some(PlayerMode::Character) => "cam.fly: off (Character — the camera follows the body)",
            None => "cam.fly: no PlayerMode in this session",
        })
    }
}

/// `cam.tp <entity_id>` — teleport the active camera to look at the
/// given entity. The camera lands ~200 units back along the target's
/// -Z axis at +50 Y for a reasonable over-the-shoulder framing on
/// FNV / Skyrim+ NPCs (~100 unit tall humanoids).
///
/// Both `Transform.rotation` and `InputState.{yaw, pitch}` are
/// updated so the orientation survives the next `fly_camera_system`
/// tick even when the mouse is captured. The look direction already
/// survived `PlayerMode::Character` for the same reason —
/// `camera_follow_system` derives the camera's rotation from
/// `InputState` — but its *position* did not (#3800), so the teleport
/// carries the player body when the camera is pinned to it.
///
/// The natural usage with `skin.coverage`: spawn a multi-NPC cell with
/// `--bench-hold`, `cam.tp <npc_entity_id>` to frame the actor, then
/// `skin.coverage` reads the new viewpoint's dispatches_total.
pub(crate) struct CamTpCommand;
impl ConsoleCommand for CamTpCommand {
    fn name(&self) -> &str {
        "cam.tp"
    }
    fn description(&self) -> &str {
        "Teleport camera to look at entity (usage: cam.tp <entity_id>)"
    }
    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let trimmed = args.trim();
        let target_id = if trimmed.is_empty() {
            // Fall back to the picked reference (`prid <id>` workflow).
            // No selection AND no arg → user error, point them at the
            // shorter path.
            let Some(sel) = world.try_resource::<SelectedRef>() else {
                return CommandOutput::line("SelectedRef resource not present");
            };
            let Some(id) = sel.0 else {
                return CommandOutput::line(
                    "usage: cam.tp <entity_id>  (or `prid <id>` then `cam.tp`)",
                );
            };
            id
        } else {
            let Ok(id) = trimmed.parse::<EntityId>() else {
                return CommandOutput::line(format!(
                    "cam.tp: failed to parse entity id from `{trimmed}`"
                ));
            };
            id
        };
        let Some(active) = world.try_resource::<ActiveCamera>() else {
            return CommandOutput::line("ActiveCamera resource not present");
        };
        let cam_entity = active.0;
        drop(active);
        // Read the target's world position. GlobalTransform is updated
        // by `transform_propagation_system` each frame — for entities
        // freshly spawned this frame the value may still be the
        // identity-default, but for cell-stable entities it's the
        // resolved position. Read-only — no lock contention with the
        // mutate below.
        let target_pos = world
            .query::<GlobalTransform>()
            .and_then(|q| q.get(target_id).map(|gt| gt.translation));
        let Some(target_pos) = target_pos else {
            return CommandOutput::line(format!(
                "Entity {target_id} has no GlobalTransform (does it exist? `entities` to list)"
            ));
        };
        // Land ~200 units back + 50 up. World-space offset, not local
        // — keeps the over-the-shoulder framing predictable regardless
        // of the target's own orientation.
        let camera_pos = target_pos + Vec3::new(0.0, 50.0, 200.0);
        let (yaw, pitch) = look_at_yaw_pitch(camera_pos, target_pos);
        let rotation = crate::systems::camera_look_rotation(yaw, pitch);
        // Apply Transform mutation under its own scope so the input-
        // state mutation doesn't hold two write guards simultaneously.
        {
            let Some(mut tq) = world.query_mut::<Transform>() else {
                return CommandOutput::line("Transform storage not present");
            };
            let Some(transform) = tq.get_mut(cam_entity) else {
                return CommandOutput::line(format!("Camera entity {cam_entity} has no Transform"));
            };
            transform.translation = camera_pos;
            transform.rotation = rotation;
        }
        // Sync InputState so the next fly_camera tick under mouse
        // capture reads back the same yaw/pitch instead of overwriting
        // the look direction with stale accumulator values.
        if let Some(mut input) = world.try_resource_mut::<InputState>() {
            input.yaw = yaw;
            input.pitch = pitch;
        }
        // #3800 — in Character mode the camera pose is owned by the player
        // body; carry the body so the framing this command just computed
        // survives `camera_follow_system`'s next tick.
        let carried_body = crate::systems::carry_player_body_to_camera(world);
        CommandOutput::lines(vec![
            format!(
                "Camera teleported to look at entity {target_id} at \
                 ({:.2}, {:.2}, {:.2})",
                target_pos.x, target_pos.y, target_pos.z,
            ),
            format!(
                "  camera now at ({:.2}, {:.2}, {:.2}) yaw {:.1}° pitch {:.1}°{}",
                camera_pos.x,
                camera_pos.y,
                camera_pos.z,
                yaw.to_degrees(),
                pitch.to_degrees(),
                if carried_body {
                    "  (player body carried along; it falls to the floor beneath)"
                } else {
                    ""
                },
            ),
        ])
    }
}

#[cfg(test)]
mod combat_status_tests {
    use super::*;

    #[test]
    fn combat_status_player_reports_the_players_own_share() {
        let entry = |target| crate::combat::CombatTraceEntry {
            target: Some(target),
            incoming: 1.0,
            damage: 1.0,
            health_before: None,
            health_after: None,
            killed: false,
            outcome: String::new(),
        };
        let mut world = World::new();
        world.insert_resource(crate::combat::CombatState {
            hits_landed: 5,
            kills: 1,
            last: Some(entry(7)),
            player_hits: 2,
            player_last: Some(entry(9)),
            ..Default::default()
        });
        let session = CombatStatusCommand.execute(&world, "").lines.join("\n");
        assert!(session.contains("hits=5 kills=1") && session.contains("last_target=7 "), "{session}");
        let player = CombatStatusCommand.execute(&world, "player").lines.join("\n");
        assert!(player.contains("hits=2 kills=0") && player.contains("last_target=9 "), "{player}");
    }

    #[test]
    fn cam_fly_switches_to_the_fly_camera_and_reports_the_mode() {
        use crate::systems::PlayerMode;
        let world = World::new();
        assert!(CamFlyCommand.execute(&world, "").lines.join("\n").contains("no PlayerMode"));

        let mut world = World::new();
        world.insert_resource(PlayerMode::Character);
        let out = CamFlyCommand.execute(&world, "on").lines.join("\n");
        assert!(out.contains("cam.fly: on"), "{out}");
        assert_eq!(*world.resource::<PlayerMode>(), PlayerMode::FlyCam);
        // Already on: a no-op that still reports.
        assert!(CamFlyCommand.execute(&world, "on").lines.join("\n").contains("cam.fly: on"));
        assert!(CamFlyCommand.execute(&world, "sideways").lines.join("\n").contains("usage"));
    }

    #[test]
    fn cam_fly_off_without_a_body_stays_in_the_fly_camera() {
        use crate::systems::PlayerMode;
        let mut world = World::new();
        world.insert_resource(PlayerMode::FlyCam);
        let out = CamFlyCommand.execute(&world, "off").lines.join("\n");
        assert!(out.contains("could not switch"), "{out}");
        assert_eq!(*world.resource::<PlayerMode>(), PlayerMode::FlyCam);
    }

    #[test]
    fn cam_pos_rejects_non_finite_coordinates_without_moving_camera() {
        let mut world = World::new();
        let camera = world.spawn();
        let initial = Vec3::new(10.0, 20.0, 30.0);
        world.insert_resource(ActiveCamera(camera));
        world.insert(camera, Transform::from_translation(initial));

        let output = CamPosCommand.execute(&world, "NaN 0 0");

        assert!(output.lines.join("\n").contains("refusing invalid position"));
        assert_eq!(world.get::<Transform>(camera).unwrap().translation, initial);
    }

    #[test]
    fn rounded_zero_is_not_reported_as_cooldown_ready() {
        let mut world = World::new();
        world.register::<crate::combat::MeleeState>();
        let player = world.spawn();
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        world.insert(
            player,
            crate::combat::MeleeState {
                cooldown_remaining: 0.0004,
                ..Default::default()
            },
        );
        let output = CombatStatusCommand.execute(&world, "").lines.join("\n");
        assert!(output.contains("cooldown=0.000"));
        assert!(output.contains("cooldown_ready=false"));
        world.insert(player, crate::combat::MeleeState::default());
        let output = CombatStatusCommand.execute(&world, "").lines.join("\n");
        assert!(output.contains("cooldown_ready=true"));
    }

    #[test]
    fn missing_player_melee_state_is_not_ready() {
        let output = CombatStatusCommand
            .execute(&World::new(), "")
            .lines
            .join("\n");
        assert!(output.contains("cooldown_ready=false"));
    }
}
