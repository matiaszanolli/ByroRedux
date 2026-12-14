//! Generator tests on synthetic definitions (TREE-VER-004): no game data.

// With `test-support` and no `cfg(test)` only the definition builder is used.
#![cfg_attr(not(test), allow(dead_code, unused_imports))]

use super::params::Quad;
use super::*;
use crate::level::{LEVEL_CLOSE, LEVEL_OPEN};
use crate::parser::parse_spt;
use crate::version::MAGIC_HEAD;
use byroredux_core::math::Vec3;
use std::collections::BTreeSet;

/// A curve that is `value` everywhere, give or take `spread`.
fn flat(value: f32, spread: f32) -> String {
    format!("BezierSpline {value} {value} {spread} {{ 2 0 1 1 0 0.1 1 1 1 0 0.1 }}")
}

/// A profile running from `base` at the foot to `tip`.
fn profile(base: f32, tip: f32) -> String {
    format!("BezierSpline 0 1 0 {{ 2 0 {base} 1 0 0.01 1 {tip} 1 0 0.01 }}")
}

#[derive(Debug, Clone)]
struct Level {
    disturbance: String,
    gravity: String,
    gravity_profile: String,
    length: String,
    radius: String,
    radius_profile: String,
    start_angle: String,
    sides: u32,
    segments: u32,
    /// First, last and count of the **next** level's children: 6010–6012 as
    /// the file stores them.
    next: [f32; 3],
}

/// A definition as written to bytes. The last level is the leaf block.
#[derive(Debug, Clone)]
pub(crate) struct Synth {
    size: f32,
    size_variance: f32,
    levels: Vec<Level>,
    flare_count: u32,
    leaf_maps: Vec<SynthMap>,
    /// One per leaf map, or none.
    quads: Vec<Quad>,
    fronds_enabled: u8,
    frond_map: String,
    frond_quads: Vec<Quad>,
    // Frond parameters (TREE-GEN-004).
    frond_level: u32,
    frond_blades: u32,
    frond_blades_per: u32,
    frond_profile_curve: String,
    frond_profile_segments: u32,
    frond_lod_count: u32,
    frond_lod_max_area: u32,
    frond_lod_min_area: u32,
    frond_lod_fuzziness: u32,
    frond_lod_retention: u32,
    frond_size_factor: u32,
    frond_min_offset_angle: u32,
    frond_max_offset_angle: u32,
    frond_min_length_segments: u32,
    frond_min_profile_segments: u32,
    /// The record and archive side of [`TreeInputs`].
    leaf: LeafShape,
    textures: TextureSources,
    /// `(tag, raw payload)` written in place of the usual 4-byte value.
    overrides: Vec<(u32, u32)>,
}

#[derive(Debug, Clone, Copy)]
struct SynthMap {
    variance: f32,
    origin: [f32; 3],
    size: [f32; 3],
}

const LEFT_HALF: Quad = [[0.5, 1.0], [0.0, 1.0], [0.0, 0.0], [0.5, 0.0]];
const TOP_RIGHT: Quad = [[1.0, 1.0], [0.5, 1.0], [0.5, 0.5], [1.0, 0.5]];

fn level(length: f32, radius: f32, next: [f32; 3]) -> Level {
    Level {
        disturbance: flat(4.0, 0.0),
        gravity: flat(0.2, 0.0),
        gravity_profile: flat(1.0, 0.0),
        length: flat(length, 0.0),
        radius: flat(radius, 0.0),
        radius_profile: profile(1.0, 0.5),
        start_angle: flat(50.0, 0.0),
        sides: 6,
        segments: 6,
        next,
    }
}

impl Synth {
    /// A trunk, two branch levels and the leaf block. Each level is thin
    /// enough that its parent never limits its radius.
    pub(crate) fn tree() -> Self {
        Self {
            size: 100.0,
            size_variance: 0.0,
            levels: vec![
                level(0.8, 0.05, [0.3, 0.9, 8.0]),
                level(0.3, 0.01, [0.2, 0.8, 24.0]),
                level(0.1, 0.002, [0.0, 1.0, 100.0]),
                level(0.01, 0.001, [0.0, 1.0, 0.0]),
            ],
            flare_count: 0,
            leaf_maps: vec![
                SynthMap {
                    variance: 0.2,
                    origin: [0.5, 0.2, 0.0],
                    size: [0.1, 0.06, 0.0],
                },
                SynthMap {
                    variance: 0.4,
                    origin: [0.4, 0.5, 0.0],
                    size: [0.08, 0.08, 0.0],
                },
            ],
            quads: vec![LEFT_HALF, TOP_RIGHT],
            fronds_enabled: 0,
            frond_map: "Frond.tga".to_owned(),
            frond_quads: Vec::new(),
            // Frond parameters (TREE-GEN-004).
            frond_level: 2,
            frond_blades: 1,
            frond_blades_per: 1,
            frond_profile_curve: profile(0.0, 1.0),
            frond_profile_segments: 8,
            frond_lod_count: 0,
            frond_lod_max_area: 0,
            frond_lod_min_area: 0,
            frond_lod_fuzziness: 0,
            frond_lod_retention: 0,
            frond_size_factor: 100,
            frond_min_offset_angle: 45,
            frond_max_offset_angle: 90,
            frond_min_length_segments: 2,
            frond_min_profile_segments: 4,
            leaf: LeafShape::default(),
            textures: TextureSources {
                bark: true,
                foliage: true,
                fronds: false,
            },
            overrides: Vec::new(),
        }
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut out = MAGIC_HEAD.to_vec();
        let word = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
        let value = |out: &mut Vec<u8>, tag: u32, v: u32| {
            let v = self
                .overrides
                .iter()
                .find(|o| o.0 == tag)
                .map_or(v, |o| o.1);
            word(out, tag);
            word(out, v);
        };
        let float = |out: &mut Vec<u8>, tag: u32, v: f32| value(out, tag, v.to_bits());
        let flag = |out: &mut Vec<u8>, tag: u32, v: u8| {
            word(out, tag);
            out.push(v);
        };
        let text = |out: &mut Vec<u8>, tag: u32, v: &str| {
            word(out, tag);
            word(out, v.len() as u32);
            out.extend_from_slice(v.as_bytes());
        };
        text(&mut out, 2000, "C:\\Trees\\Bark.tga");
        value(&mut out, 2005, 1234);
        value(&mut out, 1014, self.levels.len() as u32);
        float(&mut out, 2006, self.size);
        float(&mut out, 2007, self.size_variance);
        value(&mut out, 1006, self.leaf_maps.len() as u32);
        let floats = |out: &mut Vec<u8>, tag: u32, values: &[f32]| {
            word(out, tag);
            for v in values {
                word(out, v.to_bits());
            }
        };
        for map in &self.leaf_maps {
            float(&mut out, 4002, map.variance);
            floats(&mut out, 4004, &map.origin);
            floats(&mut out, 4005, &map.size);
        }
        for (tag, quads) in [(10002, &self.quads), (10004, &self.frond_quads)] {
            word(&mut out, tag);
            word(&mut out, quads.len() as u32);
            for c in quads.iter().flatten().flatten() {
                word(&mut out, c.to_bits());
            }
        }
        flag(&mut out, 13007, self.fronds_enabled);
        text(&mut out, 14002, &self.frond_map);
        // Frond parameters (TREE-GEN-004).
        value(&mut out, 13002, self.frond_level);
        value(&mut out, 13003, self.frond_blades);
        value(&mut out, 13004, self.frond_blades_per);
        text(&mut out, 13005, &self.frond_profile_curve);
        value(&mut out, 13006, self.frond_profile_segments);
        value(&mut out, 13009, self.frond_lod_count);
        value(&mut out, 13010, self.frond_lod_max_area);
        value(&mut out, 13011, self.frond_lod_min_area);
        value(&mut out, 13012, self.frond_lod_fuzziness);
        value(&mut out, 13013, self.frond_lod_retention);
        value(&mut out, 14004, self.frond_size_factor);
        value(&mut out, 14005, self.frond_min_offset_angle);
        value(&mut out, 14006, self.frond_max_offset_angle);
        value(&mut out, 14007, self.frond_min_length_segments);
        value(&mut out, 14008, self.frond_min_profile_segments);
        for l in &self.levels {
            word(&mut out, LEVEL_OPEN);
            text(&mut out, 6000, &l.disturbance);
            text(&mut out, 6001, &l.gravity);
            text(&mut out, 6002, "");
            text(&mut out, 6003, "");
            text(&mut out, 6004, &l.length);
            text(&mut out, 6005, &l.radius);
            text(&mut out, 6006, &l.radius_profile);
            text(&mut out, 6007, &l.start_angle);
            value(&mut out, 6008, l.sides);
            value(&mut out, 6009, l.segments);
            for (tag, v) in [6010, 6011, 6012].into_iter().zip(l.next) {
                float(&mut out, tag, v);
            }
            float(&mut out, 6013, 1.0);
            float(&mut out, 6014, 3.0);
            flag(&mut out, 6015, 1);
            flag(&mut out, 6016, 0);
            text(&mut out, 6017, &l.gravity_profile);
            word(&mut out, LEVEL_CLOSE);
        }
        for _ in &self.levels {
            flag(&mut out, 15002, 1);
            float(&mut out, 15003, 0.5);
        }
        for _ in &self.levels {
            value(&mut out, 16003, self.flare_count);
            for (tag, v) in (16004..=16012).zip([1.0, 40.0, 5.0, 1.0, 0.8, 0.1, 0.2, 0.0, 2.0]) {
                float(&mut out, tag, v);
            }
        }
        value(&mut out, 16013, 7);
        out
    }

