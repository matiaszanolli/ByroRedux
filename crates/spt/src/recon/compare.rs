//! The comparison tool's measures, checks and ranks (TREE-VER-001 to 003,
//! 007, 008, 014 to 016 and 019; design `docs/engine/exal-trees.md` §11).
//! The command is `examples/spt_compare.rs`.
//!
//! A generated tree is drawn from the side by [`raster`](super::raster) and
//! set beside the game's reference billboard. The generator never sees that
//! image (TREE-GEN-022): everything here runs after a tree is grown.
//!
//! A held-out model's own result may not steer the generator (TREE-VER-013),
//! so its sheet is written only for owner review, and only once its
//! generator version's held-out score is recorded (TREE-VER-022, `score.rs`).
//! Held-out reference images also stand among a ranking's candidates.
//!
//! The limits are those of TREE PRD §8.1, which is their home; changing one
//! takes an approved PRD revision (TREE-VER-006).

use super::raster::{Render, Surface, Texture, Window, render};
use super::silhouette::{Outline, PROFILE_BANDS, Silhouette, spread_distance};
use crate::generate::{Outcome, Tree};
use std::fmt::Write;
use std::ops::RangeInclusive;

/// Pixels along each side of a measured render.
pub const RENDER_SIZE: usize = 512;
/// Height bands of the spread measure (TREE-VER-019).
pub const SPREAD_BANDS: usize = 8;
/// The views of the cover and spread measures, in degrees.
pub const AZIMUTHS: [f32; 8] = [0.0, 45.0, 90.0, 135.0, 180.0, 225.0, 270.0, 315.0];
/// The engine seeds a model's spread is averaged over.
pub const SCORING_SEEDS: RangeInclusive<u32> = 1..=8;
/// A rank this good or better counts toward the top-five share.
pub const TOP_RANKS: usize = 5;
pub const MAX_HEIGHT_ERROR: f32 = 0.15;
/// How deep wood may reach below the ground, ÷ height (TREE-VER-014).
const MAX_GROUND_DEPTH: f32 = 0.03;
/// How far a tree's lowest geometry may stand above it (TREE-VER-029).
const MAX_GROUND_GAP: f32 = 0.01;
const MAX_AXIS_ERROR: f32 = 0.02;
const MIN_COVER_RATIO: f32 = 0.5;
/// One model on the owner-approved exemption list (TREE-VER-009).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exemption {
    pub model: &'static str,
    /// What the reference image shows instead of a render of the geometry.
    pub image: &'static str,
}

/// Why every listed model is exempt, and what from.
pub const EXEMPTION_REASON: &str = "the reference image is a painted picture, not a render of \
     the geometry: excused from the height check (TREE-GEN-008) and left out of the \
     recognition score";

/// The owner-approved exemption list (TREE-VER-009; PRD revisions 15 and 16,
/// [findings V15](../../docs/phase0-findings.md)). The reference images were
/// viewed on 2026-11-28, before any tree was generated.
pub const EXEMPTIONS: [Exemption; 6] = [
    Exemption {
        model: "shrubms14boxwood",
        image: "dark flat blobs, nearly solid",
    },
    Exemption {
        model: "treems14canvasfreesu",
        image: "blank canvas in a tree's shape",
    },
    Exemption {
        model: "treems14willowoakforest01su",
        image: "brush-textured shape",
    },
    Exemption {
        model: "treems14willowoakforestsu",
        image: "brush-textured shape",
    },
    Exemption {
        model: "treems14willowoakfreesu",
        image: "brush-textured shape, nearly solid",
    },
    Exemption {
        model: "treems14willowoakyoungsu",
        image: "flat blobs",
    },
];

/// Whether `model` (a file stem, lower case) is on the exemption list.
pub fn is_exempt(model: &str) -> bool {
    EXEMPTIONS.iter().any(|e| e.model == model)
}

