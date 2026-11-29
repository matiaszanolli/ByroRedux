//! Every variant's outcome (TREE-DEC-008): one variant per `TREE` record and
//! seed, generated against the archives, with the reason for each one that is
//! not Generated (TREE-GEN-018) and each part left out for want of a texture
//! (TREE-GEN-031).
//!
//! Results are split into the tuning and held-out species sets of the
//! approved split (TREE-VER-012). Looking at a held-out model's own result to
//! change the generator moves its group to the tuning set (TREE-VER-013), so
//! the report names held-out variants only when asked to.

use crate::generate::{
    Choices, Definition, DefinitionRead, LeafShape, Limits, Outcome, Part, TreeInputs,
    TreeTextures, generate,
};
use crate::parser::parse_spt;
use crate::textures::Resolution;
use std::collections::{BTreeMap, BTreeSet};

/// The approved split (PRD revision 10). Not to be edited.
const SPLIT: &str = include_str!("../../docs/species-split.md");

/// The species set a definition belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SpeciesSet {
    Tuning,
    HeldOut,
}

impl SpeciesSet {
    pub fn label(self) -> &'static str {
        match self {
            Self::Tuning => "tuning",
            Self::HeldOut => "held out",
        }
    }
}

/// Each definition the approved split lists, as its set and its `game:stem`
/// name.
fn listed() -> Vec<(SpeciesSet, &'static str)> {
    let mut listed = Vec::new();
    let mut section = None;
    for line in SPLIT.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            section = match heading.trim() {
                "Tuning" => Some(SpeciesSet::Tuning),
                "Held out" => Some(SpeciesSet::HeldOut),
                _ => None,
            };
            continue;
        }
        let (Some(set), Some(row)) = (section, line.strip_prefix('|')) else {
            continue;
        };
        // Group, stratum, why forced, definitions.
        let Some(definitions) = row.split('|').nth(3) else {
            continue;
        };
        for definition in definitions.split(',') {
            let name = definition.trim().trim_end_matches(" (unused)");
            if name.contains(':') {
                listed.push((set, name));
            }
        }
    }
    listed
}

/// The set of every definition in the split, by file stem. Sets are of species
/// groups, so a stem has one set in every game; the file lists a definition
/// two games share only once.
pub fn approved_split() -> BTreeMap<&'static str, SpeciesSet> {
    listed()
        .into_iter()
        .filter_map(|(set, name)| Some((name.split_once(':')?.1, set)))
        .collect()
}

/// What the report needs of one `TREE` record.
#[derive(Debug, Clone)]
pub struct Record {
    pub editor_id: String,
    /// The model's file stem, lower case.
    pub model: String,
    pub icon: String,
    /// `SNAM`, as authored.
    pub seeds: Vec<u32>,
    /// `CNAM`'s leaf values; `None` without one.
    pub leaf: Option<LeafShape>,
}

/// One variant's result.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub game: &'static str,
    pub set: SpeciesSet,
    pub editor_id: String,
    pub model: String,
    /// `None` when the record has no seed and the definition cannot be read.
    pub seed: Option<u32>,
    pub outcome: Outcome,
    /// Why it is not Generated, empty when it is.
    pub reasons: Vec<String>,
    /// Each part left out, with the texture paths tried.
    pub left_out: Vec<(Part, Vec<String>)>,
}

/// The record's seeds, distinct and in authored order; without any, the
/// definition's main seed (**reading**, #7461).
fn seeds_of(record: &Record, read: Option<&DefinitionRead>) -> Vec<Option<u32>> {
    let mut seen = BTreeSet::new();
    let seeds: Vec<Option<u32>> = record
        .seeds
        .iter()
        .filter(|&&s| seen.insert(s))
        .map(|&s| Some(s))
        .collect();
    if seeds.is_empty() {
        vec![read.map(|r| r.main_seed)]
    } else {
        seeds
    }
}

/// A missing texture, with every path tried (TREE-GEN-017).
fn unresolved(reason: String, resolution: &Resolution) -> String {
    if resolution.tried.is_empty() {
        format!("{reason}: no path is named")
    } else {
        format!("{reason}: tried `{}`", resolution.tried.join("`, `"))
    }
}

