//! `spt_compare` — set generated trees beside the game's reference billboards:
//! the per-tree checks, the outline measures and the recognition ranks
//! (TREE-VER-001 to 003, 007, 008, 014 to 016, 019 and 029). It needs no GPU.
//! It reads the three base masters and their archives (`recon::games`;
//! `BYROREDUX_STEAM_COMMON` overrides the install root).
//!
//! The Markdown report goes to standard output and is checked in as
//! `crates/spt/docs/comparison.md`. One review sheet per model goes to the
//! directory given, with an `index.html`. The sheets show game images:
//! keep them out of the repository.
//!
//! ```text
//! cargo run --release -p byroredux-spt --features recon --example spt_compare -- \
//!     <sheet-directory> > crates/spt/docs/comparison.md
//! ```
//!
//! With `--readings` it prints instead what each reading and constant of the
//! generator does against its rivals, over the tuning-set models
//! (`recon::fit`). It is checked in as `crates/spt/docs/readings.md`:
//!
//! ```text
//! cargo run --release -p byroredux-spt --features recon --example spt_compare -- \
//!     --readings > crates/spt/docs/readings.md
//! ```
//!
//! Without a flag it compares the four Phase 2 species. `--tuning` compares
//! every tuning-set model. `--held-out` writes every held-out model's sheet
//! for owner review, and refuses unless the generator version's held-out score
//! is recorded (TREE-VER-022). A held-out sheet used to change the generator
//! moves its group to the tuning set (TREE-VER-013).
//!
//! `--score tuning|held-out` prints the set's self-recognition, written before
//! any reference image is read, then its recognition score and the default-on
//! gate (TREE-VER-019 to -021). A held-out run appends its result to
//! `crates/spt/docs/held-out-scores.tsv` before printing it, passing or not
//! (TREE-VER-022, -023), and prints the set's totals only. Run it only on the
//! owner's go: every run is recorded for good.
//!
//! ```text
//! cargo run --release -p byroredux-spt --features recon --example spt_compare -- \
//!     --score tuning
//! ```
//!
//! Exits non-zero if any input cannot be read or a sheet cannot be written.

use byroredux_bsa::BsaArchive;
use byroredux_menuxml::tex::Rgba8;
use byroredux_spt::examples::common::corpus::{definition as compare_definition, texture_exists as compare_exists};
use byroredux_spt::generate::{Choices, Outcome, Tree};
use byroredux_spt::recon::compare::{
    Candidate, Checks, Frame, Judged, ModelReport, RENDER_SIZE, RankReport, Reference,
    SCORING_SEEDS, TOP_RANKS, Textures, VariantReport, fitted_view, fitted_window,
    generated_spread, is_exempt, measures, rank, rank_among, reference_view, render_report, shape,
};
use byroredux_spt::recon::fit::{self, Subject};
use byroredux_spt::recon::games::{GAMES, steam_root};
use byroredux_spt::recon::raster::{Render, Texture};
use byroredux_spt::recon::score::{
    Gate, RECOGNITION_FLOOR, RECOGNITION_FRACTION, SELF_RECOGNITION_SEED, Score, ScoreRecord,
    Summary,
};
use byroredux_spt::recon::variants::{
    Listing, PHASE_2, Record, SpeciesSet, approved_split, hashes, prepare, seeds_of,
};
use byroredux_spt::review::{VariantHash, generator_version, model_hash};
use image::{Rgba, RgbaImage, imageops};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;
use std::rc::Rc;

#[path = "common/corpus.rs"]
mod corpus;
use corpus::{
    billboard_path, decode, die, extract_from, open_all, silhouette_of, speedtree_records,
    tree_record,
};

/// Pixels along each side of a sheet panel.
const PANEL: u32 = 384;
const GAP: u32 = 6;
/// The views a sheet shows in the reference framing (TREE-VER-016).
const SHEET_AZIMUTHS: [f32; 3] = [0.0, 45.0, 90.0];
/// Behind the reference and the views framed like it.
const FRAMED_SKY: Rgba<u8> = Rgba([198, 210, 224, 255]);
/// Behind the whole-tree view, which is not to the reference's scale.
const FITTED_SKY: Rgba<u8> = Rgba([226, 214, 190, 255]);
const SHEET_PAPER: Rgba<u8> = Rgba([40, 40, 40, 255]);
const GROUND_LINE: Rgba<u8> = Rgba([110, 70, 40, 255]);

/// One game's inputs.
struct Source {
    label: &'static str,
    meshes: Vec<BsaArchive>,
    textures: Vec<BsaArchive>,
    /// Each model's records, in editor ID order.
    models: BTreeMap<String, Vec<Record>>,
    decoded: std::cell::RefCell<BTreeMap<String, Rc<Texture>>>,
}

