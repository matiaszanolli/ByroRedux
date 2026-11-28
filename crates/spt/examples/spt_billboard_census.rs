//! `spt_billboard_census` — how the shipped whole-tree billboards are framed,
//! and how well silhouette measures tell one tree from another. Prints the
//! Markdown report checked in as `crates/spt/docs/billboard-census.md`.
//!
//! ```text
//! cargo run --release -p byroredux-spt --features recon \
//!     --example spt_billboard_census > crates/spt/docs/billboard-census.md
//! ```
//!
//! With `--split` it prints instead the tuning / held-out split of species
//! groups (TREE-VER-011), checked in as `crates/spt/docs/species-split.md`.
//!
//! `BYROREDUX_STEAM_COMMON` overrides the install root. Each `.spt` in the
//! mesh archives is paired with `textures\trees\billboards\<stem>.dds` of the
//! same game. Exits non-zero if an archive, definition or image cannot be
//! read.

use byroredux_bsa::BsaArchive;
use byroredux_menuxml::tex::Rgba8;
use byroredux_spt::recon::census::walk;
use byroredux_spt::recon::silhouette::{
    Outline, Silhouette, species_name, spread_distance, without_season,
};
use byroredux_spt::recon::split::{Group, SALT, Side, assign, link_names};
use std::collections::{BTreeMap, BTreeSet};

/// Height bands of the outline profile measure.
const PROFILE_BANDS: usize = 10;
/// Band counts tried for the spread measure; all are reported.
const SPREAD_BANDS: [usize; 4] = [3, 5, 8, 12];
/// Definitions at most this many setting values apart count as near-twins.
const NEAR_TWIN_LIMIT: usize = 8;
/// Definitions of different species names at most this far apart are linked
/// into one split group: near-copies that would leak across the split.
const LINK_LIMIT: usize = 15;
/// The four species Phase 2 develops against (TREE PRD §9), by file stem.
const PHASE_2: [&str; 4] = [
    "treewhitepineforest",
    "whiteoak01",
    "wastelandshrub01",
    "treekvatchburnt",
];
/// Settings that name textures, texture regions or seeds, not shape.
const NOT_SHAPE: [u32; 11] = [
    2000, 2005, 4003, 10002, 10003, 10004, 14002, 16013, 18005, 20002, 20005,
];

struct Game {
    master: &'static str,
    meshes: &'static [&'static str],
    textures: &'static [&'static str],
}

const GAMES: [Game; 3] = [
    Game {
        master: "Oblivion/Data/Oblivion.esm",
        meshes: &[
            "Oblivion/Data/Oblivion - Meshes.bsa",
            "Oblivion/Data/DLCShiveringIsles - Meshes.bsa",
        ],
        textures: &[
            "Oblivion/Data/Oblivion - Textures - Compressed.bsa",
            "Oblivion/Data/DLCShiveringIsles - Textures.bsa",
        ],
    },
    Game {
        master: "Fallout 3 goty/Data/Fallout3.esm",
        meshes: &["Fallout 3 goty/Data/Fallout - Meshes.bsa"],
        textures: &["Fallout 3 goty/Data/Fallout - Textures.bsa"],
    },
    Game {
        master: "Fallout New Vegas/Data/FalloutNV.esm",
        meshes: &["Fallout New Vegas/Data/Fallout - Meshes.bsa"],
        textures: &[
            "Fallout New Vegas/Data/Fallout - Textures.bsa",
            "Fallout New Vegas/Data/Fallout - Textures2.bsa",
        ],
    },
];

struct Tree {
    game: usize,
    stem: String,
    species: String,
    canvas: (u32, u32),
    silhouette: Silhouette,
    spreads: Vec<Vec<f32>>,
    seed: Option<u32>,
    /// Shape settings keyed by (tag, occurrence).
    settings: BTreeMap<(u32, usize), Vec<u8>>,
    /// Definition and image bytes, to drop exact duplicates across games.
    identity: (Vec<u8>, Vec<u8>),
}

const GAME_LABELS: [&str; 3] = ["Oblivion", "Fallout 3", "Fallout: New Vegas"];

