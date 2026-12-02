//! VATS playback camera selection (VATS-PLAY-003 / -004 / -005): which `CPTH` camera path an attack plays under,
//! and the `CAMS` shots it lists.
//!
//! GECK *Camera Paths*: the paths form a tree ("the hierarchy is important here as a request to the manager
//! returns the first, deepest path whose conditions are met"), each with "the series of camera shots used in the
//! path" and the conditions under which it should play ([`GetVATSValue`](byroredux_scripting::vats_context) among
//! them). The selector walks the siblings of a level in authored order, takes the first whose conditions hold and
//! looks for a deeper match under it; a path none of whose children match is itself the answer.

use crate::components::VatsShot;
use byroredux_plugin::esm::records::{CameraPathRecord, EsmIndex};
use std::collections::HashMap;

/// The siblings of one level in authored order: `previous` names the sibling before (xEdit `CPTH` `ANAM`
/// "Previous Sibling"), so the chain starting at the sibling with no (or an absent) predecessor is the order.
/// Anything the chain does not reach (a broken link) follows in form-id order rather than being lost.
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
                .filter(|(next, path)| !taken[*next] && path.previous == Some(siblings[index].form_id))
                .map(|(next, _)| next),
        );
    }
    out.extend(siblings.iter().enumerate().filter(|(index, _)| !taken[*index]).map(|(_, path)| *path));
    out
}

/// The first, deepest path whose conditions `passes` accepts, or `None` when no top-level path does.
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
        for child in ordered(below) {
            if let Some(found) = pick(child, children, passes, depth + 1) {
                return Some(found);
            }
        }
        Some(node.form_id)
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
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_plugin::esm::records::{CameraShotData, CameraShotRecord};

    fn path(form_id: u32, parent: Option<u32>, previous: Option<u32>) -> CameraPathRecord {
        CameraPathRecord {
            form_id,
            editor_id: format!("P{form_id:X}"),
            parent,
            previous,
            zoom_or_flags: None,
            shots: Vec::new(),
            conditions: Vec::new(),
            malformed_conditions: false,
        }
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
}
