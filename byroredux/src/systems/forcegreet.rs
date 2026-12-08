//! Force-greet — the Dialogue AI package procedure (FO3/FNV `PKDT`
//! procedure 15), #5367 Phase F.
//!
//! A procedure-15 package makes the NPC approach the player and open a
//! conversation *without activation*, speaking the package's authored
//! topic (`PKDD`'s FormID, decoded on [`PackRecord::dialogue_topic`]) or
//! the master's generic greeting when none is authored. The #5376
//! census: vanilla lists 141 FNV / 365 FO3 procedure-15 packages on
//! NPC_ defaults — most installed by quest scripts on top — so ambient
//! selection installs the bridge only from a fully-modeled,
//! player-targeted Conversation (`AmbientBehavior::from_package`'s
//! three decline gates); any other shape goes through the
//! [`ForceGreetDirective`] bridge the `dialogue.forcegreet` console
//! door stamps, which quests/aliases adopt when those installers
//! carry one.
//!
//! #5452 — the approach rides `navmesh_path::cached_walk_step` (the cached
//! resident-tile `NavPath` the frozen/live-goal movers share, repathed on
//! the Follow threshold since the player moves) and consumes the KCC's
//! `blocked` flag: a greeter held against architecture for
//! [`LOCOMOTION_STUCK_REPICK_SECS`](crate::systems::locomotion::LOCOMOTION_STUCK_REPICK_SECS) opens the conversation in place instead
//! of grinding at the wall forever with the directive never consumed.

use crate::systems::locomotion::advance_stuck_repick;
use crate::systems::npc_dialogue::forcegreet_open;
use byroredux_core::ecs::components::{GlobalTransform, Transform};
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::{Component, EntityId};
use byroredux_core::ecs::world::World;
use byroredux_core::math::{Quat, Vec3};
use std::collections::HashMap;

/// Open distance in Bethesda units — vanilla's force-greet radius family
/// is 100-200; this is the shared default both the console door and the
/// ambient Dialogue-procedure wiring install with.
pub(crate) const FORCE_GREET_RADIUS: f32 = 128.0;

/// How far, in exterior cells either side of the player's, a greeter held against architecture
/// may still greet from where it stands: the original's loaded grid, `uGridsToLoad=5` (5 x 5 cells)
/// in the shipped default INI of Oblivion, Fallout 3, New Vegas and Fallout 4 and the compiled-in
/// default of `SkyrimSE.exe`. An actor beyond it is outside the original's detailed processing and
/// never reaches its Activate Distance there (GECK *Dialogue Package*: it engages "when the actor
/// reaches the Activate Distance"); this engine loads farther (12 cells by default), so without the
/// bound a greeter stuck across the map opened its conversation from there (the FNV new-game gate's
/// PrimmWarning trooper, 12 cells out).
pub(crate) const STUCK_GREET_GRID_REACH: i32 = 2;

/// Whether `npc` (Y-up engine position) stands inside the original's loaded grid around `player`
/// ([`STUCK_GREET_GRID_REACH`]): the exterior cell each falls in, Z-up `(x, y)`.
fn within_loaded_grid(npc: Vec3, player: Vec3) -> bool {
    let units = byroredux_core::math::coord::EXTERIOR_CELL_UNITS;
    let cell = |p: Vec3| {
        let zup = byroredux_core::math::coord::yup_to_zup_pos(p.to_array());
        ((zup[0] / units).floor() as i32, (zup[1] / units).floor() as i32)
    };
    let (a, b) = (cell(npc), cell(player));
    (a.0 - b.0).abs() <= STUCK_GREET_GRID_REACH && (a.1 - b.1).abs() <= STUCK_GREET_GRID_REACH
}

/// The force-greet bridge state. One-shot: consumed the moment the
/// conversation opens (removed with the directive). A directive no package
/// owns (a script's `StartConversation`, the crime alarm, the guard rush) is
/// saved ([`SavedForceGreet`], #7695), so a save taken mid-approach keeps the
/// greeting; a package's own is re-stamped when the package is reinstalled,
/// so a save taken mid-approach re-greets after load, which is the behavior
/// the procedure describes anyway. A greeting that already happened is
/// remembered across a stream respawn by [`Greeted`], but not across a load
/// (#7693).
#[derive(Debug, Clone, Copy)]
pub(crate) struct ForceGreetDirective {
    /// Crime, scripts, and operator requests take priority over ambient packages.
    pub interrupts_package: bool,
    /// The topic the package authors (`PKDD`), or `None` for the
    /// master's generic greeting.
    pub topic: Option<u32>,
    /// Open distance in Bethesda units (vanilla's force-greet radius
    /// family is 100-200; [`FORCE_GREET_RADIUS`] is the default).
    pub radius: f32,
    /// A Dialogue package's Trigger Location and its radius: the greeter
    /// waits until the player is inside it (GECK *Dialogue Package*: the
    /// actor "will stay at the Wait Location until the target enters the
    /// Trigger Location, at which point the actor will begin moving
    /// towards the target"). `None`: no zone, the greeter comes at once.
    pub trigger: Option<(byroredux_core::ecs::components::EatSleepLocation, f32)>,
}

impl Component for ForceGreetDirective {
    type Storage = SparseSetStorage<Self>;
}