/// The variants of one record, given its definition's bytes. `exists`
/// answers for a texture path under `textures\`.
pub fn variants(
    game: &'static str,
    set: SpeciesSet,
    record: &Record,
    definition: &[u8],
    exists: &dyn Fn(&str) -> bool,
) -> Vec<Row> {
    let row = |seed, outcome, reasons, left_out| Row {
        game,
        set,
        editor_id: record.editor_id.clone(),
        model: record.model.clone(),
        seed,
        outcome,
        reasons,
        left_out,
    };
    let read = match parse_spt(definition) {
        Err(error) => Err(error.to_string()),
        Ok(scene) => {
            Definition::read(&scene, Limits::FULL.levels).map_err(|fallback| fallback.to_string())
        }
    };
    let seeds = seeds_of(record, read.as_ref().ok());
    let read = match read {
        Ok(read) => read,
        Err(reason) => {
            return seeds
                .into_iter()
                .map(|s| row(s, Outcome::Fallback, vec![reason.clone()], Vec::new()))
                .collect();
        }
    };
    let textures: TreeTextures = read.textures.resolve(Some(&record.icon), exists);
    seeds
        .into_iter()
        .flatten()
        .map(|seed| {
            let result = generate(
                &TreeInputs {
                    definition: &read.definition,
                    seed,
                    leaf: record.leaf.unwrap_or_default(),
                    textures: textures.sources(),
                },
                &Choices::default(),
                &Limits::FULL,
            );
            let outcome = Outcome::of(&result);
            let (reasons, left_out) = match result {
                Err(fallback) => (vec![fallback.to_string()], Vec::new()),
                Ok(tree) => {
                    let reasons = tree
                        .missing
                        .iter()
                        .map(|missing| match missing {
                            crate::generate::Missing::BarkTexture => {
                                unresolved(missing.to_string(), &textures.bark)
                            }
                            _ => missing.to_string(),
                        })
                        .collect();
                    let left_out = tree
                        .omitted
                        .iter()
                        .map(|&part| {
                            let resolution = match part {
                                Part::Foliage => &textures.foliage,
                                Part::Fronds => &textures.fronds,
                            };
                            (part, resolution.tried.clone())
                        })
                        .collect();
                    (reasons, left_out)
                }
            };
            row(Some(seed), outcome, reasons, left_out)
        })
        .collect()
}

fn part_name(part: Part) -> &'static str {
    match part {
        Part::Foliage => "foliage",
        Part::Fronds => "fronds",
    }
}

