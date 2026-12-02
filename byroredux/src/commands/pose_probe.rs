//! Fixed-duration frames for paired measurements of the presented player pose.

use std::collections::BTreeMap;

use byroredux_core::animation::{AnimationPlayer, AnimationStack};
use byroredux_core::ecs::{EntityId, GlobalTransform, SkinnedMesh, World};
use byroredux_renderer::DrawCommand;
use serde::Serialize;

use super::motion_trace::PlayerMotionTrace;
use crate::input_actions::SIMULATED_INPUT_STEP_SECONDS as FRAME_SECONDS;

pub(super) const MAX_POSE_FRAMES: u32 = 24;

#[derive(Serialize)]
pub(super) struct PoseProbe {
    action: String,
    requested_frames: u32,
    frame_seconds: f32,
    poses_bu: Vec<BTreeMap<EntityId, [f32; 3]>>,
    status: &'static str,
    error: Option<String>,
    #[serde(skip)]
    pending: bool,
    #[serde(skip)]
    stepped: bool,
}

impl PoseProbe {
    pub(super) fn recording(&self) -> bool {
        self.status == "recording"
    }

    pub(super) fn awaiting_frame(&self) -> bool {
        self.pending
    }

    pub(super) fn new(action: &str, requested_frames: u32) -> Self {
        Self {
            action: action.into(),
            requested_frames,
            frame_seconds: FRAME_SECONDS,
            poses_bu: Vec::new(),
            status: "recording",
            error: None,
            pending: false,
            stepped: false,
        }
    }

    fn fail(&mut self, error: impl Into<String>) {
        self.status = "failed";
        self.error = Some(error.into());
        self.pending = false;
    }

    pub(super) fn controller_step(&mut self, grounded: bool, swimming: bool, moving: bool) {
        if self.pending {
            let wants_motion = !self.poses_bu.is_empty() && self.action != "idle";
            if self.stepped || !grounded || swimming || moving != wants_motion {
                self.fail("controller did not consume the expected grounded input");
            } else {
                self.stepped = true;
            }
        }
    }
}

/// Called immediately before the frame scheduler. Each trial gets one idle
/// frame to present its common starting pose, then uses one normal scheduler
/// iteration per presented sample. Ordinary frames retain their live clock.
pub(crate) fn prepare_frame(world: &World) -> Option<f32> {
    let mut trace = world.try_resource_mut::<PlayerMotionTrace>()?;
    let probe = trace.pose.as_mut().filter(|probe| probe.recording())?;
    if probe.pending {
        probe.fail("a sampled frame was not presented");
        return None;
    }
    if probe.poses_bu.is_empty() {
        let Some(player) = crate::components::PlayerEntity::get(world) else {
            probe.fail("no character player");
            return None;
        };
        if world
            .get::<crate::components::WalkAnimation>(player)
            .is_some_and(|walk| walk.walking)
            || world.get::<AnimationStack>(player).is_some()
        {
            probe.fail("begin the paired trial with the ordinary standing animation");
            return None;
        }
        if let Some(mut players) = world.query_mut::<AnimationPlayer>()
            && let Some(animation) = players.get_mut(player)
        {
            animation.local_time = 0.0;
            animation.prev_time = 0.0;
            animation.last_delta = 0.0;
            animation.reverse_direction = false;
        }
    } else if probe.poses_bu.len() == 1
        && probe.action != "idle"
        && let Err(error) = crate::interaction::queue_debug_action_hold(
            world,
            &probe.action,
            probe.requested_frames,
        )
    {
        probe.fail(error);
        return None;
    }
    probe.pending = true;
    probe.stepped = false;
    Some(FRAME_SECONDS)
}

pub(crate) fn frame_presented(world: &World, draws: &[DrawCommand], bone_world: &[[[f32; 4]; 4]]) {
    let Some(mut trace) = world.try_resource_mut::<PlayerMotionTrace>() else {
        return;
    };
    let Some(probe) = trace.pose.as_mut().filter(|probe| probe.pending) else {
        return;
    };
    if !probe.stepped {
        probe.fail("presented frame had no player controller step");
        return;
    }
    let Some(joints) = presented_joints(world, draws, bone_world) else {
        probe.fail("no resolved player joints in the raster draw");
        return;
    };
    probe.poses_bu.push(joints);
    probe.pending = false;
    if probe.poses_bu.len() > probe.requested_frames as usize {
        probe.status = "complete";
    }
}

fn presented_joints(
    world: &World,
    draws: &[DrawCommand],
    bone_world: &[[[f32; 4]; 4]],
) -> Option<BTreeMap<EntityId, [f32; 3]>> {
    let player = crate::components::PlayerEntity::get(world)?;
    let center = world.get::<GlobalTransform>(player)?.translation;
    let root = world
        .try_resource::<crate::player_body::PlayerBodyRootEntity>()?
        .0?;
    let meshes = crate::npc_spawn::loot_appearance::mesh_entities_under(world, root);
    let globals = world.query::<GlobalTransform>()?;
    let skins = world.query::<SkinnedMesh>()?;
    let mut joints = BTreeMap::new();
    for draw in draws
        .iter()
        .filter(|draw| draw.in_raster && draw.bone_offset != 0 && meshes.contains(&draw.entity_id))
    {
        let Some(skin) = skins.get(draw.entity_id) else {
            continue;
        };
        for (index, &joint) in skin
            .bones
            .iter()
            .take(byroredux_core::ecs::MAX_BONES_PER_MESH)
            .enumerate()
        {
            let Some(joint) = joint.filter(|joint| globals.get(*joint).is_some()) else {
                continue;
            };
            let column = bone_world.get(draw.bone_offset as usize + index)?[3];
            joints.insert(
                joint,
                [
                    column[0] - center.x,
                    column[1] - center.y,
                    column[2] - center.z,
                ],
            );
        }
    }
    Some(joints)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_presentation_invalidates_the_fixed_frame_trial() {
        let mut world = World::new();
        let player = world.spawn();
        world.insert_resource(crate::components::PlayerEntity(Some(player)));
        world.insert_resource(PlayerMotionTrace::default());
        assert_eq!(prepare_frame(&world), None);

        world.resource_mut::<PlayerMotionTrace>().pose = Some(PoseProbe::new("idle", 1));
        assert_eq!(prepare_frame(&world), Some(FRAME_SECONDS));
        world
            .resource_mut::<PlayerMotionTrace>()
            .pose
            .as_mut()
            .unwrap()
            .controller_step(true, false, false);
        assert_eq!(prepare_frame(&world), None);
        let trace = world.resource::<PlayerMotionTrace>();
        let probe = trace.pose.as_ref().unwrap();
        assert_eq!(
            probe.error.as_deref(),
            Some("a sampled frame was not presented")
        );
        assert!(!probe.recording());
    }
}
