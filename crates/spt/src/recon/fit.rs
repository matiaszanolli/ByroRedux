//! Running one reading against another over tuning-set models (#7459, #7460):
//! the evidence a default in `generate/readings.rs` is chosen on. The command
//! is `examples/spt_compare.rs --readings`.
//!
//! **Choosing is all this does.** It verifies no name: that takes the
//! TREE-VER-010 test, on held-out species, which it never grows.
//!
//! The rule was set before any rival was run:
//!
//! 1. The measure is the spread distance from a model's own reference, the
//!    TREE-VER-010 default.
//! 2. Every set of choices is fitted its own world scale, the median over its
//!    models of target height ÷ height at scale 1, so that a difference in
//!    size alone neither helps nor hurts a reading.
//! 3. A rival is compared with the reading in use on the models both can
//!    grow. It is **adopted** only if it is closer by more than twice the
//!    standard error of the difference across species groups, loses no model
//!    to a budget, and brings no fewer models within the height limit.
//! 4. One reading changes at a time.
//!
//! One step was added **after the first round's results were seen**: the rule
//! did not say what follows when several rivals pass. [`search`] now adopts
//! the one clearest of them, by its difference in standard errors, and tries
//! every rival again from there, until none passes. For the two angle
//! constants the rivals are none, half and twice the value in use. The world
//! scale is not searched: it is the last round's fitted scale to the nearest
//! whole number.
//!
//! The rivals for which branches carry leaves were added **after the Phase 2
//! sheets were seen** with bare branches on them. The rule did not prefer
//! either, and the owner then chose one of them by eye. Later the same day
//! (2026-12-07) a change to how twigs are shared moved the search's end, and
//! the owner kept the two angle constants as they were, without sheets of the
//! other values. [`Choices::SEARCH_START`] holds what the owner chose: the
//! rivals to it are still measured and are never adopted.

use super::compare::{
    Frame, MAX_HEIGHT_ERROR, Reference, SCORING_SEEDS, Textures, generated_spread, shape,
};
use super::silhouette::spread_distance;
use super::variants::Prepared;
use crate::generate::{
    Carriers, Choices, Count, Header, LeafOffset, Points, Position, Pull, Spread,
};
use std::collections::BTreeMap;
use std::fmt::Write;

/// One distinct tuning-set model, ready to grow.
pub struct Subject<'a> {
    pub group: &'static str,
    pub prepared: Prepared,
    pub textures: Textures<'a>,
    /// The frame its reference is read in.
    pub frame: Frame,
    pub reference: Reference,
    /// `BNAM`'s height: record data that no image enters.
    pub billboard_height: Option<f32>,
}

/// One rival to a set of choices.
#[derive(Debug, Clone)]
pub struct Rival {
    pub question: &'static str,
    pub reading: String,
    pub choices: Choices,
    /// The reading in use was chosen by the owner: this one is measured and
    /// never adopted.
    pub held: bool,
}

