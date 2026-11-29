//! Levels: which settings belong to the trunk, to each branch level and to
//! the leaves (TREE-DEC-003).
//!
//! Each level's settings are one block, bounded by tags 1016 and 1017 and
//! holding 6000–6017 once, trunk first. The last block is the leaf block.
//! The generation values 6010–6012 are stored **one block early**: a level's
//! first generation point, last point and frequency sit in the block before
//! it. In all 159 vanilla files the block count equals tag 1014, no
//! 6000–6017 lies outside a block, and the last block's own three are 0, 1, 0
//! (`docs/tag-census.md`, `docs/phase0-findings.md` V2). That is structural
//! support for the grouping and the offset; it does not verify any name. What
//! a setting the leaf block reuses means there is open (#7460).
//!
//! Frond settings are not per level: tags 13000–14999 describe the one frond
//! component ([`SptScene::frond_entries`]).

use crate::scene::{SptScene, SptValue, TagEntry};
use std::collections::BTreeMap;
use std::ops::RangeInclusive;

/// Tags that open and close one level's settings block.
pub(crate) const LEVEL_OPEN: u32 = 1016;
pub(crate) const LEVEL_CLOSE: u32 = 1017;
/// The tags one level block holds, each once.
pub(crate) const LEVEL_TAGS: RangeInclusive<u32> = 6000..=6017;
/// First generation point, last generation point and frequency: stored in the
/// block before the level they describe.
const GENERATION_TAGS: [u32; 3] = [6010, 6011, 6012];
/// Tags that repeat once per level outside the level blocks. They are matched
/// to levels by order of occurrence, which no corpus check tests.
pub(crate) const PER_LEVEL_BY_ORDER: RangeInclusive<u32> = 15002..=16012;
/// The declared number of levels.
const LEVEL_COUNT_TAG: u32 = 1014;
const FROND_TAGS: RangeInclusive<u32> = 13000..=14999;

/// Group `(tag, item)` pairs into level blocks, trunk first. `None` if a block
/// is nested or unclosed or does not hold each of 6000–6017 exactly once, or
/// if one of those tags occurs outside a block.
pub fn level_blocks<T>(tags: impl IntoIterator<Item = (u32, T)>) -> Option<Vec<BTreeMap<u32, T>>> {
    let mut blocks = Vec::new();
    let mut open: Option<BTreeMap<u32, T>> = None;
    for (tag, item) in tags {
        match tag {
            LEVEL_OPEN => {
                if open.replace(BTreeMap::new()).is_some() {
                    return None;
                }
            }
            LEVEL_CLOSE => {
                let block = open.take()?;
                if !block.keys().copied().eq(LEVEL_TAGS) {
                    return None;
                }
                blocks.push(block);
            }
            tag => match &mut open {
                Some(block) => {
                    if block.insert(tag, item).is_some() {
                        return None;
                    }
                }
                None if LEVEL_TAGS.contains(&tag) => return None,
                None => {}
            },
        }
    }
    open.is_none().then_some(blocks)
}

/// What a level grows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Component {
    /// The trunk (level 0) or a branch level.
    Branch,
    /// The last level.
    Leaf,
}

/// The three generation values of one level, as the file stores them. Their
/// names are leads, and the unit of `frequency` is open (#7460).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Generation {
    pub first: f32,
    pub last: f32,
    pub frequency: f32,
}

/// One level of a definition, with the settings that apply to it.
#[derive(Debug, Clone)]
pub struct Level<'a> {
    pub component: Component,
    /// The level's own block without 6010–6012, which describe the next level.
    settings: BTreeMap<u32, &'a TagEntry>,
    /// From the block before this one. `None` for the trunk, which is not
    /// generated from a parent.
    pub generation: Option<Generation>,
    /// The entries [`generation`](Self::generation) was read from.
    generation_entries: BTreeMap<u32, &'a TagEntry>,
    /// 15002–16012, matched by order of occurrence (untested).
    by_order: BTreeMap<u32, &'a TagEntry>,
}

impl<'a> Level<'a> {
    /// A setting of this level's own block.
    pub fn setting(&self, tag: u32) -> Option<&'a TagEntry> {
        self.settings.get(&tag).copied()
    }

    /// One of 6010–6012 as it applies to this level: the entry in the block
    /// before. `None` for the trunk.
    pub fn generation_setting(&self, tag: u32) -> Option<&'a TagEntry> {
        self.generation_entries.get(&tag).copied()
    }

    /// A per-level setting from outside the blocks, if the file repeats its
    /// tag exactly once per level.
    pub fn setting_by_order(&self, tag: u32) -> Option<&'a TagEntry> {
        self.by_order.get(&tag).copied()
    }
}

impl SptScene {
    /// The definition's levels, trunk first and leaves last. `None` if the
    /// blocks are malformed, fewer than two, or not as many as tag 1014 says.
    pub fn levels(&self) -> Option<Vec<Level<'_>>> {
        let blocks = level_blocks(self.entries.iter().map(|e| (e.tag, e)))?;
        let count = blocks.len();
        let declared = self.entries_with_tag(LEVEL_COUNT_TAG).next()?;
        if count < 2 || declared.value != SptValue::U32(u32::try_from(count).ok()?) {
            return None;
        }

        let mut by_order: Vec<BTreeMap<u32, &TagEntry>> = vec![BTreeMap::new(); count];
        let mut repeats: BTreeMap<u32, Vec<&TagEntry>> = BTreeMap::new();
        for entry in &self.entries {
            if PER_LEVEL_BY_ORDER.contains(&entry.tag) {
                repeats.entry(entry.tag).or_default().push(entry);
            }
        }
        for (tag, entries) in repeats.into_iter().filter(|(_, e)| e.len() == count) {
            for (level, entry) in entries.into_iter().enumerate() {
                by_order[level].insert(tag, entry);
            }
        }

