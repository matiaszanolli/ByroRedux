//! Shared 60 Hz scheduler clock for the fixed-simulation rehearsal.

use std::{ffi::OsStr, time::Duration};

use byroredux_core::ecs::components::EditorPlacement;
use byroredux_core::ecs::{
    ActiveCamera, Children, DeltaTime, EntityId, GlobalTransform, Parent, TotalTime, Transform,
    World,
};
use byroredux_core::math::{Quat, Vec3};
use byroredux_physics::Ragdoll;
use rustc_hash::FxHashMap;
use std::collections::hash_map::Entry;

use crate::components::{PlayerEntity, VatsMode, VatsState};
use crate::input_actions::replay;
use crate::player_body::PlayerCameraView;
use crate::systems::PlayerMode;
use crate::{App, helpers::world_resource_set};

const RATE_HZ: u128 = 60;
const NANOS_PER_SECOND: u128 = 1_000_000_000;
pub(crate) const STEP_SECONDS: f32 = 1.0 / RATE_HZ as f32;
const MAX_CATCH_UP_STEPS: u32 = 5;
const PRESENTATION_CUT_DISTANCE_SQUARED: f32 = 256.0 * 256.0;

pub(crate) fn enabled() -> bool {
    std::env::var_os("BYROREDUX_FIXED_SIMULATION").as_deref() == Some(OsStr::new("1"))
        || crate::cli_args::effective_args()
            .iter()
            .any(|arg| arg == "--replay-manifest")
}

#[derive(Default)]
pub(crate) struct FixedSimulationClock {
    /// Elapsed nanoseconds scaled by the tick rate, modulo one second.
    /// This represents 1/60 s exactly without rounding each tick to nanoseconds.
    remainder: u128,
    pub(crate) completed_ticks: u64,
    pub(crate) dropped_ticks: u64,
    pub(crate) startup_replay: Option<replay::StartupReplay>,
    camera: CameraHistory,
    actors: ActorHistory,
}

#[derive(Debug, PartialEq, Eq)]
struct TickBatch {
    steps: u32,
    dropped: u64,
}

impl FixedSimulationClock {
    fn advance(&mut self, elapsed: Duration) -> TickBatch {
        let available = self.remainder + elapsed.as_nanos() * RATE_HZ;
        self.remainder = available % NANOS_PER_SECOND;
        let whole_ticks = available / NANOS_PER_SECOND;
        let steps = whole_ticks.min(u128::from(MAX_CATCH_UP_STEPS)) as u32;
        let dropped = u64::try_from(whole_ticks - u128::from(steps)).unwrap_or(u64::MAX);
        self.dropped_ticks = self.dropped_ticks.saturating_add(dropped);
        TickBatch { steps, dropped }
    }

    fn interpolation_alpha(&self) -> f32 {
        (self.remainder as f64 / NANOS_PER_SECOND as f64) as f32
    }