/// Every single change to `base` that is tried.
pub fn rivals(base: Choices) -> Vec<Rival> {
    let mut out = Vec::new();
    let mut add = |question, reading: String, choices: Choices| {
        if choices != base && !out.iter().any(|r: &Rival| r.choices == choices) {
            out.push(Rival {
                question,
                reading,
                choices,
                held: choices.carriers != base.carriers
                    || choices.gravity_degrees != base.gravity_degrees
                    || choices.disturbance_degrees != base.disturbance_degrees,
            });
        }
    };
    for (header, reading) in [
        (Header::Range, "values at shape 0 and 1"),
        (Header::BaseAndScale, "base and scale"),
    ] {
        add(
            "Curve header `a b`",
            reading.to_owned(),
            Choices { header, ..base },
        );
    }
    for (spread, reading) in [
        (Spread::Added, "added"),
        (Spread::Share, "a share of the value"),
    ] {
        add(
            "Curve header `c`",
            reading.to_owned(),
            Choices { spread, ..base },
        );
    }
    for (points, reading) in [
        (Points::Bezier, "cubic Bézier"),
        (Points::Linear, "straight lines"),
    ] {
        add(
            "Curve points",
            reading.to_owned(),
            Choices { points, ..base },
        );
    }
    for (position, reading) in [
        (Position::InRange, "within the generation range"),
        (Position::OnParent, "along the whole parent"),
    ] {
        add(
            "Where a child's curves are read",
            reading.to_owned(),
            Choices { position, ..base },
        );
    }
    for (count, reading) in [
        (Count::LevelTotal, "total for the level"),
        (Count::PerParent, "per parent"),
        (Count::PerParentLength, "per parent length"),
    ] {
        add(
            "Tag 6012 counts",
            reading.to_owned(),
            Choices { count, ..base },
        );
    }
    for (gravity, reading) in [(Pull::Up, "turns up"), (Pull::Down, "turns down")] {
        add(
            "Positive gravity",
            reading.to_owned(),
            Choices { gravity, ..base },
        );
    }
    for (leaf_offset, reading) in [
        (LeafOffset::Outward, "moves the card outward"),
        (LeafOffset::None, "is not applied"),
    ] {
        add(
            "Leaf block 6004",
            reading.to_owned(),
            Choices {
                leaf_offset,
                ..base
            },
        );
    }
    for (carriers, reading) in [
        (Carriers::LastLevel, "the last branch level"),
        (Carriers::Childless, "every branch with none of its own"),
        (Carriers::EveryBranch, "every branch above the trunk"),
    ] {
        add(
            "Branches carrying leaves",
            reading.to_owned(),
            Choices { carriers, ..base },
        );
    }
    for gravity_degrees in [0.0, base.gravity_degrees / 2.0, base.gravity_degrees * 2.0] {
        add(
            "Turn per unit of gravity",
            format!("{gravity_degrees}°"),
            Choices {
                gravity_degrees,
                ..base
            },
        );
    }
    for disturbance_degrees in [
        0.0,
        base.disturbance_degrees / 2.0,
        base.disturbance_degrees * 2.0,
    ] {
        add(
            "Turn per unit of disturbance",
            format!("{disturbance_degrees}°"),
            Choices {
                disturbance_degrees,
                ..base
            },
        );
    }
    out
}

/// A model's size under one set of choices, at world scale 1, as means over
/// the scoring seeds.
#[derive(Debug, Clone, Copy)]
struct Sized {
    height: f32,
    /// Twice the farthest drawn pixel from the axis.
    width: f32,
    trunk: f32,
    /// How many scoring seeds stand on the ground, and look the same size
    /// from every side, within the limits.
    grounded: usize,
    round: usize,
}

/// `None` when a scoring seed has no geometry.
fn sized(subject: &Subject<'_>, choices: &Choices) -> Option<Sized> {
    let mut sum = Sized {
        height: 0.0,
        width: 0.0,
        trunk: 0.0,
        grounded: 0,
        round: 0,
    };
    let mut seeds = 0;
    for seed in SCORING_SEEDS {
        let tree = subject.prepared.grow_with(seed, choices).ok()?;
        let measured = shape(&tree, subject.textures)?;
        sum.height += measured.height;
        sum.width += measured.width;
        sum.trunk += tree.branches.first()?.length;
        sum.grounded += usize::from(measured.on_ground());
        sum.round += usize::from(measured.round_enough());
        seeds += 1;
    }
    let mean = |total: f32| total / seeds as f32;
    Some(Sized {
        height: mean(sum.height),
        width: mean(sum.width),
        trunk: mean(sum.trunk),
        ..sum
    })
}

/// The middle value; the mean of the middle two of an even count.
fn median(mut values: Vec<f32>) -> Option<f32> {
    values.sort_by(f32::total_cmp);
    let n = values.len();
    (n > 0).then(|| (values[(n - 1) / 2] + values[n / 2]) / 2.0)
}

/// How well one constant turns `predicted` into `wanted`: the constant as
/// the median of their ratios, the typical share a ratio is off it, and how
/// many pairs `scale` brings within the height limit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Constant {
    pub median: f32,
    pub deviation: f32,
    /// Within the limit at the median, and at `scale`.
    pub within_median: usize,
    pub within_scale: usize,
}

