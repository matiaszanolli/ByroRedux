//! Tick-indexed movement input and capsule samples for a loaded character scene.

use byroredux_core::console::{CommandOutput, ConsoleCommand};
use byroredux_core::ecs::{EntityId, Transform, World};
use byroredux_physics::CharacterController;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{InputAction, InputState, clear_debug_input, debug_action};
use crate::systems::{PlayerEntity, PlayerMode};

const MAX_TICKS: usize = 10_000;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    ticks: usize,
    events: Vec<ManifestEvent>,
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
    fn parse(contents: &str) -> Result<(usize, Vec<TickEvent>), String> {
        let manifest: Self = serde_json::from_str(contents).map_err(|error| error.to_string())?;
        if manifest.version != 1 || !(1..=MAX_TICKS).contains(&manifest.ticks) {
            return Err(format!("expected version 1 and ticks in 1..={MAX_TICKS}"));
        }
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
        Ok((manifest.ticks, events))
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
    let transform = world.get::<Transform>(player)?;
    let controller = world.get::<CharacterController>(player)?;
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
    dropped_ticks: u64,
    interruption: Option<&'static str>,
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

    pub(super) fn interrupt(&mut self, reason: &'static str) {
        if self.is_running() {
            self.interruption = Some(reason);
            self.prepared = false;
        }
    }

    fn report(&self, include_samples: bool) -> serde_json::Value {
        let status = match (self.is_running(), self.interruption) {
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
        }
        report
    }
}

pub(super) fn is_running(world: &World) -> bool {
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
    } else {
        replay.interrupt("player capsule changed");
    }
    if !replay.is_running() {
        input.clear_held();
    }
}

pub(crate) fn interrupt(world: &World, reason: &'static str) {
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
    let (ticks, events) = Manifest::parse(manifest)?;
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
    fn manifest_rejects_ambiguous_ticks_and_features_the_engine_cannot_replay_yet() {
        for manifest in [
            r#"{"version":1,"ticks":3,"events":[{"tick":0,"look_degrees":[0,0]},{"tick":0,"held":[]}]}"#,
            r#"{"version":1,"ticks":1,"events":[{"tick":0,"held":["forward"]}]}"#,
            r#"{"version":1,"ticks":1,"events":[{"tick":0,"look_degrees":[0,0],"held":["activate"]}]}"#,
            r#"{"version":1,"ticks":1,"events":[{"tick":0,"look_degrees":[0,0]}],"seeds":{}}"#,
        ] {
            assert!(Manifest::parse(manifest).is_err(), "accepted {manifest}");
        }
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
