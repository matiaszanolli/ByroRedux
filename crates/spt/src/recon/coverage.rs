//! Parameter coverage: for each corpus file, how many of each family's tags
//! are in each parameter state of the `TREE-` PRD §3 (TREE-DEC-005).
//!
//! The states come from what the code in this crate does, so the report moves
//! when it does. **Consumed** and **Provisional** are the entries decoding the
//! file for the generator actually took ([`Definition::read`]), in the state
//! the parameter table records for them (TREE-DEC-002); the report also lists
//! those parameters (TREE-DEC-012). A count is of tags as they occur: a tag
//! that repeats once per level counts once per level, and only the
//! occurrences the generator takes count as read.

use super::census::{FAMILIES, family};
use crate::curve::{CURVE_TAGS, parse_curve};
use crate::generate::{Definition, Evidence, Limits, NameSource, NameState, PARAMS, ParamInfo};
use crate::parser::parse_spt;
use crate::scene::{SptScene, SptValue, TagEntry};
use std::collections::{BTreeMap, BTreeSet};

/// The `TREE-` PRD §3 parameter states, in the order of the report's columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamState {
    /// Name verified (TREE-DEC-011), and read by the generator.
    Consumed,
    /// Named from a lead and read by the generator.
    Provisional,
    /// Walked and typed; no generator reads it, for a stated reason.
    Decoded,
    /// Walked into untyped values.
    Raw,
    /// Past the point where the walk stopped.
    Unwalked,
}

/// Why a [`ParamState::Decoded`] tag is not read by a generator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DecodedReason {
    Marker,
    Curve,
    LevelCount,
    Generation,
}

impl DecodedReason {
    pub fn describe(self) -> &'static str {
        match self {
            Self::Marker => "section marker: it carries no value",
            Self::Curve => {
                "curve, parsed into control points: the generator does not read it (wind \
                 bending, or leaves and fronds not built yet)"
            }
            Self::LevelCount => {
                "level count: the reader groups levels by it; the generator took none from this file"
            }
            Self::Generation => {
                "generation value of the leaf level, read as a number: leaves are not built yet"
            }
        }
    }
}

/// The state of every walked entry of one file, in stream order, with the
/// reason of each Decoded one. Unwalked tags are not entries.
pub fn states(scene: &SptScene) -> Vec<(&TagEntry, ParamState, Option<DecodedReason>)> {
    // The 6010–6012 that `levels()` hands to a following level, by offset. The
    // last block's own three describe no level, so they stay Raw.
    let levels = scene.levels();
    let levels_read = levels.is_some();
    let generation: BTreeSet<usize> = levels
        .iter()
        .flatten()
        .flat_map(|level| (6010..=6012).filter_map(|tag| level.generation_setting(tag)))
        .filter(|e| e.value.as_f32().is_some())
        .map(|e| e.offset)
        .collect();
    // What decoding for the generator takes. A file it cannot decode gives it
    // nothing.
    let read: BTreeMap<usize, ParamInfo> = Definition::read(scene, Limits::FULL.levels)
        .map(|read| read.reads.iter().map(|r| (r.offset, r.param)).collect())
        .unwrap_or_default();
    scene
        .entries
        .iter()
        .map(|entry| {
            if let Some(param) = read.get(&entry.offset) {
                let state = match param.state {
                    NameState::Consumed(_) => ParamState::Consumed,
                    NameState::Provisional => ParamState::Provisional,
                };
                return (entry, state, None);
            }
            let reason = match &entry.value {
                SptValue::Bare => Some(DecodedReason::Marker),
                SptValue::String(text)
                    if CURVE_TAGS.contains(&entry.tag) && parse_curve(text).is_some() =>
                {
                    Some(DecodedReason::Curve)
                }
                _ if entry.tag == 1014 && levels_read => Some(DecodedReason::LevelCount),
                _ if generation.contains(&entry.offset) => Some(DecodedReason::Generation),
                _ => None,
            };
            let state = if reason.is_some() {
                ParamState::Decoded
            } else {
                ParamState::Raw
            };
            (entry, state, reason)
        })
        .collect()
}

