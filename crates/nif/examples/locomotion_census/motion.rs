//! A clip posed over a skeleton, and what the census asks of it: where the feet are against the
//! footfall labels (V1, V2) and which clips start or end with feet at ground height (V11).

use super::common::Game;
use super::contact::{self, Trace};
use super::rig::{Local, Rig, havok_local};
use super::scan::{Files, label_events};
use byroredux_core::animation::{sample_rotation, sample_scale, sample_translation};
use byroredux_core::math::{Quat, Vec3};

/// Samples a second. Havok clips are authored at 30 and are interpolated up to this.
const RATE: f32 = 60.0;
/// A foot bone this close to its bind-pose height, in game units, is at ground height. The bind
/// pose of each humanoid skeleton read here stands with its feet on the ground.
const GROUND_TOLERANCE: f32 = 3.0;
/// A label and a touchdown this far apart, in seconds, are taken to be about the same step.
const SAME_STEP: f32 = 0.1;
/// A travelling gait keeps some foot low and still for at least this share of its length. A run
/// has flight phases, so the share is well below a walk's.
const PLANTED_SHARE: f32 = 0.25;

/// One clip posed over one rig: bone world positions, evenly sampled from time 0, the end left
/// out because a loop returns to its start there.
pub struct Motion {
    pub frames: Vec<Vec<Vec3>>,
    pub duration: f32,
    /// Horizontal travel over duration, for a clip with a displacement source.
    pub speed: Option<f32>,
    /// Footfall and sync labels with their times.
    pub events: Vec<(f32, String)>,
    up: usize,
}

fn ground(at: Vec3, up: usize) -> [f32; 2] {
    if up == 1 { [at.x, at.z] } else { [at.x, at.y] }
}

fn lerp_local(a: Local, b: Local, t: f32) -> Local {
    Local {
        translation: a.translation.lerp(b.translation, t),
        rotation: a.rotation.slerp(b.rotation, t),
        scale: a.scale + (b.scale - a.scale) * t,
    }
}

/// The extracted motion at `time`: offset and turn about the Havok up axis.
fn root_at(samples: &[[f32; 4]], duration: f32, time: f32) -> (Vec3, Quat) {
    let last = samples.len() - 1;
    let at = (time / duration).clamp(0.0, 1.0) * last as f32;
    let (i, t) = (at.floor() as usize, at.fract());
    let (a, b) = (samples[i], samples[(i + 1).min(last)]);
    let mix = |k: usize| a[k] + (b[k] - a[k]) * t;
    (
        Vec3::new(mix(0), mix(1), mix(2)),
        Quat::from_rotation_z(mix(3)),
    )
}

impl Motion {
    pub fn load(files: &Files, rig: &Rig, path: &str) -> Result<Motion, String> {
        let bytes = files.extract(path)?;
        if path.ends_with(".kf") {
            Motion::from_kf(rig, &bytes)
        } else {
            Motion::from_hkx(rig, &bytes)
        }
    }

