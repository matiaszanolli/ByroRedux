//! Oblivion exterior tree census: find cells with real tree geometry (.nif) vs SpeedTree billboards (.spt).
//!
//! Usage:
//! ```sh
//! cargo run --release -p byroredux-plugin --example oblivion_tree_census -- /path/to/Oblivion.esm
//! ```
//! Or via test_paths:
//! ```sh
//! cargo run --release -p byroredux-plugin --example oblivion_tree_census
//! ```

use byroredux_plugin::esm::parse_esm;
use byroredux_plugin::esm::test_paths;
use std::collections::{BTreeMap, HashSet};
use std::env;
use std::path::PathBuf;

fn main() {
    let master_path = if let Some(arg) = env::args().nth(1) {
        PathBuf::from(arg)
    } else {
        test_paths::oblivion_esm()
    };

    if !master_path.is_file() {
        eprintln!("Oblivion.esm not found at {}", master_path.display());
        eprintln!("Set BYROREDUX_OBLIVION_DATA or pass path as argument");
        std::process::exit(77);
    }

    println!("Loading Oblivion.esm from {}", master_path.display());
    let bytes = std::fs::read(&master_path).expect("read master");
    let index = parse_esm(&bytes).expect("parse master");

    // Count TREE REFR placements per cell, split by model type
    // exterior_cells: HashMap<worldspace_name, HashMap<(i32, i32), CellData>>
    let mut cell_tree_counts: BTreeMap<(String, i32, i32), CellTreeStats> = BTreeMap::new();
    let mut total_trees_nif = 0;
    let mut total_trees_spt = 0;
    let mut total_trees_unknown = 0;
    let mut spt_models = HashSet::new();
    let mut nif_models = HashSet::new();

    for (worldspace, grids) in &index.cells.exterior_cells {
        // Only process Oblivion's main worldspace (tamriel - lowercase in the index)
        if worldspace != "tamriel" {
            continue;
        }
        for (grid, cell) in grids {
            let (gx, gy) = *grid;
            let stats = cell_tree_counts.entry((worldspace.clone(), gx, gy)).or_default();

            for refr in &cell.references {
                // Check if it's a TREE record by looking up the base in the TREE index
                if let Some(tree_record) = index.trees.get(&refr.base_form_id) {
                    stats.total_trees += 1;
                    let model_path = &tree_record.model_path;
                    if model_path.to_lowercase().ends_with(".spt") {
                        stats.spt_trees += 1;
                        total_trees_spt += 1;
                        spt_models.insert(model_path.clone());
                    } else if model_path.to_lowercase().ends_with(".nif") {
                        stats.nif_trees += 1;
                        total_trees_nif += 1;
                        nif_models.insert(model_path.clone());
                    } else {
                        stats.unknown_trees += 1;
                        total_trees_unknown += 1;
                    }
                }
            }
        }
    }

    // Print summary
    println!("\n========== Oblivion Exterior Tree Census ==========");
    println!("Total exterior cells with trees: {}", cell_tree_counts.len());
    println!("Total TREE placements: {}", total_trees_nif + total_trees_spt + total_trees_unknown);
    println!("  Real geometry (.nif): {}", total_trees_nif);
    println!("  SpeedTree billboards (.spt): {}", total_trees_spt);
    println!("  Unknown model type: {}", total_trees_unknown);

    println!("\nUnique .spt models ({}):", spt_models.len());
    for m in &spt_models {
        println!("  {}", m);
    }

    println!("\nUnique .nif models ({}):", nif_models.len());
    for m in &nif_models {
        println!("  {}", m);
    }

    // Convert to vec for sorting
    let mut cells_by_nif: Vec<_> = cell_tree_counts.iter().collect();
    cells_by_nif.sort_by_key(|(_, stats)| std::cmp::Reverse(stats.nif_trees));

    // Cells with most real trees (top 20)
    println!("\n========== Top 20 cells by real tree (.nif) count ==========");
    for (i, ((ws, gx, gy), stats)) in cells_by_nif.iter().take(20).enumerate() {
        if stats.nif_trees > 0 {
            println!(
                "{:2}. {} ({:>3}, {:>3}): nif={:>4} spt={:>4} unk={:>4} total={:>4}",
                i + 1, ws, gx, gy, stats.nif_trees, stats.spt_trees, stats.unknown_trees, stats.total_trees
            );
        }
    }

    // Cells with ONLY real trees (no .spt)
    println!("\n========== Cells with real trees ONLY (no .spt billboards) ==========");
    let pure_nif_cells: Vec<_> = cells_by_nif.iter()
        .filter(|(_, stats)| stats.nif_trees > 0 && stats.spt_trees == 0)
        .collect();

    if pure_nif_cells.is_empty() {
        println!("  None found");
    } else {
        for ((ws, gx, gy), stats) in pure_nif_cells.iter().take(30) {
            println!(
                "  {} ({:>3}, {:>3}): {:>4} real trees",
                ws, gx, gy, stats.nif_trees
            );
        }
        println!("  ... ({} total pure-nif cells)", pure_nif_cells.len());
    }

    // Cells with MIXED trees (both .nif and .spt)
    println!("\n========== Cells with MIXED real + billboard trees ==========");
    let mixed_cells: Vec<_> = cells_by_nif.iter()
        .filter(|(_, stats)| stats.nif_trees > 0 && stats.spt_trees > 0)
        .collect();

    for ((ws, gx, gy), stats) in mixed_cells.iter().take(30) {
        println!(
            "  {} ({:>3}, {:>3}): nif={:>4} spt={:>4} ratio={:.1}%",
            ws, gx, gy, stats.nif_trees, stats.spt_trees,
            (stats.nif_trees as f32 / stats.total_trees as f32) * 100.0
        );
    }
    println!("  ... ({} total mixed cells)", mixed_cells.len());

    // Cells with high real tree density (good for shaft contrast)
    println!("\n========== Best cells for exterior shaft testing (high .nif density, >=20 real trees) ==========");
    let good_cells: Vec<_> = cells_by_nif.iter()
        .filter(|(_, stats)| stats.nif_trees >= 20)
        .collect();

    for ((ws, gx, gy), stats) in good_cells.iter().take(20) {
        let real_ratio = if stats.total_trees > 0 {
            (stats.nif_trees as f32 / stats.total_trees as f32) * 100.0
        } else { 0.0 };
        println!(
            "  {} ({:>3}, {:>3}): {:>4} real trees, {:.1}% real, {} total",
            ws, gx, gy, stats.nif_trees, real_ratio, stats.total_trees
        );
    }
}

#[derive(Default, Debug)]
struct CellTreeStats {
    nif_trees: usize,
    spt_trees: usize,
    unknown_trees: usize,
    total_trees: usize,
}