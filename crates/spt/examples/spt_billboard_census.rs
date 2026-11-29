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
//! With `--foliage` it prints which parts of the leaf textures the
//! definitions' leaf cards use, and what their frond and leaf settings name,
//! checked in as `crates/spt/docs/foliage-census.md`. That mode reads no
//! billboard.
//!
//! `BYROREDUX_STEAM_COMMON` overrides the install root. Each `.spt` in the
//! mesh archives is paired with `textures\trees\billboards\<stem>.dds` of the
//! same game. Exits non-zero if an archive, definition or image cannot be
//! read.

use byroredux_bsa::BsaArchive;
use byroredux_menuxml::tex::Rgba8;
use byroredux_spt::level::level_blocks;
use byroredux_spt::recon::silhouette::{
    Outline, Silhouette, species_name, spread_distance, without_season,
};
use byroredux_spt::recon::split::{Group, SALT, Side, assign, link_names};
use byroredux_spt::{Item, walk};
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
                let items = walk(&definition)
                    .complete()
                    .unwrap_or_else(|e| die(format!("{name}: {e:?}")));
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

/// One `.spt` model a base master's `TREE` records name, with what its
/// leaf and frond settings refer to.
struct Foliage {
    game: usize,
    stem: String,
    editor_ids: Vec<String>,
    /// `ICON` of the first record that has one.
    icon: Option<String>,
    /// Size of the `ICON` texture in pixels.
    atlas: Option<(u32, u32)>,
    /// File stem of the trunk and branch texture (2000).
    bark: String,
    /// Per leaf map: texture file stem and card (width, height).
    leaf_maps: Vec<(String, [f32; 2])>,
    leaf_quads: Vec<[f32; 4]>,
    /// 6012 of the block before the last; see `Check::LeafSlot`.
    leaf_frequency: f32,
    fronds_enabled: bool,
    frond_maps: Vec<String>,
    frond_quads: usize,
    composite_name: String,
    composite_quad: Vec<f32>,
}

/// The lower-cased file name of a texture or model path, without extension.
fn file_stem(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let file = file.to_ascii_lowercase();
    file.rsplit_once('.')
        .map_or(file.clone(), |(stem, _)| stem.to_owned())
}

/// The models the base masters' `TREE` records name, and per game the file
/// stems of every file in its texture archives.
fn load_foliage(root: &str) -> (Vec<Foliage>, Vec<BTreeSet<String>>) {
    let (mut models, mut shipped) = (Vec::new(), Vec::new());
    for (game_index, game) in GAMES.iter().enumerate() {
        let path = format!("{root}/{}", game.master);
        let bytes =
            std::fs::read(&path).unwrap_or_else(|e| die(format!("cannot read {path}: {e}")));
        let parsed = byroredux_plugin::esm::parse_esm(&bytes)
            .unwrap_or_else(|e| die(format!("{path}: {e}")));
        let mut records: Vec<_> = parsed
            .trees
            .values()
            .filter(|t| t.has_speedtree_binary())
            .collect();
        records.sort_by_key(|t| t.form_id);
        let mut named: BTreeMap<String, (Vec<String>, Option<String>)> = BTreeMap::new();
        for record in records {
            let entry = named.entry(file_stem(&record.model_path)).or_default();
            entry.0.push(record.editor_id.clone());
            if entry.1.is_none() && !record.leaf_texture.is_empty() {
                let icon = record.leaf_texture.trim_start_matches(['\\', '/']);
                entry.1 = Some(icon.to_ascii_lowercase());
            }
        }

        let textures: Vec<BsaArchive> = game.textures.iter().map(|a| open(root, a)).collect();
        shipped.push(
            textures
                .iter()
                .flat_map(|a| a.list_files().into_iter().map(file_stem))
                .collect(),
        );
        let meshes: Vec<BsaArchive> = game.meshes.iter().map(|a| open(root, a)).collect();
        for (stem, (editor_ids, icon)) in named {
            let name = format!("trees\\{stem}.spt");
            let definition = meshes
                .iter()
                .find(|a| a.contains(&name))
                .unwrap_or_else(|| die(format!("{name}: not in the mesh archives")))
                .extract(&name)
                .unwrap_or_else(|e| die(format!("{name}: {e}")));
            let atlas = icon.as_ref().map(|icon| {
                let path = format!("textures\\trees\\leaves\\{icon}");
                let image = textures
                    .iter()
                    .find(|a| a.contains(&path))
                    .unwrap_or_else(|| die(format!("{path}: not in the texture archives")))
                    .extract(&path)
                    .unwrap_or_else(|e| die(format!("{path}: {e}")));
                let image = Rgba8::decode_dds(&image)
                    .unwrap_or_else(|| die(format!("{path}: unsupported DDS")));
                (image.width, image.height)
            });
            let items = walk(&definition)
                .complete()
                .unwrap_or_else(|e| die(format!("{name}: {e:?}")));
            models.push(foliage_of(
                &name, &items, game_index, stem, editor_ids, icon, atlas,
            ));
        }
    }
    (models, shipped)
}