    fn from_kf(rig: &Rig, bytes: &[u8]) -> Result<Motion, String> {
        let scene = byroredux_nif::parse_nif(bytes).map_err(|error| error.to_string())?;
        let clip = byroredux_nif::anim::import_kf(&scene)
            .into_iter()
            .next()
            .ok_or("no sequence in the file")?;
        let channels: Vec<_> = rig
            .bones
            .iter()
            .map(|bone| {
                clip.channels
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(&bone.name))
                    .map(|(_, c)| c)
            })
            .collect();
        let accum = clip
            .accum_root_name
            .as_deref()
            .and_then(|name| rig.index_of(name));
        // The accumulation root is where the clip's travel accumulates, so it starts at the
        // origin, not at its bind position: a clip that keys only the bones below it already
        // measures their height from the ground. A KF rig also turns its body a quarter turn
        // once, on that root's bind pose or in the rotation keys of the bone below it. When the
        // clip keys that bone, the root's bind turn must not be applied as well, or the legs
        // swing across the direction of travel.
        let turned_below = accum.is_some_and(|root| {
            rig.bones.iter().zip(&channels).any(|(bone, channel)| {
                bone.parent == Some(root) && channel.is_some_and(|c| !c.rotation_keys.is_empty())
            })
        });
        let unkeyed: Vec<Local> = rig
            .bones
            .iter()
            .enumerate()
            .map(|(index, bone)| match accum {
                Some(root) if root == index => Local {
                    translation: Vec3::ZERO,
                    rotation: if turned_below {
                        Quat::IDENTITY
                    } else {
                        bone.rest.rotation
                    },
                    scale: bone.rest.scale,
                },
                _ => bone.rest,
            })
            .collect();
        let count = ((clip.duration * RATE).round() as usize).max(2);
        let frames = (0..count)
            .map(|frame| {
                let time = clip.duration * frame as f32 / count as f32;
                let locals: Vec<Local> = unkeyed
                    .iter()
                    .zip(&channels)
                    .map(|(base, channel)| match channel {
                        Some(channel) => Local {
                            translation: sample_translation(channel, time)
                                .unwrap_or(base.translation),
                            rotation: sample_rotation(channel, time).unwrap_or(base.rotation),
                            scale: sample_scale(channel, time).unwrap_or(base.scale),
                        },
                        None => *base,
                    })
                    .collect();
                rig.world_positions(&locals)
            })
            .collect();
        let travel = clip
            .accum_root_name
            .as_deref()
            .and_then(|root| {
                clip.channels
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(root))
            })
            .and_then(|(_, c)| {
                let (first, last) = (c.translation_keys.first()?, c.translation_keys.last()?);
                Some((last.value.x - first.value.x).hypot(last.value.z - first.value.z))
            })
            .unwrap_or(0.0);
        Ok(Motion {
            frames,
            duration: clip.duration,
            speed: (travel >= 1.0 && clip.duration > 0.0).then(|| travel / clip.duration),
            events: label_events(clip.text_keys.iter().map(|(t, text)| (*t, text.as_str()))),
            up: rig.up,
        })
    }

    fn from_hkx(rig: &Rig, bytes: &[u8]) -> Result<Motion, String> {
        let clip = byroredux_hkx::decode_animation(bytes).map_err(|error| error.to_string())?;
        if clip.additive {
            return Err("additive clip: its tracks are not a pose".to_owned());
        }
        let mut tracks: Vec<Option<usize>> = vec![None; rig.bones.len()];
        for (track, &bone) in clip.track_to_bone.iter().enumerate() {
            if let Some(slot) = tracks.get_mut(usize::from(bone)) {
                *slot = Some(track);
            }
        }
        let root = clip
            .reference_frame
            .as_ref()
            .filter(|f| f.samples.len() > 1 && f.duration > 0.0);
        let count = ((clip.duration * RATE).round() as usize).max(2);
        let frames = (0..count)
            .map(|frame| {
                let time = clip.duration * frame as f32 / count as f32;
                let at = (time / clip.frame_duration.max(1e-4)).max(0.0);
                let locals: Vec<Local> = rig
                    .bones
                    .iter()
                    .zip(&tracks)
                    .map(|(bone, track)| {
                        let Some(samples) = track
                            .and_then(|t| clip.tracks.get(t))
                            .filter(|s| !s.is_empty())
                        else {
                            return bone.rest;
                        };
                        let i = (at.floor() as usize).min(samples.len() - 1);
                        let next = (i + 1).min(samples.len() - 1);
                        lerp_local(
                            havok_local(&samples[i]),
                            havok_local(&samples[next]),
                            at.fract(),
                        )
                    })
                    .collect();
                let positions = rig.world_positions(&locals);
                match root {
                    Some(frame) => {
                        let (offset, turn) = root_at(&frame.samples, frame.duration, time);
                        positions.into_iter().map(|p| turn * p + offset).collect()
                    }
                    None => positions,
                }
            })
            .collect();
        let travel = root.map_or(0.0, |f| {
            let (first, last) = (f.samples[0], f.samples[f.samples.len() - 1]);
            (last[0] - first[0]).hypot(last[1] - first[1])
        });
        Ok(Motion {
            frames,
            duration: clip.duration,
            speed: (travel >= 1.0 && clip.duration > 0.0).then(|| travel / clip.duration),
            events: label_events(clip.annotations.iter().map(|a| (a.time, a.text.as_str()))),
            up: rig.up,
        })
    }

    pub fn sample_time(&self) -> f32 {
        self.duration / self.frames.len() as f32
    }

    /// Whether the pose passes the physical test of a clip that travels: for a good share of it
    /// some foot bone holds nearly still on the ground. A wrongly posed rig slides every foot.
    /// `None` for a clip with no displacement source, which cannot be tested this way.
    pub fn holds_a_foot_still(&self, legs: &[Vec<usize>]) -> Option<bool> {
        let gait = self.speed?;
        let down: Vec<Vec<bool>> = legs
            .iter()
            .filter_map(|leg| contact::planted(&self.leg(leg), Some(gait)))
            .collect();
        let held = (0..self.frames.len())
            .filter(|&i| down.iter().any(|signal| signal[i]))
            .count();
        Some(held as f32 >= PLANTED_SHARE * self.frames.len() as f32)
    }

    /// One trace per contact bone of a leg.
    pub fn leg(&self, bones: &[usize]) -> Vec<Trace> {
        let n = self.frames.len();
        bones
            .iter()
            .map(|&bone| {
                let height = self.frames.iter().map(|f| f[bone][self.up]).collect();
                let speed = self.speed.map(|_| {
                    (0..n)
                        .map(|i| {
                            // Forward difference; the last sample repeats the one before, because the
                            // travel jumps back where the loop closes.
                            let i = i.min(n - 2);
                            let (a, b) = (
                                ground(self.frames[i][bone], self.up),
                                ground(self.frames[i + 1][bone], self.up),
                            );
                            (b[0] - a[0]).hypot(b[1] - a[1]) / self.sample_time()
                        })
                        .collect()
                });
                Trace { height, speed }
            })
            .collect()
    }
}

