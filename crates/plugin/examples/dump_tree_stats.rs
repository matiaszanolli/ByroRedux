//! `TREE` record and placement census (`TREE-` PRD, Phase 0).
//!
//! Prints the Markdown report checked in as
//! `crates/spt/docs/tree-record-census.md`:
//!
//! ```bash
//! cargo run -p byroredux-plugin --release --example dump_tree_stats \
//!     > crates/spt/docs/tree-record-census.md
//! ```
//!
//! For the three `.spt` games it reads each base master and its mesh
//! archives: which size fields the records carry (the signal behind
//! `compute_billboard_size`'s precedence in `crates/spt/src/import/mod.rs`),
//! how `SNAM` and `CNAM` relate to the definitions, and where trees are
//! placed most densely. For the later games it reads only the `TREE` group,
//! to show what their `MODL` names.
//!
//! `BYROREDUX_STEAM_COMMON` overrides the install root. Exits non-zero when
//! a master, archive or definition cannot be read, so a partial census is
//! never published as a whole one.

use byroredux_bsa::BsaArchive;
use byroredux_plugin::esm;
use byroredux_plugin::esm::cell::CellData;
use byroredux_plugin::esm::reader::EsmReader;
use byroredux_plugin::esm::records::tree::{TreeData, TreeRecord};
use byroredux_spt::walk;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;

/// World units per exterior cell side, on all three `.spt` games.
const CELL_UNITS: f32 = 4096.0;
/// Window half-widths in cells: the cell's neighbourhood, and the default
/// full-detail radius (TREE-LOD-006).
const WINDOW_RADII: [i32; 2] = [1, 12];
/// Radii, in world units, of the circles tree counts are reported for: the
/// candidates for the full-tree distance, and beyond.
const DENSITY_RADII: [f32; 4] = [2048.0, 4096.0, 8192.0, 16384.0];
/// A test placement needs no other `.spt` tree this close, so that walking
/// into it tests one tree.
const FIXTURE_CLEARANCE: f32 = 600.0;
/// The `.spt` tag the census reads as a definition's main seed.
const SEED_TAG: u32 = 2005;
/// xEdit's default Shadow Radius (-842150464), which some Oblivion records hold.
const CNAM_FILL: u32 = 0xCDCD_CDC0;

struct SptGame {
    label: &'static str,
    master: &'static str,
    meshes: &'static [&'static str],
    /// The worldspace the game is played in; the others include developer
    /// test spaces, which must not be picked as benchmark fixtures unseen.
    main_world: &'static str,
    /// (what the placement tests, `TREE` editor ID) for acceptance
    /// scenario 4.
    fixtures: &'static [(&'static str, &'static str)],
}

const SPT_GAMES: [SptGame; 3] = [
    SptGame {
        label: "Oblivion",
        master: "Oblivion/Data/Oblivion.esm",
        meshes: &[
            "Oblivion/Data/Oblivion - Meshes.bsa",
            "Oblivion/Data/DLCShiveringIsles - Meshes.bsa",
        ],
        main_world: "tamriel",
        fixtures: &[
            ("trunk, generated collider", "TreeWhitePineForest"),
            ("trunk, override collider", "TreeCottonwoodSU"),
            ("shrub", "ShrubBoxwood"),
        ],
    },
    SptGame {
        label: "Fallout 3",
        master: "Fallout 3 goty/Data/Fallout3.esm",
        meshes: &["Fallout 3 goty/Data/Fallout - Meshes.bsa"],
        main_world: "wasteland",
        fixtures: &[
            ("trunk, generated collider", "OasisElm01"),
            ("shrub", "WastelandShrub01"),
        ],
    },
    SptGame {
        label: "Fallout: New Vegas",
        master: "Fallout New Vegas/Data/FalloutNV.esm",
        meshes: &["Fallout New Vegas/Data/Fallout - Meshes.bsa"],
        main_world: "wastelandnv",
        fixtures: &[
            ("trunk, generated collider", "WhiteOak01"),
            ("shrub", "WastelandShrub01"),
        ],
    },
];

