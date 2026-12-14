//! Frond geometry (`docs/engine/exal-trees.md` §8.4, Phase 3). Each frond is
//! a flat quad fixed to its branch: nothing about it follows the camera
//! (TREE-GEN-013). Every rule here is a **reading** or a **choice**.

use super::params::{FrondMap, Quad};
use super::random::Use;
use super::readings::{Carriers, Choices, Position};
use super::skeleton::{GOLDEN_ANGLE, Skeleton, total_of};
use super::{Budget, Fallback, Spend, TreeInputs};
use byroredux_core::math::{Quat, Vec3};
use std::f32::consts::{PI, TAU};

/// Where a frond's corners sit on it, as fractions from its left and bottom,
/// in the order a stored quad lists them.
const CORNERS: [[f32; 2]; 4] = [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]];
/// The two triangles: bottom left, bottom right, top right, then bottom left,
/// top right, top left.
const TRIANGLES: [u32; 6] = [2, 3, 0, 2, 0, 1];
/// The branch stream's child that fronds draw from. No branch has this
/// many children.
const FROND_STREAM: u32 = u32::MAX - 1;

/// Where one frond came from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frond {
    /// Index of the branch carrying it.
    pub branch: usize,
    /// Where along that branch, 0 to 1.
    pub along: f32,
    /// Which frond map it shows.
    pub map: usize,
}

/// The fronds of a variant: four vertices and two triangles each, in frond
/// order. A frond is drawn two-sided; its triangles' front faces along the
/// cross product of their first two edges.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrondMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// In the engine's texture space, V down.
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub fronds: Vec<Frond>,
}

impl FrondMesh {
    fn is_finite(&self) -> bool {
        self.positions.iter().flatten().all(|v| v.is_finite())
            && self.normals.iter().flatten().all(|v| v.is_finite())
            && self.uvs.iter().flatten().all(|v| v.is_finite())
    }
}

/// A stored quad counts V up from the bottom of the image; the engine counts
/// it down from the top (**reading**: same as leaf cards).
fn engine_uv(region: &Quad, corner: usize) -> [f32; 2] {
    let [u, v] = region[corner];
    [u, 1.0 - v]
}

/// One frond's frame: its attach point, the unit vectors to its right and up,
/// and its face normal.
struct Placed {
    anchor: Vec3,
    right: Vec3,
    up: Vec3,
    normal: Vec3,
}

fn push_frond(
    mesh: &mut FrondMesh,
    placed: &Placed,
    map: &FrondMap,
    [width, height]: [f32; 2],
) {
    let base = mesh.positions.len() as u32;
    for (corner, [x, y]) in CORNERS.into_iter().enumerate() {
        let offset = placed.right * ((x - 0.5) * width)
            + placed.up * ((y - 0.5) * height);
        mesh.positions.push((placed.anchor + offset).to_array());
        mesh.normals.push(placed.normal.to_array());
        mesh.uvs.push(engine_uv(&map.region, corner));
    }
    mesh.indices.extend(TRIANGLES.map(|i| base + i));
}

/// The branches the frond count is shared among (`Choices::carriers`).
fn carriers(rule: Carriers, skeleton: &Skeleton, last_level: usize) -> Vec<usize> {
    let branches = &skeleton.branches;
    let mut parent = vec![false; branches.len()];
    for branch in branches {
        if let Some(of) = branch.parent {
            parent[of] = true;
        }
    }
    let above_trunk = last_level.min(1);
    (0..branches.len())
        .filter(|&i| match rule {
            Carriers::LastLevel => branches[i].level == last_level,
            Carriers::Childless => branches[i].level >= above_trunk && !parent[i],
            Carriers::EveryBranch => branches[i].level >= above_trunk,
        })
        .collect()
}

/// Place the fronds on the branches that carry them. The caller has decided
/// that fronds are enabled and there is a texture to draw them with
/// (TREE-GEN-031).
pub(super) fn build(
    inputs: &TreeInputs<'_>,
    choices: &Choices,
    skeleton: &Skeleton,
    spend: &mut Spend,
) -> Result<FrondMesh, Fallback> {
    let fronds = &inputs.definition.fronds;
    let limit = spend.limits.leaf_cards; // Reuse leaf card budget for fronds
    let mut mesh = FrondMesh::default();
    if fronds.maps.is_empty() {
        return Ok(mesh);
    }
    let last_level = inputs.definition.levels.len() - 1;
    let carriers = carriers(choices.carriers, skeleton, last_level);
    // The count is read as a branch count is (`Choices::count`).
    let on = carriers.iter().map(|&i| &skeleton.branches[i]);
    let shares = choices.shares(fronds.blades_per as f32, on, skeleton.unit);
    if total_of(&shares) > limit {
        return Err(Fallback::Budget {
            budget: Budget::LeafCards,
            limit: limit as u64,
        });
    }
    let first = 0.0; // Fronds start at branch base
    let last = 1.0; // Fronds go to branch tip

    for (&index, share) in carriers.iter().zip(shares) {
        let branch = &skeleton.branches[index];
        let carrier = branch.stream.child(FROND_STREAM);
        let turn = carrier.unit(Use::AzimuthOffset, 0) * TAU;
        for j in 0..share {
            let stream = carrier.child(j as u32);
            let place = (j as f32 + stream.unit(Use::Attach, 0)) / share as f32;
            let along = first + (last - first) * place;
            let _x = match choices.position {
                Position::InRange => place,
                Position::OnParent => along,
            };
            let pick = stream.unit(Use::LeafMap, 0) * fronds.maps.len() as f32;
            let map_index = (pick as usize).min(fronds.maps.len() - 1);
            let map = &fronds.maps[map_index];
            // Sizes are fractions of the tree's size, like lengths
            // (**reading**). Use size_factor from fronds settings.
            let size_factor = fronds.size_factor as f32 / 100.0; // Percentage
            let size = [1.0, 1.0].map(|s| s * skeleton.unit * size_factor);
            if !(size[0] > 0.0 && size[1] > 0.0) {
                continue;
            }
            spend.card()?;

            let (i, through) = branch.segment_at(along);
            let site = branch.spine[i].lerp(branch.spine[i + 1], through);
            let tangent = branch.direction(i);
            let azimuth = turn + j as f32 * GOLDEN_ANGLE;
            let outward = Quat::from_axis_angle(tangent, azimuth) * branch.across[i];

            // Fronds stand out from the branch, like leaves but with different orientation
            let offset_angle = (fronds.min_offset_angle as f32
                + (fronds.max_offset_angle as f32 - fronds.min_offset_angle as f32)
                    * stream.unit(Use::LeafTilt, 0))
                .to_radians();
            let up = (tangent * offset_angle.cos() + outward * offset_angle.sin())
                .normalize_or(tangent);
            let facing = (outward * offset_angle.cos() - tangent * offset_angle.sin())
                .normalize_or(outward);
            // Orientation variance turns the frond about its own up
            let spin =
                stream.signed(Use::LeafSpin, 0) * 0.5 * PI; // Half-turn variance
            let normal = Quat::from_axis_angle(up, spin) * facing;
            let placed = Placed {
                anchor: site,
                right: up.cross(normal).normalize_or(up.any_orthonormal_vector()),
                up,
                normal,
            };
            push_frond(&mut mesh, &placed, map, size);
            mesh.fronds.push(Frond {
                branch: index,
                along,
                map: map_index,
            });
        }
    }
    if !mesh.is_finite() {
        return Err(Fallback::NotFinite);
    }
    Ok(mesh)
}