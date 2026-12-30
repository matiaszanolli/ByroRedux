//! M28.5 — Kinematic character controller.
//!
//! Drives the player body with gravity + collide-and-slide + jump,
//! and pins the active camera to the body's head joint. Replaces the
//! M28 Phase 1 dynamic-body attempt that fought
//! `physics_sync_system` Phase 4 over Transform writes.
//!
//! Layout:
//!   - [`character_controller_system`] — Stage::PrePhysics, dispatched by
//!     `player_controller_system` (MOT-SIM-007). WASD →
//!     desired horizontal motion + gravity-integrated vertical motion
//!     → Rapier's `KinematicCharacterController.move_shape` →
//!     corrected motion → Transform + Rapier kinematic next-position.
//!   - [`camera_follow_system`] — Stage::Late (after
//!     `physics_sync_system` settles the body). Camera position =
//!     body Transform + `eye_height * Y`; rotation from
//!     `InputState.yaw + .pitch`.
//!
//! Both systems early-return when [`PlayerEntity`] is unset (engine
//! booted in fly-cam mode or pre-character-spawn), so registration is
//! safe even in modes that don't use the character rig.

use byroredux_core::ecs::components::actor_state::Dead;
use byroredux_core::ecs::components::actor_values::{ActorValues, ActorVitals};
use byroredux_core::ecs::components::water::{
    WaterContact, WaterCurrentVolume, WaterFlow, WaterPlane, WaterSurfaceMesh, WaterVolume,
};
use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::{ActiveCamera, GlobalTransform, TotalTime, Transform, World};
use byroredux_core::math::{Quat, Vec3};

use crate::components::InputState;
use crate::interaction::{ActionState, InputAction};

// #6714 — `PlayerEntity` lives in `components::player` so the render collector can read it
// without naming `systems`; the path stays valid here for the systems that already use it.
pub(crate) use crate::components::PlayerEntity;

/// Engine-wide mode flag. Set at scene-setup based on CLI flags +
/// scene type (interior cell / exterior grid → Character;
/// `--mesh` / `--tree` / `--fly` → FlyCam).
///
/// Used by `fly_camera_system` (gates itself off when Character) and
/// `character_controller_system` / `camera_follow_system` (gates
/// themselves off when FlyCam).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum PlayerMode {
    /// Default — original free-fly camera. No gravity, no collision.
    #[default]
    FlyCam,
    /// M28.5 kinematic character + gravity + camera-follows-body.
    Character,
}

impl Resource for PlayerMode {}

/// M27 Phase 3 — single Stage::PrePhysics entry point for player control.
///
/// Branches on [`PlayerMode`] and dispatches to either
/// [`super::fly_camera_system`] or [`character_controller_system`]. The
/// two bodies are runtime-mutually-exclusive: each early-returns on
/// the wrong mode, so registering them as separate parallel-stage
/// systems made the scheduler's access analyzer pair them up and
/// surface a `Transform` + `PhysicsWorld` `WriteWrite` conflict that
/// is structurally impossible at runtime. Folding them under one
/// dispatcher removes the conflict cleanly without changing semantics
/// — the inner systems keep their identities + unit-testability and
/// run exactly as before, just through one indirection.
///
/// Access (declared at its registration under `byroredux/src/boot/schedule/`,
/// reached from `build_scheduler`) is the union of the two inner systems' accesses.
/// The `PlayerMode` read here is itself part of that union.
pub(crate) fn player_controller_system(world: &World, dt: f32) {
    let mode = world
        .try_resource::<PlayerMode>()
        .map(|r| *r)
        .unwrap_or_default();
    match mode {
        PlayerMode::FlyCam => super::fly_camera_system(world, dt),
        PlayerMode::Character => character_controller_system(world, dt),
    }
}

/// #4701 — the one gate every non-movement player-input consumer checks
/// (attack, activate, loot, equip, consume): a `Dead` player does none of
/// them. Movement has its own `Dead` early-out in
/// [`character_controller_system`]. No player entity (fly-cam, tests)
/// leaves the decision to each consumer's own player lookup.
pub(crate) fn player_can_act(world: &World) -> bool {
    PlayerEntity::get(world)
        .is_none_or(|player| world.get::<Dead>(player).is_none())
        // #6350 — while any VATS mode is active, normal attack/activate
        // input is suppressed: attacks arrive through the VATS queue, not
        // the live key. The mode machine itself checks this gate BEFORE
        // entering, so the enter edge is unaffected.
        && world
            .try_resource::<crate::components::VatsState>()
            .is_none_or(|vats| vats.mode == crate::components::VatsMode::None)
}

/// #7337 — [`player_can_act`] plus the script's lock on combat controls: a
/// `DisablePlayerControls` that selects fighting (CK *Game.DisablePlayerControls*
/// `abFighting`, "the player's combat controls"; GECK FightingFlag; FO4/Starfield's
/// `InputEnableLayer` `Fighting` control folds into the same field) stops the
/// swing, the block, readying a weapon, the bow, the cast and iron sights.
pub(crate) fn player_may_fight(world: &World) -> bool {
    player_can_act(world)
        && world
            .try_resource::<byroredux_scripting::PlayerControlState>()
            .is_none_or(|controls| controls.fighting_enabled)
}

/// #7337 — [`player_can_act`] plus the script's lock on activation (CK
/// `abActivate`, "the ability for player to activate objects"; the GECK's
/// MovementFlag and the CS's bare `DisablePlayerControls` take it too, mapped in
/// `obscript_effects/actor_state.rs`).
pub(crate) fn player_may_activate(world: &World) -> bool {
    player_can_act(world)
        && world
            .try_resource::<byroredux_scripting::PlayerControlState>()
            .is_none_or(|controls| controls.activation_enabled)
}

/// Keep the player's `Background` race and class on the choices saved with the character
/// ([`CharacterIdentity`](byroredux_core::character::CharacterIdentity)): the race chosen in character creation, and
/// the class a script gave the player (`SetClass`, #7348). `Background` is re-created with the actor from its record
/// and not saved; the identity is saved, so after a load (or the chargen screen) this puts the choices back where every
/// reader (`GetIsRace`, `GetPlayerRace`, the alias and crime rules, the skill-use classes) looks. A 0 is no choice and
/// leaves the field alone. Writes only on a change.
pub(crate) fn player_identity_sync_system(world: &World, _dt: f32) {
    let Some(player) = PlayerEntity::get(world) else {
        return;
    };
    let Some((race, class)) = world
        .get::<byroredux_core::character::CharacterIdentity>(player)
        .map(|identity| ((identity.race_form_id != 0).then_some(identity.race_form_id), (identity.class_form_id != 0).then_some(identity.class_form_id)))
        .filter(|(race, class)| race.is_some() || class.is_some())
    else {
        return;
    };
    let mut race_put_back = None;
    {
        let Some(mut backgrounds) = world.query_mut::<byroredux_core::character::Background>() else {
            return;
        };
        match backgrounds.get_mut(player) {
            Some(background) => {
                if let Some(race) = race.filter(|race| background.race_form_id != *race) {
                    background.race_form_id = race;
                    race_put_back = Some(race);
                }
                if let Some(class) = class.filter(|class| background.class_form_id != *class) {
                    background.class_form_id = class;
                }
            }
            None => {
                backgrounds.insert(
                    player,
                    byroredux_core::character::Background { race_form_id: race.unwrap_or(0), class_form_id: class.unwrap_or(0) },
                );
                race_put_back = race;
            }
        }
    }
    // A race that differs from the record's after a load (character creation moved the values and
    // spells with it, and the save carries them): the racial spell set is not saved (#7828).
    if let Some(race) = race_put_back {
        crate::inventory::restamp_race_spells(world, player, race);
    }
}

/// #5039 — keep the player's stamped `PlayerOnly` pools (Health, AP, …)
/// equal to their formulas as the inputs move. #4674 stamps them into the
/// base layer so every `ActorValues::current` reader sees them. Without a
/// refresh, an Endurance/Agility ability (`magic::add_spell`), `setav`/`modav`,
/// the SDK's `ActorValueOperation` or a level change left them frozen at the
/// spawn value. Writer-agnostic by design: the next attribute writer (level-up,
/// XP) needs no hook of its own.
///
/// No `CharacterLevel` → nothing to evaluate against, so no refresh rather
/// than an invented level. Lock order is `CharacterRuleset` → `ActorValues`,
/// the canonical direction (#3441).
pub(crate) fn player_derived_stats_system(world: &World, _dt: f32) {
    let Some(player) = PlayerEntity::get(world)
    else {
        return;
    };
    let Some(level) = world
        .get::<byroredux_core::character::CharacterLevel>(player)
        .map(|level| level.level)
    else {
        return;
    };
    let Some(ruleset) = world.try_resource::<byroredux_core::character::CharacterRuleset>() else {
        return;
    };
    let Some(mut values) = world.query_mut::<ActorValues>() else {
        return;
    };
    if let Some(values) = values.get_mut(player) {
        ruleset.refresh_player_only_bases(values, level);
    }
}

fn player_accepts_movement_input(world: &World, player: EntityId) -> bool {
    let controls_allow_movement = world
        .try_resource::<byroredux_scripting::PlayerControlState>()
        .map(|controls| controls.movement_enabled && !controls.ai_driven)
        .unwrap_or(true);
    let restrained = world
        .get::<byroredux_scripting::ActorControlState>(player)
        .is_some_and(|state| state.restrained);
    // #6350 — the world is frozen solid inside VATS; live movement input
    // is part of what's frozen (vanilla locks the player in place while
    // targeting).
    let in_vats = world
        .try_resource::<crate::components::VatsState>()
        .is_some_and(|vats| vats.mode != crate::components::VatsMode::None);
    controls_allow_movement && !restrained && !in_vats
}

/// #7281 — whether the player's movement keys move its body this frame:
/// Character mode, alive, and accepting input. These are the gates
/// [`character_controller_system`] applies before it reads a key; the
/// skill-use stance emitter reads them too, so a key held while the body
/// cannot move (dead, fly camera, restrained, VATS) banks no skill use.
pub(crate) fn player_movement_input_drives_body(world: &World, player: EntityId) -> bool {
    let mode = world
        .try_resource::<PlayerMode>()
        .map(|r| *r)
        .unwrap_or_default();
    mode == PlayerMode::Character
        && world.get::<Dead>(player).is_none()
        && player_accepts_movement_input(world, player)
}