    pub(super) fn actor_offsets(&self) -> Option<&FxHashMap<EntityId, Vec3>> {
        (!self.actors.offsets.is_empty()).then_some(&self.actors.offsets)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct CameraSample {
    entity: EntityId,
    position: Vec3,
    rotation: Quat,
    mode: PlayerMode,
    view: PlayerCameraView,
}

impl CameraSample {
    fn read(world: &World) -> Option<Self> {
        // VATS camera shots run on their own wall clock.
        if world
            .try_resource::<VatsState>()
            .is_some_and(|vats| vats.mode != VatsMode::None)
        {
            return None;
        }
        let entity = world.try_resource::<ActiveCamera>()?.0;
        let pose = *world.get::<Transform>(entity)?;
        Some(Self {
            entity,
            position: pose.translation,
            rotation: pose.rotation,
            mode: world
                .try_resource::<PlayerMode>()
                .map(|mode| *mode)
                .unwrap_or_default(),
            view: world
                .try_resource::<PlayerCameraView>()
                .map(|view| *view)
                .unwrap_or_default(),
        })
    }

    fn can_interpolate_to(self, next: Self) -> bool {
        // Use the renderer's cut scales (256 BU or a turn past 90 degrees).
        // A teleport must reach the renderer as a cut for temporal history.
        self.entity == next.entity
            && self.mode == next.mode
            && self.view == next.view
            && self.position.distance_squared(next.position) <= PRESENTATION_CUT_DISTANCE_SQUARED
            && (self.rotation * Vec3::Z).dot(next.rotation * Vec3::Z) >= 0.0
    }
}

#[derive(Default)]
struct CameraHistory {
    previous: Option<CameraSample>,
    latest: Option<CameraSample>,
}

impl CameraHistory {
    fn finish_tick(&mut self, before: Option<CameraSample>, after: Option<CameraSample>) {
        // Deferred cell loads, view toggles and other frame work can replace
        // the preceding tick's endpoint before this tick begins.
        self.previous = before.filter(|before| {
            self.latest.is_none_or(|last| last == *before)
                && after.is_some_and(|after| before.can_interpolate_to(after))
        });
        self.latest = after;
    }

    fn position(&self, live: CameraSample, alpha: f32) -> Option<Vec3> {
        let latest = self.latest.filter(|sample| *sample == live)?;
        let start = self.previous?.position;
        Some(start + (latest.position - start) * alpha)
    }
}

#[derive(Clone, Copy, PartialEq)]
struct ActorSample {
    local: Vec3,
    global: Vec3,
    parent: Option<EntityId>,
}

fn visit_actor_samples(world: &World, mut visit: impl FnMut(EntityId, ActorSample)) {
    // Lock order: Ragdoll, Transform, Parent, GlobalTransform.
    let ragdolls = world.query::<Ragdoll>();
    let Some(locals) = world.query::<Transform>() else {
        return;
    };
    let parents = world.query::<Parent>();
    let Some(globals) = world.query::<GlobalTransform>() else {
        return;
    };
    let placements = world.query::<EditorPlacement>();
    // NPC and creature placement roots carry EditorPlacement. The player
    // capsule owns the player's visual subtree and is registered separately.
    let actors = placements
        .as_ref()
        .into_iter()
        .flat_map(|query| query.iter().map(|(actor, _)| actor))
        .chain(PlayerEntity::get(world));
    for actor in actors {
        let (Some(local), Some(global)) = (locals.get(actor), globals.get(actor)) else {
            continue;
        };
        if ragdolls.as_ref().is_some_and(|query| query.contains(actor)) {
            continue;
        }
        visit(
            actor,
            ActorSample {
                local: local.translation,
                global: global.translation,
                parent: parents
                    .as_ref()
                    .and_then(|query| query.get(actor))
                    .map(|parent| parent.0),
            },
        );
    }
}

struct ActorMotion {
    latest: ActorSample,
    prior_position: Vec3,
}

#[derive(Default)]
struct ActorHistory {
    before: FxHashMap<EntityId, ActorSample>,
    motion: FxHashMap<EntityId, ActorMotion>,
    offsets: FxHashMap<EntityId, Vec3>,
    pending: Vec<EntityId>,
}

impl ActorHistory {
    fn begin_tick(&mut self, world: &World) {
        self.before.clear();
        visit_actor_samples(world, |actor, sample| {
            // Frame services can install a load or post a move between ticks.
            if self
                .motion
                .get(&actor)
                .is_none_or(|motion| motion.latest == sample)
            {
                self.before.insert(actor, sample);
            }
        });
    }

    fn finish_tick(&mut self, world: &World) {
        self.motion.clear();
        visit_actor_samples(world, |actor, latest| {
            // Match the root position actually used by the renderer. A mover can
            // update its local Transform after this tick's global propagation.
            let prior_position = self
                .before
                .get(&actor)
                .filter(|before| {
                    before.parent == latest.parent
                        && before.local.distance_squared(latest.local)
                            <= PRESENTATION_CUT_DISTANCE_SQUARED
                        && before.global.distance_squared(latest.global)
                            <= PRESENTATION_CUT_DISTANCE_SQUARED
                })
                .map_or(latest.global, |before| before.global);
            self.motion.insert(
                actor,
                ActorMotion {
                    latest,
                    prior_position,
                },
            );
        });
    }

    fn prepare_offsets(&mut self, world: &World, alpha: f32) {
        self.offsets.clear();
        if self.motion.is_empty() {
            return;
        }
        visit_actor_samples(world, |actor, live| {
            let Some(motion) = self
                .motion
                .get(&actor)
                .filter(|motion| motion.latest == live)
            else {
                return;
            };
            let offset = (motion.prior_position - live.global) * (1.0 - alpha);
            if offset != Vec3::ZERO {
                self.offsets.insert(actor, offset);
                self.pending.push(actor);
            }
        });

        // Lock order: Parent before Children.
        let parents = world.query::<Parent>();
        let children = world.query::<Children>();
        let placements = world.query::<EditorPlacement>();
        let player = PlayerEntity::get(world);
        while let Some(entity) = self.pending.pop() {
            let Some(children) = children.as_ref().and_then(|query| query.get(entity)) else {
                continue;
            };
            let offset = self.offsets[&entity];
            for &child in &children.0 {
                if Some(child) == player
                    || placements
                        .as_ref()
                        .is_some_and(|query| query.contains(child))
                    || parents
                        .as_ref()
                        .and_then(|query| query.get(child))
                        .is_none_or(|parent| parent.0 != entity)
                {
                    continue;
                }
                // Only visit each descendant once, even with duplicated links.
                if let Entry::Vacant(entry) = self.offsets.entry(child) {
                    entry.insert(offset);
                    self.pending.push(child);
                }
            }
        }
    }
}

impl App {
    pub(super) fn startup_replay_active(&self) -> bool {
        self.fixed_simulation
            .as_ref()
            .is_some_and(|clock| clock.startup_replay.is_some())
    }

    pub(super) fn startup_replay_finished(&mut self) -> bool {
        self.fixed_simulation
            .as_mut()
            .and_then(|clock| clock.startup_replay.as_mut())
            .is_some_and(|replay| replay.report_if_finished(&self.world))
    }

    pub(super) fn interpolated_camera_position(&self) -> Option<Vec3> {
        let clock = self.fixed_simulation.as_ref()?;
        if self.cover_holds_game() || self.bench.camera_applied_pose.is_some() {
            return None;
        }
        clock.camera.position(
            CameraSample::read(&self.world)?,
            clock.interpolation_alpha(),
        )
    }

    pub(super) fn prepare_actor_interpolation(&mut self) {
        let covered = self.fixed_simulation.is_some() && self.cover_holds_game();
        if let Some(clock) = &mut self.fixed_simulation {
            if covered {
                clock.actors.offsets.clear();
            } else {
                clock
                    .actors
                    .prepare_offsets(&self.world, clock.interpolation_alpha());
            }
        }
    }

    /// Run the existing scheduler at one fixed delta per tick. The caller owns
    /// presentation, streaming and other frame services.
    pub(super) fn run_gameplay_scheduler(
        &mut self,
        frame_dt: f32,
        exact_elapsed: Option<Duration>,
    ) -> u32 {
        let covered = self.fixed_simulation.is_some() && self.cover_holds_game();
        let Some(clock) = &mut self.fixed_simulation else {
            self.scheduler.run(&self.world, frame_dt);
            return 1;
        };
        if frame_dt == 0.0 {
            // VATS and debug services still need the existing zero-time pass.
            clock.camera = CameraHistory::default();
            clock.actors.motion.clear();
            if let Some(startup) = &mut clock.startup_replay {
                startup.interrupt(&self.world, "world time stopped");
            } else {
                replay::interrupt(&self.world, "world time stopped");
            }
            crate::input_actions::advance_fixed_actions(&self.world);
            self.scheduler.run(&self.world, 0.0);
            return 1;
        }
        let Some(elapsed) = exact_elapsed.or_else(|| Duration::try_from_secs_f32(frame_dt).ok())
        else {
            return 0;
        };
        let batch = clock.advance(elapsed);
        if batch.steps != 0
            && let Some(startup) = &mut clock.startup_replay
            && !startup.arm(&self.world)
        {
            return 0;
        }
        if batch.dropped != 0 {
            replay::record_dropped_ticks(&self.world, batch.dropped);
            log::warn!(
                "fixed simulation: dropped_ticks={} total_dropped_ticks={}",
                batch.dropped,
                clock.dropped_ticks,
            );
        }
        let first_tick = clock.completed_ticks;
        let startup_replay = clock.startup_replay.is_some();
        let mut executed = 0;
        for _ in 0..batch.steps {
            // A menu or VATS can open during a batch. Later passes belong to paused time.
            if executed != 0 && fixed_tick_paused(&self.world, covered) {
                crate::input_actions::interrupt_simulated_input(&self.world);
                replay::interrupt(&self.world, "world time stopped");
                break;
            }
            if startup_replay {
                let tick = first_tick + u64::from(executed);
                if !replay::is_running(&self.world)
                    || !self.apply_scheduled_replay_transition(tick)
                    || !self.apply_scheduled_replay_streaming(tick)
                {
                    break;
                }
            }
            let clock = self
                .fixed_simulation
                .as_mut()
                .expect("fixed clock is active");
            world_resource_set::<DeltaTime>(&self.world, |dt| dt.0 = STEP_SECONDS);
            world_resource_set::<TotalTime>(&self.world, |time| time.0 += STEP_SECONDS);
            crate::input_actions::advance_fixed_actions(&self.world);
            let camera_before = CameraSample::read(&self.world);
            clock.actors.begin_tick(&self.world);
            self.scheduler.run(&self.world, STEP_SECONDS);
            replay::finish_tick(&self.world);
            clock
                .camera
                .finish_tick(camera_before, CameraSample::read(&self.world));
            clock.actors.finish_tick(&self.world);
            executed += 1;
        }
        world_resource_set::<DeltaTime>(&self.world, |dt| dt.0 = frame_dt);
        let clock = self
            .fixed_simulation
            .as_mut()
            .expect("fixed clock is active");
        clock.completed_ticks = clock.completed_ticks.saturating_add(u64::from(executed));
        executed
    }

    fn apply_scheduled_replay_transition(&mut self, tick: u64) -> bool {
        self.step_player_move_request();
        if self
            .world
            .try_resource::<crate::cell_loader::PendingCellTransitionSlot>()
            .is_some_and(|slot| slot.0.is_some())
        {
            replay::interrupt(
                &self.world,
                &format!("unscheduled cell transition before tick {tick}"),
            );
            return false;
        }
        let Some(transition) = self
            .fixed_simulation
            .as_mut()
            .and_then(|clock| clock.startup_replay.as_mut())
            .and_then(|startup| startup.cell_transition_at(tick))
        else {
            return true;
        };
        let destination_ref = transition.destination_ref.get();
        let destination = match self.apply_replay_cell_transition(destination_ref) {
            Ok(destination) => destination,
            Err(error) => {
                replay::interrupt(
                    &self.world,
                    &format!("cell transition at tick {tick} to {destination_ref:08X}: {error:#}"),
                );
                return false;
            }
        };
        let clock = self
            .fixed_simulation
            .as_mut()
            .expect("fixed clock is active");
        clock.camera = CameraHistory::default();
        clock.actors.motion.clear();
        clock
            .startup_replay
            .as_mut()
            .expect("startup replay is active")
            .record_cell_transition(transition, destination);
        true
    }

    fn apply_scheduled_replay_streaming(&mut self, tick: u64) -> bool {
        let step = self
            .fixed_simulation
            .as_mut()
            .and_then(|clock| clock.startup_replay.as_mut())
            .and_then(|startup| startup.streaming_step_at(tick));
        match self.step_replay_streaming(step.map(|step| step.grid)) {
            Ok(Some(cells)) => {
                self.fixed_simulation
                    .as_mut()
                    .and_then(|clock| clock.startup_replay.as_mut())
                    .expect("startup replay is active")
                    .record_streaming_step(step.expect("streaming step was scheduled"), cells);
            }
            Ok(None) => {}
            Err(error) => {
                replay::interrupt(&self.world, &format!("streaming at tick {tick}: {error:#}"));
                return false;
            }
        }
        true
    }
}

fn fixed_tick_paused(world: &World, covered: bool) -> bool {
    crate::menu_stack::simulation_paused(world, covered)
        || world
            .try_resource::<VatsState>()
            .is_some_and(|vats| vats.world_time_scale() == 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::InputState;
    use byroredux_core::console::ConsoleCommand;
    use byroredux_core::ecs::components::{TravelBehavior, TravelState, Traveled};
    use byroredux_core::ecs::{Scheduler, Stage};
    use byroredux_physics::{CharacterController, PhysicsWorld};
    use winit::keyboard::KeyCode;

    #[test]
    fn catch_up_discards_whole_ticks_and_retains_subtick_time() {
        let mut clock = FixedSimulationClock::default();
        assert_eq!(
            clock.advance(Duration::from_millis(8)),
            TickBatch {
                steps: 0,
                dropped: 0
            }
        );
        assert_eq!(
            clock.advance(Duration::from_millis(112)),
            TickBatch {
                steps: 5,
                dropped: 2
            }
        );
        assert_eq!(
            clock.advance(Duration::from_millis(13)),
            TickBatch {
                steps: 0,
                dropped: 0
            }
        );
        assert_eq!(
            clock.advance(Duration::from_millis(1)),
            TickBatch {
                steps: 1,
                dropped: 0
            }
        );
        assert_eq!(clock.dropped_ticks, 2);
    }

    #[test]
    fn camera_interpolation_moves_on_frames_without_a_tick() {
        let mut clock = FixedSimulationClock::default();
        let mut world = World::new();
        let entity = world.spawn();
        world.insert(entity, Transform::IDENTITY);
        world.insert_resource(ActiveCamera(entity));

        let mut last_presented_x = 0.0;
        let mut frames_without_a_tick = 0;
        for frame in 1..=24 {
            let elapsed = Duration::from_nanos(
                frame * 1_000_000_000 / 144 - (frame - 1) * 1_000_000_000 / 144,
            );
            let batch = clock.advance(elapsed);
            for _ in 0..batch.steps {
                let before = CameraSample::read(&world);
                world.get_mut::<Transform>(entity).unwrap().translation.x += 2.0;
                clock.camera.finish_tick(before, CameraSample::read(&world));
            }
            let live = CameraSample::read(&world).unwrap();
            let position = clock.camera.position(live, clock.interpolation_alpha());
            if frame <= 2 {
                assert!(position.is_none());
                continue;
            }
            let presented_x = position.unwrap().x;
            let expected = (frame as f32 * 60.0 / 144.0 - 1.0) * 2.0;
            assert!((presented_x - expected).abs() < 1.0e-5);
            assert!(presented_x > last_presented_x);
            assert_eq!(
                world.get::<Transform>(entity).unwrap().translation,
                live.position
            );
            last_presented_x = presented_x;
            frames_without_a_tick += u32::from(batch.steps == 0);
        }
        assert!(frames_without_a_tick > 0);
    }

    #[test]
    fn camera_interpolation_skips_cuts_and_out_of_tick_pose_changes() {
        let mut world = World::new();
        let entity = world.spawn();
        world.insert(entity, Transform::IDENTITY);
        world.insert_resource(ActiveCamera(entity));
        let start = CameraSample::read(&world).unwrap();
        let end = CameraSample {
            position: Vec3::X * 4.0,
            ..start
        };
        let mut camera = CameraHistory::default();
        camera.finish_tick(Some(start), Some(end));

        let deferred_move = CameraSample {
            position: end.position + Vec3::Y,
            ..end
        };
        assert_eq!(camera.position(deferred_move, 0.5), None);
        let next = CameraSample {
            position: deferred_move.position + Vec3::X,
            ..end
        };
        camera.finish_tick(Some(deferred_move), Some(next));
        assert_eq!(camera.position(next, 0.5), None);

        let teleport = CameraSample {
            position: next.position + Vec3::X * 4096.0,
            ..next
        };
        camera.finish_tick(Some(next), Some(teleport));
        assert_eq!(camera.position(teleport, 0.5), None);

        let third_person = CameraSample {
            view: PlayerCameraView::ThirdPerson,
            ..teleport
        };
        camera.finish_tick(Some(teleport), Some(third_person));
        assert_eq!(camera.position(third_person, 0.5), None);

        world.insert_resource(VatsState {
            mode: VatsMode::Playback,
            ..VatsState::default()
        });
        assert!(CameraSample::read(&world).is_none());
    }

    #[test]
    fn actor_presentation_offsets_follow_a_moving_player_and_npc_at_144_hz() {
        let mut world = World::new();
        let player = world.spawn();
        let npc = world.spawn();
        let gear = world.spawn();
        let unrelated = world.spawn();
        world.insert_resource(PlayerEntity(Some(player)));
        world.insert(
            npc,
            EditorPlacement {
                translation: Vec3::ZERO,
            },
        );
        world.insert(npc, Children(vec![gear, unrelated]));
        world.insert(gear, Parent(npc));
        for root in [player, npc] {
            world.insert(root, Transform::IDENTITY);
            world.insert(root, GlobalTransform::IDENTITY);
        }
        let mut clock = FixedSimulationClock::default();
        let mut previous_render_x = 0.0;
        for frame in 1..=24 {
            let elapsed = Duration::from_nanos(
                frame * 1_000_000_000 / 144 - (frame - 1) * 1_000_000_000 / 144,
            );
            for _ in 0..clock.advance(elapsed).steps {
                clock.actors.begin_tick(&world);
                for root in [player, npc] {
                    world.get_mut::<Transform>(root).unwrap().translation.x += 2.0;
                    world
                        .get_mut::<GlobalTransform>(root)
                        .unwrap()
                        .translation
                        .x += 2.0;
                }
                clock.actors.finish_tick(&world);
            }
            clock
                .actors
                .prepare_offsets(&world, clock.interpolation_alpha());
            if frame <= 2 {
                assert!(clock.actor_offsets().is_none());
                continue;
            }
            let offset = |entity| {
                clock
                    .actor_offsets()
                    .and_then(|offsets| offsets.get(&entity))
                    .copied()
            };
            assert_eq!(offset(player), offset(npc));
            assert_eq!(offset(npc), offset(gear));
            assert_eq!(offset(unrelated), None);
            let current = world.get::<GlobalTransform>(npc).unwrap().translation.x;
            let rendered = current + offset(npc).unwrap_or_default().x;
            let expected = (frame as f32 * 60.0 / 144.0 - 1.0) * 2.0;
            assert!((rendered - expected).abs() < 1.0e-5);
            assert!(rendered > previous_render_x);
            previous_render_x = rendered;
        }
    }

    #[test]
    fn actor_interpolation_rejects_deferred_moves_teleports_and_ragdoll_takeover() {
        let mut world = World::new();
        let actor = world.spawn();
        world.insert(
            actor,
            EditorPlacement {
                translation: Vec3::ZERO,
            },
        );
        world.insert(actor, Transform::IDENTITY);
        world.insert(actor, GlobalTransform::IDENTITY);
        let mut history = ActorHistory::default();
        let move_to = |world: &mut World, x| {
            world.get_mut::<Transform>(actor).unwrap().translation.x = x;
            world
                .get_mut::<GlobalTransform>(actor)
                .unwrap()
                .translation
                .x = x;
        };

        history.begin_tick(&world);
        move_to(&mut world, 8.0);
        history.finish_tick(&world);
        history.prepare_offsets(&world, 0.5);
        assert_eq!(history.offsets[&actor], -Vec3::X * 4.0);

        // Frame services can write the local pose before propagation updates the global.
        world.get_mut::<Transform>(actor).unwrap().translation.x = 9.0;
        history.prepare_offsets(&world, 0.5);
        assert!(history.offsets.is_empty());
        history.begin_tick(&world);
        move_to(&mut world, 10.0);
        history.finish_tick(&world);
        history.prepare_offsets(&world, 0.5);
        assert!(history.offsets.is_empty());

        history.begin_tick(&world);
        move_to(&mut world, 4096.0);
        history.finish_tick(&world);
        history.prepare_offsets(&world, 0.5);
        assert!(history.offsets.is_empty());

        history.begin_tick(&world);
        move_to(&mut world, 4100.0);
        history.finish_tick(&world);
        world.insert(
            actor,
            Ragdoll {
                bodies: Vec::new(),
                joints: Vec::new(),
                buoyancy: Vec::new(),
            },
        );
        history.prepare_offsets(&world, 0.5);
        assert!(history.offsets.is_empty());
    }

    #[derive(Debug, PartialEq, Eq)]
    struct MovementSample {
        capsule_position: [u32; 3],
        vertical_velocity: u32,
        grounded: bool,
        traveler_position: [u32; 3],
        traveler_arrived: bool,
    }

    fn replay_movers(
        render_intervals: impl IntoIterator<Item = Duration>,
        manifest: Option<&str>,
    ) -> Vec<MovementSample> {
        let mut world = crate::input_actions::tests::input_world();
        world.resource_mut::<InputState>().fixed_actions = Some(Default::default());
        world.register::<Transform>();
        world.register::<CharacterController>();
        world.register::<TravelBehavior>();
        world.register::<TravelState>();
        world.register::<Traveled>();
        let player = world.spawn();
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        world.insert_resource(crate::systems::PlayerMode::Character);
        let mut physics = PhysicsWorld::new();
        physics.spawn_fixed_cuboid(Vec3::new(600.0, 20.0, 600.0), Vec3::new(0.0, -20.0, 0.0));
        physics.step(STEP_SECONDS);
        world.insert_resource(physics);
        let controller = CharacterController {
            is_grounded: true,
            ..CharacterController::HUMAN
        };
        let origin = Vec3::Y * (controller.half_height + controller.radius);
        world.insert(player, Transform::new(origin, Quat::IDENTITY, 1.0));
        world.insert(player, controller);

        let traveler = world.spawn();
        let traveler_origin = Vec3::new(200.0, 0.0, -200.0);
        world.insert(traveler, Transform::from_translation(traveler_origin));
        world.insert(
            traveler,
            TravelBehavior {
                radius: None,
                target_form_id: None,
                form_id: 0x000E0002,
                near_editor_location: false,
            },
        );
        world.insert(
            traveler,
            TravelState {
                destination: traveler_origin + Vec3::X * 95.0,
            },
        );

        let mut scheduler = Scheduler::new();
        // #8041 — the snapshot refresh is its own Early system; the controller only reads it.
        scheduler.add_exclusive(Stage::Early, |world: &World, _dt: f32| {
            crate::input_actions::refresh_action_state(world)
        });
        scheduler.add_exclusive(Stage::Early, crate::systems::player_controller_system);
        scheduler.add_exclusive(Stage::PostUpdate, crate::systems::make_travel_system());
        if let Some(manifest) = manifest {
            let response = replay::InputReplayCommand.execute(&world, manifest);
            let response: serde_json::Value = serde_json::from_str(&response.lines[0]).unwrap();
            assert_eq!(response["status"], "running");
        }
        let mut clock = FixedSimulationClock::default();
        let mut trace = Vec::new();
        for frame in render_intervals {
            let batch = clock.advance(frame);
            assert_eq!(batch.dropped, 0);
            for _ in 0..batch.steps {
                if manifest.is_none() {
                    let hold = match trace.len() {
                        0 => Some(("forward", 20)),
                        21 => Some(("right", 27)),
                        60 => Some(("backward", 20)),
                        _ => None,
                    };
                    if let Some((action, steps)) = hold {
                        crate::input_actions::queue_simulated_action_hold(&world, action, steps)
                            .unwrap();
                    }
                    if trace.len() == 20 {
                        let mut input = world.resource_mut::<InputState>();
                        input.keys_held.insert(KeyCode::Space);
                        crate::input_actions::record_fixed_actions(&world, &mut input);
                        input.keys_held.remove(&KeyCode::Space);
                        crate::input_actions::record_fixed_actions(&world, &mut input);
                    }
                }
                crate::input_actions::advance_fixed_actions(&world);
                scheduler.run(&world, STEP_SECONDS);
                replay::finish_tick(&world);
                let controller = world.get::<CharacterController>(player).unwrap();
                let position_bits = |entity| {
                    world
                        .get::<Transform>(entity)
                        .unwrap()
                        .translation
                        .to_array()
                        .map(f32::to_bits)
                };
                trace.push(MovementSample {
                    capsule_position: position_bits(player),
                    vertical_velocity: controller.vertical_velocity.to_bits(),
                    grounded: controller.is_grounded,
                    traveler_position: position_bits(traveler),
                    traveler_arrived: world.has::<Traveled>(traveler),
                });
            }
        }
        assert_eq!(trace.len(), 120);
        assert!(
            trace.iter().any(|sample| !sample.grounded),
            "replay must actually jump"
        );
        assert_ne!(
            trace[119].capsule_position,
            origin.to_array().map(f32::to_bits)
        );
        assert!(!trace[0].traveler_arrived);
        assert!(trace[119].traveler_arrived);
        assert_ne!(
            trace[119].traveler_position,
            traveler_origin.to_array().map(f32::to_bits)
        );
        if manifest.is_some() {
            let report = replay::InputReplayCommand.execute(&world, "report");
            let report: serde_json::Value = serde_json::from_str(&report.lines[0]).unwrap();
            assert_eq!(report["status"], "complete");
            assert_eq!(report["dropped_ticks"], 0);
            let samples = report["capsule_after_tick"].as_array().unwrap();
            assert_eq!(samples.len(), trace.len());
            for (sample, expected) in samples.iter().zip(&trace) {
                assert_eq!(
                    sample["position_bits"],
                    serde_json::json!(expected.capsule_position)
                );
                assert_eq!(sample["vertical_velocity_bits"], expected.vertical_velocity);
                assert_eq!(sample["grounded"], expected.grounded);
            }
        }
        trace
    }

    #[test]
    fn render_grouping_preserves_player_and_npc_movement_at_each_tick() {
        let trace_at = |refresh_hz: u64, manifest| {
            replay_movers(
                (0..2 * refresh_hz).map(|frame| {
                    Duration::from_nanos(
                        (frame + 1) * 1_000_000_000 / refresh_hz
                            - frame * 1_000_000_000 / refresh_hz,
                    )
                }),
                manifest,
            )
        };
        let reference = trace_at(60, None);
        let manifest = r#"{
            "version":1,"ticks":120,"events":[
                {"tick":0,"look_degrees":[0,0],"held":["forward"]},
                {"tick":20,"held":["jump"]}, {"tick":21,"held":["right"]},
                {"tick":48,"held":[]}, {"tick":60,"held":["backward"]}, {"tick":80,"held":[]}
            ]
        }"#;
        assert_eq!(trace_at(30, Some(manifest)), reference);
        assert_eq!(trace_at(60, Some(manifest)), reference);
        assert_eq!(trace_at(144, Some(manifest)), reference);
        let uneven = [3, 12, 27, 8, 50]
            .into_iter()
            .cycle()
            .take(100)
            .map(Duration::from_millis);
        assert_eq!(replay_movers(uneven, Some(manifest)), reference);
    }
}
