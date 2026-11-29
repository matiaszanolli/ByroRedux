//! `spt_census` — walk every `.spt` in the given archives to end of file and
//! print one of two Markdown reports: the tag census, which tests the
//! tag-name leads (`crates/spt/docs/tag-census.md`), or with `--coverage`
//! the parameter states of every file's tags (TREE-DEC-005,
//! `crates/spt/docs/coverage.md`).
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
//! For the coverage report add `--coverage` before the archives and write to
//! `crates/spt/docs/coverage.md`.
//!
//! Exits non-zero if an archive cannot be read or any file fails to walk, so
//! a partial corpus is never published as a whole one.

use byroredux_bsa::BsaArchive;
use byroredux_spt::recon::census::Census;
use byroredux_spt::recon::coverage::Coverage;
use std::path::Path;

fn main() {
    let mut archives: Vec<String> = std::env::args().skip(1).collect();
    let coverage_mode = archives.first().is_some_and(|a| a == "--coverage");
    if coverage_mode {
        archives.remove(0);
    }
    if archives.is_empty() {
        eprintln!("usage: spt_census [--coverage] <meshes.bsa> [<meshes.bsa>...]");
        std::process::exit(2);
    }
    let mut census = Census::default();
    let mut coverage = Coverage::default();
    let mut corpus = Vec::new();
    for path in &archives {
        let archive = BsaArchive::open(path).unwrap_or_else(|e| {
            eprintln!("cannot open {path}: {e}");
            std::process::exit(1);
        });
        // The game directory and archive name, without the local install root.
        let label = Path::new(path)
            .iter()
            .rev()
            .take(3)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<std::path::PathBuf>()
            .display()
            .to_string();
        let mut names: Vec<String> = archive
            .list_files()
            .into_iter()
            .filter(|f| f.to_ascii_lowercase().ends_with(".spt"))
            .map(str::to_string)
            .collect();
        names.sort();
        corpus.push((label.clone(), names.len()));
        // The game directory: one game may ship several archives.
        let game = label.split(std::path::MAIN_SEPARATOR).next().unwrap_or("");
        for name in names {
            let bytes = archive.extract(&name).unwrap_or_else(|e| {
                eprintln!("cannot extract {name} from {path}: {e}");
                std::process::exit(1);
            });
            let file = format!("{label}: {name}");
            if coverage_mode {
                coverage.add(game, &file, &bytes);
            } else {
                census.add(&file, &bytes);
            }
        }
    }
    let (title, source) = if coverage_mode {
        ("parameter coverage", "coverage")
    } else {
        ("tag census", "census")
    };
    println!("# SpeedTree `.spt` {title}\n");
    println!(
        "**Generated** by `crates/spt/examples/spt_census.rs`; do not edit. The command is in\n\
         that file's header. Method and provenance: `crates/spt/src/recon/{source}.rs`.\n"
    );
    println!("## Corpus\n\n| Archive | `.spt` files |\n|---|---:|");
    for (label, n) in &corpus {
        println!("| `{label}` | {n} |");
    }
    println!();
    let whole = if coverage_mode {
        print!("{}", coverage.render());
        coverage.complete()
    } else {
        print!("{}", census.render());
        census.failures.is_empty() && census.walked() > 0
    };
    if !whole {
        std::process::exit(1);
    }
}