/// The decoded textures a variant is drawn with.
#[derive(Debug, Clone, Copy, Default)]
pub struct Textures<'a> {
    pub bark: Option<&'a Texture>,
    pub foliage: Option<&'a Texture>,
}

/// Bark is solid; leaf cards are cut out.
fn surfaces<'a>(tree: &'a Tree, textures: Textures<'a>) -> [Surface<'a>; 2] {
    [
        Surface {
            positions: &tree.bark.positions,
            normals: &tree.bark.normals,
            uvs: &tree.bark.uvs,
            indices: &tree.bark.indices,
            texture: textures.bark,
            cutout: false,
        },
        Surface {
            positions: &tree.leaves.positions,
            normals: &tree.leaves.normals,
            uvs: &tree.leaves.uvs,
            indices: &tree.leaves.indices,
            texture: textures.foliage,
            cutout: true,
        },
    ]
}

/// Where a framing height comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameSource {
    Bounds,
    Billboard,
}

/// The side of the square canvas, in world units (TREE-VER-003): authored
/// data only, never the reference image's opaque area.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub side: f32,
    pub source: FrameSource,
}

impl Frame {
    /// `OBND`'s height, or `BNAM`'s without a usable one. `None` when the
    /// record gives neither.
    pub fn of(bounds_height: Option<i32>, billboard_height: Option<f32>) -> Option<Self> {
        let usable = |side: f32| side > 0.0 && side.is_finite();
        let bounds = bounds_height.map(|h| h as f32).filter(|&h| usable(h));
        let billboard = billboard_height.filter(|&h| usable(h));
        bounds
            .map(|side| Self {
                side,
                source: FrameSource::Bounds,
            })
            .or_else(|| {
                billboard.map(|side| Self {
                    side,
                    source: FrameSource::Billboard,
                })
            })
    }

    /// The canvas as the reference billboards are framed: the ground on its
    /// bottom edge and the trunk axis at its horizontal centre.
    pub fn window(self) -> Window {
        Window {
            left: -self.side / 2.0,
            bottom: 0.0,
            side: self.side,
        }
    }
}

/// A tree in its reference framing, from `azimuth` degrees.
pub fn reference_view(
    tree: &Tree,
    textures: Textures<'_>,
    frame: Frame,
    azimuth: f32,
    size: usize,
) -> Render {
    render(&surfaces(tree, textures), azimuth, frame.window(), size)
}

fn all_positions(tree: &Tree) -> impl Iterator<Item = [f32; 3]> + '_ {
    tree.bark
        .positions
        .iter()
        .chain(&tree.leaves.positions)
        .copied()
}

/// A square that holds the whole tree from every azimuth, with the ground at
/// y = 0 inside it. `None` for a tree with no extent.
pub fn fitted_window(tree: &Tree) -> Option<Window> {
    let (mut reach, mut low, mut high) = (0.0f32, 0.0f32, 0.0f32);
    for [x, y, z] in all_positions(tree) {
        reach = reach.max(x.hypot(z));
        low = low.min(y);
        high = high.max(y);
    }
    let side = (high - low).max(2.0 * reach);
    (side > 0.0 && side.is_finite()).then_some(Window {
        left: -side / 2.0,
        bottom: low,
        side,
    })
}

/// A whole tree seen from `azimuth` degrees, whatever its size.
pub fn fitted_view(
    tree: &Tree,
    textures: Textures<'_>,
    azimuth: f32,
    size: usize,
) -> Option<Render> {
    Some(render(
        &surfaces(tree, textures),
        azimuth,
        fitted_window(tree)?,
        size,
    ))
}

