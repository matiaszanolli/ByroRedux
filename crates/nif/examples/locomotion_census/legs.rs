//! Leg chains read from a skeleton (V16): a rule over bone names and bind-pose heights, so its
//! result is a candidate to check, not authored data.

use super::rig::Rig;
use std::collections::{BTreeMap, BTreeSet};

/// Name parts of a bone that can be part of a foot.
const FOOT_NAMES: [&str; 6] = ["foot", "toe", "hoof", "paw", "finger", "claw"];
/// A foot bone this far up the skeleton's height, as a share of it, is not on the ground.
const GROUND_SHARE: f32 = 0.15;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    /// Bone indices from the top of the leg to its lowest foot bone.
    pub bones: Vec<usize>,
}

fn is_foot_name(name: &str) -> bool {
    // `Bip01 Footsteps` is a 3ds Max Biped helper at the origin, not a foot.
    let lower = name.to_ascii_lowercase().replace("footsteps", "|");
    FOOT_NAMES.iter().any(|part| lower.contains(part))
}

/// The bone and its ancestors, nearest first. A parent cycle ends at the bone count.
fn ancestry(rig: &Rig, mut bone: usize) -> Vec<usize> {
    let mut path = vec![bone];
    while let Some(parent) = rig.bones[bone].parent.filter(|&p| p < rig.bones.len()) {
        if path.len() > rig.bones.len() {
            break;
        }
        path.push(parent);
        bone = parent;
    }
    path
}

/// One chain per foot that touches the ground in the bind pose.
pub fn leg_chains(rig: &Rig) -> Vec<Chain> {
    let at = rig.rest_positions();
    let heights: Vec<f32> = at.iter().map(|p| p[rig.up]).collect();
    let floor = heights.iter().copied().fold(f32::INFINITY, f32::min);
    let tall = heights.iter().copied().fold(f32::NEG_INFINITY, f32::max) - floor;
    // Foot (the top of a run of foot-named bones) → its lowest grounded bone.
    let mut feet: BTreeMap<usize, usize> = BTreeMap::new();
    for (bone, info) in rig.bones.iter().enumerate() {
        if !is_foot_name(&info.name) || heights[bone] > floor + GROUND_SHARE * tall {
            continue;
        }
        let top = *ancestry(rig, bone)
            .iter()
            .take_while(|&&b| is_foot_name(&rig.bones[b].name))
            .last()
            .unwrap_or(&bone);
        let lowest = feet.entry(top).or_insert(bone);
        if heights[bone] < heights[*lowest] {
            *lowest = bone;
        }
    }
    // A leg runs up from its foot until the next bone also carries another leg.
    let above: Vec<BTreeSet<usize>> = feet
        .keys()
        .map(|&top| ancestry(rig, top).into_iter().collect())
        .collect();
    feet.values()
        .enumerate()
        .map(|(leg, &lowest)| {
            let mut bones: Vec<usize> = ancestry(rig, lowest)
                .into_iter()
                .take_while(|bone| {
                    above
                        .iter()
                        .enumerate()
                        .all(|(other, set)| other == leg || !set.contains(bone))
                })
                .collect();
            bones.reverse();
            Chain { bones }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::{Bone, Local};
    use byroredux_core::math::{Quat, Vec3};

    fn rig(bones: &[(&str, Option<usize>, f32)]) -> Rig {
        // Heights are given in world space and turned into local offsets.
        let built = bones
            .iter()
            .map(|&(name, parent, height)| Bone {
                name: name.to_owned(),
                parent,
                rest: Local {
                    translation: Vec3::new(0.0, height - parent.map_or(0.0, |p| bones[p].2), 0.0),
                    rotation: Quat::IDENTITY,
                    scale: 1.0,
                },
            })
            .collect();
        Rig {
            bones: built,
            up: 1,
        }
    }

    #[test]
    fn toes_of_one_foot_make_one_leg_and_raised_fingers_make_none() {
        let rig = rig(&[
            ("pelvis", None, 80.0),
            ("LThigh", Some(0), 78.0),
            ("LFoot", Some(1), 50.0),
            ("LToe1", Some(2), 6.0),
            ("LToe2", Some(2), 8.0),
            ("RThigh", Some(0), 78.0),
            ("RFoot", Some(5), 50.0),
            ("RToe1", Some(6), 6.0),
            ("Spine", Some(0), 100.0),
            ("LFinger0", Some(8), 60.0),
            ("Floor", None, 0.0),
            ("Bip01 Footsteps", Some(0), 0.0),
        ]);
        let chains = leg_chains(&rig);
        let names: Vec<Vec<&str>> = chains
            .iter()
            .map(|c| {
                c.bones
                    .iter()
                    .map(|&b| rig.bones[b].name.as_str())
                    .collect()
            })
            .collect();
        assert_eq!(
            names,
            [
                vec!["LThigh", "LFoot", "LToe1"],
                vec!["RThigh", "RFoot", "RToe1"]
            ]
        );
    }
}