const LATER_GAMES: [(&str, &str); 4] = [
    ("Skyrim SE", "Skyrim Special Edition/Data/Skyrim.esm"),
    ("Fallout 4", "Fallout 4/Data/Fallout4.esm"),
    ("Fallout 76", "Fallout76/Data/SeventySix.esm"),
    ("Starfield", "Starfield/Data/Starfield.esm"),
];

fn die(message: String) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn read(root: &str, relative: &str) -> Vec<u8> {
    let path = format!("{root}/{relative}");
    std::fs::read(&path).unwrap_or_else(|e| die(format!("cannot read {path}: {e}")))
}

/// The definition's main-seed lead, from the first archive holding it.
fn definition_seed(archives: &[BsaArchive], model: &str) -> i32 {
    let name = model.trim_start_matches(['\\', '/']);
    let path = format!("trees\\{}", name.to_ascii_lowercase());
    let bytes = archives
        .iter()
        .find_map(|a| a.contains(&path).then(|| a.extract(&path).ok()).flatten())
        .unwrap_or_else(|| die(format!("no archive holds {path}")));
    let items = walk(&bytes)
        .complete()
        .unwrap_or_else(|e| die(format!("{path}: {e:?}")));
    items
        .iter()
        .find(|i| i.tag == SEED_TAG)
        .and_then(|i| i.payload.first_chunk::<4>())
        .map(|b| i32::from_le_bytes(*b))
        .unwrap_or_else(|| die(format!("{path}: no tag {SEED_TAG}")))
}