fn foliage_of(
    name: &str,
    items: &[Item<'_>],
    game: usize,
    stem: String,
    editor_ids: Vec<String>,
    icon: Option<String>,
    atlas: Option<(u32, u32)>,
) -> Foliage {
    let all = |tag: u32| items.iter().filter(move |i| i.tag == tag);
    let one = |tag: u32| {
        all(tag)
            .next()
            .unwrap_or_else(|| die(format!("{name}: no tag {tag}")))
    };
    let float = |item: &Item<'_>, i| item.word(i).map_or(0.0, f32::from_bits);
    let leaf_maps = all(4003)
        .zip(all(4005))
        .map(|(map, card)| (file_stem(&map.text()), [float(card, 0), float(card, 1)]))
        .collect();
    let blocks = level_blocks(items.iter().map(|&item| (item.tag, item)))
        .unwrap_or_else(|| die(format!("{name}: level blocks")));
    let leaf_frequency = blocks
        .len()
        .checked_sub(2)
        .and_then(|i| blocks[i].get(&6012))
        .map_or_else(|| die(format!("{name}: no leaf slot")), |i| float(i, 0));
    Foliage {
        game,
        stem,
        editor_ids,
        icon,
        atlas,
        bark: file_stem(&one(2000).text()),
        leaf_maps,
        leaf_quads: one(10002).quad_bounds(),
        leaf_frequency,
        fronds_enabled: one(13007).payload.first().is_some_and(|b| *b != 0),
        frond_maps: all(14002).map(|i| file_stem(&i.text())).collect(),
        frond_quads: one(10004).quad_bounds().len(),
        composite_name: file_stem(&one(20002).text()),
        composite_quad: (0..8).map(|i| float(one(20005), i)).collect(),
    }
}

/// One leaf map's card aspect beside its quad's, both width ÷ height.
struct Aspects {
    model: usize,
    card: f32,
    /// The quad scaled by the `ICON` texture's size.
    pixels: f32,
    /// The quad in texture coordinates alone.
    coordinates: f32,
}

/// Relative differences within which two aspect ratios count as agreeing.
const ASPECT_TOLERANCES: [f32; 3] = [0.02, 0.05, 0.10];

fn print_foliage(root: &str) {
    let (models, shipped) = load_foliage(root);
    let label = |m: &Foliage| format!("{} `{}`", GAME_LABELS[m.game], m.stem);
    let textures = |m: &Foliage, names: &mut dyn Iterator<Item = &String>| -> String {
        let names: BTreeSet<&String> = names.collect();
        if names.is_empty() {
            return "none".to_owned();
        }
        names
            .iter()
            .map(|n| {
                if shipped[m.game].contains(*n) {
                    format!("`{n}`")
                } else {
                    format!("`{n}` (**not shipped**)")
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    println!(
        "# `.spt` foliage census\n\n**Generated** by \
         `crates/spt/examples/spt_billboard_census.rs --foliage`; do not edit.\n"
    );
    println!(
        "Every `.spt` model the three base masters' `TREE` records name, per game: {}. A \
         texture\nname counts as shipped if a file of that name, in any folder and with any \
         extension, is in\nthe texture archives the tool opens for the model's game.\n",
        models.len()
    );

    // Leaf texture regions.
    let close = |a: [f32; 4], b: [f32; 4]| (0..4).all(|i| (a[i] - b[i]).abs() < 2e-3);
    let (mut same, mut different) = ([0usize; 2], [0usize; 2]);
    let mut samples: Vec<Aspects> = Vec::new();
    let mut unpaired = Vec::new();
    for (index, m) in models.iter().enumerate() {
        if m.leaf_quads.is_empty() {
            continue;
        }
        if m.leaf_quads.len() != m.leaf_maps.len() {
            die(format!("{}: quad and leaf-map counts differ", label(m)));
        }
        for i in 0..m.leaf_quads.len() {
            for j in i + 1..m.leaf_quads.len() {
                let row = if m.leaf_maps[i].0 == m.leaf_maps[j].0 {
                    &mut same
                } else {
                    &mut different
                };
                row[0] += usize::from(close(m.leaf_quads[i], m.leaf_quads[j]));
                row[1] += 1;
            }
        }
        for (q, (_, card)) in m.leaf_quads.iter().zip(&m.leaf_maps) {
            let (u, v) = (q[2] - q[0], q[3] - q[1]);
            match m.atlas {
                Some((w, h)) if u > 0.0 && v > 0.0 && card[0] > 0.0 && card[1] > 0.0 => {
                    let pixels = (u * w as f32) / (v * h as f32);
                    samples.push(Aspects {
                        model: index,
                        card: card[0] / card[1],
                        pixels,
                        coordinates: u / v,
                    });
                }
                _ => unpaired.push(label(m)),
            }
        }
    }
    let agrees = |card: f32, quad: f32, tolerance: f32| (card / quad - 1.0).abs() <= tolerance;
    println!(
        "## Leaf texture regions\n\nModels with leaf quads (10002): {} of {}. Every one has \
         one quad per leaf map. Quads whose\naspect could not be compared (no `ICON`, or a \
         zero side): {}.\n\n| Leaf-map pairs in one definition | Share one quad |\n|---|---:|\n\
         | naming the same texture | {} of {} |\n| naming different textures | {} of {} |\n",
        models.iter().filter(|m| !m.leaf_quads.is_empty()).count(),
        models.len(),
        unpaired.len(),
        same[0],
        same[1],
        different[0],
        different[1],
    );
    let n = samples.len();
    println!(
        "Leaf card width ÷ height (4005, first ÷ second) against the quad's width ÷ height. \
         \"In\ntexture pixels\" scales the quad by the size of the record's `ICON` texture. \
         The mismatched row\npairs each card with every other leaf map's quad in pixels, and \
         shows the share as a count\nout of {n}.\n\n| Quad measured | {} |\n|---|---:|---:|---:|",
        ASPECT_TOLERANCES
            .map(|t| format!("Within {:.0} %", t * 100.0))
            .join(" | ")
    );
    let counts = |quad: fn(&Aspects) -> f32| {
        ASPECT_TOLERANCES
            .map(|t| {
                samples
                    .iter()
                    .filter(|s| agrees(s.card, quad(s), t))
                    .count()
                    .to_string()
            })
            .join(" | ")
    };
    println!("| in `ICON` texture pixels | {} |", counts(|s| s.pixels));
    println!(
        "| in texture coordinates only | {} |",
        counts(|s| s.coordinates)
    );
    let mismatched = ASPECT_TOLERANCES.map(|t| {
        let mut hits = 0usize;
        for (a, x) in samples.iter().enumerate() {
            for (b, y) in samples.iter().enumerate() {
                hits += usize::from(a != b && agrees(x.card, y.pixels, t));
            }
        }
        format!("{:.0}", hits as f32 / n.saturating_sub(1).max(1) as f32)
    });
    println!("| mismatched | {} |\n", mismatched.join(" | "));
    println!(
        "Models with a leaf map more than {:.0} % off in pixels (card ÷ quad):\n",
        ASPECT_TOLERANCES[0] * 100.0
    );
    let mut misses: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    for s in samples
        .iter()
        .filter(|s| !agrees(s.card, s.pixels, ASPECT_TOLERANCES[0]))
    {
        misses
            .entry(s.model)
            .or_default()
            .push(format!("{:.2}", s.card / s.pixels));
    }
    for (index, ratios) in &misses {
        println!("- {}: {}", label(&models[*index]), ratios.join(", "));
    }
    let unit = [0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0];
    let unit_quads = models
        .iter()
        .filter(|m| m.composite_quad.iter().all(|v| unit.contains(&v.abs())))
        .count();
    let named: Vec<&Foliage> = models
        .iter()
        .filter(|m| !m.composite_name.is_empty())
        .collect();
    println!(
        "\nComposite-map block: the quad 20005 has only 0 and 1 as values in {unit_quads} of {} \
         models, so it picks\nout no region. A composite texture name (20002) is set in {}; it \
         equals the `ICON` name in {}.",
        models.len(),
        named.len(),
        named
            .iter()
            .filter(
                |m| m.icon.as_deref().map(file_stem).as_deref() == Some(m.composite_name.as_str())
            )
            .count()
    );

    // How often a definition's own texture names are files the games ship.
    let tally = |names: &dyn Fn(&Foliage) -> Vec<&String>| {
        let all: BTreeSet<(usize, &String)> = models
            .iter()
            .flat_map(|m| names(m).into_iter().map(|n| (m.game, n)))
            .collect();
        let found = all.iter().filter(|(g, n)| shipped[*g].contains(*n)).count();
        format!("{found} of {}", all.len())
    };
    println!(
        "\n## Texture names in the definitions\n\nDistinct (game, file name) pairs that are \
         shipped. Read \"not shipped\" below beside these rates.\n\n| Names from | Shipped |\n\
         |---|---:|\n| trunk and branch (2000) | {} |\n| leaf maps (4003) | {} |\n| frond maps (14002) | {} |\n| record `ICON` | \
         {} |",
        tally(&|m| vec![&m.bark]),
        tally(&|m| m.leaf_maps.iter().map(|l| &l.0).collect()),
        tally(&|m| m.frond_maps.iter().collect()),
        {
            let icons = models.iter().filter(|m| m.icon.is_some()).count();
            format!("{icons} of {icons} (the tool stops on a missing one)")
        }
    );

    let missing_bark: Vec<String> = models
        .iter()
        .filter(|m| !shipped[m.game].contains(&m.bark))
        .map(|m| format!("{} (`{}`)", label(m), m.bark))
        .collect();
    println!(
        "\nModels whose trunk and branch texture name is not shipped ({}): {}.",
        missing_bark.len(),
        if missing_bark.is_empty() {
            "none".to_owned()
        } else {
            missing_bark.join(", ")
        }
    );

    // Fronds.
    let enabled: Vec<&Foliage> = models.iter().filter(|m| m.fronds_enabled).collect();
    let frond_names: BTreeSet<&String> = models.iter().flat_map(|m| &m.frond_maps).collect();
    println!(
        "\n## Fronds\n\nModels with 13007 non-zero (the lead: fronds enabled): {}. Frond \
         texture quads (10004) across all\nmodels: {}. Distinct frond map names (14002): {}.\n\n\
         | Model with 13007 non-zero | Frond map textures | Leaf map textures |\n|---|---|---|",
        enabled.len(),
        models.iter().map(|m| m.frond_quads).sum::<usize>(),
        frond_names.len()
    );
    for m in &enabled {
        println!(
            "| {} | {} | {} |",
            label(m),
            textures(m, &mut m.frond_maps.iter()),
            textures(m, &mut m.leaf_maps.iter().map(|l| &l.0))
        );
    }

    // Leafless definitions and records without an ICON.
    println!(
        "\n## Records without an `ICON`, and models without leaf quads\n\nThe leaf \
         frequency is 6012 of the block before the last (see `Check::LeafSlot` in the\ntag \
         census); its name is a lead.\n\n| Model | `TREE` records | `ICON` | Leaf frequency | \
         Leaf quads | Leaf map textures |\n|---|---|---|---:|---:|---|"
    );
    for m in models
        .iter()
        .filter(|m| m.icon.is_none() || m.leaf_quads.is_empty())
    {
        println!(
            "| {} | {} | {} | {} | {} | {} |",
            label(m),
            m.editor_ids.join(", "),
            m.icon.as_deref().unwrap_or("**none**"),
            m.leaf_frequency,
            m.leaf_quads.len(),
            textures(m, &mut m.leaf_maps.iter().map(|l| &l.0))
        );
    }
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
    if std::env::args().any(|a| a == "--foliage") {
        print_foliage(&root);
        return;
    }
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
