use super::*;
use crate::recon::compare::rank_among;

fn rank(own: usize) -> Rank {
    Rank {
        own,
        group: own,
        group_size: 1,
        candidates: 100,
        distance: 0.1,
    }
}

#[test]
fn a_summary_gives_the_median_and_the_top_five_share() {
    assert_eq!(Summary::of(&[]), None);
    let odd = Summary::of(&[rank(9), rank(1), rank(5)]).expect("ranks");
    assert_eq!((odd.models, odd.median_rank), (3, 5.0));
    assert!(
        (odd.top_five_share - 2.0 / 3.0).abs() < 1e-6,
        "rank 5 is in the top five"
    );
    let even = Summary::of(&[rank(2), rank(6), rank(10), rank(4)]).expect("ranks");
    assert_eq!(even.median_rank, 5.0);
    assert_eq!(even.top_five_share, 0.5);
}

#[test]
fn the_gate_takes_the_larger_of_the_floor_and_the_fraction() {
    // Self-recognition low: the floor binds.
    let low = Gate::new(0.25, 0.30);
    assert_eq!(low.threshold, RECOGNITION_FLOOR);
    assert!(low.passes);
    assert!(!Gate::new(0.24, 0.30).passes);
    // Self-recognition high: 0.6 of it binds, so a generator that tells its
    // own trees apart well must also find their references.
    let high = Gate::new(0.50, 0.90);
    assert!((high.threshold - 0.54).abs() < 1e-6);
    assert!(!high.passes);
    assert!(Gate::new(0.55, 0.90).passes);
}

#[test]
fn self_recognition_ranks_generated_trees_like_references() {
    let a = [1.0, 0.0, 0.0, 0.0];
    let b = [0.0, 1.0, 0.0, 0.0];
    let c = [0.0, 0.0, 1.0, 1.0];
    let candidates = [("x", &a[..]), ("y", &b[..]), ("y", &c[..])];
    let near_b = [0.1, 0.9, 0.0, 0.0];
    assert_eq!(rank_among(&near_b, &candidates, 1).expect("own").own, 1);
    let r = rank_among(&near_b, &candidates, 2).expect("own");
    assert_eq!((r.own, r.group, r.group_size), (3, 1, 2));
    assert!(rank_among(&near_b, &candidates, 3).is_none());
}

fn score(generator: u64, passes: bool) -> Score {
    Score {
        generator,
        commit: "abc1234-dirty".into(),
        recognition: Summary {
            models: 60,
            median_rank: 12.5,
            top_five_share: 0.3,
        },
        self_recognition: Summary {
            models: 60,
            median_rank: 3.0,
            top_five_share: 0.7,
        },
        gate: Gate {
            threshold: 0.42,
            passes,
        },
    }
}

#[test]
fn the_record_reads_back_every_line_appended() {
    let mut text = RECORD_HEADER.to_owned();
    text += &ScoreRecord::line(&score(0xfeed, false));
    text += &ScoreRecord::line(&score(0xbeef, true));
    let record = ScoreRecord::parse(&text).expect("reads");
    assert_eq!(record.scores(), [score(0xfeed, false), score(0xbeef, true)]);
    assert!(record.has(0xfeed) && record.has(0xbeef) && !record.has(1));
    assert!(
        ScoreRecord::parse(RECORD_HEADER)
            .expect("reads")
            .scores()
            .is_empty()
    );
}

#[test]
fn a_record_that_cannot_be_trusted_does_not_read() {
    let good = ScoreRecord::line(&score(0xfeed, true));
    for bad in [
        good.replace("\tyes", "\tmaybe"),
        good.replace("000000000000feed", "feed"),
        good.replace("\t12.5\t", "\ttwelve\t"),
        good.replacen('\t', "", 1),
    ] {
        assert_eq!(ScoreRecord::parse(&bad).unwrap_err().line, 1, "{bad:?}");
    }
}

#[test]
fn the_checked_in_record_reads() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/held-out-scores.tsv");
    let text = std::fs::read_to_string(path).expect("the record is checked in");
    assert!(
        text.starts_with(RECORD_HEADER),
        "the header is the one written"
    );
    ScoreRecord::parse(&text).expect("held-out-scores.tsv reads");
}
