//! The planar NIF referenced by Fallout's loading_pinwheel tile.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use byroredux_core::animation::{
    AnimationClip, AnimationPlayer, advance_time, sample_rotation, sample_scale, sample_translation,
};
use byroredux_core::ecs::Transform;
use byroredux_core::math::{Mat4, Quat, Vec3};
use byroredux_core::string::{FixedString, StringPool};
use byroredux_menuxml::{Framebuffer, MenuRenderer, Rect, Rgba8, Scalar};
use byroredux_nif::import::{ImportedMesh, import_nif_scene};

use crate::asset_provider::TextureProvider;

const TILE: &str = "loading_pinwheel";

struct Pose {
    parent: Option<usize>,
    bind: Transform,
    track: Option<FixedString>,
}

impl Pose {
    fn matrix(&self, parents: &[Mat4], clip: &AnimationClip, time: f32) -> Mat4 {
        let mut local = self.bind;
        if let Some(track) = self.track.and_then(|name| clip.channels.get(&name)) {
            if let Some(translation) = sample_translation(track, time) {
                local.translation = translation;
            }
            if let Some(rotation) = sample_rotation(track, time) {
                local.rotation = rotation;
            }
            if let Some(scale) = sample_scale(track, time) {
                local.scale = scale;
            }
        }
        self.parent.map_or(Mat4::IDENTITY, |i| parents[i]) * local.to_matrix()
    }
}

struct Part {
    pose: Pose,
    mesh: ImportedMesh,
    texture: Arc<Rgba8>,
}

struct View {
    right: Vec3,
    down: Vec3,
    center: [f32; 2],
    scale: f32,
    wheel: Rect,
}

impl View {
    fn from_face(face: &Part, matrix: Mat4, wheel: Rect) -> Option<Self> {
        let point = |i: usize| matrix.transform_point3(Vec3::from_array(face.mesh.positions[i]));
        let [a, b, c] = face.mesh.indices.first_chunk::<3>()?.map(|i| i as usize);
        let (ab, ac) = (point(b) - point(a), point(c) - point(a));
        let [[u0, v0], [u1, v1], [u2, v2]] = [a, b, c].map(|i| face.mesh.uvs[i]);
        let determinant = (u1 - u0) * (v2 - v0) - (u2 - u0) * (v1 - v0);
        // The imported face's UV axes fix the orthographic camera for this
        // tile, even when the two games use different NIF root rotations.
        let right = ((ab * (v2 - v0) - ac * (v1 - v0)) / determinant).try_normalize()?;
        let down = ((ac * (u1 - u0) - ab * (u2 - u0)) / determinant).try_normalize()?;
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for pos in &face.mesh.positions {
            let pos = matrix.transform_point3(Vec3::from_array(*pos));
            for (axis, projected) in [pos.dot(right), pos.dot(down)].into_iter().enumerate() {
                min[axis] = min[axis].min(projected);
                max[axis] = max[axis].max(projected);
            }
        }
        let scale = (wheel.w / (max[0] - min[0])).min(wheel.h / (max[1] - min[1]));
        (scale.is_finite() && scale > 0.0).then_some(Self {
            right,
            down,
            center: [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5],
            scale,
            wheel,
        })
    }

    fn project(&self, pos: Vec3) -> [f32; 2] {
        [
            self.wheel.x + self.wheel.w * 0.5 + (pos.dot(self.right) - self.center[0]) * self.scale,
            self.wheel.y + self.wheel.h * 0.5 + (pos.dot(self.down) - self.center[1]) * self.scale,
        ]
    }

    fn clip(&self) -> Rect {
        // New Vegas's model has two side panels beside the central wheel.
        // Bound raster work to the area around this tiny tile.
        Rect {
            x: self.wheel.x - self.wheel.w * 1.5,
            y: self.wheel.y - self.wheel.h * 0.5,
            w: self.wheel.w * 4.0,
            h: self.wheel.h * 2.0,
        }
    }
}

pub(crate) struct Spinner {
    clip: AnimationClip,
    player: AnimationPlayer,
    nodes: Vec<Pose>,
    parts: Vec<Part>,
    matrices: Vec<Mat4>,
    view: View,
    last_frame: Instant,
}