    fn read(&self) -> Result<DefinitionRead, Fallback> {
        let scene = parse_spt(&self.bytes()).expect("magic");
        Definition::read(&scene, Limits::FULL.levels)
    }

    fn inputs<'a>(&self, definition: &'a Definition, seed: u32) -> TreeInputs<'a> {
        TreeInputs {
            definition,
            seed,
            leaf: self.leaf,
            textures: self.textures,
        }
    }

    fn generate(&self, seed: u32) -> Result<Tree, Fallback> {
        let definition = self.read()?.definition;
        generate(
            &self.inputs(&definition, seed),
            &Choices::default(),
            &Limits::FULL,
        )
    }

    pub(crate) fn tree_at(&self, seed: u32) -> Tree {
        self.generate(seed).expect("generates")
    }
}

/// Every byte of the vertex and index buffers, bark then leaves.
fn bytes_of(tree: &Tree) -> Vec<u8> {
    let (bark, leaves) = (&tree.bark, &tree.leaves);
    let floats = bark
        .positions
        .iter()
        .flatten()
        .chain(bark.normals.iter().flatten())
        .chain(bark.uvs.iter().flatten())
        .chain(leaves.positions.iter().flatten())
        .chain(leaves.normals.iter().flatten())
        .chain(leaves.uvs.iter().flatten());
    floats
        .map(|f| f.to_bits())
        .chain(bark.indices.iter().copied())
        .chain(leaves.indices.iter().copied())
        .flat_map(u32::to_le_bytes)
        .collect()
}

#[test]
fn every_parameter_in_the_table_is_read_and_nothing_else() {
    let read = Synth::tree().read().expect("reads");
    let taken: BTreeSet<u32> = read.reads.iter().map(|r| r.param.tag).collect();
    let listed: BTreeSet<u32> = PARAMS.iter().map(|p| p.tag).collect();
    assert_eq!(taken, listed);
    assert_eq!(listed.len(), PARAMS.len(), "a tag is listed twice");
    assert!(PARAMS.iter().all(|p| !p.name().is_empty()));
    // The leaf block is not a branch level: it gives the leaves' distance.
    assert_eq!(read.definition.levels.len(), 3);
    assert_eq!(read.reads.iter().filter(|r| r.param.tag == 6004).count(), 4);
    assert_eq!(read.definition.foliage.placement.count, 100.0);
    assert_eq!(read.definition.foliage.maps.len(), 2);
    assert_eq!(read.textures.bark, "C:\\Trees\\Bark.tga");
    // Frond maps are only included when fronds are enabled (TREE-GEN-031).
    assert_eq!(read.textures.frond_maps, Vec::<String>::new());
    assert_eq!(read.main_seed, 1234);
    // Children come from the block before.
    let counts: Vec<_> = read
        .definition
        .levels
        .iter()
        .map(|l| l.children.map(|c| c.count))
        .collect();
    assert_eq!(counts, [None, Some(8.0), Some(24.0)]);
}

#[test]
fn a_tree_has_a_trunk_and_the_counted_branches() {
    let tree = Synth::tree().tree_at(1);
    let per_level = |k| tree.branches.iter().filter(|b| b.level == k).count();
    assert_eq!([per_level(0), per_level(1), per_level(2)], [1, 8, 24]);
    let trunk = &tree.branches[0];
    assert_eq!(trunk.spine[0], Vec3::ZERO, "the foot is at the origin");
    assert_eq!(trunk.direction(0), Vec3::Y, "and starts straight up");
    for branch in &tree.branches[1..] {
        let parent = &tree.branches[branch.parent.expect("a child")];
        assert_eq!(parent.level, branch.level - 1);
        let (i, through) = parent.segment_at(branch.attach);
        let on_parent = parent.spine[i].lerp(parent.spine[i + 1], through);
        assert!(branch.spine[0].distance(on_parent) < 1e-4);
    }
    assert_eq!(tree.bark.levels.len(), 3);
}

/// Every triangle of a bark mesh with any area faces outward. Returns how
/// many were checked.
fn assert_faces_out(mesh: &BarkMesh) -> usize {
    let at = |i: u32| Vec3::from_array(mesh.positions[i as usize]);
    let normal = |i: u32| Vec3::from_array(mesh.normals[i as usize]);
    let mut checked = 0;
    for tri in mesh.indices.as_chunks::<3>().0 {
        let face = (at(tri[1]) - at(tri[0])).cross(at(tri[2]) - at(tri[0]));
        if face.length() < 1e-9 {
            continue;
        }
        // A cap's centre has the axis as its normal, square to the ring's; use
        // it there. On the side, the three radial normals point outward.
        let cap = normal(tri[2]).dot(normal(tri[0])).abs() < 0.25;
        let out = if cap {
            normal(tri[2])
        } else {
            normal(tri[0]) + normal(tri[1]) + normal(tri[2])
        };
        assert!(face.dot(out) > 0.0, "{tri:?}");
        checked += 1;
    }
    checked
}

