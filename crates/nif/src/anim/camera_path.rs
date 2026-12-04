//! VATS camera meshes (`meshes\vatscameras\*.nif`): one node whose translation is the camera's offset from the
//! actor the shot is placed on, animated or not, with a `NiCamera` child that gives the lens and, in some, a
//! `BSFrustumFOVController` that animates it.
//!
//! Only the offset and the lens are read. The node's rotation is not: the engine aims the camera at the shot's
//! authored target instead (`docs/engine/vats.md`).

use super::channel::extract_float_channel_at;
use super::coord::zup_to_yup_pos;
use super::*;
use crate::blocks::controller::BsNamedFloatInterpController;
use crate::blocks::node::{NiCamera, NiNode};
use crate::scene::NifScene;
use byroredux_core::animation::types::KeyType;
use byroredux_core::math::Vec3;

/// One camera mesh, in engine axes (x right, y up, -z forward).
#[derive(Debug, Clone)]
pub struct CameraPath {
    /// The camera's offset over time (translation keys only); never empty: a still camera has one.
    pub offset: TransformChannel,
    /// Half-width of the view frustum at unit distance over time; never empty.
    pub half_width: Vec<AnimFloatKey>,
}

/// The camera path a parsed camera mesh describes; `None` without a camera under a node, or a usable lens.
pub fn import_camera_path(scene: &NifScene) -> Option<CameraPath> {
    let (camera_index, camera) = scene
        .blocks
        .iter()
        .enumerate()
        .find_map(|(index, block)| block.as_any().downcast_ref::<NiCamera>().map(|camera| (index, camera)))?;
    let node = scene
        .blocks
        .iter()
        .filter_map(|block| block.as_any().downcast_ref::<NiNode>())
        .find(|node| node.children.iter().any(|child| child.index() == Some(camera_index)))?;

    let animated = node
        .av
        .net
        .name
        .as_ref()
        .and_then(|name| import_embedded_animations(scene)?.channels.remove(name))
        .filter(|channel| !channel.translation_keys.is_empty());
    let offset = match animated {
        Some(channel) => TransformChannel { rotation_keys: Vec::new(), scale_keys: Vec::new(), ..channel },
        None => {
            let t = node.av.transform.translation;
            TransformChannel {
                translation_keys: vec![TranslationKey {
                    time: 0.0,
                    value: Vec3::from_array(zup_to_yup_pos([t.x, t.y, t.z])),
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
            }
        }
    };

    // The controller's value is the frustum's half-width: its first key is the camera's own `frustum_right`.
    let animated_lens = scene
        .blocks
        .iter()
        .filter_map(|block| block.as_any().downcast_ref::<BsNamedFloatInterpController>())
        .find(|controller| controller.type_name == "BSFrustumFOVController")
        .and_then(|controller| controller.base.interpolator_ref.index())
        // The target is only a label on the returned channel, and only its keys are kept.
        .and_then(|index| extract_float_channel_at(scene, index, FloatTarget::Alpha, &mut BsplineSampling::new()))
        .map(|channel| channel.keys.into_iter().filter(|key| key.value > 0.0).collect::<Vec<_>>())
        .filter(|keys| !keys.is_empty());
    let half_width = animated_lens.or_else(|| {
        let right = camera.frustum_right;
        (right.is_finite() && right > 0.0).then(|| vec![AnimFloatKey { time: 0.0, value: right }])
    })?;

    Some(CameraPath { offset, half_width })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blocks::base::{NiAVObjectData, NiObjectNETData};
    use crate::types::{BlockRef, NiPoint3, NiTransform};
    use std::sync::Arc;

    fn av(name: Option<&str>, translation: [f32; 3]) -> NiAVObjectData {
        let translation = NiPoint3 { x: translation[0], y: translation[1], z: translation[2] };
        let transform = NiTransform { translation, ..NiTransform::default() };
        NiAVObjectData {
            net: NiObjectNETData { name: name.map(Arc::from), extra_data_refs: Vec::new(), controller_ref: BlockRef::NULL },
            flags: 0,
            transform,
            properties: Vec::new(),
            collision_ref: BlockRef::NULL,
        }
    }

    fn camera(frustum_right: f32) -> NiCamera {
        NiCamera {
            av: av(None, [0.0; 3]),
            camera_flags: 0,
            frustum_left: -frustum_right,
            frustum_right,
            frustum_top: 0.4,
            frustum_bottom: -0.4,
            frustum_near: 1.0,
            frustum_far: 5000.0,
            use_orthographic: false,
            viewport_left: 0.0,
            viewport_right: 1.0,
            viewport_top: 1.0,
            viewport_bottom: 0.0,
            lod_adjust: 1.0,
            scene_ref: BlockRef::NULL,
            num_screen_polygons: 0,
            num_screen_textures: 0,
        }
    }

    /// A still camera mesh gives one offset key, converted to engine axes, and the camera's own lens.
    #[test]
    fn a_still_camera_mesh_gives_its_node_offset_and_lens() {
        let node = NiNode { av: av(Some("Cam"), [-82.0, -127.0, 17.0]), children: vec![BlockRef(1)], effects: Vec::new() };
        let scene = NifScene { blocks: vec![Box::new(node), Box::new(camera(0.7))], ..NifScene::default() };
        let path = import_camera_path(&scene).expect("a camera under a node");
        assert_eq!(path.offset.translation_keys.len(), 1);
        // Gamebryo (right, forward, up) is engine (right, up, -forward).
        assert_eq!(path.offset.translation_keys[0].value, Vec3::new(-82.0, 17.0, 127.0));
        assert_eq!(path.half_width.iter().map(|key| key.value).collect::<Vec<_>>(), vec![0.7]);
    }

    /// No camera, a camera under no node, or a lens with no width: no path.
    #[test]
    fn an_unusable_camera_mesh_gives_no_path() {
        let node = |children| NiNode { av: av(Some("Cam"), [0.0; 3]), children, effects: Vec::new() };
        let none = |scene: NifScene| import_camera_path(&scene).is_none();
        assert!(none(NifScene { blocks: vec![Box::new(node(Vec::new()))], ..NifScene::default() }));
        assert!(none(NifScene { blocks: vec![Box::new(node(Vec::new())), Box::new(camera(0.7))], ..NifScene::default() }));
        assert!(none(NifScene {
            blocks: vec![Box::new(node(vec![BlockRef(1)])), Box::new(camera(0.0))],
            ..NifScene::default()
        }));
    }
}
