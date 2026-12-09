//! The authored VATS camera (VATS-PLAY-003): where the active shot's camera stands, what it looks at and through
//! which lens.
//!
//! From the data: the camera mesh gives an offset over time and a lens (`byroredux_nif::anim::CameraPath`); the
//! `CAMS` record gives the actor the offset is taken from, the actor looked at and the follow flags. This
//! engine's own choices, which no source states, are in `docs/engine/vats.md`: the offset's frame is the line of
//! attack, the camera is aimed at its target (the mesh's rotation is not read), and the mesh runs from its start
//! on the un-scaled clock.
//!
//! The pose goes to the renderer only ([`VatsCameraRig`]); the camera entity stays at the player's eye. It is
//! driven by the app loop after the scheduler, which also loads the meshes.

use byroredux_core::animation::{sample_float_keys, sample_translation};
use byroredux_core::ecs::{ActiveCamera, Camera, EntityId, GlobalTransform, World};
use byroredux_core::math::{Quat, Vec3};
use byroredux_core::string::StringPool;

use crate::components::{
    PlayerEntity, VatsCameraModels, VatsCameraPose, VatsCameraRig, VatsMode, VatsShot, VatsShotActor,
    VatsStagedShot, VatsState,
};

/// The skeleton node a shot treats as an actor's centre. The GECK *CameraShot* page says "the center of the actor
/// instead (Bip01)"; as posed here `Bip01`, the accumulation root, rests on the ground, so the centre is the hips:
/// `Bip01 Pelvis`, which is at hip height on the human and the creature rigs alike.
pub(crate) const CENTER_BONE: &str = "Bip01 Pelvis";
/// The node the attacker's camera hangs from when "Don't Follow Bone" is unset.
const WEAPON_BONE: &str = "Weapon";

/// The archive path of a shot's camera mesh, `None` when its record names none.
fn model_path(world: &World, shot: u32) -> Option<String> {
    let index = world.try_resource::<crate::components::LoadedCellIndex>()?;
    Some(byroredux_core::paths::canonical_mesh_key(index.0.camera_shots.get(&shot)?.model_path.as_ref()?))
}

/// A camera mesh the current attack's shots need and that has not been looked up yet.
pub(crate) fn pending_camera_model(world: &World) -> Option<String> {
    let shots: Vec<u32> = {
        let vats = world.try_resource::<VatsState>()?;
        if vats.mode != VatsMode::Playback {
            return None;
        }
        let camera = &vats.playback.as_ref()?.camera;
        camera.shots.iter().filter(|shot| shot.view.is_some()).map(|shot| shot.form_id).collect()
    };
    let paths: Vec<String> = shots.into_iter().filter_map(|shot| model_path(world, shot)).collect();
    let models = world.try_resource::<VatsCameraModels>()?;
    paths.into_iter().find(|path| !models.0.contains_key(path))
}

/// Look `path` up through `extract` and remember the answer, a miss included.
pub(crate) fn load_camera_model(world: &World, path: String, extract: impl FnOnce(&str) -> Option<Vec<u8>>) {
    let model = extract(&path)
        .and_then(|bytes| match byroredux_nif::parse_nif(&bytes) {
            Ok(scene) => {
                crate::parsed_nif_cache::note_scene_health(&path, &scene);
                Some(scene)
            }
            Err(error) => {
                log::warn!("VATS: camera '{path}' does not parse: {error}");
                None
            }
        })
        .and_then(|scene| byroredux_nif::anim::import_camera_path(&scene));
    if model.is_none() {
        log::warn!("VATS: no camera in '{path}'; its shots keep the player's view");
    }
    if let Some(mut models) = world.try_resource_mut::<VatsCameraModels>() {
        models.0.insert(path, model.map(std::sync::Arc::new));
    }
}

/// An actor's `bone` in the world, else the actor's own position.
pub(crate) fn actor_point(world: &World, actor: EntityId, bone: &str) -> Option<Vec3> {
    let node = super::combat_anim::read_skeleton_root(world, actor).and_then(|root| {
        let name = world.try_resource::<StringPool>()?.get(bone)?;
        super::animation::subtree_cache(world, Some(root))?.map.get(&root)?.get(&name).copied()
    });
    node.and_then(|node| world.get::<GlobalTransform>(node).map(|global| global.translation))
        .or_else(|| world.get::<GlobalTransform>(actor).map(|global| global.translation))
}