fn record_report(o: &mut String, trees: &[&TreeRecord], archives: &[BsaArchive]) {
    let count = |f: fn(&TreeRecord) -> bool| trees.iter().filter(|t| f(t)).count();
    let models: BTreeSet<String> = trees
        .iter()
        .map(|t| t.model_path.to_ascii_lowercase())
        .collect();
    let _ = writeln!(
        o,
        "### Records\n\n- `TREE` records: {}; naming a `.spt`: {}; distinct models: {}",
        trees.len(),
        count(TreeRecord::has_speedtree_binary),
        models.len()
    );
    let _ = writeln!(
        o,
        "- Size fields present: `MODB` {}, `OBND` {}, `BNAM` {}",
        count(|t| t.bound_radius > 0.0),
        count(|t| t.bounds.is_some()),
        count(|t| t.billboard_size.is_some())
    );
    let bare: Vec<&str> = trees
        .iter()
        .filter(|t| t.leaf_texture.is_empty())
        .map(|t| t.editor_id.as_str())
        .collect();
    let _ = writeln!(o, "- No `ICON` ({}): {}", bare.len(), bare.join(", "));

    // SNAM against the definition's seed.
    let mut lengths = BTreeMap::new();
    let (mut contains, mut lacks, mut none, mut pairs) = (0, 0, 0, 0);
    let mut outside = Vec::new();
    for tree in trees {
        *lengths.entry(tree.seeds.len()).or_insert(0) += 1;
        pairs += tree.seeds.iter().collect::<BTreeSet<_>>().len();
        let seed = definition_seed(archives, &tree.model_path);
        if tree.seeds.is_empty() {
            none += 1;
        } else if tree.seeds.contains(&(seed as u32)) {
            contains += 1;
        } else {
            lacks += 1;
            outside.push(tree.editor_id.as_str());
        }
    }
    let _ = writeln!(
        o,
        "- `SNAM` values per record (count of values: records): {lengths:?}; \
         distinct record–value pairs: {pairs}"
    );
    let _ = writeln!(
        o,
        "- Definition tag {SEED_TAG} against the record's `SNAM`: listed {contains}, \
         not listed {lacks}, no `SNAM` {none}"
    );
    if !outside.is_empty() {
        let _ = writeln!(o, "  - Not listed: {}", outside.join(", "));
    }

    // CNAM, in the layout's order. `None` marks the one integer field.
    type Float = fn(&TreeData) -> f32;
    const FIELDS: [(&str, Option<Float>); 8] = [
        ("Leaf Curvature", Some(|d| d.leaf_curvature)),
        ("Minimum Leaf Angle", Some(|d| d.min_leaf_angle)),
        ("Maximum Leaf Angle", Some(|d| d.max_leaf_angle)),
        ("Branch Dimming Value", Some(|d| d.branch_dimming)),
        ("Leaf Dimming Value", Some(|d| d.leaf_dimming)),
        ("Shadow Radius (integer)", None),
        ("Rock Speed", Some(|d| d.rock_speed)),
        ("Rustle Speed", Some(|d| d.rustle_speed)),
    ];
    let full: Vec<TreeData> = trees.iter().filter_map(|t| t.tree_data).collect();
    let _ = writeln!(
        o,
        "- `CNAM` of 8 words: {} of {}\n\n| `CNAM` word (UESP order) | Values |\n|---|---|",
        full.len(),
        trees.len()
    );
    for (name, float) in FIELDS {
        let text = if let Some(float) = float {
            let all: Vec<f32> = full.iter().map(float).collect();
            format!(
                "{} to {}",
                all.iter().copied().fold(f32::INFINITY, f32::min),
                all.iter().copied().fold(f32::NEG_INFINITY, f32::max)
            )
        } else {
            // A shadow radius in world units; anything past this bound is
            // listed by value rather than folded into the range.
            const PLAUSIBLE: u32 = 10_000;
            let words: Vec<u32> = full.iter().map(|d| d.shadow_radius as u32).collect();
            let zero = words.iter().filter(|w| **w == 0).count();
            let fill = words.iter().filter(|w| **w == CNAM_FILL).count();
            let usual: Vec<u32> = words
                .iter()
                .copied()
                .filter(|w| (1..=PLAUSIBLE).contains(w))
                .collect();
            let other: BTreeSet<u32> = words
                .iter()
                .copied()
                .filter(|w| *w > PLAUSIBLE && *w != CNAM_FILL)
                .collect();
            format!(
                "{} to {} in {} records; zero in {zero}; `{CNAM_FILL:#010X}` in {fill}; \
                 other values above {PLAUSIBLE}: {other:?}",
                usual.iter().min().copied().unwrap_or(0),
                usual.iter().max().copied().unwrap_or(0),
                usual.len()
            )
        };
        let _ = writeln!(o, "| {name} | {text} |");
    }
}

/// Tree references per exterior grid square of one worldspace.
type Grid = BTreeMap<(i32, i32), usize>;

/// Every `REFR` in the file whose base is a `.spt` `TREE`, whether or not
/// the cell walker keeps the cell that holds it.
fn authored_tree_references(data: &[u8], trees: &HashMap<u32, TreeRecord>) -> usize {
    let mut reader = EsmReader::new(data);
    if let Err(e) = reader.read_file_header() {
        die(format!("bad file header: {e}"));
    }
    let mut found = 0;
    while reader.is_group() {
        let group = reader
            .read_group_header()
            .unwrap_or_else(|e| die(format!("bad group header: {e}")));
        let end = reader.group_content_end(&group);
        let walked = reader.for_each_record(end, Some(b"REFR"), |_, subs| {
            let base = subs
                .iter()
                .find(|s| &s.sub_type == b"NAME")
                .and_then(|s| s.data.first_chunk::<4>())
                .map(|b| u32::from_le_bytes(*b));
            if base.is_some_and(|b| trees.get(&b).is_some_and(TreeRecord::has_speedtree_binary)) {
                found += 1;
            }
        });
        if let Err(e) = walked {
            die(format!("REFR walk: {e}"));
        }
    }
    found
}

