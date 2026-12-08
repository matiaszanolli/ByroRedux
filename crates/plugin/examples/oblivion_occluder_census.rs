//! Oblivion exterior occluder census: find cells with good non-tree occluders for light shaft testing.
//!
//! Surveys exterior cell REFR placements for objects that can cast meaningful shadows
//! for exterior volumetric light shaft testing (VLM-SH-012).
//!
//! Good occluders: large rocks, buildings, ruins, cliffs (terrain not objects),
//! fort walls, large static structures.
//!
//! Usage:
//! ```sh
//! cargo run --release -p byroredux-plugin --example oblivion_occluder_census
//! ```

use byroredux_plugin::esm::parse_esm;
use byroredux_plugin::esm::test_paths;
use byroredux_plugin::RecordType;
use std::collections::{BTreeMap, HashMap, HashSet};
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

    // Categorize STATIC records by their potential as occluders
    // We'll look at the model paths to guess size/category
    let mut cell_occluder_stats: BTreeMap<(i32, i32), CellOccluderStats> = BTreeMap::new();
    let mut model_categories: HashMap<String, (usize, Vec<String>)> = HashMap::new(); // category -> (count, example models)
    let mut large_static_models: HashSet<String> = HashSet::new();

    // Known good occluder model path patterns (Oblivion-specific)
    let occluder_patterns = [
        ("rock_large", vec!["rock", "boulder", "cliff", "outcrop", "stone"]),
        ("building", vec!["building", "house", "ruin", "fort", "wall", "tower", "gate", "bridge", "arch"]),
        ("structure", vec!["statue", "column", "pillar", "obelisk", "monument", "shrine", "altar"]),
        ("cave_entrance", vec!["cave", "mine", "entrance", "tunnel"]),
        ("terrain_feature", vec!["arch", "formation", "mesa", "butte"]),
        ("vegetation_large", vec!["tree", "pine", "oak", "forest", "jungle"]), // trees handled separately
    ];

    // First, build a map of base form -> (record_type, model_path) from statics
    let mut static_info: HashMap<u32, (RecordType, String)> = HashMap::new();
    for cell_data in index.cells.exterior_cells.get("tamriel").unwrap().values() {
        for refr in &cell_data.references {
            if let Some(static_obj) = index.cells.statics.get(&refr.base_form_id) {
                static_info.insert(refr.base_form_id, (static_obj.record_type, static_obj.model_path.clone()));
            }
        }
    }

    // Also check TREE records for large vegetation
    for tree in index.trees.values() {
        static_info.insert(tree.form_id, (RecordType::TREE, tree.model_path.clone()));
    }

    // Now scan all Tamriel exterior cells
    for (grid, cell) in index.cells.exterior_cells.get("tamriel").unwrap() {
        let (gx, gy) = *grid;
        let stats = cell_occluder_stats.entry((gx, gy)).or_default();

        for refr in &cell.references {
            if let Some((rec_type, model_path)) = static_info.get(&refr.base_form_id) {
                stats.total_refs += 1;
                let model_lower = model_path.to_lowercase();

                // Categorize by model path patterns
                let mut categorized = false;
                for (category, patterns) in &occluder_patterns {
                    if patterns.iter().any(|p| model_lower.contains(p)) {
                        *stats.categories.entry(category.to_string()).or_default() += 1;
                        categorized = true;
                        // Track example models for this category
                        let entry = model_categories.entry(category.to_string()).or_default();
                        entry.0 += 1;
                        if entry.1.len() < 3 {
                            entry.1.push(model_path.clone());
                        }
                    }
                }
                if !categorized {
                    *stats.categories.entry("other".to_string()).or_default() += 1;
                }

                // Track potentially large statics (by model path heuristics)
                if is_likely_large_static(&model_path, *rec_type) {
                    stats.large_statics += 1;
                    large_static_models.insert(model_path.clone());
                }
            }
        }
    }

    // Print summary
    println!("\n========== Oblivion Exterior Occluder Census (Tamriel) ==========");
    println!("Total exterior cells scanned: {}", cell_occluder_stats.len());

    let cells_with_large: usize = cell_occluder_stats.values().filter(|s| s.large_statics > 0).count();
    println!("Cells with large statics: {}", cells_with_large);

    // Category totals
    let mut cat_totals: HashMap<String, usize> = HashMap::new();
    for stats in cell_occluder_stats.values() {
        for (cat, count) in &stats.categories {
            *cat_totals.entry(cat.clone()).or_default() += count;
        }
    }
    println!("\n--- Reference counts by category ---");
    let mut cats: Vec<_> = cat_totals.iter().collect();
    cats.sort_by_key(|&(_, &v)| std::cmp::Reverse(v));
    for (cat, count) in cats {
        let examples = model_categories.get(cat).map(|(_, ex)| ex.join(", ")).unwrap_or_default();
        println!("  {}: {} refs  (examples: {})", cat, count, examples);
    }

    // Top cells by large static count
    println!("\n========== Top 30 cells by large static count ==========");
    let mut cells_by_large: Vec<_> = cell_occluder_stats.iter().collect();
    cells_by_large.sort_by_key(|(_, s)| std::cmp::Reverse(s.large_statics));

    for (i, ((gx, gy), stats)) in cells_by_large.iter().take(30).enumerate() {
        if stats.large_statics > 0 {
            println!(
                "{:2}. Grid ({:>3}, {:>3}): large_statics={:>3} total_refs={:>3} cats={:?}",
                i + 1, gx, gy, stats.large_statics, stats.total_refs,
                stats.categories.iter().filter(|&(_, &c)| c > 0).map(|(k, v)| format!("{}={}", k, v)).collect::<Vec<_>>().join(", ")
            );
        }
    }

    // Cells with building/structure concentration (good for shaft occlusion)
    println!("\n========== Cells with building/structure concentration ==========");
    let building_cells: Vec<_> = cells_by_large.iter()
        .filter(|(_, s)| s.categories.get("building").unwrap_or(&0) > &2)
        .collect();
    for ((gx, gy), stats) in building_cells.iter().take(20) {
        println!(
            "  Grid ({:>3}, {:>3}): buildings={} structures={} rocks={} total_large={}",
            gx, gy,
            stats.categories.get("building").unwrap_or(&0),
            stats.categories.get("structure").unwrap_or(&0),
            stats.categories.get("rock_large").unwrap_or(&0),
            stats.large_statics
        );
    }
    println!("  ... ({} cells with >2 buildings)", building_cells.len());

    // Large static model inventory
    println!("\n========== Large static models found ({} unique) ==========", large_static_models.len());
    let mut sorted_models: Vec<_> = large_static_models.iter().collect();
    sorted_models.sort();
    for m in sorted_models.iter().take(50) {
        println!("  {}", m);
    }
    if sorted_models.len() > 50 {
        println!("  ... ({} more)", sorted_models.len() - 50);
    }
}