/// Drive the kinematic character body forward one frame.
///
/// Reads:
///   - [`PlayerEntity`] resource (target body entity)
///   - [`PlayerMode`] resource (early-return on FlyCam)
///   - [`InputState`] (yaw for movement alignment)
///   - [`ActionState`] (movement, jump, and sprint gameplay intents)
///   - The body's `Transform` (current world position)
///   - The body's `byroredux_physics::CharacterController` (state + params)
///   - The body's `byroredux_physics::RapierHandles` (collider id to exclude)
///   - The `PhysicsWorld` resource (KCC.move_shape against world colliders)
///
/// Writes:
///   - Body `Transform.translation` (new world position)
///   - Body `CharacterController.{vertical_velocity, is_grounded, wants_jump}`
///   - Rapier body's `set_next_kinematic_translation` (so the
///     simulation knows the player is there for other bodies' queries)
pub(crate) fn character_controller_system(world: &World, dt: f32) {
    if dt <= 0.0 {
        return;
    }
    // M28.5 — clamp dt at 1/30 s (33 ms). The first scheduler tick
    // after engine boot ships a `dt` equal to "wall-clock from App
    // construction to first frame" — for a Whiterun cell load that's
    // ~8 seconds of BSA decode + NIF parse + Vulkan upload. Without
    // the clamp, gravity × dt = -1373 × 8 = -11000 BU/s, instantly
    // capped at terminal velocity -2000, producing a -15 700 BU
    // first-frame translation. Character ends up 15 km below the
    // cell with no chance of recovery, camera follows, user sees a
    // black screen. Bethesda engines do the same clamp for the same
    // reason (a frame hitch should never teleport the player across
    // a room).
    //
    // 1/30 s is a reasonable cap — frames above that are perceived
    // as hitches anyway, and the simulation behaviour for any frame
    // taking >33 ms degrades to "freeze for one tick", not "teleport".
    // #2886 — the clamp value lives on `CharacterController` so the preset's
    // own invariant test can state the terminal-velocity bound in velocity
    // units instead of comparing against a bare acceleration.
    let frame_seconds = dt;
    let dt = dt.min(byroredux_physics::CharacterController::MAX_FRAME_DT);
    let mode = world
        .try_resource::<PlayerMode>()
        .map(|r| *r)
        .unwrap_or_default();
    if mode != PlayerMode::Character {
        return;
    }
    let Some(player_entity) = PlayerEntity::get(world) else {
        return;
    };
    if world.get::<Dead>(player_entity).is_some() {
        return;
    }

    // Papyrus startup fragments can independently disable movement, hand the
    // player to AI, or restrain the actor. Keep gravity/collision ticking in
    // all three cases; only suppress user-authored horizontal/jump intent.
    let accepts_movement_input = player_accepts_movement_input(world, player_entity);
    // M47.2 — over-encumbrance slows the player or takes the sprint away.
    let (encumbrance_speed, sprint_allowed) = world
        .try_resource::<crate::encumbrance::PlayerEncumbrance>()
        .map_or((1.0, true), |encumbrance| encumbrance.movement());

    // Pitch as well as yaw: a swimmer's movement is rotated by both
    // (WATAL W1, reference OpenMW `movementsolver.cpp:161-165`), so the look
    // axis a walker only ever sends to the camera becomes a movement input
    // the moment the capsule drops below swimlevel.
    let (yaw, pitch, observe_sweep) = world
        .try_resource::<InputState>()
        .map(|input| (input.yaw, input.pitch, crate::input_actions::replay::observes_sweep(&input)))
        .unwrap_or_default();
    let Some(actions) = world.try_resource::<ActionState>() else {
        return;
    };
    let mut move_dir = Vec3::ZERO;
    if accepts_movement_input && actions.is_held(InputAction::MoveForward) {
        move_dir.z += 1.0;
    }
    if accepts_movement_input && actions.is_held(InputAction::MoveBackward) {
        move_dir.z -= 1.0;
    }
    if accepts_movement_input && actions.is_held(InputAction::StrafeLeft) {
        move_dir.x -= 1.0;
    }
    if accepts_movement_input && actions.is_held(InputAction::StrafeRight) {
        move_dir.x += 1.0;
    }
    let want_jump_now = accepts_movement_input && actions.is_held(InputAction::Jump);
    let want_sprint =
        accepts_movement_input && sprint_allowed && actions.is_held(InputAction::Sprint);
    drop(actions);

    // Snapshot character params + current state.
    let (controller, current_pos, collider_handle, body_handle) = {
        let Some(cq) = world.query::<byroredux_physics::CharacterController>() else {
            return;
        };
        let Some(c) = cq.get(player_entity).copied() else {
            return;
        };
        // The `Transform` read guard is dropped (block ends) before
        // `RapierHandles` is acquired below — `pull_dynamic` (`sync.rs`)
        // acquires the reverse pair (`RapierHandles`/`RigidBodyData` held
        // across a `Transform` *write*), so overlapping the two orders
        // here would be an ABBA risk (#2135).
        let pos = {
            let Some(tq) = world.query::<Transform>() else {
                return;
            };
            let Some(t) = tq.get(player_entity) else {
                return;
            };
            t.translation
        };
        let handles = world
            .query::<byroredux_physics::RapierHandles>()
            .and_then(|q| q.get(player_entity).copied());
        let (col, body) = handles.map(|h| (h.collider, h.body)).unzip();
        (c, pos, col, body)
    };

    // Kinematic actors do not participate in the dynamic-body buoyancy pass.
    // Sample the same authored AABB here so the player gets a stable swim
    // state instead of continuing terrestrial gravity through a lake or river.
    // The snapshot is completed before borrowing PhysicsWorld below, keeping
    // ECS query guards out of the physics lock interval.
    //
    // #5129 — the placed current marker is resolved on its own, before and
    // independently of the plane columns, the same way the dynamic path
    // resolves `current_flow` apart from `surface`: a swim state needs a
    // plane, a current does not.
    let marker_flow = placed_current_flow_at(world, current_pos);
    let water_contact = player_water_state(
        world,
        current_pos,
        controller.half_height + controller.radius,
    );
    // Match the OpenMW swimlevel convention: merely wetting the capsule's
    // feet does not switch the controller from walking to swimming. The
    // center must pass the engine-defined fraction of the capsule height;
    // surface waves are already included in `surface_y`.
    let head_submerged = water_contact
        .map(|state| current_pos.y + controller.eye_height <= state.surface_y)
        .unwrap_or(false);
    let swim = water_contact.filter(|state| {
        swimlevel_reached(
            current_pos.y,
            state.surface_y,
            controller.half_height + controller.radius,
        )
    });
    // Last frame's swim state, recovered from the contact this system itself
    // retained (see the `WaterContact` write at the end). The reference zeroes
    // vertical carry on *every* below-swimlevel frame
    // (`movementsolver.cpp:427-428`), so by the time an actor climbs out of a
    // lake its inertia is already zero. Ours is not: while swimming
    // `vertical_velocity` holds the buoyancy spring's own state, and handing
    // that to `integrate_vertical` on the exit frame launches the player off
    // the shoreline (rising spring) or slams them into it (sinking spring).
    let was_swimming = world
        .get::<WaterContact>(player_entity)
        .is_some_and(|contact| {
            depth_reaches_swimlevel(contact.depth, controller.half_height + controller.radius)
        });
    let (breath_remaining, drowning_damage) = advance_breath(
        controller.breath_remaining,
        controller.drowning_damage_accumulator,
        head_submerged,
        dt,
    );

    // Compute the desired horizontal motion in world-space, yaw-aligned.
    // The helper normalises the WASD vector before scaling so diagonal
    // strafe doesn't go √2× faster than pure forward.
    // VATS-LIMB-006 - a crippled leg slows the player as the load order's settings define.
    // M65 (SNK-STN-005, -006) — the sneak stance scales walking and, with Sprint held, running.
    let sneaking = world.has::<byroredux_core::ecs::components::Sneaking>(player_entity);
    let stance_mult = crate::systems::stance::stance_speed_mult(
        sneaking,
        want_sprint,
        world.try_resource::<byroredux_core::character::SneakMovement>().as_deref(),
    );
    // FNV *Modify Run Speed* (Travel Light): running only, like the perk's own words.
    let run_perks = if want_sprint {
        byroredux_scripting::perk_entry_points::compose_run_speed_mult(world, player_entity)
    } else {
        1.0
    };
    // #8142 — FNV *Modify Aiming Move Speed* (Run 'n Gun): while the aim button holds a firearm, the
    // composed hook multiplies the player's movement speed. A non-positive result is ignored.
    let aiming_mult = if world
        .try_resource::<crate::systems::iron_sights::IronSightsState>()
        .is_some_and(|state| state.aiming)
    {
        let mult = byroredux_scripting::perk_entry_points::compose_aiming_move_speed(world, player_entity, 1.0);
        if mult.is_finite() && mult > 0.0 { mult } else { 1.0 }
    } else {
        1.0
    };
    let speed_mul = (if want_sprint { 2.0 * run_perks } else { 1.0 })
        * encumbrance_speed
        * stance_mult
        * aiming_mult
        * crate::limbs::locomotion_mult(world, player_entity);
    // Swimming takes the pitched 3D form; walking keeps the yaw-only one. The
    // vertical share is kept separate so it can be added to the buoyancy
    // spring's own motion and clamped against the surface as one quantity.
    let (mut horizontal_translation, swim_input_vertical) = match swim {
        Some(_) => {
            let motion = swim_motion(yaw, pitch, move_dir, controller.move_speed * speed_mul, dt);
            (Vec3::new(motion.x, 0.0, motion.z), motion.y)
        }
        None => (
            horizontal_motion(yaw, move_dir, controller.move_speed * speed_mul, dt),
            0.0,
        ),
    };
    horizontal_translation += player_current_drift(swim.as_ref(), marker_flow, dt);

    // Integrate gravity into a fresh local vertical_velocity. Then
    // apply the jump impulse if requested + allowed (grounded +
    // not-already-pressed — see `wants_jump` latch on the controller).
    let jump_fired =
        want_jump_now && (controller.is_grounded || swim.is_some()) && !controller.wants_jump;
    if jump_fired && swim.is_none() {
        // #7051 — UESP: "each jump or dodge" feeds Acrobatics (Oblivion; other rulesets queue nothing).
        crate::skill_use_emit::on_jump(world);
    }
    let vertical_velocity = match swim {
        Some(state) => swim_vertical_velocity(
            controller.vertical_velocity,
            current_pos.y,
            state.surface_y,
            controller.half_height + controller.radius,
            state.fraction,
            dt,
            controller.jump_velocity,
            jump_fired,
            swim_input_vertical.abs() > f32::EPSILON,
        ),
        None => integrate_vertical(
            terrestrial_carry_velocity(controller.vertical_velocity, was_swimming),
            controller.gravity,
            controller.terminal_velocity,
            dt,
            controller.jump_velocity,
            jump_fired,
        ),
    };

    // M28.5 follow-up — when grounded and not jumping, send a small
    // *fixed* downward probe instead of the gravity-integrated motion.
    // The integrated motion is `g * dt² = -23 * dt = ~-0.4 BU` per
    // 60 fps frame, which the KCC tries to satisfy via collide-and-
    // slide; numerical drift on inclined floor TriMeshes lets the
    // character creep down 0.05 BU/frame even while reported grounded.
    // After ~800 frames that's a 40 BU sink, by which point the
    // capsule's lower edge has slipped past a floor tile and snap-to-
    // ground fails. Replacing the integration with a `step_height`-
    // tall downward probe keeps `snap_to_ground` engaged every frame
    // (Rapier triggers snap on grounded→airborne transitions) without
    // accumulating any velocity that would survive landing. This is
    // the Bethesda-engine convention: gravity is suppressed while
    // grounded; only the falling-edge of ground contact unlocks it.
    // #2857 — the probe must be bounded by the ACTUAL support surface, not
    // sent as an unclamped fixed `-step_height`.
    //
    // The KCC resolves motion by sweeping the capsule along the requested
    // direction with `target_distance = offset`. A grounded capsule rests
    // ~`offset` above its floor, i.e. already inside that band, and in that
    // configuration parry's cast against a CONVEX primitive frequently
    // reports no interference at all — whereupon rapier's "No interference
    // along the path" branch applies the ENTIRE requested translation and
    // `break`s (rapier 0.22 `character_controller.rs:317-322`; in 0.36 that
    // branch is `character_controller.rs:401-412` and additionally runs the
    // grounded check on the result, which is what #3799 needed, but it still
    // applies the whole translation — #5559). A fixed -32 BU request therefore drove the
    // capsule 32 BU/frame straight through solid `BhkBoxShape` floors and
    // every synthesized packed-Havok AABB proxy, staying `grounded` for 2-3
    // frames (post-loop `snap_to_ground` re-asserts it) before free-falling
    // out of the world. TriMesh floors happen to be immune, which is why
    // interiors mostly worked and this survived. Measured: 48/80 convex
    // configurations sank; whether it fires is selected by the collider's
    // absolute world Y, so it reads as intermittent.
    //
    // Bounding the request alone is not enough — any positive amount walks
    // the capsule down over successive frames once the cast stops clamping.
    // So measure the gap to the real support first and ask for exactly that,
    // which keeps `snap_to_ground` engaged (the anti-drift property the fixed
    // probe existed for) while making tunnelling arithmetically impossible.
    let kcc_offset = world
        .try_resource::<byroredux_physics::ContactConfig>()
        .map(|r| r.kcc_offset_bu)
        .unwrap_or(byroredux_physics::ContactConfig::DEFAULT.kcc_offset_bu);
    let pw = world.resource::<byroredux_physics::PhysicsWorld>();
    // #3799 — the probe below is the only query in this system that can see
    // the floor a *resting* capsule is standing on; remember its answer so
    // the post-move ground-contact resolve can use it. See
    // [`resolve_ground_contact`] for why the KCC's own verdict is not
    // sufficient on its own.
    let mut probe_found_support = false;
    let probe_enabled = support_probe_enabled(swim.is_some(), controller.is_grounded, jump_fired);
    let desired_vertical = if probe_enabled {
        // Probe down for the surface the capsule is standing on. The player's
        // own body must be excluded or the sweep instantly self-hits (#2859).
        //
        // #3971 — the *unfiltered* form on purpose, but only for the
        // correction. This was the sole production caller of
        // `cast_capsule_down` (every other floor probe in the engine — the
        // cold-start spawn ladder, the door-arrival ladder, `phys.census` —
        // uses the walkable-filtered form, #2193), and since #3799 promoted
        // its answer to a co-authority on `is_grounded` the unscreened hit
        // also decided the frame's ground-contact bit. On a face steeper than
        // `max_slope_climb_deg` — routine on Skyrim/FNV/FO3 exterior rock and
        // terrain — that read grounded on 100% of frames instead of ~50%, so
        // jump stayed available on a slope `plan_character_spawn` would refuse
        // to stand the player on at all.
        //
        // The split below is the resolution: `correction` keeps the raw hit
        // (it is an anti-drift clamp toward whatever the capsule is resting
        // against, and screening it would reintroduce the 0.05 BU/frame creep
        // the probe exists to cancel), while `probe_found_support` — the half
        // that feeds `resolve_ground_contact` and therefore jump input — is
        // gated on the walkable normal. It stays *stricter* than the KCC's own
        // `result.grounded` (rapier accepts anything within 89.94° of up),
        // which is the right asymmetry for an OR: the probe may only ADD
        // ground contact the KCC missed, so it must not add contact on a
        // surface the engine's own spawn policy calls unstandable.
        let support = pw.cast_capsule_down_surface_and_normal(
            current_pos,
            controller.half_height,
            controller.radius,
            controller.step_height + kcc_offset.max(0.0),
            body_handle,
        );
        match support {
            Some((surface_y, normal_y)) => {
                probe_found_support =
                    normal_y.abs() >= crate::scene::min_walkable_normal_y(controller);
                // Move exactly to resting contact — `offset` above the
                // support — and no further. Signed on purpose: correcting
                // a capsule that has crept slightly BELOW the contact band
                // is the anti-drift property the old fixed probe provided
                // (via the KCC clamping -32 back to the offset every frame),
                // and losing it would reintroduce the 0.05 BU/frame creep on
                // inclined TriMeshes that the probe was added for. Bounded
                // below by `step_height` so a legitimate step-down still
                // resolves in one frame, and above by `offset` so the
                // correction can never launch the capsule.
                let feet_y = current_pos.y - controller.half_height - controller.radius;
                let offset = kcc_offset.max(0.0);
                let correction = -(feet_y - surface_y - offset);
                correction.clamp(-controller.step_height, offset)
            }
            // Nothing within reach: we are grounded per the last frame but
            // have walked off an edge taller than the probe. Hand back to
            // gravity rather than inventing a descent.
            None => vertical_velocity * dt,
        }
    } else {
        vertical_velocity * dt
    };
    // The swimmer's vertical share is the buoyancy spring plus the pitched
    // movement input, clamped so neither can carry the capsule up through the
    // surface (WATAL W1; reference `movementsolver.cpp:205-213`). The clamp
    // rebinds `vertical_velocity` too, so the rejected ascent is not still
    // sitting in the spring on the next tick — every consumer below
    // (`resolve_ground_contact`, the controller write-back, the M28.5 log)
    // sees the same clamped quantity.
    let (desired_vertical, vertical_velocity) = match swim {
        Some(state) => clamp_swim_ascent(
            current_pos.y,
            desired_vertical + swim_input_vertical,
            vertical_velocity,
            state.surface_y,
            controller.half_height + controller.radius,
        ),
        None => (desired_vertical, vertical_velocity),
    };
    let desired_translation = horizontal_translation + Vec3::Y * desired_vertical;

    // Ask Rapier's KCC for the collide-and-slide-corrected motion.
    let params = byroredux_physics::CharacterMoveParams {
        capsule_half_height: controller.half_height,
        capsule_radius: controller.radius,
        position: current_pos,
        desired_translation,
        dt,
        max_slope_climb_deg: controller.max_slope_climb_deg,
        step_height: controller.step_height,
        step_min_width: controller.step_min_width,
        snap_to_ground: controller.snap_to_ground,
        exclude_collider: collider_handle,
        // #5559 — deliberately NO `actor_move_interaction_groups()` mask
        // (the NPC step passes one, so NPCs ghost each other's bones). The
        // player is blocked by actor-bone colliders while it walks, and
        // rapier 0.36 additionally pushes a capsule out of every solid
        // collider when the request is ~zero (`check_and_fix_penetrations`,
        // up to a quarter of the capsule's height per call). A standing
        // player overlapped by an NPC limb or a dynamic body is therefore
        // nudged out, a walking one is not. That asymmetry is kept as is:
        // masking the bones here would let a standing player be walked
        // through by NPCs, which is a gameplay choice with no reference
        // consulted, not a physics fix.
        filter_groups: None,
        kcc_offset_bu: kcc_offset,
    };
    let (result, replay_sweep) = crate::input_actions::replay::move_player(&pw, params, observe_sweep);
    // #5155 — a fall the KCC blocked without calling it ground. The support
    // probe above only runs for a capsule that was grounded last frame, and a
    // teleport (save restore, door arrival) hands over an ungrounded capsule:
    // standing on support the KCC's own verdict does not call ground but the
    // walkable probe does (the same split #5560 records for walking), every
    // gravity request is swept to zero and the capsule hangs at the restore
    // pose with its fall velocity at the clamp, forever. Ask the probe once,
    // where it stands now.
    if !probe_enabled
        && swim.is_none()
        && !jump_fired
        && !result.grounded
        && fall_blocked(desired_vertical, result.translation.y)
    {
        let blocked_at = current_pos + result.translation;
        probe_found_support = pw
            .cast_capsule_down_surface_and_normal(
                blocked_at,
                controller.half_height,
                controller.radius,
                controller.step_height + kcc_offset.max(0.0),
                body_handle,
            )
            .is_some_and(|(_, normal_y)| {
                normal_y.abs() >= crate::scene::min_walkable_normal_y(controller)
            });
    }
    drop(pw);

    let new_pos = current_pos + result.translation;

    // #3799 — the frame's authoritative ground-contact bit. NOT
    // `result.grounded` on its own: see [`resolve_ground_contact`].
    let (grounded, resolved_vertical_velocity) = resolve_ground_contact(
        result.grounded,
        probe_found_support,
        vertical_velocity,
        swim.is_some(),
    );

    // #7056 — the time this body has spent falling (below the height it last stood at), reported on the frame it lands.
    let landed_fall = world
        .try_resource_mut::<byroredux_core::character::FallTracker>()
        .and_then(|mut tracker| tracker.step([new_pos.x, new_pos.y, new_pos.z], grounded, swim.is_some(), dt));

    // Diagnostic for M28.5 smoke-testing — log body state for the
    // first 5 frames + when grounded transitions + every 60 frames
    // if airborne. Surfaces "I fell into the void" / "I'm stuck in a
    // wall" failure modes that otherwise present as black-screen with
    // no other signal.
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    static FRAME: AtomicU32 = AtomicU32::new(0);
    static WAS_GROUNDED: AtomicBool = AtomicBool::new(false);
    let frame = FRAME.fetch_add(1, Ordering::Relaxed);
    let prev_grounded = WAS_GROUNDED.swap(grounded, Ordering::Relaxed);
    let grounded_transition = prev_grounded != grounded;
    if frame < 5 || grounded_transition || (!grounded && frame.is_multiple_of(60)) {
        let pw = world.resource::<byroredux_physics::PhysicsWorld>();
        let body_count = pw.body_count();
        // Dump the AABB of all static colliders ONCE (frame 0) so the
        // operator can see whether the collision world overlaps the
        // character's XZ position. If the bhk import scale is wrong,
        // the colliders cluster tiny near origin while the character
        // spawns at architectural coordinates — KCC traces miss
        // everything.
        if frame == 0 {
            match pw.static_colliders_aabb() {
                Some((min, max, count)) => log::info!(
                    "M28.5 static collider AABB: x [{:.1}, {:.1}], y [{:.1}, {:.1}], \
                     z [{:.1}, {:.1}] ({} fixed colliders); character at \
                     ({:.1}, {:.1}, {:.1})",
                    min[0],
                    max[0],
                    min[1],
                    max[1],
                    min[2],
                    max[2],
                    count,
                    current_pos.x,
                    current_pos.y,
                    current_pos.z,
                ),
                None => log::warn!(
                    "M28.5 NO STATIC COLLIDERS in the Rapier world — every body is \
                     Dynamic/Kinematic. Cell has no parsed bhk static architecture."
                ),
            }
        }
        log::info!(
            "M28.5 frame {}: body Y {:.1}→{:.1} (Δ {:.3}), v {:.1}, grounded={}, rapier_bodies={}{}",
            frame,
            current_pos.y,
            new_pos.y,
            result.translation.y,
            vertical_velocity,
            grounded,
            body_count,
            if grounded_transition { " [TRANSITION]" } else { "" },
        );
    }

    // Write back: Transform + CharacterController state + Rapier
    // kinematic-next-position (so other bodies see the player at the
    // step-corrected location).
    {
        let Some(mut tq) = world.query_mut::<Transform>() else {
            return;
        };
        if let Some(t) = tq.get_mut(player_entity) {
            t.translation = new_pos;
            // Keep rotation as identity — the capsule is rotationally
            // symmetric and yaw lives on the camera, not the body.
            t.rotation = Quat::IDENTITY;
        }
    }
    {
        let Some(mut cq) = world.query_mut::<byroredux_physics::CharacterController>() else {
            return;
        };
        if let Some(c) = cq.get_mut(player_entity) {
            // If we just landed (was airborne, now grounded), zero
            // out the residual downward velocity so the next
            // frame's gravity integration starts fresh. Both halves
            // are decided by [`resolve_ground_contact`] so the state
            // machine has exactly one definition of "grounded".
            c.vertical_velocity = resolved_vertical_velocity;
            c.is_grounded = grounded;
            // Re-arm the jump latch: holding Space keeps `wants_jump`
            // true so a single keypress doesn't fire repeatedly; release
            // clears it.
            c.wants_jump = want_jump_now;
            c.breath_remaining = breath_remaining;
            c.drowning_damage_accumulator = drowning_damage.remainder;
        }
    }
    // Publish the sampled column as a real contact so the kinematic player is
    // visible to `water.contacts` and to every other `WaterContact` consumer,
    // and so the next tick can recover `was_swimming` from it.
    sync_player_water_contact(world, player_entity, water_contact, current_pos.y);
    if drowning_damage.whole > 0.0 {
        apply_player_drowning_damage(world, player_entity, drowning_damage.whole);
    }
    if let Some(seconds) = landed_fall {
        fall_landing(world, player_entity, seconds);
    }
    // #5548 — authored harmful-water damage is NOT applied here. The player
    // publishes its column as a `WaterContact` just above and carries
    // `ActorVitals`, so `water_damage_system` (Late) is the single owner of
    // hazard damage for every wet actor, wading or swimming. A second arm
    // here charged a swimming player 2× the authored rate. Breath-driven
    // drowning damage (`drowning_damage` above) is a different mechanism and
    // stays with the controller.
    // Push the new pose into Rapier so other bodies' queries see the
    // player at the right spot. KinematicPositionBased bodies apply
    // this on their next step. Best-effort — failures are physics-
    // backend-internal and we still wrote the engine-side Transform
    // above. `body_handle` is the same `body` field on `RapierHandles`
    // — the EntityId-keyed helper does the actual lookup. (`body_handle`
    // itself is consumed by the grounded support probe above, #2857.)
    byroredux_physics::set_kinematic_translation(world, player_entity, new_pos);
    if let Some(mut trace) = world.try_resource_mut::<crate::commands::motion_trace::PlayerMotionTrace>() {
        if observe_sweep {
            trace.replay_sweep = replay_sweep;
        }
        trace.record(|| crate::commands::motion_trace::CapsuleMotionStep {
            frame_seconds,
            step_seconds: dt,
            before_bu: current_pos.to_array(),
            after_bu: new_pos.to_array(),
            requested_xz_bu: [horizontal_translation.x, horizontal_translation.z],
            grounded,
            swimming: swim.is_some(),
        });
    }
}

/// P3 player body — third-person camera boom length behind the head, in BU.
/// A human eye height is ~128 BU, so 180 BU keeps the full body in frame at
/// default FOV without orbiting inside nearby geometry at arm's length.
const THIRD_PERSON_BOOM_BU: f32 = 180.0;

/// How far the active camera sits behind the player's eye, along the look
/// direction: [`THIRD_PERSON_BOOM_BU`] in third-person Character mode,
/// `0.0` otherwise (first person, fly cam, no player).
///
/// #5124 — the single source for the boom. [`camera_follow_system`] places
/// the camera with it, and `interaction::camera_ray` adds it back so every
/// gameplay ray (activation + occlusion, the melee swing, the studio host,
/// the `view` commands) starts at the eye instead of 180 BU behind the head
/// — where melee reach ended at the player's own head and activation kept
/// 12 BU of 192. A future boom-collision probe that shortens the camera
/// must change this function, not the camera placement alone.
pub(crate) fn player_camera_boom(world: &World) -> f32 {
    let character = world
        .try_resource::<PlayerMode>()
        .map(|mode| *mode)
        .unwrap_or_default()
        == PlayerMode::Character;
    if !character {
        return 0.0;
    }
    match world
        .try_resource::<crate::player_body::PlayerCameraView>()
        .map(|view| *view)
        .unwrap_or_default()
    {
        crate::player_body::PlayerCameraView::FirstPerson => 0.0,
        crate::player_body::PlayerCameraView::ThirdPerson => THIRD_PERSON_BOOM_BU,
    }
}