/// #7693 — this actor's running Dialogue package has already greeted. The directive is the only
/// other state and it is removed when the conversation opens, so a stream respawn installed the
/// same package afresh and greeted again. The marker belongs to the package's run: a handover
/// clears it with the rest of the procedure (`clear_ambient_behavior`), so the same package
/// winning again on another day greets again, as in continuous play. It rides the stream snapshot
/// (`ActorStreamSnapshot::greeted`); `NOT_SAVED_BY_DESIGN` — a load re-greets once, as before.
/// Only a greeting the package itself owns (`ForceGreetDirective::interrupts_package == false`)
/// sets it, and a scripted or crime-raised greeting ignores it.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Greeted;

impl Component for Greeted {
    type Storage = SparseSetStorage<Self>;
}

/// #7695 — what a save keeps of a [`ForceGreetDirective`] nobody re-derives: a directive that a package does
/// not own (`interrupts_package`, no trigger zone). A script's `StartConversation` is a one-shot event that
/// already ran, so the directive is the only record of it and a save taken while the actor walks up would
/// lose the greeting; the guard rush and the crime alarm restamp theirs, so saving those too only restores
/// what the next second would. A package's own directive is not saved: the package is reinstalled and
/// stamps it again ([`Greeted`] is what a respawn remembers of it).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct SavedForceGreet {
    /// The topic the script named, or `None` for the master's generic greeting.
    #[serde(with = "byroredux_core::stable_form_id::option")]
    pub(crate) topic: Option<u32>,
    pub(crate) radius: f32,
}

impl SavedForceGreet {
    /// The saved form of `directive`, or `None` when a package owns it.
    pub(crate) fn of(directive: &ForceGreetDirective) -> Option<Self> {
        (directive.interrupts_package && directive.trigger.is_none())
            .then_some(Self { topic: directive.topic, radius: directive.radius })
    }

    /// The directive this restores: the greeter walks up and opens the topic, as the script asked.
    pub(crate) fn restore(self) -> Option<ForceGreetDirective> {
        (self.radius.is_finite() && self.radius > 0.0).then_some(ForceGreetDirective {
            interrupts_package: true,
            topic: self.topic,
            radius: self.radius,
            trigger: None,
        })
    }
}

/// Codec encode for the saved `ForceGreetDirective` column: a package-owned directive is a `None` row.
pub(crate) fn save_force_greet(
    _world: &World,
    _entity: u32,
    directive: &ForceGreetDirective,
) -> Result<Option<SavedForceGreet>, byroredux_save::SaveError> {
    Ok(SavedForceGreet::of(directive))
}

/// Codec decode: a `None` row, or a radius that is not a distance, restores nothing.
pub(crate) fn load_force_greet(
    _world: &World,
    _entity: u32,
    saved: Option<SavedForceGreet>,
) -> Result<Option<ForceGreetDirective>, byroredux_save::SaveError> {
    Ok(saved.and_then(SavedForceGreet::restore))
}

/// M47.3 — `StartConversation player <topic>` from an ObScript: stamp each requested actor with
/// the force-greet directive the dialogue runtime already runs (it walks up and opens the topic, or
/// the generic greeting). Registered ahead of [`make_forcegreet_system`].
pub(crate) fn scripted_conversation_system(world: &World, _dt: f32) {
    let requests = match world.try_resource_mut::<byroredux_scripting::obscript_speech::PendingScriptedLines>() {
        Some(mut lines) if !lines.conversations.is_empty() => std::mem::take(&mut lines.conversations),
        _ => return,
    };
    let Some(mut directives) = world.query_mut::<ForceGreetDirective>() else {
        return;
    };
    for (npc, topic) in requests {
        directives.insert(npc, ForceGreetDirective { interrupts_package: true, topic, radius: FORCE_GREET_RADIUS, trigger: None });
    }
}

/// System: walk directive carriers toward the player; on arrival open
/// the conversation through the same selection the activation path
/// uses. Registered in `Stage::Update` after the ambient package
/// system. Movement rides the shared KCC-backed locomotion step,
/// navmesh-routing when a resident tile covers the actor (#5452).
///
/// Test-facing form with the walk step enabled; production registers
/// [`make_forcegreet_system`].
#[cfg(test)]
pub(crate) fn forcegreet_system(world: &World, dt: f32) {
    forcegreet_system_inner(world, dt, true, &mut HashMap::new());
}

/// #5430 — production constructor. `walk_enabled` is the
/// `BYRO_NO_AI_LOCOMOTION` kill switch: false keeps the open path
/// (arrival-in-radius greetings are not motion) but never steps the NPC
/// toward the player, so a locomotion-isolated run has no walking NPCs.
/// The switch is resolved once at registration, like the PostUpdate
/// locomotion block's.
pub(crate) fn make_forcegreet_system(walk_enabled: bool) -> impl FnMut(&World, f32) + Send + Sync {
    // Continuous held-approach seconds per greeter (#5452) —
    // runtime-only scratch, the `WalkStuckTimer` role for this mover.
    let mut stuck_secs: HashMap<EntityId, f32> = HashMap::new();
    move |world: &World, dt: f32| {
        forcegreet_system_inner(world, dt, walk_enabled, &mut stuck_secs)
    }
}

