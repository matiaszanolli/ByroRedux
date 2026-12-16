//! Tick-indexed movement input and capsule samples for character scenes.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Read;
use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use byroredux_core::console::{CommandOutput, ConsoleCommand};
use byroredux_core::ecs::components::{FormIdComponent, PhysicsSourceForm};
use byroredux_core::ecs::{EntityId, Transform, World};
use byroredux_core::form_id::FormIdPool;
use byroredux_core::math::Vec3;
use byroredux_physics::world::CharacterSweepHit;
use byroredux_physics::{
    ActorColliderOwner, CharacterController, CharacterMoveParams, CharacterMoveResult,
    PhysicsRayHit, PhysicsWorld,
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{InputAction, InputState, clear_debug_input, debug_action};
use crate::commands::motion_trace::PlayerMotionTrace;
use crate::systems::{PlayerEntity, PlayerMode};

const MAX_TICKS: usize = 10_000;
const MAX_SWEEP_TRACE_TICKS: usize = 600;
const MAX_SWEEP_HITS: usize = 4;
const MAX_STARTUP_MANIFEST_BYTES: u64 = 64 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    ticks: usize,
    events: Vec<ManifestEvent>,
    #[serde(default)]
    trace_sweeps: bool,
    seeds: Option<ReplaySeeds>,
    #[serde(default)]
    cell_transitions: VecDeque<CellTransition>,
    #[serde(default)]
    streaming: VecDeque<StreamingStep>,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CellTransition {
    pub(crate) tick: u64,
    pub(crate) destination_ref: NonZeroU32,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StreamingStep {
    pub(crate) tick: u64,
    pub(crate) grid: (i32, i32),
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReplaySeeds {
    story_manager: u64,
    dialogue: NonZeroU64,
}

impl Default for ReplaySeeds {
    fn default() -> Self {
        Self {
            story_manager: 1,
            dialogue: NonZeroU64::MIN,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ManifestEvent {
    tick: usize,
    held: Option<Vec<String>>,
    look_degrees: Option<[f32; 2]>,
}

struct TickEvent {
    tick: usize,
    held: Option<u32>,
    look: Option<[f32; 2]>,
}

struct ReplayPlan {
    ticks: usize,
    events: Vec<TickEvent>,
    trace_sweeps: bool,
    seeds: Option<ReplaySeeds>,
    cell_transitions: VecDeque<CellTransition>,
    streaming: VecDeque<StreamingStep>,
}

fn validate_schedule(
    ticks: impl Iterator<Item = u64>,
    limit: usize,
    name: &str,
) -> Result<(), String> {
    let mut previous = None;
    for tick in ticks {
        if tick >= limit as u64 || previous.is_some_and(|previous| previous >= tick) {
            return Err(format!(
                "{name} ticks must be strictly increasing and smaller than ticks"
            ));
        }
        previous = Some(tick);
    }
    Ok(())
}

fn movement_mask(names: Vec<String>) -> Result<u32, String> {
    names.into_iter().try_fold(0, |mask, name| {
        let action = debug_action(&name)
            .filter(|action| {
                matches!(
                    action,
                    InputAction::MoveForward
                        | InputAction::MoveBackward
                        | InputAction::StrafeLeft
                        | InputAction::StrafeRight
                        | InputAction::Jump
                        | InputAction::Sprint
                        | InputAction::Sneak
                )
            })
            .ok_or_else(|| format!("unsupported movement replay action `{name}`"))?;
        Ok(mask | action.bit())
    })
}

impl Manifest {
    fn parse(contents: &str) -> Result<ReplayPlan, String> {
        let manifest: Self = serde_json::from_str(contents).map_err(|error| error.to_string())?;
        if manifest.version != 1 || !(1..=MAX_TICKS).contains(&manifest.ticks) {
            return Err(format!("expected version 1 and ticks in 1..={MAX_TICKS}"));
        }
        if manifest.trace_sweeps && manifest.ticks > MAX_SWEEP_TRACE_TICKS {
            return Err(format!(
                "sweep traces support at most {MAX_SWEEP_TRACE_TICKS} ticks"
            ));
        }
        validate_schedule(
            manifest
                .cell_transitions
                .iter()
                .map(|transition| transition.tick),
            manifest.ticks,
            "cell transition",
        )?;
        validate_schedule(
            manifest.streaming.iter().map(|step| step.tick),
            manifest.ticks,
            "streaming",
        )?;
        if manifest
            .events
            .first()
            .is_none_or(|event| event.tick != 0 || event.look_degrees.is_none())
        {
            return Err("tick 0 must provide the initial look_degrees".into());
        }
        let mut events: Vec<TickEvent> = Vec::with_capacity(manifest.events.len());
        for event in manifest.events {
            if event.tick >= manifest.ticks
                || events.last().is_some_and(|last| last.tick >= event.tick)
            {
                return Err(
                    "event ticks must be strictly increasing and smaller than ticks".into(),
                );
            }
            if event.look_degrees.is_none() && event.held.is_none() {
                return Err(format!(
                    "tick {} must provide held or look_degrees",
                    event.tick
                ));
            }
            let look = match event.look_degrees {
                Some([yaw, pitch]) if yaw.is_finite() && (-89.0..=89.0).contains(&pitch) => {
                    Some([yaw.to_radians(), pitch.to_radians()])
                }
                Some(_) => {
                    return Err("look requires finite yaw and pitch in -89..=89 degrees".into());
                }
                None => None,
            };
            events.push(TickEvent {
                tick: event.tick,
                held: event.held.map(movement_mask).transpose()?,
                look,
            });
        }
        Ok(ReplayPlan {
            ticks: manifest.ticks,
            events,
            trace_sweeps: manifest.trace_sweeps,
            seeds: manifest.seeds,
            cell_transitions: manifest.cell_transitions,
            streaming: manifest.streaming,
        })
    }
}

pub(crate) struct StartupReplay {
    plan: Option<ReplayPlan>,
    cell_transitions: VecDeque<CellTransition>,
    applied_transitions: Vec<AppliedCellTransition>,
    streaming: VecDeque<StreamingStep>,
    applied_streaming: Vec<AppliedStreamingStep>,
    seeds: ReplaySeeds,
    render_hz: u64,
    frames: u64,
    outcome: Option<Result<(), String>>,
}

#[derive(Serialize)]
struct AppliedCellTransition {
    #[serde(flatten)]
    transition: CellTransition,
    #[serde(flatten)]
    destination: ReplayDestination,
}

#[derive(Serialize)]
#[serde(untagged)]
pub(crate) enum ReplayDestination {
    Interior {
        cell: String,
    },
    Exterior {
        worldspace: String,
        grid: (i32, i32),
        resident_cells: Vec<(i32, i32)>,
    },
}

#[derive(Serialize)]
struct AppliedStreamingStep {
    #[serde(flatten)]
    step: StreamingStep,
    resident_cells: Vec<(i32, i32)>,
}

impl StartupReplay {
    pub(crate) fn from_args(args: &[String]) -> Result<Option<Self>, String> {
        use crate::cli_args::parse_string_arg;
        let requested = |flag| args.iter().any(|arg| arg.split('=').next() == Some(flag));
        let has_manifest = requested("--replay-manifest");
        let has_rate = requested("--replay-render-hz");
        if !has_manifest {
            return if has_rate {
                Err("--replay-render-hz requires --replay-manifest".into())
            } else {
                Ok(None)
            };
        }
        let path = parse_string_arg(args, "--replay-manifest")
            .filter(|path| !path.starts_with("--"))
            .ok_or("--replay-manifest requires a JSON file path")?;
        let valid_location = |flag| {
            parse_string_arg(args, flag)
                .is_some_and(|value| !value.is_empty() && !value.starts_with("--"))
        };
        let exterior = requested("--grid");
        if requested("--cell") == exterior
            || !valid_location(if exterior { "--grid" } else { "--cell" })
            || requested("--cmd")
            || requested("--fly")
        {
            return Err("startup replay requires one --cell or --grid in Character mode".into());
        }
        if exterior
            && !parse_string_arg(args, "--grid").is_some_and(|grid| {
                grid.split_once(',').is_some_and(|(x, y)| {
                    x.trim().parse::<i32>().is_ok() && y.trim().parse::<i32>().is_ok()
                })
            })
        {
            return Err("startup replay requires integer --grid coordinates in x,y form".into());
        }
        if requested("--load") {
            return Err("startup replay needs a fresh scene and cannot use --load".into());
        }
        if args.iter().any(|arg| arg.starts_with("--bench-")) {
            return Err(
                "startup replay supplies its own clock and cannot use --bench-* options".into(),
            );
        }
        let render_hz = if has_rate {
            parse_string_arg(args, "--replay-render-hz")
                .and_then(|value| value.parse().ok())
                .filter(|rate| (12..=240).contains(rate))
                .ok_or("--replay-render-hz requires an integer in 12..=240")?
        } else {
            60
        };
        let mut manifest = String::new();
        File::open(&path)
            .and_then(|file| {
                file.take(MAX_STARTUP_MANIFEST_BYTES + 1)
                    .read_to_string(&mut manifest)
            })
            .map_err(|error| format!("cannot read replay manifest {path}: {error}"))?;
        if manifest.len() as u64 > MAX_STARTUP_MANIFEST_BYTES {
            return Err("startup replay manifest exceeds 64 KiB".into());
        }
        let plan = Manifest::parse(&manifest)
            .map_err(|error| format!("invalid replay manifest {path}: {error}"))?;
        Ok(Some(Self::new(plan, render_hz)))
    }

    fn new(mut plan: ReplayPlan, render_hz: u64) -> Self {
        Self {
            seeds: plan.seeds.unwrap_or_default(),
            cell_transitions: std::mem::take(&mut plan.cell_transitions),
            streaming: std::mem::take(&mut plan.streaming),
            plan: Some(plan),
            applied_transitions: Vec::new(),
            applied_streaming: Vec::new(),
            render_hz,
            frames: 0,
            outcome: None,
        }
    }

    pub(crate) fn install_seeds(&self, world: &mut World) {
        world.insert_resource(byroredux_scripting::StoryManagerRng {
            state: self.seeds.story_manager,
        });
        world.insert_resource(byroredux_scripting::DialogueRandomState(
            self.seeds.dialogue.get(),
        ));
    }

    pub(crate) fn next_frame_elapsed(&mut self) -> Duration {
        let previous = self.frames * 1_000_000_000 / self.render_hz;
        self.frames += 1;
        let current = self.frames * 1_000_000_000 / self.render_hz;
        Duration::from_nanos(current - previous)
    }

    pub(crate) fn arm(&mut self, world: &World) -> bool {
        if let Some(plan) = self.plan.take()
            && let Err(error) = start_plan(world, plan)
        {
            self.outcome = Some(Err(error));
            return false;
        }
        true
    }

    pub(crate) fn cell_transition_at(&mut self, tick: u64) -> Option<CellTransition> {
        self.cell_transitions
            .pop_front_if(|transition| transition.tick == tick)
    }

    pub(crate) fn record_cell_transition(
        &mut self,
        transition: CellTransition,
        destination: ReplayDestination,
    ) {
        self.applied_transitions.push(AppliedCellTransition {
            transition,
            destination,
        });
    }

    pub(crate) fn streaming_step_at(&mut self, tick: u64) -> Option<StreamingStep> {
        self.streaming.pop_front_if(|step| step.tick == tick)
    }

    pub(crate) fn record_streaming_step(
        &mut self,
        step: StreamingStep,
        resident_cells: Vec<(i32, i32)>,
    ) {
        self.applied_streaming.push(AppliedStreamingStep {
            step,
            resident_cells,
        });
    }

    pub(crate) fn interrupt(&mut self, world: &World, reason: &'static str) {
        if self.plan.is_some() {
            self.outcome = Some(Err(reason.into()));
        }
        interrupt(world, reason);
    }

    pub(crate) fn report_if_finished(&mut self, world: &World) -> bool {
        let mut report = if let Some(Err(reason)) = &self.outcome {
            json!({ "version": 1, "status": "interrupted", "completed_ticks": 0,
                "dropped_ticks": 0, "interruption": reason })
        } else {
            let input = world.try_resource::<InputState>();
            let Some(replay) = input
                .as_ref()
                .and_then(|input| input.fixed_actions.as_ref())
                .and_then(|actions| actions.replay.as_ref())
                .filter(|replay| self.plan.is_none() && !replay.is_running())
            else {
                return false;
            };
            self.outcome = Some(replay.interruption.as_ref().map_or_else(
                || {
                    if replay.dropped_ticks == 0 {
                        Ok(())
                    } else {
                        Err("startup replay dropped ticks".into())
                    }
                },
                |reason| Err(reason.clone()),
            ));
            replay.report(true)
        };
        if report["status"] == "interrupted" {
            use byroredux_core::ecs::resources::MenuRegistry;
            if let Some(registry) = world.try_resource::<MenuRegistry>()
                && let Some(owner) = registry.input_owner()
            {
                report["input_owner"] = json!(owner.name);
            }
        }
        report["startup"] = json!({
            "render_hz": self.render_hz,
            "render_frames": self.frames,
            "seeds": self.seeds,
            "cell_transitions": self.applied_transitions,
            "streaming": self.applied_streaming,
        });
        println!("input.replay: {report}");
        true
    }

    pub(crate) fn outcome(&self) -> Result<(), String> {
        self.outcome
            .clone()
            .unwrap_or_else(|| Err("startup replay exited before its report".into()))
    }
}

pub(crate) struct PlayerSweep {
    requested: Vec3,
    result: CharacterMoveResult,
    hit_count: usize,
    hits: Vec<CharacterSweepHit>,
}

pub(crate) fn observes_sweep(input: &InputState) -> bool {
    input
        .fixed_actions
        .as_ref()
        .and_then(|actions| actions.replay.as_ref())
        .is_some_and(|replay| replay.prepared && replay.sweeps.is_some())
}

pub(crate) fn move_player(
    physics: &PhysicsWorld,
    params: CharacterMoveParams,
    observe: bool,
) -> (CharacterMoveResult, Option<PlayerSweep>) {
    if !observe {
        return (physics.move_character(params), None);
    }
    let mut hits = Vec::new();
    let mut hit_count = 0;
    let result = physics.move_character_observing(params, |hit| {
        hit_count += 1;
        if hits.len() < MAX_SWEEP_HITS {
            hits.push(hit);
        }
    });
    (
        result,
        Some(PlayerSweep {
            requested: params.desired_translation,
            result,
            hit_count,
            hits,
        }),
    )
}

#[derive(Serialize)]
struct SweepHitSample {
    collider_handle: (u32, u32),
    shape: &'static str,
    actor_bone: bool,
    dynamic: bool,
    source_form: Option<String>,
    collider_position_bits: [u32; 3],
    collider_rotation_bits: [u32; 4],
    normal_bits: [u32; 3],
    distance_bits: u32,
}

impl SweepHitSample {
    fn read(world: &World, hit: CharacterSweepHit) -> Self {
        // Sweep hits and rays report the same parent rigid-body identity.
        let entity = crate::interaction::ray_hit_entity(
            world,
            &PhysicsRayHit {
                body: hit.body,
                distance: hit.distance,
            },
        );
        let form = entity.and_then(|entity| {
            let actor = world.get::<ActorColliderOwner>(entity).map(|owner| owner.0);
            actor
                .and_then(|actor| world.get::<FormIdComponent>(actor).map(|form| form.0))
                .or_else(|| world.get::<PhysicsSourceForm>(entity).map(|form| form.0))
                .or_else(|| world.get::<FormIdComponent>(entity).map(|form| form.0))
        });
        let source_form = form.and_then(|form| {
            let pool = world.try_resource::<FormIdPool>()?;
            let pair = pool.resolve(form)?;
            Some(format!("{:032x}:{:08x}", pair.plugin.0, pair.local.0))
        });
        Self {
            collider_handle: hit.collider,
            shape: hit.shape,
            actor_bone: hit.actor_bone,
            dynamic: hit.dynamic,
            source_form,
            collider_position_bits: hit.collider_position.to_array().map(f32::to_bits),
            collider_rotation_bits: hit.collider_rotation.to_array().map(f32::to_bits),
            normal_bits: hit.normal.to_array().map(f32::to_bits),
            distance_bits: hit.distance.to_bits(),
        }
    }
}

#[derive(Serialize)]
struct SweepSample {
    requested_bits: [u32; 3],
    corrected_bits: [u32; 3],
    sweep_grounded: bool,
    hit_count: usize,
    hits: Vec<SweepHitSample>,
}

impl SweepSample {
    fn read(world: &World, sweep: PlayerSweep) -> Self {
        Self {
            requested_bits: sweep.requested.to_array().map(f32::to_bits),
            corrected_bits: sweep.result.translation.to_array().map(f32::to_bits),
            sweep_grounded: sweep.result.grounded,
            hit_count: sweep.hit_count,
            hits: sweep
                .hits
                .into_iter()
                .map(|hit| SweepHitSample::read(world, hit))
                .collect(),
        }
    }
}

/// Report float bits so traces can be compared without decimal round trips.
#[derive(Serialize)]
struct CapsuleSample {
    position_bits: [u32; 3],
    rotation_bits: [u32; 4],
    vertical_velocity_bits: u32,
    grounded: bool,
}

fn capsule(world: &World) -> Option<(EntityId, CapsuleSample)> {
    if !world
        .try_resource::<PlayerMode>()
        .is_some_and(|mode| *mode == PlayerMode::Character)
    {
        return None;
    }
    let player = PlayerEntity::get(world)?;
    // Lock order: CharacterController before Transform, as `character_controller_system` takes them.
    let controller = world.get::<CharacterController>(player)?;
    let transform = world.get::<Transform>(player)?;
    Some((
        player,
        CapsuleSample {
            position_bits: transform.translation.to_array().map(f32::to_bits),
            rotation_bits: transform.rotation.to_array().map(f32::to_bits),
            vertical_velocity_bits: controller.vertical_velocity.to_bits(),
            grounded: controller.is_grounded,
        },
    ))
}

pub(super) struct TickReplay {
    player: EntityId,
    initial_capsule: Option<CapsuleSample>,
    ticks: usize,
    events: Vec<TickEvent>,
    next_event: usize,
    held: u32,
    look: [f32; 2],
    prepared: bool,
    samples: Vec<CapsuleSample>,
    sweeps: Option<Vec<Option<SweepSample>>>,
    dropped_ticks: u64,
    interruption: Option<String>,
}

impl TickReplay {
    pub(super) fn is_running(&self) -> bool {
        self.interruption.is_none() && self.samples.len() < self.ticks
    }

    pub(super) fn prepared_actions(&self) -> Option<u32> {
        self.prepared.then_some(self.held)
    }

    pub(super) fn is_first_tick(&self) -> bool {
        self.samples.is_empty()
    }

    pub(super) fn begin_tick(&mut self, world: &World) -> Option<[f32; 2]> {
        if !self.is_running() {
            return None;
        }
        if PlayerEntity::get(world) != Some(self.player)
            || !world
                .try_resource::<PlayerMode>()
                .is_some_and(|mode| *mode == PlayerMode::Character)
        {
            self.interrupt("player capsule changed");
            return None;
        }
        if self.initial_capsule.is_none() {
            self.initial_capsule = capsule(world).map(|(_, sample)| sample);
            if self.initial_capsule.is_none() {
                self.interrupt("player capsule changed");
                return None;
            }
        }
        if let Some(event) = self
            .events
            .get(self.next_event)
            .filter(|event| event.tick == self.samples.len())
        {
            self.held = event.held.unwrap_or(self.held);
            self.look = event.look.unwrap_or(self.look);
            self.next_event += 1;
        }
        self.prepared = true;
        Some(self.look)
    }

    pub(super) fn interrupt(&mut self, reason: &str) {
        if self.is_running() {
            self.interruption = Some(reason.into());
            self.prepared = false;
        }
    }

    fn report(&self, include_samples: bool) -> serde_json::Value {
        let status = match (self.is_running(), self.interruption.as_ref()) {
            (_, Some(_)) => "interrupted",
            (true, None) => "running",
            (false, None) => "complete",
        };
        let mut report = json!({
            "version": 1,
            "status": status,
            "ticks": self.ticks,
            "completed_ticks": self.samples.len(),
            "dropped_ticks": self.dropped_ticks,
            "interruption": self.interruption,
        });
        if include_samples {
            report["initial_capsule"] = json!(self.initial_capsule);
            report["capsule_after_tick"] = json!(self.samples);
            if let Some(sweeps) = &self.sweeps {
                report["sweep_after_tick"] = json!(sweeps);
            }
        }
        report
    }
}

pub(crate) fn is_running(world: &World) -> bool {
    let Some(input) = world.try_resource::<InputState>() else {
        return false;
    };
    input
        .fixed_actions
        .as_ref()
        .and_then(|actions| actions.replay.as_ref())
        .is_some_and(TickReplay::is_running)
}

pub(crate) fn finish_tick(world: &World) {
    let observing = world
        .try_resource::<InputState>()
        .is_some_and(|input| observes_sweep(&input));
    let sweep = if observing {
        let sweep = world
            .try_resource_mut::<PlayerMotionTrace>()
            .and_then(|mut trace| trace.replay_sweep.take());
        sweep.map(|sweep| SweepSample::read(world, sweep))
    } else {
        None
    };
    let mut input = world.resource_mut::<InputState>();
    let Some(replay) = input
        .fixed_actions
        .as_mut()
        .and_then(|actions| actions.replay.as_mut())
        .filter(|replay| replay.prepared)
    else {
        return;
    };
    replay.prepared = false;
    if let Some((_, sample)) = capsule(world).filter(|(player, _)| *player == replay.player) {
        replay.samples.push(sample);
        if let Some(sweeps) = &mut replay.sweeps {
            sweeps.push(sweep);
        }
    } else {
        replay.interrupt("player capsule changed");
    }
    if !replay.is_running() {
        input.clear_held();
    }
}

pub(crate) fn interrupt(world: &World, reason: &str) {
    let Some(mut input) = world.try_resource_mut::<InputState>() else {
        return;
    };
    if let Some(replay) = input
        .fixed_actions
        .as_mut()
        .and_then(|actions| actions.replay.as_mut())
        && replay.is_running()
    {
        replay.interrupt(reason);
        input.clear_held();
    }
}

pub(crate) fn record_dropped_ticks(world: &World, count: u64) {
    let mut input = world.resource_mut::<InputState>();
    if let Some(replay) = input
        .fixed_actions
        .as_mut()
        .and_then(|actions| actions.replay.as_mut())
        && replay.is_running()
    {
        replay.dropped_ticks = replay.dropped_ticks.saturating_add(count);
    }
}

fn start(world: &World, manifest: &str) -> Result<serde_json::Value, String> {
    let plan = Manifest::parse(manifest)?;
    if plan.seeds.is_some() {
        return Err("replay seeds require --replay-manifest at engine startup".into());
    }
    if !plan.cell_transitions.is_empty() {
        return Err("cell transitions require --replay-manifest at engine startup".into());
    }
    if !plan.streaming.is_empty() {
        return Err("streaming requires --replay-manifest at engine startup".into());
    }
    start_plan(world, plan)
}

fn start_plan(world: &World, plan: ReplayPlan) -> Result<serde_json::Value, String> {
    let ReplayPlan {
        ticks,
        events,
        trace_sweeps,
        ..
    } = plan;
    if trace_sweeps && world.try_resource::<PlayerMotionTrace>().is_none() {
        return Err("player sweep tracing is unavailable".into());
    }
    let (player, _) = capsule(world).ok_or("a loaded character capsule is required")?;
    let mut input = world
        .try_resource_mut::<InputState>()
        .ok_or("gameplay input is unavailable")?;
    let actions = input
        .fixed_actions
        .as_ref()
        .ok_or("requires BYROREDUX_FIXED_SIMULATION=1")?;
    if actions.replay.as_ref().is_some_and(TickReplay::is_running) {
        return Err("a replay is running. Use input.replay cancel first".into());
    }
    input.clear_held();
    let replay = TickReplay {
        player,
        initial_capsule: None,
        ticks,
        events,
        next_event: 0,
        held: 0,
        look: [0.0; 2],
        prepared: false,
        samples: Vec::with_capacity(ticks),
        sweeps: trace_sweeps.then(|| Vec::with_capacity(ticks)),
        dropped_ticks: 0,
        interruption: None,
    };
    let response = replay.report(false);
    input
        .fixed_actions
        .as_mut()
        .expect("fixed input was checked")
        .replay = Some(replay);
    drop(input);
    if trace_sweeps && let Some(mut trace) = world.try_resource_mut::<PlayerMotionTrace>() {
        trace.replay_sweep = None;
    }
    clear_debug_input(world);
    Ok(response)
}

pub(crate) struct InputReplayCommand;

impl ConsoleCommand for InputReplayCommand {
    fn name(&self) -> &str {
        "input.replay"
    }

    fn description(&self) -> &str {
        "Run a movement manifest by tick, check its status, or read its capsule report"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let args = args.trim();
        if !matches!(args, "" | "report" | "cancel") {
            return match start(world, args) {
                Ok(response) => CommandOutput::line(response.to_string()),
                Err(error) => CommandOutput::error(error),
            };
        }
        if args == "cancel" {
            interrupt(world, "cancelled");
        }
        let input = world.try_resource::<InputState>();
        let replay = input
            .as_ref()
            .and_then(|input| input.fixed_actions.as_ref())
            .and_then(|actions| actions.replay.as_ref());
        let response = replay.map_or_else(
            || json!({"status": "idle"}),
            |replay| replay.report(args == "report"),
        );
        CommandOutput::line(response.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_replay_seeds_the_scene_and_uses_an_exact_render_schedule() {
        let manifest = r#"{
            "version":1,"ticks":60,"seeds":{"story_manager":41,"dialogue":73},
            "events":[{"tick":0,"look_degrees":[0,0]}]
        }"#;
        let mut world = World::new();
        for rate in [30, 60, 144] {
            let mut startup = StartupReplay::new(Manifest::parse(manifest).unwrap(), rate);
            startup.install_seeds(&mut world);
            world.init_resource::<byroredux_scripting::StoryManagerRng>();
            world.init_resource::<byroredux_scripting::DialogueRandomState>();
            assert_eq!(
                world
                    .resource::<byroredux_scripting::StoryManagerRng>()
                    .state,
                41
            );
            assert_eq!(
                world
                    .resource::<byroredux_scripting::DialogueRandomState>()
                    .0,
                73
            );
            assert_eq!(
                (0..rate)
                    .map(|_| startup.next_frame_elapsed())
                    .sum::<Duration>(),
                Duration::from_secs(1)
            );
        }
        assert_eq!(
            start(&world, manifest).unwrap_err(),
            "replay seeds require --replay-manifest at engine startup"
        );
    }

    #[test]
    fn startup_replay_rejects_a_disabled_clock_and_an_invalid_rate() {
        let parse = |args: &[&str]| {
            StartupReplay::from_args(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        };
        assert!(parse(&["--replay-render-hz", "60"]).is_err());
        assert_eq!(
            parse(&["--grid", "bad,0", "--replay-manifest", "missing.json"])
                .err()
                .as_deref(),
            Some("startup replay requires integer --grid coordinates in x,y form")
        );
        assert!(
            parse(&[
                "--grid",
                "5,13",
                "--cell",
                "fixture",
                "--replay-manifest",
                "missing.json"
            ])
            .err()
            .is_some_and(|error| error.contains("one --cell or --grid"))
        );
        assert_eq!(
            parse(&[
                "--cell",
                "fixture",
                "--replay-manifest",
                "missing.json",
                "--load",
                "3"
            ])
            .err()
            .as_deref(),
            Some("startup replay needs a fresh scene and cannot use --load")
        );
        assert!(
            parse(&[
                "--cell",
                "fixture",
                "--replay-manifest",
                "missing.json",
                "--bench-hold"
            ])
            .is_err()
        );
        assert!(
            parse(&[
                "--cell",
                "fixture",
                "--replay-manifest",
                "missing.json",
                "--replay-render-hz",
                "8"
            ])
            .is_err()
        );
    }

    #[test]
    fn startup_replay_takes_cell_transitions_once_before_their_tick() {
        let manifest = r#"{
            "version":1,"ticks":6,"events":[{"tick":0,"look_degrees":[0,0]}],
            "cell_transitions":[{"tick":1,"destination_ref":123},{"tick":5,"destination_ref":456}]
        }"#;
        for rate in [30, 144] {
            let mut replay = StartupReplay::new(Manifest::parse(manifest).unwrap(), rate);
            assert!(replay.cell_transition_at(0).is_none());
            assert_eq!(
                replay.cell_transition_at(1).unwrap().destination_ref.get(),
                123
            );
            assert!(replay.cell_transition_at(1).is_none());
            assert!(replay.cell_transition_at(4).is_none());
            assert_eq!(
                replay.cell_transition_at(5).unwrap().destination_ref.get(),
                456
            );
        }
        assert_eq!(
            start(&World::new(), manifest).unwrap_err(),
            "cell transitions require --replay-manifest at engine startup"
        );
    }

    #[test]
    fn startup_replay_can_stream_the_destination_on_the_arrival_tick() {
        let manifest = r#"{
            "version":1,"ticks":6,"events":[{"tick":0,"look_degrees":[0,0]}],
            "cell_transitions":[{"tick":3,"destination_ref":123}],
            "streaming":[{"tick":3,"grid":[-17,0]}]
        }"#;
        let mut replay = StartupReplay::new(Manifest::parse(manifest).unwrap(), 144);
        let transition = replay.cell_transition_at(3).unwrap();
        replay.record_cell_transition(
            transition,
            ReplayDestination::Exterior {
                worldspace: "wastelandnv".into(),
                grid: (-17, 0),
                resident_cells: vec![(-17, 0)],
            },
        );
        assert_eq!(replay.streaming_step_at(3).unwrap().grid, (-17, 0));
        assert_eq!(
            serde_json::to_value(&replay.applied_transitions).unwrap(),
            json!([{
                "tick": 3, "destination_ref": 123, "worldspace": "wastelandnv",
                "grid": [-17, 0], "resident_cells": [[-17, 0]],
            }]),
        );
    }

    #[test]
    fn startup_replay_takes_scheduled_streaming_steps_at_their_tick() {
        let manifest = r#"{
            "version":1,"ticks":6,"events":[{"tick":0,"look_degrees":[0,0]}],
            "streaming":[{"tick":1,"grid":[-17,0]},{"tick":5,"grid":[-18,0]}]
        }"#;
        let mut replay = StartupReplay::new(Manifest::parse(manifest).unwrap(), 144);
        assert!(replay.streaming_step_at(0).is_none());
        assert_eq!(replay.streaming_step_at(1).unwrap().grid, (-17, 0));
        assert!(replay.streaming_step_at(1).is_none());
        assert_eq!(replay.streaming_step_at(5).unwrap().grid, (-18, 0));
        assert_eq!(
            start(&World::new(), manifest).unwrap_err(),
            "streaming requires --replay-manifest at engine startup"
        );
    }

    #[test]
    fn manifest_rejects_ambiguous_ticks_and_features_the_engine_cannot_replay_yet() {
        for manifest in [
            r#"{"version":1,"ticks":3,"events":[{"tick":0,"look_degrees":[0,0]},{"tick":0,"held":[]}]}"#,
            r#"{"version":1,"ticks":1,"events":[{"tick":0,"held":["forward"]}]}"#,
            r#"{"version":1,"ticks":1,"events":[{"tick":0,"look_degrees":[0,0],"held":["activate"]}]}"#,
            r#"{"version":1,"ticks":1,"events":[{"tick":0,"look_degrees":[0,0]}],"seeds":{}}"#,
            r#"{"version":1,"ticks":601,"trace_sweeps":true,"events":[{"tick":0,"look_degrees":[0,0]}]}"#,
            r#"{"version":1,"ticks":2,"events":[{"tick":0,"look_degrees":[0,0]}],"cell_transitions":[{"tick":2,"destination_ref":1}]}"#,
            r#"{"version":1,"ticks":2,"events":[{"tick":0,"look_degrees":[0,0]}],"cell_transitions":[{"tick":0,"destination_ref":0}]}"#,
            r#"{"version":1,"ticks":2,"events":[{"tick":0,"look_degrees":[0,0]}],"cell_transitions":[{"tick":1,"destination_ref":1},{"tick":1,"destination_ref":2}]}"#,
            r#"{"version":1,"ticks":2,"events":[{"tick":0,"look_degrees":[0,0]}],"streaming":[{"tick":2,"grid":[1,2]}]}"#,
            r#"{"version":1,"ticks":2,"events":[{"tick":0,"look_degrees":[0,0]}],"streaming":[{"tick":1,"grid":[1,2]},{"tick":0,"grid":[2,3]}]}"#,
        ] {
            assert!(Manifest::parse(manifest).is_err(), "accepted {manifest}");
        }
    }

    #[test]
    fn replay_report_captures_the_wall_hit_during_the_player_tick() {
        let mut world = super::super::tests::input_world();
        world.resource_mut::<InputState>().fixed_actions = Some(Default::default());
        world.insert_resource(PlayerMotionTrace::default());
        let player = world.spawn();
        let controller = CharacterController {
            is_grounded: true,
            ..CharacterController::HUMAN
        };
        let position = Vec3::Y * (controller.half_height + controller.radius + 4.0);
        world.insert(player, Transform::from_translation(position));
        world.insert(player, controller);
        world.insert_resource(PlayerMode::Character);
        world.insert_resource(PlayerEntity(Some(player)));
        let mut physics = PhysicsWorld::new();
        physics.spawn_fixed_cuboid(Vec3::new(100.0, 20.0, 100.0), Vec3::Y * -20.0);
        physics.spawn_fixed_cuboid(
            Vec3::new(100.0, 100.0, 2.0),
            position - Vec3::Z * (controller.radius + 4.0 + 2.25),
        );
        physics.step(crate::fixed_simulation::STEP_SECONDS);
        world.insert_resource(physics);
        start(&world, r#"{"version":1,"ticks":1,"trace_sweeps":true,"events":[{"tick":0,"look_degrees":[0,0],"held":["forward"]}]}"#).unwrap();
        super::super::advance_fixed_actions(&world);
        // #8041 — the snapshot is its own Early system now, not the controller's first line.
        super::super::refresh_action_state(&world);
        crate::systems::player_controller_system(&world, crate::fixed_simulation::STEP_SECONDS);
        finish_tick(&world);
        let report = InputReplayCommand.execute(&world, "report");
        let report: serde_json::Value = serde_json::from_str(&report.lines[0]).unwrap();
        assert_eq!(report["status"], "complete");
        let sweep = &report["sweep_after_tick"][0];
        let hit = &sweep["hits"][0];
        assert_eq!(hit["shape"], "Cuboid");
        assert_eq!(hit["actor_bone"], false);
        assert_eq!(hit["dynamic"], false);
        let request = f32::from_bits(sweep["requested_bits"][2].as_u64().unwrap() as u32);
        let correction = f32::from_bits(sweep["corrected_bits"][2].as_u64().unwrap() as u32);
        assert!(request < correction && correction < 0.0);
    }

    #[test]
    fn interrupted_replay_retains_dropped_ticks_and_releases_input() {
        let mut world = super::super::tests::input_world();
        world.resource_mut::<InputState>().fixed_actions = Some(Default::default());
        let player = world.spawn();
        world.insert(player, Transform::IDENTITY);
        world.insert(player, CharacterController::HUMAN);
        world.insert_resource(PlayerMode::Character);
        world.insert_resource(PlayerEntity(Some(player)));
        let manifest = r#"{"version":1,"ticks":2,"events":[{"tick":0,"look_degrees":[0,0],"held":["forward"]}]}"#;
        start(&world, manifest).unwrap();
        assert!(start(&world, manifest).is_err());
        record_dropped_ticks(&world, 3);
        super::super::advance_fixed_actions(&world);
        super::super::refresh_action_state(&world);
        finish_tick(&world);
        interrupt(&world, "world time stopped");
        super::super::advance_fixed_actions(&world);
        super::super::refresh_action_state(&world);
        finish_tick(&world);
        let actions = world.resource::<super::super::ActionState>();
        assert!(actions.was_released(InputAction::MoveForward));
        let report = InputReplayCommand.execute(&world, "report");
        let report: serde_json::Value = serde_json::from_str(&report.lines[0]).unwrap();
        assert_eq!(report["status"], "interrupted");
        assert_eq!(report["dropped_ticks"], 3);
        assert_eq!(report["completed_ticks"], 1);
        assert_eq!(report["capsule_after_tick"].as_array().unwrap().len(), 1);
    }
}