/// The frame a camera mesh's offset is read in: engine forward (-Z) runs level from the attacker to the target.
fn attack_frame(attacker: Vec3, target: Vec3) -> Quat {
    let line = target - attacker;
    if line.x * line.x + line.z * line.z < 1.0e-6 {
        return Quat::IDENTITY;
    }
    Quat::from_rotation_y((-line.x).atan2(-line.z))
}

/// The rotation of a level camera looking along `direction`.
fn look_along(direction: Vec3) -> Option<Quat> {
    let direction = direction.try_normalize()?;
    let yaw = (-direction.x).atan2(-direction.z);
    let pitch = direction.y.clamp(-1.0, 1.0).asin();
    Some(super::camera_look_rotation(yaw, pitch))
}

/// The shot to stage this frame and its pose; `None` leaves the player's own view: no playback, no shot, a shot
/// with no authored camera, or a camera mesh that could not be read.
fn stage(world: &World) -> Option<(VatsStagedShot, VatsCameraPose)> {
    let (key, shot, elapsed, target): ((usize, usize, u32), VatsShot, f32, EntityId) = {
        let vats = world.try_resource::<VatsState>()?;
        if vats.mode != VatsMode::Playback {
            return None;
        }
        let playback = vats.playback.as_ref()?;
        let attack = playback.attacks.get(playback.next.checked_sub(1)?)?;
        let shot = *playback.camera.active_shot()?;
        ((playback.next, playback.camera.active, shot.form_id), shot, playback.camera.elapsed, attack.entity)
    };
    let view = shot.view?;
    let path = model_path(world, shot.form_id)?;
    let model = world.try_resource::<VatsCameraModels>()?.0.get(&path)?.clone()?;
    let player = PlayerEntity::get(world)?;
    let attacker_center = actor_point(world, player, CENTER_BONE)?;
    let target_center = actor_point(world, target, CENTER_BONE)?;

    let location = match view.location {
        VatsShotActor::Attacker if view.weapon_bone => actor_point(world, player, WEAPON_BONE)?,
        VatsShotActor::Attacker => attacker_center,
        VatsShotActor::Target => target_center,
    };
    let (aimed, other) = match view.aim {
        VatsShotActor::Attacker => (attacker_center, target_center),
        VatsShotActor::Target => (target_center, attacker_center),
    };
    let focus = aimed.lerp(other, view.aim_between);

    let held = world
        .try_resource::<VatsCameraRig>()?
        .shot
        .clone()
        .filter(|held| held.key == key);
    let (anchor, frame) = match &held {
        Some(held) if !view.follow_location => (held.anchor, held.frame),
        _ => (location, attack_frame(attacker_center, target_center)),
    };
    let position = anchor + frame * sample_translation(&model.offset, elapsed)?;
    let rotation = match &held {
        Some(held) if !view.follow_aim => held.rotation,
        _ => look_along(focus - position)?,
    };

    let camera = world.try_resource::<ActiveCamera>()?.0;
    let aspect = world.get::<Camera>(camera)?.aspect.max(1.0e-3);
    // The authored half-width is kept; the height follows the viewport.
    let fov_y = 2.0 * (sample_float_keys(&model.half_width, elapsed) / aspect).atan();
    let model = path.rsplit('\\').next().unwrap_or(&path).trim_end_matches(".nif").to_string();
    Some((
        VatsStagedShot { key, model, anchor, frame, rotation },
        VatsCameraPose { position, rotation, fov_y },
    ))
}

