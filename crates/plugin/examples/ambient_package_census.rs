//! M42 Phase 0 census tool (PRD `ai-packages-completion` §9, AIP-DX-003).
//!
//! Walks one vanilla master and prints the per-master figures the PRD's
//! §3.1–§3.3, §5.1, §5.2 and §5.6 tables are regenerated from, so those
//! tables are no longer "Phase 0: confirm" figures taken from uncommitted
//! Python scripts:
//!
//! * §3.1 flat-shape procedure counts: every `PACK` record grouped by its
//!   `PKDT` procedure byte (Oblivion, FO3, FNV).
//! * §3.2 tree-shape leaf counts: every `PACK` record an NPC's `PKID` list
//!   references, grouped by its authored leaf `procedure_type` string
//!   (Skyrim, FO4, Starfield).
//! * §5.1 AIP-FIND object-type counts: `Find` packages grouped by their
//!   translated `PTDT` object class.
//! * §5.2 AIP-UW weapon-class counts: `UseWeapon` packages grouped by their
//!   authored weapon class (12 Any, 21 Ranged, 22 Melee, 23 NONE).
//! * §5.6 `PSDT` field counts: packages authoring a day-of-week, month or
//!   zero-duration schedule constraint.
//! * AIP-SEAT-007: the number of `FURN` records that author `SNAM` markers.
//!
//! The §5.4 furniture-marker histogram (legacy `position_ref_1` refs per
//! mesh archive) is produced by the sibling example
//! `crates/nif/examples/furniture_marker_census.rs` and is not duplicated
//! here (PRD AIP-DX-003 permits "the same tool or a sibling example").
//!
//! Usage:
//!   cargo run --release -p byroredux-plugin --example ambient_package_census -- [ESM]
//!
//! With an ESM path, prints that master's census. With no argument, prints all six
//! vanilla masters. Opt-in: needs the game installed; a missing install fails under
//! `BYROREDUX_REQUIRE_GAME_DATA=1` instead of reporting `ok`.

use std::collections::BTreeMap;

use byroredux_plugin::esm::parse_esm;
use byroredux_plugin::esm::records::{
    PackDays, PackMonth, PackObjectClass, PackTargetKind,
};
use byroredux_plugin::esm::test_paths;

/// The master's path and label.
struct Master<'a> {
    label: &'a str,
    game: byroredux_plugin::esm::reader::GameKind,
    path: std::path::PathBuf,
}

/// The six vanilla masters named in the PRD §7.2 census.
fn all_masters() -> Vec<Master<'static>> {
    vec![
        Master {
            label: "Oblivion",
            game: byroredux_plugin::esm::reader::GameKind::Oblivion,
            path: test_paths::oblivion_esm(),
        },
        Master {
            label: "Fallout3",
            game: byroredux_plugin::esm::reader::GameKind::Fallout3NV,
            path: test_paths::fo3_esm(),
        },
        Master {
            label: "FalloutNV",
            game: byroredux_plugin::esm::reader::GameKind::Fallout3NV,
            path: test_paths::fnv_esm(),
        },
        Master {
            label: "SkyrimSE",
            game: byroredux_plugin::esm::reader::GameKind::Skyrim,
            path: test_paths::skyrim_se_esm(),
        },
        Master {
            label: "Fallout4",
            game: byroredux_plugin::esm::reader::GameKind::Fallout4,
            path: test_paths::fo4_esm(),
        },
        Master {
            label: "Starfield",
            game: byroredux_plugin::esm::reader::GameKind::Starfield,
            path: test_paths::starfield_esm(),
        },
    ]
}

/// All the counters one master contributes.
struct Census {
    game: byroredux_plugin::esm::reader::GameKind,
    npc_records: usize,
    pack_records: usize,
    scen_records: usize,
    npcs_with_packages: usize,
    distinct_ambient_packages: usize,
    /// Flat-shape games: procedure byte -> package count.
    flat_procedures: BTreeMap<u32, usize>,
    /// Tree-shape games: leaf procedure_type string -> package count.
    tree_leaves: BTreeMap<String, usize>,
    /// AIP-FIND: object class -> Find package count.
    find_object_classes: BTreeMap<String, usize>,
    /// AIP-UW: weapon class -> UseWeapon package count.
    uw_classes: BTreeMap<String, usize>,
    /// AIP-SCHED: day-constrained / month-constrained / zero-duration.
    day_constrained: usize,
    month_constrained: usize,
    zero_duration: usize,
    /// AIP-SEAT-007: FURN records that author at least one SNAM marker.
    furn_with_snam: usize,
}