/// What the per-tree checks measure on the geometry alone. All of it is
/// taken from the whole tree, so none of it depends on the framing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    /// From the ground to the highest drawn pixel, in world units, as the
    /// reference's height is read.
    pub height: f32,
    /// The lowest vertex ÷ height; negative below the ground.
    pub ground: f32,
    /// The lowest bark vertex ÷ height.
    pub wood: f32,
    /// How far the trunk's base ring is centred from the axis ÷ height.
    pub axis: f32,
    /// The smallest ÷ the largest cover over the azimuths.
    pub cover_ratio: f32,
    /// Twice the farthest drawn pixel from the axis, in world units.
    pub width: f32,
}

impl Shape {
    /// Whether it neither floats nor reaches too deep with its wood
    /// (TREE-VER-014 and 029).
    pub fn on_ground(&self) -> bool {
        on_ground(self.ground, self.wood)
    }

    /// Whether no side shows much less of it than another (TREE-VER-007).
    pub fn round_enough(&self) -> bool {
        round_enough(self.cover_ratio)
    }
}

/// A limit is met when the value is within it, give or take rounding.
const SLACK: f32 = 1e-6;

/// Foliage may hang below the ground, so the depth limit reads the wood and
/// the floating limit reads everything.
fn on_ground(ground: f32, wood: f32) -> bool {
    wood >= -MAX_GROUND_DEPTH - SLACK && ground <= MAX_GROUND_GAP + SLACK
}

fn round_enough(cover_ratio: f32) -> bool {
    cover_ratio >= MIN_COVER_RATIO - SLACK
}

/// The centre of the first ring of the trunk. A ring repeats its first vertex
/// to close the texture, so only `sides` of them count.
fn base_centre(tree: &Tree) -> Option<[f32; 2]> {
    let sides = tree.branches.first()?.sides;
    let ring = tree.bark.positions.get(..sides).filter(|r| !r.is_empty())?;
    let sum = ring
        .iter()
        .fold([0.0, 0.0], |[x, z], p| [x + p[0], z + p[2]]);
    Some(sum.map(|c| c / ring.len() as f32))
}

/// `None` when nothing of the tree can be seen above the ground.
pub fn shape(tree: &Tree, textures: Textures<'_>) -> Option<Shape> {
    let window = fitted_window(tree)?;
    let surfaces = surfaces(tree, textures);
    let pixel = window.side / RENDER_SIZE as f32;
    let (mut height, mut reach, mut covers) = (0.0f32, 0.0f32, Vec::new());
    for azimuth in AZIMUTHS {
        let view = render(&surfaces, azimuth, window, RENDER_SIZE);
        covers.push(view.covered());
        for (i, _) in view.alpha.iter().enumerate().filter(|(_, a)| **a > 0) {
            // The pixel's edge that is farther from the axis.
            let left = window.left + (i % RENDER_SIZE) as f32 * pixel;
            reach = reach.max(left.abs().max((left + pixel).abs()));
        }
        if let Some(row) = view.top_row() {
            height = height.max(window.bottom + window.side - row as f32 * pixel);
        }
    }
    let most = covers.iter().copied().max()?;
    let least = covers.iter().copied().min()?;
    if height <= 0.0 || most == 0 {
        return None;
    }
    let lowest = |low: f32, p: [f32; 3]| low.min(p[1]);
    let low = all_positions(tree).fold(f32::INFINITY, lowest);
    let wood = tree
        .bark
        .positions
        .iter()
        .copied()
        .fold(f32::INFINITY, lowest);
    let [x, z] = base_centre(tree)?;
    Some(Shape {
        height,
        ground: low / height,
        wood: wood / height,
        axis: x.hypot(z) / height,
        cover_ratio: least as f32 / most as f32,
        width: 2.0 * reach,
    })
}

/// One reference billboard.
#[derive(Debug, Clone)]
pub struct Reference {
    pub silhouette: Silhouette,
    spread: Vec<f32>,
}

impl Reference {
    pub fn new(silhouette: Silhouette) -> Self {
        let spread = silhouette.spread(SPREAD_BANDS);
        Self { silhouette, spread }
    }

    /// Its spread, over [`SPREAD_BANDS`] bands.
    pub fn spread(&self) -> &[f32] {
        &self.spread
    }

