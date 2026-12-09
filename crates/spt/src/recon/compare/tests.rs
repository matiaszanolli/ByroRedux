//! The comparison tool on synthetic trees and images (TREE-VER-004).

use super::*;
use crate::generate::tests::Synth;

fn solid() -> Texture {
    Texture::new(1, 1, &[90, 70, 40, 255]).expect("one texel")
}

fn clear() -> Texture {
    Texture::new(1, 1, &[90, 70, 40, 0]).expect("one texel")
}

fn both(texture: &Texture) -> Textures<'_> {
    Textures {
        bark: Some(texture),
        foliage: Some(texture),
    }
}

/// `tree` with every vertex moved by `place`.
fn moved(tree: &Tree, place: impl Fn([f32; 3]) -> [f32; 3]) -> Tree {
    let mut out = tree.clone();
    for p in out
        .bark
        .positions
        .iter_mut()
        .chain(&mut out.leaves.positions)
    {
        *p = place(*p);
    }
    out
}

fn highest(positions: &[[f32; 3]]) -> f32 {
    positions.iter().fold(0.0, |top, p| top.max(p[1]))
}

/// A reference from rectangles `(x0, y0_from_ground, x1, y1_from_ground)` on a
/// 16 × 16 canvas.
fn reference(rects: &[(usize, usize, usize, usize)]) -> Reference {
    let mut alpha = vec![0u8; 256];
    for &(x0, y0, x1, y1) in rects {
        for y in y0..y1 {
            for x in x0..x1 {
                alpha[(15 - y) * 16 + x] = 255;
            }
        }
    }
    Reference::new(Silhouette::from_alpha(16, 16, &alpha).expect("opaque"))
}

#[test]
fn the_frame_is_obnd_height_and_bnam_without_a_usable_one() {
    let of = |bounds, billboard| Frame::of(bounds, billboard).map(|f| (f.side, f.source));
    assert_eq!(
        of(Some(500), Some(300.0)),
        Some((500.0, FrameSource::Bounds))
    );
    assert_eq!(
        of(Some(0), Some(300.0)),
        Some((300.0, FrameSource::Billboard))
    );
    assert_eq!(of(None, Some(300.0)), Some((300.0, FrameSource::Billboard)));
    assert_eq!(of(Some(-4), Some(f32::NAN)), None);
    assert_eq!(of(None, None), None);
}

#[test]
fn the_target_height_is_the_share_of_the_frame_the_reference_fills() {
    let half = reference(&[(7, 0, 9, 8)]);
    let frame = Frame::of(Some(400), None).unwrap();
    assert_eq!(half.target_height(frame), 200.0);
}

#[test]
fn a_tree_stands_on_the_bottom_edge_with_its_trunk_centred() {
    let tree = Synth::tree().tree_at(1);
    let wood = solid();
    let bark_only = Textures {
        bark: Some(&wood),
        foliage: None,
    };
    let mut bare = tree.clone();
    bare.leaves = Default::default();
    let top = highest(&bare.bark.positions);
    let frame = Frame::of(Some((top * 2.0) as i32), None).unwrap();
    let view = reference_view(&bare, bark_only, frame, 0.0, RENDER_SIZE);
    let silhouette = Silhouette::from_alpha(view.size, view.size, &view.alpha).unwrap();
    let framing = silhouette.framing();
    assert_eq!(framing.bottom_gap, 0.0);
    assert!(framing.base_offset.abs() < 0.01, "{framing:?}");
    assert!((silhouette.top() - top / frame.side).abs() < 0.01);
}

#[test]
fn height_is_read_from_what_is_drawn_not_from_card_corners() {
    let tree = Synth::tree().tree_at(1);
    let (wood, nothing) = (solid(), clear());
    let all = shape(&tree, both(&wood)).expect("drawn");
    let top = highest(&tree.bark.positions).max(highest(&tree.leaves.positions));
    let pixel = fitted_window(&tree).unwrap().side / RENDER_SIZE as f32;
    assert!((all.height - top).abs() <= 2.0 * pixel, "{all:?} {top}");
    assert!(all.axis < 1e-3, "{all:?}");
    assert!(all.ground <= 0.0, "{all:?}");
    assert!(all.cover_ratio > 0.0 && all.cover_ratio <= 1.0);
    let reach = tree
        .bark
        .positions
        .iter()
        .chain(&tree.leaves.positions)
        .fold(0.0f32, |r, p| r.max(p[0].hypot(p[2])));
    assert!(
        all.width > reach && all.width <= 2.0 * reach + 2.0 * pixel,
        "{all:?} {reach}"
    );

    // A leaf card raised far above the tree counts only if it can be seen.
    let mut tall = tree.clone();
    for p in &mut tall.leaves.positions[..4] {
        p[1] += 10.0 * top;
    }
    let seen = shape(&tall, both(&wood)).expect("drawn");
    assert!(seen.height > 9.0 * top, "{seen:?}");
    let unseen = shape(
        &tall,
        Textures {
            bark: Some(&wood),
            foliage: Some(&nothing),
        },
    )
    .expect("the bark is drawn");
    assert!(
        (unseen.height - highest(&tree.bark.positions)).abs() < 0.05 * top,
        "{unseen:?}"
    );
}