fn within(predicted: f32, wanted: f32) -> bool {
    (predicted - wanted).abs() / wanted <= MAX_HEIGHT_ERROR + 1e-6
}

/// `pairs` are (predicted, wanted). `None` without any.
pub fn constant(pairs: &[(f32, f32)], scale: f32) -> Option<Constant> {
    let logs: Vec<f32> = pairs.iter().map(|(p, w)| (w / p).ln()).collect();
    let middle = median(logs.clone())?;
    let deviation = median(logs.iter().map(|l| (l - middle).abs()).collect())?;
    let count = |k: f32| pairs.iter().filter(|(p, w)| within(k * p, *w)).count();
    Some(Constant {
        median: middle.exp(),
        deviation: deviation.exp() - 1.0,
        within_median: count(middle.exp()),
        within_scale: count(scale),
    })
}

/// Everything one set of choices gives over the subjects, in their order.
pub struct Run {
    sized: Vec<Option<Sized>>,
    /// The fitted world scale.
    pub scale: f32,
    /// Each model's spread distance at that scale.
    distances: Vec<Option<f32>>,
}

impl Run {
    pub fn new(subjects: &[Subject<'_>], choices: &Choices) -> Self {
        // Grown at scale 1: scaling a tree only scales what is measured.
        let unscaled = Choices {
            world_scale: 1.0,
            ..*choices
        };
        let sized: Vec<Option<Sized>> = subjects.iter().map(|s| sized(s, &unscaled)).collect();
        let ratios = subjects
            .iter()
            .zip(&sized)
            .filter_map(|(subject, sized)| {
                let target = subject.reference.target_height(subject.frame);
                Some((target / (*sized)?.height).ln())
            })
            .collect();
        let scale = median(ratios).map_or(1.0, f32::exp);
        let distances = subjects
            .iter()
            .zip(&sized)
            .map(|(subject, sized)| {
                (*sized)?;
                let trees: Vec<_> = SCORING_SEEDS
                    .map(|seed| subject.prepared.grow_with(seed, &unscaled))
                    .collect::<Result<_, _>>()
                    .ok()?;
                // A tree drawn `scale` times larger is the same picture as
                // one drawn in a frame `scale` times smaller.
                let frame = Frame {
                    side: subject.frame.side / scale,
                    ..subject.frame
                };
                let spread = generated_spread(&trees, subject.textures, frame)?;
                Some(spread_distance(&spread, subject.reference.spread()))
            })
            .collect();
        Self {
            sized,
            scale,
            distances,
        }
    }

    pub fn grown(&self) -> usize {
        self.sized.iter().flatten().count()
    }

    /// Models whose mean height at the fitted scale is within the limit.
    pub fn within_height(&self, subjects: &[Subject<'_>]) -> usize {
        subjects
            .iter()
            .zip(&self.sized)
            .filter(|(subject, sized)| {
                sized.is_some_and(|s| {
                    let target = subject.reference.target_height(subject.frame);
                    within(self.scale * s.height, target)
                })
            })
            .count()
    }

    fn seeds(&self, count: fn(&Sized) -> usize) -> usize {
        self.sized.iter().flatten().map(count).sum()
    }
}

/// A rival's distances less the base's, over the models both grew.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Difference {
    pub models: usize,
    pub groups: usize,
    /// Each side's distance, as the mean over species groups of each group's
    /// mean.
    pub base: f32,
    pub rival: f32,
    /// The mean over species groups of each group's mean difference;
    /// negative where the rival is closer.
    pub mean: f32,
    /// Its standard error. `None` with fewer than two groups.
    pub error: Option<f32>,
}

/// `pairs` are (group, base distance, rival distance).
pub fn difference(pairs: &[(&str, f32, f32)]) -> Option<Difference> {
    let mut groups: BTreeMap<&str, Vec<(f32, f32)>> = BTreeMap::new();
    for &(group, base, rival) in pairs {
        groups.entry(group).or_default().push((base, rival));
    }
    let mean = |values: &[f32]| values.iter().sum::<f32>() / values.len() as f32;
    let of_groups: Vec<(f32, f32)> = groups
        .values()
        .map(|models| {
            let (base, rival): (Vec<f32>, Vec<f32>) = models.iter().copied().unzip();
            (mean(&base), mean(&rival))
        })
        .collect();
    if of_groups.is_empty() {
        return None;
    }
    let (base, rival): (Vec<f32>, Vec<f32>) = of_groups.iter().copied().unzip();
    let changes: Vec<f32> = of_groups.iter().map(|(b, r)| r - b).collect();
    let overall = mean(&changes);
    let n = changes.len() as f32;
    let error = (changes.len() > 1).then(|| {
        let squares: f32 = changes.iter().map(|d| (d - overall).powi(2)).sum();
        (squares / (n - 1.0) / n).sqrt()
    });
    Some(Difference {
        models: pairs.len(),
        groups: changes.len(),
        base: mean(&base),
        rival: mean(&rival),
        mean: overall,
        error,
    })
}

/// What the rule says of a rival.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Adopt,
    /// Closer by the margin, and it loses models or heights.
    Guarded,
    /// Passes, and the owner chose the reading in use.
    Held,
    /// Farther by the margin.
    Worse,
    NotDecided,
}