/// Place this frame's VATS camera, or clear it. Returns whether the view cut: a shot began, changed or ended, so
/// temporal history must not carry across.
pub(crate) fn update_vats_camera(world: &World) -> bool {
    let staged = stage(world);
    let Some(mut rig) = world.try_resource_mut::<VatsCameraRig>() else {
        return false;
    };
    let cut = rig.shot.as_ref().map(|shot| shot.key) != staged.as_ref().map(|(shot, _)| shot.key);
    let (shot, pose) = staged.map_or((None, None), |(shot, pose)| (Some(shot), Some(pose)));
    let showing = pose.is_some();
    rig.shot = shot;
    rig.pose = pose;
    drop(rig);
    if cut {
        // A shot sees the player from outside, so the body a first-person view hides is drawn for it.
        let first_person = world
            .try_resource::<crate::player_body::PlayerCameraView>()
            .map(|view| *view)
            .unwrap_or_default()
            == crate::player_body::PlayerCameraView::FirstPerson;
        crate::player_body::set_player_body_hidden(world, first_person && !showing);
    }
    cut
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::{
        LoadedCellIndex, VatsCamera, VatsPlayback, VatsShotView, VatsTargetPart,
    };
    use byroredux_core::animation::types::{AnimFloatKey, KeyType, TransformChannel, TranslationKey};
    use byroredux_plugin::esm::records::{CameraShotRecord, EsmIndex};

    /// `SimpleFrontHit02`'s first offset: 82 left of, 127 short of and 17 above its location actor.
    const OFFSET: Vec3 = Vec3::new(-82.0, 17.0, 127.0);
    const PATH: &str = "meshes\\vatscameras\\front.nif";

    fn camera_path() -> byroredux_nif::anim::CameraPath {
        byroredux_nif::anim::CameraPath {
            offset: TransformChannel {
                translation_keys: vec![TranslationKey {
                    time: 0.0,
                    value: OFFSET,
                    forward: Vec3::ZERO,
                    backward: Vec3::ZERO,
                    tbc: None,
                }],
                translation_type: KeyType::Linear,
                rotation_keys: Vec::new(),
                rotation_type: KeyType::Linear,
                scale_keys: Vec::new(),
                scale_type: KeyType::Linear,
                priority: 0,
            },
            half_width: vec![AnimFloatKey { time: 0.0, value: 0.8 }],
        }
    }

    fn view(follow_location: bool, follow_aim: bool) -> VatsShotView {
        VatsShotView {
            location: VatsShotActor::Target,
            aim: VatsShotActor::Target,
            follow_location,
            follow_aim,
            weapon_bone: false,
            aim_between: 0.0,
        }
    }

    /// A player at the origin and a target 500 straight ahead, mid-playback under a one-shot path.
    fn world(view: Option<VatsShotView>) -> (World, EntityId) {
        let mut world = World::new();
        let player = world.spawn();
        let target = world.spawn();
        let camera = world.spawn();
        world.insert(player, GlobalTransform::new(Vec3::ZERO, Quat::IDENTITY, 1.0));
        world.insert(target, GlobalTransform::new(Vec3::new(0.0, 0.0, -500.0), Quat::IDENTITY, 1.0));
        world.insert(camera, Camera { aspect: 1.6, ..Camera::default() });
        world.insert_resource(PlayerEntity(Some(player)));
        world.insert_resource(ActiveCamera(camera));
        let mut index = EsmIndex::default();
        index.camera_shots.insert(
            7,
            CameraShotRecord {
                form_id: 7,
                editor_id: String::new(),
                model_path: Some("VATSCameras\\Front.NIF".into()),
                data: None,
                imagespace_modifier: None,
                conditions: Default::default(),
                malformed_conditions: false,
            },
        );
        world.insert_resource(LoadedCellIndex(std::sync::Arc::new(index)));
        world.insert_resource(VatsCameraModels::default());
        world.insert_resource(VatsCameraRig::default());
        let shot = VatsShot { form_id: 7, global_mult: 0.25, player_mult: 1.0, target_mult: 1.0, max_time: 0.0, view };
        let torso = VatsTargetPart {
            entity: target,
            part_index: 0,
            part_name: "Torso".into(),
            hit_chance: 100.0,
            ap_cost: 17.0,
            damage_mult: 1.0,
            body_location: None,
            limb_actor_value: u8::MAX,
            anchor: None,
        };
        let mut playback = VatsPlayback::new(vec![torso]);
        playback.next = 1;
        playback.camera = VatsCamera { path: Some(1), shots: vec![shot], ..Default::default() };
        world.insert_resource(VatsState { mode: VatsMode::Playback, playback: Some(playback), ..Default::default() });
        (world, target)
    }

    fn load(world: &World) {
        let mut models = world.resource_mut::<VatsCameraModels>();
        models.0.insert(PATH.into(), Some(std::sync::Arc::new(camera_path())));
    }

    fn pose(world: &World) -> Option<VatsCameraPose> {
        world.resource::<VatsCameraRig>().pose
    }

    fn forward(pose: VatsCameraPose) -> Vec3 {
        pose.rotation * Vec3::NEG_Z
    }

    #[test]
    fn the_frame_runs_level_from_attacker_to_target() {
        let frame = attack_frame(Vec3::ZERO, Vec3::new(300.0, 90.0, 0.0));
        assert!((frame * Vec3::NEG_Z).abs_diff_eq(Vec3::X, 1.0e-5), "forward is the line of attack, level");
        assert!((frame * Vec3::X).abs_diff_eq(Vec3::Z, 1.0e-5), "right of it");
        assert_eq!(attack_frame(Vec3::ZERO, Vec3::Y), Quat::IDENTITY, "no level line");
        let down = Vec3::new(1.0, -1.0, -1.0).normalize();
        assert!((look_along(down).unwrap() * Vec3::NEG_Z).abs_diff_eq(down, 1.0e-5));
        assert_eq!(look_along(Vec3::ZERO), None);
    }

    /// The mesh is asked for once, by the archive path of the shot's model; a miss is remembered.
    #[test]
    fn the_shots_mesh_is_looked_up_once() {
        let (world, _) = world(Some(view(true, true)));
        assert_eq!(pending_camera_model(&world).as_deref(), Some(PATH));
        load_camera_model(&world, PATH.into(), |_| None);
        assert_eq!(pending_camera_model(&world), None);
        assert!(!update_vats_camera(&world), "no mesh: the player's view, and no cut");
        assert_eq!(pose(&world), None);
    }

    /// The camera stands at the mesh's offset from its location actor, looks at its target through the mesh's
    /// half-width, and cuts when it appears and when it goes.
    #[test]
    fn a_shot_stands_at_its_offset_and_looks_at_its_target() {
        let (world, _) = world(Some(view(true, true)));
        load(&world);
        assert!(update_vats_camera(&world), "the shot begins");
        let staged = pose(&world).expect("staged");
        // 127 short of the target, so between it and the attacker.
        assert!(staged.position.abs_diff_eq(Vec3::new(-82.0, 17.0, -373.0), 1.0e-3), "{}", staged.position);
        let to_target = (Vec3::new(0.0, 0.0, -500.0) - staged.position).normalize();
        assert!(forward(staged).abs_diff_eq(to_target, 1.0e-4));
        assert!((staged.fov_y - 2.0 * (0.8_f32 / 1.6).atan()).abs() < 1.0e-5);
        assert_eq!(world.resource::<VatsCameraRig>().shot.as_ref().unwrap().model, "front");
        assert!(!update_vats_camera(&world), "the same shot");

        world.resource_mut::<VatsState>().exit_all();
        assert!(update_vats_camera(&world), "the shot ends");
        assert_eq!(pose(&world), None);
        assert!(!update_vats_camera(&world));
    }

    /// "Position Follows" moves the camera with its actor and "Rotation Follows Target" turns it; without them the
    /// shot keeps what it started with.
    #[test]
    fn the_follow_flags_move_and_turn_the_camera() {
        for (follow_location, follow_aim) in [(true, true), (false, true), (true, false), (false, false)] {
            let (world, target) = world(Some(view(follow_location, follow_aim)));
            load(&world);
            update_vats_camera(&world);
            let before = pose(&world).unwrap();
            // The target steps 100 further along the line of attack.
            world.query_mut::<GlobalTransform>().unwrap().get_mut(target).unwrap().translation.z = -600.0;
            update_vats_camera(&world);
            let after = pose(&world).unwrap();
            let moved = if follow_location { -100.0 } else { 0.0 };
            assert!((after.position.z - before.position.z - moved).abs() < 1.0e-3, "{follow_location}");
            let to_target = (Vec3::new(0.0, 0.0, -600.0) - after.position).normalize();
            if follow_aim {
                assert!(forward(after).abs_diff_eq(to_target, 1.0e-4), "{follow_location}");
            } else {
                assert!(after.rotation.abs_diff_eq(before.rotation, 1.0e-5), "{follow_location}");
            }
        }
    }

    #[test]
    fn a_shot_with_no_camera_keeps_the_players_view() {
        let (world, _) = world(None);
        load(&world);
        assert_eq!(pending_camera_model(&world), None);
        assert!(!update_vats_camera(&world));
        assert_eq!(pose(&world), None);
    }
}
