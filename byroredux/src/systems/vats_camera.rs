//! VATS playback camera selection (VATS-PLAY-003 / -004 / -005): which `CPTH` camera path an attack plays under,
//! and the `CAMS` shots it lists.
//!
//! GECK *Camera Paths*: the paths form a tree ("the hierarchy is important here as a request to the manager
//! returns the first, deepest path whose conditions are met"), each with "the series of camera shots used in the
//! path" and the conditions under which it should play ([`GetVATSValue`](byroredux_scripting::vats_context) among
//! them). The selector walks the siblings of a level in authored order, takes the first whose conditions hold and
//! looks for a deeper match under it; a path none of whose children match is itself the answer, unless it has
//! children and lists no shot (see [`select_path`]).

use crate::components::{VatsShot, VatsShotActor, VatsShotView};
use byroredux_plugin::esm::records::{CameraPathRecord, CameraShotData, EsmIndex};
use std::collections::HashMap;

/// The siblings of one level in authored order: `previous` names the sibling before (xEdit `CPTH` `ANAM`
/// "Previous Sibling"), so the chain starting at the sibling with no (or an absent) predecessor is the order.
/// A level may author several such chains (`FalloutNV.esm`'s top level has three) and no source consulted says how
/// they merge: engine rule, the chain with the lowest form id is walked first (#7725). Anything no chain reaches
/// (a broken link) follows in form-id order rather than being lost.
fn ordered(mut siblings: Vec<&CameraPathRecord>) -> Vec<&CameraPathRecord> {
    siblings.sort_by_key(|path| path.form_id);
    let in_level: Vec<u32> = siblings.iter().map(|path| path.form_id).collect();
    let mut out: Vec<&CameraPathRecord> = Vec::with_capacity(siblings.len());
    let mut taken = vec![false; siblings.len()];
    // Heads: no predecessor in this level.
    let mut frontier: Vec<usize> = siblings
        .iter()
        .enumerate()
        .filter(|(_, path)| path.previous.is_none_or(|previous| !in_level.contains(&previous)))
        .map(|(index, _)| index)
        .collect();
    // A stack: the lowest form id goes on top, among the heads and among the successors of one path.
    frontier.reverse();
    while let Some(index) = frontier.pop() {
        if std::mem::replace(&mut taken[index], true) {
            continue;
        }
        out.push(siblings[index]);
        // The next sibling names this one as its predecessor.
        frontier.extend(
            siblings
                .iter()
                .enumerate()
                .rev()
                .filter(|(next, path)| !taken[*next] && path.previous == Some(siblings[index].form_id))
                .map(|(next, _)| next),
        );
    }
    out.extend(siblings.iter().enumerate().filter(|(index, _)| !taken[*index]).map(|(_, path)| *path));
    out
}

/// The first, deepest path whose conditions `passes` accepts, or `None` when none does.
///
/// A path that has children and lists no shot only groups them: when none of them matches it is not the answer,
/// and the walk goes on to its next sibling. Engine rule (#7725): GECK *Camera Paths* says nothing about a path
/// without shots, and answering with one left a kill with no camera whenever its children were all declined.
/// A path with no children and no shot is still an answer (the first-person fallback).
pub(crate) fn select_path(
    paths: &HashMap<u32, CameraPathRecord>,
    passes: &dyn Fn(&CameraPathRecord) -> bool,
) -> Option<u32> {
    let mut children: HashMap<Option<u32>, Vec<&CameraPathRecord>> = HashMap::new();
    for path in paths.values() {
        // A parent that is not a loaded path leaves the path at the top level rather than orphaned.
        let parent = path.parent.filter(|parent| paths.contains_key(parent));
        children.entry(parent).or_default().push(path);
    }
    fn pick(
        node: &CameraPathRecord,
        children: &HashMap<Option<u32>, Vec<&CameraPathRecord>>,
        passes: &dyn Fn(&CameraPathRecord) -> bool,
        depth: usize,
    ) -> Option<u32> {
        // A malformed tree (a cycle) cannot loop: no authored tree is anywhere near this deep.
        if depth > 64 || !passes(node) {
            return None;
        }
        let below = children.get(&Some(node.form_id)).cloned().unwrap_or_default();
        let group = node.shots.is_empty() && !below.is_empty();
        for child in ordered(below) {
            if let Some(found) = pick(child, children, passes, depth + 1) {
                return Some(found);
            }
        }
        (!group).then_some(node.form_id)
    }
    let top = children.get(&None).cloned().unwrap_or_default();
    ordered(top).into_iter().find_map(|root| pick(root, &children, passes, 0))
}

