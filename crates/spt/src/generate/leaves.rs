//! Leaf cards (`docs/engine/exal-trees.md` §8.4, steps 3 and 4). Each card is
//! a flat quad fixed to its branch: nothing about it follows the camera
//! (TREE-GEN-013). Every rule here is a **reading** or a **choice**.

use super::params::{LeafMap, Quad};
use super::random::Use;
use super::readings::{Carriers, Choices, LeafOffset, Position};
use super::skeleton::{GOLDEN_ANGLE, Skeleton, Spend, total_of};
use super::{Budget, Fallback, LeafShape, TreeInputs};
use byroredux_core::math::{Quat, Vec3};
use std::f32::consts::{PI, TAU};

/// Where a card's corners sit on it, as fractions from its left and bottom,
/// in the order a stored quad lists them.
const CORNERS: [[f32; 2]; 4] = [[1.0, 1.0], [0.0, 1.0], [0.0, 0.0], [1.0, 0.0]];
/// The two triangles: bottom left, bottom right, top right, then bottom left,
/// top right, top left.
const TRIANGLES: [u32; 6] = [2, 3, 0, 2, 0, 1];
/// The branch stream's child that leaf cards draw from. No branch has this
/// many children.
const LEAF_STREAM: u32 = u32::MAX;

/// Where one card came from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Card {
    /// Index of the branch carrying it.
    pub branch: usize,
    /// Where along that branch, 0 to 1.
    pub along: f32,
    /// Which leaf map it shows.
    pub map: usize,
}

/// The leaf cards of a variant: four vertices and two triangles each, in card
/// order. A card is drawn two-sided; its triangles' front faces along the
/// cross product of their first two edges.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeafMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// In the engine's texture space, V down.
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub cards: Vec<Card>,
}

impl LeafMesh {
    fn is_finite(&self) -> bool {
        self.positions.iter().flatten().all(|v| v.is_finite())
            && self.normals.iter().flatten().all(|v| v.is_finite())
            && self.uvs.iter().flatten().all(|v| v.is_finite())
    }
}

/// A stored quad counts V up from the bottom of the image; the engine counts
/// it down from the top (**reading**: on the white pine's leaf sheet, the
/// half-width quads pick out the half-width sprays only this way up).
fn engine_uv(region: &Quad, corner: usize) -> [f32; 2] {
    let [u, v] = region[corner];
    [u, 1.0 - v]
}

/// One card's frame: its attach point, the unit vectors to its right and up,
/// and its face normal.
struct Placed {
    anchor: Vec3,
    right: Vec3,
    up: Vec3,
    normal: Vec3,
}

fn push_card(
    mesh: &mut LeafMesh,
    placed: &Placed,
    map: &LeafMap,
    [width, height]: [f32; 2],
    curvature: f32,
) {
    let base = mesh.positions.len() as u32;
    for (corner, [x, y]) in CORNERS.into_iter().enumerate() {
        // The attach point is measured from the card's left and bottom.
        let offset = placed.right * ((x - map.origin[0]) * width)
            + placed.up * ((y - map.origin[1]) * height);
        // The normal leans from the face normal toward the corner by
        // atan(curvature) (TREE-GEN-007, **choice**).
        let outward = (placed.right * ((x - 0.5) * width) + placed.up * ((y - 0.5) * height))
            .normalize_or_zero();
        let normal = (placed.normal + outward * curvature).normalize_or(placed.normal);
        mesh.positions.push((placed.anchor + offset).to_array());
        mesh.normals.push(normal.to_array());
        mesh.uvs.push(engine_uv(&map.region, corner));
    }
    mesh.indices.extend(TRIANGLES.map(|i| base + i));
}

/// The record's leaf values, with anything not a number replaced.
fn sanitized(shape: LeafShape) -> LeafShape {
    let fallback = LeafShape::default();
    let finite = |v: f32, otherwise| if v.is_finite() { v } else { otherwise };
    LeafShape {
        curvature: finite(shape.curvature, fallback.curvature).max(0.0),
        min_angle: finite(shape.min_angle, fallback.min_angle).clamp(-180.0, 180.0),
        max_angle: finite(shape.max_angle, fallback.max_angle).clamp(-180.0, 180.0),
    }
}