fn placement_report(
    o: &mut String,
    index: &esm::cell::EsmCellIndex,
    trees: &HashMap<u32, TreeRecord>,
    main_world: &str,
    authored: usize,
) {
    let is_spt = |base: u32| {
        trees
            .get(&base)
            .is_some_and(TreeRecord::has_speedtree_binary)
    };
    let tree_refs = |cell: &CellData| {
        cell.references
            .iter()
            .filter(|r| is_spt(r.base_form_id))
            .count()
    };
    let mut total = 0;

    let mut interiors: Vec<(usize, &str)> = Vec::new();
    for (name, cell) in &index.cells {
        let n = tree_refs(cell);
        total += n;
        if n > 0 {
            interiors.push((n, name));
        }
    }
    interiors.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));

    // Persistent exterior references are binned by position. `inside` checks
    // that binning against the streamed cells, whose grid is authored.
    let mut worlds: BTreeMap<&str, Grid> = BTreeMap::new();
    let square = |p: [f32; 3]| {
        (
            (p[0] / CELL_UNITS).floor() as i32,
            (p[1] / CELL_UNITS).floor() as i32,
        )
    };
    let (mut inside, mut streamed) = (0usize, 0usize);
    for (world, cells) in &index.exterior_cells {
        for (grid, cell) in cells {
            for r in cell.references.iter().filter(|r| is_spt(r.base_form_id)) {
                streamed += 1;
                inside += usize::from(square(r.position) == *grid);
                total += 1;
                *worlds.entry(world).or_default().entry(*grid).or_default() += 1;
            }
        }
    }
    let mut persistent = 0usize;
    for (world, cell) in &index.worldspace_persistent_cells {
        for r in cell.references.iter().filter(|r| is_spt(r.base_form_id)) {
            persistent += 1;
            total += 1;
            *worlds
                .entry(world)
                .or_default()
                .entry(square(r.position))
                .or_default() += 1;
        }
    }

    let _ = writeln!(
        o,
        "\n### Placements\n\n- Direct references to `.spt` bases: {total} \
         (interior {}, streamed exterior {streamed}, worldspace-persistent {persistent})",
        total - streamed - persistent
    );
    let _ = writeln!(
        o,
        "- `REFR` records naming a `.spt` base anywhere in the file: {authored}; in cells \
         the cell walker does not keep: {}",
        authored.saturating_sub(total)
    );
    let _ = writeln!(
        o,
        "- Streamed exterior references whose position falls in their own cell: \
         {inside} of {streamed}"
    );
    let _ = writeln!(
        o,
        "\n| Densest | Worldspace or cell | Centre | Tree references |"
    );
    let _ = writeln!(o, "|---|---|---|---:|");
    if let Some((n, name)) = interiors.first() {
        let _ = writeln!(o, "| interior cell | `{name}` | — | {n} |");
    }
    // Radius 0 is the single cell. Each size is reported for the main
    // worldspace, and again across all of them when another one is denser.
    for radius in std::iter::once(0).chain(WINDOW_RADII) {
        let side = 2 * radius + 1;
        let main = densest(worlds.iter().filter(|(w, _)| **w == main_world), radius);
        let any = densest(worlds.iter(), radius);
        for (best, scope) in [(main, "main world"), (any, "any world")] {
            if let Some((n, world, (x, y))) = best
                && (scope == "main world" || main.is_none_or(|m| n > m.0))
            {
                let _ = writeln!(
                    o,
                    "| exterior {side}×{side} cells, {scope} | `{world}` | {x},{y} | {n} |"
                );
            }
        }
    }
}

/// The densest square window of half-width `radius`, as (references,
/// worldspace, centre). Ties keep the first in (worldspace, grid) order.
fn densest<'a>(
    worlds: impl Iterator<Item = (&'a &'a str, &'a Grid)>,
    radius: i32,
) -> Option<(usize, &'a str, (i32, i32))> {
    let mut best: Option<(usize, &str, (i32, i32))> = None;
    for (&world, grid) in worlds {
        for &(x, y) in grid.keys() {
            let n: usize = (x - radius..=x + radius)
                .map(|i| {
                    grid.range((i, y - radius)..=(i, y + radius))
                        .map(|(_, n)| *n)
                        .sum::<usize>()
                })
                .sum();
            if best.is_none_or(|b| n > b.0) {
                best = Some((n, world, (x, y)));
            }
        }
    }
    best
}