impl Source {
    fn exists(&self, path: &str) -> bool {
        let path = format!("textures\\{}", path.to_ascii_lowercase());
        self.textures.iter().any(|a| a.contains(&path))
    }

    /// A resolved texture path, decoded once.
    fn texture(&self, found: Option<&String>) -> Option<Rc<Texture>> {
        let path = format!("textures\\{}", found?.to_ascii_lowercase());
        if let Some(texture) = self.decoded.borrow().get(&path) {
            return Some(texture.clone());
        }
        let image = decode(&path, &extract_from(&self.textures, &path));
        let texture = Texture::new(image.width as usize, image.height as usize, &image.pixels)
            .unwrap_or_else(|| die(format!("{path}: empty image")));
        let texture = Rc::new(texture);
        self.decoded.borrow_mut().insert(path, texture.clone());
        Some(texture)
    }

    fn definition(&self, model: &str) -> Vec<u8> {
        compare_definition(&self.meshes, model)
    }

    fn exists(&self, path: &str) -> bool {
        compare_exists(&self.textures, path)
    }

    fn texture(&self, found: Option<&String>) -> Option<Rc<Texture>> {
        let path = billboard_path(model);
        let bytes = extract_from(&self.textures, &path);
        (path, bytes)
    }
}

fn load(root: &str) -> Vec<Source> {
    GAMES
        .iter()
        .map(|game| {
            let mut records: Vec<Record> = speedtree_records(root, game)
                .iter()
                .map(tree_record)
                .collect();
            // Stable, so records with one editor ID stay in form ID order.
            records.sort_by(|a, b| a.editor_id.cmp(&b.editor_id));
            let mut models: BTreeMap<String, Vec<Record>> = BTreeMap::new();
            for record in records {
                models.entry(record.model.clone()).or_default().push(record);
            }
            Source {
                label: game.label,
                meshes: open_all(root, game.meshes),
                textures: open_all(root, game.textures),
                models,
                decoded: Default::default(),
            }
        })
        .collect()
}

/// A model's definition and reference image: exact copies in two games are
/// one (TREE-VER-019).
#[derive(PartialEq)]
struct Identity {
    definition: Vec<u8>,
    image: Vec<u8>,
}

/// Every distinct model's reference. Exempt ones are not candidates.
struct References {
    /// The candidate index of each distinct pair; `None` for an exempt one.
    distinct: Vec<(Identity, Option<usize>)>,
    candidates: Vec<Candidate>,
    /// The distinct pair of each (game, model).
    of: BTreeMap<(usize, String), usize>,
}

fn references(sources: &[Source], split: &BTreeMap<&str, Listing>) -> References {
    let mut out = References {
        distinct: Vec::new(),
        candidates: Vec::new(),
        of: BTreeMap::new(),
    };
    for (game, source) in sources.iter().enumerate() {
        for model in source.models.keys() {
            let (path, image) = source.billboard(model);
            let identity = Identity {
                definition: source.definition(model),
                image,
            };
            let at = out.distinct.iter().position(|(i, _)| *i == identity);
            let at = at.unwrap_or_else(|| {
                let candidate = (!is_exempt(model)).then(|| {
                    let silhouette = silhouette_of(&path, &decode(&path, &identity.image));
                    out.candidates.push(Candidate {
                        group: listing(split, model).group,
                        reference: Reference::new(silhouette),
                    });
                    out.candidates.len() - 1
                });
                out.distinct.push((identity, candidate));
                out.distinct.len() - 1
            });
            out.of.insert((game, model.clone()), at);
        }
    }
    out
}

fn listing(split: &BTreeMap<&str, Listing>, model: &str) -> Listing {
    *split
        .get(model)
        .unwrap_or_else(|| die(format!("{model}: not in the species split")))
}

/// One row of a model's sheet: the pictures beside the reference.
struct SheetRow {
    framed: Vec<RgbaImage>,
    fitted: Option<RgbaImage>,
}

/// A render as a panel on `sky`.
fn panel(view: &Render, sky: Rgba<u8>) -> RgbaImage {
    let size = view.size as u32;
    RgbaImage::from_fn(size, size, |x, y| {
        let at = (y * size + x) as usize;
        if view.alpha[at] == 0 {
            sky
        } else {
            let [r, g, b] = view.colour[at];
            Rgba([r, g, b, 255])
        }
    })
}