    /// The height a generated tree is checked against (TREE-GEN-008): the
    /// share of the frame the reference fills from the ground up. An engine
    /// choice, not a verified fact, until #7459 closes.
    pub fn target_height(&self, frame: Frame) -> f32 {
        frame.side * self.silhouette.top()
    }
}

/// The per-tree checks of one variant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Checks {
    /// `None` for an exempt model.
    pub height_error: Option<f32>,
    pub ground: f32,
    pub wood: f32,
    pub axis: f32,
    pub cover_ratio: f32,
    /// Bark, and foliage where cards were built, have a texture.
    pub textured: bool,
}

impl Checks {
    pub fn new(
        tree: &Tree,
        shape: Shape,
        target_height: f32,
        textures: Textures<'_>,
        exempt: bool,
    ) -> Self {
        let foliage_drawn = !tree.leaves.indices.is_empty();
        Self {
            height_error: (!exempt).then(|| (shape.height - target_height).abs() / target_height),
            ground: shape.ground,
            wood: shape.wood,
            axis: shape.axis,
            cover_ratio: shape.cover_ratio,
            textured: textures.bark.is_some() && (!foliage_drawn || textures.foliage.is_some()),
        }
    }

    /// The names of the checks that fail.
    pub fn failures(&self) -> Vec<&'static str> {
        [
            (
                "height",
                self.height_error
                    .is_none_or(|e| e <= MAX_HEIGHT_ERROR + SLACK),
            ),
            ("ground", on_ground(self.ground, self.wood)),
            ("axis", self.axis <= MAX_AXIS_ERROR + SLACK),
            ("cover", round_enough(self.cover_ratio)),
            ("textures", self.textured),
        ]
        .into_iter()
        .filter_map(|(name, met)| (!met).then_some(name))
        .collect()
    }
}

/// The outline measures of one variant against its reference (TREE PRD §8),
/// reported and never a pass rule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measures {
    pub outline: Outline,
    /// Opaque pixels, generated ÷ reference.
    pub cover: f32,
}

/// `None` when nothing of the tree is inside the frame.
pub fn measures(view: &Render, reference: &Reference) -> Option<Measures> {
    let generated = Silhouette::from_alpha(view.size, view.size, &view.alpha)?;
    Some(Measures {
        outline: reference.silhouette.outline(&generated, PROFILE_BANDS),
        cover: generated.opaque_share() / reference.silhouette.opaque_share(),
    })
}

/// A view's spread; all zeros when nothing is inside the frame.
fn spread_of(view: &Render) -> Vec<f32> {
    Silhouette::from_alpha(view.size, view.size, &view.alpha)
        .map_or_else(|| vec![0.0; SPREAD_BANDS * 2], |s| s.spread(SPREAD_BANDS))
}

/// A model's generated spread (TREE-VER-019): the mean over every tree given,
/// one per scoring seed, and every azimuth. `None` without a tree.
pub fn generated_spread(trees: &[Tree], textures: Textures<'_>, frame: Frame) -> Option<Vec<f32>> {
    let mut sum = vec![0.0f32; SPREAD_BANDS * 2];
    for tree in trees {
        for azimuth in AZIMUTHS {
            let view = reference_view(tree, textures, frame, azimuth, RENDER_SIZE);
            for (total, value) in sum.iter_mut().zip(spread_of(&view)) {
                *total += value;
            }
        }
    }
    let views = trees.len() * AZIMUTHS.len();
    (views > 0).then(|| sum.into_iter().map(|total| total / views as f32).collect())
}

/// One reference a model is ranked among.
#[derive(Debug, Clone)]
pub struct Candidate {
    /// Its species group in the approved split.
    pub group: &'static str,
    pub reference: Reference,
}