/// Pin the active camera to the player body's eye-height position
/// each frame.
///
/// Runs late (after `physics_sync_system` finalises any reaction
/// kinematics) so the camera lands on the *post-step* body position
/// — no one-frame lag, no smearing through walls.
pub(crate) fn camera_follow_system(world: &World, dt: f32) {
    let mode = world
        .try_resource::<PlayerMode>()
        .map(|r| *r)
        .unwrap_or_default();
    if mode != PlayerMode::Character {
        return;
    }
    let Some(player_entity) = PlayerEntity::get(world) else {
        return;
    };

    // cam_entity needed early so we can read its previous Y for smoothing.
    let Some(active) = world.try_resource::<ActiveCamera>() else {
        return;
    };
    let cam_entity = active.0;
    drop(active);

    // #3260 — GlobalTransform and CharacterController must NOT be held
    // concurrently here. `character_controller_system` holds
    // CharacterController -> Transform, and transform_propagation holds
    // Transform -> GlobalTransform; composing those with a
    // GlobalTransform -> CharacterController edge in this system would
    // close a live three-lock cycle. Snapshotting both GlobalTransform
    // reads into a tuple and dropping `gq` (block end) before acquiring
    // `cq` below breaks that edge — see
    // `camera_follow_does_not_close_character_lock_cycle` for the
    // regression test that pins this ordering.
    let (body_pos, previous_camera_y) = {
        let Some(gq) = world.query::<GlobalTransform>() else {
            return;
        };
        let Some(g) = gq.get(player_entity) else {
            return;
        };
        // Absence is resolved after eye_height is snapshotted below so the
        // first-frame fallback remains the exact target Y.
        let prev_y = gq.get(cam_entity).map(|cg| cg.translation.y);
        (g.translation, prev_y)
    };
    let eye_height = {
        let Some(cq) = world.query::<byroredux_physics::CharacterController>() else {
            return;
        };
        let Some(c) = cq.get(player_entity) else {
            return;
        };
        c.eye_height
    };
    let prev_cam_y = previous_camera_y.unwrap_or(body_pos.y + eye_height);

    let Some(input) = world.try_resource::<InputState>() else {
        return;
    };
    let yaw = input.yaw;
    let pitch = input.pitch;
    drop(input);

    // Smooth camera Y upward (step-up QoL: ease onto stairs/doorsteps
    // rather than snapping), but follow downward immediately so the
    // camera doesn't lag during falls or descents.
    let target_cam_y = body_pos.y + eye_height;
    let smooth_cam_y = if target_cam_y > prev_cam_y + 0.5 {
        // Exponential ease-up: settles within ~0.15 s at k=20.
        let alpha = 1.0 - (-20.0_f32 * dt).exp();
        prev_cam_y + (target_cam_y - prev_cam_y) * alpha
    } else {
        target_cam_y
    };

    let head_pos = Vec3::new(body_pos.x, smooth_cam_y, body_pos.z);
    let cam_rot = super::camera_look_rotation(yaw, pitch);

    // P3 player body — third person pulls the camera back along the look
    // direction (`forward = rotation * -Z`, the `camera_look_rotation`
    // convention). No boom collision yet: the camera can clip walls at
    // steep pitch; tracked in the slice doc's follow-ups. The boom comes
    // from `player_camera_boom`, which gameplay rays undo (#5124).
    let cam_pos = head_pos - (cam_rot * -Vec3::Z) * player_camera_boom(world);

    // Write both Transform and GlobalTransform. The camera is a root
    // entity (no Parent), so for it the two are identical — and
    // because `camera_follow_system` runs in Stage::Late AFTER
    // `transform_propagation` (PostUpdate), there's no propagation
    // pass left this frame to update GlobalTransform. Audio listener
    // sync + submersion detection both read GlobalTransform during
    // Late stage, so the explicit write here keeps the camera pose
    // current within the same frame.
    {
        let Some(mut tq) = world.query_mut::<Transform>() else {
            return;
        };
        if let Some(t) = tq.get_mut(cam_entity) {
            t.translation = cam_pos;
            t.rotation = cam_rot;
        }
    }
    {
        let Some(mut gq) = world.query_mut::<GlobalTransform>() else {
            return;
        };
        if let Some(g) = gq.get_mut(cam_entity) {
            g.translation = cam_pos;
            g.rotation = cam_rot;
        }
    }
}

/// Snap the character body (physics capsule + `Transform`) to the
/// active camera's current position, minus `eye_height` so the eyes
/// end up where the camera was. Vertical velocity zeroed; grounded
/// reset to false so gravity re-engages next tick.
///
/// Shared by [`toggle_player_mode`] (Fly → Character) and
/// `cell_loader::transition`'s runtime door-transition path (#1874).
/// The transition path calls [`reposition_camera`] to jump the camera
/// to the destination spawn point but — pre-#1874-fix — never touched
/// the character capsule at all, leaving it behind in the just-
/// unloaded source cell. `camera_follow_system` (Stage::Late, every
/// frame) pins the camera to "body position + eye_height," so on the
/// very next tick it snapped the camera straight back toward the
/// stale (now often ungrounded/free-falling through unloaded
/// geometry) capsule — undoing the transition and re-triggering a
/// fresh, UNSIGNALED camera discontinuity每 frame until the capsule
/// physically settled somewhere. That's the mechanism behind the
/// "ghosted double-image, sticks after camera parks" symptom: TAA/SVGF
/// history never got a chance to recover because the source of the
/// bad motion vector kept recurring every frame, not because the
/// initial `signal_temporal_discontinuity` call (which the transition
/// path already made correctly) failed to protect a single jump.
///
/// Returns `false` (with a warning already logged) when there's no
/// player body to snap — safe to call unconditionally; the caller
/// doesn't need to gate on `PlayerMode` itself, since a fly-cam-only
/// boot (no `PlayerEntity`) just no-ops here.
///
/// Takes `&World`, not `&mut World`: every write here goes through the
/// interior-mutability query/resource API (architecture invariant 3), and
/// the console command path that reaches it via
/// [`carry_player_body_to_camera`] only ever holds a `&World`. `&mut`
/// callers coerce automatically, so this is source-compatible for them.
pub fn snap_character_body_to_camera(world: &byroredux_core::ecs::World) -> bool {
    let player_entity = PlayerEntity::get(world);
    let Some(player) = player_entity else {
        log::warn!(
            "snap_character_body_to_camera: no PlayerEntity registered \
             (engine booted without a character body — \
             `--mesh` / `--tree` / `--fly`? Use a `--cell` \
             invocation to spawn one). No-op."
        );
        return false;
    };
    let cam_entity = match world.try_resource::<ActiveCamera>() {
        Some(active) => active.0,
        None => {
            log::warn!("snap_character_body_to_camera: no ActiveCamera resource. Aborting.");
            return false;
        }
    };
    let (cam_pos, eye_height) = {
        let Some(tq) = world.query::<Transform>() else {
            return false;
        };
        let Some(cam_t) = tq.get(cam_entity) else {
            log::warn!(
                "snap_character_body_to_camera: ActiveCamera entity has no Transform. Aborting."
            );
            return false;
        };
        let pos = cam_t.translation;
        drop(tq);
        let Some(cq) = world.query::<byroredux_physics::CharacterController>() else {
            return false;
        };
        let height = cq.get(player).map(|c| c.eye_height).unwrap_or(52.0);
        (pos, height)
    };
    let body_pos = cam_pos - Vec3::Y * eye_height;
    // Momentum is cleared so the body doesn't carry a stale free-fall
    // velocity from before the snap; gravity re-engages on the next tick.
    place_character_body(world, player, body_pos, Some(Quat::IDENTITY)).is_some()
}

/// Put the player capsule at `pos`: `Transform` (and `GlobalTransform`, which
/// the transition and load paths run too early for propagation to refresh),
/// the controller's momentum cleared, and the kinematic Rapier body synced so
/// the KCC's next collide-and-slide starts from the new spot rather than the
/// pre-move one. `rotation` of `None` leaves the body's facing alone.
///
/// The single home of "teleport the player body" (#5591): the camera snap, the
/// transition arrival grounding, the save-restore and `combat.approach` all
/// route here, each keeping its own camera handling. Each store is written in
/// its own short scope, so no two component locks are ever held together
/// (the #2134 lock-order note).
///
/// Returns `None` when `Transform` storage is unavailable, else whether a
/// kinematic Rapier body existed to sync (`false` without physics handles).
pub(crate) fn place_character_body(
    world: &byroredux_core::ecs::World,
    body: EntityId,
    pos: Vec3,
    rotation: Option<Quat>,
) -> Option<bool> {
    if !byroredux_physics::PhysicsWorld::translation_is_sane(pos) {
        log::warn!("refusing to place the player body at an invalid position: {pos:?}");
        return None;
    }
    {
        let mut tq = world.query_mut::<Transform>()?;
        if let Some(t) = tq.get_mut(body) {
            t.translation = pos;
            if let Some(rotation) = rotation {
                t.rotation = rotation;
            }
        }
    }
    if let Some(mut gq) = world.query_mut::<GlobalTransform>()
        && let Some(g) = gq.get_mut(body) {
            g.translation = pos;
            if let Some(rotation) = rotation {
                g.rotation = rotation;
            }
        }
    if let Some(mut cq) = world.query_mut::<byroredux_physics::CharacterController>()
        && let Some(c) = cq.get_mut(body) {
            c.clear_momentum();
        }
    // #7227 — a placement ends any fall in flight, as it ends the momentum: the fall clock forgets a fall only on a
    // one-frame move past `TELEPORT_DISTANCE`, so a quick-load or door arrival closer than that kept the pre-placement
    // seconds and charged them on the first landing.
    if let Some(mut tracker) = world.try_resource_mut::<byroredux_core::character::FallTracker>() {
        *tracker = byroredux_core::character::FallTracker::default();
    }
    Some(byroredux_physics::set_kinematic_translation(world, body, pos))
}

/// Carry the player capsule to wherever the active camera was just moved —
/// when, and only when, the camera is pinned to that capsule.
///
/// #3800 — `camera_follow_system` rewrites the active camera's `Transform`
/// *and* `GlobalTransform` from `body_pos + eye_height` on every Late-stage
/// tick while [`PlayerMode::Character`] is active. A console camera teleport
/// (`cam.pos`, `cam.tp`) writes only the camera's `Transform`, so it was
/// overwritten before anything rendered while the command still reported
/// success — two teleports 500 BU apart produced identical screenshots, and
/// `cam.where` afterwards read back a third, unrelated position.
///
/// Moving the body is what the operator meant by "put the camera there", and
/// it is the same "land wherever the camera was" semantics
/// [`toggle_player_mode`] already gives the Fly → Character direction. The
/// body keeps its physics contract: momentum cleared, `is_grounded` false, so
/// gravity settles it onto the floor beneath the requested pose on the next
/// controller tick rather than leaving a capsule parked in mid-air.
///
/// Returns `true` when the body was carried, `false` when the camera owns its
/// own pose and the caller's write already stands — `PlayerMode::FlyCam`, or a
/// body-less `--mesh` / `--fly` boot with no `PlayerEntity` at all.
pub fn carry_player_body_to_camera(world: &byroredux_core::ecs::World) -> bool {
    let character_mode =
        world.try_resource::<PlayerMode>().map(|r| *r) == Some(PlayerMode::Character);
    character_mode && snap_character_body_to_camera(world)
}

/// Ground the character capsule at a **floor-level** destination — the arrival
/// half of a runtime door transition.
///
/// #2869. The transition path used to call [`snap_character_body_to_camera`]
/// right after [`reposition_camera`](crate::cell_loader::reposition_camera)
/// had placed the camera at the raw XTEL destination. That helper is correct
/// for its original caller (`toggle_player_mode`, where the camera genuinely
/// *is* at eye height) but wrong here: it subtracts `eye_height` from a pose
/// that is already at floor level, putting the capsule *centre* at
/// `dest.y - eye_height` and its feet a further `half_height + radius` below
/// that. Cold start, meanwhile, places the capsule centre at
/// `floor + half_height + radius + kcc_offset` — so the two engine paths
/// disagreed by ~120 BU for the very same door, and the transition path ran no
/// ground probe, no walkable-normal check and no grounded verification at all.
/// It handed a capsule buried in the destination floor to gravity, and since
/// the body is kinematic and Rapier's KCC only depenetrates on a ZERO-motion
/// request (`check_and_fix_penetrations`, rapier 0.36 — #5559; a stub under
/// 0.22, which is the behaviour this fix was written against), a walking or
/// falling capsule was never pushed back out.
///
/// Routes through the same two pieces cold start uses —
/// [`probe_walkable_floor_near`](crate::scene::probe_walkable_floor_near) then
/// [`character_spawn_center_y`](crate::scene::character_spawn_center_y) — so
/// the door-arrival ladder cannot drift from the boot ladder again. The probe
/// excludes the player's own capsule, which (unlike at cold start) already
/// exists and is standing in the sweep.
///
/// A probe miss falls back to the authored destination height, matching the
/// cold-start ladder's own fallback: the destination is floor level by
/// construction, so standing on it beats sinking below it.
///
/// The camera is pulled to `body + eye_height` here rather than left for
/// `camera_follow_system` to fix next tick — the caller has just signalled a
/// temporal discontinuity for this jump, and letting the camera spend a frame
/// at the floor-level pose would produce exactly the unsignalled second jump
/// #1874 was about.
pub fn ground_character_body_at(world: &byroredux_core::ecs::World, destination: Vec3) -> bool {
    let Some(player) = PlayerEntity::get(world) else {
        log::warn!(
            "ground_character_body_at: no PlayerEntity registered — \
             fly-cam-only boot, nothing to ground. No-op."
        );
        return false;
    };
    let Some(cc) = world
        .query::<byroredux_physics::CharacterController>()
        .and_then(|q| q.get(player).copied())
    else {
        log::warn!("ground_character_body_at: player has no CharacterController. Aborting.");
        return false;
    };

    // Register only the newly loaded colliders and refresh the query BVH.
    // Transition orchestration runs outside the scheduler, satisfying this
    // helper's explicit exclusivity contract (#3267).
    byroredux_physics::register_newcomers_and_refresh_queries(world);

    let floor_y = crate::scene::probe_walkable_floor_near(
        world,
        destination.x,
        destination.z,
        destination.y,
        cc,
        Some(player),
    );
    let center_y =
        crate::scene::character_spawn_center_y(world, floor_y.unwrap_or(destination.y), cc);
    let body_pos = Vec3::new(destination.x, center_y, destination.z);
    log::info!(
        "Transition arrival: grounding capsule at ({:.1}, {:.1}, {:.1}) — floor {} \
         (destination y={:.1})",
        body_pos.x,
        body_pos.y,
        body_pos.z,
        match floor_y {
            Some(y) => format!("probed at {y:.1}"),
            None => "probe MISSED, using destination height".to_string(),
        },
        destination.y,
    );

    if place_character_body(world, player, body_pos, Some(Quat::IDENTITY)).is_none() {
        return false;
    }
    pin_camera_above_body(world, body_pos, cc.eye_height);
    true
}

/// Move the active camera to `body + eye_height` without disturbing its
/// rotation, writing `Transform` and `GlobalTransform` together the way
/// `camera_follow_system` does — the transition path runs outside the
/// scheduler, so there is no propagation pass left to refresh the global.
fn pin_camera_above_body(world: &byroredux_core::ecs::World, body_pos: Vec3, eye_height: f32) {
    let Some(cam_entity) = world.try_resource::<ActiveCamera>().map(|active| active.0) else {
        return;
    };
    let cam_pos = body_pos + Vec3::Y * eye_height;
    if let Some(mut tq) = world.query_mut::<Transform>()
        && let Some(t) = tq.get_mut(cam_entity) {
            t.translation = cam_pos;
        }
    if let Some(mut gq) = world.query_mut::<GlobalTransform>()
        && let Some(g) = gq.get_mut(cam_entity) {
            g.translation = cam_pos;
        }
}

/// Toggle [`PlayerMode`] between `Character` and `FlyCam` with
/// position-snap semantics modelled on Bethesda's `tcl` (toggle
/// collision) console command. Called from the keyboard handler in
/// `app_events.rs` when F is tapped (edge-triggered, no key-repeat).
///
/// **Fly → Character**: snap the character body to the camera's
/// current position (minus `eye_height` so the eyes end up where the
/// camera was). Vertical velocity zeroed; grounded reset to false so
/// gravity re-engages next tick. Net effect: player "lands" wherever
/// the freeflight camera was looking from.
///
/// **Character → Fly**: no position writes required.
/// `camera_follow_system` had been writing the active camera at
/// `body_pos + eye_height`, so the fly cam takes over from the same
/// world position. The character body stays alive — its controller
/// system early-returns on FlyCam mode, freezing the body in place
/// until the user toggles back.
///
/// Logs the new mode at INFO so the user gets feedback without an
/// in-engine console.
pub fn toggle_player_mode(world: &mut byroredux_core::ecs::World) {
    let current = world
        .try_resource::<PlayerMode>()
        .map(|r| *r)
        .unwrap_or_default();
    let next = match current {
        PlayerMode::FlyCam => PlayerMode::Character,
        PlayerMode::Character => PlayerMode::FlyCam,
    };
    set_player_mode(world, next);
}

/// Switch the player to `next`; returns whether the world is now in it.
/// Shared by the F key ([`toggle_player_mode`]) and the `cam.fly` console
/// command. Both run outside the parallel system window — the key handler
/// holds `&mut World`, the command runs in the exclusive debug drain — which
/// is what lets `camera_follow_system` only *read* `PlayerMode` in parallel.
///
/// On Fly → Character the character body snaps to the active camera's
/// position; the switch is refused (staying in FlyCam) if the snap cannot
/// complete, so a body-less boot (`--mesh` / `--tree` / `--fly`) never flips
/// into a mode with no body to control. Character → Fly leaves the body
/// where it stands and the camera where it is.
pub fn set_player_mode(world: &byroredux_core::ecs::World, next: PlayerMode) -> bool {
    let Some(current) = world.try_resource::<PlayerMode>().map(|r| *r) else {
        return false;
    };
    if current == next {
        return true;
    }
    if matches!(next, PlayerMode::Character) && !snap_character_body_to_camera(world) {
        return false;
    }
    *world.resource_mut::<PlayerMode>() = next;
    log::info!("Player mode → {:?} (F key / cam.fly — toggle walk/fly)", next);
    true
}

/// Compute the world-space horizontal motion vector for the character
/// from yaw, WASD-direction, speed, and dt. Pure function — pulled
/// out for test pinning.
///
/// `move_dir` is the local-space WASD vector (`x = strafe`,
/// `z = forward`). Yaw rotates it into world space; the result is
/// scaled by `speed * dt`. Y component is always zero — vertical
/// motion goes through the gravity-integrated path.
pub(crate) fn horizontal_motion(yaw: f32, move_dir: Vec3, speed: f32, dt: f32) -> Vec3 {
    if move_dir == Vec3::ZERO {
        return Vec3::ZERO;
    }
    let dir = move_dir.normalize();
    let forward = Quat::from_rotation_y(yaw) * -Vec3::Z;
    let right = Quat::from_rotation_y(yaw) * Vec3::X;
    (forward * dir.z + right * dir.x) * speed * dt
}

/// The horizontal current drift on the player for one frame.
///
/// Currents push the player, but are deliberately bounded below the authored
/// flow speed so a river cannot turn the controller into an uncontrollable
/// projectile. Waterfalls keep their vertical flow in the buoyancy path and
/// contribute no horizontal drift.
///
/// - Swimming: the plane column's flow scaled by the submerged fraction, PLUS
///   the placed `WaterCurrentVolume` marker at full strength (#5357) — the
///   dynamic path's exact composition (water.rs applies the marker's
///   `current_force` at `frac = 1.0` beside the plane's fraction-scaled drag).
///   Pre-#5357 the #4691 composition folded both into one vector and scaled
///   the whole thing by the fraction, so stepping into the swim state dropped
///   the marker's drift by the submerged fraction (~32% at the swimlevel
///   threshold) while a barrel beside the swimmer kept the full current.
/// - Not swimming: the placed `WaterCurrentVolume` marker alone, at full
///   strength. #5129 — this is the dynamic path's marker arm, which applies
///   the marker drag at `frac = 1.0` to any body whose centre is inside the
///   box, whether or not a `WaterPlane` column covers it. Pre-fix the marker
///   was read only inside a submerged plane column, so in a current box that
///   outruns its plane's footprint or surface-mesh strip a barrel drifted and
///   the player beside it did not. The player ignoring plane flow while
///   wading is documented design — see [`player_water_state`].
pub(crate) fn player_current_drift(
    swim: Option<&PlayerWaterState>,
    marker_flow: Option<WaterFlow>,
    dt: f32,
) -> Vec3 {
    /// One source's drift: the flow projected onto the XZ plane, scaled by
    /// the source's own strength factor and the bound.
    fn drift(flow: &WaterFlow, frac: f32, dt: f32) -> Vec3 {
        Vec3::new(flow.direction[0], 0.0, flow.direction[2])
            * (flow.speed * 0.35 * frac.clamp(0.0, 1.0) * dt)
    }
    let marker = || marker_flow.as_ref().map(|flow| drift(flow, 1.0, dt));
    match swim {
        Some(state) => state
            .flow
            .as_ref()
            .map(|flow| drift(flow, state.fraction, dt))
            .unwrap_or(Vec3::ZERO)
            + marker().unwrap_or(Vec3::ZERO),
        None => marker().unwrap_or(Vec3::ZERO),
    }
}