fn is_likely_large_static(model_path: &str, rec_type: RecordType) -> bool {
    let lower = model_path.to_lowercase();
    
    // TREE records are vegetation (handled separately)
    if rec_type == RecordType::TREE {
        return false;
    }
    
    // Skip small clutter
    if lower.contains("clutter") || lower.contains("debris") || lower.contains("small")
        || lower.contains("pebble") || lower.contains("grass") || lower.contains("flower")
        || lower.contains("mushroom") || lower.contains("fungus") || lower.contains("critter") {
        return false;
    }
    
    // Likely large: rocks, buildings, ruins, walls, arches, caves, statues
    lower.contains("rock") || lower.contains("boulder") || lower.contains("cliff")
        || lower.contains("building") || lower.contains("house") || lower.contains("ruin")
        || lower.contains("fort") || lower.contains("wall") || lower.contains("tower")
        || lower.contains("gate") || lower.contains("bridge") || lower.contains("arch")
        || lower.contains("statue") || lower.contains("column") || lower.contains("pillar")
        || lower.contains("obelisk") || lower.contains("monument") || lower.contains("shrine")
        || lower.contains("altar") || lower.contains("cave") || lower.contains("mine")
        || lower.contains("formation") || lower.contains("mesa") || lower.contains("butte")
        || lower.contains("keep") || lower.contains("castle") || lower.contains("temple")
        || lower.contains("dungeon") || lower.contains("sewer") || lower.contains("aqueduct")
}

#[derive(Default, Debug)]
struct CellOccluderStats {
    total_refs: usize,
    large_statics: usize,
    categories: HashMap<String, usize>,
}