/// The shots `path` lists that carry data, in order. A listed shot with no `DATA`, or one that is not loaded, is
/// skipped: an empty result is the first-person fallback (VATS-PLAY-007).
pub(crate) fn resolve_shots(index: &EsmIndex, path: &CameraPathRecord) -> Vec<VatsShot> {
    path.shots
        .iter()
        .filter_map(|form| {
            let shot = index.camera_shots.get(form)?;
            let data = shot.data.as_ref()?;
            Some(VatsShot {
                form_id: *form,
                global_mult: data.global_time_mult,
                player_mult: data.player_time_mult,
                target_mult: data.target_time_mult,
                max_time: data.max_time,
                view: shot_view(shot.model_path.is_some(), data),
            })
        })
        .collect()
}

// `CAMS` DATA location / target values and flag bits (xEdit FNV `wbCameraShot`; GECK *CameraShot*).
const CAMS_ATTACKER: u32 = 0;
const CAMS_TARGET: u32 = 2;
const CAMS_FOLLOW_LOCATION: u32 = 0x01;
const CAMS_FOLLOW_AIM: u32 = 0x02;
const CAMS_DONT_FOLLOW_BONE: u32 = 0x04;
const CAMS_FIRST_PERSON: u32 = 0x08;

/// The camera a shot authors, or `None` to keep the player's own view: a "First Person Camera" shot ignores its
/// mesh (GECK), a shot with no mesh has no offset, and one placed on or aimed at the projectile has nothing to
/// stand on, since VATS playback fires none.
fn shot_view(has_model: bool, data: &CameraShotData) -> Option<VatsShotView> {
    if !has_model || data.flags & CAMS_FIRST_PERSON != 0 {
        return None;
    }
    let actor = |value| match value {
        CAMS_ATTACKER => Some(VatsShotActor::Attacker),
        CAMS_TARGET => Some(VatsShotActor::Target),
        _ => None,
    };
    let location = actor(data.location)?;
    let percent = data.target_percent_between_actors.filter(|percent| percent.is_finite()).unwrap_or(0.0);
    Some(VatsShotView {
        location,
        aim: actor(data.target)?,
        follow_location: data.flags & CAMS_FOLLOW_LOCATION != 0,
        follow_aim: data.flags & CAMS_FOLLOW_AIM != 0,
        weapon_bone: location == VatsShotActor::Attacker && data.flags & CAMS_DONT_FOLLOW_BONE == 0,
        aim_between: (percent / 100.0).clamp(0.0, 1.0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_plugin::esm::records::CameraShotRecord;

    fn path(form_id: u32, parent: Option<u32>, previous: Option<u32>) -> CameraPathRecord {
        CameraPathRecord {
            form_id,
            editor_id: format!("P{form_id:X}"),
            parent,
            previous,
            zoom_or_flags: None,
            shots: vec![0x900],
            conditions: Vec::new(),
            malformed_conditions: false,
        }
    }

    /// A [`path`] that lists no shot.
    fn bare(form_id: u32, parent: Option<u32>, previous: Option<u32>) -> CameraPathRecord {
        CameraPathRecord { shots: Vec::new(), ..path(form_id, parent, previous) }
    }

    fn tree(list: Vec<CameraPathRecord>) -> HashMap<u32, CameraPathRecord> {
        list.into_iter().map(|path| (path.form_id, path)).collect()
    }

    fn pick(paths: &HashMap<u32, CameraPathRecord>, pass: &[u32]) -> Option<u32> {
        select_path(paths, &|path| pass.contains(&path.form_id))
    }

    /// GECK *Camera Paths*: "the first, deepest path whose conditions are met".
    #[test]
    fn the_first_deepest_matching_path_wins() {
        // A (first top-level), B (second). A has children A1, A2; B has B1.
        let paths = tree(vec![
            path(0xA, None, None),
            path(0xB, None, Some(0xA)),
            path(0xA1, Some(0xA), None),
            path(0xA2, Some(0xA), Some(0xA1)),
            path(0xB1, Some(0xB), None),
        ]);
        assert_eq!(pick(&paths, &[0xA, 0xB, 0xA1, 0xA2, 0xB1]), Some(0xA1), "first sibling, then deepest");
        assert_eq!(pick(&paths, &[0xA, 0xA2]), Some(0xA2), "the first child fails: the next sibling is tried");
        assert_eq!(pick(&paths, &[0xA, 0xB, 0xB1]), Some(0xA), "A matches and none of its children: A, not the later B1");
        assert_eq!(pick(&paths, &[0xB, 0xB1]), Some(0xB1), "A fails entirely: B and its child");
        assert_eq!(pick(&paths, &[0xA1]), None, "a child whose parent fails is never reached");
        assert_eq!(pick(&paths, &[]), None);
    }

    /// The sibling order is the `previous` chain, not form-id order.
    #[test]
    fn siblings_follow_their_previous_chain() {
        // Authored order 0x30, 0x10, 0x20 — the opposite of form-id order.
        let paths = tree(vec![
            path(0x30, None, None),
            path(0x10, None, Some(0x30)),
            path(0x20, None, Some(0x10)),
        ]);
        assert_eq!(pick(&paths, &[0x10, 0x20, 0x30]), Some(0x30));
        assert_eq!(pick(&paths, &[0x10, 0x20]), Some(0x10));
        assert_eq!(pick(&paths, &[0x20]), Some(0x20));
    }

    /// #7725 - several chains in one level: the chain with the lowest head form id is walked to its end, then the
    /// next one. The same rule holds below the top level, and among two paths naming one predecessor.
    #[test]
    fn several_chains_in_a_level_are_walked_lowest_head_first() {
        let order = |list: Vec<CameraPathRecord>| {
            let paths = tree(list);
            ordered(paths.values().collect()).iter().map(|path| path.form_id).collect::<Vec<_>>()
        };
        // Chain 0x10 -> 0x50, and a one-path chain 0x20 with a higher head but a lower id than 0x50.
        let two_chains = vec![path(0x20, None, None), path(0x50, None, Some(0x10)), path(0x10, None, None)];
        assert_eq!(order(two_chains), [0x10, 0x50, 0x20]);
        let fork = vec![path(0x1, None, None), path(0x3, None, Some(0x1)), path(0x2, None, Some(0x1))];
        assert_eq!(order(fork), [0x1, 0x2, 0x3]);
        // A later chain's catch-all does not hide the first chain, at the top or nested.
        let paths = tree(vec![
            path(0x10, None, None),
            path(0x20, None, None),
            path(0x11, Some(0x10), None),
            path(0x12, Some(0x10), None),
        ]);
        assert_eq!(pick(&paths, &[0x10, 0x20, 0x11, 0x12]), Some(0x11));
        assert_eq!(pick(&paths, &[0x20]), Some(0x20), "the second chain is still reached");
    }

    /// #7725 - a path with children and no shot of its own only groups them: with none matching, it is not the
    /// answer and the walk goes on. One with no children and no shot still is (the first-person fallback).
    #[test]
    fn a_group_with_no_matching_child_is_passed_over() {
        // Siblings 0x10 (a group over 0x11), 0x20, 0x30 (no shot, no children).
        let paths = tree(vec![
            bare(0x10, None, None),
            path(0x11, Some(0x10), None),
            path(0x20, None, Some(0x10)),
            bare(0x30, None, Some(0x20)),
        ]);
        assert_eq!(pick(&paths, &[0x10, 0x11, 0x20]), Some(0x11), "a matching child is the answer");
        assert_eq!(pick(&paths, &[0x10, 0x20]), Some(0x20), "the group is passed over");
        assert_eq!(pick(&paths, &[0x10]), None);
        assert_eq!(pick(&paths, &[0x10, 0x30]), Some(0x30), "a childless path is an answer without a shot");
        // Below a path that has a shot, a failed group leaves that path as the answer.
        let nested = tree(vec![path(0x40, None, None), bare(0x41, Some(0x40), None), path(0x42, Some(0x41), None)]);
        assert_eq!(pick(&nested, &[0x40, 0x41]), Some(0x40));
    }

    /// A broken link or a cycle never loses a path or loops.
    #[test]
    fn a_broken_tree_still_resolves() {
        // 0x2's predecessor is not loaded; 0x3 and 0x4 name each other.
        let paths = tree(vec![path(0x2, None, Some(0x99)), path(0x3, None, Some(0x4)), path(0x4, None, Some(0x3))]);
        assert!(pick(&paths, &[0x2]).is_some());
        assert_eq!(pick(&paths, &[0x3]), Some(0x3), "a cycle's members are still reachable");
        // A cycle of parents: neither is top-level, and nothing loops.
        let looped = tree(vec![path(0x5, Some(0x6), None), path(0x6, Some(0x5), None)]);
        assert_eq!(pick(&looped, &[0x5, 0x6]), None);
        // A parent that is not a loaded path leaves the path top-level.
        let orphan = tree(vec![path(0x7, Some(0xDEAD), None)]);
        assert_eq!(pick(&orphan, &[0x7]), Some(0x7));
    }

    fn shot_data(global: f32, player: f32, target: f32, max_time: f32) -> CameraShotData {
        CameraShotData {
            action: 0,
            location: 0,
            target: 0,
            flags: 0,
            player_time_mult: player,
            target_time_mult: target,
            global_time_mult: global,
            max_time,
            min_time: 0.0,
            target_percent_between_actors: None,
            near_target_distance: None,
            location_spring: None,
            target_spring: None,
            rotation_offset: None,
        }
    }

    /// A shot's camera comes from its location, target and flags; a shot with nothing to stand on keeps the
    /// player's own view.
    #[test]
    fn a_shot_view_follows_the_authored_location_target_and_flags() {
        let data = |location, target, flags, percent| CameraShotData {
            location,
            target,
            flags,
            target_percent_between_actors: percent,
            ..shot_data(1.0, 1.0, 1.0, 0.0)
        };
        // `SimpleFrontHit02`: placed on the target, aimed at it, all three follow bits.
        assert_eq!(
            shot_view(true, &data(2, 2, 7, None)),
            Some(VatsShotView {
                location: VatsShotActor::Target,
                aim: VatsShotActor::Target,
                follow_location: true,
                follow_aim: true,
                weapon_bone: false,
                aim_between: 0.0,
            })
        );
        // The attacker's camera hangs from the weapon bone unless "Don't Follow Bone" is set.
        let weapon = shot_view(true, &data(0, 2, 0x20, Some(50.0))).unwrap();
        assert!(weapon.weapon_bone && !weapon.follow_location && !weapon.follow_aim);
        assert_eq!(weapon.aim_between, 0.5);
        assert!(!shot_view(true, &data(2, 0, 0, None)).unwrap().weapon_bone, "only the attacker's");
        assert_eq!(shot_view(true, &data(0, 2, 0x08, None)), None, "first person");
        assert_eq!(shot_view(false, &data(0, 2, 7, None)), None, "no mesh");
        assert_eq!(shot_view(true, &data(1, 1, 7, None)), None, "on the projectile");
        assert_eq!(shot_view(true, &data(0, 1, 7, None)), None, "aimed at the projectile");
    }

    /// VATS-PLAY-007 - a path none of whose shots carry data resolves no shot (the first-person fallback), and the
    /// ones that do carry theirs, in the path's order.
    #[test]
    fn shots_resolve_in_order_and_unusable_ones_are_skipped() {
        let mut index = EsmIndex::default();
        let record = |form_id, data| CameraShotRecord {
            form_id,
            editor_id: String::new(),
            model_path: None,
            data,
            imagespace_modifier: None,
            conditions: Vec::new(),
            malformed_conditions: false,
        };
        index.camera_shots.insert(0x100, record(0x100, Some(shot_data(0.1, 0.5, 2.0, 1.5))));
        index.camera_shots.insert(0x101, record(0x101, None));
        index.camera_shots.insert(0x102, record(0x102, Some(shot_data(1.0, 1.0, 1.0, 0.0))));
        let mut chosen = path(0x1, None, None);
        chosen.shots = vec![0x100, 0x101, 0x999, 0x102];
        let shots = resolve_shots(&index, &chosen);
        assert_eq!(shots.iter().map(|shot| shot.form_id).collect::<Vec<_>>(), [0x100, 0x102]);
        assert_eq!((shots[0].global_mult, shots[0].player_mult, shots[0].target_mult, shots[0].max_time), (0.1, 0.5, 2.0, 1.5));
        chosen.shots = vec![0x101, 0x999];
        assert!(resolve_shots(&index, &chosen).is_empty(), "no usable shot: the first-person fallback");
    }

    /// #7725 - against the shipped trees: a pistol hit that kills can pick a path under an *Is Fatal* condition, one
    /// that does not kill never does, and every pick has a shot to draw. The trees gate paths on `GetRandomPercent`,
    /// so each case is rolled many times; open and cramped surroundings at three ranges.
    ///
    ///   cargo test -p byroredux --bin byroredux a_fatal_hit_reaches -- --ignored --nocapture
    #[test]
    #[ignore = "needs Fallout New Vegas and Fallout 3 game data on disk"]
    fn a_fatal_hit_reaches_the_is_fatal_paths_in_the_shipped_trees() {
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
        use byroredux_plugin::esm::test_paths;
        use byroredux_scripting::vats_context::{query, VatsActionContext, VatsSides};
        use byroredux_scripting::{evaluate_condition_list, ConditionContext};

        const ROLLS: usize = 1000;
        let asks_for_fatal = |condition: &Condition| {
            condition.function_index == 408
                && condition.param_1 == query::IS_FATAL
                && matches!(
                    (condition.comparator, &condition.comparand),
                    (ComparisonOp::Eq | ComparisonOp::Ge, ConditionValue::Literal(value)) if *value == 1.0
                )
        };
        let open = VatsSides { front: 4096.0, left: 4096.0, back: 4096.0, right: 4096.0 };
        // The Prospector Saloon's room around the patron of the live check.
        let cramped = VatsSides { front: 1076.0, left: 236.0, back: 309.0, right: 24.0 };
        for esm in [test_paths::fnv_data_dir().join("FalloutNV.esm"), test_paths::fo3_data_dir().join("Fallout3.esm")] {
            let Ok(bytes) = std::fs::read(&esm) else {
                test_paths::require_or_skip(&esm.display().to_string());
                continue;
            };
            let index = byroredux_plugin::esm::records::parse_esm(&bytes).unwrap();
            for (distance, area_free) in [142.0, 300.0, 800.0].into_iter().flat_map(|d| [(d, open), (d, cramped)]) {
                for fatal in [false, true] {
                    let mut world = byroredux_core::ecs::World::new();
                    world.insert_resource(byroredux_scripting::ScriptGame(byroredux_plugin::esm::reader::GameKind::Fallout3NV));
                    world.insert_resource(byroredux_scripting::StoryManagerRng { state: 1 });
                    world.insert_resource(VatsActionContext {
                        weapon_anim_type: 3,
                        action: 3,
                        target_distance: distance,
                        success: true,
                        fatal,
                        area_free,
                        // Nothing but fixed geometry around the target: it is in view as far as the room goes.
                        target_visible: area_free,
                        ..Default::default()
                    });
                    let player = world.spawn();
                    let context = ConditionContext::for_subject(player).with_camera_target_distance(distance);
                    let passes = |path: &CameraPathRecord| {
                        !path.malformed_conditions && evaluate_condition_list(&path.conditions, &world, &context)
                    };
                    let (mut under_fatal, mut shotless) = (0, std::collections::BTreeSet::new());
                    for _ in 0..ROLLS {
                        let picked = select_path(&index.camera_paths, &passes).and_then(|id| index.camera_paths.get(&id));
                        if picked.is_none_or(|path| resolve_shots(&index, path).is_empty()) {
                            shotless.insert(picked.map(|path| path.editor_id.clone()));
                        }
                        // The picked path or one above it asks for a fatal hit.
                        let mut node = picked;
                        while let Some(path) = node {
                            if path.conditions.iter().any(asks_for_fatal) {
                                under_fatal += 1;
                                break;
                            }
                            node = path.parent.and_then(|parent| index.camera_paths.get(&parent));
                        }
                    }
                    let case = format!("{} distance={distance} right={} fatal={fatal}", esm.display(), area_free.right);
                    assert!(shotless.is_empty(), "{case}: picks with no shot: {shotless:?}");
                    assert_eq!(under_fatal > 0, fatal, "{case}: {under_fatal} of {ROLLS} under Is Fatal");
                }
            }
        }
    }
}
