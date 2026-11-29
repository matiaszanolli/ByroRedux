//! Generator tests on synthetic definitions (TREE-VER-004): no game data.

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
struct Synth {
    size: f32,
    size_variance: f32,
    levels: Vec<Level>,
    flare_count: u32,
    /// `(tag, raw payload)` written in place of the usual 4-byte value.
    overrides: Vec<(u32, u32)>,
}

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
    fn tree() -> Self {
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
            overrides: Vec::new(),
        }
    }

    fn bytes(&self) -> Vec<u8> {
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
        value(&mut out, 1014, self.levels.len() as u32);
        float(&mut out, 2006, self.size);
        float(&mut out, 2007, self.size_variance);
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

    fn generate(&self, seed: u32) -> Result<Tree, Fallback> {
        let definition = self.read()?.definition;
        generate(
            &TreeInputs {
                definition: &definition,
                seed,
            },
            &Choices::default(),
            &Limits::FULL,
        )
    }

    fn tree_at(&self, seed: u32) -> Tree {
        self.generate(seed).expect("generates")
    }
}

/// Every byte of the vertex and index buffers.
fn bytes_of(mesh: &BarkMesh) -> Vec<u8> {
    let floats = mesh
        .positions
        .iter()
        .flatten()
        .chain(mesh.normals.iter().flatten())
        .chain(mesh.uvs.iter().flatten());
    floats
        .map(|f| f.to_bits())
        .chain(mesh.indices.iter().copied())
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
    // The leaf block is not the generator's yet: three branch levels only.
    assert_eq!(read.definition.levels.len(), 3);
    assert_eq!(read.reads.iter().filter(|r| r.param.tag == 6004).count(), 3);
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

#[test]
fn every_triangle_faces_out_of_its_tube() {
    let mut synth = Synth::tree();
    synth.flare_count = 4;
    let mesh = synth.tree_at(3).bark;
    let at = |i: u32| Vec3::from_array(mesh.positions[i as usize]);
    let normal = |i: u32| Vec3::from_array(mesh.normals[i as usize]);
    let mut checked = 0;
    for tri in mesh.indices.as_chunks::<3>().0 {
        let face = (at(tri[1]) - at(tri[0])).cross(at(tri[2]) - at(tri[0]));
        if face.length() < 1e-9 {
            continue;
        }
        // A cap's centre has the axis as its normal; use it there. On the
        // side, the three radial normals point outward.
        let cap = normal(tri[2]).dot(normal(tri[0])).abs() < 0.5;
        let out = if cap {
            normal(tri[2])
        } else {
            normal(tri[0]) + normal(tri[1]) + normal(tri[2])
        };
        assert!(face.dot(out) > 0.0, "{tri:?}");
        checked += 1;
    }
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
    let alone = bytes_of(&synth.tree_at(42).bark);
    std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| bytes_of(&synth.tree_at(42).bark)))
            .collect();
        for thread in threads {
            assert_eq!(thread.join().expect("thread"), alone);
        }
    });
    assert_ne!(bytes_of(&synth.tree_at(43).bark), alone, "the seed matters");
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
    let ours = format!("{PREFIX}{:016x}", digest(&bytes_of(&synth.tree_at(9).bark)));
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

/// TREE-GEN-020: each budget ends as a Fallback that names it, and the
/// message does too.
#[test]
fn passing_a_budget_is_a_fallback_naming_it() {
    let mut many = Synth::tree();
    many.levels[1].next[2] = 1e9;
    assert_eq!(budget(many.generate(1)), Budget::Branches);

    let mut round = Synth::tree();
    round.levels[0].sides = u32::MAX;
    assert_eq!(budget(round.generate(1)), Budget::Vertices);

    let mut long = Synth::tree();
    long.levels[2].segments = u32::MAX;
    assert_eq!(budget(long.generate(1)), Budget::Vertices);

    let definition = Synth::tree().read().expect("reads").definition;
    let inputs = TreeInputs {
        definition: &definition,
        seed: 1,
    };
    let tight = Limits {
        triangles: 100,
        ..Limits::FULL
    };
    let over = generate(&inputs, &Choices::default(), &tight);
    assert_eq!(budget(over.clone()), Budget::Triangles);
    assert_eq!(
        over.expect_err("over").to_string(),
        "over the Triangles budget of 100"
    );

    let mut deep = Synth::tree();
    while deep.levels.len() < 9 {
        deep.levels.insert(1, level(0.1, 0.001, [0.0, 1.0, 1.0]));
    }
    assert_eq!(budget(deep.generate(1)), Budget::Levels);
    // And again when a definition read under a looser limit is generated.
    let scene = parse_spt(&deep.bytes()).expect("magic");
    let loose = Definition::read(&scene, 20).expect("reads").definition;
    let inputs = TreeInputs {
        definition: &loose,
        seed: 1,
    };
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
        let mesh = &tree.bark;
        assert!(
            mesh.positions.iter().flatten().all(|v| v.is_finite())
                && mesh.normals.iter().flatten().all(|v| v.is_finite())
                && mesh.uvs.iter().flatten().all(|v| v.is_finite()),
            "{what}: a number that is not finite"
        );
        assert!(mesh.positions.len() <= Limits::FULL.vertices, "{what}");
        assert!(mesh.indices.len() <= 3 * Limits::FULL.triangles, "{what}");
        let in_range = |&i: &u32| (i as usize) < mesh.positions.len();
        assert!(mesh.indices.iter().all(in_range), "{what}");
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
                for k in 0..3 {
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
        let inputs = TreeInputs {
            definition: &read.definition,
            seed: 1,
        };
        if let Ok(tree) = generate(&inputs, &Choices::default(), &Limits::FULL) {
            assert!(tree.bark.positions.iter().flatten().all(|v| v.is_finite()));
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
    assert_eq!(consumed, [1014]);
    // The leaf block's own length curve is parsed, and not yet read.
    let lengths: Vec<_> = states(&scene)
        .into_iter()
        .filter(|(e, _, _)| e.tag == 6004)
        .map(|(_, state, _)| state)
        .collect();
    use ParamState::{Decoded, Provisional};
    assert_eq!(lengths, [Provisional, Provisional, Provisional, Decoded]);
}
