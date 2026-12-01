//! Fallout: New Vegas recipes — `RCPE` and its category `RCCT` (crafting-support PRD, CRFT-DATA-002).
//!
//! FNV authors no `COBJ`; its recipe format is a category-and-skill list, shown by the
//! `ShowRecipeMenu <category>` command a bench's script runs
//! ([corpus §2](../../../../../../docs/engine/crafting-corpus.md)). Layout from xEdit's
//! `wbDefinitionsFNV.pas` (`RegisterRecordDef(RCPE …)`, `RCCT`), pinned at the commit the corpus names:
//!
//! | sub | meaning |
//! |---|---|
//! | `EDID`, `FULL` | editor id, the recipe's name in the menu |
//! | `CTDA` | visibility conditions: a recipe whose conditions fail is not listed at all |
//! | `DATA` | `{skill: i32 actor value (-1 none), level: u32, category: form (may be NULL), sub-category: form}` |
//! | `RCIL` + `RCQY` | an ingredient, its quantity in the `RCQY` that follows |
//! | `RCOD` + `RCQY` | an output, its quantity in the `RCQY` that follows (a breakdown has several) |
//!
//! A recipe's skill and level are a requirement to *craft*, not to see it (GECK *Recipe Entry*): the
//! consumer lists it and blocks the craft. A recipe with a NULL category is in no menu (GECK: "Recipes with
//! 'NONE' specified for the Category will not be displayed in any in-game crafting menu"); Dead Money has six.

use super::super::common::CommonNamedFields;
use super::super::condition::{push_ctda, ConditionList};
use crate::esm::reader::{FormIdRemap, SubRecord};
use crate::esm::records::common::remap_fid;
use crate::esm::sub_reader::SubReader;

/// One `RCPE` recipe.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RcpeRecord {
    pub form_id: u32,
    pub editor_id: String,
    /// `FULL` — the recipe's name in the menu.
    pub full_name: String,
    /// `DATA` skill — an actor value form (`ActorValueEnum` in xEdit is an index; kept raw) or `-1` for none.
    pub skill: i32,
    /// `DATA` level — the skill level needed to craft it.
    pub level: u32,
    /// `DATA` category — the `RCCT` the recipe shows under; `0` is NULL (in no menu).
    pub category: u32,
    /// `DATA` sub-category — the `RCCT` that groups it within the menu.
    pub sub_category: u32,
    /// `RCIL` / `RCQY` — `(item form, quantity)` in authored order.
    pub ingredients: Vec<(u32, u32)>,
    /// `RCOD` / `RCQY` — `(item form, quantity)` in authored order.
    pub outputs: Vec<(u32, u32)>,
    /// `CTDA` — visibility conditions.
    pub conditions: ConditionList,
}

/// One `RCCT` recipe category.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RcctRecord {
    pub form_id: u32,
    pub editor_id: String,
    pub full_name: String,
    /// `DATA`, raw. xEdit names it "Subcategory" and shows a boolean, but the master authors `0x00`, `0x01`,
    /// `0x3c`, `0x6b`, `0xfe` and `0xff` (a base menu holds `0x3c`, `0x00` and `0xfe`), so it does not tell a
    /// menu from a group: a category is a menu when some recipe names it as its category.
    pub data: u8,
}

pub fn parse_rcct(form_id: u32, subs: &[SubRecord]) -> RcctRecord {
    let common = CommonNamedFields::from_subs_with_remap(subs, &None);
    RcctRecord {
        form_id,
        editor_id: common.editor_id,
        full_name: common.full_name,
        data: subs.iter().find(|sub| &sub.sub_type == b"DATA").and_then(|sub| sub.data.first().copied()).unwrap_or(0),
    }
}