#[test]
fn every_triangle_faces_out_of_its_tube() {
    let mut synth = Synth::tree();
    synth.flare_count = 4;
    let checked = assert_faces_out(&synth.tree_at(3).bark);
    assert!(checked > 500, "{checked}");
}

#[test]
fn a_tip_that_tapers_to_nothing_still_builds() {
    let mut synth = Synth::tree();
    for level in &mut synth.levels {
        level.radius_profile = profile(1.0, 0.0);
    }
    let tree = synth.tree_at(1);
    assert_eq!(tree.branches[0].radii.last(), Some(&0.0));
}

/// The property of one level a row of `exal-trees.md` §9 measures, which must
/// rise when the setting does.
type Measure = fn(&Tree, usize) -> f64;
/// Raise one setting of level `k`.
type Raise = fn(&mut Synth, usize);

fn at_level(tree: &Tree, k: usize) -> Vec<&Branch> {
    tree.branches.iter().filter(|b| b.level == k).collect()
}

fn mean(tree: &Tree, k: usize, of: impl Fn(&Tree, &Branch) -> f32) -> f64 {
    let values: Vec<f32> = at_level(tree, k).iter().map(|b| of(tree, b)).collect();
    assert!(!values.is_empty(), "no branch at level {k}");
    values.iter().map(|&v| f64::from(v)).sum::<f64>() / values.len() as f64
}

fn elevation(direction: Vec3) -> f32 {
    direction.y.clamp(-1.0, 1.0).asin()
}

struct Row {
    name: &'static str,
    /// The lowest level the row applies to: the trunk has no count,
    /// placement or start angle.
    from: usize,
    raise: Raise,
    measure: Measure,
    /// Settings held still so the row's property is only its own.
    quiet: fn(&mut Synth),
}

fn untouched(_: &mut Synth) {}

fn no_turning(synth: &mut Synth) {
    for level in &mut synth.levels {
        level.disturbance = flat(0.0, 0.0);
        level.gravity = flat(0.0, 0.0);
    }
}

fn gravity_only(synth: &mut Synth) {
    for level in &mut synth.levels {
        level.disturbance = flat(0.0, 0.0);
        level.start_angle = flat(80.0, 0.0);
    }
}

fn disturbance_only(synth: &mut Synth) {
    for level in &mut synth.levels {
        level.gravity = flat(0.0, 0.0);
    }
}

const ROWS: [Row; 11] = [
    Row {
        name: "branch count (6012)",
        from: 1,
        raise: |s, k| s.levels[k - 1].next[2] += 5.0,
        measure: |t, k| at_level(t, k).len() as f64,
        quiet: untouched,
    },
    Row {
        name: "first placement (6010)",
        from: 1,
        raise: |s, k| s.levels[k - 1].next[0] += 0.2,
        measure: |t, k| {
            at_level(t, k)
                .iter()
                .map(|b| f64::from(b.attach))
                .fold(f64::INFINITY, f64::min)
        },
        quiet: untouched,
    },
    Row {
        name: "last placement (6011)",
        from: 1,
        raise: |s, k| s.levels[k - 1].next[1] += 0.09,
        measure: |t, k| {
            at_level(t, k)
                .iter()
                .map(|b| f64::from(b.attach))
                .fold(0.0, f64::max)
        },
        quiet: untouched,
    },
    Row {
        name: "length (6004)",
        from: 0,
        raise: |s, k| s.levels[k].length = flat([1.0, 0.4, 0.15][k], 0.0),
        measure: |t, k| mean(t, k, |_, b| b.length),
        quiet: untouched,
    },
    Row {
        name: "radius (6005)",
        from: 0,
        raise: |s, k| s.levels[k].radius = flat([0.06, 0.015, 0.0025][k], 0.0),
        measure: |t, k| mean(t, k, |_, b| b.radii[0]),
        quiet: untouched,
    },
    Row {
        name: "taper (6006 at the tip)",
        from: 0,
        raise: |s, k| s.levels[k].radius_profile = profile(1.0, 0.8),
        measure: |t, k| mean(t, k, |_, b| b.radii[b.segments()] / b.radii[0]),
        quiet: untouched,
    },
    Row {
        name: "start angle (6007)",
        from: 1,
        raise: |s, k| s.levels[k].start_angle = flat(75.0, 0.0),
        measure: |t, k| {
            mean(t, k, |t, b| {
                let parent = &t.branches[b.parent.expect("a child")];
                let (i, _) = parent.segment_at(b.attach);
                b.direction(0).angle_between(parent.direction(i))
            })
        },
        quiet: untouched,
    },
    Row {
        name: "gravity (6001)",
        from: 1,
        raise: |s, k| s.levels[k].gravity = flat(0.6, 0.0),
        measure: |t, k| {
            mean(t, k, |_, b| {
                elevation(b.direction(b.segments() - 1)) - elevation(b.direction(0))
            })
        },
        quiet: gravity_only,
    },
    Row {
        name: "disturbance (6000)",
        from: 0,
        raise: |s, k| s.levels[k].disturbance = flat(20.0, 0.0),
        measure: |t, k| {
            mean(t, k, |_, b| {
                (1..b.segments())
                    .map(|i| b.direction(i).angle_between(b.direction(i - 1)))
                    .sum::<f32>()
                    / (b.segments() - 1) as f32
            })
        },
        quiet: disturbance_only,
    },
    Row {
        name: "ring resolution (6008)",
        from: 0,
        raise: |s, k| s.levels[k].sides += 3,
        measure: |t, k| {
            let branches = at_level(t, k);
            let rings: usize = branches.iter().map(|b| b.spine.len()).sum();
            let vertices = t.bark.levels[k].vertices.len() - 2 * branches.len();
            vertices as f64 / rings as f64
        },
        quiet: no_turning,
    },
    Row {
        name: "length resolution (6009)",
        from: 0,
        raise: |s, k| s.levels[k].segments += 3,
        measure: |t, k| mean(t, k, |_, b| b.spine.len() as f32),
        quiet: untouched,
    },
];

/// TREE-GEN-002. A trunk has no gravity row of its own to measure (it starts
/// upright), so gravity is tested from level 1.
#[test]
fn each_setting_moves_its_property_and_leaves_lower_levels_alone() {
    for row in &ROWS {
        for k in row.from..3 {
            let mut base = Synth::tree();
            (row.quiet)(&mut base);
            let mut raised = base.clone();
            (row.raise)(&mut raised, k);
            let (before, after) = (base.tree_at(11), raised.tree_at(11));
            let (a, b) = ((row.measure)(&before, k), (row.measure)(&after, k));
            assert!(b > a + 1e-6, "{} at level {k}: {a} -> {b}", row.name);

            for lower in 0..k {
                assert_eq!(
                    at_level(&before, lower),
                    at_level(&after, lower),
                    "{} at level {k} changed level {lower}",
                    row.name
                );
            }
            if k > 0 {
                let end = &before.bark.levels[k - 1];
                assert_eq!(end, &after.bark.levels[k - 1], "{}", row.name);
                let (vertices, indices) = (end.vertices.end, end.indices.end);
                assert_eq!(
                    before.bark.positions[..vertices],
                    after.bark.positions[..vertices]
                );
                assert_eq!(
                    before.bark.normals[..vertices],
                    after.bark.normals[..vertices]
                );
                assert_eq!(before.bark.uvs[..vertices], after.bark.uvs[..vertices]);
                assert_eq!(
                    before.bark.indices[..indices],
                    after.bark.indices[..indices]
                );
            }
        }
    }
}

