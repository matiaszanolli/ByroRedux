//! The Markdown report. Its order is fixed, so an unchanged install regenerates it byte for byte.

use super::bones::HOOVES;
use super::motion::Timing;
use super::roles::{Role, base_set_description};
use super::scan::{BaseClip, Displacement, GameCensus, is_footfall};
use std::collections::BTreeMap;
use std::fmt::Write;

fn share(count: usize, of: usize) -> String {
    format!("{count} / {of}")
}

fn clips_where(census: &GameCensus, role: Option<Role>, test: impl Fn(&BaseClip) -> bool) -> usize {
    census
        .base
        .iter()
        .filter(|c| role.is_none_or(|r| c.role == r) && test(c))
        .count()
}

fn has_footfall(clip: &BaseClip) -> bool {
    clip.data
        .as_ref()
        .is_ok_and(|d| d.foot_labels.iter().any(|l| is_footfall(l)))
}

/// The sections that need bone positions (V1, V2, V11, V16, V18).
fn render_bones(out: &mut String, games: &[GameCensus]) {
    let measured = || {
        games
            .iter()
            .filter_map(|c| c.bones.as_ref().map(|b| (c.game.label(), b)))
    };

    out.push_str(
        "\n## Footfall labels against foot contact\n\n\
         Each base-set gait is posed over its humanoid skeleton at 60 samples a second. By the\n\
         **low** rule a leg is down when its ankle or toe bone is in the bottom fifth of the leg's\n\
         lift range. The **low and still** rule, for clips with a displacement source, also needs\n\
         that bone to move over the ground at under 35 % of the clip's speed. A touchdown is the\n\
         start of a down span; spans under 3 samples are ignored. This is the census's own rule,\n\
         shared with no runtime code, so the offsets say how the labels sit against it and not what\n\
         the original engines did. The offset is the label's time minus that leg's nearest\n\
         touchdown: positive means the label comes after the foot is down. The last two columns count\n\
         labels with a touchdown of the foot they name within 100 ms, and labels with only the other\n\
         foot's that close.\n\n\
         | Game | Rule | Gaits | Footfall labels | Foot down at the label | With a touchdown | Median offset, ms | Median size, ms | 90th percentile size, ms | Named foot lands | Only the other lands |\n\
         |---|---|---|---|---|---|---|---|---|---|---|\n",
    );
    for (game, bones) in measured() {
        let rules = match &bones.timing {
            Ok(rules) => rules,
            Err(error) => {
                let _ = writeln!(out, "| {game} | not measured: {error} | | | | | | | |");
                continue;
            }
        };
        for (rule, timing) in rules {
            let ms = |values: Vec<f32>, q: f32| {
                Timing::milliseconds(values.into_iter(), q)
                    .map_or_else(|| "-".to_owned(), |v| v.to_string())
            };
            let sizes: Vec<f32> = timing.offsets.iter().map(|o| o.abs()).collect();
            let _ = writeln!(
                out,
                "| {game} | {rule} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                timing.clips,
                timing.labels,
                timing.down_at_label,
                timing.offsets.len(),
                ms(timing.offsets.clone(), 0.5),
                ms(sizes.clone(), 0.5),
                ms(sizes, 0.9),
                timing.named_foot_lands,
                timing.only_other_foot_lands,
            );
        }
    }

    out.push_str(
        "\n**Gaits whose labels fit the other foot better.** Gaits where more labels find only the\n\
         other foot landing than the foot they name, by the stricter rule the clip allows.\n\n\
         | Game | Gaits |\n|---|---|\n",
    );
    for (game, bones) in measured() {
        let list = if bones.other_foot.is_empty() {
            "none".to_owned()
        } else {
            bones
                .other_foot
                .iter()
                .map(|c| format!("`{c}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(out, "| {game} | {list} |");
    }

    out.push_str(
        "\n**Pose check.** A gait that travels must keep some foot low and still for a quarter of its\n\
         length; one that fails is posed wrongly or carries a speed its feet do not match, and its\n\
         labels are left out above. Clips with no displacement source cannot be checked.\n\n\
         | Game | Gaits checked | Failed |\n|---|---|---|\n",
    );
    for (game, bones) in measured() {
        let (tested, failed) = &bones.pose_check;
        let list = if failed.is_empty() {
            "none".to_owned()
        } else {
            failed
                .iter()
                .map(|c| format!("`{c}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(out, "| {game} | {tested} | {list} |");
    }

    out.push_str(
        "\n## The Skyrim horse's labels against its hooves\n\n\
         For each label on the horse's clips that carry `FootFront` or `FootBack`: which hoof has the\n\
         touchdown closest to it, when one is within 100 ms, by the low rule. Two hooves that land\n\
         together are counted for whichever is a sample closer.\n\n| Game | Clips | Label | Labels |",
    );
    for hoof in &HOOVES {
        let _ = write!(out, " {} |", hoof.name);
    }
    out.push_str(" no hoof |\n|---|---|---|---|---|---|---|---|---|\n");
    for (game, bones) in measured() {
        match &bones.horse {
            Some(Ok((clips, labels))) => {
                for (label, seen) in labels {
                    let _ = write!(out, "| {game} | {clips} | `{label}` | {} |", seen.labels);
                    for near in seen.closest {
                        let _ = write!(out, " {near} |");
                    }
                    let _ = writeln!(out, " {} |", seen.none);
                }
            }
            Some(Err(error)) => {
                let _ = writeln!(out, "| {game} | not measured: {error} | | | | | | | |");
            }
            None => {}
        }
    }

    out.push_str(
        "\n## Feet at ground height in airborne and crouch clips\n\n\
         How many of the two feet are at ground height (an ankle or toe within 3 units of its\n\
         bind-pose height) through a clip's first 3 samples, its last 3, and the whole clip. Height\n\
         is relative to the skeleton's origin, so a falling pose whose straight legs sit at standing\n\
         height also counts; the clip's name says whether that is a contact.\n\n\
         | Game | Clip | Kind | At the start | At the end | Throughout |\n|---|---|---|---|---|---|\n",
    );
    for (game, bones) in measured() {
        for (clip, kind, grounding) in &bones.grounding {
            let _ = match grounding {
                Ok(g) => writeln!(
                    out,
                    "| {game} | `{clip}` | {kind} | {} | {} | {} |",
                    g.at_start, g.at_end, g.throughout
                ),
                Err(error) => writeln!(
                    out,
                    "| {game} | `{clip}` | {kind} | not measured: {error} | | |"
                ),
            };
        }
    }

    out.push_str(
        "\n## Creature leg chains\n\n\
         **Candidates, not authored data.** For each creature skeleton, a foot is a bone named for a\n\
         foot, toe, hoof, paw, finger or claw that sits in the bottom 15 % of the bind pose; its leg\n\
         runs up until the next bone also carries another leg. Each chain is written as its top and\n\
         lowest bone, with the number of bones. An odd or zero count needs a look by hand: the rule\n\
         may have missed a leg, or the creature may have none.\n\n\
         | Game | Skeletons | 2 legs | 4 legs | 6 legs | 8 legs | Other even | Odd | None found | Not read |\n\
         |---|---|---|---|---|---|---|---|---|---|\n",
    );
    for (game, bones) in measured() {
        let count = |test: &dyn Fn(usize) -> bool| {
            bones
                .chains
                .values()
                .filter(|c| c.as_ref().is_ok_and(|legs| test(legs.len())))
                .count()
        };
        let _ = writeln!(
            out,
            "| {game} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            bones.chains.len(),
            count(&|n| n == 2),
            count(&|n| n == 4),
            count(&|n| n == 6),
            count(&|n| n == 8),
            count(&|n| n > 8 && n % 2 == 0),
            count(&|n| n % 2 == 1),
            count(&|n| n == 0),
            bones.chains.values().filter(|c| c.is_err()).count(),
        );
    }
    for (game, bones) in measured() {
        let _ = writeln!(
            out,
            "\n### {game} leg chains\n\n| Skeleton | Legs | Chains |\n|---|---|---|"
        );
        for (family, chains) in &bones.chains {
            let _ = match chains {
                Ok(legs) => {
                    let list: Vec<String> = legs
                        .iter()
                        .map(|chain| {
                            let top = chain.first().map_or("", String::as_str);
                            let end = chain.last().map_or("", String::as_str);
                            format!("`{top}` → `{end}` ({})", chain.len())
                        })
                        .collect();
                    let cell = if list.is_empty() {
                        "-".to_owned()
                    } else {
                        list.join("; ").replace('|', "\\|")
                    };
                    writeln!(out, "| `{family}` | {} | {cell} |", legs.len())
                }
                Err(error) => writeln!(out, "| `{family}` | not read: {error} | |"),
            };
        }
    }

    out.push_str(
        "\n## First-person candidates for a climb\n\n\
         First-person clips whose name says jump, land, climb, mantle, ladder, vault or crouch.\n",
    );
    for (game, bones) in measured() {
        let total: usize = bones.first_person.values().map(|v| v.len()).sum();
        let _ = writeln!(out, "\n### {game} first person ({total})\n");
        if total == 0 {
            out.push_str("None.\n");
            continue;
        }
        out.push_str("| Directory | Clips |\n|---|---|\n");
        for (directory, clips) in &bones.first_person {
            let list: Vec<String> = clips.iter().map(|c| format!("`{c}`")).collect();
            let _ = writeln!(out, "| `{directory}` | {} |", list.join(", "));
        }
    }
}

pub fn render(games: &[GameCensus]) -> String {
    let mut out = String::new();
    out.push_str(
        "# Locomotion clip census\n\n\
         **Generated** by `cargo run --release -p byroredux-nif --example locomotion_census -- --write`\n\
         (PRD [character-movement](../prd/character-movement.md), MOT-DX-005). Do not edit by hand.\n\n\
         It reads the vanilla base-game, patch and DLC archives of each installed game. It holds file\n\
         and bone names, labels, counts, one rounded speed per base-set gait and per-game summaries of\n\
         label offsets, and no keys, curves or per-clip timings (MOT-SUP-007). A role comes from a clip's file name, so it says what is named, not\n\
         what a behaviour graph plays. \"Read\" means the engine's own decoder accepts the clip.\n\n\
         ## Archives read\n\n| Game | Archives | Humanoid skeleton |\n|---|---|---|\n",
    );
    for census in games {
        let list: Vec<String> = census.archives.iter().map(|a| format!("`{a}`")).collect();
        let skeleton = match census.skeleton {
            Some(true) => "decoded",
            Some(false) => "not decoded: COM tracks unchecked",
            None => "not needed",
        };
        let _ = writeln!(
            out,
            "| {} | {} | {skeleton} |",
            census.game.label(),
            list.join(", ")
        );
    }

    out.push_str("\n## Base set by role\n\n| Game | Base set |");
    for role in Role::ALL {
        let _ = write!(out, " {} |", role.label());
    }
    out.push_str(" no role |\n|---|---|");
    out.push_str(&"---|".repeat(Role::ALL.len() + 1));
    out.push('\n');
    for census in games {
        let _ = write!(
            out,
            "| {} | {} |",
            census.game.label(),
            base_set_description(census.game)
        );
        for role in Role::ALL {
            let _ = write!(out, " {} |", clips_where(census, Some(role), |_| true));
        }
        let _ = writeln!(out, " {} |", census.base_unroled);
    }

    out.push_str(
        "\n## Gait cycles: what each carries\n\n\
         A footfall label names a foot's step; a sync label alone does not count.\n\n\
         | Game | Read | With a footfall label | With a displacement source | With a `Blend` key |\n\
         |---|---|---|---|---|\n",
    );
    for census in games {
        let gaits = clips_where(census, Some(Role::Gait), |_| true);
        let count = |test: &dyn Fn(&BaseClip) -> bool| {
            share(clips_where(census, Some(Role::Gait), test), gaits)
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} |",
            census.game.label(),
            count(&|c| c.data.is_ok()),
            count(&has_footfall),
            count(&|c| c
                .data
                .as_ref()
                .is_ok_and(|d| d.displacement != Displacement::NoneRead)),
            count(&|c| c
                .data
                .as_ref()
                .is_ok_and(|d| d.other_labels.iter().any(|l| l.starts_with("Blend")))),
        );
    }

    out.push_str(
        "\n## All base-set locomotion clips: displacement source\n\n\
         A source counts when the clip's net horizontal travel is at least one game unit. A small travel\n\
         on a root or COM track may be a shift of weight and not locomotion.\n\n| Game | Role |",
    );
    let kinds = [
        Displacement::AccumulationRoot,
        Displacement::ExtractedMotion,
        Displacement::BoneTrack,
        Displacement::NoneRead,
    ];
    for kind in kinds {
        let _ = write!(out, " {} |", kind.label());
    }
    out.push_str(" not read | with a footfall label |\n|---|---|---|---|---|---|---|---|\n");
    for census in games {
        for role in Role::ALL {
            if clips_where(census, Some(role), |_| true) == 0 {
                continue;
            }
            let _ = write!(out, "| {} | {} |", census.game.label(), role.label());
            for kind in kinds {
                let n = clips_where(census, Some(role), |c| {
                    c.data.as_ref().is_ok_and(|d| d.displacement == kind)
                });
                let _ = write!(out, " {n} |");
            }
            let _ = writeln!(
                out,
                " {} | {} |",
                clips_where(census, Some(role), |c| c.data.is_err()),
                clips_where(census, Some(role), has_footfall),
            );
        }
    }

    out.push_str(
        "\n## Base-set clips one by one\n\n\
         Clips the engine can read. A speed is given for gait cycles only: the horizontal travel of the\n\
         displacement source over the clip's length, in game units a second, before any playback-rate\n\
         scale.\n\n\
         | Game | Clip | Role | Speed | Displacement | Footfall and sync labels |\n|---|---|---|---|---|---|\n",
    );
    for census in games {
        for clip in &census.base {
            let Ok(data) = &clip.data else { continue };
            let speed = data.speed.filter(|_| clip.role == Role::Gait);
            let speed = speed.map_or_else(|| "-".to_owned(), |s| s.to_string());
            let feet = if data.foot_labels.is_empty() {
                "-".to_owned()
            } else {
                data.foot_labels.join(", ")
            };
            let _ = writeln!(
                out,
                "| {} | `{}` | {} | {speed} | {} | {feet} |",
                census.game.label(),
                clip.name,
                clip.role.label(),
                data.displacement.label(),
            );
        }
    }

    out.push_str(
        "\n## Other labels on base-set locomotion clips\n\n\
         Digits are shown as `N`. The count is the number of clips that carry the label.\n\n\
         | Game | Labels |\n|---|---|\n",
    );
    for census in games {
        let mut labels: BTreeMap<&str, usize> = BTreeMap::new();
        for data in census.base.iter().filter_map(|c| c.data.as_ref().ok()) {
            for label in &data.other_labels {
                *labels.entry(label).or_default() += 1;
            }
        }
        let list: Vec<String> = labels
            .iter()
            .map(|(l, n)| format!("`{}` {n}", l.replace('|', "\\|")))
            .collect();
        let cell = if list.is_empty() {
            "-".to_owned()
        } else {
            list.join(", ")
        };
        let _ = writeln!(out, "| {} | {cell} |", census.game.label());
    }

    out.push_str(
        "\n## Every actor clip: what the engine reads\n\n\
         | Game | Humanoid clips read | Other actor clips read |\n|---|---|---|\n",
    );
    for census in games {
        let _ = writeln!(
            out,
            "| {} | {} | {} |",
            census.game.label(),
            share(census.humanoid.read, census.humanoid.total),
            share(census.other_actors.read, census.other_actors.total),
        );
    }
    out.push_str("\n| Game | Why a clip was not read | Clips |\n|---|---|---|\n");
    for census in games {
        for (reason, count) in &census.refusals {
            let _ = writeln!(
                out,
                "| {} | {} | {count} |",
                census.game.label(),
                reason.replace('|', "\\|")
            );
        }
    }

    out.push_str(
        "\n## Slope and stair names\n\n\
         Actor clips whose path names a slope, uphill, downhill, incline or stair.\n\n\
         | Game | Matching clips |\n|---|---|\n",
    );
    for census in games {
        let cell = if census.grade_names.is_empty() {
            "none".to_owned()
        } else {
            census
                .grade_names
                .iter()
                .map(|p| format!("`{p}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(out, "| {} | {cell} |", census.game.label());
    }

    out.push_str(
        "\n## Climbing names\n\n\
         Actor clips whose path names a climb, vault, mantle, ladder or traversal, or going over or\n\
         up a wall. A name match is a candidate, not proof that the clip climbs.\n",
    );
    for census in games {
        let total: usize = census.climb_names.values().map(|v| v.len()).sum();
        let _ = writeln!(out, "\n### {} ({total})\n", census.game.label());
        if total == 0 {
            out.push_str("None.\n");
            continue;
        }
        out.push_str("| Directory | Clips |\n|---|---|\n");
        for (directory, clips) in &census.climb_names {
            let list: Vec<String> = clips.iter().map(|c| format!("`{c}`")).collect();
            let _ = writeln!(out, "| `{directory}` | {} |", list.join(", "));
        }
    }
    render_bones(&mut out, games);
    out
}