/// The (game, file stem) of every model a base master's `TREE` records name:
/// the models the PRD's rates are counted over.
fn named_models(root: &str) -> BTreeSet<(usize, String)> {
    let mut named = BTreeSet::new();
    for (index, game) in GAMES.iter().enumerate() {
        let path = format!("{root}/{}", game.master);
        let bytes =
            std::fs::read(&path).unwrap_or_else(|e| die(format!("cannot read {path}: {e}")));
        let parsed = byroredux_plugin::esm::parse_esm(&bytes)
            .unwrap_or_else(|e| die(format!("{path}: {e}")));
        for tree in parsed.trees.values().filter(|t| t.has_speedtree_binary()) {
            let file = tree
                .model_path
                .rsplit(['\\', '/'])
                .next()
                .unwrap_or_default();
            let stem = file.to_ascii_lowercase();
            named.insert((index, stem.trim_end_matches(".spt").to_owned()));
        }
    }
    named
}

/// Pairs of different stems and main seeds within [`NEAR_TWIN_LIMIT`]: the
/// pairs the recognition measure was chosen on.
fn is_near_twin(x: &Tree, y: &Tree) -> bool {
    x.stem != y.stem && x.seed != y.seed && setting_differences(x, y) <= NEAR_TWIN_LIMIT
}