/// Tags per state, indexed by [`ParamState`]. The Unwalked column stays 0
/// here: how many tags follow a stop is unknown.
type Counts = [usize; 5];
/// [`Counts`] per family, indexed by family number less one.
type ByFamily = [Counts; FAMILIES.len()];

#[derive(Debug)]
struct FileRow {
    game: String,
    path: String,
    families: ByFamily,
    /// Why the walk stopped, and the bytes from there to the end of the file.
    stop: Option<(String, usize)>,
}

/// The coverage of a corpus. Feed every file to [`Coverage::add`].
#[derive(Debug, Default)]
pub struct Coverage {
    files: Vec<FileRow>,
    /// Decoded tags per reason: distinct tag numbers, and occurrences.
    reasons: BTreeMap<DecodedReason, (BTreeSet<u32>, usize)>,
}

impl Coverage {
    /// Count one file. A file without the `.spt` magic is a row with no tags
    /// and every byte unread.
    pub fn add(&mut self, game: &str, path: &str, bytes: &[u8]) {
        let mut families = ByFamily::default();
        let stop = match parse_spt(bytes) {
            Ok(scene) => {
                for (entry, state, reason) in states(&scene) {
                    families[usize::from(family(entry.tag)) - 1][state as usize] += 1;
                    if let Some(reason) = reason {
                        let row = self.reasons.entry(reason).or_default();
                        row.0.insert(entry.tag);
                        row.1 += 1;
                    }
                }
                scene.stop.map(|stop| {
                    let unread = bytes.len().saturating_sub(stop.offset);
                    (stop.to_string(), unread)
                })
            }
            Err(error) => Some((error.to_string(), bytes.len())),
        };
        self.files.push(FileRow {
            game: game.to_owned(),
            path: path.to_owned(),
            families,
            stop,
        });
    }

    /// Whether there is at least one file and every file walked to its end.
    pub fn complete(&self) -> bool {
        !self.files.is_empty() && self.files.iter().all(|f| f.stop.is_none())
    }

    /// The games in the order they were first added.
    fn games(&self) -> Vec<&str> {
        let mut games: Vec<&str> = Vec::new();
        for file in &self.files {
            if !games.contains(&file.game.as_str()) {
                games.push(&file.game);
            }
        }
        games
    }

    /// The Markdown report, deterministic for a given corpus and file order.
    pub fn render(&self) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        let o = &mut out;
        // `fmt::Write` into a `String` cannot fail.
        let _ = writeln!(
            o,
            "## Walk coverage\n\n| Game | Corpus files | Walked to the end | Walk coverage |\n\
             |---|---:|---:|---:|"
        );
        for game in self.games() {
            let files = self.files.iter().filter(|f| f.game == game);
            let all = files.clone().count();
            let whole = files.filter(|f| f.stop.is_none()).count();
            let _ = writeln!(o, "| {game} | {all} | {whole} | {} |", percent(whole, all));
        }
        for file in &self.files {
            if let Some((stop, unread)) = &file.stop {
                let _ = writeln!(
                    o,
                    "\n- `{}`: {stop}; {unread} bytes unread, the tags in them Unwalked",
                    file.path
                );
            }
        }

