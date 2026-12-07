//! The reading comparison on synthetic trees (TREE-VER-004).

use super::*;
use crate::generate::tests::Synth;
use crate::recon::compare::{RENDER_SIZE, reference_view};
use crate::recon::raster::Texture;
use crate::recon::silhouette::Silhouette;
use crate::recon::variants::Record;

#[test]
fn every_rival_changes_exactly_one_thing_and_the_reading_in_use_is_not_one() {
    let base = Choices::default();
    // What differs from `base`, field by field.
    let changed = |c: Choices| {
        [
            c.header != base.header,
            c.spread != base.spread,
            c.points != base.points,
            c.position != base.position,
            c.count != base.count,
            c.gravity != base.gravity,
            c.leaf_offset != base.leaf_offset,
            c.carriers != base.carriers,
            c.world_scale != base.world_scale,
            c.gravity_degrees != base.gravity_degrees,
            c.disturbance_degrees != base.disturbance_degrees,
            c.azimuth_jitter_degrees != base.azimuth_jitter_degrees,
        ]
        .into_iter()
        .filter(|&d| d)
        .count()
    };
    let all = rivals(base);
    assert!(all.iter().all(|r| changed(r.choices) == 1));
    // Only what the owner chose is held against the rule.
    let chosen = [
        "Branches carrying leaves",
        "Turn per unit of gravity",
        "Turn per unit of disturbance",
    ];
    assert!(all.iter().all(|r| r.held == chosen.contains(&r.question)));
    assert_eq!(all.iter().filter(|r| r.held).count(), 8);
    for (i, rival) in all.iter().enumerate() {
        assert!(all[..i].iter().all(|other| other.choices != rival.choices));
    }
    // Once another reading is in use, the old one is its rival.
    let down = Choices {
        gravity: Pull::Down,
        ..base
    };
    let after = rivals(down);
    assert!(
        after
            .iter()
            .any(|r| r.question == "Positive gravity" && r.choices == base)
    );
    assert!(after.iter().all(|r| r.choices != down));
}

#[test]
fn a_constant_is_the_median_ratio_and_counts_what_it_brings_within_the_limit() {
    let pairs = [(1.0, 10.0), (2.0, 20.0), (1.0, 20.0)];
    let c = constant(&pairs, 20.0).unwrap();
    assert!((c.median - 10.0).abs() < 1e-4, "{c:?}");
    assert!(c.deviation.abs() < 1e-4, "{c:?}");
    assert_eq!((c.within_median, c.within_scale), (2, 1));
    assert_eq!(constant(&[], 1.0), None);
    assert_eq!(median(vec![4.0, 1.0, 3.0, 2.0]), Some(2.5));
}

#[test]
fn a_species_group_counts_once_however_many_models_it_has() {
    let d = difference(&[
        ("many", 0.5, 0.4),
        ("many", 0.5, 0.4),
        ("many", 0.5, 0.4),
        ("one", 0.5, 0.6),
    ])
    .unwrap();
    assert_eq!((d.models, d.groups), (4, 2));
    assert!(d.mean.abs() < 1e-6, "{d:?}");
    // Two group means 0.2 apart: a standard error of 0.1.
    assert!((d.error.unwrap() - 0.1).abs() < 1e-6, "{d:?}");
    assert_eq!(difference(&[("one", 0.5, 0.4)]).unwrap().error, None);
    assert_eq!(difference(&[]), None);
}

#[test]
fn a_rival_is_adopted_only_past_the_margin_and_without_losing_models() {
    let of = |mean, error| {
        Some(Difference {
            models: 9,
            groups: 3,
            base: 0.5,
            rival: 0.5 + mean,
            mean,
            error,
        })
    };
    let of_free = |difference, keeps| verdict(difference, keeps, false);
    assert_eq!(of_free(of(-0.021, Some(0.01)), true), Verdict::Adopt);
    assert_eq!(of_free(of(-0.021, Some(0.01)), false), Verdict::Guarded);
    assert_eq!(of_free(of(-0.019, Some(0.01)), true), Verdict::NotDecided);
    assert_eq!(of_free(of(0.021, Some(0.01)), true), Verdict::Worse);
    assert_eq!(of_free(of(-0.5, None), true), Verdict::NotDecided);
    assert_eq!(of_free(None, true), Verdict::NotDecided);
    // A held rival that passes is not adopted; its other verdicts stand.
    assert_eq!(verdict(of(-0.021, Some(0.01)), true, true), Verdict::Held);
    assert_eq!(verdict(of(0.021, Some(0.01)), true, true), Verdict::Worse);
}