fn print_split(trees: &[Tree], named: &BTreeSet<(usize, String)>) {
    let n = trees.len();
    // `load` keeps a definition-and-image pair two games share once, under the
    // earlier game; it then counts for the later game too.
    let uses: Vec<[bool; 3]> = trees
        .iter()
        .map(|t| {
            std::array::from_fn(|game| {
                named.contains(&(game, t.stem.clone()))
                    && (t.game == game || !trees.iter().any(|o| o.stem == t.stem && o.game == game))
            })
        })
        .collect();
    let models = |ids: &[usize]| -> usize {
        ids.iter()
            .map(|&i| uses[i].iter().filter(|u| **u).count())
            .sum()
    };
    let scored = models(&(0..n).collect::<Vec<_>>());
    if scored != named.len() {
        die(format!(
            "the masters name {} models, {scored} matched a definition",
            named.len()
        ));
    }
    let names: Vec<String> = trees.iter().map(|t| t.species.clone()).collect();
    let mut links = Vec::new();
    let mut tied: BTreeMap<(String, String), (usize, String, String)> = BTreeMap::new();
    for a in 0..n {
        for b in a + 1..n {
            let (x, y) = (&trees[a], &trees[b]);
            if x.species == y.species {
                continue;
            }
            let differences = setting_differences(x, y);
            if differences <= LINK_LIMIT {
                links.push((a, b));
                let mut key = [x.species.clone(), y.species.clone()];
                key.sort();
                let [first, second] = key;
                let closest = tied.entry((first, second)).or_insert((
                    differences,
                    x.stem.clone(),
                    y.stem.clone(),
                ));
                if differences < closest.0 {
                    *closest = (differences, x.stem.clone(), y.stem.clone());
                }
            }
        }
    }
    let group_of = link_names(&names, &links);
    let mut members: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, group) in group_of.iter().enumerate() {
        members.entry(group).or_default().push(i);
    }
    let twinned: BTreeSet<usize> = (0..n)
        .filter(|&a| (0..n).any(|b| is_near_twin(&trees[a], &trees[b])))
        .collect();
    // Strata: which games' `TREE` records name the group's members (Oblivion
    // only, Fallout only, or both), and the third of the group's median
    // outline aspect (reference images), narrow to wide.
    let median_aspect = |ids: &[usize]| {
        let values: Vec<f32> = ids.iter().map(|&i| trees[i].silhouette.aspect()).collect();
        quantile(&values, 0.5)
    };
    let aspects: Vec<f32> = members.values().map(|ids| median_aspect(ids)).collect();
    let thirds = [quantile(&aspects, 1.0 / 3.0), quantile(&aspects, 2.0 / 3.0)];
    let groups: Vec<Group> = members
        .iter()
        .map(|(name, ids)| {
            // A group no record names falls back to the archives that hold it.
            let in_game = |game: usize| {
                if models(ids) == 0 {
                    ids.iter().any(|&i| trees[i].game == game)
                } else {
                    ids.iter().any(|&i| uses[i][game])
                }
            };
            let reach = match (in_game(0), in_game(1) || in_game(2)) {
                (true, true) => "Oblivion and Fallout",
                (false, true) => "Fallout only",
                _ => "Oblivion only",
            };
            let aspect = median_aspect(ids);
            let shape = match thirds.iter().filter(|t| aspect > **t).count() {
                0 => "narrow",
                1 => "middle",
                _ => "wide",
            };
            let mut reasons = Vec::new();
            if ids
                .iter()
                .any(|&i| PHASE_2.contains(&trees[i].stem.as_str()))
            {
                reasons.push("Phase 2 species");
            }
            if ids.iter().any(|i| twinned.contains(i)) {
                reasons.push("near-twins the recognition measure was chosen on");
            }
            Group {
                name: (*name).to_owned(),
                stratum: format!("{reach}, {shape}"),
                size: models(ids),
                forced: (!reasons.is_empty()).then(|| reasons.join("; ")),
            }
        })
        .collect();
    let sides = assign(&groups);

    println!(
        "# Tuning / held-out species split\n\n**Generated** by \
         `crates/spt/examples/spt_billboard_census.rs --split`; do not edit. It is a\n\
         **proposal** until the PRD's revision log records the owner's approval \
         (TREE-VER-011).\n"
    );
    println!(
        "## Rules\n\n1. A species is its file stem without the `tree` / `shrub` prefix and the \
         season, growth-form and colour suffixes (`recon/silhouette.rs`, `species_name`).\n\
         2. Species whose definitions come within {LINK_LIMIT} shape values of each other are \
         one group.\n3. Tuning is forced for the four Phase 2 species and for every group \
         holding a near-twin pair\n   the recognition measure was chosen on.\n\
         4. The rest are balanced by the count of models `TREE` records name, inside strata (the\n   \
         records naming a group are Oblivion's only, Fallout's only or both; third of median\n   \
         outline aspect), in the order of a fixed hash salted `{SALT}` (`recon/split.rs`). The\n   \
         salt was fixed before the first run.\n"
    );
    println!(
        "## Linked names\n\n| Species | Species | Closest pair | Values apart |\n|---|---|---|---:|"
    );
    for ((a, b), (differences, x, y)) in &tied {
        println!("| {a} | {b} | `{x}` / `{y}` | {differences} |");
    }
    println!(
        "\n## Totals (models named by `TREE` records, per game)\n\n| Set | Groups | Models | {} |\n\
         |---|---:|---:|---:|---:|---:|",
        GAME_LABELS.join(" | ")
    );
    for (label, side) in [("Tuning", Side::Tuning), ("Held out", Side::HeldOut)] {
        let ids: Vec<usize> = groups
            .iter()
            .zip(&sides)
            .filter(|(_, s)| **s == side)
            .flat_map(|(g, _)| members[g.name.as_str()].clone())
            .collect();
        let per_game: [usize; 3] =
            std::array::from_fn(|game| ids.iter().filter(|&&i| uses[i][game]).count());
        println!(
            "| {label} | {} | {} | {} |",
            sides.iter().filter(|s| **s == side).count(),
            models(&ids),
            per_game.map(|c| c.to_string()).join(" | ")
        );
    }
    for (label, side) in [("Tuning", Side::Tuning), ("Held out", Side::HeldOut)] {
        println!(
            "\n## {label}\n\n`(unused)`: no `TREE` record names the definition. It follows its group and\n\
             is not counted.\n\n| Group | Stratum | Why forced | Definitions |\n|---|---|---|---|"
        );
        for (group, _) in groups.iter().zip(&sides).filter(|(_, s)| **s == side) {
            let files: Vec<String> = members[group.name.as_str()]
                .iter()
                .map(|&i| {
                    let game = ["obl", "fo3", "fnv"][trees[i].game];
                    let unused = if uses[i].contains(&true) {
                        ""
                    } else {
                        " (unused)"
                    };
                    format!("{game}:{}{unused}", trees[i].stem)
                })
                .collect();
            println!(
                "| {} | {} | {} | {} |",
                group.name,
                group.stratum,
                group.forced.as_deref().unwrap_or(""),
                files.join(", ")
            );
        }
    }
    println!(
        "\n## What this split cannot undo\n\nBefore it was drawn, every reference image, \
         held-out ones included, had been used: the\nframing rule, the outline statistics, \
         the choice of the spread measure and its pair classes were\ncomputed over all of \
         them, they were all looked at on one contact sheet, and this split's shape\nstrata \
         come from them. No generator reading or constant has been chosen yet; from approval\n\
         on, held-out groups are not used to choose one.\n\n\
         This is the third draw, all with one salt and before any generator existed. The first\n\
         balanced by definition files, unused ones included, so its totals did not describe the\n\
         models that are scored. The second balanced by named models. It held out no species that\n\
         only Fallout games name, so the owner chose, before this draw was run, to balance those\n\
         species separately. That rule was changed after its outcome had been seen."
    );
}

