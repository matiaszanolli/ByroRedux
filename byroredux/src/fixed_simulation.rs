//! Shared 60 Hz scheduler clock for the fixed-simulation rehearsal.

use std::{ffi::OsStr, time::Duration};

use byroredux_core::ecs::{ActiveCamera, DeltaTime, EntityId, TotalTime, Transform, World};
use byroredux_core::math::{Quat, Vec3};

use crate::components::{VatsMode, VatsState};
use crate::player_body::PlayerCameraView;
use crate::systems::PlayerMode;
use crate::{App, helpers::world_resource_set};

const RATE_HZ: u128 = 60;
const NANOS_PER_SECOND: u128 = 1_000_000_000;
pub(crate) const STEP_SECONDS: f32 = 1.0 / RATE_HZ as f32;
const MAX_CATCH_UP_STEPS: u32 = 5;

pub(crate) fn enabled() -> bool {
    std::env::var_os("BYROREDUX_FIXED_SIMULATION").as_deref() == Some(OsStr::new("1"))
}

#[derive(Default)]
pub(crate) struct FixedSimulationClock {
    /// Elapsed nanoseconds scaled by the tick rate, modulo one second.
    /// This represents 1/60 s exactly without rounding each tick to nanoseconds.
    remainder: u128,
    pub(crate) completed_ticks: u64,
    pub(crate) dropped_ticks: u64,
    camera: CameraHistory,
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
            && self.position.distance_squared(next.position) <= 256.0 * 256.0
            && (self.rotation * Vec3::Z).dot(next.rotation * Vec3::Z) >= 0.0
    }
}

#[derive(Default, Clone, Copy)]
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

    fn position(self, live: CameraSample, alpha: f32) -> Option<Vec3> {
        let latest = self.latest.filter(|sample| *sample == live)?;
        let start = self.previous?.position;
        Some(start + (latest.position - start) * alpha)
    }
}

impl App {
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

    /// Run the existing scheduler at one fixed delta per tick. The caller owns
    /// presentation, streaming and other frame services.
    pub(super) fn run_gameplay_scheduler(
        &mut self,
        frame_dt: f32,
        exact_elapsed: Option<Duration>,
    ) -> u32 {
        let Some(clock) = &mut self.fixed_simulation else {
            self.scheduler.run(&self.world, frame_dt);
            return 1;
        };
        if frame_dt == 0.0 {
            // VATS and debug services still need the existing zero-time pass.
            clock.camera = CameraHistory::default();
            crate::input_actions::advance_fixed_actions(&self.world);
            self.scheduler.run(&self.world, 0.0);
            return 1;
        }
        let Some(elapsed) = exact_elapsed.or_else(|| Duration::try_from_secs_f32(frame_dt).ok())
        else {
            return 0;
        };
        let batch = clock.advance(elapsed);
        let mut camera_history = clock.camera;
        if batch.dropped != 0 {
            log::warn!(
                "fixed simulation: dropped_ticks={} total_dropped_ticks={}",
                batch.dropped,
                clock.dropped_ticks,
            );
        }
        let mut executed = 0;
        for _ in 0..batch.steps {
            // A menu or VATS can open during a batch. Later passes belong to paused time.
            if executed != 0 && self.fixed_tick_paused() {
                crate::input_actions::interrupt_simulated_input(&self.world);
                break;
            }
            world_resource_set::<DeltaTime>(&self.world, |dt| dt.0 = STEP_SECONDS);
            world_resource_set::<TotalTime>(&self.world, |time| time.0 += STEP_SECONDS);
            crate::input_actions::advance_fixed_actions(&self.world);
            let camera_before = CameraSample::read(&self.world);
            self.scheduler.run(&self.world, STEP_SECONDS);
            camera_history.finish_tick(camera_before, CameraSample::read(&self.world));
            executed += 1;
        }
        world_resource_set::<DeltaTime>(&self.world, |dt| dt.0 = frame_dt);
        let clock = self
            .fixed_simulation
            .as_mut()
            .expect("fixed rehearsal is active");
        clock.camera = camera_history;
        clock.completed_ticks = clock.completed_ticks.saturating_add(u64::from(executed));
        executed
    }

    fn fixed_tick_paused(&self) -> bool {
        crate::menu_stack::simulation_paused(&self.world, self.cover_holds_game())
            || self
                .world
                .try_resource::<VatsState>()
                .is_some_and(|vats| vats.world_time_scale() == 0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::InputState;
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

    #[derive(Debug, PartialEq, Eq)]
    struct MovementSample {
        capsule_position: [u32; 3],
        vertical_velocity: u32,
        grounded: bool,
        traveler_position: [u32; 3],
        traveler_arrived: bool,
    }

    fn replay_movers(render_intervals: impl IntoIterator<Item = Duration>) -> Vec<MovementSample> {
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
        scheduler.add_exclusive(Stage::Early, crate::systems::player_controller_system);
        scheduler.add_exclusive(Stage::PostUpdate, crate::systems::make_travel_system());
        let mut clock = FixedSimulationClock::default();
        let mut trace = Vec::new();
        for frame in render_intervals {
            let batch = clock.advance(frame);
            assert_eq!(batch.dropped, 0);
            for _ in 0..batch.steps {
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
                crate::input_actions::advance_fixed_actions(&world);
                scheduler.run(&world, STEP_SECONDS);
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
        trace
    }

    #[test]
    fn render_grouping_preserves_player_and_npc_movement_at_each_tick() {
        let trace_at = |refresh_hz: u64| {
            replay_movers((0..2 * refresh_hz).map(|frame| {
                Duration::from_nanos(
                    (frame + 1) * 1_000_000_000 / refresh_hz - frame * 1_000_000_000 / refresh_hz,
                )
            }))
        };
        let reference = trace_at(60);
        assert_eq!(trace_at(30), reference);
        assert_eq!(trace_at(144), reference);
        let uneven = [3, 12, 27, 8, 50]
            .into_iter()
            .cycle()
            .take(100)
            .map(Duration::from_millis);
        assert_eq!(replay_movers(uneven), reference);
    }
}
