//! The census's bone-position pass over one game.

use super::common::Game;
use super::contact;
use super::legs::leg_chains;
use super::motion::{self, Grounding, LegNames, Motion, Timing};
use super::roles::Role;
use super::scan::{BaseClip, Files, NOT_CLIMB, is_footfall};
use std::collections::{BTreeMap, BTreeSet};

/// A hoof touchdown further than this from a label is not what the label marks.
const HORSE_WINDOW: f32 = 0.1;

/// The Skyrim horse's hooves, in the report's order.
pub const HOOVES: [LegNames; 4] = [
    LegNames {
        name: "front left",
        bones: &["HorseLFrontHoof"],
    },
    LegNames {
        name: "front right",
        bones: &["HorseFrontRLegFrontHoof"],
    },
    LegNames {
        name: "rear left",
        bones: &["HorseLRearHoof"],
    },
    LegNames {
        name: "rear right",
        bones: &["HorseRRearHoof"],
    },
];

/// Name parts of a first-person clip that a climb could be built from.
const FIRST_PERSON_TERMS: [&str; 7] = [
    "jump", "land", "climb", "mantle", "ladder", "vault", "crouch",
];

#[derive(Debug, Default)]
pub struct HorseLabel {
    pub labels: usize,
    /// For each hoof, the labels whose closest hoof touchdown, within the window, is that hoof's.
    pub closest: [usize; 4],
    /// Labels with no hoof touchdown within the window.
    pub none: usize,
}

/// How many horse clips carry the labels, and what each label sits nearest.
pub type HorseLabels = (usize, BTreeMap<String, HorseLabel>);

