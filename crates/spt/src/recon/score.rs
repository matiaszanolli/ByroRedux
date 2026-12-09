//! The recognition score, self-recognition and the default-on gate (TREE PRD
//! `TREE-VER-019` to `-023`), with the record of every held-out computation.
//!
//! The numbers are the approved ones of PRD §8.1 (revision 18). A scoring run
//! computes and writes self-recognition before it reads any reference image
//! (`-020`); a held-out run appends its result to the record before it prints
//! it (`-022`, `-023`).

use super::compare::Rank;
use std::fmt::{self, Write as _};

/// The seed of each model's one tree that self-recognition ranks against: the
/// first outside the scoring seeds, 1–8 (`TREE-VER-020`).
pub const SELF_RECOGNITION_SEED: u32 = 9;
/// The held-out top-five share full trees need at least (`TREE-VER-021`).
pub const RECOGNITION_FLOOR: f32 = 0.25;
/// …and the share of held-out self-recognition they need at least.
pub const RECOGNITION_FRACTION: f32 = 0.6;

/// A set's ranks, summed up as §8 reports them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Summary {
    pub models: usize,
    pub median_rank: f32,
    /// Ranked in the top five ÷ models.
    pub top_five_share: f32,
}

impl Summary {
    /// `None` without a rank.
    pub fn of(ranks: &[Rank]) -> Option<Self> {
        if ranks.is_empty() {
            return None;
        }
        let mut own: Vec<usize> = ranks.iter().map(|r| r.own).collect();
        own.sort_unstable();
        let n = own.len();
        let median_rank = if n % 2 == 1 {
            own[n / 2] as f32
        } else {
            (own[n / 2 - 1] + own[n / 2]) as f32 / 2.0
        };
        let top = own
            .iter()
            .filter(|&&r| r <= super::compare::TOP_RANKS)
            .count();
        Some(Self {
            models: n,
            median_rank,
            top_five_share: top as f32 / n as f32,
        })
    }
}

/// The default-on gate (`TREE-VER-021`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gate {
    /// The larger of the floor and the fraction of self-recognition.
    pub threshold: f32,
    pub passes: bool,
}

impl Gate {
    /// From the held-out top-five shares of recognition and of
    /// self-recognition.
    pub fn new(recognition: f32, self_recognition: f32) -> Self {
        let threshold = RECOGNITION_FLOOR.max(RECOGNITION_FRACTION * self_recognition);
        Self {
            threshold,
            passes: recognition >= threshold,
        }
    }
}

/// One held-out score computation (`TREE-VER-023`).
#[derive(Debug, Clone, PartialEq)]
pub struct Score {
    /// `review::generator_version` of the output scored.
    pub generator: u64,
    /// The commit it was run at, `-dirty` with uncommitted changes. For people;
    /// the generator version is what is matched.
    pub commit: String,
    pub recognition: Summary,
    pub self_recognition: Summary,
    pub gate: Gate,
}

/// Why the record would not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

/// Every held-out score computed, passing or not, oldest first. The file is
/// only ever appended to.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScoreRecord {
    scores: Vec<Score>,
}

pub const RECORD_HEADER: &str = "# SpeedTree held-out recognition scores (TREE-VER-022, -023). \
Appended by `spt_compare --score held-out`; never edit or remove a row.\n# generator\tcommit\t\
models\tmedian rank\ttop-five share\tself: models\tself: median rank\tself: top-five share\t\
threshold\tpasses\n";

impl ScoreRecord {
    pub fn parse(text: &str) -> Result<Self, ParseError> {
        let mut scores = Vec::new();
        for (i, line) in text.lines().enumerate() {
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let fail = |message: String| ParseError {
                line: i + 1,
                message,
            };
            let cells: Vec<&str> = line.split('\t').collect();
            let [
                generator,
                commit,
                m,
                med,
                top,
                sm,
                smed,
                stop,
                threshold,
                passes,
            ] = cells[..]
            else {
                return Err(fail("expected ten cells".to_owned()));
            };
            let number = |cell: &str| {
                cell.parse::<f32>()
                    .map_err(|_| fail(format!("`{cell}` is not a number")))
            };
            let count = |cell: &str| {
                cell.parse::<usize>()
                    .map_err(|_| fail(format!("`{cell}` is not a count")))
            };
            if generator.len() != 16 {
                return Err(fail(format!("`{generator}` is not a 16-digit version")));
            }
            scores.push(Score {
                generator: u64::from_str_radix(generator, 16)
                    .map_err(|_| fail(format!("`{generator}` is not a version")))?,
                commit: commit.to_owned(),
                recognition: Summary {
                    models: count(m)?,
                    median_rank: number(med)?,
                    top_five_share: number(top)?,
                },
                self_recognition: Summary {
                    models: count(sm)?,
                    median_rank: number(smed)?,
                    top_five_share: number(stop)?,
                },
                gate: Gate {
                    threshold: number(threshold)?,
                    passes: match passes {
                        "yes" => true,
                        "no" => false,
                        other => return Err(fail(format!("`{other}` is not yes or no"))),
                    },
                },
            });
        }
        Ok(Self { scores })
    }

    /// The line to append for `score`.
    pub fn line(score: &Score) -> String {
        let mut out = String::new();
        let (r, s) = (&score.recognition, &score.self_recognition);
        // `fmt::Write` into a `String` cannot fail.
        let _ = writeln!(
            out,
            "{:016x}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            score.generator,
            score.commit,
            r.models,
            r.median_rank,
            r.top_five_share,
            s.models,
            s.median_rank,
            s.top_five_share,
            score.gate.threshold,
            if score.gate.passes { "yes" } else { "no" },
        );
        out
    }

    pub fn scores(&self) -> &[Score] {
        &self.scores
    }

    /// Whether a held-out score of this generator version is recorded, which
    /// held-out review needs first (`TREE-VER-022`).
    pub fn has(&self, generator: u64) -> bool {
        self.scores.iter().any(|s| s.generator == generator)
    }
}

#[cfg(test)]
mod tests;