/// The flow of the placed `WaterCurrentVolume` marker (XWCU + XPRM
/// rapids/currents) containing `pos`, if any.
///
/// #3974 — pre-#3974 the player sampler queried `WaterPlane`/`WaterVolume`/
/// `WaterFlow` only, so a swimmer in authored rapids felt nothing while a
/// dropped barrel next to them drifted downstream. #5129 — resolved apart
/// from the plane loop, as the dynamic path resolves `current_flow`.
/// #4791 — the storage exists only once an XWCU reference has spawned a
/// marker, so an absent storage means "no placed currents", never "no water".
fn placed_current_flow_at(world: &World, pos: Vec3) -> Option<WaterFlow> {
    let current_q = world.query::<WaterCurrentVolume>()?;
    current_q
        .iter()
        .find(|(_, current)| {
            let v = &current.volume;
            pos.x >= v.min[0]
                && pos.x <= v.max[0]
                && pos.y >= v.min[1]
                && pos.y <= v.max[1]
                && pos.z >= v.min[2]
                && pos.z <= v.max[2]
        })
        .map(|(_, current)| current.flow)
}

/// The nearest water column intersecting the player capsule, as sampled from
/// the canonical [`WaterPlane`] / [`WaterVolume`] pair.
///
/// This mirrors the dynamic-body buoyancy calculation for the one body that
/// pass cannot see (the player is `KinematicPositionBased`, and
/// `apply_buoyancy_with_scratch` selects `MotionType::Dynamic` plus ragdoll
/// bones only). The placed-`WaterCurrentVolume` arm is resolved separately
/// (#3974/#5129): the marker never enters this state — the published
/// [`WaterContact`] carries the plane column's flow at the swimmer
/// (`byroredux_physics::local_current`, #6488), exactly what the dynamic
/// path's contact write publishes (`flow: local_flow`), and the marker
/// reaches the player through [`player_current_drift`] composed as plane ×
/// submerged fraction + marker × 1.0 (#4691/#5357). A marker with no plane
/// column under it produces no state here and reaches the player through the
/// same drift path. The result is published as a real [`WaterContact`] by
/// [`sync_player_water_contact`], so the kinematic player reaches the same
/// `water.contacts` diagnostic and the same downstream consumers as every
/// other wet body.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PlayerWaterState {
    /// Wave-adjusted world Y of the water surface above the capsule.
    pub(crate) surface_y: f32,
    /// Fraction of the capsule's vertical span below `surface_y`.
    pub(crate) fraction: f32,
    /// The plane column's own current; `None` is calm water. Deliberately
    /// not composed with the placed-marker flow (#5357) — see the struct
    /// doc.
    pub(crate) flow: Option<WaterFlow>,
    /// FO3/FNV authored water damage per second. Zero is harmless water.
    pub(crate) damage_per_second: f32,
    /// Water-plane entity that supplied this state.
    pub(crate) surface_entity: EntityId,
}

/// Return the nearest water column intersecting a capsule centred at `pos`.
fn player_water_state(
    world: &World,
    pos: Vec3,
    half_span: f32,
) -> Option<PlayerWaterState> {
    // Frame-global inputs are sampled once before any water storage guard is
    // acquired. Besides avoiding one resource re-lock per plane, this keeps
    // the player path aligned with apply_buoyancy_with_scratch's
    // resource-snapshot-before-storage discipline (#3265).
    let time_secs = world.try_resource::<TotalTime>().map(|time| time.0);
    let (weather_scroll, wind_wave_scale) = time_secs
        .map(|time| byroredux_physics::weather_wave_adjustment(world, time))
        .unwrap_or(([0.0; 2], 1.0));

    let (Some(wq), Some(vq)) = (world.query::<WaterPlane>(), world.query::<WaterVolume>()) else {
        return None;
    };
    let flow_q = world.query::<WaterFlow>();
    let surface_q = world.query::<WaterSurfaceMesh>();
    let bed_q = world.query::<byroredux_core::ecs::components::water::WaterBedField>();
    let bottom = pos.y - half_span;
    let top = pos.y + half_span;
    let mut best: Option<(PlayerWaterState, f32)> = None;
    for (entity, plane) in wq.iter() {
        let Some(volume) = vq.get(entity) else {
            continue;
        };
        let surface_mesh = surface_q.as_ref().and_then(|q| q.get(entity));
        let Some(static_surface_y) = volume.surface_y_at(surface_mesh, pos.x, pos.z, pos.y) else {
            continue;
        };
        let wave_height = time_secs
            .map(|time| {
                byroredux_physics::authored_wave_height_over_bed(
                    &plane.material,
                    pos,
                    time,
                    // #5354 — the kind's view of the weather, as the
                    // renderer and camera submersion sample it.
                    plane.kind.weather_scroll_for(weather_scroll),
                    wind_wave_scale,
                    bed_q.as_ref().and_then(|q| q.get(entity)),
                )
            })
            .unwrap_or(0.0);
        let surface_y = static_surface_y + wave_height;
        if top < volume.min[1] || bottom > surface_y {
            continue;
        }
        let fraction = ((surface_y - bottom) / (top - bottom).max(f32::EPSILON)).clamp(0.0, 1.0);
        if fraction <= 0.0 {
            continue;
        }
        let distance = (surface_y - pos.y).abs();
        // #4691 — the plane column's own flow. The marker's
        // current is deliberately NOT folded in here (#5357): the dynamic
        // path scales the plane's drag by the submerged fraction and the
        // marker's at 1.0, so folding them into one vector forces one
        // shared scale — pre-#5357 that scale was the fraction, which
        // silently discounted the marker the moment the player started
        // swimming. `player_current_drift` composes the two sources with
        // their own scales, and `sync_player_water_contact` publishes this
        // plane-only flow, matching the dynamic contact write's `local_flow`.
        //
        // #6488 — the plane's flow *as it runs at the swimmer*: a River /
        // Rapids current is slower over the shallows and turns along the
        // bank (`WaterFlow::over_bed`), through the same
        // `byroredux_physics::local_current` the dynamic path uses, so the
        // swimmer and the barrel beside them feel one current and the
        // published `WaterContact.flow` agrees across the column.
        let flow = flow_q.as_ref().and_then(|q| q.get(entity).copied()).map(|flow| {
            byroredux_physics::local_current(
                plane.kind,
                flow,
                bed_q.as_ref().and_then(|q| q.get(entity)),
                pos.x,
                pos.z,
            )
        });
        if best.as_ref().is_none_or(|candidate| distance < candidate.1) {
            best = Some((
                PlayerWaterState {
                    surface_y,
                    fraction,
                    flow,
                    damage_per_second: plane.damage_per_second,
                    surface_entity: entity,
                },
                distance,
            ));
        }
    }
    best.map(|(state, _)| state)
}

/// The vertical velocity the *terrestrial* integrator inherits on a frame the
/// player is not swimming.
///
/// Reference (OpenMW `movementsolver.cpp:427-428`): inertia is zeroed on every
/// frame the actor is below swimlevel, so by the time it climbs out of a lake
/// the carried vertical velocity is already zero. Ours is not — while swimming
/// `CharacterController::vertical_velocity` holds the buoyancy spring's own
/// state — so the transition needs an explicit reset. Without it the exit
/// frame hands `integrate_vertical` whatever the spring was carrying: a
/// swimmer rising at the waterline (the common case, the spring pushes toward
/// it from below) is launched off the shoreline, and one that had just been
/// pushed under lands with a phantom descent.
///
/// Extracted rather than inlined into `character_controller_system` on the
/// #3972 lesson: a one-line `if` inside a system with no test caller is
/// exactly the shape that gets deleted with the suite still green.
#[inline]
pub(crate) fn terrestrial_carry_velocity(stored_velocity: f32, was_swimming: bool) -> f32 {
    if was_swimming {
        0.0
    } else {
        stored_velocity
    }
}

/// Publish the kinematic player's sampled water column as a canonical
/// [`WaterContact`], the component every other wet body already carries.
///
/// The player is the one body `apply_buoyancy_with_scratch` structurally
/// cannot reach (it selects `MotionType::Dynamic` plus ragdoll bones), and
/// `clear_stale_water_contacts` skips it for the same reason — so this system
/// owns the row outright and nothing else writes or clears it.
///
/// Depth is measured against the pose the column was sampled at, not the
/// post-step pose, which is both what the dynamic path does (buoyancy runs
/// pre-step) and what makes [`depth_reaches_swimlevel`] round-trip: next
/// frame's `was_swimming` is then exactly this frame's swim verdict.
///
/// Leaving the water writes the dry sentinel exactly once and then leaves the
/// row alone, mirroring the dynamic path's one-transition contract.
fn sync_player_water_contact(
    world: &World,
    entity: EntityId,
    state: Option<PlayerWaterState>,
    center_y: f32,
) {
    let contact = match state {
        Some(state) => WaterContact {
            surface_entity: Some(state.surface_entity),
            depth: state.surface_y - center_y,
            submerged_fraction: state.fraction,
            // The canonical AABB-top definition (see `WaterContact`), not the
            // eye-height gate that drives breath: one component, one meaning.
            head_submerged: state.fraction >= 1.0,
            flow: state.flow,
            damage_per_second: state.damage_per_second,
            // The player capsule's origin is its centre, so consumers' origin
            // + depth fallback is already on the waterline (#5562).
            waterline: None,
        },
        None => {
            let already_dry = world
                .get::<WaterContact>(entity)
                .is_none_or(|contact| contact.submerged_fraction <= 0.0);
            if already_dry {
                return;
            }
            WaterContact::default()
        }
    };
    if let Some(mut q) = world.query_mut::<WaterContact>() {
        q.insert(entity, contact);
    }
}

/// OpenMW's `swimlevel = waterLevel - halfExtentsZ * fSwimHeightScale`
/// expressed for this capsule controller. Keep the scale engine-defined and
/// game-invariant; water records do not author movement physics.
const SWIM_HEIGHT_SCALE: f32 = 0.35;

/// Per-second exponential decay rate for the swim vertical-velocity spring
/// (see [`swim_vertical_velocity`]). Chosen so `exp(-SWIM_DAMPING / 60.0) ==
/// 0.72`, reproducing the originally tuned 60 fps feel while making the
/// integrator dt-correct at any refresh rate (#3125).
const SWIM_DAMPING: f32 = 19.71;

#[inline]
fn swimlevel_reached(center_y: f32, surface_y: f32, half_span: f32) -> bool {
    depth_reaches_swimlevel(surface_y - center_y, half_span)
}

/// The same swimlevel test expressed against a submersion *depth* rather than
/// an absolute pair of world heights, so a retained [`WaterContact`] — whose
/// `depth` is exactly `surface_y - center_y` — can be re-tested without having
/// also stored the pose it was measured at.
///
/// One definition, two callers: [`swimlevel_reached`] delegates here, and the
/// swim-exit transition reads last frame's contact through it. A second
/// hand-inlined copy of `half_span * SWIM_HEIGHT_SCALE` is exactly how the
/// walk/swim boundary would drift apart between the two.
#[inline]
pub(crate) fn depth_reaches_swimlevel(depth: f32, half_span: f32) -> bool {
    depth > half_span * SWIM_HEIGHT_SCALE
}

/// ObScript `IsSwimming`: the actor's water contact reaches swimlevel — the same predicate the
/// character system decides walking or swimming on. Only an actor with a `WaterContact` and a
/// `CharacterController` (the player) can swim.
pub(crate) fn actor_is_swimming(world: &World, actor: EntityId) -> bool {
    match (world.get::<byroredux_physics::CharacterController>(actor), world.get::<WaterContact>(actor)) {
        (Some(controller), Some(contact)) => depth_reaches_swimlevel(contact.depth, controller.half_height + controller.radius),
        _ => false,
    }
}

/// Full 3D swim movement — the pitched-forward half of WATAL W1.
///
/// Reference (WATAL §9 Q3, OpenMW `movementsolver.cpp:161-165`): below
/// swimlevel the movement vector is rotated by **pitch and yaw**, where a
/// walker's is rotated by yaw alone (`:167`). That single difference is what
/// makes "look down, hold forward" a dive and "look up, hold forward" a climb,
/// with no separate ascend/descend axis to bind — the reference engine has
/// none either.
///
/// Strafe deliberately stays horizontal: the reference rotates about the pitch
/// axis, which leaves the strafe component of the movement vector untouched.
/// Only forward/back tilts.
pub(crate) fn swim_motion(yaw: f32, pitch: f32, move_dir: Vec3, speed: f32, dt: f32) -> Vec3 {
    if move_dir == Vec3::ZERO {
        return Vec3::ZERO;
    }
    let dir = move_dir.normalize();
    // The same composition `camera_follow_system` builds, so "forward" is the
    // direction the player is actually looking.
    let forward = super::camera_look_rotation(yaw, pitch) * -Vec3::Z;
    let right = Quat::from_rotation_y(yaw) * Vec3::X;
    (forward * dir.z + right * dir.x) * speed * dt
}

/// Reference (OpenMW `movementsolver.cpp:205-213`): *"If not able to fly, don't
/// allow to swim up into the air"* — while the actor starts below swimlevel and
/// the step would end above it, the vertical component of the motion is
/// rejected outright and the step is recomputed.
///
/// Returned as a pair because the reference rejects the *velocity*, not just
/// this frame's displacement: leaving a stale positive velocity in the swim
/// spring would re-apply the same rejected ascent on the next tick and buzz the
/// swimmer against the waterline. Zero is the reference's own answer for
/// vertical carry below swimlevel (`:427-428`).
///
/// This is what keeps the shipped jump-stroke a *stroke*: it can still lift a
/// swimmer off the lake bed, but it can no longer launch the capsule out of the
/// water, which is the behaviour the reference explicitly forbids.
#[inline]
pub(crate) fn clamp_swim_ascent(
    center_y: f32,
    vertical_translation: f32,
    vertical_velocity: f32,
    surface_y: f32,
    half_span: f32,
) -> (f32, f32) {
    let swimlevel = surface_y - half_span * SWIM_HEIGHT_SCALE;
    let starts_submerged = center_y < swimlevel;
    if starts_submerged && center_y + vertical_translation > swimlevel {
        return (0.0, 0.0);
    }
    (vertical_translation, vertical_velocity)
}