fn main() {
    let list = all_masters();
    let masters: Vec<&Master> = match std::env::args().nth(1) {
        Some(path) => list
            .iter()
            .find(|m| m.path == std::path::PathBuf::from(&path))
            .into_iter()
            .collect(),
        None => list.iter().collect(),
    };

    if masters.is_empty() {
        eprintln!(
            "usage: ambient_package_census [ESM]\n  known masters: {}",
            list.iter()
                .map(|m| m.path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        std::process::exit(2);
    }

    for master in masters {
        let Some(census) = census_master(master) else {
            continue;
        };
        census.print();
    }
}

/// Parse `master` and build its census. Returns `None` (with a skip note)
/// when the install is missing.
fn census_master(master: &Master) -> Option<Census> {
    if !master.path.is_file() {
        test_paths::require_or_skip(&format!("{} master {}", master.label, master.path.display()));
        return None;
    }
    let bytes = std::fs::read(&master.path).expect("read master");
    let index = parse_esm(&bytes).expect("parse master");

    let mut census = Census {
        game: master.game,
        npc_records: index.npcs.len(),
        pack_records: index.packages.len(),
        scen_records: index.scenes.len(),
        npcs_with_packages: 0,
        distinct_ambient_packages: 0,
        flat_procedures: BTreeMap::new(),
        tree_leaves: BTreeMap::new(),
        find_object_classes: BTreeMap::new(),
        uw_classes: BTreeMap::new(),
        day_constrained: 0,
        month_constrained: 0,
        zero_duration: 0,
        furn_with_snam: 0,
    };

    // Every distinct package an NPC's own PKID list references (ambient
    // candidates — the packages the ambient selector would need to run).
    let mut ambient_referenced: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for npc in index.npcs.values() {
        if npc.ai_packages.is_empty() {
            continue;
        }
        census.npcs_with_packages += 1;
        for &form_id in &npc.ai_packages {
            ambient_referenced.insert(form_id);
        }
    }
    census.distinct_ambient_packages = ambient_referenced.len();

    for package in index.packages.values() {
        // §3.1 flat-shape procedure counts: every PACK record by PKDT byte.
        *census
            .flat_procedures
            .entry(package.procedure_type)
            .or_default() += 1;

        // §5.1 AIP-FIND object-type counts: Find packages by object class.
        if package.procedure_type == 0 {
            if let Some(class) = package.object_class {
                *census
                    .find_object_classes
                    .entry(class_name(&class).to_string())
                    .or_default() += 1;
            } else if let Some(target) = &package.target {
                if matches!(
                    target.target_type,
                    2 | 3
                ) {
                    *census
                        .find_object_classes
                        .entry("unsupported-object-type".to_string())
                        .or_default() += 1;
                }
            }
        }

        // §5.2 AIP-UW weapon-class counts: UseWeapon packages by class.
        if package.procedure_type == 16 {
            if let Some(target) = &package.target {
                if target.target_type == 2 {
                    if let PackTargetKind::Other(raw) = &target.target {
                        let class = match *raw {
                            12 => "12 Weapons: Any",
                            21 => "21 Weapons: Ranged",
                            22 => "22 Weapons: Melee",
                            23 => "23 Weapons: NONE",
                            _ => {
                                continue; // unsupported object type, not one of the four classes
                            }
                        };
                        *census.uw_classes.entry(class.to_string()).or_default() += 1;
                    }
                }
            }
        }

        // §5.6 PSDT field counts.
        if let Some(schedule) = &package.schedule {
            if schedule.days != PackDays::Any {
                census.day_constrained += 1;
            }
            if schedule.month != PackMonth::Any {
                census.month_constrained += 1;
            }
            if schedule.is_unsatisfiable() {
                census.zero_duration += 1;
            }
        }
    }

    // §3.2 tree-shape leaf counts: PKID-referenced packages' leaves.
    for &form_id in &ambient_referenced {
        let Some(package) = index.packages.get(&form_id) else {
            continue;
        };
        if package.package_template_form_id.is_none() && package.procedures.is_empty() {
            continue; // flat-shaped package, not a tree leaf
        }
        for leaf in &package.procedures {
            *census.tree_leaves.entry(leaf.procedure_type.clone()).or_default() += 1;
        }
    }

    // AIP-SEAT-007: FURN records that author at least one SNAM marker.
    for (_form_id, markers) in &index.furniture_markers {
        if !markers.markers.is_empty() {
            census.furn_with_snam += 1;
        }
    }

    Some(census)
}

/// The human-readable name of a translated object class.
fn class_name(class: &PackObjectClass) -> &'static str {
    match class {
        PackObjectClass::Apparatus => "0 Apparatus",
        PackObjectClass::Armor => "2 Armor",
        PackObjectClass::Book => "4 Book",
        PackObjectClass::Container => "6 Container",
        PackObjectClass::Ingredient => "8 Ingredient",
        PackObjectClass::Misc => "10 Misc",
        PackObjectClass::Flora => "10 Flora",
        PackObjectClass::Furniture => "11 Furniture",
        PackObjectClass::Weapon => "12 Weapon",
        PackObjectClass::Ammo => "13 Ammo",
        PackObjectClass::Key => "16 Key",
        PackObjectClass::Alchemy => "17 Alchemy",
        PackObjectClass::Food => "18 Food",
        PackObjectClass::Npcs => "14 NPCs",
        PackObjectClass::Creatures => "15 Creatures",
        PackObjectClass::ActorsAny => "28/29 Actors: Any",
    }
}

impl Census {
    fn print(&self) {
        println!("================================================================================");
        println!("{} ({:?})", self.label(), self.game);
        println!("================================================================================");
        println!("NPC_ records: {}", self.npc_records);
        println!("PACK records: {}", self.pack_records);
        println!("SCEN records: {}", self.scen_records);
        println!(
            "NPCs carrying >=1 PKID entry: {}",
            self.npcs_with_packages
        );
        println!(
            "distinct packages referenced by some NPC's PKID list: {}",
            self.distinct_ambient_packages
        );
        println!();

        if !self.tree_leaves.is_empty() {
            // §3.2 tree-shape leaves.
            println!("--- §3.2 tree-shape leaves (PKID-referenced packages) ---");
            for (leaf, count) in &self.tree_leaves {
                println!("  leaf {leaf:<28} {count} packages");
            }
            println!();
        } else {
            // §3.1 flat-shape procedures.
            println!("--- §3.1 flat-shape procedures (all PACK records by PKDT byte) ---");
            for (proc, count) in &self.flat_procedures {
                println!("  proc {proc:<3} {count} packages");
            }
            println!();
        }

        if !self.find_object_classes.is_empty() {
            println!("--- §5.1 AIP-FIND object types (Find packages) ---");
            for (class, count) in &self.find_object_classes {
                println!("  {class:<30} {count} packages");
            }
            println!();
        }

        if !self.uw_classes.is_empty() {
            println!("--- §5.2 AIP-UW weapon classes (UseWeapon packages) ---");
            for (class, count) in &self.uw_classes {
                println!("  {class:<30} {count} packages");
            }
            println!();
        }

        println!("--- §5.6 PSDT schedule fields ---");
        println!(
            "  {} packages, {} day-constrained, {} month-constrained, {} zero-duration",
            self.pack_records, self.day_constrained, self.month_constrained, self.zero_duration
        );
        println!();

        println!("--- AIP-SEAT-007 FURN records with SNAM ---");
        println!("  {} FURN records author at least one SNAM marker", self.furn_with_snam);
        println!();
    }

    fn label(&self) -> &'static str {
        match self.game {
            byroredux_plugin::esm::reader::GameKind::Oblivion => "Oblivion",
            byroredux_plugin::esm::reader::GameKind::Fallout3NV => "Fallout3/FNV",
            byroredux_plugin::esm::reader::GameKind::Skyrim => "Skyrim",
            byroredux_plugin::esm::reader::GameKind::Fallout4 => "Fallout4",
            byroredux_plugin::esm::reader::GameKind::Starfield => "Starfield",
            _ => "unknown",
        }
    }
}
