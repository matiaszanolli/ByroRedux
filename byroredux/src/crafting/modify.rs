//! Fallout 4 modification: installing an object modification (`OMOD`) on one held weapon or armor
//! (crafting-support PRD CRFT-GATE-005, CRFT-TXN-006; design §8).
//!
//! The selector is the **selected copy**, not a bench keyword. A modification recipe is offered for a copy when
//! the `OMOD`'s form type is the item's record type, its attach point is one of the copy's attach points (the item's
//! `APPR`, and those its installed modifications open), every keyword in the modification's association list is
//! among the keywords the copy carries (the item's `KWDA` with its installed modifications' additions and removals
//! applied), and the recipe's conditions pass with that copy as the modded item
//! ([`byroredux_scripting::modded_item`]). Sources: corpus §5.
//!
//! Interim rules (§6.1, #7665): a mod fills one slot, so installing over the one already in that attach point is a
//! swap and returns the replaced mod's loose item when the record authors one; a mod is never removed without a
//! replacement; only the selected copy changes, and a stack is split first.
//!
//! Modelled stat effects: a weapon's `Attack Damage` ([`weapon_damage`], corpus §6, #7788) and an armor's weight
//! ([`armor_weight`], #7658). Not modelled: any other property an `OMOD` changes (an armor's rating, the rest of
//! a weapon's) and the template
//! modifications a base record starts with (`OBTE`); a stock modification is therefore not known to be replaced. The attachment of a mod's model is [Hand Equipment](../../../docs/engine/hand-equipment.md)'s.

use super::{CraftingBook, Moddable};
use byroredux_core::ecs::components::{ItemInstanceId, ItemStack};
use byroredux_core::ecs::resources::ItemInstancePool;
use byroredux_core::ecs::world::World;
use byroredux_plugin::esm::records::SummedEdit;

/// What installing one modification on one held copy would do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ModifyPlan {
    /// The inventory row holding the copy.
    pub(crate) stack: usize,
    /// That row's own state. With the row it names the selected copy, so a confirmation refuses another one that
    /// moved into the row (CRFT-GATE-005).
    pub(crate) instance: Option<ItemInstanceId>,
    /// The `OMOD` installed.
    pub(crate) omod: u32,
    /// The installed modification in the same attach point, which the new one replaces.
    pub(crate) replaces: Option<u32>,
    /// The loose item the replaced modification returns, 0 when none or when it authors none.
    pub(crate) returns: u32,
}

/// One held copy that takes a modification, with what the conditions read about it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Candidate {
    pub(crate) plan: ModifyPlan,
    /// The keywords the copy carries with its installed modifications: what `ModdedItemHasKeyword` reads.
    pub(crate) keywords: Vec<u32>,
}

/// The modifications installed on a row's copy, in installed order.
pub(crate) fn installed(world: &World, row: &ItemStack) -> Vec<u32> {
    let Some(id) = row.instance else { return Vec::new() };
    world.try_resource::<ItemInstancePool>().and_then(|pool| pool.get(id).map(|instance| instance.mods.clone())).unwrap_or_default()
}

/// A weapon copy's damage with its installed modifications: `base * (1 + the sum of their Attack Damage Value 1)`.
///
/// The CK defines Mul+Add as "multiplies the value against the base value and then adds to the base value"; the
/// several modifications on one item summing is a community-level rule (corpus §6, #7788).
/// A modification whose `Attack Damage` row is not a float MUL+ADD with Value 2 = 0 has no sourced rule, so the
/// whole item keeps its authored damage. A weapon's stock modifications (`OBTE`) are not read: of the 113 shipped
/// weapons with a template, one stock modification carries a damage row.
pub(crate) fn weapon_damage(world: &World, row: &ItemStack, base: f32) -> f32 {
    let mods = installed(world, row);
    if mods.is_empty() {
        return base;
    }
    let Some(book) = world.try_resource::<CraftingBook>() else { return base };
    summed(base, mods.iter().filter_map(|form| book.object_mods.get(form).map(|omod| omod.attack_damage)))
}