#[test]
fn flare_reshapes_the_foot_of_the_trunk_only() {
    let plain = Synth::tree();
    let mut flared = plain.clone();
    flared.flare_count = 3;
    let (a, b) = (plain.tree_at(5).bark, flared.tree_at(5).bark);
    assert_eq!(a.positions.len(), b.positions.len());
    let ring = 6 + 1;
    assert_ne!(a.positions[..ring], b.positions[..ring], "the foot flares");
    let trunk = a.levels[0].vertices.end;
    // The flare's length is at most 0.4 of the trunk: its top rings and both
    // cap centres are untouched, and so is every branch.
    assert_eq!(a.positions[4 * ring..], b.positions[4 * ring..]);
    assert!(trunk > 4 * ring);
}

#[test]
fn the_same_inputs_give_the_same_bytes_on_any_thread() {
    let mut synth = Synth::tree();
    synth.size_variance = 10.0;
    synth.flare_count = 3;
    for level in &mut synth.levels {
        level.length = flat(0.3, 0.1);
        level.gravity = flat(0.3, 0.2);
        level.disturbance = flat(5.0, 20.0);
    }
    let alone = bytes_of(&synth.tree_at(42));
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| bytes_of(&synth.tree_at(42))))
            .collect();
        for thread in threads {
            assert_eq!(thread.join().expect("thread"), alone);
        }
    });
    assert_ne!(bytes_of(&synth.tree_at(43)), alone, "the seed matters");
}