        let _ = writeln!(
            o,
            "\n## Tags by state, per game and family\n\nUnwalked is `?` where a walk stopped: \
             the number of tags past a stop is unknown.\nParameter coverage is Consumed ÷ tags \
             present, with the Provisional share beside it."
        );
        for game in self.games() {
            let stopped = self
                .files
                .iter()
                .any(|f| f.game == game && f.stop.is_some());
            let mut total = ByFamily::default();
            for file in self.files.iter().filter(|f| f.game == game) {
                for (sum, counts) in total.iter_mut().zip(&file.families) {
                    add_counts(sum, counts);
                }
            }
            let _ = writeln!(
                o,
                "\n### {game}\n\n| Family | Tags present | Consumed | Provisional | Decoded | \
                 Raw | Unwalked | Parameter coverage |\n|---|---:|---:|---:|---:|---:|---:|---|"
            );
            let mut all = Counts::default();
            for (number, (name, counts)) in (1..).zip(FAMILIES.iter().zip(&total)) {
                let _ = writeln!(o, "| {number}. {name} | {} |", state_cells(counts, stopped));
                add_counts(&mut all, counts);
            }
            let _ = writeln!(o, "| **All** | {} |", state_cells(&all, stopped));
        }

        let _ = writeln!(
            o,
            "\n## Parameters the generator reads\n\nEvery name came from a lead \
             (`crates/spt/src/names.rs`). A Consumed name was then verified, by the\n\
             evidence shown; a Provisional one is read but not verified.\n\n\
             | Tag | Name | Name source | State | Evidence |\n|---:|---|---|---|---|"
        );
        for param in PARAMS {
            let source = match param.source {
                NameSource::SpttoolsLead => "spttools lead",
            };
            let (state, evidence) = match param.state {
                NameState::Provisional => ("Provisional", String::new()),
                NameState::Consumed(Evidence::Structural(check)) => {
                    ("Consumed", format!("structural ({check})"))
                }
                NameState::Consumed(Evidence::GeneratorFit) => {
                    ("Consumed", "generator-fit".to_owned())
                }
            };
            let _ = writeln!(
                o,
                "| {} | {} | {source} | {state} | {evidence} |",
                param.tag,
                param.name()
            );
        }

        let _ = writeln!(
            o,
            "\n## Why each Decoded tag is not read\n\n| Reason | Distinct tags | Occurrences |\n\
             |---|---:|---:|"
        );
        for (reason, (tags, occurrences)) in &self.reasons {
            let _ = writeln!(
                o,
                "| {} | {} | {occurrences} |",
                reason.describe(),
                tags.len()
            );
        }

        let _ = writeln!(
            o,
            "\n## Per file\n\nEach cell is Consumed/Provisional/Decoded/Raw/Unwalked for one \
             family, numbered as above;\n`-` is a family the file has no tag of.\n"
        );
        let columns: String = (1..=FAMILIES.len()).map(|n| format!(" {n} |")).collect();
        let _ = writeln!(o, "| File |{columns}");
        let _ = writeln!(o, "|---|{}", "---|".repeat(FAMILIES.len()));
        for file in &self.files {
            let cells: String = file
                .families
                .iter()
                .map(|&[c, p, d, r, _]| match (c + p + d + r, &file.stop) {
                    (0, None) => " - |".to_owned(),
                    (_, None) => format!(" {c}/{p}/{d}/{r}/0 |"),
                    (_, Some(_)) => format!(" {c}/{p}/{d}/{r}/? |"),
                })
                .collect();
            let _ = writeln!(o, "| `{}` |{cells}", file.path);
        }
        out
    }
}

fn add_counts(sum: &mut Counts, counts: &Counts) {
    for (s, c) in sum.iter_mut().zip(counts) {
        *s += c;
    }
}

fn percent(part: usize, whole: usize) -> String {
    if whole == 0 {
        return "-".to_owned();
    }
    format!("{:.1} %", 100.0 * part as f64 / whole as f64)
}