impl Spinner {
    pub(super) fn load(
        renderer: &mut MenuRenderer,
        height: u32,
        assets: &TextureProvider,
    ) -> Option<Self> {
        let text = |key| match renderer.value(TILE, key)? {
            Scalar::Str(text) => Some(text),
            _ => None,
        };
        let path = text("filename")?;
        let animation = text("animation")?;
        if !renderer.value(TILE, "visible")?.truthy()
            || assets.mesh_declared_size(path.trim())? > 1024 * 1024
        {
            return None;
        }
        let wheel = wheel_rect(renderer, height)?;
        let source = byroredux_nif::parse_nif(&assets.extract_mesh(path.trim())?)
            .map_err(|error| log::warn!("loading wheel '{}' does not parse: {error}", path.trim()))
            .ok()?;
        crate::parsed_nif_cache::note_scene_health(path.trim(), &source);
        let raw_clip = byroredux_nif::anim::import_kf(&source)
            .into_iter()
            .find(|clip| clip.name.eq_ignore_ascii_case(animation.trim()))?;
        let mut strings = StringPool::new();
        let model = import_nif_scene(&source, &mut strings);
        if model.nodes.len() > 64
            || model
                .meshes
                .iter()
                .map(|mesh| mesh.indices.len() / 3)
                .sum::<usize>()
                > 64
        {
            return None;
        }
        let clip = crate::anim_convert::convert_nif_clip(&raw_clip, &mut strings);
        let player = AnimationPlayer::new(0).with_phase(clip.phase);
        let pose = |parent, translation, rotation, scale, track| Pose {
            parent,
            bind: Transform {
                translation: Vec3::from_array(translation),
                rotation: Quat::from_array(rotation),
                scale,
            },
            track,
        };
        let nodes: Vec<_> = model
            .nodes
            .iter()
            .map(|node| {
                pose(
                    node.parent_node,
                    node.translation,
                    node.rotation,
                    node.scale,
                    node.name.as_deref().map(|name| strings.intern(name)),
                )
            })
            .collect();
        let mut parts = Vec::with_capacity(model.meshes.len());
        let mut textures = HashMap::<FixedString, Arc<Rgba8>>::new();
        for mesh in model.meshes {
            if mesh.indices.len() % 3 != 0
                || mesh.positions.len() != mesh.uvs.len()
                || mesh
                    .indices
                    .iter()
                    .any(|&i| i as usize >= mesh.positions.len())
            {
                return None;
            }
            let local = pose(
                mesh.parent_node,
                mesh.translation,
                mesh.rotation,
                mesh.scale,
                mesh.name.as_deref().map(|name| strings.intern(name)),
            );
            let key = mesh.material.textures.base_color?;
            let texture = if let Some(texture) = textures.get(&key) {
                Arc::clone(texture)
            } else {
                let bytes = assets.extract(strings.resolve(key)?)?;
                if Rgba8::decoded_len(&bytes)? > 4 * 1024 * 1024 {
                    return None;
                }
                let texture = Arc::new(Rgba8::decode_dds(&bytes)?);
                textures.insert(key, Arc::clone(&texture));
                texture
            };
            parts.push(Part {
                pose: local,
                mesh,
                texture,
            });
        }
        let mut matrices = Vec::with_capacity(nodes.len());
        update_nodes(&nodes, &clip, player.local_time, &mut matrices);
        let face = parts.iter().find(|part| {
            part.mesh
                .name
                .as_deref()
                .is_some_and(|name| name.split(':').next() == Some("main_timer"))
        })?;
        let view = View::from_face(
            face,
            face.pose.matrix(&matrices, &clip, player.local_time),
            wheel,
        )?;
        let depth = |part: &Part| {
            part.pose
                .matrix(&matrices, &clip, player.local_time)
                .transform_point3(Vec3::ZERO)
                .dot(view.right.cross(view.down))
        };
        parts.sort_by(|a, b| depth(b).total_cmp(&depth(a)));
        Some(Self {
            clip,
            player,
            nodes,
            parts,
            matrices,
            view,
            last_frame: Instant::now(),
        })
    }

