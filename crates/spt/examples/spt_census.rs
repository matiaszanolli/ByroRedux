//! `spt_census` — walk every `.spt` of a corpus and print one of two Markdown
//! reports.
//!
//! The tag census tests the tag-name leads against the archives given, and is
//! checked in as `crates/spt/docs/tag-census.md`:
//!
//! ```text
//! G="/mnt/data/SteamLibrary/steamapps/common"
//! cargo run --release -p byroredux-spt --features recon --example spt_census -- \
//!     "$G/Fallout New Vegas/Data/Fallout - Meshes.bsa" \
//!     "$G/Fallout 3 goty/Data/Fallout - Meshes.bsa" \
//!     "$G/Oblivion/Data/Oblivion - Meshes.bsa" \
//!     "$G/Oblivion/Data/DLCShiveringIsles - Meshes.bsa" > crates/spt/docs/tag-census.md
//! ```
//!
//! The coverage report gives the parameter states of every file's tags
//! (TREE-DEC-005, -012) and every variant's outcome (TREE-DEC-008), over the
//! three base masters and their archives (`recon::games`;
//! `BYROREDUX_STEAM_COMMON` overrides the install root). It is checked in as
//! `crates/spt/docs/coverage.md`:
//!
//! ```text
//! cargo run --release -p byroredux-spt --features recon --example spt_census -- \
//!     --coverage > crates/spt/docs/coverage.md
//! ```
//!
//! It counts held-out variants without naming them; `--name-held-out` names
//! them. Read that output only to report it: using one held-out model's result
//! to change the generator moves its group to the tuning set (TREE-VER-013).
//!
//! Exits non-zero if an input cannot be read or any file fails to walk, so a
//! partial corpus is never published as a whole one.

use byroredux_bsa::BsaArchive;
use byroredux_spt::generate::LeafShape;
use byroredux_spt::recon::census::Census;
use byroredux_spt::recon::coverage::Coverage;
use byroredux_spt::recon::games::{GAMES, Game, steam_root};
use byroredux_spt::recon::variants::{self, Record, Row};
use std::path::Path;

fn die(message: String) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn open(path: &str) -> BsaArchive {
    BsaArchive::open(path).unwrap_or_else(|e| die(format!("cannot open {path}: {e}")))
}

fn extract(archive: &BsaArchive, name: &str) -> Vec<u8> {
    archive
        .extract(name)
        .unwrap_or_else(|e| die(format!("cannot extract {name}: {e}")))
}

/// The game directory and archive name, without the local install root.
fn archive_label(path: &str) -> String {
    let tail: Vec<_> = Path::new(path).iter().rev().take(3).collect();
    tail.into_iter()
        .rev()
        .collect::<std::path::PathBuf>()
        .display()
        .to_string()
}

/// Call `file` with every `.spt` of one archive, in name order. Returns how
/// many there are.
fn walk_archive(path: &str, mut file: impl FnMut(&str, &[u8])) -> usize {
    let archive = open(path);
    let mut names: Vec<String> = archive
        .list_files()
        .into_iter()
        .filter(|f| f.to_ascii_lowercase().ends_with(".spt"))
        .map(str::to_string)
        .collect();
    names.sort();
    let label = archive_label(path);
    for name in &names {
        file(&format!("{label}: {name}"), &extract(&archive, name));
    }
    names.len()
}