/// `present | consumed | provisional | decoded | raw | unwalked | coverage`.
fn state_cells(&[c, p, d, r, _]: &Counts, stopped: bool) -> String {
    let present = c + p + d + r;
    let unwalked = if stopped { "?" } else { "0" };
    format!(
        "{present} | {c} | {p} | {d} | {r} | {unwalked} | {} (Provisional {})",
        percent(c, present),
        percent(p, present)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level::{LEVEL_CLOSE, LEVEL_OPEN, LEVEL_TAGS};
    use crate::version::MAGIC_HEAD;

    fn word(out: &mut Vec<u8>, v: u32) {
        out.extend_from_slice(&v.to_le_bytes());
    }

    fn string(out: &mut Vec<u8>, tag: u32, text: &str) {
        word(out, tag);
        word(out, text.len() as u32);
        out.extend_from_slice(text.as_bytes());
    }

    const CURVE: &str = "BezierSpline 0 1 0 { 2 0 1 1 0 0.1 1 0 1 0 0.1 }";

    /// A two-level file: a bark texture, the level count and two blocks whose
    /// only curve is 6000.
    fn two_levels() -> Vec<u8> {
        let mut out = MAGIC_HEAD.to_vec();
        string(&mut out, 2000, "bark.dds");
        word(&mut out, 1014);
        word(&mut out, 2);
        for _ in 0..2 {
            word(&mut out, LEVEL_OPEN);
            for tag in LEVEL_TAGS {
                match tag {
                    6000 => string(&mut out, tag, CURVE),
                    6001..=6007 | 6017 => string(&mut out, tag, ""),
                    6015 | 6016 => {
                        word(&mut out, tag);
                        out.push(0);
                    }
                    _ => {
                        word(&mut out, tag);
                        word(&mut out, 0);
                    }
                }
            }
            word(&mut out, LEVEL_CLOSE);
        }
        out
    }

    #[test]
    fn only_typed_values_and_markers_are_decoded() {
        let scene = parse_spt(&two_levels()).expect("magic");
        assert_eq!(scene.stop, None);
        let decoded: Vec<_> = states(&scene)
            .into_iter()
            .filter_map(|(e, state, reason)| {
                assert_eq!(state == ParamState::Decoded, reason.is_some());
                assert!(matches!(state, ParamState::Decoded | ParamState::Raw));
                reason.map(|r| (e.tag, r))
            })
            .collect();
        use DecodedReason::*;
        // The first block's 6010–6012 describe level 1; the last block's three
        // describe no level and stay Raw, as do the texture path and the empty
        // curve slots.
        assert_eq!(
            decoded,
            [
                (1014, LevelCount),
                (LEVEL_OPEN, Marker),
                (6000, Curve),
                (6010, Generation),
                (6011, Generation),
                (6012, Generation),
                (LEVEL_CLOSE, Marker),
                (LEVEL_OPEN, Marker),
                (6000, Curve),
                (LEVEL_CLOSE, Marker),
            ]
        );
    }

    #[test]
    fn without_levels_neither_the_count_nor_the_generation_values_are_decoded() {
        let mut bytes = two_levels();
        let declared = MAGIC_HEAD.len() + 4 + 4 + "bark.dds".len() + 4;
        bytes[declared] = 3;
        let scene = parse_spt(&bytes).expect("magic");
        assert!(scene.levels().is_none());
        assert!(states(&scene).iter().all(|(_, _, r)| matches!(
            r,
            None | Some(DecodedReason::Marker | DecodedReason::Curve)
        )));
    }

    #[test]
    fn a_stopped_walk_is_reported_and_its_unread_bytes_counted() {
        let mut bytes = two_levels();
        word(&mut bytes, 23002);
        word(&mut bytes, 7);
        let mut coverage = Coverage::default();
        coverage.add("Game", "whole.spt", &two_levels());
        assert!(coverage.complete());
        coverage.add("Game", "later-version.spt", &bytes);
        assert!(!coverage.complete());
        let report = coverage.render();
        assert!(report.contains("| Game | 2 | 1 | 50.0 % |"), "{report}");
        assert!(report.contains("23002"), "{report}");
        assert!(report.contains("8 bytes unread"), "{report}");
        let row = report
            .lines()
            .find(|l| l.starts_with("| `later-version.spt` |"))
            .expect("per-file row");
        assert!(row.contains("/? |"), "{row}");
    }
}