        let generation = |block: &BTreeMap<u32, &TagEntry>| {
            let value = |tag| block.get(&tag).and_then(|e| e.value.as_f32());
            let [first, last, frequency] = GENERATION_TAGS.map(value);
            Some(Generation {
                first: first?,
                last: last?,
                frequency: frequency?,
            })
        };
        let early: Vec<BTreeMap<u32, &TagEntry>> = blocks
            .iter()
            .map(|block| {
                GENERATION_TAGS
                    .iter()
                    .filter_map(|tag| block.get(tag).map(|e| (*tag, *e)))
                    .collect()
            })
            .collect();
        Some(
            blocks
                .into_iter()
                .zip(by_order)
                .enumerate()
                .map(|(i, (mut settings, by_order))| {
                    for tag in GENERATION_TAGS {
                        settings.remove(&tag);
                    }
                    let generation_entries = i
                        .checked_sub(1)
                        .map(|before| early[before].clone())
                        .unwrap_or_default();
                    Level {
                        component: if i + 1 == count {
                            Component::Leaf
                        } else {
                            Component::Branch
                        },
                        settings,
                        generation: generation(&generation_entries),
                        generation_entries,
                        by_order,
                    }
                })
                .collect(),
        )
    }

    /// The settings of the frond component.
    pub fn frond_entries(&self) -> impl Iterator<Item = &TagEntry> {
        self.entries.iter().filter(|e| FROND_TAGS.contains(&e.tag))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(tag: u32, value: SptValue) -> TagEntry {
        TagEntry {
            tag,
            value,
            offset: 0,
        }
    }

    fn float(tag: u32, v: f32) -> TagEntry {
        entry(tag, SptValue::U32(v.to_bits()))
    }

    /// A block whose 6008 is `own` and whose 6010–6012 are `next`.
    fn block(own: f32, next: [f32; 3]) -> Vec<TagEntry> {
        let mut out = vec![entry(LEVEL_OPEN, SptValue::Bare)];
        for tag in LEVEL_TAGS {
            out.push(match tag {
                6008 => float(tag, own),
                6010..=6012 => float(tag, next[(tag - 6010) as usize]),
                _ => entry(tag, SptValue::Bare),
            });
        }
        out.push(entry(LEVEL_CLOSE, SptValue::Bare));
        out
    }

    fn scene(declared: u32, blocks: Vec<Vec<TagEntry>>) -> SptScene {
        let mut entries = vec![entry(LEVEL_COUNT_TAG, SptValue::U32(declared))];
        entries.extend(blocks.into_iter().flatten());
        SptScene {
            entries,
            stop: None,
        }
    }

    fn three_blocks() -> Vec<Vec<TagEntry>> {
        vec![
            block(10.0, [0.1, 0.9, 8.0]),
            block(11.0, [0.2, 0.8, 200.0]),
            block(12.0, [0.0, 1.0, 0.0]),
        ]
    }

    #[test]
    fn generation_values_come_from_the_block_before() {
        let scene = scene(3, three_blocks());
        let levels = scene.levels().expect("levels");
        assert_eq!(
            levels.iter().map(|l| l.component).collect::<Vec<_>>(),
            [Component::Branch, Component::Branch, Component::Leaf]
        );
        let own: Vec<_> = levels
            .iter()
            .map(|l| l.setting(6008).and_then(|e| e.value.as_f32()))
            .collect();
        assert_eq!(own, [Some(10.0), Some(11.0), Some(12.0)]);
        let generated = |first, last, frequency| {
            Some(Generation {
                first,
                last,
                frequency,
            })
        };
        assert_eq!(levels[0].generation, None, "the trunk has no parent");
        assert_eq!(levels[1].generation, generated(0.1, 0.9, 8.0));
        assert_eq!(levels[2].generation, generated(0.2, 0.8, 200.0));
        assert!(
            levels.iter().all(|l| l.setting(6012).is_none()),
            "a level's own 6012 describes the next level"
        );
    }

    #[test]
    fn per_level_tags_outside_the_blocks_attach_by_order_only_when_complete() {
        let mut full = scene(3, three_blocks());
        full.entries.extend((0..3).map(|i| float(15003, i as f32)));
        full.entries.extend((0..2).map(|i| float(16002, i as f32)));
        let levels = full.levels().expect("levels");
        for (i, level) in levels.iter().enumerate() {
            let twist = level.setting_by_order(15003).and_then(|e| e.value.as_f32());
            assert_eq!(twist, Some(i as f32));
            assert!(level.setting_by_order(16002).is_none(), "two of three");
        }
    }

    #[test]
    fn malformed_or_miscounted_blocks_give_no_levels() {
        assert!(scene(2, three_blocks()).levels().is_none(), "1014 says 2");
        assert!(scene(1, vec![block(1.0, [0.0; 3])]).levels().is_none());
        let mut stray = scene(3, three_blocks());
        stray.entries.push(float(6004, 1.0));
        assert!(stray.levels().is_none(), "6004 outside a block");
        let mut unclosed = scene(3, three_blocks());
        unclosed.entries.pop();
        assert!(unclosed.levels().is_none());
    }

    #[test]
    fn frond_entries_are_the_13000_and_14000_bands() {
        let scene = SptScene {
            entries: [12999, 13007, 14008, 15002]
                .map(|tag| entry(tag, SptValue::Bare))
                .to_vec(),
            stop: None,
        };
        let tags: Vec<_> = scene.frond_entries().map(|e| e.tag).collect();
        assert_eq!(tags, [13007, 14008]);
    }
}