#[derive(Debug)]
pub struct Bones {
    /// Contact rule → what the base-set gaits' footfall labels find under it, or why not measured.
    pub timing: Result<Vec<(&'static str, Timing)>, String>,
    /// Travelling gaits tested for a foot that holds still, and the ones that fail.
    pub pose_check: (usize, Vec<String>),
    /// Gaits, by the strictest rule they allow, where more labels find only the other foot landing
    /// than the foot they name.
    pub other_foot: Vec<String>,
    /// The Skyrim horse's labels against its hooves, with the clips that carry them.
    pub horse: Option<Result<HorseLabels, String>>,
    /// Airborne and crouch clips: (name, kind, feet at ground height, or why not measured).
    pub grounding: Vec<(String, &'static str, Result<Grounding, String>)>,
    /// Creature skeleton family → its leg chains as bone names, or why it was not read.
    pub chains: BTreeMap<String, Result<Vec<Vec<String>>, String>>,
    /// First-person directory → clip names that match a term.
    pub first_person: BTreeMap<String, BTreeSet<String>>,
}

fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').map_or(name, |(stem, _)| stem)
}

/// A third-person humanoid clip near the base set whose name says it crouches in place.
fn is_crouch_clip(game: Game, path: &str) -> bool {
    let (root, directories): (&str, &[&str]) = match game {
        Game::Oblivion | Game::Fallout3 | Game::FalloutNV => (
            "meshes/characters/_male/",
            &["", "locomotion/", "locomotion/male/"],
        ),
        Game::SkyrimLE | Game::SkyrimSE => ("meshes/actors/character/animations/", &["", "male/"]),
        _ => (
            "meshes/actors/character/animations/mt/",
            &["", "neutral/", "sneak/"],
        ),
    };
    let Some(rest) = path.strip_prefix(root) else {
        return false;
    };
    let (directory, file) = rest
        .rfind('/')
        .map_or(("", rest), |at| rest.split_at(at + 1));
    let name = stem(file);
    directories.contains(&directory)
        && (name.contains("crouch") || (name.contains("sneak") && name.contains("idle")))
}

/// Creature skeleton family → the skeleton's path.
fn creature_skeletons(game: Game, files: &Files) -> BTreeMap<String, String> {
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    for path in files.paths.keys() {
        let family = match game {
            Game::Oblivion | Game::Fallout3 | Game::FalloutNV => path
                .strip_prefix("meshes/creatures/")
                .and_then(|rest| rest.strip_suffix("/skeleton.nif"))
                .filter(|family| !family.contains('/')),
            _ => path
                .strip_prefix("meshes/actors/")
                .filter(|rest| rest.ends_with("/skeleton.hkx"))
                .and_then(|rest| rest.find("/character").map(|at| &rest[..at]))
                .filter(|family| *family != "character"),
        };
        if let Some(family) = family {
            // The shortest path is the family's own; longer ones are variants below it.
            let kept = found
                .entry(family.to_owned())
                .or_insert_with(|| path.clone());
            if path.len() < kept.len() {
                kept.clone_from(path);
            }
        }
    }
    found
}

/// Rules and their results, the pose check, and the gaits whose labels fit the other foot.
type Measured = (
    Vec<(&'static str, Timing)>,
    (usize, Vec<String>),
    Vec<String>,
);

fn timing(game: Game, files: &Files, base: &[BaseClip]) -> Result<Measured, String> {
    let rig = files.rig(motion::humanoid_rig_path(game))?;
    let legs = motion::resolve(&rig, &motion::humanoid_legs(game))?;
    let mut low = Timing::default();
    let mut still = Timing::default();
    let (mut tested, mut failed) = (0, Vec::new());
    let mut other_foot = Vec::new();
    let gaits = base.iter().filter(|c| {
        c.role == Role::Gait
            && c.data
                .as_ref()
                .is_ok_and(|d| d.foot_labels.iter().any(|l| is_footfall(l)))
    });
    for clip in gaits {
        let posed = Motion::load(files, &rig, &clip.path)?;
        if let Some(holds) = posed.holds_a_foot_still(&legs) {
            tested += 1;
            if !holds {
                failed.push(clip.name.clone());
                continue;
            }
        }
        low.add(&posed, &legs, false);
        if posed.speed.is_some() {
            still.add(&posed, &legs, true);
        }
        let mut own = Timing::default();
        own.add(&posed, &legs, posed.speed.is_some());
        if own.only_other_foot_lands > own.named_foot_lands {
            other_foot.push(clip.name.clone());
        }
    }
    let mut rules = vec![("low", low)];
    if still.clips > 0 {
        rules.push(("low and still", still));
    }
    Ok((rules, (tested, failed), other_foot))
}

fn horse(files: &Files) -> Result<HorseLabels, String> {
    let rig = files.rig("meshes/actors/horse/character assets/skeleton.hkx")?;
    let hooves = motion::resolve(&rig, &HOOVES)?;
    let mut clips = 0;
    let mut labels: BTreeMap<String, HorseLabel> = BTreeMap::new();
    for path in files
        .paths
        .keys()
        .filter(|p| p.starts_with("meshes/actors/horse/animations/") && p.ends_with(".hkx"))
    {
        // Clips the decoder refuses, and additive layers, have no hoof pose to compare with.
        let Ok(posed) = Motion::load(files, &rig, path) else {
            continue;
        };
        if !posed
            .events
            .iter()
            .any(|(_, l)| l == "FootFront" || l == "FootBack")
        {
            continue;
        }
        clips += 1;
        let down: Vec<Vec<f32>> = hooves
            .iter()
            .map(|hoof| {
                contact::planted(&posed.leg(hoof), None).map_or_else(Vec::new, |signal| {
                    contact::touchdowns(&signal)
                        .iter()
                        .map(|&i| i as f32 * posed.sample_time())
                        .collect()
                })
            })
            .collect();
        for (time, label) in &posed.events {
            let entry = labels.entry(label.clone()).or_default();
            entry.labels += 1;
            let closest = down
                .iter()
                .enumerate()
                .filter_map(|(hoof, touchdowns)| {
                    contact::nearest_offset(*time, touchdowns, posed.duration)
                        .map(|o| (hoof, o.abs()))
                })
                .filter(|(_, size)| *size <= HORSE_WINDOW)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            match closest {
                Some((hoof, _)) => entry.closest[hoof] += 1,
                None => entry.none += 1,
            }
        }
    }
    Ok((clips, labels))
}

pub fn measure(files: &Files, base: &[BaseClip]) -> Bones {
    let game = files.game;
    let humanoid = files.rig(motion::humanoid_rig_path(game)).and_then(|rig| {
        motion::resolve(&rig, &motion::humanoid_legs(game)).map(|legs| (rig, legs))
    });
    let mut wanted: Vec<(&str, &'static str)> = base
        .iter()
        .filter(|c| c.role == Role::Airborne)
        .map(|c| (c.path.as_str(), "airborne"))
        .collect();
    wanted.extend(
        files
            .paths
            .keys()
            .filter(|p| is_crouch_clip(game, p))
            .map(|p| (p.as_str(), "crouch")),
    );
    let grounding = wanted
        .into_iter()
        .map(|(path, kind)| {
            let measured = match &humanoid {
                Ok((rig, legs)) => {
                    Motion::load(files, rig, path).map(|posed| motion::grounding(&posed, rig, legs))
                }
                Err(error) => Err(error.clone()),
            };
            (stem(path).to_owned(), kind, measured)
        })
        .collect();

    let chains = creature_skeletons(game, files)
        .into_iter()
        .map(|(family, path)| {
            let chains = files.rig(&path).map(|rig| {
                leg_chains(&rig)
                    .into_iter()
                    .map(|chain| {
                        chain
                            .bones
                            .into_iter()
                            .map(|b| rig.bones[b].name.clone())
                            .collect()
                    })
                    .collect()
            });
            (family, chains)
        })
        .collect();

    let mut first_person: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for path in files
        .paths
        .keys()
        .filter(|p| p.contains("/_1stperson/") && (p.ends_with(".kf") || p.ends_with(".hkx")))
    {
        let name = NOT_CLIMB
            .iter()
            .fold(stem(path).to_owned(), |name, word| name.replace(word, "|"));
        if FIRST_PERSON_TERMS.iter().any(|term| name.contains(term)) {
            let directory = path.rsplit_once('/').map_or("", |(dir, _)| dir);
            first_person
                .entry(directory.to_owned())
                .or_default()
                .insert(stem(path).to_owned());
        }
    }

    let (timing, pose_check, other_foot) = match timing(game, files, base) {
        Ok((rules, check, other_foot)) => (Ok(rules), check, other_foot),
        Err(error) => (Err(error), (0, Vec::new()), Vec::new()),
    };
    Bones {
        timing,
        pose_check,
        other_foot,
        horse: matches!(game, Game::SkyrimLE | Game::SkyrimSE).then(|| horse(files)),
        grounding,
        chains,
        first_person,
    }
}