#[test]
fn the_shape_does_not_depend_on_scale_and_sees_a_moved_or_sunk_tree() {
    let tree = Synth::tree().tree_at(2);
    let wood = solid();
    let plain = shape(&tree, both(&wood)).unwrap();
    let large = shape(&moved(&tree, |p| p.map(|c| c * 8.0)), both(&wood)).unwrap();
    assert!((large.height / plain.height - 8.0).abs() < 1e-3);
    assert!((large.ground - plain.ground).abs() < 1e-5);
    assert!((large.cover_ratio - plain.cover_ratio).abs() < 1e-5);

    let aside = moved(&tree, |[x, y, z]| [x + 0.3 * plain.height, y, z]);
    let aside = shape(&aside, both(&wood)).unwrap();
    assert!((aside.axis - 0.3).abs() < 0.01, "{aside:?}");

    let sunk = moved(&tree, |[x, y, z]| [x, y - 0.2 * plain.height, z]);
    let sunk = shape(&sunk, both(&wood)).unwrap();
    // A fifth of the height is under ground and no longer counts in it.
    assert!(sunk.ground < -0.2, "{sunk:?}");
    assert!(sunk.wood < -0.2 && !sunk.on_ground(), "{sunk:?}");

    // Foliage hanging that deep is allowed: only wood has a depth limit.
    let mut hanging = tree.clone();
    for p in &mut hanging.leaves.positions[..4] {
        p[1] = -0.2 * plain.height;
    }
    let hanging = shape(&hanging, both(&wood)).unwrap();
    assert!(hanging.ground < -0.15, "{hanging:?}");
    assert!((hanging.wood - plain.wood).abs() < 0.01, "{hanging:?}");
    assert!(hanging.on_ground(), "{hanging:?}");
}

#[test]
fn each_check_fails_just_past_its_limit() {
    let fine = Checks {
        height_error: Some(0.15),
        ground: -0.2,
        wood: -0.03,
        axis: 0.02,
        cover_ratio: 0.5,
        textured: true,
    };
    assert!(fine.failures().is_empty());
    assert!(
        Checks {
            ground: 0.01,
            wood: 0.01,
            ..fine
        }
        .failures()
        .is_empty()
    );
    for (checks, failed) in [
        (
            Checks {
                height_error: Some(0.151),
                ..fine
            },
            "height",
        ),
        (
            Checks {
                wood: -0.031,
                ..fine
            },
            "ground",
        ),
        (
            Checks {
                ground: 0.011,
                wood: 0.011,
                ..fine
            },
            "ground",
        ),
        (
            Checks {
                axis: 0.021,
                ..fine
            },
            "axis",
        ),
        (
            Checks {
                cover_ratio: 0.49,
                ..fine
            },
            "cover",
        ),
        (
            Checks {
                textured: false,
                ..fine
            },
            "textures",
        ),
    ] {
        assert_eq!(checks.failures(), [failed]);
    }
    let excused = Checks {
        height_error: None,
        ..fine
    };
    assert!(excused.failures().is_empty());
}

#[test]
fn untextured_bark_or_drawn_foliage_fails_and_an_exempt_model_skips_height() {
    let tree = Synth::tree().tree_at(1);
    let wood = solid();
    let shape = shape(&tree, both(&wood)).unwrap();
    let textured =
        |tree: &Tree, textures| Checks::new(tree, shape, shape.height, textures, false).textured;
    assert!(textured(&tree, both(&wood)));
    assert!(!textured(
        &tree,
        Textures {
            bark: None,
            foliage: Some(&wood)
        }
    ));
    let no_foliage = Textures {
        bark: Some(&wood),
        foliage: None,
    };
    assert!(!textured(&tree, no_foliage));
    let mut bare = tree.clone();
    bare.leaves = Default::default();
    assert!(textured(&bare, no_foliage), "no foliage was built");

    let judged = Checks::new(&tree, shape, shape.height * 2.0, both(&wood), false);
    assert_eq!(judged.height_error, Some(0.5));
    let excused = Checks::new(&tree, shape, shape.height * 2.0, both(&wood), true);
    assert_eq!(excused.height_error, None);
}

