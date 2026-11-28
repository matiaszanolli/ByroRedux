//! `spt_census` — walk every `.spt` in the given archives to end of file,
//! test the tag-name leads, and print the Markdown report checked in as
//! `crates/spt/docs/tag-census.md`.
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
//! Exits non-zero if an archive cannot be read or any file fails to walk, so
//! a partial corpus is never published as a whole one.

use byroredux_bsa::BsaArchive;
use byroredux_spt::recon::census::Census;
use std::path::Path;

fn main() {
    let archives: Vec<String> = std::env::args().skip(1).collect();
    if archives.is_empty() {
        eprintln!("usage: spt_census <meshes.bsa> [<meshes.bsa>...]");
        std::process::exit(2);
    }
    let mut census = Census::default();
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
        for name in names {
            let bytes = archive.extract(&name).unwrap_or_else(|e| {
                eprintln!("cannot extract {name} from {path}: {e}");
                std::process::exit(1);
            });
            census.add(&format!("{label}: {name}"), &bytes);
        }
    }
    println!("# SpeedTree `.spt` tag census\n");
    println!(
        "**Generated** by `crates/spt/examples/spt_census.rs`; do not edit. The command is in\n\
         that file's header. Method and provenance: `crates/spt/src/recon/census.rs`.\n"
    );
    println!("## Corpus\n\n| Archive | `.spt` files |\n|---|---:|");
    for (label, n) in &corpus {
        println!("| `{label}` | {n} |");
    }
    println!();
    print!("{}", census.render());
    if !census.failures.is_empty() || census.walked() == 0 {
        std::process::exit(1);
    }
}
