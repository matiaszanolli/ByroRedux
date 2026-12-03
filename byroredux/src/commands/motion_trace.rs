//! Record the live player controller's requests and resolved capsule motion.

use byroredux_core::console::{CommandOutput, ConsoleCommand};
use byroredux_core::ecs::{Resource, World};
use serde::Serialize;

use super::pose_probe::{MAX_POSE_FRAMES, PoseProbe};

const MAX_STEPS: u32 = 120;
const USAGE: &str = "usage: player.motion.trace [<action> <1..120 frames>]";
const POSE_USAGE: &str =
    "usage: player.motion.trace pose <idle|right|left|forward|backward> <1..24 frames>";

#[derive(Serialize)]
pub(crate) struct CapsuleMotionStep {
    pub(crate) frame_seconds: f32,
    pub(crate) step_seconds: f32,
    pub(crate) before_bu: [f32; 3],
    pub(crate) after_bu: [f32; 3],
    pub(crate) requested_xz_bu: [f32; 2],
    pub(crate) grounded: bool,
    pub(crate) swimming: bool,
}

#[derive(Default, Serialize)]
pub(crate) struct PlayerMotionTrace {
    requested_steps: usize,
    steps: Vec<CapsuleMotionStep>,
    #[serde(skip)]
    pub(super) pose: Option<PoseProbe>,
    #[serde(skip)]
    pub(crate) replay_sweep: Option<crate::input_actions::replay::PlayerSweep>,
}

impl Resource for PlayerMotionTrace {}

impl PlayerMotionTrace {
    pub(crate) fn record(&mut self, make_step: impl FnOnce() -> CapsuleMotionStep) {
        let capture_capsule = self.steps.len() < self.requested_steps;
        let pose = self.pose.as_mut().filter(|pose| pose.awaiting_frame());
        if capture_capsule || pose.is_some() {
            let step = make_step();
            if let Some(pose) = pose {
                pose.controller_step(
                    step.grounded,
                    step.swimming,
                    step.requested_xz_bu != [0.0; 2],
                );
            }
            if capture_capsule {
                self.steps.push(step);
            }
        }
    }
}

fn pose_command(world: &World, mut words: std::str::SplitWhitespace<'_>) -> CommandOutput {
    let Some(mut trace) = world.try_resource_mut::<PlayerMotionTrace>() else {
        return CommandOutput::error("player.motion.trace: unavailable");
    };
    let Some(action) = words.next() else {
        return match serde_json::to_string(&trace.pose) {
            Ok(json) => CommandOutput::line(json),
            Err(error) => CommandOutput::error(error.to_string()),
        };
    };
    if crate::fixed_simulation::enabled() {
        return CommandOutput::error("player.motion.trace: paired pose requires the per-frame clock");
    }
    let frames = words.next().and_then(|word| word.parse::<u32>().ok());
    let Some(frames) = frames.filter(|frames| (1..=MAX_POSE_FRAMES).contains(frames)) else {
        return CommandOutput::error(POSE_USAGE);
    };
    if !matches!(action, "idle" | "right" | "left" | "forward" | "backward")
        || words.next().is_some()
    {
        return CommandOutput::error(POSE_USAGE);
    }
    if trace.pose.as_ref().is_some_and(PoseProbe::recording) {
        return CommandOutput::error("player.motion.trace: a pose trial is already recording");
    }
    trace.pose = Some(PoseProbe::new(action, frames));
    CommandOutput::line(format!(
        "player.motion.trace: queued pose {action} for {frames} frames"
    ))
}

pub(crate) struct PlayerMotionTraceCommand;

impl ConsoleCommand for PlayerMotionTraceCommand {
    fn name(&self) -> &str {
        "player.motion.trace"
    }

    fn description(&self) -> &str {
        "Trace the player capsule during a debug input hold, or read the most recent trace as JSON"
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let mut words = args.split_whitespace();
        let Some(action) = words.next() else {
            let Some(trace) = world.try_resource::<PlayerMotionTrace>() else {
                return CommandOutput::line("player.motion.trace: unavailable");
            };
            return match serde_json::to_string(&*trace) {
                Ok(json) => CommandOutput::line(json),
                Err(error) => CommandOutput::line(format!("player.motion.trace: {error}")),
            };
        };
        if action == "pose" {
            return pose_command(world, words);
        }
        let Some(frames) = words.next().and_then(|word| word.parse::<u32>().ok()) else {
            return CommandOutput::line(USAGE);
        };
        if !(1..=MAX_STEPS).contains(&frames) || words.next().is_some() {
            return CommandOutput::line(USAGE);
        }

        let Some(mut trace) = world.try_resource_mut::<PlayerMotionTrace>() else {
            return CommandOutput::line("player.motion.trace: unavailable");
        };
        match crate::interaction::queue_debug_action_hold(world, action, frames) {
            Ok(message) => {
                let steps = frames as usize;
                trace.requested_steps = steps;
                trace.steps.clear();
                trace.steps.reserve(steps);
                CommandOutput::line(message)
            }
            Err(error) => CommandOutput::line(format!("player.motion.trace: {error}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input_actions::{ActionBindings, ActionState, InjectedKeyHold};
    use serde_json::{Value, json};

    fn make_step() -> CapsuleMotionStep {
        CapsuleMotionStep {
            frame_seconds: 0.02,
            step_seconds: 0.02,
            before_bu: [1.0, 2.0, 3.0],
            after_bu: [2.0, 2.0, 3.0],
            requested_xz_bu: [2.0, 0.0],
            grounded: true,
            swimming: false,
        }
    }

    #[test]
    fn motion_trace_arms_a_normal_binding_and_retains_only_the_requested_steps() {
        let mut world = World::new();
        world.insert_resource(crate::components::InputState::default());
        world.insert_resource(ActionBindings::default());
        world.insert_resource(ActionState::default());
        world.insert_resource(InjectedKeyHold::default());
        world.insert_resource(PlayerMotionTrace::default());

        let command = PlayerMotionTraceCommand;
        let output = command.execute(&world, "right 1");
        assert!(output.lines[0].contains("for 1 frames"));
        assert_eq!(
            crate::interaction::injected_hold_frames_remaining(&world),
            1
        );
        {
            let mut trace = world.resource_mut::<PlayerMotionTrace>();
            trace.record(make_step);
            trace.record(|| panic!("a full recording must skip further samples"));
        }

        assert_eq!(command.execute(&world, "right 121").lines[0], USAGE);
        assert!(command.execute(&world, "invalid 2").lines[0].contains("unknown"));
        let report: Value = serde_json::from_str(&command.execute(&world, "").lines[0]).unwrap();
        assert_eq!(report["requested_steps"], 1);
        assert_eq!(report["steps"].as_array().unwrap().len(), 1);
        assert_eq!(report["steps"][0]["after_bu"], json!([2.0, 2.0, 3.0]));
    }
}