#[test]
fn a_view_matches_itself_as_a_reference_and_an_empty_one_has_no_measures() {
    let tree = Synth::tree().tree_at(1);
    let wood = solid();
    let frame = Frame::of(Some(2000), None).unwrap();
    let view = reference_view(&tree, both(&wood), frame, 0.0, RENDER_SIZE);
    let own = Reference::new(Silhouette::from_alpha(view.size, view.size, &view.alpha).unwrap());
    let same = measures(&view, &own).unwrap();
    assert_eq!(same.outline.values(), [0.0; 5]);
    assert_eq!(same.cover, 1.0);

    let below = moved(&tree, |[x, y, z]| [x, y - 1e4, z]);
    let empty = reference_view(&below, both(&wood), frame, 0.0, RENDER_SIZE);
    assert!(measures(&empty, &own).is_none());
    assert_eq!(
        generated_spread(&[below], both(&wood), frame),
        Some(vec![0.0; SPREAD_BANDS * 2])
    );
    assert_eq!(generated_spread(&[], both(&wood), frame), None);
}

#[test]
fn a_spread_is_the_mean_over_every_tree_and_azimuth() {
    let (a, b) = (Synth::tree().tree_at(1), Synth::tree().tree_at(2));
    let wood = solid();
    let frame = Frame::of(Some(2000), None).unwrap();
    let spread = |trees: &[Tree]| generated_spread(trees, both(&wood), frame).unwrap();
    let (one, two) = (
        spread(std::slice::from_ref(&a)),
        spread(std::slice::from_ref(&b)),
    );
    assert_ne!(one, two);
    for ((x, y), mean) in one.iter().zip(&two).zip(spread(&[a, b])) {
        assert!(((x + y) / 2.0 - mean).abs() < 1e-5);
    }
}

#[test]
fn turning_a_tree_by_one_azimuth_step_changes_neither_spread_nor_cover() {
    // Both measures take every azimuth, so a turn only reorders their views.
    // One view alone would see a different outline.
    let tree = Synth::tree().tree_at(4);
    let (sin, cos) = AZIMUTHS[1].to_radians().sin_cos();
    let turn = |[x, y, z]: [f32; 3]| [x * cos - z * sin, y, x * sin + z * cos];
    let turned = moved(&tree, turn);
    let wood = solid();
    let frame = Frame::of(Some(1200), None).unwrap();
    let spread =
        |tree: &Tree| generated_spread(std::slice::from_ref(tree), both(&wood), frame).unwrap();
    let one_view =
        |tree: &Tree| spread_of(&reference_view(tree, both(&wood), frame, 0.0, RENDER_SIZE));
    let moved_by = spread_distance(&spread(&tree), &spread(&turned));
    let seen_by_one = spread_distance(&one_view(&tree), &one_view(&turned));
    assert!(moved_by < 0.002, "{moved_by}");
    assert!(seen_by_one > 5.0 * moved_by, "{seen_by_one} {moved_by}");

    let cover = |tree: &Tree| shape(tree, both(&wood)).unwrap().cover_ratio;
    assert!((cover(&tree) - cover(&turned)).abs() < 0.005);

    // A single card is seen face on from one side and not at all from
    // another.
    let mut card = tree.clone();
    card.bark.indices.clear();
    card.leaves.indices.truncate(6);
    card.leaves.positions[..4].copy_from_slice(&[
        [-5.0, 0.0, 0.0],
        [5.0, 0.0, 0.0],
        [5.0, 10.0, 0.0],
        [-5.0, 10.0, 0.0],
    ]);
    card.leaves.indices.copy_from_slice(&[0, 1, 2, 0, 2, 3]);
    card.leaves.positions.truncate(4);
    card.bark.positions.fill([0.0; 3]);
    assert_eq!(shape(&card, both(&wood)).unwrap().cover_ratio, 0.0);
}

#[test]
fn a_rank_counts_ties_against_the_model_and_finds_the_best_of_its_group() {
    let tall = reference(&[(7, 0, 9, 16)]);
    let wide = reference(&[(0, 0, 16, 4)]);
    let nearly_tall = reference(&[(7, 0, 9, 15)]);
    let candidate = |group, reference: &Reference| Candidate {
        group,
        reference: reference.clone(),
    };
    let query = tall.spread.clone();
    let candidates = [
        candidate("a", &nearly_tall),
        candidate("b", &wide),
        candidate("a", &tall),
        candidate("c", &tall),
    ];
    // Its own reference ties with another and goes after it.
    let own = rank(&query, &candidates, 2).unwrap();
    assert_eq!((own.own, own.group, own.group_size), (2, 2, 2));
    assert_eq!((own.candidates, own.distance), (4, 0.0));
    // A group-mate can rank better than the model's own reference.
    let farther = rank(&query, &candidates, 0).unwrap();
    assert_eq!((farther.own, farther.group), (3, 1));
    assert_eq!(rank(&query, &candidates, 1).unwrap().own, 4);
    assert_eq!(rank(&query, &candidates, 9), None);
}