/// Every variant of every `.spt` `TREE` record of one game's base master.
fn game_variants(root: &str, game: &Game) -> Vec<Row> {
    let master = format!("{root}/{}", game.master);
    let bytes =
        std::fs::read(&master).unwrap_or_else(|e| die(format!("cannot read {master}: {e}")));
    let parsed =
        byroredux_plugin::esm::parse_esm(&bytes).unwrap_or_else(|e| die(format!("{master}: {e}")));
    let open_all = |paths: &[&str]| -> Vec<BsaArchive> {
        paths.iter().map(|a| open(&format!("{root}/{a}"))).collect()
    };
    let (meshes, textures) = (open_all(game.meshes), open_all(game.textures));
    let exists = |path: &str| {
        let path = format!("textures\\{}", path.to_ascii_lowercase());
        textures.iter().any(|a| a.contains(&path))
    };
    let split = variants::approved_split();

    let mut records: Vec<_> = parsed
        .trees
        .values()
        .filter(|t| t.has_speedtree_binary())
        .collect();
    records.sort_by(|a, b| (&a.editor_id, a.form_id).cmp(&(&b.editor_id, b.form_id)));
    let mut rows = Vec::new();
    for tree in records {
        let file = tree.model_path.rsplit(['\\', '/']).next().unwrap_or("");
        let model = file.to_ascii_lowercase();
        let model = model.trim_end_matches(".spt").to_owned();
        let name = format!("trees\\{model}.spt");
        let definition = meshes
            .iter()
            .find(|a| a.contains(&name))
            .map(|a| extract(a, &name))
            .unwrap_or_else(|| die(format!("{name}: not in the mesh archives")));
        let set = *split
            .get(model.as_str())
            .unwrap_or_else(|| die(format!("{}: {model}: not in the species split", game.label)));
        let record = Record {
            editor_id: tree.editor_id.clone(),
            model,
            icon: tree.leaf_texture.trim_start_matches(['\\', '/']).to_owned(),
            seeds: tree.seeds.clone(),
            leaf: tree.tree_data.map(|data| LeafShape {
                curvature: data.leaf_curvature,
                min_angle: data.min_leaf_angle,
                max_angle: data.max_leaf_angle,
            }),
        };
        rows.extend(variants::variants(
            game.label,
            set,
            &record,
            &definition,
            &exists,
        ));
    }
    rows
}

fn header(title: &str, source: &str, corpus: &[(String, usize)]) {
    println!("# SpeedTree `.spt` {title}\n");
    println!(
        "**Generated** by `crates/spt/examples/spt_census.rs`; do not edit. The command is in\n\
         that file's header. Method and provenance: `crates/spt/src/recon/{source}.rs`.\n"
    );
    println!("## Corpus\n\n| Archive | `.spt` files |\n|---|---:|");
    for (label, n) in corpus {
        println!("| `{label}` | {n} |");
    }
    println!();
}

/// The tag census over the archives given. False if it is not whole.
fn census(archives: &[String]) -> bool {
    let mut census = Census::default();
    let corpus: Vec<_> = archives
        .iter()
        .map(|path| {
            let n = walk_archive(path, |name, bytes| census.add(name, bytes));
            (archive_label(path), n)
        })
        .collect();
    header("tag census", "census", &corpus);
    print!("{}", census.render());
    census.failures.is_empty() && census.walked() > 0
}

/// The coverage report. False if any file fails to walk.
fn coverage(name_held_out: bool) -> bool {
    let root = steam_root();
    let mut coverage = Coverage::default();
    let mut corpus = Vec::new();
    for game in &GAMES {
        for archive in game.meshes {
            let path = format!("{root}/{archive}");
            let n = walk_archive(&path, |name, bytes| coverage.add(game.label, name, bytes));
            corpus.push((archive_label(&path), n));
        }
    }
    let rows: Vec<Row> = GAMES.iter().flat_map(|g| game_variants(&root, g)).collect();
    header("coverage", "coverage", &corpus);
    print!("{}", coverage.render());
    println!();
    print!(
        "{}",
        variants::render(&rows, &GAMES.map(|g| g.label), name_held_out)
    );
    coverage.complete()
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let whole = match args.first().map(String::as_str) {
        Some("--coverage") => match &args[1..] {
            [] => coverage(false),
            [flag] if flag == "--name-held-out" => coverage(true),
            _ => die("--coverage takes only --name-held-out".to_owned()),
        },
        Some(first) if !first.starts_with("--") => census(&args),
        _ => die("usage: spt_census <meshes.bsa>... | --coverage [--name-held-out]".to_owned()),
    };
    if !whole {
        std::process::exit(1);
    }
}