/// FNV-1a, to compare buffers between processes.
fn digest(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// TREE-GEN-001 across processes: this test runs itself again in a child
/// process and compares the digest the child prints.
#[test]
fn the_same_inputs_give_the_same_bytes_in_another_process() {
    const CHILD: &str = "BYRO_SPT_TREE_DIGEST_CHILD";
    const PREFIX: &str = "tree digest: ";
    let mut synth = Synth::tree();
    synth.flare_count = 5;
    synth.levels[1].disturbance = flat(8.0, 20.0);
    let ours = format!("{PREFIX}{:016x}", digest(&bytes_of(&synth.tree_at(9))));
    if std::env::var_os(CHILD).is_some() {
        println!("{ours}");
        return;
    }
    let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "generate::tests::the_same_inputs_give_the_same_bytes_in_another_process",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .output()
        .expect("run the test binary again");
    let printed = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{printed}");
    assert!(
        printed.lines().any(|line| line.ends_with(&ours)),
        "child did not print `{ours}`:\n{printed}"
    );
}

fn budget(result: Result<Tree, Fallback>) -> Budget {
    match result {
        Err(Fallback::Budget { budget, .. }) => budget,
        other => panic!("not over a budget: {other:?}"),
    }
}

/// The synthetic tree, seed 1, under other limits.
fn limited(limits: Limits) -> Result<Tree, Fallback> {
    let synth = Synth::tree();
    let definition = synth.read().expect("reads").definition;
    generate(&synth.inputs(&definition, 1), &Choices::default(), &limits)
}

fn triangles_of(tree: &Tree) -> usize {
    (tree.bark.indices.len() + tree.leaves.indices.len()) / 3
}

/// Triangles of each level of the bark.
fn level_triangles(tree: &Tree) -> Vec<usize> {
    tree.bark
        .levels
        .iter()
        .map(|l| l.indices.len() / 3)
        .collect()
}

/// A variant over its budget only in the detail of its wood is drawn leaner:
/// end caps above the trunk first, then the deepest level, the trunk last.
/// Its branches and leaves are the ones it grew.
#[test]
fn a_variant_over_budget_loses_wood_detail_from_the_thinnest_level_up() {
    let full = limited(Limits::FULL).expect("fits");
    // One trunk, 8 limbs and 24 twigs, each 6 sides by 6 segments, closed.
    assert_eq!(level_triangles(&full), [84, 8 * 84, 24 * 84]);
    let with = |triangles: usize| {
        let tree = limited(Limits {
            triangles,
            ..Limits::FULL
        })
        .expect("thins to fit");
        assert!(triangles_of(&tree) <= triangles, "{triangles}");
        assert_eq!(tree.branches, full.branches);
        assert_eq!(tree.leaves, full.leaves);
        assert_faces_out(&tree.bark);
        tree
    };
    let all = triangles_of(&full);
    assert_eq!(all, 2972);

    // One too many: the twigs' caps go, and nothing else.
    let capless = with(all - 1);
    assert_eq!(level_triangles(&capless), [84, 8 * 84, 24 * 72]);
    let trunk = capless.bark.levels[0].vertices.clone();
    assert_eq!(
        capless.bark.positions[trunk.clone()],
        full.bark.positions[trunk.clone()]
    );

    // Past both levels' caps, the twigs' ring sides are halved.
    let rounder = with(all - 24 * 12 - 8 * 12 - 1);
    assert_eq!(level_triangles(&rounder), [84, 8 * 72, 24 * 36]);

    // Then the twigs' segments, one at a time, before the limbs give any.
    let shorter = with(triangles_of(&rounder) - 1);
    assert_eq!(level_triangles(&shorter), [84, 8 * 72, 24 * 30]);

    // The leanest: every tube still runs from its branch's foot to its tip.
    let lean = with(404);
    assert_eq!(level_triangles(&lean), [12, 8 * 6, 24 * 6]);
    let mut first = 0;
    for branch in &lean.branches {
        for (ring, joint) in [(0, 0), (1, branch.segments())] {
            let corners = &lean.bark.positions[first + 4 * ring..][..3];
            let centre = corners.iter().map(|&p| Vec3::from_array(p)).sum::<Vec3>() / 3.0;
            assert!(centre.distance(branch.spine[joint]) < 1e-3);
        }
        first += if branch.level == 0 { 10 } else { 8 };
    }
    assert_eq!(first, lean.bark.positions.len());

    // A trunk the file asks to be absurdly round is drawn within the budget.
    let mut round = Synth::tree();
    round.levels[0].sides = u32::MAX;
    let tree = round.tree_at(1);
    assert!(triangles_of(&tree) <= Limits::FULL.triangles);
    assert!(tree.bark.positions.len() + tree.leaves.positions.len() <= Limits::FULL.vertices);
}

/// TREE-GEN-020: each budget ends as a Fallback that names it, and the
/// message does too.
#[test]
fn passing_a_budget_is_a_fallback_naming_it() {
    let mut many = Synth::tree();
    many.levels[1].next[2] = 1e9;
    assert_eq!(budget(many.generate(1)), Budget::Branches);

    let mut long = Synth::tree();
    long.levels[2].segments = u32::MAX;
    assert_eq!(budget(long.generate(1)), Budget::Vertices);

    let mut leafy = Synth::tree();
    leafy.levels[2].next[2] = 1e9;
    assert_eq!(budget(leafy.generate(1)), Budget::LeafCards);

    // Leaf cards spend from the same budgets as the bark, and come first.
    let no_cards = Limits {
        vertices: 399,
        ..Limits::FULL
    };
    assert_eq!(budget(limited(no_cards)), Budget::Vertices);
    // The leanest bark: 33 tubes of three sides and one segment, the trunk's
    // alone capped, beside the 100 cards.
    let leanest = Limits {
        vertices: 400 + 33 * 8 + 2,
        triangles: 200 + 33 * 6 + 6,
        ..Limits::FULL
    };
    assert!(limited(leanest).is_ok());
    let vertices = Limits {
        vertices: leanest.vertices - 1,
        ..leanest
    };
    assert_eq!(budget(limited(vertices)), Budget::Vertices);
    let triangles = Limits {
        triangles: leanest.triangles - 1,
        ..leanest
    };
    let over = limited(triangles);
    assert_eq!(budget(over.clone()), Budget::Triangles);
    assert_eq!(
        over.expect_err("over").to_string(),
        "over the Triangles budget of 403"
    );

    let mut deep = Synth::tree();
    while deep.levels.len() < 9 {
        deep.levels.insert(1, level(0.1, 0.001, [0.0, 1.0, 1.0]));
    }
    assert_eq!(budget(deep.generate(1)), Budget::Levels);
    // And again when a definition read under a looser limit is generated.
    let scene = parse_spt(&deep.bytes()).expect("magic");
    let loose = Definition::read(&scene, 20).expect("reads").definition;
    let inputs = deep.inputs(&loose, 1);
    assert_eq!(
        budget(generate(&inputs, &Choices::default(), &Limits::FULL)),
        Budget::Levels
    );
}

/// TREE-DEC-010: a definition the walker cannot finish is a Fallback naming
/// the tag, never a tree built from the part that was read.
#[test]
fn a_walk_that_stopped_is_a_fallback_naming_the_tag() {
    let mut bytes = Synth::tree().bytes();
    bytes.extend_from_slice(&23_002u32.to_le_bytes());
    let scene = parse_spt(&bytes).expect("magic");
    let fallback = Definition::read(&scene, Limits::FULL.levels).expect_err("stopped");
    assert!(matches!(fallback, Fallback::Stopped(_)), "{fallback:?}");
    assert!(fallback.to_string().contains("23002"), "{fallback}");
}

fn assert_finite_or_fallback(synth: &Synth, what: &str) {
    if let Ok(tree) = synth.generate(1) {
        let (bark, leaves) = (&tree.bark, &tree.leaves);
        for (positions, normals, uvs, indices) in [
            (&bark.positions, &bark.normals, &bark.uvs, &bark.indices),
            (
                &leaves.positions,
                &leaves.normals,
                &leaves.uvs,
                &leaves.indices,
            ),
        ] {
            assert!(
                positions.iter().flatten().all(|v| v.is_finite())
                    && normals.iter().flatten().all(|v| v.is_finite())
                    && uvs.iter().flatten().all(|v| v.is_finite()),
                "{what}: a number that is not finite"
            );
            let in_range = |&i: &u32| (i as usize) < positions.len();
            assert!(indices.iter().all(in_range), "{what}");
        }
        let vertices = bark.positions.len() + leaves.positions.len();
        assert!(vertices <= Limits::FULL.vertices, "{what}");
        let indices = bark.indices.len() + leaves.indices.len();
        assert!(indices <= 3 * Limits::FULL.triangles, "{what}");
    }
}

/// TREE-GEN-012: every parameter set to extreme values, and every curve to
/// extreme numbers, never panics and never emits a non-finite vertex.
#[test]
fn hostile_values_never_panic_or_emit_a_non_finite_vertex() {
    let floats = [
        0.0,
        -1.0,
        1.0e-45,
        1.0e30,
        -1.0e30,
        f32::MAX,
        f32::MIN,
        f32::INFINITY,
        f32::NAN,
    ];
    let words: Vec<u32> = floats
        .iter()
        .map(|f| f.to_bits())
        .chain([0, 1, 33, 100_000, u32::MAX - 1, u32::MAX])
        .collect();
    let mut flared = Synth::tree();
    flared.flare_count = 3;
    for param in PARAMS {
        for &word in &words {
            let mut synth = flared.clone();
            synth.overrides.push((param.tag, word));
            assert_finite_or_fallback(&synth, &format!("tag {} = {word:#x}", param.tag));
        }
    }
    let numbers = [
        "0", "-1", "1e30", "-1e30", "3.4e38", "-3.4e38", "1e-45", "1e9",
    ];
    // The values that are not single words: leaf origins and sizes, quad
    // corners and the record's `CNAM`.
    for &f in &floats {
        for field in 0..4 {
            let mut synth = flared.clone();
            match field {
                0 => synth.leaf_maps[0].origin = [f; 3],
                1 => synth.leaf_maps.iter_mut().for_each(|m| m.size = [f; 3]),
                2 => synth.quads = vec![[[f; 2]; 4]; 2],
                _ => {
                    synth.leaf = LeafShape {
                        curvature: f,
                        min_angle: f,
                        max_angle: -f,
                    }
                }
            }
            assert_finite_or_fallback(&synth, &format!("leaf field {field} = {f}"));
        }
    }
    let curve_fields: [fn(&mut Level) -> &mut String; 7] = [
        |l| &mut l.disturbance,
        |l| &mut l.gravity,
        |l| &mut l.gravity_profile,
        |l| &mut l.length,
        |l| &mut l.radius,
        |l| &mut l.radius_profile,
        |l| &mut l.start_angle,
    ];
    for field in curve_fields {
        for &n in &numbers {
            for text in [
                format!("BezierSpline {n} {n} {n} {{ 2 0 1 1 0 0.1 1 1 1 0 0.1 }}"),
                format!("BezierSpline 0 1 0 {{ 2 {n} {n} {n} {n} {n} {n} {n} {n} {n} {n} }}"),
                "BezierSpline 0 1 0 { 0 }".to_owned(),
                "not a curve".to_owned(),
            ] {
                // The leaf block too: its length curve places the cards.
                for k in 0..4 {
                    let mut synth = flared.clone();
                    *field(&mut synth.levels[k]) = text.clone();
                    assert_finite_or_fallback(&synth, &text);
                }
            }
        }
    }
}

/// Truncating the file anywhere, or flipping any one byte, never panics.
#[test]
fn damaged_files_never_panic() {
    let bytes = Synth::tree().bytes();
    let run = |bytes: &[u8]| {
        let Ok(scene) = parse_spt(bytes) else { return };
        let Ok(read) = Definition::read(&scene, Limits::FULL.levels) else {
            return;
        };
        let inputs = Synth::tree().inputs(&read.definition, 1);
        if let Ok(tree) = generate(&inputs, &Choices::default(), &Limits::FULL) {
            let leaves = &tree.leaves.positions;
            assert!(tree.bark.positions.iter().flatten().all(|v| v.is_finite()));
            assert!(leaves.iter().flatten().all(|v| v.is_finite()));
        }
    };
    for end in (0..bytes.len()).step_by(7) {
        run(&bytes[..end]);
    }
    for at in MAGIC_HEAD.len()..bytes.len() {
        let mut damaged = bytes.clone();
        damaged[at] ^= 0xFF;
        run(&damaged);
    }
}

/// TREE-DEC-002 and -012: the coverage report shows exactly the entries the
/// generator took, in the state the table records.
#[cfg(feature = "recon")]
#[test]
fn coverage_states_follow_what_the_generator_reads() {
    use crate::recon::coverage::{ParamState, states};
    let scene = parse_spt(&Synth::tree().bytes()).expect("magic");
    let read = Definition::read(&scene, Limits::FULL.levels).expect("reads");
    let taken: BTreeSet<usize> = read.reads.iter().map(|r| r.offset).collect();
    assert_eq!(taken.len(), read.reads.len(), "an entry read twice");
    let mut consumed = Vec::new();
    for (entry, state, reason) in states(&scene) {
        let used = matches!(state, ParamState::Consumed | ParamState::Provisional);
        assert_eq!(used, taken.contains(&entry.offset), "tag {}", entry.tag);
        assert!(!(used && reason.is_some()));
        if state == ParamState::Consumed {
            consumed.push(entry.tag);
        }
    }
    consumed.sort_unstable();
    assert_eq!(consumed, [1006, 1014]);
    // Of the leaf block's curves, only the length (the cards' distance) is
    // read.
    use ParamState::{Decoded, Provisional};
    let of = |tag| -> Vec<ParamState> {
        states(&scene)
            .into_iter()
            .filter(|(e, _, _)| e.tag == tag)
            .map(|(_, state, _)| state)
            .collect()
    };
    assert_eq!(of(6004), [Provisional; 4]);
    assert_eq!(of(6000), [Provisional, Provisional, Provisional, Decoded]);
}

// Leaf cards.

/// A card's corners, in the order the mesh stores them: top right, top left,
/// bottom left, bottom right.
fn corners(tree: &Tree, card: usize) -> [Vec3; 4] {
    [0, 1, 2, 3].map(|i| Vec3::from_array(tree.leaves.positions[4 * card + i]))
}

/// A card's unit vectors to its right and up, and its face normal.
fn frame(tree: &Tree, card: usize) -> [Vec3; 3] {
    let [top_right, top_left, bottom_left, _] = corners(tree, card);
    let right = (top_right - top_left).normalize();
    let up = (top_left - bottom_left).normalize();
    [right, up, right.cross(up)]
}

/// Where a card is attached, from its corners and its map's origin.
fn anchor(tree: &Tree, synth: &Synth, card: usize) -> Vec3 {
    let [top_right, top_left, bottom_left, _] = corners(tree, card);
    let origin = synth.leaf_maps[tree.leaves.cards[card].map].origin;
    bottom_left + (top_right - top_left) * origin[0] + (top_left - bottom_left) * origin[1]
}

/// The point on a branch a card hangs from, and the branch's direction there.
fn site(tree: &Tree, card: usize) -> (Vec3, Vec3) {
    let card = tree.leaves.cards[card];
    let branch = &tree.branches[card.branch];
    let (i, through) = branch.segment_at(card.along);
    (
        branch.spine[i].lerp(branch.spine[i + 1], through),
        branch.direction(i),
    )
}

/// A synthetic tree whose cards sit on their branches and do not spin.
fn pinned_leaves() -> Synth {
    let mut synth = Synth::tree();
    synth.levels[3].length = flat(0.0, 0.0);
    for map in &mut synth.leaf_maps {
        map.variance = 0.0;
    }
    synth
}

#[test]
fn the_counted_cards_hang_from_the_last_branch_level_at_their_origin() {
    let synth = pinned_leaves();
    let tree = synth.tree_at(4);
    assert_eq!(tree.leaves.cards.len(), 100);
    assert_eq!(tree.leaves.positions.len(), 400);
    assert_eq!(tree.leaves.indices.len(), 600);
    let mut maps = BTreeSet::new();
    for (i, card) in tree.leaves.cards.iter().enumerate() {
        assert_eq!(tree.branches[card.branch].level, 2);
        assert!((0.0..=1.0).contains(&card.along));
        maps.insert(card.map);
        assert!(anchor(&tree, &synth, i).distance(site(&tree, i).0) < 1e-3);
        // Width and height are the map's fractions of the size.
        let [top_right, top_left, bottom_left, _] = corners(&tree, i);
        let size = synth.leaf_maps[card.map].size;
        let unit = synth.size * Choices::default().world_scale;
        assert!((top_right.distance(top_left) - size[0] * unit).abs() < 1e-2);
        assert!((top_left.distance(bottom_left) - size[1] * unit).abs() < 1e-2);
    }
    assert_eq!(maps.len(), 2, "both maps are used");
}

/// The rivals that act in growth, which the search of `recon/fit.rs` runs.
#[test]
fn the_growth_rivals_change_what_they_name() {
    let mut synth = Synth::tree();
    // Children shorten the farther along the curve they are read.
    synth.levels[1].length = profile(0.3, 0.05);
    let definition = synth.read().expect("reads").definition;
    let grow = |choices: Choices| {
        generate(&synth.inputs(&definition, 5), &choices, &Limits::FULL).expect("generates")
    };
    let read = Choices::default();
    let base = grow(read);
    let rise = |tree: &Tree| -> f32 {
        tree.branches[1..]
            .iter()
            .map(|b| b.direction(b.segments() - 1).y - b.direction(0).y)
            .sum()
    };
    let down = grow(Choices {
        gravity: Pull::Down,
        ..read
    });
    assert!(rise(&base) > 0.0 && rise(&down) < 0.0);

    // The generation range stops short of both ends of the parent, so reading
    // along the whole parent sees less of the curve.
    let on_parent = grow(Choices {
        position: Position::OnParent,
        ..read
    });
    let spread = |tree: &Tree| {
        let lengths = || {
            tree.branches
                .iter()
                .filter(|b| b.level == 1)
                .map(|b| b.length)
        };
        lengths().fold(0.0, f32::max) - lengths().fold(f32::INFINITY, f32::min)
    };
    assert!(spread(&on_parent) < 0.9 * spread(&base));

    let off_branch = |tree: &Tree| -> f32 {
        (0..tree.leaves.cards.len())
            .map(|i| anchor(tree, &synth, i).distance(site(tree, i).0))
            .sum()
    };
    let seated = grow(Choices {
        leaf_offset: LeafOffset::None,
        ..read
    });
    assert!(off_branch(&seated) < 1e-2 && off_branch(&base) > 1.0);
}

/// The count is the same under every reading; which branches share it differs.
#[test]
fn each_carrier_reading_shares_the_cards_among_its_own_branches() {
    let mut synth = Synth::tree();
    // Three twigs for eight branches, so five branches have none.
    synth.levels[1].next = [0.2, 0.8, 3.0];
    let definition = synth.read().expect("reads").definition;
    // Cards per level, and how many branches of each level hold one.
    let held = |carriers| {
        let choices = Choices {
            carriers,
            ..Choices::default()
        };
        let tree =
            generate(&synth.inputs(&definition, 5), &choices, &Limits::FULL).expect("generates");
        assert_eq!(tree.leaves.cards.len(), 100);
        let mut cards = [0usize; 3];
        let mut holders = [BTreeSet::new(), BTreeSet::new(), BTreeSet::new()];
        for card in &tree.leaves.cards {
            let level = tree.branches[card.branch].level;
            cards[level] += 1;
            holders[level].insert(card.branch);
        }
        (cards, holders.map(|branches| branches.len()))
    };
    let (cards, holders) = held(Carriers::LastLevel);
    assert_eq!((cards, holders), ([0, 0, 100], [0, 0, 3]));
    let (cards, holders) = held(Carriers::Childless);
    assert_eq!((cards[0], holders), (0, [0, 5, 3]));
    let (cards, holders) = held(Carriers::EveryBranch);
    assert_eq!((cards[0], holders), (0, [0, 8, 3]));
}

#[test]
fn every_card_triangle_faces_along_the_corner_normals() {
    let tree = Synth::tree().tree_at(6);
    let at = |i: u32| Vec3::from_array(tree.leaves.positions[i as usize]);
    for (card, indices) in tree.leaves.indices.as_chunks::<6>().0.iter().enumerate() {
        let normals: Vec3 = (0..4)
            .map(|i| Vec3::from_array(tree.leaves.normals[4 * card + i]))
            .sum();
        for triangle in indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(at);
            assert!((b - a).cross(c - a).dot(normals) > 0.0, "card {card}");
        }
    }
}