fn variant(checks: Option<Checks>) -> VariantReport {
    VariantReport {
        editor_id: "Oak".to_owned(),
        seed: Some(7),
        outcome: if checks.is_some() {
            Outcome::Generated
        } else {
            Outcome::Fallback
        },
        reasons: match checks {
            Some(_) => Vec::new(),
            None => vec!["over a | budget".to_owned()],
        },
        frame: Frame::of(Some(400), None),
        judged: checks.map(|checks| Judged {
            target_height: 300.0,
            shape: Shape {
                height: 150.0,
                ground: checks.ground,
                wood: checks.wood,
                axis: checks.axis,
                cover_ratio: checks.cover_ratio,
                width: 100.0,
            },
            checks,
            measures: None,
        }),
    }
}

#[test]
fn a_model_passes_only_if_every_variant_does_and_the_report_says_why_not() {
    let good = Checks {
        height_error: Some(0.0),
        ground: 0.0,
        wood: 0.0,
        axis: 0.0,
        cover_ratio: 1.0,
        textured: true,
    };
    let half = Checks {
        height_error: Some(0.5),
        ..good
    };
    let model = |variants| ModelReport {
        game: "Game",
        model: "oak".to_owned(),
        group: "oak",
        exempt: false,
        variants,
    };
    assert!(model(vec![variant(Some(good))]).passes());
    assert!(!model(Vec::new()).passes());
    let mixed = model(vec![
        variant(Some(good)),
        variant(Some(half)),
        variant(None),
    ]);
    assert!(!mixed.passes());
    assert_eq!(mixed.variants_passing(), 1);

    let rank = RankReport {
        model: "oak".to_owned(),
        games: vec!["Game"],
        record: "Oak".to_owned(),
        group: "oak",
        rank: Ok(Rank {
            own: 12,
            group: 3,
            group_size: 4,
            candidates: 99,
            distance: 0.25,
        }),
    };
    let unranked = RankReport {
        rank: Err("seed 3 has no geometry".to_owned()),
        ..rank.clone()
    };
    let text = render_report(&[mixed], &[rank, unranked]);
    for line in [
        "| Game | `oak` | oak | 1 of 3 | no |",
        "| Game | Oak | 7 | Generated | 400 `OBND` | 300 | 150 (50 %) | +0.0 % (+0.0 %) | 0.0 % | 1.00 | yes | height |",
        "| Game | Oak | 7 | Fallback | 400 `OBND` |  |  |  |  |  |  | not judged: over a \\| budget |",
        "| `oak` | Game | Oak | 0.250 | 12 of 99 | 3 | oak (4) | 50 | 5.1 % | 20 |",
        "| `oak` | Game | Oak |  | not ranked: seed 3 has no geometry |  |  |  |  |  |",
    ] {
        assert!(text.contains(line), "missing `{line}` in\n{text}");
    }
}

/// TREE-VER-009: the list the tools read is the list the owner approved, each
/// model with its reason, and the report names them.
#[test]
fn the_exemption_list_is_the_approved_one_and_the_report_names_each_with_its_reason() {
    const PRD: &str = include_str!("../../../../../docs/prd/speedtree-geometry.md");
    let start = PRD.find("- **TREE-VER-009.**").expect("the requirement");
    let text = &PRD[start..];
    let text = &text[..text[3..].find("\n- **").map_or(text.len(), |i| i + 3)];
    let named: std::collections::BTreeSet<&str> = text
        .split('`')
        .skip(1)
        .step_by(2)
        .filter(|w| w.starts_with("shrub") || w.starts_with("tree"))
        .collect();
    let listed: std::collections::BTreeSet<&str> = EXEMPTIONS.iter().map(|e| e.model).collect();
    assert_eq!(
        listed, named,
        "the exemption list differs from TREE-VER-009"
    );
    assert_eq!(listed.len(), EXEMPTIONS.len(), "a model is listed twice");
    assert!(EXEMPTIONS.iter().all(|e| !e.image.is_empty()));
    assert!(is_exempt("treems14canvasfreesu") && !is_exempt("whiteoak01"));

    let text = render_report(&[], &[]);
    assert!(text.contains(EXEMPTION_REASON), "{text}");
    for e in EXEMPTIONS {
        assert!(
            text.contains(&format!("| `{}` | {} |", e.model, e.image)),
            "{} missing in\n{text}",
            e.model
        );
    }
}