pub fn parse_rcpe(form_id: u32, subs: &[SubRecord], remap: &Option<FormIdRemap>) -> RcpeRecord {
    let common = CommonNamedFields::from_subs_with_remap(subs, remap);
    let mut out = RcpeRecord { form_id, editor_id: common.editor_id, full_name: common.full_name, skill: -1, ..Default::default() };
    // `RCQY` belongs to the `RCIL` or `RCOD` just before it.
    let mut last_list: Option<bool> = None;
    for sub in subs {
        match &sub.sub_type {
            b"DATA" if sub.data.len() >= 16 => {
                let mut r = SubReader::new(&sub.data);
                out.skill = r.u32_or_default() as i32;
                out.level = r.u32_or_default();
                out.category = remap_fid(r.u32_or_default(), remap);
                out.sub_category = remap_fid(r.u32_or_default(), remap);
            }
            b"RCIL" if sub.data.len() >= 4 => {
                out.ingredients.push((remap_fid(SubReader::new(&sub.data).u32_or_default(), remap), 0));
                last_list = Some(true);
            }
            b"RCOD" if sub.data.len() >= 4 => {
                out.outputs.push((remap_fid(SubReader::new(&sub.data).u32_or_default(), remap), 0));
                last_list = Some(false);
            }
            b"RCQY" if sub.data.len() >= 4 => {
                let quantity = SubReader::new(&sub.data).u32_or_default();
                let list = match last_list.take() {
                    Some(true) => &mut out.ingredients,
                    Some(false) => &mut out.outputs,
                    None => continue,
                };
                if let Some(row) = list.last_mut() {
                    row.1 = quantity;
                }
            }
            b"CTDA" | b"CIS1" | b"CIS2" => push_ctda(sub, remap, &mut out.conditions),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::records::test_support::sub;

    fn words(values: &[u32]) -> Vec<u8> {
        values.iter().flat_map(|value| value.to_le_bytes()).collect()
    }

    /// `RecipeBreakdown127mm`'s shape: one ingredient, four outputs, each with its own quantity, in order.
    #[test]
    fn a_breakdown_keeps_every_output_and_quantity() {
        let subs = vec![
            sub(b"EDID", b"RecipeBreakdown127mm\0".to_vec()),
            sub(b"DATA", words(&[39, 60, 0x1000, 0x1001])),
            sub(b"RCIL", words(&[0xAA])),
            sub(b"RCQY", words(&[1])),
            sub(b"RCOD", words(&[0xB1])),
            sub(b"RCQY", words(&[1])),
            sub(b"RCOD", words(&[0xB2])),
            sub(b"RCQY", words(&[10])),
            sub(b"RCOD", words(&[0xB3])),
            sub(b"RCQY", words(&[1])),
            sub(b"RCOD", words(&[0xB4])),
            sub(b"RCQY", words(&[28])),
        ];
        let recipe = parse_rcpe(0x77, &subs, &None);
        assert_eq!((recipe.skill, recipe.level, recipe.category, recipe.sub_category), (39, 60, 0x1000, 0x1001));
        assert_eq!(recipe.ingredients, vec![(0xAA, 1)]);
        assert_eq!(recipe.outputs, vec![(0xB1, 1), (0xB2, 10), (0xB3, 1), (0xB4, 28)]);
        assert_eq!(recipe.editor_id, "RecipeBreakdown127mm");
    }

    /// A NULL category is kept as zero (the recipe is in no menu); a quantity with no list before it is dropped.
    #[test]
    fn a_null_category_is_kept_and_a_stray_quantity_is_ignored() {
        let subs = vec![
            sub(b"RCQY", words(&[5])),
            sub(b"DATA", words(&[u32::MAX, 0, 0, 0x1001])),
            sub(b"RCOD", words(&[0xB1])),
            sub(b"RCQY", words(&[2])),
        ];
        let recipe = parse_rcpe(0x78, &subs, &None);
        assert_eq!((recipe.skill, recipe.category), (-1, 0));
        assert!(recipe.ingredients.is_empty());
        assert_eq!(recipe.outputs, vec![(0xB1, 2)]);
    }

    /// The raw `DATA` byte is kept as authored; it is not a menu flag.
    #[test]
    fn a_category_keeps_its_raw_data_byte() {
        let reload = parse_rcct(1, &[sub(b"EDID", b"ReloadingBenchRecipes\0".to_vec()), sub(b"DATA", vec![0x3c])]);
        assert_eq!((reload.editor_id.as_str(), reload.data), ("ReloadingBenchRecipes", 0x3c));
        assert_eq!(parse_rcct(2, &[sub(b"EDID", b"X\0".to_vec())]).data, 0, "absent reads as zero");
    }
}