fn left_out_cell(left_out: &[(Part, Vec<String>)]) -> String {
    left_out
        .iter()
        .map(|(part, tried)| {
            if tried.is_empty() {
                format!("{} (no path is named)", part_name(*part))
            } else {
                format!("{} (tried `{}`)", part_name(*part), tried.join("`, `"))
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// The Markdown section, deterministic for a given row order. `games` gives
/// the table order. Held-out variants are listed only with `name_held_out`.
pub fn render(rows: &[Row], games: &[&'static str], name_held_out: bool) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    let o = &mut out;
    // `fmt::Write` into a `String` cannot fail.
    let _ = writeln!(
        o,
        "## Variant outcomes\n\nOne variant per `TREE` record and seed (the record's `SNAM` \
         values, or the definition's\nmain seed without any). Outcomes are those of the TREE PRD \
         §3. A model counts toward\ngeneration coverage only when every variant of every record \
         naming it is Generated. Nothing\nhere judges a shape: the per-tree checks are not built \
         yet.\n\n| Game | Set | Models | Variants | Generated | Partial | Fallback | Models all \
         Generated |\n|---|---|---:|---:|---:|---:|---:|---:|"
    );
    for &game in games {
        for set in [SpeciesSet::Tuning, SpeciesSet::HeldOut] {
            let of: Vec<&Row> = rows
                .iter()
                .filter(|r| r.game == game && r.set == set)
                .collect();
            let models: BTreeSet<&str> = of.iter().map(|r| r.model.as_str()).collect();
            let whole = models
                .iter()
                .filter(|m| {
                    of.iter()
                        .filter(|r| r.model == **m)
                        .all(|r| r.outcome == Outcome::Generated)
                })
                .count();
            let count = |outcome| of.iter().filter(|r| r.outcome == outcome).count();
            let _ = writeln!(
                o,
                "| {game} | {} | {} | {} | {} | {} | {} | {whole} |",
                set.label(),
                models.len(),
                of.len(),
                count(Outcome::Generated),
                count(Outcome::Partial),
                count(Outcome::Fallback),
            );
        }
    }

    for set in [SpeciesSet::Tuning, SpeciesSet::HeldOut] {
        if set == SpeciesSet::HeldOut && !name_held_out {
            let _ = writeln!(
                o,
                "\n### Held-out variants\n\nOnly counted above. `--name-held-out` lists each \
                 with its reason; using one held-out\nmodel's result to change the generator \
                 moves its group to the tuning set (TREE-VER-013)."
            );
            continue;
        }
        // Seeds of one record with the same result share a line.
        let mut lines: Vec<(&Row, Vec<String>)> = Vec::new();
        for row in rows.iter().filter(|r| r.set == set) {
            let seed = row.seed.map_or_else(|| "?".to_owned(), |s| s.to_string());
            let same = |other: &Row| {
                (other.game, &other.editor_id, &other.model)
                    == (row.game, &row.editor_id, &row.model)
                    && (other.outcome, &other.reasons, &other.left_out)
                        == (row.outcome, &row.reasons, &row.left_out)
            };
            match lines.iter_mut().find(|(first, _)| same(first)) {
                Some((_, seeds)) => seeds.push(seed),
                None => lines.push((row, vec![seed])),
            }
        }
        let title = match set {
            SpeciesSet::Tuning => "Tuning-set variants",
            SpeciesSet::HeldOut => "Held-out variants",
        };
        let _ = writeln!(
            o,
            "\n### {title}\n\n| Game | `TREE` | Model | Seeds | Outcome | Why not Generated | \
             Left out |\n|---|---|---|---|---|---|---|"
        );
        for (row, seeds) in lines {
            let _ = writeln!(
                o,
                "| {} | {} | `{}` | {} | {:?} | {} | {} |",
                row.game,
                row.editor_id,
                row.model,
                seeds.join(", "),
                row.outcome,
                row.reasons.join("; "),
                left_out_cell(&row.left_out)
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_approved_split_parses_with_the_phase_2_species_in_tuning() {
        let split = approved_split();
        for species in [
            "treewhitepineforest",
            "treekvatchburnt",
            "whiteoak01",
            "wastelandshrub01",
        ] {
            assert_eq!(split.get(species), Some(&SpeciesSet::Tuning), "{species}");
        }
        assert_eq!(split.get("pine01"), Some(&SpeciesSet::HeldOut));
        // No stem is in both sets, which looking it up by stem relies on.
        for (set, name) in listed() {
            let stem = name.split_once(':').expect("game:stem").1;
            assert_eq!(split[stem], set, "{name}");
        }
        // The file's totals: 86 tuning and 65 held-out models that records
        // name; definitions no record names follow their group on top.
        let named = |set| listed().into_iter().filter(|&(s, _)| s == set).count();
        assert!(named(SpeciesSet::Tuning) >= 86);
        assert!(named(SpeciesSet::HeldOut) >= 65);
    }

    fn row(set: SpeciesSet, id: &str, seed: u32, outcome: Outcome) -> Row {
        Row {
            game: "Game",
            set,
            editor_id: id.to_owned(),
            model: id.to_ascii_lowercase(),
            seed: Some(seed),
            outcome,
            reasons: match outcome {
                Outcome::Generated => Vec::new(),
                _ => vec![format!("why {id}")],
            },
            left_out: Vec::new(),
        }
    }

    #[test]
    fn held_out_variants_are_counted_but_not_named_unless_asked() {
        let rows = [
            row(SpeciesSet::Tuning, "Oak", 1, Outcome::Generated),
            row(SpeciesSet::Tuning, "Oak", 2, Outcome::Generated),
            row(SpeciesSet::HeldOut, "Secret", 3, Outcome::Fallback),
        ];
        let report = render(&rows, &["Game"], false);
        assert!(
            report.contains("| Game | tuning | 1 | 2 | 2 | 0 | 0 | 1 |"),
            "{report}"
        );
        assert!(
            report.contains("| Game | held out | 1 | 1 | 0 | 0 | 1 | 0 |"),
            "{report}"
        );
        assert!(
            report.contains("| Game | Oak | `oak` | 1, 2 | Generated |  |  |"),
            "{report}"
        );
        assert!(!report.contains("Secret"), "{report}");
        let full = render(&rows, &["Game"], true);
        assert!(
            full.contains("| Game | Secret | `secret` | 3 | Fallback | why Secret |  |"),
            "{full}"
        );
    }

    #[test]
    fn a_record_without_seeds_takes_the_definitions_and_repeats_are_one_variant() {
        let record = Record {
            editor_id: "Broken".to_owned(),
            model: "broken".to_owned(),
            icon: String::new(),
            seeds: vec![7, 7, 9],
            leaf: None,
        };
        let rows = variants("Game", SpeciesSet::Tuning, &record, b"not an spt", &|_| {
            true
        });
        let seeds: Vec<_> = rows.iter().map(|r| r.seed).collect();
        assert_eq!(seeds, [Some(7), Some(9)]);
        assert!(
            rows.iter()
                .all(|r| r.outcome == Outcome::Fallback && !r.reasons.is_empty())
        );
        let unseeded = Record {
            seeds: Vec::new(),
            ..record
        };
        let rows = variants("Game", SpeciesSet::Tuning, &unseeded, b"", &|_| true);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].seed, None);
    }
}