/// The NPC the player is currently in conversation with, if any — read
/// fresh each call (#5642: it changes within a tick as greeters open).
fn open_conversation_partner(world: &World) -> Option<EntityId> {
    world
        .try_resource::<crate::systems::npc_dialogue::DialogueSurfaceState>()
        .and_then(|surface| surface.npc)
}

fn forcegreet_system_inner(
    world: &World,
    dt: f32,
    walk_enabled: bool,
    stuck_secs: &mut HashMap<EntityId, f32>,
) {
    let mut directives: Vec<(EntityId, ForceGreetDirective)> = world
        .query::<ForceGreetDirective>()
        .map(|query| query.iter().map(|(npc, d)| (npc, *d)).collect())
        .unwrap_or_default();
    // #7693 — a package greeting an actor that already greeted under this package (the marker came
    // back with a stream respawn) is dropped, not walked: the directive a re-install stamped has
    // nothing left to say.
    let already_greeted: Vec<EntityId> = directives
        .iter()
        .filter(|(npc, directive)| !directive.interrupts_package && world.has::<Greeted>(*npc))
        .map(|(npc, _)| *npc)
        .collect();
    if !already_greeted.is_empty() {
        if let Some(mut rows) = world.query_mut::<ForceGreetDirective>() {
            for npc in &already_greeted {
                rows.remove(*npc);
            }
        }
        directives.retain(|(npc, _)| !already_greeted.contains(npc));
    }
    // The carriers whose greeting is the package's own: they are marked once it is done.
    let package_owned: Vec<EntityId> =
        directives.iter().filter(|(_, directive)| !directive.interrupts_package).map(|(npc, _)| *npc).collect();
    if directives.is_empty() {
        stuck_secs.clear();
        return;
    }
    // Installers may run under a crime or dialogue system's locks. Clear the
    // old mover here, in the exclusive approach pass, before any movement.
    for &(npc, directive) in &directives {
        if directive.interrupts_package {
            crate::npc_spawn::suspend_ambient_behavior_for_combat(world, npc);
            // The shared teardown also removes package-owned greetings.
            if !world.has::<ForceGreetDirective>(npc)
                && let Some(mut rows) = world.query_mut::<ForceGreetDirective>() {
                    rows.insert(npc, directive);
                }
        }
    }
    stuck_secs.retain(|npc, _| directives.iter().any(|(carrier, _)| carrier == npc));
    let Some(player) = crate::systems::PlayerEntity::get(world)
    else {
        return;
    };
    // #5392 — the same `player_can_act` gate the activation and
    // topic-click paths apply (#4701/#5043): a dead player is not
    // greeted. The directives stay pending rather than consumed — a
    // greeter does not walk to a corpse, and a revived player is still
    // owed the greeting.
    if !crate::systems::player_can_act(world) {
        return;
    }
    let Some(player_pos) = world.get::<GlobalTransform>(player).map(|t| t.translation) else {
        return;
    };
    // #5392 — the NPC the player is already talking to, if any. A
    // force-greet must not pre-empt that conversation (`apply_selection`
    // would strip the partner's line and fire its OnEnd mid-sentence).
    let open_partner = open_conversation_partner(world);
    // #5371 — the three-pass shape every other locomotion system
    // shares (travel.rs / patrol.rs / wander.rs / …): `PhysicsWorld` is
    // a lock-order sink ("nothing taken under it", docs/engine/ecs.md),
    // so Pass 1 gathers under storage guards only, Pass 1b takes the
    // physics resource alone for the step computation, and Pass 2
    // applies writes / opens conversations after it has dropped. The
    // single-loop shape held the physics guard across the refusal
    // reads, the transform reads/writes AND the whole
    // `forcegreet_open` dialogue stack, inverting the order production
    // records (`Transform -> PhysicsWorld -> Transform`).
    //
    // Pass 1 — gather under storage guards only.
    enum Step {
        Refuses,
        /// The player is already talking to this greeter: nothing left to open, and it has greeted.
        AlreadyOpen,
        Walk { new_pos: Vec3, rotation: Option<Quat> },
        Open { topic: Option<u32> },
    }
    let mut steps: Vec<(EntityId, Step)> = Vec::with_capacity(directives.len());
    for (npc, directive) in directives {
        // Refusing NPCs (dead/combat/unconscious) drop the directive —
        // the same refusal gate the activation path applies.
        if crate::systems::npc_dialogue::npc_refuses_dialogue(world, npc).is_some() {
            steps.push((npc, Step::Refuses));
            continue;
        }
        let Some(current) = world.get::<GlobalTransform>(npc).map(|t| t.translation) else {
            continue;
        };
        // A Trigger Location holds the greeter in place until the player
        // stands in it; an anchor that does not resolve yet holds it too.
        if let Some((anchor, trigger_radius)) = directive.trigger {
            // An "In Cell" location is the whole cell, not a radius around the greeter (INC7-4): the
            // resolved anchor is the greeter's own position, so the player elsewhere in the cell was
            // never inside and the greeter waited for the life of the package. `use_weapon_package`'s
            // `inside_place` reads it the same way.
            let trigger_radius = match anchor {
                byroredux_core::ecs::components::EatSleepLocation::InCell(_) => f32::INFINITY,
                _ => trigger_radius,
            };
            let inside = crate::systems::eat_sleep::resolve_anchor(world, npc, Some(current), anchor).is_some_and(|center| {
                Vec3::new(player_pos.x - center.x, 0.0, player_pos.z - center.z).length() <= trigger_radius
            });
            if !inside {
                continue;
            }
        }
        let flat = Vec3::new(player_pos.x - current.x, 0.0, player_pos.z - current.z);
        if flat.length() > directive.radius {
            // #5430 — kill switch: the directive stays pending, the NPC
            // stands still. So does a restrained greeter (#7863): it talks
            // only once the player is in reach of where it stands.
            if !walk_enabled || crate::systems::flee::is_restrained(world, npc) {
                continue;
            }
            // Still approaching: one walk step toward the player.
            // #5373 — the step writes `Transform` (the authoritative
            // world pose on a propagation root), never
            // `GlobalTransform`: the derived global is rebuilt from
            // the local on the next propagation, so writing it
            // erased the step every frame and the NPC only ever
            // turned in place.
            let speed = crate::limbs::actor_walk_speed(world, npc);
            let rotation = world
                .get::<Transform>(npc)
                .map(|t| t.rotation)
                .unwrap_or_default();
            // Pass 1b — the physics guard is scoped inside the helper:
            // nothing else is acquired under the resource guard.
            let step = crate::systems::navmesh_path::cached_walk_step(
                world,
                npc,
                current,
                rotation,
                player_pos,
                crate::systems::follow::FOLLOW_REPATH_THRESHOLD,
                dt,
                speed,
            );
            let timer = stuck_secs.entry(npc).or_insert(0.0);
            // Blocked outside the original's loaded grid: no greeting from there; the greeter keeps
            // its directive and keeps approaching ([`STUCK_GREET_GRID_REACH`]).
            if !advance_stuck_repick(timer, step.blocked, dt) || !within_loaded_grid(current, player_pos) {
                steps.push((
                    npc,
                    Step::Walk {
                        new_pos: step.position,
                        rotation: step.rotation,
                    },
                ));
                continue;
            }
            // Held against architecture for the whole stuck window: no
            // closer approach exists, so greet from here rather than
            // pressing into the obstacle with the directive pending.
        }
        stuck_secs.remove(&npc);
        match open_partner {
            // #5392 — already in conversation with this greeter: the
            // greeting has nothing left to open, so it is consumed.
            Some(partner) if partner == npc => steps.push((npc, Step::AlreadyOpen)),
            // Another conversation is open: hold the directive in
            // radius until it closes.
            Some(_) => {}
            None => steps.push((npc, Step::Open { topic: directive.topic })),
        }
    }
    // Pass 2 — apply the writes, then open the conversations (the
    // dialogue stack acquires its own guards; the physics guard is
    // long dropped).
    let mut opened: Vec<EntityId> = Vec::new();
    // #7693 — the greeters that actually greeted (a refusing carrier did not).
    let mut greeted: Vec<EntityId> = Vec::new();
    // #7701 — the shared step write, not a private Transform loop (the #6364 guard pins it).
    super::navmesh_path::apply_walk_step(
        world,
        steps.iter().filter_map(|(npc, step)| match step {
            Step::Walk { new_pos, rotation } => Some((*npc, *new_pos, *rotation)),
            _ => None,
        }),
    );
    for (npc, step) in &steps {
        match step {
            Step::Refuses => opened.push(*npc), // consume below
            Step::AlreadyOpen => {
                opened.push(*npc);
                greeted.push(*npc);
            }
            Step::Open { topic } => {
                // #5642 — Pass 1 judged `Open` against a snapshot taken
                // before any conversation opened this frame. Two greeters in
                // radius on the same tick would both pass it, and the second
                // `apply_selection` would strip the first's line mid-sentence
                // and spend both directives. Re-read the live surface per
                // open: a conversation opened a moment ago by an earlier
                // greeter holds this one (its directive stays pending, like
                // the Pass 1 `Some(_)` arm); the greeter itself is consumed.
                match open_conversation_partner(world) {
                    Some(partner) if partner == *npc => {
                        opened.push(*npc);
                        greeted.push(*npc);
                        continue;
                    }
                    Some(_) => continue,
                    None => {}
                }
                greeted.push(*npc);
                if forcegreet_open(world, *npc, *topic) {
                    opened.push(*npc);
                } else {
                    // #5376 — a failed open (topic missing from the
                    // index, or every INFO's conditions failing) is
                    // consumed too. Retrying every frame glued the NPC
                    // to the player and re-ran the whole selection
                    // stack per frame for as long as the directive
                    // lived. One greet per install either way.
                    opened.push(*npc);
                }
            }
            Step::Walk { .. } => {}
        }
    }
    // Consume directives whose conversation opened (or whose carrier
    // refuses one) — one greet per install.
    if !opened.is_empty()
        && let Some(mut directives) = world.query_mut::<ForceGreetDirective>() {
            for npc in opened {
                directives.remove(npc);
                stuck_secs.remove(&npc);
                crate::systems::navmesh_path::clear_cached_path(world, npc);
            }
        }
    // #7693 — mark the package's own greeters, after the directive guard above is gone.
    greeted.retain(|npc| package_owned.contains(npc));
    if !greeted.is_empty()
        && let Some(mut marks) = world.query_mut::<Greeted>() {
            for npc in greeted {
                marks.insert(npc, Greeted);
            }
        }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::ecs::components::{GlobalTransform, Transform};

    #[test]
    fn an_external_greeting_suspends_the_mover_without_consuming_the_directive() {
        use byroredux_core::ecs::components::TravelBehavior;
        use crate::components::AmbientPackageRuntime;
        let mut world = World::new();
        world.register::<ForceGreetDirective>();
        world.register::<AmbientPackageRuntime>();
        world.register::<TravelBehavior>();
        let npc = world.spawn();
        world.insert(npc, AmbientPackageRuntime {
            package_candidates: vec![1], active_package_form_id: Some(1),
            actor_form_id: 2, last_evaluated_game_minute: Some(10), suspended_package: None,
        });
        world.insert(npc, TravelBehavior { radius: None, target_form_id: None, form_id: 2, near_editor_location: false });
        world.insert(npc, ForceGreetDirective { interrupts_package: true, topic: None, radius: FORCE_GREET_RADIUS, trigger: None });
        forcegreet_system(&world, 0.0);
        assert!(!world.has::<TravelBehavior>(npc));
        assert!(world.has::<ForceGreetDirective>(npc));
        let runtime = world.get::<AmbientPackageRuntime>(npc).unwrap();
        assert_eq!(runtime.active_package_form_id, None);
        assert_eq!(runtime.last_evaluated_game_minute, None);
    }

    /// #5373 — the approach step must advance `Transform` (the
    /// authoritative pose on a propagation root), never
    /// `GlobalTransform`: with the old derived-global write, transform
    /// propagation rebuilt the global from the unmoved local every
    /// frame, so a force-greet that started outside its radius turned
    /// in place and never reached the player. Drives the system and
    /// propagation alternately, the live frame shape.
    #[test]
    fn forcegreet_walk_survives_transform_propagation() {
        use byroredux_core::ecs::systems::make_transform_propagation_system;
        let mut world = World::new();
        world.register::<ForceGreetDirective>();
        world.register::<GlobalTransform>();
        world.register::<Transform>();
        world.insert_resource(crate::systems::character::PlayerEntity(None));

        let player = world.spawn();
        world.insert(
            player,
            GlobalTransform {
                translation: Vec3::new(0.0, 0.0, 0.0),
                ..Default::default()
            },
        );
        world.insert(player, Transform::default());
        world.insert_resource(crate::systems::character::PlayerEntity(Some(player)));

        let npc = world.spawn();
        world.insert(
            npc,
            GlobalTransform {
                translation: Vec3::new(400.0, 0.0, 0.0),
                ..Default::default()
            },
        );
        world.insert(npc, Transform::default());
        world.insert(
            npc,
            ForceGreetDirective {
                interrupts_package: false,
                topic: None,
                radius: FORCE_GREET_RADIUS,
                trigger: None,
            },
        );

        let mut propagate = make_transform_propagation_system();
        let mut last_distance = 400.0f32;
        for _ in 0..64 {
            forcegreet_system(&world, 0.5);
            propagate(&world, 0.5);
            let current = world
                .get::<GlobalTransform>(npc)
                .expect("global")
                .translation;
            let distance = current.distance(Vec3::ZERO);
            assert!(
                distance <= last_distance,
                "propagation must not erase the approach step (distance went \
                 {last_distance} -> {distance})"
            );
            last_distance = distance;
            if distance <= FORCE_GREET_RADIUS {
                break;
            }
        }
        assert!(
            last_distance <= FORCE_GREET_RADIUS,
            "the greeter reaches the player through alternating \\

             system+propagation frames (still {last_distance} away)"
        );
    }

    /// A Dialogue package's Trigger Location holds its greeter in place: GECK *Dialogue Package*, the
    /// actor "will stay at the Wait Location until the target enters the Trigger Location". New
    /// Vegas's `QJMelissaDialoguePackage` (Bonnie Springs) authors one — near her editor location,
    /// radius 512 — and without it she greeted the player in Goodsprings from 28,000 units away.
    #[test]
    fn a_trigger_location_holds_the_greeter_until_the_player_enters_it() {
        use byroredux_core::ecs::components::{EatSleepLocation, EditorPlacement};
        let mut world = World::new();
        world.register::<ForceGreetDirective>();
        world.register::<GlobalTransform>();
        world.register::<Transform>();
        world.register::<EditorPlacement>();
        let player = world.spawn();
        world.insert(player, GlobalTransform { translation: Vec3::new(5000.0, 0.0, 0.0), ..Default::default() });
        world.insert(player, Transform::default());
        world.insert_resource(crate::systems::character::PlayerEntity(Some(player)));
        let npc = world.spawn();
        world.insert(npc, GlobalTransform::default());
        world.insert(npc, Transform::default());
        world.insert(npc, EditorPlacement { translation: Vec3::ZERO });
        world.insert(
            npc,
            ForceGreetDirective { interrupts_package: false, topic: None, radius: FORCE_GREET_RADIUS, trigger: Some((EatSleepLocation::NearEditorLocation, 512.0)) },
        );
        forcegreet_system(&world, 0.5);
        assert_eq!(world.get::<Transform>(npc).unwrap().translation, Vec3::ZERO, "the player is outside the zone: the greeter waits");
        assert!(world.has::<ForceGreetDirective>(npc), "and the greeting stays owed");

        world.query_mut::<GlobalTransform>().unwrap().get_mut(player).unwrap().translation = Vec3::new(400.0, 0.0, 0.0);
        forcegreet_system(&world, 0.5);
        assert_ne!(world.get::<Transform>(npc).unwrap().translation, Vec3::ZERO, "inside the zone the greeter comes to the player");
    }

    /// INC7-4 — an "In Cell" Trigger Location is the whole cell: the player far from the greeter but in
    /// its cell is inside it, so the greeter comes. Measured around the greeter, it waited for good.
    #[test]
    fn an_in_cell_trigger_location_admits_the_player_anywhere_in_the_cell() {
        use byroredux_core::ecs::components::EatSleepLocation;
        let mut world = World::new();
        world.register::<ForceGreetDirective>();
        world.register::<GlobalTransform>();
        world.register::<Transform>();
        let player = world.spawn();
        world.insert(player, GlobalTransform { translation: Vec3::new(5000.0, 0.0, 0.0), ..Default::default() });
        world.insert(player, Transform::default());
        world.insert_resource(crate::systems::character::PlayerEntity(Some(player)));
        // The player's cell is the trigger cell: resident, by `CurrentCellContext` and the loaded index.
        const CELL: u32 = 0x10;
        let mut index = byroredux_plugin::esm::EsmIndex::default();
        index.cells.cells.insert("triggercell".into(), byroredux_plugin::esm::cell::CellData { form_id: CELL, ..Default::default() });
        world.insert_resource(crate::components::LoadedCellIndex(std::sync::Arc::new(index)));
        world.insert_resource(crate::components::CurrentCellContext {
            cell_editor_id: "TriggerCell".into(),
            esm_path: String::new(),
            masters: Vec::new(),
        });
        let npc = world.spawn();
        world.insert(npc, GlobalTransform::default());
        world.insert(npc, Transform::default());
        world.insert(
            npc,
            ForceGreetDirective { interrupts_package: false, topic: None, radius: FORCE_GREET_RADIUS, trigger: Some((EatSleepLocation::InCell(CELL), 256.0)) },
        );
        forcegreet_system(&world, 0.5);
        assert_ne!(world.get::<Transform>(npc).unwrap().translation, Vec3::ZERO, "in the cell, the greeter comes to the player");
    }

    /// #5430 — with the locomotion kill switch off the approach step is
    /// never taken, yet the directive stays pending (not consumed).
    #[test]
    fn kill_switch_blocks_the_forcegreet_walk_but_keeps_the_directive() {
        let mut world = World::new();
        world.register::<ForceGreetDirective>();
        world.register::<GlobalTransform>();
        world.register::<Transform>();
        let player = world.spawn();
        world.insert(player, GlobalTransform::default());
        world.insert(player, Transform::default());
        world.insert_resource(crate::systems::character::PlayerEntity(Some(player)));
        let npc = world.spawn();
        let start = Vec3::new(400.0, 0.0, 0.0);
        world.insert(npc, GlobalTransform { translation: start, ..Default::default() });
        world.insert(npc, Transform { translation: start, ..Default::default() });
        world.insert(
            npc,
            ForceGreetDirective { interrupts_package: false, topic: None, radius: FORCE_GREET_RADIUS, trigger: None },
        );

        let mut off = make_forcegreet_system(false);
        off(&world, 0.5);
        assert_eq!(world.get::<Transform>(npc).unwrap().translation, start);
        assert!(world.get::<ForceGreetDirective>(npc).is_some());

        let mut on = make_forcegreet_system(true);
        on(&world, 0.5);
        assert_ne!(world.get::<Transform>(npc).unwrap().translation, start);
    }

    /// A player at the origin and a greeter already inside its radius
    /// carrying a topic-less directive. No `LoadedCellIndex`: any open
    /// attempt fails, and #5376 consumes a failed open — so a directive
    /// still present afterwards proves no open was attempted.
    fn in_radius_greeter() -> (World, EntityId, EntityId) {
        let mut world = World::new();
        world.register::<ForceGreetDirective>();
        world.register::<GlobalTransform>();
        world.register::<Transform>();
        world.register::<byroredux_core::ecs::components::actor_state::Dead>();
        let player = world.spawn();
        world.insert(player, GlobalTransform::default());
        world.insert(player, Transform::default());
        world.insert_resource(crate::systems::character::PlayerEntity(Some(player)));
        let npc = world.spawn();
        world.insert(
            npc,
            GlobalTransform {
                translation: Vec3::new(10.0, 0.0, 0.0),
                ..Default::default()
            },
        );
        world.insert(npc, Transform::default());
        world.insert(
            npc,
            ForceGreetDirective {
                interrupts_package: false,
                topic: None,
                radius: FORCE_GREET_RADIUS,
                trigger: None,
            },
        );
        (world, player, npc)
    }

    /// #7863 — a restrained greeter does not walk to the player: out of reach it holds the directive where it
    /// stands, and in reach it greets (restraint is no bar to talking).
    #[test]
    fn a_restrained_greeter_greets_only_from_where_it_stands() {
        let restrain = |world: &mut World, npc| {
            world.register::<byroredux_scripting::ActorControlState>();
            world.insert(npc, byroredux_scripting::ActorControlState { restrained: true, ..Default::default() });
        };
        let (mut world, _player, npc) = in_radius_greeter();
        restrain(&mut world, npc);
        let far = Vec3::new(FORCE_GREET_RADIUS * 4.0, 0.0, 0.0);
        world.insert(npc, GlobalTransform { translation: far, ..Default::default() });
        world.insert(npc, Transform::from_translation(far));
        forcegreet_system(&world, 0.5);
        assert_eq!(world.get::<Transform>(npc).unwrap().translation, far, "no walk step");
        assert!(world.get::<ForceGreetDirective>(npc).is_some(), "the greeting is still owed");

        let (mut world, _player, npc) = in_radius_greeter();
        restrain(&mut world, npc);
        forcegreet_system(&world, 0.5);
        assert!(world.get::<ForceGreetDirective>(npc).is_none(), "in reach: the greeting is spent");
    }

    /// #5392 — a dead player is never force-greeted, and the directive is
    /// held, not consumed.
    #[test]
    fn dead_player_holds_the_forcegreet_directive() {
        let (world, player, npc) = in_radius_greeter();
        if let Some(mut dead) =
            world.query_mut::<byroredux_core::ecs::components::actor_state::Dead>()
        {
            dead.insert(player, byroredux_core::ecs::components::actor_state::Dead);
        }
        forcegreet_system(&world, 0.5);
        assert!(
            world.get::<ForceGreetDirective>(npc).is_some(),
            "a dead player must not be greeted; the directive stays pending"
        );
    }

    /// #5392 — an open conversation with another NPC holds the directive
    /// instead of pre-empting that conversation; an open conversation with
    /// the greeter itself consumes it.
    #[test]
    fn open_conversation_holds_or_consumes_the_forcegreet_directive() {
        use crate::systems::npc_dialogue::DialogueSurfaceState;
        let (mut world, _player, npc) = in_radius_greeter();
        let partner = world.spawn();
        world.insert_resource(DialogueSurfaceState {
            npc: Some(partner),
            ..Default::default()
        });
        forcegreet_system(&world, 0.5);
        assert!(
            world.get::<ForceGreetDirective>(npc).is_some(),
            "a live conversation with another NPC must not be hijacked"
        );
        world.try_resource_mut::<DialogueSurfaceState>().unwrap().npc = Some(npc);
        forcegreet_system(&world, 0.5);
        assert!(
            world.get::<ForceGreetDirective>(npc).is_none(),
            "already talking to the greeter: the greeting is consumed"
        );
    }

    /// #7693 — a package's own greeting marks the actor, so a re-install after a respawn finds the
    /// marker and drops the directive; a greeting a script or the crime system raised neither
    /// marks the actor nor yields to the marker.
    #[test]
    fn a_package_greeting_marks_the_actor_and_a_marked_actor_is_not_greeted_again() {
        use crate::systems::npc_dialogue::DialogueSurfaceState;
        // Greets: the (failed) open consumes the directive and the package's greeter is marked.
        let (mut world, _player, npc) = in_radius_greeter();
        world.register::<Greeted>();
        forcegreet_system(&world, 0.5);
        assert!(world.get::<ForceGreetDirective>(npc).is_none(), "the greeting happened");
        assert!(world.has::<Greeted>(npc), "and the package's greeter is marked");

        // A respawn re-installs the package: the marker is back, the directive is stamped again.
        // Another conversation is open, so a directive that survived would be held, not consumed;
        // this one is dropped outright.
        let partner = world.spawn();
        world.insert_resource(DialogueSurfaceState { npc: Some(partner), ..Default::default() });
        world.insert(npc, ForceGreetDirective { interrupts_package: false, topic: None, radius: FORCE_GREET_RADIUS, trigger: None });
        forcegreet_system(&world, 0.5);
        assert!(world.get::<ForceGreetDirective>(npc).is_none(), "a marked actor is not greeted by its package again");

        // A scripted greeting ignores the marker (and is held while the other conversation lasts).
        world.insert(npc, ForceGreetDirective { interrupts_package: true, topic: None, radius: FORCE_GREET_RADIUS, trigger: None });
        forcegreet_system(&world, 0.5);
        assert!(world.get::<ForceGreetDirective>(npc).is_some(), "an external greeting is not the package's to drop");
    }

    /// #7693 — a scripted greeting does not mark the actor as having greeted for its package.
    #[test]
    fn an_external_greeting_does_not_mark_the_actor() {
        let (mut world, _player, npc) = in_radius_greeter();
        world.register::<Greeted>();
        world.insert(npc, ForceGreetDirective { interrupts_package: true, topic: None, radius: FORCE_GREET_RADIUS, trigger: None });
        forcegreet_system(&world, 0.5);
        assert!(world.get::<ForceGreetDirective>(npc).is_none(), "the greeting happened");
        assert!(!world.has::<Greeted>(npc));
    }

    /// #5371 — with a real `PhysicsWorld` installed (every loaded cell
    /// has one), the walk path must not acquire any storage under the
    /// physics guard. Under `BYRO_LOCK_ORDER_CHECK=1` the inverted
    /// order (`Transform -> PhysicsWorld -> Transform`) aborts the
    /// detector; the release build records the edges all the same.
    /// Same shape as travel.rs's / follow.rs's physics regressions.
    #[test]
    fn forcegreet_walk_with_real_physics_world() {
        let mut world = World::new();
        world.register::<ForceGreetDirective>();
        world.register::<GlobalTransform>();
        world.register::<Transform>();
        world.insert_resource(crate::systems::character::PlayerEntity(None));
        let player = world.spawn();
        world.insert(
            player,
            GlobalTransform {
                translation: Vec3::ZERO,
                ..Default::default()
            },
        );
        world.insert(player, Transform::default());
        world.insert_resource(crate::systems::character::PlayerEntity(Some(player)));
        let npc = world.spawn();
        world.insert(
            npc,
            GlobalTransform {
                translation: Vec3::new(400.0, 0.0, 0.0),
                ..Default::default()
            },
        );
        world.insert(npc, Transform::default());
        world.insert(
            npc,
            ForceGreetDirective {
                interrupts_package: false,
                topic: None,
                radius: FORCE_GREET_RADIUS,
                trigger: None,
            },
        );
        world.insert_resource(byroredux_physics::PhysicsWorld::new());
        forcegreet_system(&world, 0.5);
        let moved = world.get::<Transform>(npc).expect("transform").translation;
        assert_ne!(moved.x, 400.0, "the step computed through the physics world");
    }

    /// #5452 — a greeter whose straight line to the player crosses a wall
    /// used to grind into it forever (`blocked` discarded), the directive
    /// never opening or being consumed. Held against the wall for
    /// [`LOCOMOTION_STUCK_REPICK_SECS`] it now greets from where it stands
    /// (no index here, so the open fails and #5376 consumes the directive —
    /// a consumed directive proves the open was attempted).
    #[test]
    fn walk_blocked_by_a_wall_opens_the_greeting_in_place() {
        let mut world = World::new();
        world.register::<ForceGreetDirective>();
        world.register::<GlobalTransform>();
        world.register::<Transform>();
        let mut pw = byroredux_physics::PhysicsWorld::new();
        pw.spawn_fixed_cuboid(Vec3::new(2000.0, 20.0, 2000.0), Vec3::new(0.0, -20.0, 0.0));
        pw.spawn_fixed_cuboid(Vec3::new(10.0, 300.0, 2000.0), Vec3::new(0.0, 300.0, 0.0));
        world.insert_resource(pw);

        let player = world.spawn();
        let player_pos = Vec3::new(400.0, 0.0, 0.0);
        world.insert(player, GlobalTransform { translation: player_pos, ..Default::default() });
        world.insert(player, Transform { translation: player_pos, ..Default::default() });
        world.insert_resource(crate::systems::character::PlayerEntity(Some(player)));

        let npc = world.spawn();
        let start = Vec3::new(-400.0, 0.0, 0.0);
        world.insert(npc, GlobalTransform { translation: start, ..Default::default() });
        world.insert(npc, Transform { translation: start, ..Default::default() });
        world.insert(
            npc,
            ForceGreetDirective { interrupts_package: false, topic: None, radius: FORCE_GREET_RADIUS, trigger: None },
        );

        let mut tick = make_forcegreet_system(true);
        let mut consumed_after = None;
        for frame in 0..200 {
            let local = world.get::<Transform>(npc).expect("transform").translation;
            world.insert(npc, GlobalTransform { translation: local, ..Default::default() });
            tick(&world, 0.1);
            if world.get::<ForceGreetDirective>(npc).is_none() {
                consumed_after = Some(frame);
                break;
            }
        }
        assert!(
            consumed_after.is_some(),
            "a wall-blocked greeter must give up the approach and greet in place"
        );
        assert!(
            world.get::<Transform>(npc).expect("transform").translation.x < 0.0,
            "the greeter never passes the wall"
        );
    }

    /// A greeter held against architecture greets from where it stands only inside the original's
    /// loaded grid around the player (`uGridsToLoad=5`); from farther it keeps its directive. The
    /// FNV new-game gate's PrimmWarning trooper stood 12 cells out and opened its greeting from there.
    #[test]
    fn a_stuck_greeter_greets_from_where_it_stands_only_inside_the_loaded_grid() {
        let units = byroredux_core::math::coord::EXTERIOR_CELL_UNITS;
        let cell = |gx: f32, gy: f32| Vec3::from(byroredux_core::math::coord::zup_to_yup_pos([gx * units + 10.0, gy * units + 10.0, 0.0]));
        let player = cell(-18.0, 0.0);
        assert!(within_loaded_grid(cell(-18.0, 0.0), player), "its own cell");
        assert!(within_loaded_grid(cell(-16.0, -2.0), player), "two cells out, diagonally");
        assert!(!within_loaded_grid(cell(-15.0, 0.0), player), "three cells out");
        assert!(!within_loaded_grid(cell(-15.0, -12.0), player), "Primm from Goodsprings");
    }
}