/// A named leg and its contact bones.
pub struct LegNames {
    pub name: &'static str,
    pub bones: &'static [&'static str],
}

/// The humanoid's two legs, each by its ankle and toe bones.
pub fn humanoid_legs(game: Game) -> [LegNames; 2] {
    let (left, right): (&[&str], &[&str]) = match game {
        Game::Oblivion | Game::Fallout3 | Game::FalloutNV => (
            &["Bip01 L Foot", "Bip01 L Toe0"],
            &["Bip01 R Foot", "Bip01 R Toe0"],
        ),
        Game::SkyrimLE | Game::SkyrimSE => (
            &["NPC L Foot [Lft ]", "NPC L Toe0 [LToe]"],
            &["NPC R Foot [Rft ]", "NPC R Toe0 [RToe]"],
        ),
        _ => (&["LLeg_Foot", "LLeg_Toe1"], &["RLeg_Foot", "RLeg_Toe1"]),
    };
    [
        LegNames {
            name: "left",
            bones: left,
        },
        LegNames {
            name: "right",
            bones: right,
        },
    ]
}

pub fn humanoid_rig_path(game: Game) -> &'static str {
    match game {
        Game::Oblivion | Game::Fallout3 | Game::FalloutNV => "meshes/characters/_male/skeleton.nif",
        Game::SkyrimLE | Game::SkyrimSE => "meshes/actors/character/character assets/skeleton.hkx",
        _ => "meshes/actors/character/characterassets/skeleton.hkx",
    }
}

/// The bone indices of `legs` in `rig`; an error names the first bone the skeleton lacks.
pub fn resolve(rig: &Rig, legs: &[LegNames]) -> Result<Vec<Vec<usize>>, String> {
    legs.iter()
        .map(|leg| {
            leg.bones
                .iter()
                .map(|name| {
                    rig.index_of(name)
                        .ok_or_else(|| format!("skeleton has no bone `{name}`"))
                })
                .collect()
        })
        .collect()
}

/// The leg a one-footed label names: 0 left, 1 right.
fn side_of(label: &str) -> Option<usize> {
    match label {
        "Enum: Left" | "FootLeft" | "FootSprintLeft" => Some(0),
        "Enum: Right" | "FootRight" | "FootSprintRight" => Some(1),
        _ => None,
    }
}