/// What a tree budget has to carry at the densest places of the main
/// worldspace: how many trees lie within a distance, and how many distinct
/// shapes the default full-detail window can ask for. Persistent and streamed
/// exterior references are counted.
fn density_report(
    o: &mut String,
    index: &esm::cell::EsmCellIndex,
    trees: &HashMap<u32, TreeRecord>,
    game: &SptGame,
) {
    let cells = index
        .exterior_cells
        .get(game.main_world)
        .unwrap_or_else(|| die(format!("{}: no worldspace {}", game.label, game.main_world)));
    // (grid square, x, y, base) per tree reference.
    let placed: Vec<((i32, i32), f32, f32, u32)> = cells
        .values()
        .chain(index.worldspace_persistent_cells.get(game.main_world))
        .flat_map(|c| &c.references)
        .filter(|r| {
            trees
                .get(&r.base_form_id)
                .is_some_and(TreeRecord::has_speedtree_binary)
        })
        .map(|r| {
            let [x, y, _] = r.position;
            let square = (
                (x / CELL_UNITS).floor() as i32,
                (y / CELL_UNITS).floor() as i32,
            );
            (square, x, y, r.base_form_id)
        })
        .collect();
    let mut bins: BTreeMap<(i32, i32), Vec<(f32, f32)>> = BTreeMap::new();
    for &(square, x, y, _) in &placed {
        bins.entry(square).or_default().push((x, y));
    }
    let _ = writeln!(
        o,
        "\n### Density in the main world\n\nThe most trees whose ground position lies within \
         a distance of one point, over the centres of\nevery cell that holds a tree (a lower \
         bound on the true maximum). One cell is 4096 units.\n\n| Distance (units) | Most trees \
         |\n|---:|---:|"
    );
    for radius in DENSITY_RADII {
        let reach = (radius / CELL_UNITS).ceil() as i32;
        let most = bins
            .keys()
            .map(|&(cx, cy)| {
                let centre = (
                    (cx as f32 + 0.5) * CELL_UNITS,
                    (cy as f32 + 0.5) * CELL_UNITS,
                );
                (cx - reach..=cx + reach)
                    .flat_map(|i| bins.range((i, cy - reach)..=(i, cy + reach)))
                    .flat_map(|(_, points)| points)
                    .filter(|(x, y)| (x - centre.0).hypot(y - centre.1) <= radius)
                    .count()
            })
            .max()
            .unwrap_or(0);
        let _ = writeln!(o, "| {radius:.0} | {most} |");
    }
    let radius = WINDOW_RADII[1];
    let side = 2 * radius + 1;
    let window = |(cx, cy): (i32, i32)| {
        move |&&((x, y), ..): &&((i32, i32), f32, f32, u32)| {
            (x - cx).abs() <= radius && (y - cy).abs() <= radius
        }
    };
    // Records present, and the record-and-seed pairs they author: a record
    // with no `SNAM` counts once.
    let shapes = |centre: (i32, i32)| {
        let bases: BTreeSet<u32> = placed.iter().filter(window(centre)).map(|p| p.3).collect();
        let pairs: usize = bases
            .iter()
            .map(|b| trees[b].seeds.iter().collect::<BTreeSet<_>>().len().max(1))
            .sum();
        (
            placed.iter().filter(window(centre)).count(),
            bases.len(),
            pairs,
        )
    };
    let centres: Vec<(i32, i32)> = bins.keys().copied().collect();
    let all: Vec<(usize, usize, usize)> = centres.iter().map(|&c| shapes(c)).collect();
    let densest = all.iter().max_by_key(|s| s.0).copied().unwrap_or_default();
    let varied = all.iter().max_by_key(|s| s.2).copied().unwrap_or_default();
    let _ = writeln!(
        o,
        "\n| {side}×{side}-cell window | Trees | `TREE` records | Record–seed pairs (`SNAM` \
         values; a record with none counts once) |\n|---|---:|---:|---:|\n| most trees | {} | \
         {} | {} |\n| most record–seed pairs | {} | {} | {} |",
        densest.0, densest.1, densest.2, varied.0, varied.1, varied.2
    );
}