/// The reference image over the sky, scaled into a panel without stretching.
fn reference_panel(image: &Rgba8) -> RgbaImage {
    let source = RgbaImage::from_raw(image.width, image.height, image.pixels.clone())
        .unwrap_or_else(|| die("a decoded image has the wrong size".to_owned()));
    let longest = image.width.max(image.height);
    let scaled = |side: u32| (side * PANEL / longest).max(1);
    let (width, height) = (scaled(image.width), scaled(image.height));
    let resized = imageops::resize(&source, width, height, imageops::FilterType::Triangle);
    let mut out = RgbaImage::from_pixel(PANEL, PANEL, FRAMED_SKY);
    imageops::overlay(
        &mut out,
        &resized,
        i64::from((PANEL - width) / 2),
        i64::from(PANEL - height),
    );
    out
}

/// The whole tree with a line where the ground is.
fn fitted_panel(tree: &Tree, textures: Textures<'_>) -> Option<RgbaImage> {
    let window = fitted_window(tree)?;
    let mut out = panel(
        &fitted_view(tree, textures, 0.0, PANEL as usize)?,
        FITTED_SKY,
    );
    let row = (window.bottom + window.side) / window.side * PANEL as f32;
    let row = (row as u32).min(PANEL - 1);
    for x in (0..PANEL).filter(|x| x % 8 < 5) {
        out.put_pixel(x, row, GROUND_LINE);
    }
    Some(out)
}

/// Rows of reference, framed views, then the whole tree.
fn sheet(reference: &RgbaImage, rows: &[SheetRow]) -> RgbaImage {
    let columns = SHEET_AZIMUTHS.len() as u32 + 2;
    // A wider gap sets the whole-tree column apart: its scale is its own.
    let width = columns * (PANEL + GAP) + GAP * 4;
    let height = rows.len() as u32 * (PANEL + GAP) + GAP;
    let mut out = RgbaImage::from_pixel(width, height, SHEET_PAPER);
    for (r, row) in rows.iter().enumerate() {
        let y = i64::from(GAP + r as u32 * (PANEL + GAP));
        let x = |column: u32| i64::from(GAP + column * (PANEL + GAP));
        imageops::replace(&mut out, reference, x(0), y);
        for (i, view) in row.framed.iter().enumerate() {
            imageops::replace(&mut out, view, x(i as u32 + 1), y);
        }
        if let Some(fitted) = &row.fitted {
            imageops::replace(&mut out, fitted, x(columns - 1) + i64::from(GAP * 3), y);
        }
    }
    out
}

/// One model compared: its report and its sheet.
fn compare_model(
    source: &Source,
    model: &str,
    listing: Listing,
) -> (ModelReport, Option<RgbaImage>) {
    let (path, bytes) = source.billboard(model);
    let image = decode(&path, &bytes);
    let reference = Reference::new(silhouette_of(&path, &image));
    let definition = source.definition(model);
    let exempt = is_exempt(model);
    let exists = |path: &str| source.exists(path);
    let (mut variants, mut rows) = (Vec::new(), Vec::new());
    for record in &source.models[model] {
        let frame = Frame::of(record.bounds_height, record.billboard_height);
        let prepared = prepare(record, &definition, &exists);
        for seed in seeds_of(record, prepared.as_ref().ok().map(|p| &p.read)) {
            let mut report = VariantReport {
                editor_id: record.editor_id.clone(),
                seed,
                outcome: Outcome::Fallback,
                reasons: Vec::new(),
                frame,
                judged: None,
            };
            let mut row = SheetRow {
                framed: Vec::new(),
                fitted: None,
            };
            match (&prepared, seed) {
                (Err(why), _) => report.reasons.push(why.clone()),
                (Ok(_), None) => {}
                (Ok(prepared), Some(seed)) => {
                    let result = prepared.grow(seed);
                    report.outcome = Outcome::of(&result);
                    report.reasons = prepared.reasons(&result);
                    if let Ok(tree) = result {
                        let bark = source.texture(prepared.textures.bark.found.as_ref());
                        let foliage = source.texture(prepared.textures.foliage.found.as_ref());
                        let textures = Textures {
                            bark: bark.as_deref(),
                            foliage: foliage.as_deref(),
                        };
                        if let (Some(frame), Some(shape)) = (frame, shape(&tree, textures)) {
                            let target = reference.target_height(frame);
                            let view = reference_view(&tree, textures, frame, 0.0, RENDER_SIZE);
                            report.judged = Some(Judged {
                                target_height: target,
                                shape,
                                checks: Checks::new(&tree, shape, target, textures, exempt),
                                measures: measures(&view, &reference),
                            });
                        }
                        if let Some(frame) = frame {
                            row.framed = SHEET_AZIMUTHS
                                .iter()
                                .map(|&azimuth| {
                                    let view = reference_view(
                                        &tree,
                                        textures,
                                        frame,
                                        azimuth,
                                        PANEL as usize,
                                    );
                                    panel(&view, FRAMED_SKY)
                                })
                                .collect();
                        }
                        row.fitted = fitted_panel(&tree, textures);
                    }
                }
            }
            variants.push(report);
            rows.push(row);
        }
    }
    let sheet = (!rows.is_empty()).then(|| sheet(&reference_panel(&image), &rows));
    let report = ModelReport {
        game: source.label,
        model: model.to_owned(),
        group: listing.group,
        exempt,
        variants,
    };
    (report, sheet)
}

