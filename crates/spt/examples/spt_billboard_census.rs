//! `spt_billboard_census` — how the shipped whole-tree billboards are framed,
//! and how well silhouette measures tell one tree from another. Prints the
//! Markdown report checked in as `crates/spt/docs/billboard-census.md`.
//!
//! ```text
//! cargo run --release -p byroredux-spt --features recon \
//!     --example spt_billboard_census > crates/spt/docs/billboard-census.md
//! ```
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
use std::collections::{BTreeMap, BTreeSet};

/// Height bands of the outline profile measure.
const PROFILE_BANDS: usize = 10;
/// Band counts tried for the spread measure; all are reported.
const SPREAD_BANDS: [usize; 4] = [3, 5, 8, 12];
/// Definitions at most this many setting values apart count as near-twins.
const NEAR_TWIN_LIMIT: usize = 8;
/// Settings that name textures, texture regions or seeds, not shape.
const NOT_SHAPE: [u32; 11] = [
    2000, 2005, 4003, 10002, 10003, 10004, 14002, 16013, 18005, 20002, 20005,
];

struct Game {
    meshes: &'static [&'static str],
    textures: &'static [&'static str],
}

const GAMES: [Game; 3] = [
    Game {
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
        meshes: &["Fallout 3 goty/Data/Fallout - Meshes.bsa"],
        textures: &["Fallout 3 goty/Data/Fallout - Textures.bsa"],
    },
    Game {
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