/// Where a model's own reference lands among all candidates. Rank 1 is the
/// closest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rank {
    pub own: usize,
    /// The best rank of any reference of the model's species group, its own
    /// included.
    pub group: usize,
    pub group_size: usize,
    pub candidates: usize,
    pub distance: f32,
}

/// Rank `candidates[own]` by spread distance from `spread`. A tie counts
/// against the model: its own reference goes after every other at the same
/// distance. `None` when `own` is not a candidate.
pub fn rank(spread: &[f32], candidates: &[Candidate], own: usize) -> Option<Rank> {
    let candidates: Vec<(&str, &[f32])> = candidates
        .iter()
        .map(|c| (c.group, c.reference.spread()))
        .collect();
    rank_among(spread, &candidates, own)
}

/// [`rank`] over bare spreads, each with its species group: references for
/// recognition (TREE-VER-019), generated trees for self-recognition
/// (TREE-VER-020).
pub fn rank_among(spread: &[f32], candidates: &[(&str, &[f32])], own: usize) -> Option<Rank> {
    let group = candidates.get(own)?.0;
    let mut order: Vec<(f32, bool, usize)> = candidates
        .iter()
        .enumerate()
        .map(|(i, c)| (spread_distance(spread, c.1), i == own, i))
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let place = |wanted: &dyn Fn(usize) -> bool| {
        order.iter().position(|&(_, _, i)| wanted(i)).map(|p| p + 1)
    };
    let own_rank = place(&|i| i == own)?;
    Some(Rank {
        own: own_rank,
        group: place(&|i| candidates[i].0 == group)?,
        group_size: candidates.iter().filter(|c| c.0 == group).count(),
        candidates: candidates.len(),
        distance: order[own_rank - 1].0,
    })
}

/// One variant of a compared model.
#[derive(Debug, Clone)]
pub struct VariantReport {
    pub editor_id: String,
    pub seed: Option<u32>,
    pub outcome: Outcome,
    /// Why it is not Generated.
    pub reasons: Vec<String>,
    pub frame: Option<Frame>,
    /// What was compared; `None` for a Fallback, a record that gives no
    /// frame, or a tree with nothing to see.
    pub judged: Option<Judged>,
}

#[derive(Debug, Clone, Copy)]
pub struct Judged {
    pub target_height: f32,
    pub shape: Shape,
    pub checks: Checks,
    pub measures: Option<Measures>,
}

impl VariantReport {
    /// A variant passes only with geometry that fails no check.
    pub fn passes(&self) -> bool {
        self.judged
            .is_some_and(|judged| judged.checks.failures().is_empty())
    }

    pub const CHECK_COLUMNS: [&'static str; 11] = [
        "`TREE`",
        "Seed",
        "Outcome",
        "Frame",
        "Height: target",
        "generated (error)",
        "Ground: lowest (wood)",
        "Axis",
        "Cover ratio",
        "Textured",
        "Checks failed",
    ];

    pub fn check_cells(&self) -> [String; 11] {
        let frame = self.frame.map_or_else(
            || "none".to_owned(),
            |frame| {
                let source = match frame.source {
                    FrameSource::Bounds => "`OBND`",
                    FrameSource::Billboard => "`BNAM`",
                };
                format!("{:.0} {source}", frame.side)
            },
        );
        let seed = self.seed.map_or_else(|| "?".to_owned(), |s| s.to_string());
        let mut cells = [
            self.editor_id.clone(),
            seed,
            format!("{:?}", self.outcome),
            frame,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ];
        match self.judged {
            None => {
                cells[10] = if self.reasons.is_empty() {
                    "not judged: nothing to compare".to_owned()
                } else {
                    format!("not judged: {}", self.reasons.join("; "))
                };
            }
            Some(judged) => {
                let checks = judged.checks;
                cells[4] = format!("{:.0}", judged.target_height);
                cells[5] = match checks.height_error {
                    Some(error) => {
                        format!("{:.0} ({:.0} %)", judged.shape.height, error * 100.0)
                    }
                    None => format!("{:.0} (excused)", judged.shape.height),
                };
                cells[6] = format!(
                    "{:+.1} % ({:+.1} %)",
                    checks.ground * 100.0,
                    checks.wood * 100.0
                );
                cells[7] = format!("{:.1} %", checks.axis * 100.0);
                cells[8] = format!("{:.2}", checks.cover_ratio);
                cells[9] = if checks.textured { "yes" } else { "no" }.to_owned();
                let failed = checks.failures();
                cells[10] = if failed.is_empty() {
                    "none".to_owned()
                } else {
                    failed.join(", ")
                };
            }
        }
        cells
    }