/// TREE-GEN-005: the assigned texture region moves texture coordinates and
/// nothing else.
#[test]
fn changing_a_leaf_region_changes_only_card_texture_coordinates() {
    let base = Synth::tree();
    let mut other = base.clone();
    other.quads[0] = TOP_RIGHT;
    let (a, b) = (base.tree_at(2), other.tree_at(2));
    assert_eq!(a.bark, b.bark);
    assert_eq!(a.leaves.positions, b.leaves.positions);
    assert_eq!(a.leaves.normals, b.leaves.normals);
    assert_eq!(a.leaves.indices, b.leaves.indices);
    assert_eq!(a.leaves.cards, b.leaves.cards);
    for (i, card) in a.leaves.cards.iter().enumerate() {
        let corners = 4 * i..4 * i + 4;
        let moved = a.leaves.uvs[corners.clone()] != b.leaves.uvs[corners];
        assert_eq!(moved, card.map == 0, "card {i} shows map {}", card.map);
    }
    // A stored quad counts V from the bottom, the engine from the top: the
    // top right quarter is at V 0 to a half.
    let first = a
        .leaves
        .cards
        .iter()
        .position(|c| c.map == 0)
        .expect("map 0");
    assert_eq!(
        b.leaves.uvs[4 * first..4 * first + 4],
        [[1.0, 0.0], [0.5, 0.0], [0.5, 0.5], [1.0, 0.5]]
    );
}