pub fn verdict(
    difference: Option<Difference>,
    keeps_models_and_heights: bool,
    held: bool,
) -> Verdict {
    let Some(Difference {
        mean,
        error: Some(error),
        ..
    }) = difference
    else {
        return Verdict::NotDecided;
    };
    if mean < -2.0 * error {
        if !keeps_models_and_heights {
            Verdict::Guarded
        } else if held {
            Verdict::Held
        } else {
            Verdict::Adopt
        }
    } else if mean > 2.0 * error {
        Verdict::Worse
    } else {
        Verdict::NotDecided
    }
}

fn paired(subjects: &[Subject<'_>], base: &Run, rival: &Run) -> Vec<(&'static str, f32, f32)> {
    subjects
        .iter()
        .zip(base.distances.iter().zip(&rival.distances))
        .filter_map(|(s, (b, r))| Some((s.group, (*b)?, (*r)?)))
        .collect()
}

/// A rival's result in one round.
pub struct Tried {
    pub rival: Rival,
    pub run: Run,
    pub difference: Option<Difference>,
    pub verdict: Verdict,
}

/// One round of the search: the choices in use and every rival to them.
pub struct Round {
    pub choices: Choices,
    pub run: Run,
    pub tried: Vec<Tried>,
    /// Index of the rival adopted.
    pub adopted: Option<usize>,
}

/// More rounds than this means the search is not settling.
const MAX_ROUNDS: usize = 8;

/// The rival to adopt: of those that pass, the clearest, by its difference
/// in standard errors. The first of equals.
pub fn clearest(results: &[(Verdict, Option<Difference>)]) -> Option<usize> {
    let clarity = |difference: Option<Difference>| {
        difference.map_or(0.0, |d| match d.error {
            Some(error) if error > 0.0 => -d.mean / error,
            _ => f32::INFINITY,
        })
    };
    let mut best: Option<(usize, f32)> = None;
    for (i, &(verdict, difference)) in results.iter().enumerate() {
        let clear = clarity(difference);
        if verdict == Verdict::Adopt && best.is_none_or(|(_, most)| clear > most) {
            best = Some((i, clear));
        }
    }
    best.map(|(i, _)| i)
}

/// Rivals run on their own threads; the result does not depend on their
/// order of finishing.
fn round(subjects: &[Subject<'_>], choices: Choices, number: usize) -> Round {
    let rivals = rivals(choices);
    let (base, runs) = std::thread::scope(|scope| {
        let threads: Vec<_> = rivals
            .iter()
            .map(|rival| {
                scope.spawn(move || {
                    let run = Run::new(subjects, &rival.choices);
                    // A round takes minutes.
                    eprintln!("round {number}: {}: {}", rival.question, rival.reading);
                    run
                })
            })
            .collect();
        let base = Run::new(subjects, &choices);
        let runs: Vec<Run> = threads
            .into_iter()
            .map(|t| t.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
            .collect();
        (base, runs)
    });
    let tried: Vec<Tried> = rivals
        .into_iter()
        .zip(runs)
        .map(|(rival, run)| {
            let difference = difference(&paired(subjects, &base, &run));
            let keeps = run.grown() >= base.grown()
                && run.within_height(subjects) >= base.within_height(subjects);
            Tried {
                verdict: verdict(difference, keeps, rival.held),
                rival,
                run,
                difference,
            }
        })
        .collect();
    let results: Vec<_> = tried.iter().map(|t| (t.verdict, t.difference)).collect();
    Round {
        choices,
        run: base,
        adopted: clearest(&results),
        tried,
    }
}

/// The rounds from `start` until no rival passes.
pub struct Search {
    pub rounds: Vec<Round>,
}

impl Search {
    pub fn new(subjects: &[Subject<'_>], start: Choices) -> Self {
        let mut rounds = Vec::new();
        let mut choices = start;
        for number in 1..=MAX_ROUNDS {
            let next = round(subjects, choices, number);
            let adopted = next.adopted.map(|i| next.tried[i].rival.choices);
            rounds.push(next);
            match adopted {
                Some(adopted) => choices = adopted,
                None => break,
            }
        }
        Self { rounds }
    }

    /// Whether the last round found nothing more to adopt.
    pub fn settled(&self) -> bool {
        self.rounds.last().is_some_and(|r| r.adopted.is_none())
    }

    /// Where the search ends, with the last round's fitted world scale to the
    /// nearest whole number: what the generator's defaults should be.
    pub fn end(&self) -> Option<Choices> {
        let last = self.rounds.last().filter(|_| self.settled())?;
        Some(Choices {
            world_scale: last.run.scale.round().max(1.0),
            ..last.choices
        })
    }

    /// The report's Markdown sections: the size evidence for the choices the
    /// search ends at, then every round.
    pub fn render(&self, subjects: &[Subject<'_>]) -> String {
        let (Some(last), Some(end)) = (self.rounds.last(), self.end()) else {
            return format!("**The search had not settled after {MAX_ROUNDS} rounds.**\n");
        };
        let mut out = heights(subjects, &last.run, end.world_scale);
        let o = &mut out;
        // `fmt::Write` into a `String` cannot fail.
        let _ = writeln!(
            o,
            "\n## The search (#7460)\n\nRound 1 starts from the values the generator was \
             first built with, except what the owner\nchose: which branches carry leaves \
             and the turn per unit of gravity. The search moves neither,\nnor the turn per \
             unit of disturbance. Each row changes one thing from the choices in use in \
             its\nround. *Grown*: models whose every scoring seed has\ngeometry, of {}. *Scale*: \
             the row's own fitted world scale. *Height*: models within the\nheight limit at \
             it. *Ground*, *Cover*: scoring seeds within those limits. *Distance*: spread\n\
             distance from each model's own reference over the models both grew, in use → \
             rival (lower\nis closer), as the mean over species groups of each group's mean. \
             *Difference*: the same,\n± twice its standard error across the groups.",
            subjects.len()
        );
        for (number, round) in self.rounds.iter().enumerate() {
            let adopted = round.adopted.map_or_else(
                || "Nothing is adopted: the search ends.".to_owned(),
                |i| {
                    let rival = &round.tried[i].rival;
                    format!(
                        "Adopted: {}, {}.",
                        rival.question.to_lowercase(),
                        rival.reading
                    )
                },
            );
            let _ = writeln!(
                o,
                "\n### Round {}\n\n{adopted}\n\n| What | Reading | Grown | Scale | Height | \
                 Ground | Cover | Models (groups) | Distance | Difference | Verdict \
                 |\n|---|---|---:|---:|---:|---:|---:|---|---|---|---|",
                number + 1
            );
            let _ = writeln!(
                o,
                "| **In use** | | {} | {:.2} | {} | {} | {} | | | | |",
                round.run.grown(),
                round.run.scale,
                round.run.within_height(subjects),
                round.run.seeds(|s| s.grounded),
                round.run.seeds(|s| s.round),
            );
            for (i, tried) in round.tried.iter().enumerate() {
                let (models, distance, change) = match tried.difference {
                    None => ("none".to_owned(), "–".to_owned(), "–".to_owned()),
                    Some(d) => (
                        format!("{} ({})", d.models, d.groups),
                        format!("{:.3} → {:.3}", d.base, d.rival),
                        match d.error {
                            Some(error) => format!("{:+.4} ± {:.4}", d.mean, 2.0 * error),
                            None => format!("{:+.4}", d.mean),
                        },
                    ),
                };
                let word = match tried.verdict {
                    Verdict::Adopt if round.adopted == Some(i) => "**adopted**",
                    Verdict::Adopt => "passes; not the clearest",
                    Verdict::Guarded => "closer, but loses models or heights",
                    Verdict::Held => "passes; held by the owner's choice",
                    Verdict::Worse => "worse",
                    Verdict::NotDecided => "not decided",
                };
                let _ = writeln!(
                    o,
                    "| {} | {} | {} | {:.2} | {} | {} | {} | {models} | {distance} | {change} \
                     | {word} |",
                    tried.rival.question,
                    tried.rival.reading,
                    tried.run.grown(),
                    tried.run.scale,
                    tried.run.within_height(subjects),
                    tried.run.seeds(|s| s.grounded),
                    tried.run.seeds(|s| s.round),
                );
            }
        }
        out
    }
}

/// The size evidence (#7459): which quantity one constant turns into which
/// height most consistently.
fn heights(subjects: &[Subject<'_>], base: &Run, scale: f32) -> String {
    let grown: Vec<(&Subject<'_>, Sized)> = subjects
        .iter()
        .zip(&base.sized)
        .filter_map(|(subject, sized)| Some((subject, (*sized)?)))
        .collect();
    let mut out = format!(
        "## What one constant explains (#7459)\n\n{} of {} models have geometry on every \
         scoring seed. Heights and widths are means over those\nseeds at world scale 1. \
         *Constant*: the median ratio of the height wanted to the quantity.\n*Off by*: the \
         median share a model's own ratio is off it. The last two columns count models\n\
         within {:.0} % at that constant and at the world scale in use, {scale}. `BNAM` is \
         record data that no\nimage enters; the target is the reference's height \
         (TREE-GEN-008).\n\n| Height wanted | From | Models | Constant | Off by | Within, at \
         it | Within, at {scale} |\n|---|---|---:|---:|---:|---:|---:|\n",
        grown.len(),
        subjects.len(),
        MAX_HEIGHT_ERROR * 100.0,
    );
    type Wanted = fn(&Subject<'_>) -> Option<f32>;
    let wanted: [(&str, Wanted); 3] = [
        ("target height", |s| {
            Some(s.reference.target_height(s.frame))
        }),
        ("`BNAM` height", |s| s.billboard_height),
        ("framing height", |s| Some(s.frame.side)),
    ];
    type From = fn(&Subject<'_>, &Sized) -> f32;
    let from: [(&str, From); 5] = [
        ("size (2006)", |s, _| s.prepared.read.definition.size),
        ("trunk length", |_, m| m.trunk),
        // The rival unit: were the length, radius, distance and card
        // settings lengths of their own, a tree would have this shape and be
        // this high.
        ("generated height ÷ size (2006)", |s, m| {
            m.height / s.prepared.read.definition.size
        }),
        ("generated height", |_, m| m.height),
        ("larger of generated height and width", |_, m| {
            m.height.max(m.width)
        }),
    ];
    for (target, want) in wanted {
        for (name, predict) in from {
            let pairs: Vec<(f32, f32)> = grown
                .iter()
                .filter_map(|(s, m)| Some((predict(s, m), want(s)?)))
                .filter(|(p, w)| *p > 0.0 && *w > 0.0)
                .collect();
            if let Some(c) = constant(&pairs, scale) {
                let _ = writeln!(
                    out,
                    "| {target} | {name} | {} | {:.2} | {:.0} % | {} | {} |",
                    pairs.len(),
                    c.median,
                    c.deviation * 100.0,
                    c.within_median,
                    c.within_scale
                );
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