    pub const MEASURE_COLUMNS: [&'static str; 6] = [
        "`TREE`",
        "Seed",
        "Profile error",
        "Width error",
        "Crown base error",
        "Cover ÷ reference",
    ];

    pub fn measure_cells(&self) -> [String; 6] {
        let measures = self.judged.and_then(|judged| judged.measures);
        let cell = |value: fn(Measures) -> f32| {
            measures.map_or_else(|| "–".to_owned(), |m| format!("{:.2}", value(m)))
        };
        [
            self.editor_id.clone(),
            self.seed.map_or_else(|| "?".to_owned(), |s| s.to_string()),
            cell(|m| m.outline.profile),
            cell(|m| m.outline.width),
            cell(|m| m.outline.crown_base),
            cell(|m| m.cover),
        ]
    }
}

/// One game's model, with every variant of every record naming it.
#[derive(Debug, Clone)]
pub struct ModelReport {
    pub game: &'static str,
    pub model: String,
    pub group: &'static str,
    pub exempt: bool,
    pub variants: Vec<VariantReport>,
}

impl ModelReport {
    /// A model passes the per-tree checks only if all its variants do.
    pub fn passes(&self) -> bool {
        !self.variants.is_empty() && self.variants.iter().all(VariantReport::passes)
    }

    pub fn variants_passing(&self) -> usize {
        self.variants.iter().filter(|v| v.passes()).count()
    }
}

/// A distinct definition and reference pair's recognition rank.
#[derive(Debug, Clone)]
pub struct RankReport {
    pub model: String,
    /// The games whose copies of the pair are identical.
    pub games: Vec<&'static str>,
    /// The record the scoring trees were grown with.
    pub record: String,
    pub group: &'static str,
    /// Why there is no rank, if there is none.
    pub rank: Result<Rank, String>,
}

/// A Markdown table; a `|` inside a cell is escaped.
fn table<'a>(out: &mut String, columns: &[&str], rows: impl Iterator<Item = Vec<String>> + 'a) {
    // `fmt::Write` into a `String` cannot fail.
    let _ = writeln!(out, "| {} |", columns.join(" | "));
    let _ = writeln!(out, "|{}", "---|".repeat(columns.len()));
    for row in rows {
        let cells: Vec<String> = row.iter().map(|c| c.replace('|', "\\|")).collect();
        let _ = writeln!(out, "| {} |", cells.join(" | "));
    }
}

fn with_game(game: &str, cells: impl IntoIterator<Item = String>) -> Vec<String> {
    std::iter::once(game.to_owned()).chain(cells).collect()
}