fn die(message: String) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn open(root: &str, relative: &str) -> BsaArchive {
    BsaArchive::open(format!("{root}/{relative}"))
        .unwrap_or_else(|e| die(format!("cannot open {relative}: {e}")))
}

fn load(root: &str) -> (Vec<Tree>, Vec<String>, usize) {
    let (mut trees, mut without_image, mut duplicates) = (Vec::new(), Vec::new(), 0);
    for (game_index, game) in GAMES.iter().enumerate() {
        let textures: Vec<BsaArchive> = game.textures.iter().map(|a| open(root, a)).collect();
        let mut seen = BTreeSet::new();
        for archive in game.meshes.iter().map(|a| open(root, a)) {
            let mut names: Vec<String> = archive
                .list_files()
                .into_iter()
                .filter(|f| f.to_ascii_lowercase().ends_with(".spt"))
                .map(str::to_string)
                .collect();
            names.sort();
            for name in names {
                let file = name.rsplit(['\\', '/']).next().unwrap_or(&name);
                let stem = file.to_ascii_lowercase();
                let stem = stem.trim_end_matches(".spt").to_owned();
                if !seen.insert(stem.clone()) {
                    continue;
                }
                let path = format!("textures\\trees\\billboards\\{stem}.dds");
                let Some(holder) = textures.iter().find(|a| a.contains(&path)) else {
                    without_image.push(stem);
                    continue;
                };
                let image = holder
                    .extract(&path)
                    .unwrap_or_else(|e| die(format!("{path}: {e}")));
                let definition = archive
                    .extract(&name)
                    .unwrap_or_else(|e| die(format!("{name}: {e}")));
                let identity = (definition.clone(), image.clone());
                if trees.iter().any(|t: &Tree| t.identity == identity) {
                    duplicates += 1;
                    continue;
                }
                let decoded = Rgba8::decode_dds(&image)
                    .unwrap_or_else(|| die(format!("{path}: unsupported DDS")));
                let alpha: Vec<u8> = decoded
                    .pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|p| p[3])
                    .collect();
                let silhouette =
                    Silhouette::from_alpha(decoded.width as usize, decoded.height as usize, &alpha)
                        .unwrap_or_else(|| die(format!("{path}: nothing opaque")));
                let items = walk(&definition).unwrap_or_else(|e| die(format!("{name}: {e:?}")));
                let mut occurrences = BTreeMap::new();
                let (mut seed, mut settings) = (None, BTreeMap::new());
                for item in items {
                    if item.tag == 2005 {
                        seed = item
                            .payload
                            .first_chunk::<4>()
                            .map(|b| u32::from_le_bytes(*b));
                    }
                    if !item.payload.is_empty() && !NOT_SHAPE.contains(&item.tag) {
                        let n = occurrences.entry(item.tag).or_insert(0);
                        settings.insert((item.tag, *n), item.payload.to_vec());
                        *n += 1;
                    }
                }
                trees.push(Tree {
                    game: game_index,
                    species: species_name(&stem),
                    stem,
                    canvas: (decoded.width, decoded.height),
                    spreads: SPREAD_BANDS.iter().map(|&b| silhouette.spread(b)).collect(),
                    silhouette,
                    seed,
                    settings,
                    identity,
                });
            }
        }
    }
    (trees, without_image, duplicates)
}

fn setting_differences(a: &Tree, b: &Tree) -> usize {
    a.settings
        .keys()
        .chain(b.settings.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|k| a.settings.get(k) != b.settings.get(k))
        .count()
}

/// The value at `fraction` of the sorted values.
fn quantile(values: &[f32], fraction: f32) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    sorted[((sorted.len() - 1) as f32 * fraction) as usize]
}

/// Ordered (reference, candidate) pairs: both directions of each pair.
type Pairs = Vec<(usize, usize)>;

fn share(count: usize, of: usize) -> String {
    format!("{:.1} %", 100.0 * count as f32 / of.max(1) as f32)
}