/// An armor copy's weight with its installed modifications, by the same sum as [`weapon_damage`]. No shipped
/// armor's stock modifications change weight (0 of 250 templates), so the installed ones are the whole sum. A
/// weapon copy keeps its authored weight: no `Weight` edit is read for a weapon modification.
///
/// It takes the pool and book the caller already holds, so a weight total over an inventory acquires each once,
/// and the pool before the `Inventory` it is reading (the save path's order).
pub(crate) fn armor_weight(pool: Option<&ItemInstancePool>, book: Option<&CraftingBook>, row: &ItemStack, base: f32) -> f32 {
    let (Some(pool), Some(book)) = (pool, book) else { return base };
    let Some(instance) = row.instance.and_then(|id| pool.get(id)) else { return base };
    summed(base, instance.mods.iter().filter_map(|form| book.object_mods.get(form).map(|omod| omod.armor_weight)))
}

/// `base * (1 + the sum of the edits' fractions)`, or `base` when any edit has no sourced rule.
fn summed(base: f32, edits: impl Iterator<Item = SummedEdit>) -> f32 {
    let mut grown = 0.0;
    for edit in edits {
        match edit {
            SummedEdit::None => {}
            SummedEdit::Multiply(fraction) => grown += fraction,
            SummedEdit::Unmodeled => return base,
        }
    }
    (base * (1.0 + grown)).max(0.0)
}

/// The keywords a copy carries: its base record's, plus those its installed modifications add, minus those they
/// remove, in installed order.
fn keywords_with(book: &CraftingBook, base: &Moddable, mods: &[u32]) -> Vec<u32> {
    let mut keywords = base.keywords.clone();
    for omod in mods.iter().filter_map(|form| book.object_mods.get(form)) {
        keywords.retain(|keyword| !omod.removed_keywords.contains(keyword));
        for &added in &omod.added_keywords {
            if !keywords.contains(&added) {
                keywords.push(added);
            }
        }
    }
    keywords
}

/// Whether `omod` can be installed on the copy in `row`, structurally: its class, attach point and association
/// keywords. `Err` names the first thing that does not hold.
pub(crate) fn candidate(world: &World, book: &CraftingBook, omod: u32, stack: usize, row: &ItemStack) -> Result<Candidate, String> {
    let record = book.object_mods.get(&omod).ok_or("not a modification")?;
    let base = book.moddable.get(&row.base_form_id).ok_or("that item takes no modifications")?;
    if base.class != record.form_type {
        return Err("that modification is for another kind of item".to_owned());
    }
    let mods = installed(world, row);
    // The attach points a copy has: the item's own, and those the modifications it carries open.
    let has_slot = |slot: u32| {
        base.slots.contains(&slot)
            || mods.iter().filter_map(|form| book.object_mods.get(form)).any(|installed| installed.attach_parent_slots.contains(&slot))
    };
    if !has_slot(record.attach_point) {
        return Err("that item has no place for it".to_owned());
    }
    if mods.contains(&omod) {
        return Err("it is already installed".to_owned());
    }
    let keywords = keywords_with(book, base, &mods);
    if let Some(missing) = record.target_keywords.iter().find(|keyword| !keywords.contains(keyword)) {
        return Err(format!("that item lacks the {missing:08X} association"));
    }
    let replaces = mods.iter().copied().find(|form| book.object_mods.get(form).is_some_and(|installed| installed.attach_point == record.attach_point));
    let returns = replaces.and_then(|form| book.object_mods.get(&form)).map_or(0, |replaced| replaced.loose_item);
    Ok(Candidate { plan: ModifyPlan { stack, instance: row.instance, omod, replaces, returns }, keywords })
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_removed_keyword_leaves_the_copy_and_an_added_one_joins_it() {
        let mut book = CraftingBook::default();
        let mut mods = std::collections::HashMap::new();
        mods.insert(
            1,
            byroredux_plugin::esm::records::ObjectModRecord { added_keywords: vec![20, 10], removed_keywords: vec![11], ..Default::default() },
        );
        book.object_mods = std::sync::Arc::new(mods);
        let base = Moddable { class: *b"ARMO", keywords: vec![10, 11], slots: vec![] };
        assert_eq!(keywords_with(&book, &base, &[1]), vec![10, 20]);
        assert_eq!(keywords_with(&book, &base, &[]), vec![10, 11]);
    }
}