/// #7908 — a huge but finite size builds finite vertices whose bounding sphere
/// overflows `f32`; the variant ends as a Fallback instead of reaching the
/// mesh's bound with an infinite radius. An ordinary size still grows.
#[test]
fn a_size_whose_bound_overflows_ends_as_a_fallback() {
    let mut synth = Synth::tree();
    assert!(synth.generate(1).is_ok());
    for size in [1e19f32, 1e22, 1e30] {
        synth.size = size;
        assert_eq!(synth.generate(1).expect_err("bound overflows"), Fallback::NotFinite, "size {size}");
    }
}

#[test]
fn leaf_quads_are_one_per_map_or_none() {
    let mut synth = Synth::tree();
    synth.quads.clear();
    let whole = synth.tree_at(2);
    assert_eq!(
        whole.leaves.uvs[..4],
        [[1.0, 0.0], [0.0, 0.0], [0.0, 1.0], [1.0, 1.0]]
    );
    synth.quads = vec![LEFT_HALF];
    assert_eq!(
        synth.generate(1).expect_err("one quad, two maps"),
        Fallback::Value { tag: 10002 }
    );
}

/// TREE-GEN-007: raising Leaf Curvature leans every corner normal further
/// from the flat card's, by atan of the value.
#[test]
fn leaf_curvature_leans_corner_normals_outward() {
    let mut synth = pinned_leaves();
    let mut before = -1.0;
    for curvature in [0.0f32, 0.5, 2.0, 2.5, 20.0] {
        synth.leaf.curvature = curvature;
        let tree = synth.tree_at(8);
        let face = frame(&tree, 0)[2];
        for &normal in &tree.leaves.normals[..4] {
            let normal = Vec3::from_array(normal);
            let lean = normal.angle_between(face);
            assert!(
                (lean - curvature.atan()).abs() < 2e-3,
                "{curvature}: {lean}"
            );
        }
        let lean = Vec3::from_array(tree.leaves.normals[0]).angle_between(face);
        assert!(lean > before);
        before = lean;
    }
}

#[test]
fn a_card_tilts_within_the_records_range_and_faces_away_from_its_branch() {
    let mut synth = pinned_leaves();
    synth.leaf.min_angle = 30.0;
    synth.leaf.max_angle = 70.0;
    let tree = synth.tree_at(5);
    for i in 0..tree.leaves.cards.len() {
        let (_, tangent) = site(&tree, i);
        let [_, up, normal] = frame(&tree, i);
        let tilt = up.angle_between(tangent).to_degrees();
        assert!((29.9..=70.1).contains(&tilt), "{tilt}");
        // The side of the card's up that leans out of the branch.
        let outward = (up - tangent * up.dot(tangent)).normalize();
        assert!(normal.dot(outward) > 0.0);
    }
}

/// TREE-GEN-013: a card is fixed in its branch's own frame. Pointing the
/// branches another way carries their cards with them, unchanged in that
/// frame; the mesh is static, with nothing for a camera to turn.
#[test]
fn a_card_keeps_its_orientation_relative_to_its_branch() {
    let mut synth = pinned_leaves();
    for level in &mut synth.levels {
        level.gravity = flat(0.0, 0.0);
        level.disturbance = flat(0.0, 0.0);
    }
    // Four cards to each of the 24 carriers. A card left over would go by the
    // carriers' headings, and could change branch with the turn.
    synth.levels[2].next[2] = 96.0;
    for map in &mut synth.leaf_maps {
        map.variance = 0.7;
    }
    let mut turned = synth.clone();
    turned.levels[1].start_angle = flat(110.0, 0.0);
    let (a, b) = (synth.tree_at(3), turned.tree_at(3));
    let local = |tree: &Tree, card: usize| {
        let carrier = &tree.branches[tree.leaves.cards[card].branch];
        let (i, _) = carrier.segment_at(tree.leaves.cards[card].along);
        let tangent = carrier.direction(i);
        let across = carrier.across[i];
        let side = tangent.cross(across);
        frame(tree, card).map(|v| Vec3::new(v.dot(tangent), v.dot(across), v.dot(side)))
    };
    let mut moved = false;
    for card in 0..a.leaves.cards.len() {
        for (x, y) in local(&a, card).into_iter().zip(local(&b, card)) {
            assert!(x.distance(y) < 1e-3, "card {card}: {x} {y}");
        }
        moved |= frame(&a, card)[1].angle_between(frame(&b, card)[1]) > 0.5;
    }
    assert!(moved, "the branches did turn");
}