fn main() {
    let root = std::env::var("BYROREDUX_STEAM_COMMON")
        .unwrap_or_else(|_| "/mnt/data/SteamLibrary/steamapps/common".to_owned());
    let (trees, without_image, duplicates) = load(&root);
    if std::env::args().any(|a| a == "--split") {
        print_split(&trees, &named_models(&root));
        return;
    }
    let n = trees.len();
    println!(
        "# `.spt` reference-billboard census\n\n**Generated** by \
         `crates/spt/examples/spt_billboard_census.rs`; do not edit. Measures:\n\
         `crates/spt/src/recon/silhouette.rs`. A pixel is opaque at alpha 128 or more.\n"
    );
    println!(
        "- Definitions with a billboard: {n} (exact definition-and-image copies dropped: \
         {duplicates})\n- Definitions with no billboard of their stem ({}): {}",
        without_image.len(),
        without_image.join(", ")
    );
    let mut canvases = BTreeMap::new();
    for t in &trees {
        *canvases.entry(t.canvas).or_insert(0) += 1;
    }
    println!("- Canvas sizes (size: images): {canvases:?}\n");

    // Framing.
    let framing: Vec<_> = trees.iter().map(|t| t.silhouette.framing()).collect();
    let count = |f: &dyn Fn(usize) -> bool| (0..n).filter(|&i| f(i)).count();
    println!("## Framing\n\n| Property | Images |\n|---|---:|");
    for limit in [0.01, 0.03, 0.1] {
        println!(
            "| bottom gap ≤ {limit} of the canvas | {} of {n} |",
            count(&|i| framing[i].bottom_gap <= limit)
        );
    }
    let narrow: Vec<usize> = (0..n).filter(|&i| framing[i].base_width < 0.15).collect();
    for limit in [0.02, 0.05] {
        let within = |f: fn(&byroredux_spt::recon::silhouette::Framing) -> f32| {
            narrow
                .iter()
                .filter(|&&i| f(&framing[i]).abs() <= limit)
                .count()
        };
        println!(
            "| narrow base (< 0.15 wide): **base** centre within {limit} of canvas centre | \
             {} of {} |\n| narrow base: **outline** centre within {limit} of canvas centre | \
             {} of {} |",
            within(|f| f.base_offset),
            narrow.len(),
            within(|f| f.outline_offset),
            narrow.len()
        );
    }
    println!(
        "| larger outline dimension ≥ 0.95 of the canvas | {} of {n} |\n\
         | trunk-centred fill ≥ 0.95 | {} of {n} |",
        count(&|i| framing[i].outline_fill >= 0.95),
        count(&|i| framing[i].axis_fill >= 0.95)
    );
    let exceptions: Vec<String> = (0..n)
        .filter(|&i| framing[i].bottom_gap > 0.01)
        .map(|i| format!("{} ({:.3})", trees[i].stem, framing[i].bottom_gap))
        .collect();
    println!("\nBottom gap above 0.01: {}", exceptions.join(", "));

    // Pair classes.
    let (mut season, mut twins, mut forms, mut other): (Pairs, Pairs, Pairs, Pairs) =
        Default::default();
    let mut twin_list = Vec::new();
    let mut season_same_seed = 0;
    for a in 0..n {
        for b in a + 1..n {
            let (x, y) = (&trees[a], &trees[b]);
            let both = [(a, b), (b, a)];
            let season_form = x.game == y.game
                && x.stem != y.stem
                && without_season(&x.stem) == without_season(&y.stem);
            if season_form {
                season.extend(both);
                season_same_seed += usize::from(x.seed == y.seed);
            }
            if x.species != y.species {
                other.extend(both);
            } else if !season_form {
                forms.extend(both);
            }
            if x.stem != y.stem && x.seed != y.seed {
                let differences = setting_differences(x, y);
                if differences <= NEAR_TWIN_LIMIT {
                    twins.extend(both);
                    let tags: BTreeSet<u32> = x
                        .settings
                        .keys()
                        .chain(y.settings.keys())
                        .filter(|k| x.settings.get(k) != y.settings.get(k))
                        .map(|k| k.0)
                        .collect();
                    twin_list.push((a, b, differences, tags));
                }
            }
        }
    }
    println!(
        "\n## Pair classes\n\n| Class | Meaning | Ordered pairs |\n|---|---|---:|\n\
         | season forms | same game, stems equal once the season suffix is removed | {} |\n\
         | near-twins | different stem and main seed (2005), at most {NEAR_TWIN_LIMIT} shape \
         values apart | {} |\n| other forms | same species by name, not a season pair | {} |\n\
         | different species | different species by name | {} |\n\n\
         Season pairs sharing their main seed: {season_same_seed} of {}.",
        season.len(),
        twins.len(),
        forms.len(),
        other.len(),
        season.len() / 2
    );
    println!("\n### Near-twins\n\n| A | B | Values apart | Tags that differ |\n|---|---|---:|---|");
    for (a, b, differences, tags) in &twin_list {
        println!(
            "| {} | {} | {differences} | {tags:?} |",
            trees[*a].stem, trees[*b].stem
        );
    }
    println!(
        "\nTags 6013–6016 and 15002–15003 are leads for bark texture mapping; a pair differing\n\
         only in those and the seed shows what a different seed alone does."
    );

    // Outline measures per class.
    let outline = |p: &(usize, usize)| -> Outline {
        trees[p.0]
            .silhouette
            .outline(&trees[p.1].silhouette, PROFILE_BANDS)
    };
    let classes = [
        ("season forms", &season),
        ("near-twins", &twins),
        ("other forms", &forms),
        ("different species", &other),
    ];
    println!("\n## Outline measures\n\nMedian and 90th percentile of each.\n");
    println!("| Measure | {} |", classes.map(|c| c.0).join(" | "));
    println!("|---|---|---|---|---|");
    for (index, name) in Outline::NAMES.iter().enumerate() {
        let cells = classes.map(|(_, pairs)| {
            let values: Vec<f32> = pairs.iter().map(|p| outline(p).values()[index]).collect();
            format!(
                "{:.2} / {:.2}",
                quantile(&values, 0.5),
                quantile(&values, 0.9)
            )
        });
        println!("| {name} | {} |", cells.join(" | "));
    }
    println!(
        "\nShare of pairs passing **all five**, with each limit set at a percentile of one \
         class:\n\n| Limits from | {} |\n|---|---|---|---|---|",
        classes.map(|c| c.0).join(" | ")
    );
    for (label, source, fraction) in [
        ("season forms, p90", &season, 0.9),
        ("season forms, p95", &season, 0.95),
        ("near-twins, p75", &twins, 0.75),
        ("near-twins, p90", &twins, 0.9),
    ] {
        let limits: [f32; 5] = std::array::from_fn(|i| {
            let values: Vec<f32> = source.iter().map(|p| outline(p).values()[i]).collect();
            quantile(&values, fraction)
        });
        let cells = classes.map(|(_, pairs)| {
            share(
                pairs.iter().filter(|p| outline(p).within(limits)).count(),
                pairs.len(),
            )
        });
        println!("| {label} | {} |", cells.join(" | "));
    }

    // Identification: where the partner ranks among every other image.
    println!(
        "\n## Identification\n\nFor each ordered pair, the rank of the partner when every \
         other image is sorted by closeness\nto the first (1 is closest). \"Different \
         species\" shows what chance looks like.\nThe measures were compared on this same \
         data, so the best row is likely optimistic.\n\n| Measure | {} |\n|---|---|---|---|---|",
        classes
            .map(|c| format!("{}: median rank, top 5", c.0))
            .join(" | ")
    );
    let ranks = |distance: &dyn Fn(usize, usize) -> f32, pairs: &Pairs| -> String {
        let mut table = vec![f32::NAN; n * n];
        for a in 0..n {
            for b in 0..n {
                table[a * n + b] = distance(a, b);
            }
        }
        let mut all: Vec<usize> = pairs
            .iter()
            .map(|&(query, partner)| {
                1 + (0..n)
                    .filter(|&k| k != query && k != partner)
                    .filter(|&k| table[query * n + k] < table[query * n + partner])
                    .count()
            })
            .collect();
        all.sort_unstable();
        format!(
            "{}, {}",
            all[all.len() / 2],
            share(all.iter().filter(|r| **r <= 5).count(), all.len())
        )
    };
    // The outline measures other than height, each scaled by its
    // different-species median and capped, then summed.
    let scale: [f32; 5] = std::array::from_fn(|i| {
        let values: Vec<f32> = other.iter().map(|p| outline(p).values()[i]).collect();
        quantile(&values, 0.5).max(1e-3)
    });
    let outline_sum = |a: usize, b: usize| {
        outline(&(b, a))
            .values()
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != 1)
            .map(|(i, v)| (v / scale[i]).min(3.0))
            .sum::<f32>()
    };
    let row = |label: &str, distance: &dyn Fn(usize, usize) -> f32| {
        println!(
            "| {label} | {} |",
            classes.map(|(_, pairs)| ranks(distance, pairs)).join(" | ")
        );
    };
    row("outline: profile, width, crown base, cover", &outline_sum);
    for (index, bands) in SPREAD_BANDS.iter().enumerate() {
        row(
            &format!("spread over height and trunk distance, {bands} bands"),
            &|a, b| spread_distance(&trees[a].spreads[index], &trees[b].spreads[index]),
        );
    }
}
