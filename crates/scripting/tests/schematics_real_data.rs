//! Crafting-support Phase 2 (#7657): the seven branches of Fallout 3's schematic workbench, read
//! from the shipped `Fallout3.esm`. The expected rows are the script's own source
//! (`docs/engine/crafting-corpus.md` §4).
//!
//! **Opt-in / `#[ignore]`d**, as it needs the game on disk:
//! ```bash
//! cargo test -p byroredux-scripting --test schematics_real_data -- --ignored --nocapture
//! ```
//! `BYROREDUX_FO3_DATA` names the data directory. Skips when it is absent;
//! `BYROREDUX_REQUIRE_GAME_DATA=1` fails instead.

use byroredux_plugin::esm::{parse_esm, test_paths};
use byroredux_scripting::obscript_schematics::{recognize, SchematicResult};

#[test]
#[ignore = "needs Fallout3.esm on disk"]
fn fallout3_workbench_has_seven_recognized_branches() {
    let Ok(bytes) = std::fs::read(test_paths::fo3_data_dir().join("Fallout3.esm")) else {
        test_paths::require_or_skip("Fallout3.esm");
        return;
    };
    let index = parse_esm(&bytes).expect("Fallout3.esm parses");
    let script = &index.scripts[&0x0001_B01E];
    assert_eq!(script.editor_id, "SchematicsWorkbenchScript");

    let name = |form: u32| -> String {
        index.items.get(&form).map(|item| item.common.editor_id.clone()).unwrap_or_else(|| format!("{form:08X}"))
    };
    let global = |form: u32| index.globals.get(&form).map(|global| global.editor_id.clone()).unwrap_or_default();

    let rows: Vec<String> = recognize(script)
        .expect("the dispatcher is recognized")
        .into_iter()
        .map(|(button, branch)| {
            let schematic = branch.unwrap_or_else(|reason| panic!("button {button} declined: {reason}"));
            // Four removals, and the add (one, or three tiers of one).
            let adds = if matches!(schematic.result, SchematicResult::CountByNote(_)) { 3 } else { 1 };
            assert_eq!(schematic.mutations.len(), 4 + adds, "button {button}");
            assert!(schematic.mutations.iter().all(|&at| at > schematic.commit), "button {button}");
            let cost: Vec<String> = schematic.ingredients.iter().map(|&(item, count)| format!("{} {count}", name(item))).collect();
            let result = match &schematic.result {
                SchematicResult::CountByNote(counts) => {
                    format!("by note {:?}", counts.iter().map(|&(_, count)| count).collect::<Vec<_>>())
                }
                SchematicResult::Repaired { bonus } => format!("repaired x {}", global(*bonus)),
            };
            format!("{button} {} <- {} | notes {} | {result}", name(schematic.output), cost.join(", "), schematic.notes.len())
        })
        .collect();
    let rows = rows.join("\n");
    println!("{rows}");
    let expected = [
        "1 WeapMineBottlecap <- LunchBox 1, CherryBomb 1, SensorModule 1, Caps001 10 | notes 3 | by note [1, 2, 3]",
        "2 WeapDartGun <- PaintGun 1, RadscorpionPoisonGland 1, ToyCar 1, SurgicalTubing 1 | notes 3 | repaired x countDartGunBonus",
        "3 WeapDeathclawGauntlet <- WonderGlue 1, DeathclawHand 1, LeatherBelt 1, MedicalBrace 1 | notes 3 | repaired x countDeathclawBonus",
        "4 WeapNukaCocktail <- MS05NukaColaQtm 1, TinCan01 1, Turpentine 1, AbraxoCleaner 1 | notes 3 | by note [1, 2, 3]",
        "5 WeapRailwayRifle <- Crutch 1, SteamGaugeAssembly 1, FissionBattery 1, PressureCooker 1 | notes 3 | repaired x countRailwayBonus",
        "6 WeapRockItLauncher <- VacuumCleaner 1, LeafBlower 1, FirehoseNozzle 1, Conductor 1 | notes 4 | repaired x countRockitBonus",
        "7 WeapShishkebab <- MotorcycleGasTank 1, PilotLight 1, LawnmowerBlade 1, MotorcycleHandBrake 1 | notes 3 | repaired x countShishkebabBonus",
    ]
    .join("\n");
    assert_eq!(rows.to_ascii_lowercase(), expected.to_ascii_lowercase());
}