/// One named placement per fixture, by a fixed rule: a streamed reference in
/// the main worldspace with no enable parent and no other `.spt` tree within
/// [`FIXTURE_CLEARANCE`]; of those, the scale nearest 1, then the lowest
/// FormID. Other objects near the tree are not looked at.
fn fixture_report(
    o: &mut String,
    index: &esm::cell::EsmCellIndex,
    trees: &HashMap<u32, TreeRecord>,
    game: &SptGame,
) {
    let is_spt = |base: u32| {
        trees
            .get(&base)
            .is_some_and(TreeRecord::has_speedtree_binary)
    };
    let cells = index
        .exterior_cells
        .get(game.main_world)
        .unwrap_or_else(|| die(format!("{}: no worldspace {}", game.label, game.main_world)));
    let persistent = index.worldspace_persistent_cells.get(game.main_world);
    let positions: Vec<(u32, [f32; 3])> = cells
        .values()
        .chain(persistent)
        .flat_map(|c| &c.references)
        .filter(|r| is_spt(r.base_form_id))
        .map(|r| (r.form_id, r.position))
        .collect();
    let clear = |id: u32, p: [f32; 3]| {
        positions
            .iter()
            .all(|&(other, q)| other == id || (p[0] - q[0]).hypot(p[1] - q[1]) >= FIXTURE_CLEARANCE)
    };
    let mut per_model: BTreeMap<u32, usize> = BTreeMap::new();
    for r in cells.values().chain(persistent).flat_map(|c| &c.references) {
        if is_spt(r.base_form_id) {
            *per_model.entry(r.base_form_id).or_default() += 1;
        }
    }
    let mut most: Vec<(usize, &str)> = per_model
        .iter()
        .map(|(base, n)| (*n, trees[base].editor_id.as_str()))
        .collect();
    most.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    let _ = writeln!(
        o,
        "\n### Most placed in the main world\n\n`TREE` records with a placement there: {}. \
         The ten most placed:\n\n| `TREE` | Placements |\n|---|---:|",
        most.len()
    );
    for (n, editor_id) in most.iter().take(10) {
        let _ = writeln!(o, "| {editor_id} | {n} |");
    }
    let _ = writeln!(
        o,
        "\n### Test placements\n\n| Tests | `TREE` | Main-world candidates | `REFR` | Cell | Position | Scale |\n\
         |---|---|---:|---|---|---|---:|"
    );
    for &(role, editor_id) in game.fixtures {
        let base = trees
            .values()
            .find(|t| t.editor_id == editor_id)
            .unwrap_or_else(|| die(format!("{}: no TREE {editor_id}", game.label)))
            .form_id;
        let mut candidates: Vec<_> = cells
            .iter()
            .flat_map(|(grid, cell)| cell.references.iter().map(move |r| (grid, r)))
            .filter(|(_, r)| r.base_form_id == base && r.enable_parent.is_none())
            .collect();
        candidates.sort_by(|a, b| {
            (a.1.scale - 1.0)
                .abs()
                .total_cmp(&(b.1.scale - 1.0).abs())
                .then(a.1.form_id.cmp(&b.1.form_id))
        });
        let ((x, y), r) = candidates
            .iter()
            .find(|(_, r)| clear(r.form_id, r.position))
            .unwrap_or_else(|| {
                die(format!(
                    "{}: none of {} main-world placements of {editor_id} is clear",
                    game.label,
                    candidates.len()
                ))
            });
        let [px, py, pz] = r.position;
        let _ = writeln!(
            o,
            "| {role} | {editor_id} | {} | `{:08X}` | {x},{y} | {px:.0}, {py:.0}, {pz:.0} | \
             {:.2} |",
            candidates.len(),
            r.form_id,
            r.scale
        );
    }
}

