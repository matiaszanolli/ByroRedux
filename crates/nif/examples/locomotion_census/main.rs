//! The locomotion clip census of PRD `character-movement` (MOT-DX-005): what each installed game
//! ships to move its actors with, and what the engine can read of it.
//!
//! Only vanilla archives are read. The report holds file names, text-key and annotation labels,
//! counts and one rounded speed per base-set gait, and no keys, curves or timings (MOT-SUP-007).
//!
//! ```text
//! cargo run --release -p byroredux-nif --example locomotion_census -- --write   # update the report
//! cargo run --release -p byroredux-nif --example locomotion_census -- --check   # fail if it is stale
//! cargo run --release -p byroredux-nif --example locomotion_census              # print it
//! cargo test -p byroredux-nif --example locomotion_census                       # the name rules
//! cargo run --release -p byroredux-nif --example locomotion_census -- --rig "Skyrim SE" <path> ...
//! cargo run --release -p byroredux-nif --example locomotion_census -- --contact "Fallout New Vegas" humanoid <clip path>
//! ```
//!
//! Game directories are found as the NIF real-data tests find them (`BYROREDUX_*_DATA`, else the
//! reference machine's paths).

mod bones;
#[path = "../../tests/common/mod.rs"]
mod common;
mod contact;
mod legs;
mod motion;
mod report;
mod rig;
mod roles;
mod scan;

use common::Game;
use std::process::ExitCode;

const REPORT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../docs/engine/locomotion-census.md"
);

/// Print one skeleton: each bone's rest height, name and parent. `paths` are normalised archive paths.
fn print_rig(label: &str, paths: &[String]) -> ExitCode {
    let Some(game) = Game::ALL.into_iter().find(|g| g.label() == label) else {
        eprintln!("unknown game {label:?}");
        return ExitCode::FAILURE;
    };
    let Some(files) = scan::Files::open(game) else {
        return ExitCode::FAILURE;
    };
    if paths.is_empty() {
        for path in files.paths.keys().filter(|p| {
            p.starts_with("meshes/") && p.rsplit('/').next().is_some_and(|f| f.contains("skeleton"))
        }) {
            println!("{path}");
        }
    }
    for path in paths {
        match files.rig(path) {
            Ok(rig) => {
                println!("== {path} ({} bones)", rig.bones.len());
                let at = rig.rest_positions();
                for (i, bone) in rig.bones.iter().enumerate() {
                    let parent = bone.parent.map_or("-", |p| rig.bones[p].name.as_str());
                    println!("  {:8.1}  {}  <- {parent}", at[i][rig.up], bone.name);
                }
            }
            Err(error) => println!("== {path}: {error}"),
        }
    }
    ExitCode::SUCCESS
}

/// Measure independent contact windows for a locally installed cyclic gait (MOT-DATA-007).
fn print_contacts(label: &str, family: &str, path: &str) -> Result<(), String> {
    let game = Game::ALL
        .into_iter()
        .find(|g| g.label() == label)
        .ok_or_else(|| format!("unknown game {label:?}"))?;
    let humanoid = motion::humanoid_legs(game);
    let (rig_path, legs): (&str, &[motion::LegNames]) = match family {
        "humanoid" => (motion::humanoid_rig_path(game), &humanoid),
        "horse" if matches!(game, Game::SkyrimLE | Game::SkyrimSE) => (
            "meshes/actors/horse/character assets/skeleton.hkx",
            &bones::HOOVES,
        ),
        _ => return Err(format!("no {family:?} contact fixture for {label}")),
    };
    let path = path.to_ascii_lowercase().replace('\\', "/");
    if !path.ends_with(".kf") && !path.ends_with(".hkx") {
        return Err("the contact fixture requires a KF or HKX gait".into());
    }
    let files = scan::Files::open(game).ok_or("missing game data or animation archives")?;
    let rig = files.rig(rig_path)?;
    let motion =
        motion::Motion::load(&files, &rig, &path).map_err(|error| format!("{path}: {error}"))?;
    let indices = motion::resolve(&rig, legs)?;
    let mut contacts = Vec::new();
    for (leg, indices) in legs.iter().zip(&indices) {
        let trace = motion.leg(indices);
        let windows = contact::planted(&trace, motion.speed)
            .map(|signal| contact::plant_windows(&signal))
            .unwrap_or_default();
        if windows.is_empty() {
            return Err(format!(
                "{path}: no reference plant window for {}",
                leg.name
            ));
        }
        contacts.extend(
            windows
                .into_iter()
                .map(|(start, end)| (leg.name, start, end)),
        );
    }
    let time = motion.sample_time();
    let rule = if motion.speed.is_some() {
        "low+still"
    } else {
        "low"
    };
    println!("leg\ttouchdown_s\tlift_off_s\twraps\trule");
    for (leg, start, end) in contacts {
        println!(
            "{leg}\t{:.6}\t{:.6}\t{}\t{rule}",
            start as f32 * time,
            end as f32 * time,
            end < start,
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    let mode = std::env::args().nth(1);
    if mode.as_deref() == Some("--contact") {
        let rest: Vec<String> = std::env::args().skip(2).collect();
        let [game, family, clip] = rest.as_slice() else {
            eprintln!(
                "usage: locomotion_census --contact <game> <humanoid|horse> <cyclic clip path>"
            );
            return ExitCode::FAILURE;
        };
        if let Err(error) = print_contacts(game, family, clip) {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
        return ExitCode::SUCCESS;
    }
    if mode.as_deref() == Some("--rig") {
        let rest: Vec<String> = std::env::args().skip(2).collect();
        return match rest.split_first() {
            Some((game, paths)) => print_rig(game, paths),
            None => {
                eprintln!("usage: locomotion_census --rig <game> <skeleton path> ...");
                ExitCode::FAILURE
            }
        };
    }
    if !matches!(mode.as_deref(), None | Some("--write" | "--check")) {
        eprintln!("usage: locomotion_census [--write | --check]");
        return ExitCode::FAILURE;
    }
    let mut games = Vec::new();
    for game in Game::ALL {
        match scan::scan(game) {
            Some(census) => games.push(census),
            None => {
                // A report missing a game would read as "that game ships nothing".
                eprintln!(
                    "{}: data or an archive is missing; no report produced",
                    game.label()
                );
                return ExitCode::FAILURE;
            }
        }
    }
    let text = report::render(&games);
    match mode.as_deref() {
        Some("--write") => {
            if let Err(error) = std::fs::write(REPORT, &text) {
                eprintln!("{REPORT}: {error}");
                return ExitCode::FAILURE;
            }
            eprintln!("wrote {REPORT}");
        }
        Some("--check") => {
            if std::fs::read_to_string(REPORT).map_or(true, |on_disk| on_disk != text) {
                eprintln!("{REPORT} is stale: rerun with --write");
                return ExitCode::FAILURE;
            }
            eprintln!("{REPORT} is current");
        }
        _ => print!("{text}"),
    }
    ExitCode::SUCCESS
}
