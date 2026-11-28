//! Skeletons from either family of games as one shape, and their pose over a clip.

use byroredux_core::math::{Quat, Vec3};

/// A local transform.
#[derive(Debug, Clone, Copy)]
pub struct Local {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: f32,
}

#[derive(Debug, Clone)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    pub rest: Local,
}

/// A skeleton in its own coordinate space. NIF nodes arrive in engine space (Y up); Havok bones
/// are left Z up, so `up` says which component of a world position is the height.
#[derive(Debug, Clone)]
pub struct Rig {
    pub bones: Vec<Bone>,
    pub up: usize,
}

impl Rig {
    pub fn from_nif(bytes: &[u8]) -> Result<Rig, String> {
        let scene = byroredux_nif::parse_nif(bytes).map_err(|error| error.to_string())?;
        let mut pool = byroredux_core::string::StringPool::new();
        let imported = byroredux_nif::import::import_nif_scene(&scene, &mut pool);
        let bones = imported
            .nodes
            .iter()
            .map(|node| Bone {
                name: node.name.as_deref().unwrap_or("").to_owned(),
                parent: node.parent_node,
                rest: Local {
                    translation: Vec3::from_array(node.translation),
                    rotation: Quat::from_array(node.rotation),
                    scale: node.scale,
                },
            })
            .collect();
        Ok(Rig { bones, up: 1 })
    }

    pub fn from_havok(skeleton: &byroredux_hkx::HkxSkeleton) -> Rig {
        let bones = skeleton
            .bones
            .iter()
            .map(|bone| Bone {
                name: bone.name.clone(),
                parent: usize::try_from(bone.parent_index).ok(),
                rest: havok_local(&bone.reference_pose),
            })
            .collect();
        Rig { bones, up: 2 }
    }

    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.bones
            .iter()
            .position(|b| b.name.eq_ignore_ascii_case(name))
    }

    /// World position of every bone for the given local transforms, one per bone.
    pub fn world_positions(&self, locals: &[Local]) -> Vec<Vec3> {
        fn solve(
            rig: &Rig,
            locals: &[Local],
            done: &mut [Option<(Vec3, Quat, f32)>],
            i: usize,
            depth: usize,
        ) -> (Vec3, Quat, f32) {
            if let Some(world) = done[i] {
                return world;
            }
            let local = locals[i];
            // A parent cycle in a broken file ends at the depth bound.
            let world = match rig.bones[i]
                .parent
                .filter(|&p| p < rig.bones.len() && depth < rig.bones.len())
            {
                Some(parent) => {
                    let (at, turn, size) = solve(rig, locals, done, parent, depth + 1);
                    (
                        at + turn * (local.translation * size),
                        turn * local.rotation,
                        size * local.scale,
                    )
                }
                None => (local.translation, local.rotation, local.scale),
            };
            done[i] = Some(world);
            world
        }
        let mut done = vec![None; self.bones.len()];
        (0..self.bones.len())
            .map(|i| solve(self, locals, &mut done, i, 0).0)
            .collect()
    }

    pub fn rest_positions(&self) -> Vec<Vec3> {
        let locals: Vec<Local> = self.bones.iter().map(|b| b.rest).collect();
        self.world_positions(&locals)
    }
}

pub fn havok_local(transform: &byroredux_hkx::HkxTransform) -> Local {
    Local {
        translation: Vec3::from_array(transform.translation),
        rotation: Quat::from_array(transform.rotation).normalize(),
        scale: transform.scale[0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bone(name: &str, parent: Option<usize>, translation: Vec3, rotation: Quat) -> Bone {
        Bone {
            name: name.to_owned(),
            parent,
            rest: Local {
                translation,
                rotation,
                scale: 1.0,
            },
        }
    }

    #[test]
    fn a_child_follows_its_parents_turn_even_when_listed_first() {
        let quarter = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
        let rig = Rig {
            bones: vec![
                bone("toe", Some(1), Vec3::new(2.0, 0.0, 0.0), Quat::IDENTITY),
                bone("hip", None, Vec3::new(0.0, 5.0, 0.0), quarter),
            ],
            up: 1,
        };
        let at = rig.rest_positions();
        assert!(
            at[0].abs_diff_eq(Vec3::new(0.0, 7.0, 0.0), 1e-5),
            "{:?}",
            at[0]
        );
    }
}