#[test]
fn of_the_rivals_that_pass_the_clearest_is_adopted() {
    let of = |mean, error| {
        Some(Difference {
            models: 9,
            groups: 3,
            base: 0.5,
            rival: 0.5 + mean,
            mean,
            error: Some(error),
        })
    };
    let results = [
        (Verdict::Adopt, of(-0.09, 0.03)),
        (Verdict::Guarded, of(-0.9, 0.01)),
        (Verdict::Adopt, of(-0.02, 0.005)),
        (Verdict::Adopt, of(-0.04, 0.01)),
    ];
    // The third and fourth are four standard errors closer; the first of
    // them wins. The second is clearer still and does not pass.
    assert_eq!(clearest(&results), Some(2));
    assert_eq!(clearest(&results[1..2]), None);
}

#[test]
fn the_fit_recovers_the_scale_a_reference_was_drawn_at() {
    let record = Record {
        editor_id: "Synth".to_owned(),
        model: "synth".to_owned(),
        icon: "leaves.dds".to_owned(),
        seeds: vec![1],
        leaf: None,
        bounds_height: None,
        billboard_height: Some(900.0),
    };
    let definition = Synth::tree().bytes();
    let prepared = crate::recon::variants::prepare(&record, &definition, &|_| true).expect("reads");
    let wood = Texture::new(1, 1, &[90, 70, 40, 255]).unwrap();
    let textures = Textures {
        bark: Some(&wood),
        foliage: Some(&wood),
    };
    let frame = Frame::of(None, Some(900.0)).unwrap();
    // The reference is one of the model's own trees, six times its size.
    let drawn = Choices {
        world_scale: 6.0,
        ..Choices::default()
    };
    let tree = prepared.grow_with(3, &drawn).expect("grows");
    let view = reference_view(&tree, textures, frame, 0.0, RENDER_SIZE);
    let reference =
        Reference::new(Silhouette::from_alpha(view.size, view.size, &view.alpha).unwrap());
    let subjects = [Subject {
        group: "synth",
        prepared,
        textures,
        frame,
        reference,
        billboard_height: Some(900.0),
    }];
    // Whatever scale the choices name, the run fits its own.
    let run = Run::new(&subjects, &drawn);
    assert!((run.scale / 6.0 - 1.0).abs() < 0.1, "{}", run.scale);
    assert_eq!((run.grown(), run.within_height(&subjects)), (1, 1));
    let own = run.distances[0].expect("grown");
    // Drawn at the wrong scale it would be far from its own reference.
    let frame_wrong = Frame {
        side: frame.side / 2.0,
        ..frame
    };
    let trees = [subjects[0]
        .prepared
        .grow_with(3, &Choices::default())
        .unwrap()];
    let off = generated_spread(&trees, textures, frame_wrong).unwrap();
    let off = spread_distance(&off, subjects[0].reference.spread());
    assert!(own < 0.15 && off > 2.0 * own, "{own} {off}");

    // One species group gives no standard error, so nothing can pass: the
    // search ends where it started, with the fitted scale rounded.
    let search = Search::new(&subjects, Choices::FIRST_BUILT);
    assert!(search.settled());
    assert_eq!(search.rounds.len(), 1);
    let end = search.end().expect("settled");
    assert_eq!(end.world_scale, search.rounds[0].run.scale.round());
    assert_eq!(
        Choices {
            world_scale: 1.0,
            ..end
        },
        Choices::FIRST_BUILT
    );
    let report = search.render(&subjects);
    assert!(
        report.contains("Nothing is adopted: the search ends."),
        "{report}"
    );
    assert!(
        report.contains("| target height | generated height | 1 |"),
        "{report}"
    );
}