/// What the footfall labels of a game's gaits find under one contact rule.
#[derive(Debug, Default, Clone)]
pub struct Timing {
    pub clips: usize,
    pub labels: usize,
    /// Labels at whose sample the foot is down by the rule.
    pub down_at_label: usize,
    /// Label minus the nearest touchdown of that leg, in seconds, for labels whose leg has one.
    pub offsets: Vec<f32>,
    /// Labels with a touchdown of the leg they name within `SAME_STEP`.
    pub named_foot_lands: usize,
    /// Labels with none of their own leg's that close, and one of the other leg's.
    pub only_other_foot_lands: usize,
}

impl Timing {
    /// Add one clip. With `use_speed`, a plant must also be still against the clip's travel.
    pub fn add(&mut self, motion: &Motion, legs: &[Vec<usize>], use_speed: bool) {
        let gait = motion.speed.filter(|_| use_speed);
        let down: Vec<Option<Vec<bool>>> = legs
            .iter()
            .map(|leg| contact::planted(&motion.leg(leg), gait))
            .collect();
        let samples = motion.frames.len();
        let landings: Vec<Vec<f32>> = down
            .iter()
            .map(|signal| {
                signal.as_ref().map_or_else(Vec::new, |signal| {
                    contact::touchdowns(signal)
                        .iter()
                        .map(|&i| i as f32 * motion.sample_time())
                        .collect()
                })
            })
            .collect();
        let lands_near = |leg: usize, time: f32| {
            contact::nearest_offset(time, &landings[leg], motion.duration)
                .is_some_and(|o| o.abs() <= SAME_STEP)
        };
        let mut counted = false;
        for (time, label) in &motion.events {
            let Some(side) = side_of(label) else { continue };
            counted = true;
            self.labels += 1;
            let Some(signal) = &down[side] else { continue };
            let at = ((time / motion.sample_time()).round() as usize) % samples;
            self.down_at_label += usize::from(signal[at]);
            if lands_near(side, *time) {
                self.named_foot_lands += 1;
            } else if lands_near(1 - side, *time) {
                self.only_other_foot_lands += 1;
            }
            if let Some(offset) = contact::nearest_offset(*time, &landings[side], motion.duration) {
                self.offsets.push(offset);
            }
        }
        self.clips += usize::from(counted);
    }

    /// The `q`-quantile of `values` in milliseconds, rounded.
    pub fn milliseconds(values: impl Iterator<Item = f32>, q: f32) -> Option<i32> {
        let mut sorted: Vec<f32> = values.collect();
        sorted.sort_by(f32::total_cmp);
        let at = ((sorted.len().checked_sub(1)? as f32) * q).round() as usize;
        Some((sorted[at] * 1000.0).round() as i32)
    }
}

/// Whether each leg is at ground height through the first and last samples of a clip, and through
/// all of it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Grounding {
    pub at_start: usize,
    pub at_end: usize,
    pub throughout: usize,
}

pub fn grounding(motion: &Motion, rig: &Rig, legs: &[Vec<usize>]) -> Grounding {
    let rest = rig.rest_positions();
    let mut result = Grounding::default();
    for leg in legs {
        let low: Vec<bool> = motion
            .frames
            .iter()
            .map(|f| {
                leg.iter()
                    .any(|&b| f[b][rig.up] <= rest[b][rig.up] + GROUND_TOLERANCE)
            })
            .collect();
        let span = contact::MIN_RUN.min(low.len());
        result.at_start += usize::from(low[..span].iter().all(|&v| v));
        result.at_end += usize::from(low[low.len() - span..].iter().all(|&v| v));
        result.throughout += usize::from(low.iter().all(|&v| v));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracted_motion_is_interpolated_between_its_samples() {
        let samples = [
            [0.0, 0.0, 0.0, 0.0],
            [0.0, 10.0, 0.0, 0.0],
            [0.0, 30.0, 0.0, 0.0],
        ];
        let (offset, _) = root_at(&samples, 2.0, 1.5);
        assert!(
            offset.abs_diff_eq(Vec3::new(0.0, 20.0, 0.0), 1e-5),
            "{offset}"
        );
    }

    #[test]
    fn quantiles_are_reported_in_milliseconds() {
        let values = [0.03, -0.01, 0.0, 0.02, 0.01];
        assert_eq!(Timing::milliseconds(values.into_iter(), 0.5), Some(10));
        assert_eq!(Timing::milliseconds(std::iter::empty(), 0.5), None);
    }
}