fn lowest_card(tree: &Tree) -> f64 {
    let along = tree.leaves.cards.iter().map(|c| f64::from(c.along));
    along.fold(f64::INFINITY, f64::min)
}

fn highest_card(tree: &Tree) -> f64 {
    let along = tree.leaves.cards.iter().map(|c| f64::from(c.along));
    along.fold(0.0, f64::max)
}

/// Mean distance of the cards' attach points from their branches, for the
/// synthetic maps of [`pinned_leaves`].
fn card_distance(tree: &Tree) -> f64 {
    let synth = pinned_leaves();
    let cards = 0..tree.leaves.cards.len();
    let sum: f32 = cards
        .map(|i| anchor(tree, &synth, i).distance(site(tree, i).0))
        .sum();
    f64::from(sum) / tree.leaves.cards.len() as f64
}

/// TREE-GEN-002 for the leaf level: each leaf setting moves its property and
/// leaves the branches and bark byte-identical.
#[test]
fn each_leaf_setting_moves_its_property_and_leaves_the_bark_alone() {
    type Row = (&'static str, fn(&mut Synth), fn(&Tree) -> f64);
    let rows: [Row; 4] = [
        (
            "leaf count (6012)",
            |s| s.levels[2].next[2] += 40.0,
            |t| t.leaves.cards.len() as f64,
        ),
        (
            "first leaf placement (6010)",
            |s| s.levels[2].next[0] += 0.3,
            lowest_card,
        ),
        (
            "last leaf placement (6011)",
            |s| s.levels[2].next[1] += 0.3,
            highest_card,
        ),
        (
            "leaf distance (leaf block 6004)",
            |s| s.levels[3].length = flat(0.05, 0.0),
            card_distance,
        ),
    ];
    let mut base = pinned_leaves();
    base.levels[2].next[1] = 0.6;
    for (name, raise, measure) in rows {
        let mut raised = base.clone();
        raise(&mut raised);
        let (before, after) = (base.tree_at(7), raised.tree_at(7));
        let (a, b) = (measure(&before), measure(&after));
        assert!(b > a + 1e-6, "{name}: {a} -> {b}");
        assert_eq!(before.bark, after.bark, "{name} changed the bark");
        assert_eq!(before.branches, after.branches, "{name}");
    }
}

/// TREE PRD §3 and TREE-GEN-031.
#[test]
fn outcomes_follow_what_is_enabled_and_what_resolves() {
    let case = |change: fn(&mut Synth)| {
        let mut synth = Synth::tree();
        change(&mut synth);
        synth.generate(1)
    };
    let whole = case(|_| {});
    assert_eq!(Outcome::of(&whole), Outcome::Generated);
    assert!(whole.expect("tree").omitted.is_empty());

    let no_bark = case(|s| s.textures.bark = false);
    assert_eq!(Outcome::of(&no_bark), Outcome::Partial);
    assert_eq!(no_bark.expect("geometry").missing, [Missing::BarkTexture]);

    // No texture to draw leaves with: left out and named, still Generated.
    let no_sheet = case(|s| s.textures.foliage = false);
    assert_eq!(Outcome::of(&no_sheet), Outcome::Generated);
    let no_sheet = no_sheet.expect("tree");
    assert_eq!(no_sheet.omitted, [Part::Foliage]);
    assert!(no_sheet.leaves.cards.is_empty());

    // Not called for: nothing is built and nothing is left out.
    let no_leaves = case(|s| s.levels[2].next[2] = 0.0).expect("tree");
    assert!(no_leaves.omitted.is_empty() && no_leaves.missing.is_empty());
    assert!(no_leaves.leaves.cards.is_empty());

    // Enabled, and no card can be placed.
    let flat_cards = case(|s| s.leaf_maps.iter_mut().for_each(|m| m.size = [0.0; 3]));
    assert_eq!(flat_cards.expect("tree").missing, [Missing::LeafCards]);

    let fronds = case(|s| {
        s.fronds_enabled = 1;
        s.textures.fronds = true;
    });
    // Frond geometry is now built (TREE-GEN-004), so outcome is Generated.
    assert_eq!(Outcome::of(&fronds), Outcome::Generated);
    assert!(fronds.expect("tree").missing.is_empty());
    let sourceless = case(|s| s.fronds_enabled = 1);
    assert_eq!(Outcome::of(&sourceless), Outcome::Generated);
    assert_eq!(sourceless.expect("tree").omitted, [Part::Fronds]);

    let over = case(|s| s.levels[1].next[2] = 1e9);
    assert_eq!(Outcome::of(&over), Outcome::Fallback);
    // A budget the leaves would pass does not matter when they are left out.
    let left_out = case(|s| {
        s.levels[2].next[2] = 1e9;
        s.textures.foliage = false;
    });
    assert_eq!(Outcome::of(&left_out), Outcome::Generated);
}

#[test]
fn texture_names_resolve_to_the_sources_the_generator_is_told() {
    let names = Synth::tree().read().expect("reads").textures;
    let shipped = ["trees\\branches\\bark.dds", "trees\\leaves\\Leaf.dds"];
    let exists = |p: &str| shipped.contains(&p);
    let found = names.resolve(Some("Leaf.dds"), &exists);
    assert_eq!(
        found.sources(),
        TextureSources {
            bark: true,
            foliage: true,
            fronds: false
        }
    );
    assert_eq!(found.foliage.tried, ["Leaf.dds", "trees\\leaves\\Leaf.dds"]);
    // When fronds are not enabled, no frond resolution is attempted (TREE-GEN-031).
    assert_eq!(found.fronds.tried.len(), 0);
    assert!(!names.resolve(None, &exists).sources().foliage);
    assert!(!names.resolve(Some(""), &exists).sources().foliage);

    // A frond quad on a leaf sheet that resolves is a frond source.
    // This requires fronds to be enabled so that frond_maps are included.
    // Create a TextureNames with fronds enabled and a frond quad.
    let mut with_quad = TextureNames {
        bark: "C:\\Trees\\Bark.tga".to_owned(),
        frond_maps: vec!["Frond.tga".to_owned()],
        frond_quads: 1,
    };
    let found = with_quad.resolve(Some("Leaf.dds"), &exists);
    assert!(found.sources().fronds);
    assert_eq!(found.fronds.tried.len(), 4, "frond map folders + leaf sheet folders");
}

#[test]
fn a_leaf_map_count_that_does_not_match_its_entries_is_rejected() {
    let mut synth = Synth::tree();
    synth.overrides.push((1006, u32::MAX));
    assert_eq!(
        synth.generate(1).expect_err("miscounted"),
        Fallback::Parameter {
            tag: 4002,
            level: None
        }
    );
}