/// Integrate a swimmer toward a neutral buoyancy point near the waterline.
/// Gravity is replaced by a critically-damped buoyancy spring; jump remains a
/// bounded upward stroke while submerged. This keeps entry/exit continuous and
/// prevents a falling player from tunnelling through a shallow water volume.
///
/// `input_vertical_active` is the WATAL W1 precedence rule. The reference
/// (OpenMW `movementsolver.cpp:161-165`) gives a live swimmer *no* restoring
/// force at all — below swimlevel its velocity is the movement input and
/// nothing else; buoyancy toward the surface applies only to inert bodies
/// (`:155-161`). The spring here is an engine addition with its own stated
/// job (replace gravity, keep entry/exit continuous, stop a falling player
/// tunnelling a shallow volume), and it does that job for a *passive*
/// swimmer. But it must not fight an active one: at the shipped stiffness a
/// dive stalled ~23 BU below the neutral point — the restoring velocity grew
/// until it exactly cancelled the pitched swim input, so "swim down" simply
/// did not exist. While the player is actively swimming vertically the spring
/// term is therefore dropped and only the water drag remains, which is the
/// reference's own behaviour; releasing the input hands the swimmer back to
/// the spring.
#[allow(clippy::too_many_arguments)] // Pure scalar integrator; grouping would obscure units.
pub(crate) fn swim_vertical_velocity(
    prev_velocity: f32,
    center_y: f32,
    surface_y: f32,
    half_span: f32,
    fraction: f32,
    dt: f32,
    jump_velocity: f32,
    jump_fired: bool,
    input_vertical_active: bool,
) -> f32 {
    if jump_fired {
        return jump_velocity
            .mul_add(0.55, prev_velocity * 0.15)
            .clamp(-120.0, 220.0);
    }
    if input_vertical_active {
        // Drag only — the swimmer's own stroke owns the vertical this frame.
        return (prev_velocity * (-SWIM_DAMPING * dt).exp()).clamp(-120.0, 160.0);
    }
    let target_y = surface_y - half_span * SWIM_HEIGHT_SCALE;
    let spring = (target_y - center_y) * (5.0 + 7.0 * fraction.clamp(0.0, 1.0));
    // #3125 — the decay must be per-second, not per-frame, or the swimmer's
    // approach speed to the waterline varies with refresh rate (a fixed
    // `* 0.72` per call decays ~4.8x faster in wall-clock terms at 144 fps
    // than at 30 fps). `integrate_vertical`'s terrestrial sibling is already
    // dt-correct via `gravity * dt`; this mirrors that.
    (prev_velocity * (-SWIM_DAMPING * dt).exp() + spring * dt).clamp(-120.0, 160.0)
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct DrowningDamage {
    whole: f32,
    remainder: f32,
}

/// Advance the game-invariant breath reserve. Bethesda records do not author
/// a breath duration; the 15-second reserve and 12 HP/s damage rate are
/// engine constants shared by the supported families. Fractional damage is
/// retained so a variable render frame cannot lose health over time.
fn advance_breath(
    previous_breath: f32,
    previous_damage_remainder: f32,
    head_submerged: bool,
    dt: f32,
) -> (f32, DrowningDamage) {
    const MAX_BREATH: f32 = 15.0;
    const DROWNING_DAMAGE_PER_SECOND: f32 = 12.0;
    if !head_submerged {
        return (
            MAX_BREATH,
            DrowningDamage {
                whole: 0.0,
                remainder: 0.0,
            },
        );
    }
    if dt <= 0.0 {
        // #3128 — no time passed, so this must be a no-op: preserve the
        // accumulated breath and fractional damage instead of refilling the
        // reserve. `!head_submerged` above is the only case that should
        // reset state; collapsing the two into one guard let a zero-dt tick
        // (paused / re-entrant call) refill a drowning player to full air.
        return (
            previous_breath.clamp(0.0, MAX_BREATH),
            DrowningDamage {
                whole: 0.0,
                remainder: previous_damage_remainder.max(0.0),
            },
        );
    }
    let previous = previous_breath.clamp(0.0, MAX_BREATH);
    let breath = (previous - dt).max(0.0);
    let exhausted_seconds = (dt - previous).max(0.0);
    let damage = previous_damage_remainder
        .max(0.0)
        .mul_add(1.0, exhausted_seconds * DROWNING_DAMAGE_PER_SECOND);
    let whole = damage.floor();
    (
        breath,
        DrowningDamage {
            whole,
            remainder: damage - whole,
        },
    )
}

/// #7056 — a landing after `seconds` of falling: Oblivion's fall damage (`FallModel`, the `fJumpFall*` rule at the
/// player's Acrobatics) comes off Health through the same sink drowning uses, and a damaging fall feeds Acrobatics once
/// at usage 1 (UESP: 3.0 "each time you take damage from falling ... it does not matter how much damage"). A game with
/// no fall rules takes none. Returns the damage dealt.
pub(crate) fn fall_landing(world: &World, player: EntityId, seconds: f32) -> f32 {
    let Some(model) = world.try_resource::<byroredux_core::character::FallModel>().map(|model| *model) else {
        return 0.0;
    };
    let damage = model.damage(seconds, crate::detection::actor_value(world, player, "Acrobatics"));
    if damage > 0.0 {
        log::info!("fall: landed after {seconds:.2}s of falling, {damage:.1} damage");
        apply_player_drowning_damage(world, player, damage);
        crate::skill_use_emit::on_fall(world);
    }
    damage
}

fn apply_player_drowning_damage(world: &World, player: EntityId, damage: f32) {
    let Some(vitals) = world.get::<ActorVitals>(player).map(|v| *v) else {
        return;
    };
    let Some(mut values) = world.query_mut::<ActorValues>() else {
        return;
    };
    let Some(actor_values) = values.get_mut(player) else {
        return;
    };
    actor_values.apply_damage(vitals.health, damage);
    let dead = actor_values.current(vitals.health) <= 0.0;
    drop(values);
    if dead {
        if let Some(mut dead_q) = world.query_mut::<Dead>() {
            dead_q.insert(player, Dead);
        }
        crate::combat::queue_dead_actor_reconciliation(world, player);
        // #5434 — drowning is a live death; no killer.
        crate::systems::story_events::raise_kill_story_event(world, player, None);
    }
}

/// Compute the next-frame vertical velocity given current state, the
/// jump trigger, and dt. Pure function — pulled out for test
/// pinning. Mirrors the inline math in
/// [`character_controller_system`].
pub(crate) fn integrate_vertical(
    prev_velocity: f32,
    gravity: f32,
    terminal_velocity: f32,
    dt: f32,
    jump_velocity: f32,
    jump_fired: bool,
) -> f32 {
    let mut v = prev_velocity + gravity * dt;
    if v < terminal_velocity {
        v = terminal_velocity;
    }
    if jump_fired {
        v = jump_velocity;
    }
    v
}

/// Resolve one controller tick's ground-contact bit, and the vertical
/// velocity that follows from it.
///
/// #3799 — when this landed, `result.grounded` alone was not a usable
/// answer for a capsule already at rest: rapier 0.22's KCC could not
/// observe contact on a zero-length sweep, and a capsule sitting at
/// resting contact made the grounded branch's exact-gap request (#2857,
/// so a convex floor can't be tunnelled) exactly that. The KCC answered
/// `grounded = false` — gravity unlocked, the next frame requested a real
/// ~0.9 BU descent, that sweep *did* hit the floor, and the writeback
/// re-grounded. The result was a two-frame limit cycle on a body that
/// never moved: `is_grounded` alternating every frame forever,
/// `vertical_velocity` sawtoothing between ~-25 and ~-60, jump input
/// (which gates on `is_grounded`) silently dropped on half of all
/// frames, and the M28.5 diagnostic firing on 58% of them.
///
/// rapier 0.36 closed that hole for the IDLE input — its grounded branch
/// calls the grounded check explicitly when the move is below 1e-5
/// (`control/character_controller.rs`), pinned by
/// `kcc_reports_grounded_for_a_capsule_at_rest` in the physics crate. It did
/// NOT close it for WALKING (#5560): a grounded capsule sliding horizontally
/// at exactly the offset gap gets a `Converged` hit from parry 0.31's
/// support-map cast at a small-but-above-threshold TOI (the contact-normal
/// fallback only covers `toi < 1e-4`) whose GJK normal is tilted 4–21°
/// against the motion; `handle_slopes` reads that as a climbable slope and
/// lifts the capsule by up to ≈ ½ the step, outside the narrowed grounded
/// band, so the KCC alone answers `grounded = false` on a flat floor —
/// measured 80/600 frames walking +X and 8/600 walking diagonally. The
/// probe's walkable hit is what keeps `is_grounded`, and therefore jump,
/// on those frames, so the OR below is still load-bearing while walking, not
/// merely a defence; weakening it on the strength of the idle pin would drop
/// jump input on up to ~13% of walking frames. Pinned by
/// `walking_capsule_loses_kcc_grounded_on_frames_the_support_probe_covers`
/// in the physics crate. And the probe still does two jobs the KCC
/// verdict cannot: the grounded branch's surface correction rides on the
/// probe's hit (the exact gap the #2857 policy clamps), so dropping the
/// probe would reintroduce the 0.05 BU/frame creep on inclined
/// TriMeshes; and — #3971 — `probe_found_support` requires a **walkable**
/// hit normal (`scene::min_walkable_normal_y`), while rapier's
/// `result.grounded` accepts anything within 89.94° of up — before #3971
/// an exterior rock face steeper than `max_slope_climb_deg` set
/// `grounded` — and therefore enabled jump — on a slope
/// `plan_character_spawn` refuses to stand the player on at all. The OR
/// means this operand can only ever ADD ground contact the KCC missed,
/// so it must stay at least as strict as the engine's own standability
/// policy. Consumers this bit grows (fall damage, footsteps, locomotion
/// state) inherit that discipline rather than having to know about it.
///
/// The probe's answer is still only trusted when the probe actually ran:
/// `probe_found_support` is false whenever that probe didn't run — see
/// [`support_probe_enabled`], which owns the three suppressions
/// (airborne, swimming, jump-launch frame) and is pinned separately under
/// #3972 — so this can neither keep a falling character grounded nor
/// re-ground a jump on its launch frame.
/// Whether the per-frame downward support probe runs this frame.
///
/// #3972 / PHYS-D5-2026-09-06-02 — extracted from
/// `character_controller_system`'s `if` so it can be pinned. `#3799`'s entire
/// safety argument is these three clauses: *"the probe is suppressed while
/// airborne, swimming, and on the frame a jump fires, so this can neither keep
/// a falling character grounded nor re-ground a launch."* All three lived in a
/// single impure `if` inside a system with no test caller anywhere in the repo,
/// while the four tests added for #3799 fed `probe_found_support` to
/// [`resolve_ground_contact`] as a hand-written literal — pinning the OR, never
/// the thing that computes its operand. Deleting `!jump_fired` would re-ground
/// a jump on its launch frame (the double-jump / hover class); deleting
/// `!swimming` would let a swimmer's probe assert ground contact off the lake
/// bed. Both left the suite green.
///
/// The clauses, and why each is load-bearing:
/// - `!swimming` — a swimmer is buoyant, not standing; a lake-bed hit within
///   `step_height` must not read as ground contact.
/// - `was_grounded` — the probe is an anti-drift correction for a *resting*
///   capsule. Running it while airborne would let a surface below a falling
///   character cancel the fall before contact.
/// - `!jump_fired` — on the launch frame the capsule is still within
///   `step_height` of the floor it just pushed off, so the probe would find
///   support and immediately re-ground the jump.
pub(crate) fn support_probe_enabled(swimming: bool, was_grounded: bool, jump_fired: bool) -> bool {
    !swimming && was_grounded && !jump_fired
}

/// #5155 — whether the KCC swept a downward request (`desired_vertical`) to no
/// descent at all (`moved_vertical`): the capsule is standing on something,
/// whatever the KCC's grounded bit says. A real fall always descends, so this
/// never fires mid-air.
pub(crate) fn fall_blocked(desired_vertical: f32, moved_vertical: f32) -> bool {
    desired_vertical < -0.01 && moved_vertical > -0.01
}

/// `swimming` is a hard veto on both outputs, not a third input to the OR.
///
/// Reference (OpenMW `movementsolver.cpp:379`): the ground test runs only
/// `if (forceGroundTest || (inertia.z <= 0 && newPosition.z >= swimlevel))` —
/// an actor below swimlevel is never ground-tested at all, so it cannot come
/// out of the solver grounded. [`support_probe_enabled`] already refuses to run
/// the engine's own probe while swimming (#3972), but `kcc_grounded` arrives
/// from Rapier, which knows nothing about water: a swimmer whose capsule brushes
/// the lake bed — routine in the shallows of any authored river — otherwise
/// reads `grounded=true` while buoyant, which re-enables the terrestrial jump
/// and lets the next frame's `support_probe_enabled` fire off the bed.
pub(crate) fn resolve_ground_contact(
    kcc_grounded: bool,
    probe_found_support: bool,
    vertical_velocity: f32,
    swimming: bool,
) -> (bool, f32) {
    if swimming {
        return (false, vertical_velocity);
    }
    let grounded = kcc_grounded || probe_found_support;
    // Landing zeroes residual downward momentum so the next frame's
    // gravity integration starts fresh.
    let next_velocity = if grounded && vertical_velocity < 0.0 {
        0.0
    } else {
        vertical_velocity
    };
    (grounded, next_velocity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::ecs::components::water::WaterKind;

    /// #7348 — the identity sync writes the saved race AND class back onto `Background`, each only when it is a choice
    /// (not 0), and never touches a field the identity has no choice for.
    #[test]
    fn the_identity_sync_restores_the_saved_race_and_class_and_only_those() {
        use byroredux_core::character::{Background, CharacterIdentity};
        let identity = |race_form_id, class_form_id| CharacterIdentity { name: "A".into(), female: false, race_form_id, class_form_id };
        let sync = |identity: CharacterIdentity| {
            let mut world = World::new();
            world.register::<Background>();
            world.register::<CharacterIdentity>();
            let player = world.spawn();
            world.insert_resource(PlayerEntity(Some(player)));
            world.insert(player, Background { race_form_id: 0x19, class_form_id: 0x11 });
            world.insert(player, identity);
            player_identity_sync_system(&world, 0.0);
            let background = world.get::<Background>(player).map(|background| (background.race_form_id, background.class_form_id));
            background.unwrap()
        };
        assert_eq!(sync(identity(0x42, 0x55)), (0x42, 0x55), "both choices");
        assert_eq!(sync(identity(0, 0x55)), (0x19, 0x55), "a class alone leaves the race");
        assert_eq!(sync(identity(0x42, 0)), (0x42, 0x11), "a race alone leaves the class (the record's)");
        assert_eq!(sync(identity(0, 0)), (0x19, 0x11), "no choice at all changes nothing");
    }

    /// #5155 — only a downward request swept to no descent counts as a
    /// blocked fall: a fall that moves, a rise, and an idle frame do not.
    #[test]
    fn a_fall_is_blocked_only_when_a_descent_was_swept_to_nothing() {
        assert!(fall_blocked(-66.7, 0.0), "the restore signature: v=-2000 at 30 fps, no travel");
        assert!(fall_blocked(-1.35, 0.0001));
        assert!(!fall_blocked(-66.7, -66.7), "a real fall descends");
        assert!(!fall_blocked(-66.7, -0.5), "a partial descent onto support is a landing the KCC sees");
        assert!(!fall_blocked(0.0, 0.0), "idle");
        assert!(!fall_blocked(5.0, 0.0), "a jump request");
    }

    /// #5591 — every teleport path goes through `place_character_body`: the
    /// body lands on `Transform` and `GlobalTransform`, its stale free-fall
    /// momentum is cleared, and `rotation: None` leaves its facing alone.
    #[test]
    fn place_character_body_moves_both_transforms_and_clears_momentum() {
        let mut world = World::new();
        let body = world.spawn();
        let facing = Quat::from_rotation_y(0.7);
        world.insert(body, Transform::new(Vec3::ZERO, facing, 1.0));
        world.insert(body, GlobalTransform::new(Vec3::ZERO, facing, 1.0));
        let mut controller = byroredux_physics::CharacterController::HUMAN;
        controller.vertical_velocity = -900.0;
        controller.is_grounded = true;
        controller.wants_jump = true;
        world.insert(body, controller);

        let pos = Vec3::new(10.0, 20.0, 30.0);
        // No physics world in this fixture: the kinematic sync reports false.
        assert_eq!(place_character_body(&world, body, pos, None), Some(false));
        assert_eq!(world.get::<Transform>(body).unwrap().translation, pos);
        assert_eq!(world.get::<Transform>(body).unwrap().rotation, facing);
        assert_eq!(world.get::<GlobalTransform>(body).unwrap().translation, pos);
        let c = *world.get::<byroredux_physics::CharacterController>(body).unwrap();
        assert_eq!((c.vertical_velocity, c.is_grounded, c.wants_jump), (0.0, false, false));

        // An explicit rotation lands on both transforms.
        place_character_body(&world, body, pos, Some(Quat::IDENTITY));
        assert_eq!(world.get::<Transform>(body).unwrap().rotation, Quat::IDENTITY);
        assert_eq!(world.get::<GlobalTransform>(body).unwrap().rotation, Quat::IDENTITY);
    }

    /// #7227 — a placement within `TELEPORT_DISTANCE` of a fall in flight (a quick-load or door arrival a few metres from
    /// where the player was falling) ends that fall: the first landing after it costs nothing.
    #[test]
    fn place_character_body_ends_a_fall_in_flight() {
        use byroredux_core::character::FallTracker;
        let mut world = World::new();
        let body = world.spawn();
        world.insert(body, Transform::from_translation(Vec3::ZERO));
        world.insert_resource(FallTracker::default());
        {
            let mut tracker = world.resource_mut::<FallTracker>();
            assert_eq!(tracker.step([0.0, 100.0, 0.0], true, false, 0.1), None, "standing on the ledge");
            for frame in 1..=5 {
                assert_eq!(tracker.step([0.0, 100.0 - frame as f32 * 10.0, 0.0], false, false, 0.1), None);
            }
        }
        let landing = Vec3::new(0.0, 60.0, 50.0);
        place_character_body(&world, body, landing, None);
        let landed = world.resource_mut::<FallTracker>().step([landing.x, landing.y, landing.z], true, false, 0.1);
        assert_eq!(landed, None, "the half second of pre-placement falling is not charged");
    }

    #[test]
    fn place_character_body_rejects_non_finite_positions_before_writing() {
        let mut world = World::new();
        let body = world.spawn();
        let initial = Vec3::new(1.0, 2.0, 3.0);
        world.insert(body, Transform::from_translation(initial));
        world.insert(body, GlobalTransform::new(initial, Quat::IDENTITY, 1.0));

        assert_eq!(place_character_body(&world, body, Vec3::new(f32::NAN, 0.0, 0.0), None), None);
        assert_eq!(world.get::<Transform>(body).unwrap().translation, initial);
        assert_eq!(world.get::<GlobalTransform>(body).unwrap().translation, initial);
    }

    /// #5591 — no site hand-clears the controller's momentum any more.
    #[test]
    fn momentum_is_cleared_through_one_method() {
        for (name, src) in [
            ("systems/character.rs", include_str!("character.rs")),
            // #5585 — `apply_player_pose` (the body-placement site this
            // scan watches) moved from `save_io.rs` to `save_io/player.rs`.
            ("save_io/player.rs", include_str!("../save_io/player.rs")),
            ("commands/view.rs", include_str!("../commands/view.rs")),
        ] {
            let src = byroredux_core::source_scan::production_text_or_whole(src);
            assert!(
                !src.contains("wants_jump = false"),
                "{name} clears controller momentum by hand — use \
                 CharacterController::clear_momentum (#5591)"
            );
        }
    }

    /// #3260 — recreate the two established sides of the production lock
    /// triangle, then drive the real camera system. Under the CI lock-order
    /// detector, holding GlobalTransform while acquiring CharacterController
    /// closes the cycle and panics here.
    #[test]
    fn camera_follow_does_not_close_character_lock_cycle() {
        if std::env::var_os("BYRO_LOCK_ORDER_CHECK").as_deref() != Some(std::ffi::OsStr::new("1")) {
            return;
        }

        let mut world = World::new();
        let player = world.spawn();
        let camera = world.spawn();
        world.insert_resource(PlayerMode::Character);
        world.insert_resource(PlayerEntity(Some(player)));
        world.insert_resource(ActiveCamera(camera));
        world.insert_resource(InputState::default());
        world.insert(player, Transform::default());
        world.insert(player, GlobalTransform::default());
        world.insert(player, byroredux_physics::CharacterController::HUMAN);
        world.insert(camera, Transform::default());
        world.insert(camera, GlobalTransform::default());

        // Transform -> GlobalTransform (transform propagation's order).
        {
            let _transform = world.query::<Transform>().unwrap();
            let _global = world.query::<GlobalTransform>().unwrap();
        }
        // CharacterController -> Transform (character_controller_system's
        // order). A subsequent GlobalTransform -> CharacterController edge
        // would now close the three-lock cycle.
        {
            let _controller = world
                .query::<byroredux_physics::CharacterController>()
                .unwrap();
            let _transform = world.query::<Transform>().unwrap();
        }

        camera_follow_system(&world, 1.0 / 60.0);
    }

    /// #5124 — in third person the camera sits `THIRD_PERSON_BOOM_BU` behind
    /// the eye, and every gameplay ray (activation, occlusion, melee swing)
    /// took its origin from the camera: melee reach ended at the player's own
    /// head and activation kept 12 BU of 192. Drive the real camera system,
    /// then assert the gameplay ray starts at the eye on the camera's line —
    /// and that first person and fly cam are unchanged.
    #[test]
    fn third_person_gameplay_ray_starts_at_the_eye_not_the_camera() {
        let mut world = World::new();
        let player = world.spawn();
        let camera = world.spawn();
        let body = Vec3::new(100.0, 20.0, -40.0);
        let controller = byroredux_physics::CharacterController::HUMAN;
        world.insert_resource(PlayerMode::Character);
        world.insert_resource(PlayerEntity(Some(player)));
        world.insert_resource(ActiveCamera(camera));
        world.insert_resource(InputState::default());
        world.insert_resource(crate::player_body::PlayerCameraView::ThirdPerson);
        world.insert(player, Transform::new(body, Quat::IDENTITY, 1.0));
        world.insert(player, GlobalTransform::new(body, Quat::IDENTITY, 1.0));
        world.insert(player, controller);
        let eye = body + Vec3::Y * controller.eye_height;
        // Start the camera at eye height so the step-up Y ease is a no-op.
        world.insert(camera, Transform::new(eye, Quat::IDENTITY, 1.0));
        world.insert(camera, GlobalTransform::new(eye, Quat::IDENTITY, 1.0));

        camera_follow_system(&world, 1.0 / 60.0);
        let camera_pos = world.get::<Transform>(camera).unwrap().translation;
        assert!(
            (camera_pos - eye).length() > THIRD_PERSON_BOOM_BU - 1e-3,
            "the third-person camera must sit behind the eye (fixture sanity)"
        );

        let (origin, direction) = crate::interaction::camera_ray(&world).unwrap();
        assert!(
            (origin - eye).length() < 1e-3,
            "third-person gameplay rays must start at the eye {eye:?}, not \
             the camera — got {origin:?}"
        );
        assert!(
            ((eye - camera_pos).normalize() - direction).length() < 1e-4,
            "the ray must stay on the camera's line through the screen centre"
        );

        // First person: camera and eye coincide, origin unchanged.
        world.insert_resource(crate::player_body::PlayerCameraView::FirstPerson);
        camera_follow_system(&world, 1.0 / 60.0);
        let (origin, _) = crate::interaction::camera_ray(&world).unwrap();
        assert!((origin - eye).length() < 1e-3);

        // Fly cam: no player boom applies to a free camera, whatever view
        // the body was last left in.
        world.insert_resource(crate::player_body::PlayerCameraView::ThirdPerson);
        world.insert_resource(PlayerMode::FlyCam);
        let free_pos = world.get::<Transform>(camera).unwrap().translation;
        let (origin, _) = crate::interaction::camera_ray(&world).unwrap();
        assert_eq!(origin, free_pos);
    }

    /// #3265 regression guard: weather inputs are frame-global, so their
    /// resource locks belong before water-storage acquisition and the weather
    /// adjustment must not move back into the per-plane loop.
    #[test]
    fn player_water_state_samples_weather_once_before_water_queries() {
        let src = include_str!("character.rs");
        let fn_start = src
            .find("fn player_water_state(")
            .expect("player_water_state must exist");
        let fn_end = src[fn_start..]
            .find("\n/// OpenMW's `swimlevel")
            .map(|off| fn_start + off)
            .expect("swimlevel docs must follow player_water_state");
        let body = &src[fn_start..fn_end];

        let adjustment = body
            .find("byroredux_physics::weather_wave_adjustment")
            .expect("player water sampling must include weather adjustment");
        let water_query = body
            .find("world.query::<WaterPlane>()")
            .expect("player water sampling must query WaterPlane");
        assert!(
            adjustment < water_query,
            "weather adjustment must run before water storage guards are acquired"
        );
        assert_eq!(
            body.matches("byroredux_physics::weather_wave_adjustment")
                .count(),
            1,
            "weather adjustment must be sampled exactly once per player_water_state call"
        );
    }
    use byroredux_core::ecs::components::water::WaterMaterial;

    /// The controller's sampling sequence: marker first, then the columns.
    fn sample_player_water(world: &World, pos: Vec3, half_span: f32) -> Option<PlayerWaterState> {
        player_water_state(world, pos, half_span)
    }

    /// #5354 — the player's swim state must be tested against the crest the
    /// camera's `SubmersionState` and the renderer see: on a flowing kind the
    /// weather scroll is damped (`WaterKind::weather_scroll_for`). Pre-fix the
    /// player sampled the raw scroll, so near the waterline the swim state and
    /// the underwater tint/audio could disagree by up to one wave amplitude.
    /// The raw-scroll surface is asserted to differ so the test is not vacuous.
    #[test]
    fn player_water_state_samples_the_kind_damped_weather_crest_on_a_river() {
        use byroredux_core::ecs::components::groundcover::WindField;
        use byroredux_core::ecs::resources::TotalTime;

        let material = WaterMaterial {
            wave_amplitude: 12.0,
            wave_frequency: 1.0,
            scroll_a: [0.012, 0.004],
            scroll_b: [-0.006, 0.01],
            ..Default::default()
        };

        let mut world = World::new();
        world.register::<WaterPlane>();
        world.register::<WaterVolume>();
        let river = world.spawn();
        world.insert(
            river,
            WaterPlane {
                kind: WaterKind::River,
                material,
                damage_per_second: 0.0,
            },
        );
        world.insert(
            river,
            WaterVolume {
                min: [-100.0, -100.0, -100.0],
                max: [100.0, 0.0, 100.0],
            },
        );
        world.insert_resource(WindField {
            // A crosswind: damping turns the ripple heading, seen away from the origin.
            direction: [0.0, 1.0],
            speed: 60.0,
            gust_amplitude: 0.0,
            gust_frequency: 0.0,
        });
        let t = 3.7_f32;
        world.insert_resource(TotalTime(t));

        let pos = Vec3::new(60.0, -5.0, 40.0);
        let state = sample_player_water(&world, pos, 32.0).expect("player is in the column");

        let (scroll, scale) = byroredux_physics::weather_wave_adjustment(&world, t);
        let damped = byroredux_physics::authored_wave_height_with_weather(
            &material,
            pos,
            t,
            WaterKind::River.weather_scroll_for(scroll),
            scale,
        );
        let raw =
            byroredux_physics::authored_wave_height_with_weather(&material, pos, t, scroll, scale);
        assert!((damped - raw).abs() > 0.25, "fixture: crests must differ");
        assert!(
            (state.surface_y - damped).abs() < 1.0e-3,
            "player surface {} must follow the damped crest {} (raw would be {})",
            state.surface_y,
            damped,
            raw
        );
    }

    /// #6488 — the two-samplers rule for the river current: over a shallow bed
    /// a swimmer is pushed by the same slowed, bank-turned flow as the barrel
    /// beside them (`WaterFlow::over_bed`), not by the plane's full authored
    /// flow, and the state the contact publishes carries that same vector.
    #[test]
    fn a_river_current_over_a_shallow_bed_matches_the_dynamic_bodys_flow() {
        use byroredux_core::ecs::components::water::{WaterBedField, WATER_RIVER_SPEED_MIN};

        let authored = WaterFlow::new([1.0, 0.0, 0.0], 8.0);
        let build = |kind: WaterKind| {
            let mut world = World::new();
            world.register::<WaterPlane>();
            world.register::<WaterVolume>();
            world.register::<WaterFlow>();
            world.register::<WaterBedField>();
            let plane = world.spawn();
            world.insert(
                plane,
                WaterPlane { kind, material: WaterMaterial::default(), damage_per_second: 0.0 },
            );
            world.insert(
                plane,
                WaterVolume { min: [-100.0, -100.0, -100.0], max: [100.0, 0.0, 100.0] },
            );
            world.insert(plane, authored);
            // Depth 0 everywhere: the waterline, where a river runs at its slowest.
            world.insert(
                plane,
                WaterBedField::new([-1000.0, -1000.0], 100.0, 21, vec![0.0; 21 * 21]).unwrap(),
            );
            world
        };
        let pos = Vec3::new(0.0, -5.0, 0.0);

        let river = build(WaterKind::River);
        let flow = sample_player_water(&river, pos, 32.0).expect("in the column").flow.expect("river flows");
        // Resolve the plane's entity first and drop that read before the bed query, so the
        // test takes WaterPlane then WaterBedField, the order `sample_player_water` takes.
        let plane_entity = river.query::<WaterPlane>().unwrap().iter().next().unwrap().0;
        let bed = river.query::<WaterBedField>().and_then(|q| q.get(plane_entity).cloned()).unwrap();
        let dynamic =
            byroredux_physics::local_current(WaterKind::River, authored, Some(&bed), pos.x, pos.z);
        assert_eq!(
            (flow.direction, flow.speed),
            (dynamic.direction, dynamic.speed),
            "player and dynamic samplers resolve one current"
        );
        assert!(
            (flow.speed - authored.speed * WATER_RIVER_SPEED_MIN).abs() < 1.0e-3,
            "a waterline river runs at WATER_RIVER_SPEED_MIN of the plane speed: {}",
            flow.speed
        );

        // Every other kind keeps the plane's flow verbatim, bed or no bed.
        let lake = build(WaterKind::Calm);
        let calm = sample_player_water(&lake, pos, 32.0).expect("in the column").flow.expect("flow kept");
        assert_eq!((calm.direction, calm.speed), (authored.direction, authored.speed));
    }

    /// #5129 — a placed current box that extends past its plane's XZ
    /// footprint still pushes the player there, as the dynamic path's
    /// marker arm pushes a barrel there (`frac = 1.0`, no plane needed).
    /// Pre-fix the marker was read only inside a submerged plane column.
    #[test]
    fn a_marker_outside_every_plane_still_drifts_the_player() {
        use byroredux_core::ecs::components::water::WaterCurrentVolume;

        let mut world = World::new();
        world.register::<WaterPlane>();
        world.register::<WaterVolume>();
        world.register::<WaterCurrentVolume>();

        let lake = world.spawn();
        world.insert(
            lake,
            WaterPlane {
                kind: WaterKind::Calm,
                material: WaterMaterial::default(),
                damage_per_second: 0.0,
            },
        );
        world.insert(
            lake,
            WaterVolume {
                min: [-10.0, -5.0, -10.0],
                max: [10.0, 0.0, 10.0],
            },
        );
        // The rapids box runs from inside the lake to x = 40, well past the
        // plane's x = 10 edge.
        let marker = world.spawn();
        world.insert(
            marker,
            WaterCurrentVolume {
                volume: WaterVolume {
                    min: [5.0, -5.0, -2.0],
                    max: [40.0, 0.0, 2.0],
                },
                flow: WaterFlow {
                    direction: [1.0, 0.0, 0.0],
                    speed: 3.0,
                },
            },
        );

        let pos = Vec3::new(30.0, -2.5, 0.0); // in the marker, outside the plane
        assert!(
            sample_player_water(&world, pos, 40.0).is_none(),
            "no plane column covers x = 30 — no swim state"
        );
        let marker_flow = placed_current_flow_at(&world, pos);
        assert_eq!(marker_flow.map(|f| f.speed), Some(3.0));
        let dt = 1.0 / 60.0;
        let drift = player_current_drift(None, marker_flow, dt);
        assert!(
            (drift.x - 3.0 * 0.35 * dt).abs() < 1e-6 && drift.y == 0.0 && drift.z == 0.0,
            "the marker must push the player at full strength, got {drift:?}"
        );

        // Outside the marker: nothing.
        let dry = Vec3::new(60.0, -2.5, 0.0);
        assert!(placed_current_flow_at(&world, dry).is_none());
        assert_eq!(
            player_current_drift(None, placed_current_flow_at(&world, dry), dt),
            Vec3::ZERO
        );
    }

    /// #5357 — while swimming, the two current sources keep their own
    /// scales, mirroring the dynamic path: the plane column's flow is
    /// scaled by the submerged fraction, the placed marker applies at full
    /// strength. Pre-#5357 the composed vector was scaled by the fraction
    /// as a whole, so the walk→swim boundary stepped the marker's drift
    /// down by the fraction while the barrel beside the swimmer kept the
    /// full current.
    #[test]
    fn swimming_drift_scales_the_plane_by_fraction_and_the_marker_at_full_strength() {
        let dt = 1.0 / 60.0;
        let state = PlayerWaterState {
            surface_y: 0.0,
            fraction: 0.5,
            flow: Some(WaterFlow {
                direction: [0.0, 0.0, 1.0],
                speed: 2.0,
            }),
            damage_per_second: 0.0,
            surface_entity: 0,
        };
        let marker = Some(WaterFlow {
            direction: [1.0, 0.0, 0.0],
            speed: 9.0,
        });
        let drift = player_current_drift(Some(&state), marker, dt);
        assert!(
            (drift.x - 9.0 * 0.35 * dt).abs() < 1e-6,
            "the marker must stay at full strength while swimming, got {drift:?}"
        );
        assert!(
            (drift.z - 2.0 * 0.35 * 0.5 * dt).abs() < 1e-6,
            "the plane column keeps its fraction scaling, got {drift:?}"
        );

        // A calm plane must not swallow the marker either: a barrel in a
        // current box on a calm lake feels the full marker current, and so
        // must the swimmer (pre-#5357 this case returned ZERO).
        let calm = PlayerWaterState { flow: None, ..state };
        let drift = player_current_drift(Some(&calm), marker, dt);
        assert!(
            (drift.x - 9.0 * 0.35 * dt).abs() < 1e-6 && drift.z == 0.0,
            "a calm column must not discount the marker, got {drift:?}"
        );

        // Calm water with no marker anywhere: nothing.
        assert_eq!(player_current_drift(Some(&calm), None, dt), Vec3::ZERO);
    }

    /// #4791 — the `WaterCurrentVolume` storage exists only after an XWCU
    /// reference spawns a marker, so most water cells never create it. The
    /// #4691 rewrite put that query's `?` in a block, where it returned
    /// `None` from the whole sampler: no swim, breath or water damage in any
    /// session without a marker. The sibling test registers the storage and
    /// could not see it.
    #[test]
    fn player_water_state_survives_an_unregistered_current_volume_storage() {
        let mut world = World::new();
        world.register::<WaterPlane>();
        world.register::<WaterVolume>();

        let lake = world.spawn();
        world.insert(
            lake,
            WaterPlane {
                kind: WaterKind::Calm,
                material: WaterMaterial::default(),
                damage_per_second: 0.0,
            },
        );
        world.insert(
            lake,
            WaterVolume {
                min: [-10.0, -5.0, -10.0],
                max: [10.0, 0.0, 10.0],
            },
        );

        let state = sample_player_water(&world, Vec3::new(0.0, -2.5, 0.0), 40.0)
            .expect("a submerged capsule must get a water state with no current markers loaded");
        assert!(state.flow.is_none());
    }

    /// #3974 — the kinematic player's sampler reads a placed
    /// `WaterCurrentVolume` marker containing the capsule centre
    /// (#3114/#3268); water outside the marker stays calm. #5357 — the
    /// marker never enters the column state itself (the published
    /// `WaterContact.flow` is the plane's own flow, dynamic-path parity);
    /// it reaches the swimmer through `player_current_drift`, where both
    /// sources contribute additively with their own scales.
    #[test]
    fn the_marker_reaches_the_swimmer_through_drift_not_the_column_state() {
        use byroredux_core::ecs::components::water::WaterCurrentVolume;

        let mut world = World::new();
        world.register::<WaterPlane>();
        world.register::<WaterVolume>();
        world.register::<WaterFlow>();
        world.register::<WaterCurrentVolume>();

        let lake = world.spawn();
        world.insert(
            lake,
            WaterPlane {
                kind: WaterKind::Calm,
                material: WaterMaterial::default(),
                damage_per_second: 0.0,
            },
        );
        world.insert(
            lake,
            WaterVolume {
                min: [-10.0, -5.0, -10.0],
                max: [10.0, 0.0, 10.0],
            },
        );
        let marker = world.spawn();
        world.insert(
            marker,
            WaterCurrentVolume {
                volume: WaterVolume {
                    min: [-2.0, -5.0, -2.0],
                    max: [2.0, 0.0, 2.0],
                },
                flow: WaterFlow {
                    direction: [1.0, 0.0, 0.0],
                    speed: 3.0,
                },
            },
        );

        let dt = 1.0 / 60.0;
        let pos = Vec3::new(0.0, -2.5, 0.0); // capsule centre inside both
        let state = sample_player_water(&world, pos, 40.0).expect("submerged");
        assert!(
            state.flow.is_none(),
            "a calm plane's column state stays calm — the marker travels the \
             drift path, not the state (#5357)"
        );
        let drift =
            player_current_drift(Some(&state), placed_current_flow_at(&world, pos), dt);
        assert!(
            (drift.x - 3.0 * 0.35 * dt).abs() < 1e-6 && drift.z == 0.0,
            "the marker must push the swimmer at full strength, got {drift:?}"
        );

        // #4691 — when the plane ALSO authors a flow, both sources reach
        // the swimmer: the state carries the plane's own flow verbatim,
        // and the drift composes plane × fraction + marker × 1.0, the same
        // both-sources composition the dynamic path applies to the barrel
        // beside the swimmer.
        world.insert(
            lake,
            WaterFlow {
                direction: [0.0, 0.0, 1.0],
                speed: 1.0,
            },
        );
        let state = sample_player_water(&world, pos, 40.0).expect("submerged");
        let plane_flow = state.flow.expect("the plane's own flow");
        assert_eq!(
            (plane_flow.speed, plane_flow.direction),
            (1.0, [0.0, 0.0, 1.0]),
            "the state carries the plane verbatim, not composed"
        );
        let drift =
            player_current_drift(Some(&state), placed_current_flow_at(&world, pos), dt);
        assert!(
            (drift.x - 3.0 * 0.35 * dt).abs() < 1e-6
                && (drift.z - 1.0 * 0.35 * state.fraction * dt).abs() < 1e-6,
            "plane × fraction + marker × 1.0, got {drift:?} (fraction {})",
            state.fraction
        );

        // Outside the marker the plane flows alone — verbatim, not summed.
        let outside =
            sample_player_water(&world, Vec3::new(8.0, -2.5, 0.0), 40.0).expect("submerged");
        let outside_flow = outside.flow.expect("the plane's own flow");
        assert_eq!(
            (outside_flow.speed, outside_flow.direction),
            (1.0, [0.0, 0.0, 1.0])
        );
        let drift = player_current_drift(
            Some(&outside),
            placed_current_flow_at(&world, Vec3::new(8.0, -2.5, 0.0)),
            dt,
        );
        assert!(
            drift.x == 0.0 && (drift.z - 1.0 * 0.35 * outside.fraction * dt).abs() < 1e-6,
            "outside the marker only the plane's share remains, got {drift:?}"
        );
    }

    #[test]
    fn papyrus_control_and_restraint_state_gate_player_movement() {
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        let player = world.spawn();
        assert!(player_accepts_movement_input(&world, player));

        world
            .resource_mut::<byroredux_scripting::PlayerControlState>()
            .ai_driven = true;
        assert!(!player_accepts_movement_input(&world, player));

        world
            .resource_mut::<byroredux_scripting::PlayerControlState>()
            .ai_driven = false;
        world.insert(
            player,
            byroredux_scripting::ActorControlState { restrained: true, ..Default::default() },
        );
        assert!(!player_accepts_movement_input(&world, player));
    }

    /// #2869 — a door arrival must land the capsule ON the destination floor,
    /// standing at the same height cold start would place it, not `eye_height`
    /// below the floor-level XTEL pose.
    ///
    /// The two engine paths disagreed by ~120 BU for the same door: cold start
    /// puts the capsule *centre* at `floor + half_height + radius +
    /// kcc_offset` (= +68 for HUMAN), while the transition path handed the
    /// floor-level camera pose to `snap_character_body_to_camera`, which
    /// subtracts `eye_height` (= -52). The assertion is written against the
    /// cold-start formula rather than a literal so a controller re-tune moves
    /// both together, plus an explicit floor-not-below check that fails on the
    /// pre-fix number for any tuning.
    #[test]
    fn door_arrival_grounds_the_capsule_on_the_destination_floor() {
        const FLOOR_Y: f32 = 200.0;

        let mut world = World::new();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<byroredux_core::ecs::components::collision::CollisionShape>();
        world.register::<byroredux_core::ecs::components::collision::RigidBodyData>();
        world.register::<byroredux_physics::CharacterController>();
        world.register::<byroredux_physics::RapierHandles>();
        world.insert_resource(byroredux_physics::PhysicsWorld::new());

        // A wide static slab whose TOP surface is the destination floor.
        let floor = world.spawn();
        let slab_half_height = 10.0;
        let slab_center = Vec3::new(0.0, FLOOR_Y - slab_half_height, 0.0);
        world.insert(floor, Transform::new(slab_center, Quat::IDENTITY, 1.0));
        world.insert(
            floor,
            GlobalTransform::new(slab_center, Quat::IDENTITY, 1.0),
        );
        world.insert(
            floor,
            byroredux_core::ecs::components::collision::CollisionShape::Cuboid {
                half_extents: Vec3::new(500.0, slab_half_height, 500.0),
            },
        );
        world.insert(
            floor,
            byroredux_core::ecs::components::collision::RigidBodyData::static_body(),
        );

        // The player capsule, parked far away in the "source cell".
        let cc = byroredux_physics::CharacterController::HUMAN;
        let player = world.spawn();
        let stale = Vec3::new(-9000.0, -9000.0, -9000.0);
        world.insert(player, Transform::new(stale, Quat::IDENTITY, 1.0));
        world.insert(player, GlobalTransform::new(stale, Quat::IDENTITY, 1.0));
        world.insert(player, cc);
        world.insert_resource(PlayerEntity(Some(player)));

        let camera = world.spawn();
        world.insert(camera, Transform::IDENTITY);
        world.insert(camera, GlobalTransform::IDENTITY);
        world.insert_resource(ActiveCamera(camera));

        // The XTEL destination: floor level, as authored.
        let destination = Vec3::new(0.0, FLOOR_Y, 0.0);
        assert!(ground_character_body_at(&world, destination));

        let body_y = world
            .query::<Transform>()
            .unwrap()
            .get(player)
            .unwrap()
            .translation
            .y;
        let kcc_offset = byroredux_physics::ContactConfig::DEFAULT.kcc_offset_bu;
        let expected = FLOOR_Y + cc.half_height + cc.radius + kcc_offset;
        assert!(
            (body_y - expected).abs() < 1.0,
            "capsule centre landed at {body_y}, want the cold-start height {expected}"
        );

        // The pre-fix path put the capsule CENTRE below the floor (and its
        // feet a further `half_height + radius` under that). Independent of
        // any tuning, the feet must end up at or above the floor.
        let feet_y = body_y - cc.half_height - cc.radius;
        assert!(
            feet_y >= FLOOR_Y - 0.5,
            "capsule feet at {feet_y} are below the destination floor {FLOOR_Y} — \
             buried, exactly the #2869 failure"
        );

        // The camera follows FROM the body, not the other way round.
        let camera_y = world
            .query::<Transform>()
            .unwrap()
            .get(camera)
            .unwrap()
            .translation
            .y;
        assert!((camera_y - (body_y + cc.eye_height)).abs() < 1e-3);
    }

    /// A destination with no floor beneath it must fall back to the authored
    /// height rather than to the eye-height subtraction — the cold-start
    /// ladder's own fallback. Nothing is spawned to stand on here, so the
    /// probe misses by construction.
    #[test]
    fn door_arrival_with_no_probe_hit_falls_back_to_the_authored_height() {
        let mut world = World::new();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<byroredux_core::ecs::components::collision::CollisionShape>();
        world.register::<byroredux_core::ecs::components::collision::RigidBodyData>();
        world.register::<byroredux_physics::CharacterController>();
        world.register::<byroredux_physics::RapierHandles>();
        world.insert_resource(byroredux_physics::PhysicsWorld::new());

        let cc = byroredux_physics::CharacterController::HUMAN;
        let player = world.spawn();
        world.insert(player, Transform::IDENTITY);
        world.insert(player, GlobalTransform::IDENTITY);
        world.insert(player, cc);
        world.insert_resource(PlayerEntity(Some(player)));

        let destination = Vec3::new(12.0, 500.0, -34.0);
        assert!(ground_character_body_at(&world, destination));

        let body = world
            .query::<Transform>()
            .unwrap()
            .get(player)
            .unwrap()
            .translation;
        let kcc_offset = byroredux_physics::ContactConfig::DEFAULT.kcc_offset_bu;
        let expected = destination.y + cc.half_height + cc.radius + kcc_offset;
        assert!(
            (body.y - expected).abs() < 1e-3,
            "probe miss should stand ON the authored destination height, got {}",
            body.y
        );
        assert!((body.x - destination.x).abs() < 1e-3);
        assert!((body.z - destination.z).abs() < 1e-3);
    }

    /// Free-fall: gravity accumulates frame-by-frame, capped at
    /// terminal velocity. Pin the integration so a refactor can't
    /// silently swap to a different integrator.
    ///
    /// #2886 — the constants are READ from the preset, not transcribed. The
    /// pre-fix literals (`g = -1373.4`, `jv = 380.0`) had been superseded by
    /// a 2× jump-height / 1.5× hang-time retune (`gravity = -1220.8`,
    /// `jump_velocity = 506.6667`) that these tests never noticed, while
    /// their comments claimed to pin the preset. A link asserted only in a
    /// comment is not a link.
    #[test]
    fn integrate_vertical_free_fall_accumulates_to_terminal() {
        let human = byroredux_physics::CharacterController::HUMAN;
        let g = human.gravity;
        let tv = human.terminal_velocity;
        let mut v = 0.0;
        let dt = 1.0 / 60.0;
        for _ in 0..60 {
            v = integrate_vertical(v, g, tv, dt, 0.0, false);
        }
        // After ~1 second of free-fall, velocity is g (capped well above
        // tv since |g| < |tv|).
        assert!(v < 0.0, "must be falling");
        assert!(v > tv, "must not exceed terminal velocity");
        assert!(
            (v - g).abs() < 1.0,
            "velocity ≈ g after 1 s of accumulation; got {v}"
        );
    }

    /// Terminal velocity is a clamp on the downward direction.
    #[test]
    fn integrate_vertical_clamps_at_terminal() {
        let human = byroredux_physics::CharacterController::HUMAN;
        let g = human.gravity;
        let tv = human.terminal_velocity;
        // Start already at terminal — one more step shouldn't go past.
        let v = integrate_vertical(tv, g, tv, 1.0 / 60.0, 0.0, false);
        assert_eq!(v, tv);
    }

    /// Jump fires regardless of falling velocity; that's correct
    /// behaviour for a discrete impulse, and matches Bethesda's
    /// "always available when grounded" jump model.
    #[test]
    fn integrate_vertical_jump_replaces_velocity() {
        let human = byroredux_physics::CharacterController::HUMAN;
        let g = human.gravity;
        let tv = human.terminal_velocity;
        let jv = human.jump_velocity;
        let v = integrate_vertical(tv, g, tv, 1.0 / 60.0, jv, true);
        assert_eq!(v, jv, "jump must set velocity to jump_velocity exactly");
    }

    /// WASD strafe-right + yaw=0 → world +X motion (no Z).
    #[test]
    fn horizontal_motion_strafe_right_at_zero_yaw() {
        let motion = horizontal_motion(0.0, Vec3::new(1.0, 0.0, 0.0), 220.0, 1.0 / 60.0);
        let expected_speed = 220.0 / 60.0;
        assert!(
            (motion.x - expected_speed).abs() < 0.01,
            "x ≈ {expected_speed}; got {}",
            motion.x
        );
        assert!(motion.y.abs() < 1e-6, "y always zero");
        assert!(motion.z.abs() < 0.01, "z ≈ 0 at yaw=0; got {}", motion.z);
    }

    /// WASD forward + yaw=0 → world -Z motion. Camera looks down -Z
    /// in engine space.
    #[test]
    fn horizontal_motion_forward_at_zero_yaw() {
        let motion = horizontal_motion(0.0, Vec3::new(0.0, 0.0, 1.0), 220.0, 1.0 / 60.0);
        let expected_speed = 220.0 / 60.0;
        assert!(motion.x.abs() < 0.01);
        assert!(motion.y.abs() < 1e-6);
        assert!(
            (motion.z - (-expected_speed)).abs() < 0.01,
            "z ≈ {} (negative); got {}",
            -expected_speed,
            motion.z
        );
    }

    /// Yaw=90° rotates "forward" (-Z) to "right" (+X) in standard
    /// Y-up right-handed coords. WASD-forward + yaw=90° → world -X.
    #[test]
    fn horizontal_motion_forward_at_90_yaw() {
        let motion = horizontal_motion(
            std::f32::consts::FRAC_PI_2,
            Vec3::new(0.0, 0.0, 1.0),
            220.0,
            1.0 / 60.0,
        );
        let expected_speed = 220.0 / 60.0;
        // 90° yaw rotates -Z → -X, so forward becomes -X.
        assert!(
            (motion.x - (-expected_speed)).abs() < 0.01,
            "x ≈ {} at yaw=90°; got {}",
            -expected_speed,
            motion.x
        );
        assert!(motion.z.abs() < 0.01);
    }

    /// Zero input → zero output (no NaN from normalising the zero
    /// vector).
    #[test]
    fn horizontal_motion_zero_input_is_zero() {
        let motion = horizontal_motion(1.234, Vec3::ZERO, 220.0, 1.0 / 60.0);
        assert_eq!(motion, Vec3::ZERO);
    }

    /// Diagonal motion preserves the speed cap — strafe-and-forward
    /// shouldn't go √2× faster than pure forward.
    #[test]
    fn horizontal_motion_diagonal_does_not_exceed_speed() {
        let dt = 1.0 / 60.0;
        let speed = 220.0;
        let forward_only = horizontal_motion(0.0, Vec3::new(0.0, 0.0, 1.0), speed, dt);
        let diag = horizontal_motion(0.0, Vec3::new(1.0, 0.0, 1.0), speed, dt);
        let forward_len = forward_only.length();
        let diag_len = diag.length();
        assert!(
            (forward_len - diag_len).abs() < 0.01,
            "diagonal length must match forward-only length (input is normalised); \
             forward={forward_len}, diag={diag_len}"
        );
    }

    #[test]
    fn swimlevel_keeps_shallow_wading_out_of_swim_mode() {
        assert!(!swimlevel_reached(90.0, 100.0, 50.0));
        assert!(swimlevel_reached(80.0, 100.0, 50.0));
        assert!(!swimlevel_reached(82.5, 100.0, 50.0));
    }

    #[test]
    fn swimming_replaces_gravity_with_bounded_buoyancy() {
        let v = swim_vertical_velocity(0.0, 0.0, 100.0, 50.0, 1.0, 1.0 / 60.0, 380.0, false, false);
        assert!(v > 0.0, "a submerged swimmer below the neutral point rises");
        assert!(v < 160.0, "buoyancy must remain bounded");

        let jump = swim_vertical_velocity(
            -80.0,
            80.0,
            100.0,
            50.0,
            0.5,
            1.0 / 60.0,
            380.0,
            true,
            false,
        );
        assert!(
            jump > 0.0 && jump <= 220.0,
            "swim stroke is a bounded upward impulse"
        );
    }

    #[test]
    fn swimming_damps_downward_velocity_near_surface() {
        let v = swim_vertical_velocity(
            -120.0,
            82.5,
            100.0,
            50.0,
            0.8,
            1.0 / 60.0,
            380.0,
            false,
            false,
        );
        assert!(v > -120.0, "water drag must reduce a falling speed");
    }

    /// #3125 — one step at 1/60s and two half-steps at 1/120s must land close
    /// together. The old `prev_velocity * 0.72` decay was per-frame, not
    /// per-second, so it diverged sharply across frame rates (~7.8 BU/s here
    /// vs the ~0.15 BU/s of remaining Euler discretization error below).
    #[test]
    fn swim_damping_is_frame_rate_independent() {
        let (center_y, surface_y, half_span, fraction, jump_velocity) =
            (70.0, 100.0, 50.0, 0.6, 380.0);
        let full = swim_vertical_velocity(
            -40.0,
            center_y,
            surface_y,
            half_span,
            fraction,
            1.0 / 60.0,
            jump_velocity,
            false,
            false,
        );
        let half1 = swim_vertical_velocity(
            -40.0,
            center_y,
            surface_y,
            half_span,
            fraction,
            1.0 / 120.0,
            jump_velocity,
            false,
            false,
        );
        let half2 = swim_vertical_velocity(
            half1,
            center_y,
            surface_y,
            half_span,
            fraction,
            1.0 / 120.0,
            jump_velocity,
            false,
            false,
        );
        assert!(
            (full - half2).abs() < 0.3,
            "swim damping should be ~frame-rate independent: one 1/60s step = {full}, two 1/120s steps = {half2}"
        );
    }

    #[test]
    fn authored_water_wave_height_is_bounded_and_time_varying() {
        let material = WaterMaterial {
            wave_amplitude: 4.0,
            wave_frequency: 1.0,
            scroll_a: [
                byroredux_core::ecs::components::water::WATER_WAVE_DEFAULT_SCROLL_A,
                0.0,
            ],
            scroll_b: [
                0.0,
                byroredux_core::ecs::components::water::WATER_WAVE_DEFAULT_SCROLL_B,
            ],
            ..WaterMaterial::default()
        };
        let position = Vec3::new(113.0, 0.0, -47.0);
        let at_start = byroredux_physics::authored_wave_height_with_weather(
            &material, position, 0.0, [0.0; 2], 1.0,
        );
        let later = byroredux_physics::authored_wave_height_with_weather(
            &material, position, 0.37, [0.0; 2], 1.0,
        );
        assert!(at_start.is_finite() && later.is_finite());
        assert!(at_start.abs() <= 4.0 && later.abs() <= 4.0);
        assert!(
            (at_start - later).abs() > 1.0e-4,
            "authored waves must move the player contact surface over time"
        );
    }

    #[test]
    fn breath_replenishes_at_surface_and_drowns_after_reserve() {
        let (breath, damage) = advance_breath(2.0, 0.25, false, 1.0);
        assert_eq!(breath, 15.0);
        assert_eq!(damage.whole, 0.0);
        assert_eq!(damage.remainder, 0.0);

        let (breath, damage) = advance_breath(0.0, 0.25, true, 0.25);
        assert_eq!(breath, 0.0);
        assert_eq!(damage.whole, 3.0);
        assert!((damage.remainder - 0.25).abs() < 1e-6);
    }

    #[test]
    fn breath_preserves_fractional_damage_between_ticks() {
        let (_, first) = advance_breath(0.0, 0.0, true, 1.0 / 60.0);
        assert_eq!(first.whole, 0.0);
        let (_, second) = advance_breath(0.0, first.remainder, true, 1.0 / 60.0);
        assert!(second.whole >= 0.0);
        assert!(second.remainder < 1.0);
    }

    /// #3128 — a zero-dt tick while submerged must be a no-op, not a full
    /// refill. Only `!head_submerged` (surfacing) should reset the reserve.
    #[test]
    fn zero_dt_tick_while_submerged_does_not_refill_breath() {
        let (breath, damage) = advance_breath(3.0, 0.6, true, 0.0);
        assert_eq!(breath, 3.0, "no time passed — breath must not be refilled");
        assert_eq!(damage.whole, 0.0, "no time passed — no damage accrues");
        assert_eq!(
            damage.remainder, 0.6,
            "accumulated fractional damage must survive a zero-dt tick"
        );
    }

    /// #5548 — the controller must not apply authored harmful-water damage:
    /// the player's published `WaterContact` + `ActorVitals` make
    /// `water_damage_system` its single owner. Source-shape pin on the
    /// production text (everything before the first test module).
    #[test]
    fn the_controller_leaves_authored_water_damage_to_water_damage_system() {
        let src = include_str!("character.rs");
        let production = byroredux_core::source_scan::production_text(src);
        assert!(
            !production.contains("water_damage_for_contact"),
            "authored water damage must be applied only by water_damage_system"
        );
        assert!(
            production.contains("fn sync_player_water_contact")
                && production.contains("damage_per_second: state.damage_per_second"),
            "the player must keep publishing the damage on its WaterContact"
        );
    }

    /// #7056: a landing after a fall that hurts takes the documented damage off Health and feeds Acrobatics once at usage 1
    /// (3.0), however much it took; a fall too short to hurt, and a game with no fall rules, do neither.
    #[test]
    fn a_damaging_landing_costs_health_and_feeds_acrobatics() {
        use byroredux_core::character::{CharacterRuleset, FallModel, LevelingModel};
        use byroredux_plugin::esm::records::{AvifRecord, EsmIndex};
        use byroredux_scripting::oblivion_skill_use::PendingSkillUse;
        const ACROBATICS_AV: u32 = 0x3E;
        let build = |model: Option<FallModel>| {
            let mut world = World::new();
            world.register::<ActorValues>();
            world.register::<ActorVitals>();
            world.register::<Dead>();
            world.register::<byroredux_scripting::story_manager::StoryEvent>();
            world.insert_resource(crate::combat::PendingDeathReconciliations::default());
            world.insert_resource(CharacterRuleset::new(LevelingModel::OBLIVION));
            world.insert_resource(PendingSkillUse::default());
            let mut index = EsmIndex::default();
            index.actor_values.insert(ACROBATICS_AV, AvifRecord { form_id: ACROBATICS_AV, editor_id: "AVAcrobatics".into(), ..Default::default() });
            world.insert_resource(byroredux_scripting::ActorValueNames::from_index(&index));
            if let Some(model) = model {
                world.insert_resource(model);
            }
            let player = world.spawn();
            world.insert(player, ActorVitals { health: 7 });
            world.insert(player, ActorValues::from_pairs([(7, 200.0), (ACROBATICS_AV, 0.0)]));
            (world, player)
        };
        let acrobatics = |world: &World| -> Vec<(u32, f32)> { world.resource::<PendingSkillUse>().0.iter().map(|r| (r.skill, r.amount)).collect() };
        // A 0.5 s fall at Acrobatics 0: 0.5 * 80 * 1.25 = 50.
        let (world, player) = build(Some(FallModel::OBLIVION));
        let damage = fall_landing(&world, player, 0.5);
        assert!((damage - 50.0).abs() < 1e-3, "{damage}");
        assert!((world.get::<ActorValues>(player).unwrap().current(7) - 150.0).abs() < 1e-3);
        assert_eq!(acrobatics(&world), vec![(26, 3.0)], "Acrobatics, usage 1");
        // A fall under fJumpFallTimeMin does nothing and feeds nothing.
        let (world, player) = build(Some(FallModel::OBLIVION));
        assert_eq!(fall_landing(&world, player, 0.1), 0.0);
        assert_eq!(world.get::<ActorValues>(player).unwrap().current(7), 200.0);
        assert!(acrobatics(&world).is_empty());
        // A game with no fall rules takes no fall damage.
        let (world, player) = build(None);
        assert_eq!(fall_landing(&world, player, 2.0), 0.0);
        assert_eq!(world.get::<ActorValues>(player).unwrap().current(7), 200.0);
        assert!(acrobatics(&world).is_empty());
        // A fall that kills still feeds (the damage counts, not the survival) and marks the death.
        let (world, player) = build(Some(FallModel::OBLIVION));
        fall_landing(&world, player, 3.0);
        assert!(world.get::<Dead>(player).is_some());
    }

    #[test]
    fn drowning_damage_uses_actor_vitals_and_marks_death() {
        let mut world = World::new();
        world.register::<ActorValues>();
        world.register::<ActorVitals>();
        world.register::<Dead>();
        world.register::<byroredux_scripting::story_manager::StoryEvent>();
        world.insert_resource(crate::combat::PendingDeathReconciliations::default());
        let player = world.spawn();
        world.insert(player, ActorVitals { health: 7 });
        world.insert(player, ActorValues::from_pairs([(7, 5.0)]));

        apply_player_drowning_damage(&world, player, 5.0);

        assert_eq!(world.get::<ActorValues>(player).unwrap().current(7), 0.0);
        assert!(world.get::<Dead>(player).is_some());
        let kill = world
            .query::<byroredux_scripting::story_manager::StoryEvent>()
            .and_then(|events| events.get(player).copied())
            .expect("#5434: a live death raises KILL on the victim");
        assert_eq!(kill.mnemonic, *b"KILL");
        assert_eq!(kill.reference_1, player);
        assert_eq!(kill.reference_2, None);
    }

    /// #3799 — a capsule standing still must stay grounded. Models the
    /// two-frame cycle that rapier 0.22 produced: while `is_grounded`
    /// held, the controller asked the KCC for the (~zero) gap to the
    /// support surface that #2857 clamped it to, and that KCC could not
    /// observe contact on a degenerate sweep — so its verdict was `false`
    /// on every grounded frame, forever. Pre-fix the writeback took that
    /// verdict at face value and the state alternated every frame; the
    /// support probe's own answer has to carry it. (rapier 0.36 answers
    /// `grounded` correctly for a capsule at rest — pinned by
    /// `kcc_reports_grounded_for_a_capsule_at_rest` in the physics crate —
    /// so the literal here models the historical input the OR must keep
    /// surviving, not today's KCC.)
    ///
    /// The constants come from the preset rather than literals — #2886.
    #[test]
    fn stationary_capsule_stays_grounded_instead_of_flickering() {
        let human = byroredux_physics::CharacterController::HUMAN;
        let dt = 1.0 / 60.0;
        let mut grounded = true;
        let mut stored_velocity = 0.0_f32;

        for frame in 0..240 {
            let vertical_velocity = integrate_vertical(
                stored_velocity,
                human.gravity,
                human.terminal_velocity,
                dt,
                human.jump_velocity,
                false,
            );
            // #3972 — the gate comes from the production predicate, not a
            // hand-written restatement of it. Pre-fix this line read
            // `let probe_found_support = grounded;`, a local model of the
            // `if` in `character_controller_system` that was free to disagree
            // with it silently. Not swimming, no jump this frame: the probe
            // runs exactly while the controller believes it is grounded, and
            // (in this scene) finds the floor whenever it runs. The KCC only
            // registers contact on the frames where a real descent was
            // requested.
            let probe_found_support = support_probe_enabled(false, grounded, false);
            let kcc_grounded = !grounded;

            let (next_grounded, next_velocity) =
                resolve_ground_contact(kcc_grounded, probe_found_support, vertical_velocity, false);

            assert!(
                next_grounded,
                "frame {frame}: a capsule resting on a probed support surface \
                 must stay grounded even though the KCC saw no contact"
            );
            assert_eq!(
                next_velocity, 0.0,
                "frame {frame}: grounded state must not accumulate downward \
                 velocity on a body that never moves"
            );
            grounded = next_grounded;
            stored_velocity = next_velocity;
        }
    }

    /// The #3799 fix must not invent ground contact. The probe is only
    /// consulted when it actually ran — walking off a ledge (probe misses,
    /// KCC sees nothing) has to stay airborne, momentum intact.
    #[test]
    fn no_support_probe_and_no_kcc_contact_stays_airborne() {
        let (grounded, velocity) = resolve_ground_contact(false, false, -48.0, false);
        assert!(!grounded);
        assert_eq!(velocity, -48.0, "free-fall momentum must survive");
    }

    /// Landing zeroes residual descent; an upward impulse survives. The
    /// jump frame suppresses the probe upstream (`!jump_fired`), so the
    /// launch cannot be re-grounded out from under itself.
    #[test]
    fn landing_zeroes_descent_but_a_launch_keeps_its_impulse() {
        let human = byroredux_physics::CharacterController::HUMAN;
        assert_eq!(
            resolve_ground_contact(true, false, -60.0, false),
            (true, 0.0)
        );
        assert_eq!(
            resolve_ground_contact(true, false, human.jump_velocity, false),
            (true, human.jump_velocity),
            "upward velocity is not residual descent — it must not be cleared"
        );
    }

    /// #3800 — a console camera teleport has to survive
    /// `camera_follow_system`'s Late-stage re-pin. Pre-fix the command wrote
    /// only the camera's `Transform` and the follow system overwrote it from
    /// the (unmoved) body on the very next tick, so the teleport never
    /// reached a rendered frame while the command reported success.
    #[test]
    fn camera_teleport_carried_by_the_body_survives_the_follow_pin() {
        let mut world = World::new();
        let player = world.spawn();
        let camera = world.spawn();
        world.insert_resource(PlayerMode::Character);
        world.insert_resource(PlayerEntity(Some(player)));
        world.insert_resource(ActiveCamera(camera));
        world.insert_resource(InputState::default());
        world.insert(player, Transform::default());
        world.insert(player, GlobalTransform::default());
        world.insert(player, byroredux_physics::CharacterController::HUMAN);
        world.insert(camera, Transform::default());
        world.insert(camera, GlobalTransform::default());

        // Exactly what `cam.pos x y z` does: write the camera Transform…
        let destination = Vec3::new(1561.0, -130.0, -1950.0);
        {
            let mut tq = world.query_mut::<Transform>().unwrap();
            tq.get_mut(camera).unwrap().translation = destination;
        }
        // …then carry the body under it.
        assert!(
            carry_player_body_to_camera(&world),
            "Character mode must report that it carried the body"
        );

        let eye_height = byroredux_physics::CharacterController::HUMAN.eye_height;
        let body = world.get::<Transform>(player).unwrap().translation;
        assert!(
            (body.y - (destination.y - eye_height)).abs() < 1e-3,
            "body centre must sit one eye-height below the requested camera pose; got {body:?}"
        );

        // `camera_follow_system` reads the body's GlobalTransform; mirror the
        // propagation pass that would have run between the two.
        {
            let mut gq = world.query_mut::<GlobalTransform>().unwrap();
            gq.get_mut(player).unwrap().translation = body;
        }
        camera_follow_system(&world, 1.0 / 60.0);

        let camera_pos = world.get::<Transform>(camera).unwrap().translation;
        assert!(
            (camera_pos - destination).length() < 1e-3,
            "the follow pin must land back on the requested pose, not revert it; \
             wanted {destination:?}, got {camera_pos:?}"
        );
    }

    /// The #3800 fix is scoped to the mode that actually pins the camera.
    /// In FlyCam the camera owns its own pose, so the teleport already
    /// stands and the player body must not be dragged around behind it.
    #[test]
    fn flycam_camera_teleport_leaves_the_player_body_alone() {
        let mut world = World::new();
        let player = world.spawn();
        let camera = world.spawn();
        world.insert_resource(PlayerMode::FlyCam);
        world.insert_resource(PlayerEntity(Some(player)));
        world.insert_resource(ActiveCamera(camera));
        world.insert(player, Transform::default());
        world.insert(player, byroredux_physics::CharacterController::HUMAN);
        world.insert(camera, Transform::default());

        {
            let mut tq = world.query_mut::<Transform>().unwrap();
            tq.get_mut(camera).unwrap().translation = Vec3::new(1561.0, -130.0, -1950.0);
        }
        assert!(!carry_player_body_to_camera(&world));
        assert_eq!(
            world.get::<Transform>(player).unwrap().translation,
            Vec3::ZERO,
            "the frozen fly-mode body must stay where it was"
        );
    }

    // ── WATAL W1 — character water traversal ─────────────────────────
    //
    // Reference for every row below is OpenMW's movement solver, cited per
    // test (WATAL §9 Q3): swim state is *engine*-defined, so these are
    // game-invariant and must hold on Skyrim, FNV, FO3 and Oblivion water
    // alike.

    /// One swimlevel definition, two entry points. `swimlevel_reached` takes a
    /// pose pair; `depth_reaches_swimlevel` takes the depth a retained
    /// `WaterContact` stores. They must agree for every sample, or the
    /// walk/swim boundary the controller decides on and the one the exit
    /// transition re-reads next frame drift apart.
    #[test]
    fn swimlevel_predicate_agrees_between_pose_and_depth_forms() {
        let half_span = 64.0;
        for center_y in [-100.0_f32, -17.5, 0.0, 17.5, 40.0, 200.0] {
            let surface_y = 100.0;
            assert_eq!(
                swimlevel_reached(center_y, surface_y, half_span),
                depth_reaches_swimlevel(surface_y - center_y, half_span),
                "center_y={center_y} must resolve identically in both forms"
            );
        }
    }

    /// Reference `movementsolver.cpp:161-165` — below swimlevel the movement
    /// vector is rotated by pitch **and** yaw, so looking down and holding
    /// forward is the dive control. There is no separate descend axis to bind,
    /// in the reference engine or here.
    #[test]
    fn swim_motion_dives_and_climbs_with_the_look_axis() {
        let forward = Vec3::new(0.0, 0.0, 1.0);
        let dt = 1.0 / 60.0;

        let level = swim_motion(0.0, 0.0, forward, 220.0, dt);
        assert!(
            level.y.abs() < 1e-5,
            "a level swimmer must not gain or lose depth: {level:?}"
        );
        assert!(
            (level.z - (-220.0 * dt)).abs() < 1e-4,
            "level swim must keep the full horizontal speed: {level:?}"
        );

        let dive = swim_motion(0.0, -45.0_f32.to_radians(), forward, 220.0, dt);
        assert!(dive.y < 0.0, "looking down must descend: {dive:?}");
        let climb = swim_motion(0.0, 45.0_f32.to_radians(), forward, 220.0, dt);
        assert!(climb.y > 0.0, "looking up must ascend: {climb:?}");
        assert!(
            (dive.y + climb.y).abs() < 1e-5,
            "symmetric pitch must give symmetric vertical motion"
        );

        // Speed is conserved: pitch redistributes the same displacement
        // between horizontal and vertical, it does not add any.
        assert!(
            (dive.length() - level.length()).abs() < 1e-4,
            "a dive must not be faster than level swimming: {} vs {}",
            dive.length(),
            level.length(),
        );
    }

    /// The reference rotates about the pitch axis, which leaves the strafe
    /// component of the movement vector untouched — a swimmer looking down and
    /// strafing moves sideways, not diagonally into the lake bed.
    #[test]
    fn swim_motion_strafe_stays_horizontal_under_pitch() {
        let strafe = swim_motion(
            0.0,
            -60.0_f32.to_radians(),
            Vec3::new(1.0, 0.0, 0.0),
            220.0,
            1.0 / 60.0,
        );
        assert!(
            strafe.y.abs() < 1e-5,
            "strafe must not tilt with the look axis: {strafe:?}"
        );
        assert!(
            strafe.x > 0.0,
            "strafe right must still move +X: {strafe:?}"
        );
    }

    /// Reference `movementsolver.cpp:205-213` — *"If not able to fly, don't
    /// allow to swim up into the air"*. The rejected ascent must clear the
    /// carried velocity too, or the spring re-applies it every tick and the
    /// swimmer buzzes against the waterline.
    #[test]
    fn a_swimmer_cannot_rise_out_of_the_water() {
        let half_span = 64.0;
        let surface_y = 100.0;
        let swimlevel = surface_y - half_span * SWIM_HEIGHT_SCALE;

        // Deep ascent that stays submerged: untouched.
        let (translation, velocity) =
            clamp_swim_ascent(swimlevel - 50.0, 8.0, 90.0, surface_y, half_span);
        assert_eq!(
            (translation, velocity),
            (8.0, 90.0),
            "rising from depth is the whole point of the swim stroke"
        );

        // Ascent that would cross swimlevel: rejected, velocity cleared.
        let (translation, velocity) =
            clamp_swim_ascent(swimlevel - 2.0, 40.0, 160.0, surface_y, half_span);
        assert_eq!(
            (translation, velocity),
            (0.0, 0.0),
            "the stroke must not launch the capsule out of the lake"
        );

        // Descending is never clamped — diving must always work.
        let (translation, velocity) =
            clamp_swim_ascent(swimlevel - 1.0, -30.0, -120.0, surface_y, half_span);
        assert_eq!((translation, velocity), (-30.0, -120.0));

        // Already at or above swimlevel (wading out onto a beach): the clamp
        // must not fire, or it would pin the player to the shoreline.
        let (translation, velocity) =
            clamp_swim_ascent(swimlevel + 1.0, 25.0, 100.0, surface_y, half_span);
        assert_eq!(
            (translation, velocity),
            (25.0, 100.0),
            "the clamp only applies to a capsule that starts submerged"
        );
    }

    /// The precedence rule that makes vertical swim exist at all. The shipped
    /// buoyancy spring is stiff enough that its restoring velocity cancels the
    /// pitched swim input exactly ~23 BU below the neutral point: measured
    /// live on FNV Lake Mead, a held dive stalled at depth 45 with the spring
    /// returning +13.9 BU/s against it. The reference gives a live swimmer no
    /// restoring force at all (`movementsolver.cpp:161-165`), so an active
    /// stroke drops the spring term and keeps only water drag.
    #[test]
    fn an_active_dive_is_not_cancelled_by_the_buoyancy_spring() {
        let (surface_y, half_span, fraction, jump_velocity) = (2600.0, 64.0, 0.85, 380.0);
        let neutral_y = surface_y - half_span * SWIM_HEIGHT_SCALE;
        let deep_y = neutral_y - 23.0;

        // Passive: the spring lifts a swimmer below the neutral point.
        let passive = swim_vertical_velocity(
            0.0,
            deep_y,
            surface_y,
            half_span,
            fraction,
            1.0 / 60.0,
            jump_velocity,
            false,
            false,
        );
        assert!(
            passive > 0.0,
            "a released swimmer still floats back toward the waterline: {passive}"
        );

        // Active: no restoring term, so the stroke's own translation decides.
        let active = swim_vertical_velocity(
            0.0,
            deep_y,
            surface_y,
            half_span,
            fraction,
            1.0 / 60.0,
            jump_velocity,
            false,
            true,
        );
        assert_eq!(
            active, 0.0,
            "an active stroke must not be pushed back up by the spring"
        );

        // Residual velocity still bleeds off through water drag rather than
        // persisting — the swim integrator never becomes frictionless.
        let drag = swim_vertical_velocity(
            -80.0,
            deep_y,
            surface_y,
            half_span,
            fraction,
            1.0 / 60.0,
            jump_velocity,
            false,
            true,
        );
        assert!(
            drag > -80.0 && drag < 0.0,
            "an active stroke keeps water drag on residual velocity: {drag}"
        );
    }

    /// Reference `movementsolver.cpp:427-428` — inertia is zeroed on every
    /// below-swimlevel frame, so the first terrestrial frame after an exit
    /// starts from rest.
    #[test]
    fn leaving_the_water_starts_the_fall_from_rest() {
        assert_eq!(
            terrestrial_carry_velocity(140.0, true),
            0.0,
            "a rising buoyancy spring must not launch the player off the shore"
        );
        assert_eq!(
            terrestrial_carry_velocity(-110.0, true),
            0.0,
            "nor may a sinking one land as a phantom descent"
        );
        assert_eq!(
            terrestrial_carry_velocity(-48.0, false),
            -48.0,
            "an ordinary fall keeps its momentum"
        );
    }

    /// Reference `movementsolver.cpp:379` — the ground test runs only at or
    /// above swimlevel, so a swimmer is never grounded. `kcc_grounded` comes
    /// from Rapier, which knows nothing about water: a capsule brushing the
    /// lake bed in the shallows of an authored river is the live case.
    #[test]
    fn a_swimmer_is_never_grounded() {
        assert_eq!(
            resolve_ground_contact(true, true, -12.0, true),
            (false, -12.0),
            "swimming vetoes both ground authorities and preserves the spring"
        );
        assert_eq!(
            resolve_ground_contact(true, true, -12.0, false),
            (true, 0.0),
            "the same inputs on land still resolve as a landing"
        );
    }

    /// The kinematic player is invisible to `apply_buoyancy_with_scratch`
    /// (Dynamic + ragdoll bones only) and to `clear_stale_water_contacts` (same
    /// selection), so this system owns the row. Publishing it is what puts the
    /// player in `water.contacts` and lets the next tick recover
    /// `was_swimming`.
    #[test]
    fn the_player_publishes_and_retires_its_own_water_contact() {
        let mut world = World::new();
        let plane = world.spawn();
        let player = world.spawn();
        world.insert(player, WaterContact::default());

        let half_span = byroredux_physics::CharacterController::HUMAN.half_height
            + byroredux_physics::CharacterController::HUMAN.radius;
        let state = PlayerWaterState {
            surface_y: 100.0,
            fraction: 0.8,
            flow: Some(WaterFlow::new([1.0, 0.0, 0.0], 90.0)),
            damage_per_second: 3.0,
            surface_entity: plane,
        };
        sync_player_water_contact(&world, player, Some(state), 20.0);
        let wet = world.get::<WaterContact>(player).map(|c| *c).unwrap();
        assert_eq!(wet.surface_entity, Some(plane));
        assert_eq!(wet.depth, 80.0, "depth is surface minus the sampled centre");
        assert_eq!(wet.submerged_fraction, 0.8);
        assert!(
            !wet.head_submerged,
            "a partially submerged capsule is not head-under"
        );
        assert_eq!(wet.damage_per_second, 3.0);
        assert!(wet.flow.is_some());
        // The published depth must round-trip through the swimlevel predicate
        // the controller itself decided on this frame.
        assert!(
            depth_reaches_swimlevel(wet.depth, half_span),
            "a contact published while swimming must read back as swimming"
        );

        // Leaving the water writes the dry sentinel exactly once...
        sync_player_water_contact(&world, player, None, 20.0);
        let dry = world.get::<WaterContact>(player).map(|c| *c).unwrap();
        assert_eq!(dry.submerged_fraction, 0.0);
        assert_eq!(dry.surface_entity, None);
        assert!(!depth_reaches_swimlevel(dry.depth, half_span));
        // ...and then leaves the row alone rather than rewriting it per frame.
        sync_player_water_contact(&world, player, None, 20.0);
        assert_eq!(
            world
                .get::<WaterContact>(player)
                .map(|c| c.submerged_fraction),
            Some(0.0)
        );
    }

    /// A fully submerged capsule reports the canonical AABB-top definition of
    /// `head_submerged` (`WaterContact`'s own contract), not the eye-height
    /// gate that drives breath — one component, one meaning.
    #[test]
    fn full_submersion_sets_the_canonical_head_flag() {
        let world = World::new();
        let mut world = world;
        let plane = world.spawn();
        let player = world.spawn();
        world.insert(player, WaterContact::default());
        sync_player_water_contact(
            &world,
            player,
            Some(PlayerWaterState {
                surface_y: 400.0,
                fraction: 1.0,
                flow: None,
                damage_per_second: 0.0,
                surface_entity: plane,
            }),
            10.0,
        );
        assert!(world
            .get::<WaterContact>(player)
            .is_some_and(|contact| contact.head_submerged));
    }

    /// The three water clauses the system decides with are helpers, not inline
    /// `if`s — the #3972 lesson applied to W1. A refactor that re-inlines any
    /// of them puts the walk/swim boundary back out of reach of every test
    /// above.
    #[test]
    fn the_swim_decisions_stay_in_pinnable_helpers() {
        let production = include_str!("character.rs");
        let body_start = production
            .find("pub(crate) fn character_controller_system")
            .expect("the production system must exist");
        let body = &production[body_start..];
        let body = &body[..body
            .find("\n/// Pin the active camera")
            .expect("camera_follow_system must follow the controller")];

        for (call, why) in [
            (
                "swim_motion(yaw, pitch, move_dir",
                "3D swim movement must come from swim_motion with the live look axis",
            ),
            (
                "terrestrial_carry_velocity(controller.vertical_velocity, was_swimming)",
                "the swim-exit reset must come from terrestrial_carry_velocity",
            ),
            (
                "clamp_swim_ascent(",
                "the surface clamp must come from clamp_swim_ascent",
            ),
            (
                "swim.is_some(),\n    );",
                "resolve_ground_contact must receive the live swim verdict",
            ),
        ] {
            assert!(body.contains(call), "{why} (looked for `{call}`)");
        }
    }

    /// #3972 / PHYS-D5-2026-09-06-02 — the truth table for #3799's entire
    /// safety argument. Each clause is checked in isolation: a deletion that
    /// looks harmless (all three are `&&`-ed in one line) fails exactly one
    /// row here, and the row names the failure mode it re-opens.
    #[test]
    fn support_probe_runs_only_while_resting_on_the_ground() {
        // The one enabling combination.
        assert!(
            support_probe_enabled(false, true, false),
            "a grounded, non-swimming character with no jump this frame must \
             run the support probe — that is the anti-drift case #3799 exists \
             for"
        );

        // `was_grounded` — deleting it lets a surface below a falling
        // character cancel the fall before contact.
        assert!(
            !support_probe_enabled(false, false, false),
            "the probe must not run while airborne: it would keep a falling \
             character grounded (#3972)"
        );

        // `!jump_fired` — deleting it re-grounds a jump on its launch frame,
        // which is the double-jump / hover class.
        assert!(
            !support_probe_enabled(false, true, true),
            "the probe must not run on the frame a jump fires: the capsule is \
             still within step_height of the floor it just pushed off, so the \
             probe would find support and re-ground the launch (#3972)"
        );

        // `!swimming` — deleting it lets a swimmer assert ground contact off
        // the lake bed.
        assert!(
            !support_probe_enabled(true, true, false),
            "the probe must not run while swimming: a buoyant character is not \
             standing, and a lake-bed hit within step_height must not read as \
             ground contact (#3972)"
        );

        // Nothing enables it once any clause fails, in any combination.
        for jump_fired in [false, true] {
            for was_grounded in [false, true] {
                assert!(
                    !support_probe_enabled(true, was_grounded, jump_fired),
                    "swimming must veto the probe unconditionally (#3972)"
                );
            }
        }
    }

    /// The companion the pure test cannot give: `character_controller_system`
    /// has no test caller anywhere in the repo, so nothing otherwise pins that
    /// the production `if` still routes through [`support_probe_enabled`].
    /// Re-inlining the three clauses would leave the truth table above green
    /// while making it describe nothing. Source-inspection guard, matching the
    /// convention in `scheduler_access_tests.rs` (#3972).
    #[test]
    fn the_production_probe_gate_calls_the_pinned_predicate() {
        const SRC: &str = include_str!("character.rs");
        let module_start = SRC
            .find("fn support_probe_runs_only_while_resting_on_the_ground")
            .expect("this test must still exist under its own name");
        let production = &SRC[..module_start];

        assert!(
            production.contains(
                "support_probe_enabled(swim.is_some(), controller.is_grounded, jump_fired)"
            ),
            "character_controller_system's probe gate must call \
             support_probe_enabled with the live swim / grounded / jump inputs \
             — an inlined `if` is unpinnable and is what #3972 filed (#3972)"
        );
        assert!(
            !production.contains("if swim.is_none() && controller.is_grounded && !jump_fired"),
            "the inlined three-clause gate must not come back (#3972)"
        );
    }

    /// #3971 / PHYS-D5-2026-09-06-01 — the per-frame probe was the sole
    /// production caller of the unfiltered `cast_capsule_down`, and since
    /// #3799 its answer also decides `is_grounded`. Pin the split: the
    /// vertical correction keeps the raw hit (anti-drift), the grounded half
    /// is screened by the walkable normal.
    #[test]
    fn the_ground_probe_screens_its_grounded_half_on_the_walkable_normal() {
        const SRC: &str = include_str!("character.rs");
        let module_start = SRC
            .find("fn the_ground_probe_screens_its_grounded_half_on_the_walkable_normal")
            .expect("this test must still exist under its own name");
        let production = &SRC[..module_start];

        assert!(
            production.contains("pw.cast_capsule_down_surface_and_normal("),
            "the per-frame ground probe must read the hit NORMAL, not just the \
             surface Y — without it there is nothing to screen on (#3971)"
        );
        assert!(
            production.contains("probe_found_support =")
                && production
                    .contains("normal_y.abs() >= crate::scene::min_walkable_normal_y(controller)"),
            "probe_found_support — the operand resolve_ground_contact ORs into \
             is_grounded, and therefore what gates jump — must be screened on \
             the walkable normal, using the same min_walkable_normal_y the \
             spawn ladder refuses to stand the player on (#3971 / #2193)"
        );
        assert!(
            !production.contains("let support_y = pw.cast_capsule_down("),
            "the unscreened form must not come back: it made an exterior rock \
             face steeper than max_slope_climb_deg read grounded on 100% of \
             frames, with jump available (#3971)"
        );
    }
}
