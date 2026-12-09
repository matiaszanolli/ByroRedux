//! Apply a speaking actor's FaceGen phoneme weights to its bound head mesh.

use std::sync::Arc;

use byroredux_audio::AudioWorld;
use byroredux_core::ecs::{AnimatedMorphWeights, Component, EntityId, World};
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_facegen::lip::{LipClip, PHONEMES};
use byroredux_facegen::tri::TriSpeech;
use byroredux_nif::import::{ImportedMesh, ImportedMorphTarget};

pub(crate) struct DialogueFace {
    speaker: EntityId,
    source: Option<Arc<[u8]>>,
    curves: Option<LipClip>,
    moved: bool,
}

impl Component for DialogueFace {
    type Storage = SparseSetStorage<Self>;
}

pub(crate) fn bind(world: &mut World, mesh: EntityId, speaker: EntityId) {
    world.insert(mesh, DialogueFace { speaker, source: None, curves: None, moved: false });
    world.insert(mesh, AnimatedMorphWeights(vec![0.0; PHONEMES.len()]));
}

/// The speech targets in `bytes`, the head `.tri` at `path`. A file that is found but defective
/// warns once per path (#7889); one in another layout, or without all 16 phonemes, is ordinary non-speech
/// content and stays quiet.
pub(crate) fn read_speech_tri(path: &str, bytes: &[u8]) -> Option<TriSpeech> {
    match TriSpeech::parse(bytes) {
        Ok(speech) => Some(speech),
        Err(byroredux_facegen::SpeechRefusal::Unsupported) => None,
        Err(byroredux_facegen::SpeechRefusal::Defective(why)) => {
            if crate::asset_provider::report_once("tri-speech", path) {
                log::warn!("head '{path}': its speech .tri does not decode ({why}); the face does not move when it speaks");
            }
            None
        }
    }
}

pub(crate) fn install_targets(mesh: &mut ImportedMesh, tri: &mut Option<TriSpeech>) -> bool {
    install_matching_targets(mesh, tri, |a, b| a == b)
}

pub(crate) fn install_skyrim_targets(mesh: &mut ImportedMesh, tri: &mut Option<TriSpeech>) -> bool {
    // Skyrim's baked head can reorder triangles without renumbering vertices.
    // Compare the indexed faces, including duplicates, before using the deltas.
    install_matching_targets(mesh, tri, |a, b| {
        fn sorted_faces(indices: &[u32]) -> Vec<[u32; 3]> {
            let mut faces = indices.as_chunks::<3>().0.to_vec();
            for face in &mut faces {
                face.sort_unstable();
            }
            faces.sort_unstable();
            faces
        }
        a == b || (a.len() == b.len() && a.len().is_multiple_of(3) && sorted_faces(a) == sorted_faces(b))
    })
}

fn install_matching_targets(
    mesh: &mut ImportedMesh,
    tri: &mut Option<TriSpeech>,
    topology_matches: impl FnOnce(&[u32], &[u32]) -> bool,
) -> bool {
    let Some(sidecar) = tri.as_ref() else { return false };
    if mesh.skin.is_none() || mesh.positions.len() != sidecar.vertex_count
        || !topology_matches(&mesh.indices, &sidecar.indices)
        || mesh.morph_targets.as_ref().is_some_and(|targets| !targets.is_empty())
    {
        return false;
    }
    let sidecar = tri.take().expect("matched sidecar above");
    mesh.morph_targets = Some(sidecar.deltas.into_iter().enumerate().map(|(i, mut deltas)| {
        for delta in &mut deltas {
            *delta = byroredux_core::math::coord::zup_to_yup_pos(*delta);
        }
        ImportedMorphTarget {
            original_index: i as u32,
            name: Some(Arc::from(PHONEMES[i])),
            deltas,
        }
    }).collect());
    true
}

impl DialogueFace {
    fn sample(&mut self, current: Option<(&Arc<[u8]>, f64)>) -> [f32; PHONEMES.len()] {
        let Some((source, position)) = current else {
            if self.moved {
                log::debug!("dialogue face: speaker {} returned to neutral", self.speaker);
            }
            self.source = None;
            self.curves = None;
            self.moved = false;
            return [0.0; PHONEMES.len()];
        };
        if !self.source.as_ref().is_some_and(|old| Arc::ptr_eq(old, source)) {
            self.source = Some(Arc::clone(source));
            // Defective sidecars were refused, with a warning, when the voice loaded (#7889).
            self.curves = LipClip::parse(source).ok();
        }
        let weights = self.curves.as_ref().map_or([0.0; PHONEMES.len()], |curves| curves.sample(position));
        if !self.moved && weights.iter().any(|&weight| weight > 0.0) {
            self.moved = true;
            log::debug!("dialogue face: speaker {} applied phoneme weights at {position:.3}s", self.speaker);
        }
        weights
    }
}

pub(crate) fn dialogue_face_system(world: &World, _dt: f32) {
    let audio = world.try_resource::<AudioWorld>();
    let Some((mut faces, mut morphs)) =
        world.query_2_mut_mut::<DialogueFace, AnimatedMorphWeights>()
    else {
        return;
    };
    for (entity, face) in faces.iter_mut() {
        let Some(weights) = morphs.get_mut(entity) else { continue };
        let current = audio.as_ref().and_then(|audio| audio.dialogue_lip_clip(face.speaker));
        weights.0.resize(PHONEMES.len(), 0.0);
        weights.0.copy_from_slice(&face.sample(current));
    }
}