/// The branches the leaf count is shared among (`Choices::carriers`). A
/// definition with no level above the trunk puts its leaves on the trunk.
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

/// Place the cards on the branches that carry leaves. The caller has decided
/// that foliage is enabled.
pub(super) fn build(
    inputs: &TreeInputs<'_>,
    choices: &Choices,
    skeleton: &Skeleton,
    spend: &mut Spend,
) -> Result<LeafMesh, Fallback> {
    let foliage = &inputs.definition.foliage;
    let limit = spend.limits.leaf_cards;
    let mut mesh = LeafMesh::default();
    if foliage.maps.is_empty() {
        return Ok(mesh);
    }
    let shape = sanitized(inputs.leaf);
    let last_level = inputs.definition.levels.len() - 1;
    let carriers = carriers(choices.carriers, skeleton, last_level);
    let lengths: Vec<f32> = carriers
        .iter()
        .map(|&i| skeleton.branches[i].length)
        .collect();
    // The count is read as a branch count is (`Choices::count`, #7460).
    let shares = choices.shares(foliage.placement.count, &lengths, skeleton.unit);
    if total_of(&shares) > limit {
        return Err(Fallback::Budget {
            budget: Budget::LeafCards,
            limit: limit as u64,
        });
    }
    let first = foliage.placement.first.clamp(0.0, 1.0);
    let last = foliage.placement.last.clamp(first, 1.0);

    for (&index, share) in carriers.iter().zip(shares) {
        let branch = &skeleton.branches[index];
        let carrier = branch.stream.child(LEAF_STREAM);
        let turn = carrier.unit(Use::AzimuthOffset, 0) * TAU;
        for j in 0..share {
            let stream = carrier.child(j as u32);
            let place = (j as f32 + stream.unit(Use::Attach, 0)) / share as f32;
            let along = first + (last - first) * place;
            let x = match choices.position {
                Position::InRange => place,
                Position::OnParent => along,
            };
            let pick = stream.unit(Use::LeafMap, 0) * foliage.maps.len() as f32;
            let map_index = (pick as usize).min(foliage.maps.len() - 1);
            let map = &foliage.maps[map_index];
            // Sizes are fractions of the tree's size, like lengths
            // (**reading**).
            let size = map.size.map(|s| s * skeleton.unit);
            if !(size[0] > 0.0 && size[1] > 0.0) {
                continue;
            }
            spend.card()?;

            let (i, through) = branch.segment_at(along);
            let site = branch.spine[i].lerp(branch.spine[i + 1], through);
            let tangent = branch.direction(i);
            let azimuth = turn + j as f32 * GOLDEN_ANGLE;
            let outward = Quat::from_axis_angle(tangent, azimuth) * branch.across[i];
            let distance = match choices.leaf_offset {
                LeafOffset::None => 0.0,
                LeafOffset::Outward => {
                    let spread = stream.signed(Use::LeafDistance, 0);
                    choices.value(&foliage.distance, x, spread) * skeleton.unit
                }
            };
            // The card's up leans from along the branch to straight out by
            // the tilt, and the card faces away from the branch.
            let tilt = (shape.min_angle
                + (shape.max_angle - shape.min_angle) * stream.unit(Use::LeafTilt, 0))
            .to_radians();
            let up = (tangent * tilt.cos() + outward * tilt.sin()).normalize_or(tangent);
            let facing = (outward * tilt.cos() - tangent * tilt.sin()).normalize_or(outward);
            // The orientation variance turns the card about its own up, as a
            // share of a half turn either way.
            let spin =
                stream.signed(Use::LeafSpin, 0) * map.orientation_variance.clamp(0.0, 1.0) * PI;
            let normal = Quat::from_axis_angle(up, spin) * facing;
            let placed = Placed {
                anchor: site + outward * distance,
                right: up.cross(normal).normalize_or(up.any_orthonormal_vector()),
                up,
                normal,
            };
            push_card(&mut mesh, &placed, map, size, shape.curvature);
            mesh.cards.push(Card {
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
