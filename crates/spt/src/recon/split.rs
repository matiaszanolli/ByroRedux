//! The tuning / held-out split of species groups (`TREE-VER-011`). Pure and
//! deterministic: the same inputs give the same split, and nothing is chosen
//! by hand.

use std::collections::{BTreeMap, BTreeSet};

/// Mixed into the ordering hash. Fixed before the first split was generated;
/// changing it re-draws the split, so it must not be tuned.
pub const SALT: &str = "TREE-VER-011";

/// Merge species names that near-copy definitions tie together. Returns, for
/// each input name, the merged group's name: its members joined by `+`.
pub fn link_names(names: &[String], links: &[(usize, usize)]) -> Vec<String> {
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let mut parent: Vec<usize> = (0..names.len()).collect();
    // Equal names are one group whatever their settings.
    let mut first: BTreeMap<&str, usize> = BTreeMap::new();
    let mut all: Vec<(usize, usize)> = links.to_vec();
    for (i, name) in names.iter().enumerate() {
        match first.get(name.as_str()) {
            Some(&j) => all.push((i, j)),
            None => {
                first.insert(name, i);
            }
        }
    }
    for (a, b) in all {
        let (a, b) = (root(&mut parent, a), root(&mut parent, b));
        parent[a] = b;
    }
    let mut members: BTreeMap<usize, BTreeSet<&str>> = BTreeMap::new();
    for (i, name) in names.iter().enumerate() {
        let r = root(&mut parent, i);
        members.entry(r).or_default().insert(name);
    }
    (0..names.len())
        .map(|i| {
            let r = root(&mut parent, i);
            members[&r].iter().copied().collect::<Vec<_>>().join("+")
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Tuning,
    HeldOut,
}

/// One species group to place.
#[derive(Debug, Clone)]
pub struct Group {
    pub name: String,
    /// Groups are balanced within a stratum.
    pub stratum: String,
    /// Definitions in the group.
    pub size: usize,
    /// Why the group must be in the tuning set, if it must.
    pub forced: Option<String>,
}

/// FNV-1a, fixed here so the order never depends on a library's hasher.
pub fn stable_hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Assign every group a side. Forced groups go to tuning. The rest are taken
/// stratum by stratum in hash order, each to the side holding fewer of that
/// stratum's definitions, forced ones included; a tie goes by the hash's low
/// bit. Returns sides in input order.
pub fn assign(groups: &[Group]) -> Vec<Side> {
    let mut sides = vec![Side::Tuning; groups.len()];
    let mut totals: BTreeMap<&str, [usize; 2]> = BTreeMap::new();
    for g in groups.iter().filter(|g| g.forced.is_some()) {
        totals.entry(&g.stratum).or_default()[0] += g.size;
    }
    let mut free: Vec<(&str, u64, usize)> = groups
        .iter()
        .enumerate()
        .filter(|(_, g)| g.forced.is_none())
        .map(|(i, g)| {
            (
                g.stratum.as_str(),
                stable_hash(&format!("{SALT}:{}", g.name)),
                i,
            )
        })
        .collect();
    free.sort_unstable();
    for (stratum, hash, i) in free {
        let count = totals.entry(stratum).or_default();
        let held = match count[0].cmp(&count[1]) {
            std::cmp::Ordering::Greater => true,
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => hash & 1 == 0,
        };
        sides[i] = if held { Side::HeldOut } else { Side::Tuning };
        count[usize::from(held)] += groups[i].size;
    }
    sides
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linking_merges_equal_names_and_near_copies() {
        let names: Vec<String> = ["oak", "maple", "oak", "pine", "maple"]
            .map(String::from)
            .to_vec();
        // The second oak is a near-copy of the second maple.
        let groups = link_names(&names, &[(2, 4)]);
        for i in [0, 1, 2, 4] {
            assert_eq!(groups[i], "maple+oak", "{i}");
        }
        assert_eq!(groups[3], "pine");
    }

    fn group(name: &str, stratum: &str, size: usize, forced: bool) -> Group {
        Group {
            name: name.into(),
            stratum: stratum.into(),
            size,
            forced: forced.then(|| "test".into()),
        }
    }

    #[test]
    fn forced_groups_tune_and_count_toward_their_stratum_balance() {
        let groups = [
            group("forced", "a", 4, true),
            group("b", "a", 2, false),
            group("c", "a", 2, false),
        ];
        assert_eq!(
            assign(&groups),
            [Side::Tuning, Side::HeldOut, Side::HeldOut]
        );
    }

    #[test]
    fn the_split_does_not_depend_on_input_order() {
        let mut groups: Vec<Group> = (0..12)
            .map(|i| group(&format!("g{i}"), ["a", "b"][i % 2], 1 + i % 3, false))
            .collect();
        let sides: BTreeMap<String, Side> = groups
            .iter()
            .map(|g| g.name.clone())
            .zip(assign(&groups))
            .collect();
        groups.reverse();
        for (g, side) in groups.iter().zip(assign(&groups)) {
            assert_eq!(sides[&g.name], side, "{}", g.name);
        }
    }

    #[test]
    fn stable_hash_matches_the_published_fnv1a_vectors() {
        assert_eq!(stable_hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(stable_hash("a"), 0xaf63_dc4c_8601_ec8c);
    }
}