/// Count `TREE.MODL` extensions, reading no other group.
fn model_extensions(data: &[u8]) -> (usize, BTreeMap<String, usize>) {
    let mut reader = EsmReader::new(data);
    if let Err(e) = reader.read_file_header() {
        die(format!("bad file header: {e}"));
    }
    let (mut records, mut extensions) = (0, BTreeMap::new());
    while reader.is_group() {
        let group = reader
            .read_group_header()
            .unwrap_or_else(|e| die(format!("bad group header: {e}")));
        if &group.label != b"TREE" {
            reader.skip_group(&group);
            continue;
        }
        let end = reader.group_content_end(&group);
        let walked = reader.for_each_record(end, Some(b"TREE"), |_, subs| {
            records += 1;
            let extension = subs
                .iter()
                .find(|s| &s.sub_type == b"MODL")
                .map(|s| {
                    let text = String::from_utf8_lossy(&s.data);
                    let text = text.trim_end_matches('\0');
                    text.rsplit_once('.')
                        .map_or("(no extension)".to_owned(), |(_, e)| e.to_ascii_lowercase())
                })
                .unwrap_or_else(|| "(no MODL)".to_owned());
            *extensions.entry(extension).or_insert(0) += 1;
        });
        if let Err(e) = walked {
            die(format!("TREE group: {e}"));
        }
    }
    (records, extensions)
}

fn main() {
    let root = std::env::var("BYROREDUX_STEAM_COMMON")
        .unwrap_or_else(|_| "/mnt/data/SteamLibrary/steamapps/common".to_owned());
    let mut o = String::new();
    // `fmt::Write` into a `String` cannot fail.
    let _ = writeln!(
        o,
        "# `TREE` record and placement census\n\n**Generated** by \
         `crates/plugin/examples/dump_tree_stats.rs`; do not edit. Base masters only.\n\
         Placement counts are references as authored: they include any that start disabled."
    );
    for game in &SPT_GAMES {
        let master = read(&root, game.master);
        let parsed =
            esm::parse_esm(&master).unwrap_or_else(|e| die(format!("{}: {e}", game.master)));
        let archives: Vec<BsaArchive> = game
            .meshes
            .iter()
            .map(|m| {
                BsaArchive::open(format!("{root}/{m}"))
                    .unwrap_or_else(|e| die(format!("cannot open {m}: {e}")))
            })
            .collect();
        let mut trees: Vec<&TreeRecord> = parsed.trees.values().collect();
        trees.sort_by(|a, b| a.editor_id.cmp(&b.editor_id));
        let _ = writeln!(o, "\n## {}\n", game.label);
        record_report(&mut o, &trees, &archives);
        let authored = authored_tree_references(&master, &parsed.trees);
        placement_report(
            &mut o,
            &parsed.cells,
            &parsed.trees,
            game.main_world,
            authored,
        );
        density_report(&mut o, &parsed.cells, &parsed.trees, game);
        fixture_report(&mut o, &parsed.cells, &parsed.trees, game);
    }
    let _ = writeln!(
        o,
        "\n## Later games: what `TREE.MODL` names\n\n\
         | Master | `TREE` records | `MODL` extension: records |\n|---|---:|---|"
    );
    for (label, master) in LATER_GAMES {
        let (records, extensions) = model_extensions(&read(&root, master));
        let list: Vec<String> = extensions
            .iter()
            .map(|(e, n)| format!("{e}: {n}"))
            .collect();
        let _ = writeln!(o, "| {label} | {records} | {} |", list.join(", "));
    }
    print!("{o}");
}