/// The report's Markdown sections, deterministic for a given input order.
pub fn render_report(models: &[ModelReport], ranks: &[RankReport]) -> String {
    let mut out = String::new();
    let o = &mut out;
    let _ = writeln!(o, "## Models\n");
    table(
        o,
        &[
            "Game",
            "Model",
            "Species group",
            "Variants passing",
            "Model passes",
        ],
        models.iter().map(|m| {
            vec![
                m.game.to_owned(),
                format!("`{}`", m.model),
                m.group.to_owned(),
                format!("{} of {}", m.variants_passing(), m.variants.len()),
                if m.passes() { "yes" } else { "no" }.to_owned(),
            ]
        }),
    );
    let columns = |rest: &[&'static str]| -> Vec<&'static str> {
        std::iter::once("Game")
            .chain(rest.iter().copied())
            .collect()
    };
    let _ = writeln!(
        o,
        "\n## Per-tree checks\n\nLimits (PRD §8.1): height error at most {:.0} %; no wood more \
         than {:.0} % of the\ntree's height below the ground and the lowest vertex at most {:.0} % \
         above it; trunk\nbase within {:.0} % of it from the axis; smallest ÷ largest cover over \
         {} azimuths at\nleast {}; bark and any foliage textured. Height is read from the ground \
         to the highest\ndrawn pixel.\n",
        MAX_HEIGHT_ERROR * 100.0,
        MAX_GROUND_DEPTH * 100.0,
        MAX_GROUND_GAP * 100.0,
        MAX_AXIS_ERROR * 100.0,
        AZIMUTHS.len(),
        MIN_COVER_RATIO,
    );
    table(
        o,
        &columns(&VariantReport::CHECK_COLUMNS),
        models.iter().flat_map(|m| {
            m.variants
                .iter()
                .map(|v| with_game(m.game, v.check_cells()))
        }),
    );
    let _ = writeln!(
        o,
        "\n## Outline measures\n\nReported, never a pass rule. Each compares the view at 0° in the \
         reference framing, so\nwhat falls outside the canvas is not counted.\n"
    );
    table(
        o,
        &columns(&VariantReport::MEASURE_COLUMNS),
        models.iter().flat_map(|m| {
            m.variants
                .iter()
                .map(|v| with_game(m.game, v.measure_cells()))
        }),
    );
    let _ = writeln!(
        o,
        "\n## Recognition ranks\n\nEach model's own reference, ranked by spread distance among all \
         references not exempt\n(exact definition-and-image copies counted once). Its spread is \
         the mean over engine seeds\n{} to {} and {} azimuths, in the framing of the record \
         named. Rank 1 is closest. The last\nthree columns are what a random order would give. \
         No recognition bar applies to this\nreport: it is too few models for \
         self-recognition.\n",
        SCORING_SEEDS.start(),
        SCORING_SEEDS.end(),
        AZIMUTHS.len(),
    );
    table(
        o,
        &[
            "Model",
            "Games",
            "`TREE`",
            "Distance",
            "Own rank",
            "Best of group",
            "Group (references)",
            "Chance: median rank",
            "Chance: top five",
            "Chance: best of group",
        ],
        ranks.iter().map(|r| {
            let mut cells = vec![
                format!("`{}`", r.model),
                r.games.join(", "),
                r.record.clone(),
            ];
            match &r.rank {
                Ok(rank) => {
                    let (n, k) = (rank.candidates as f32, rank.group_size as f32);
                    cells.extend([
                        format!("{:.3}", rank.distance),
                        format!("{} of {}", rank.own, rank.candidates),
                        rank.group.to_string(),
                        format!("{} ({})", r.group, rank.group_size),
                        format!("{:.0}", (n + 1.0) / 2.0),
                        format!("{:.1} %", (TOP_RANKS as f32 / n).min(1.0) * 100.0),
                        format!("{:.0}", (n + 1.0) / (k + 1.0)),
                    ]);
                }
                Err(why) => {
                    cells.extend([String::new(), format!("not ranked: {why}")]);
                    cells.resize(10, String::new());
                }
            }
            cells
        }),
    );
    let _ = writeln!(
        o,
        "\n## Exemptions\n\nThe owner-approved list (TREE-VER-009). Each: {EXEMPTION_REASON}. Every \
         other check\nand owner review still apply.\n"
    );
    table(
        o,
        &["Model", "Reference image"],
        EXEMPTIONS
            .iter()
            .map(|e| vec![format!("`{}`", e.model), e.image.to_owned()]),
    );
    out
}

#[cfg(test)]
mod tests;