    /// The loader holds simulation time. Use real elapsed time between presentations.
    pub(crate) fn tick(&mut self) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32();
        if dt < 1.0 / 30.0 {
            return false;
        }
        self.last_frame = now;
        advance_time(&mut self.player, &self.clip, dt);
        true
    }

    pub(crate) fn draw(&mut self, frame: &mut Framebuffer) {
        let time = self.player.local_time;
        update_nodes(&self.nodes, &self.clip, time, &mut self.matrices);
        let clip = self.view.clip();
        for part in &self.parts {
            let matrix = part.pose.matrix(&self.matrices, &self.clip, time);
            for &indices in part.mesh.indices.as_chunks::<3>().0 {
                let indices = indices.map(|i| i as usize);
                let points = indices.map(|i| {
                    self.view
                        .project(matrix.transform_point3(Vec3::from_array(part.mesh.positions[i])))
                });
                frame.blit_triangle(
                    &part.texture,
                    points,
                    indices.map(|i| part.mesh.uvs[i]),
                    clip,
                );
            }
        }
    }
}

fn update_nodes(nodes: &[Pose], clip: &AnimationClip, time: f32, matrices: &mut Vec<Mat4>) {
    matrices.clear();
    // The NIF import walk emits parents before their children.
    for node in nodes {
        matrices.push(node.matrix(matrices, clip, time));
    }
}

fn wheel_rect(renderer: &mut MenuRenderer, height: u32) -> Option<Rect> {
    // The legacy loading layout's vertical reference is 480 pixels.
    let scale = height as f32 / 480.0;
    renderer.set_override(TILE, "user0", scale);
    let value = |key| renderer.value(TILE, key).map(|value| value.as_num());
    let rect = Rect {
        x: value("x")? - value("_x_offset")? * scale,
        y: value("y")? - value("_y_offset")? * scale,
        w: value("width")? * scale,
        h: value("height")? * scale,
    };
    (rect.w > 0.0
        && rect.h > 0.0
        && [rect.x, rect.y, rect.w, rect.h]
            .iter()
            .all(|v| v.is_finite()))
    .then_some(rect)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hud::{HudAssets, HudGameProfile};
    use crate::menuxml_document::MenuDocument;
    use byroredux_plugin::esm::test_paths::{fnv_data_dir, fo3_data_dir};

    #[test]
    #[ignore = "needs the installed Fallout 3 and New Vegas UI and mesh archives"]
    fn installed_fallout_loading_pinwheels_draw_and_advance() {
        for (profile, data, moving_nodes) in [
            (HudGameProfile::fallout3(), fo3_data_dir(), &["Pointer"][..]),
            (
                HudGameProfile::fallout_nv(),
                fnv_data_dir(),
                &["main_timer", "Pointer"][..],
            ),
        ] {
            let assets = HudAssets::open_in(profile, &data).expect("Fallout UI archives");
            let provider = crate::asset_provider::build_texture_provider(&[
                "--bsa".into(),
                data.join("Fallout - Meshes.bsa")
                    .to_string_lossy()
                    .into_owned(),
                "--textures-bsa".into(),
                data.join("Fallout - Textures.bsa")
                    .to_string_lossy()
                    .into_owned(),
            ]);
            let mut document = MenuDocument::headless(
                super::super::CODE,
                "LoadingMenu",
                "menus\\loading_menu.xml",
                assets,
                (1280, 720),
            );
            let mut spinner = Spinner::load(&mut document.renderer, 720, &provider)
                .expect("the authored spinner loads");
            for name in moving_nodes {
                let part = spinner
                    .parts
                    .iter()
                    .find(|part| {
                        part.mesh
                            .name
                            .as_deref()
                            .is_some_and(|mesh_name| mesh_name.split(':').next() == Some(*name))
                    })
                    .unwrap();
                let track = spinner.nodes[part.pose.parent.unwrap()].track.unwrap();
                let channel = &spinner.clip.channels[&track];
                let start = sample_rotation(channel, 0.0).unwrap();
                let later = sample_rotation(channel, 0.8).unwrap();
                assert!(
                    start.dot(later).abs() < 0.999,
                    "{name} keeps its authored turn"
                );
            }
            let mut first = Framebuffer::new(1280, 720);
            spinner.draw(&mut first);
            assert!(first.pixels.as_chunks::<4>().0.iter().any(|px| px[3] > 0));
            advance_time(&mut spinner.player, &spinner.clip, 0.8);
            let mut later = Framebuffer::new(1280, 720);
            spinner.draw(&mut later);
            assert_ne!(
                first.pixels, later.pixels,
                "the installed Idle clip advances"
            );
        }
    }
}