/// The rank of one distinct pair, grown with the first record of the first
/// game that has it.
fn rank_model(
    sources: &[Source],
    references: &References,
    split: &BTreeMap<&str, Listing>,
    at: usize,
) -> RankReport {
    let copies: Vec<&(usize, String)> = references
        .of
        .iter()
        .filter(|(_, i)| **i == at)
        .map(|(key, _)| key)
        .collect();
    let (game, model) = copies[0];
    let source = &sources[*game];
    let record = &source.models[model][0];
    let own = references.distinct[at].1;
    let ranked = || {
        let own = own.ok_or("an exempt reference (TREE-VER-009)")?;
        let frame = Frame::of(record.bounds_height, record.billboard_height)
            .ok_or("its record gives no height to frame it by")?;
        let spread = spread_of(source, record, model, frame, SCORING_SEEDS)?;
        rank(&spread, &references.candidates, own).ok_or_else(|| "no candidate".to_owned())
    };
    RankReport {
        model: model.clone(),
        games: copies
            .iter()
            .map(|(game, _)| sources[*game].label)
            .collect(),
        record: record.editor_id.clone(),
        group: listing(split, model).group,
        rank: ranked(),
    }
}

/// A model's generated spread over `seeds` (TREE-VER-019, -020), grown from
/// `record` and framed by it.
fn spread_of(
    source: &Source,
    record: &Record,
    model: &str,
    frame: Frame,
    seeds: impl Iterator<Item = u32>,
) -> Result<Vec<f32>, String> {
    let exists = |path: &str| source.exists(path);
    let prepared = prepare(record, &source.definition(model), &exists)?;
    let trees = seeds
        .map(|seed| {
            prepared
                .grow(seed)
                .map_err(|why| format!("engine seed {seed} has no geometry: {why}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let bark = source.texture(prepared.textures.bark.found.as_ref());
    let foliage = source.texture(prepared.textures.foliage.found.as_ref());
    let textures = Textures {
        bark: bark.as_deref(),
        foliage: foliage.as_deref(),
    };
    generated_spread(&trees, textures, frame).ok_or_else(|| "no seed".to_owned())
}

/// The generator version of what every record draws
/// (`review::generator_version`), as `spt_review status` gives it.
fn generator(sources: &[Source]) -> u64 {
    let mut variants: BTreeMap<&str, Vec<VariantHash>> = BTreeMap::new();
    for source in sources {
        let exists = |path: &str| source.exists(path);
        for (model, records) in &source.models {
            let definition = source.definition(model);
            let of = variants.entry(model).or_default();
            for record in records {
                of.extend(hashes(source.label, record, &definition, &exists));
            }
        }
    }
    let models: Vec<(String, u64)> = variants
        .into_iter()
        .map(|(model, of)| (model.to_owned(), model_hash(&of)))
        .collect();
    generator_version(&models)
}

/// The commit the run is at, `-dirty` with uncommitted changes to tracked files.
fn commit() -> String {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let head = git(&["rev-parse", "--short", "HEAD"]).unwrap_or_else(|| "unknown".to_owned());
    match git(&["status", "--porcelain", "--untracked-files=no"]) {
        Some(changes) if changes.is_empty() => head,
        _ => format!("{head}-dirty"),
    }
}

fn summary_cells(summary: Option<Summary>, candidates: usize) -> String {
    match summary {
        Some(s) => format!(
            "| {} | {:.1} | {:.1} % | {:.0} | {:.1} % |",
            s.models,
            s.median_rank,
            s.top_five_share * 100.0,
            (candidates as f32 + 1.0) / 2.0,
            (TOP_RANKS as f32 / candidates.max(1) as f32).min(1.0) * 100.0
        ),
        None => "| 0 | | | | |".to_owned(),
    }
}

/// `--score`: self-recognition, then recognition, for one species set
/// (TREE-VER-019 to -023). Self-recognition is computed and written before any
/// reference image is read. A held-out run appends its result to the record
/// before printing it, passing or not, and prints only the set's totals.
fn score(set: SpeciesSet) {
    let sources = load(&steam_root());
    let split = approved_split();
    let mut out = std::io::stdout();
    let title = match set {
        SpeciesSet::Tuning => "tuning set",
        SpeciesSet::HeldOut => "held-out set",
    };
    let version = generator(&sources);
    let _ = writeln!(
        out,
        "# SpeedTree recognition score: {title}\n\n**Generated** by `spt_compare --score`. \
         Method: `crates/spt/src/recon/score.rs`; limits: PRD §8.1. Generator version {version:016x}.\n"
    );

    // Self-recognition (TREE-VER-020): every model not exempt, exact copies
    // once, each as its mean over the scoring seeds and as one tree from the
    // seed outside them. No reference image is read for it.
    struct Grown {
        model: String,
        group: &'static str,
        set: SpeciesSet,
        mean: Result<Vec<f32>, String>,
        outsider: Option<Vec<f32>>,
    }
    let mut seen: Vec<(Vec<u8>, String)> = Vec::new();
    let mut grown: Vec<Grown> = Vec::new();
    for source in &sources {
        for (model, records) in &source.models {
            if is_exempt(model) {
                continue;
            }
            let record = &records[0];
            let key = (source.definition(model), format!("{record:?}"));
            if seen.contains(&key) {
                continue;
            }
            seen.push(key);
            let listing = listing(&split, model);
            let frame = Frame::of(record.bounds_height, record.billboard_height);
            let spread = |seeds: std::ops::RangeInclusive<u32>| {
                let frame = frame.ok_or("its record gives no height to frame it by")?;
                spread_of(source, record, model, frame, seeds)
            };
            grown.push(Grown {
                model: model.clone(),
                group: listing.group,
                set: listing.set,
                mean: spread(SCORING_SEEDS),
                outsider: spread(SELF_RECOGNITION_SEED..=SELF_RECOGNITION_SEED).ok(),
            });
        }
    }
    let candidates: Vec<(&str, &[f32])> = grown
        .iter()
        .filter_map(|g| Some((g.group, g.outsider.as_deref()?)))
        .collect();
    let mut self_ranks = Vec::new();
    let mut unranked = Vec::new();
    for g in grown.iter().filter(|g| g.set == set) {
        let own = grown
            .iter()
            .filter(|o| o.outsider.is_some())
            .position(|o| std::ptr::eq(o, g));
        let ranked = match (&g.mean, own) {
            (Ok(mean), Some(at)) => rank_among(mean, &candidates, at).ok_or("no candidate".into()),
            (Err(why), _) => Err(why.clone()),
            (_, None) => Err("its outside seed has no geometry".to_owned()),
        };
        match ranked {
            Ok(r) => self_ranks.push(r),
            Err(why) => unranked.push(format!("`{}`: {why}", g.model)),
        }
    }
    let self_summary = Summary::of(&self_ranks);
    let _ = writeln!(
        out,
        "## Self-recognition (TREE-VER-020)\n\nEach model's mean spread over engine seeds {} to \
         {}, ranked among one tree from seed {} of\nevery model not exempt ({} trees), before any \
         reference image is read.\n\n| Models | Median rank | Top five | Chance: median rank | \
         Chance: top five |\n|---|---|---|---|---|\n{}\n",
        SCORING_SEEDS.start(),
        SCORING_SEEDS.end(),
        SELF_RECOGNITION_SEED,
        candidates.len(),
        summary_cells(self_summary, candidates.len()),
    );
    if !unranked.is_empty() {
        let _ = writeln!(out, "Not ranked: {}.\n", unranked.join("; "));
    }
    let _ = out.flush();

    // Recognition (TREE-VER-019): now the reference images are read.
    let references = references(&sources, &split);
    let mut ranks = Vec::new();
    let mut not_ranked = 0;
    for (at, (_, candidate)) in references.distinct.iter().enumerate() {
        let Some((_, model)) = references
            .of
            .iter()
            .find(|(_, i)| **i == at)
            .map(|(k, _)| k)
        else {
            continue;
        };
        if candidate.is_none() || listing(&split, model).set != set {
            continue;
        }
        match rank_model(&sources, &references, &split, at).rank {
            Ok(r) => ranks.push((model.clone(), r)),
            Err(_) => not_ranked += 1,
        }
    }
    let summary = Summary::of(&ranks.iter().map(|(_, r)| *r).collect::<Vec<_>>());
    let gate = Gate::new(
        summary.map_or(0.0, |s| s.top_five_share),
        self_summary.map_or(0.0, |s| s.top_five_share),
    );

    if set == SpeciesSet::HeldOut {
        let (Some(recognition), Some(self_recognition)) = (summary, self_summary) else {
            die("no held-out model could be ranked: nothing to record".to_owned());
        };
        let score = Score {
            generator: version,
            commit: commit(),
            recognition,
            self_recognition,
            gate,
        };
        let path = scores_path();
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap_or_else(|e| die(format!("{}: {e}", path.display())));
        file.write_all(ScoreRecord::line(&score).as_bytes())
            .and_then(|()| file.sync_all())
            .unwrap_or_else(|e| die(format!("{}: {e}", path.display())));
        let _ = writeln!(
            out,
            "Recorded in `crates/spt/docs/held-out-scores.tsv` as generator version {:016x} \
             at {}.\n",
            score.generator, score.commit
        );
    }

    let n = references.candidates.len();
    let _ = writeln!(
        out,
        "## Recognition (TREE-VER-019)\n\nEach model's own reference ranked among the {n} \
         references not exempt.{}\n\n| Models | Median rank | Top five | Chance: median rank | \
         Chance: top five |\n|---|---|---|---|---|\n{}\n",
        if not_ranked > 0 {
            format!(" {not_ranked} could not be ranked.")
        } else {
            String::new()
        },
        summary_cells(summary, n),
    );
    let _ = writeln!(
        out,
        "## Default-on gate (TREE-VER-021)\n\nTop five at least the larger of {:.0} % and {} of \
         self-recognition's: at least {:.1} %. {}{}\n",
        RECOGNITION_FLOOR * 100.0,
        RECOGNITION_FRACTION,
        gate.threshold * 100.0,
        if gate.passes {
            "**Passes**"
        } else {
            "**Does not pass**"
        },
        if set == SpeciesSet::Tuning {
            " on the tuning set, which does not decide the gate: only the held-out set does."
        } else {
            "."
        },
    );
    if set == SpeciesSet::Tuning {
        let _ = writeln!(out, "| Model | Own rank |\n|---|---|");
        for (model, r) in &ranks {
            let _ = writeln!(out, "| `{model}` | {} of {} |", r.own, r.candidates);
        }
    }
}

/// The readings report: every distinct tuning-set model that is not exempt,
/// with the record it is ranked with.
fn readings(sources: &[Source], references: &References, split: &BTreeMap<&str, Listing>) {
    let mut inputs = Vec::new();
    let mut skipped = 0;
    for (at, (_, candidate)) in references.distinct.iter().enumerate() {
        let Some((game, model)) = references
            .of
            .iter()
            .find(|(_, i)| **i == at)
            .map(|(k, _)| k)
        else {
            continue;
        };
        let listing = listing(split, model);
        let Some(candidate) = candidate.filter(|_| listing.set == SpeciesSet::Tuning) else {
            continue;
        };
        let source = &sources[*game];
        let record = &source.models[model][0];
        let frame = Frame::of(record.bounds_height, record.billboard_height);
        let exists = |path: &str| source.exists(path);
        let prepared = prepare(record, &source.definition(model), &exists);
        let (Some(frame), Ok(prepared)) = (frame, prepared) else {
            skipped += 1;
            continue;
        };
        let bark = source.texture(prepared.textures.bark.found.as_ref());
        let foliage = source.texture(prepared.textures.foliage.found.as_ref());
        let reference = references.candidates[candidate].reference.clone();
        inputs.push((
            listing.group,
            prepared,
            bark,
            foliage,
            frame,
            reference,
            record.billboard_height,
        ));
    }
    let subjects: Vec<Subject<'_>> = inputs
        .iter()
        .map(
            |(group, prepared, bark, foliage, frame, reference, billboard_height)| Subject {
                group,
                prepared: prepared.clone(),
                textures: Textures {
                    bark: bark.as_deref(),
                    foliage: foliage.as_deref(),
                },
                frame: *frame,
                reference: reference.clone(),
                billboard_height: *billboard_height,
            },
        )
        .collect();
    println!("# SpeedTree `.spt` readings against their rivals\n");
    println!(
        "**Generated** by `crates/spt/examples/spt_compare.rs --readings`; do not edit. Method \
         and\nrule: `crates/spt/src/recon/fit.rs`.\n\n{} distinct tuning-set models, none \
         exempt, each with the first record that names it\n({skipped} more could not be \
         read or framed). No held-out model is grown. **This is evidence\nfor choosing \
         defaults, not a verification of any name** (TREE-VER-010 runs on held-out\n\
         species).\n\nThe rule, set before any rival was run: a rival passes if, with its \
         own fitted world\nscale, its spread distance is lower than the reading in use by \
         more than twice the standard\nerror across species groups, it grows no fewer \
         models, and it brings no fewer within the\nheight limit. **Added after the first \
         round was seen:** of the rivals that pass, only the\nclearest is adopted, and all \
         are tried again from there until none passes. **Added after the Phase 2 sheets were\n\
         seen:** the rivals for which branches carry leaves. **Chosen by eye, not by this \
         rule**\n(the owner, 2026-12-07, pine, oak and shrub sheets): leaves on every childless branch. **Kept by the owner,\nnot by this rule:** a gravity turn of 45° and a disturbance turn of 1°.\n",
        subjects.len()
    );
    let search = fit::Search::new(&subjects, Choices::SEARCH_START);
    print!("{}", search.render(&subjects));
    match search.end() {
        Some(end) if end == Choices::default() => println!(
            "\nThe generator's defaults are where the search ends, at a world scale of {}.",
            end.world_scale
        ),
        end => die(format!(
            "the generator's defaults are not where the search ends: {end:?}"
        )),
    }
}

fn escape(text: &str) -> String {
    text.replace('`', "")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn html_table(columns: &[&str], rows: impl Iterator<Item = Vec<String>>) -> String {
    let line = |tag: &str, cells: &[String]| {
        let cells: String = cells
            .iter()
            .map(|c| format!("<{tag}>{}</{tag}>", escape(c)))
            .collect();
        format!("<tr>{cells}</tr>\n")
    };
    let head: Vec<String> = columns.iter().map(|c| (*c).to_owned()).collect();
    let body: String = rows.map(|row| line("td", &row)).collect();
    format!("<table>\n{}{body}</table>\n", line("th", &head))
}

fn html_page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html>\n<meta charset=\"utf-8\">\n<title>{0}</title>\n<style>\
         body{{font:14px sans-serif;margin:16px;background:#fff;color:#111}}\
         table{{border-collapse:collapse;margin:12px 0}}\
         td,th{{border:1px solid #bbb;padding:3px 8px;text-align:left}}\
         img{{max-width:100%}}</style>\n<h1>{0}</h1>\n{body}",
        escape(title)
    )
}

/// A model's sheet page: the picture, then its results.
fn model_page(report: &ModelReport, ranks: &[RankReport], image: &str) -> String {
    let mut body = format!(
        "<p>One row per variant, in the order of the tables below. Left to right: the game's \
         reference billboard; the generated tree in the reference's framing at {}; and, set \
         apart on a sand background, the whole generated tree at 0°, fitted to the panel (its \
         own scale, with the ground dashed).</p>\n<p><img src=\"{image}\" alt=\"review \
         sheet\"></p>\n",
        SHEET_AZIMUTHS.map(|a| format!("{a}°")).join(", ")
    );
    body.push_str(&html_table(
        &VariantReport::CHECK_COLUMNS,
        report.variants.iter().map(|v| v.check_cells().to_vec()),
    ));
    body.push_str(&html_table(
        &VariantReport::MEASURE_COLUMNS,
        report.variants.iter().map(|v| v.measure_cells().to_vec()),
    ));
    for rank in ranks.iter().filter(|r| r.model == report.model) {
        let line = match &rank.rank {
            Ok(r) => format!(
                "Own reference ranks {} of {} (best of group {}: {}).",
                r.own, r.candidates, rank.group, r.group
            ),
            Err(why) => format!("Not ranked: {why}."),
        };
        body.push_str(&format!("<p>{}</p>\n", escape(&line)));
    }
    html_page(&format!("{} — {}", report.model, report.game), &body)
}

fn scores_path() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/held-out-scores.tsv")
}

/// Dies unless this generator version's held-out score is recorded: no
/// held-out sheet may be seen before it (TREE-VER-022).
fn require_held_out_score(sources: &[Source]) {
    let (version, path) = (generator(sources), scores_path());
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| die(format!("cannot read {}: {e}", path.display())));
    let record =
        ScoreRecord::parse(&text).unwrap_or_else(|e| die(format!("{}: {e}", path.display())));
    if !record.has(version) {
        die(format!(
            "generator version {version:016x} has no held-out score in {}: run \
             `--score held-out` first (TREE-VER-022)",
            path.display()
        ));
    }
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap_or_else(|e| die(format!("{}: {e}", path.display())));
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--score", "tuning"] => return score(SpeciesSet::Tuning),
        ["--score", "held-out"] => return score(SpeciesSet::HeldOut),
        ["--score", ..] => die("usage: spt_compare --score tuning|held-out".to_owned()),
        _ => {}
    }
    if args == ["--readings"] {
        let sources = load(&steam_root());
        let split = approved_split();
        let references = references(&sources, &split);
        return readings(&sources, &references, &split);
    }
    let (directory, every) = match args.as_slice() {
        [directory] if !directory.starts_with("--") => (Path::new(directory), None),
        [directory, flag] if flag == "--tuning" => (Path::new(directory), Some(SpeciesSet::Tuning)),
        [directory, flag] if flag == "--held-out" => {
            (Path::new(directory), Some(SpeciesSet::HeldOut))
        }
        _ => die(
            "usage: spt_compare <sheet-directory> [--tuning|--held-out] | --readings | \
             --score tuning|held-out"
                .to_owned(),
        ),
    };
    let sources = load(&steam_root());
    if every == Some(SpeciesSet::HeldOut) {
        require_held_out_score(&sources);
    }
    std::fs::create_dir_all(directory)
        .unwrap_or_else(|e| die(format!("{}: {e}", directory.display())));
    let split = approved_split();
    let references = references(&sources, &split);

    let mut selected: Vec<(usize, &str)> = Vec::new();
    for (game, source) in sources.iter().enumerate() {
        for model in source.models.keys() {
            let set = listing(&split, model).set;
            let wanted = match every {
                Some(every) => set == every,
                None => PHASE_2.contains(&model.as_str()),
            };
            if wanted {
                if every.is_none() && set != SpeciesSet::Tuning {
                    die(format!("{model}: only tuning-set models are compared"));
                }
                selected.push((game, model));
            }
        }
    }
    if every.is_none() {
        for species in PHASE_2 {
            if !selected.iter().any(|(_, model)| *model == species) {
                die(format!("{species}: no record names it"));
            }
        }
    }
    selected.sort_by_key(|&(game, model)| (model, game));

    let mut distinct: Vec<usize> = Vec::new();
    for &(game, model) in &selected {
        let at = references.of[&(game, model.to_owned())];
        if !distinct.contains(&at) {
            distinct.push(at);
        }
    }
    let ranks: Vec<RankReport> = distinct
        .iter()
        .map(|&at| rank_model(&sources, &references, &split, at))
        .collect();

    let mut models = Vec::new();
    let mut links = Vec::new();
    for &(game, model) in &selected {
        let source = &sources[game];
        let (report, image) = compare_model(source, model, listing(&split, model));
        let slug: String = format!("{model}-{}", source.label)
            .to_ascii_lowercase()
            .chars()
            .filter_map(|c| match c {
                'a'..='z' | '0'..='9' | '-' | '_' => Some(c),
                ' ' => Some('-'),
                _ => None,
            })
            .collect();
        if let Some(image) = image {
            let name = format!("{slug}.png");
            image
                .save(directory.join(&name))
                .unwrap_or_else(|e| die(format!("{name}: {e}")));
            write(
                &directory.join(format!("{slug}.html")),
                &model_page(&report, &ranks, &name),
            );
            links.push(format!(
                "<li><a href=\"{slug}.html\">{}</a></li>",
                escape(&format!(
                    "{} — {}: {} of {} variants pass",
                    report.model,
                    report.game,
                    report.variants_passing(),
                    report.variants.len()
                ))
            ));
        }
        models.push(report);
    }
    write(
        &directory.join("index.html"),
        &html_page(
            "SpeedTree comparison sheets",
            &format!("<ul>\n{}\n</ul>\n", links.join("\n")),
        ),
    );

    let passing = models.iter().filter(|m| m.passes()).count();
    println!("# SpeedTree `.spt` comparison with the reference billboards\n");
    println!(
        "**Generated** by `crates/spt/examples/spt_compare.rs`; do not edit. The command is in \
         that file's\nheader. Method: `crates/spt/src/recon/compare.rs`; design: [EXAL Trees \
         §11](../../../docs/engine/exal-trees.md#11-resemblance-tool-and-metrics).\n"
    );
    println!(
        "Compared: {}. All are in the {} set. Counting a model once\nfor each game that \
         has it, {passing} of {} pass the per-tree checks.\n\nThe generator ran with its \
         default choices (`generate/readings.rs`), a world scale of {} among\nthem (#7459). \
         The outline measures and ranks are taken in the reference framing, so a tree of\nthe \
         wrong height scores badly in them whatever its shape.\n",
        match every {
            Some(SpeciesSet::Tuning) => "every tuning-set model",
            Some(SpeciesSet::HeldOut) => "every held-out model",
            None => "the four Phase 2 species",
        },
        if every == Some(SpeciesSet::HeldOut) {
            "held-out"
        } else {
            "tuning"
        },
        models.len(),
        Choices::default().world_scale,
    );
    print!("{}", render_report(&models, &ranks));
}
