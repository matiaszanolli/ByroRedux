//! Where a component recipe's materials come from (crafting-support PRD CRFT-TXN-005, interim rule §6.1).
//!
//! A recipe's materials are the loose components the player holds. A shortfall is met by breaking down whole junk
//! items, cheapest by the item's own value first, and an item a later pick makes unnecessary is left whole, as the
//! retail traces for #7664 show (corpus §5). A running quest's quest objects are never broken. Retail also draws from the workbench's and the settlement workshop's
//! inventories and leaves a surplus at the bench; the engine keeps neither, so the player's inventory is the only
//! source and every component of a broken item beyond the need comes back to it loose.

use super::*;
use std::collections::BTreeMap;

/// A junk item as a source of components.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Junk {
    /// The item's own value: cheaper junk is broken down first.
    pub(crate) value: u32,
    /// What breaking one down yields: the loose components (their scrap items) and counts.
    pub(crate) yields: Vec<(u32, u32)>,
}

/// Every junk item that can be broken down, by form.
pub(crate) type JunkTable = HashMap<u32, Junk>;

/// What one recipe takes from the inventory: the loose materials, the junk broken down for them, and the
/// components that come back.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct Sourced {
    /// Loose materials spent, ascending by form.
    pub(crate) spend: Vec<(u32, u32)>,
    /// Junk items broken down (whole items), ascending by form.
    pub(crate) breakdown: Vec<(u32, u32)>,
    /// Components returned loose from the broken items, ascending by form.
    pub(crate) returns: Vec<(u32, u32)>,
}

/// Source `demand` (aggregated, ascending) from `player`'s inventory. `Err` names the first material that
/// cannot be met, with the loose count held.
pub(super) fn source(world: &World, player: EntityId, demand: &[(u32, u32)], junk: &JunkTable) -> Result<Sourced, String> {
    // The rows are copied out: the guard is gone before anything else is read.
    let rows: Vec<(u32, u32)> =
        world.get::<Inventory>(player).map_or_else(Vec::new, |inventory| inventory.items.iter().map(|row| (row.base_form_id, row.count)).collect());
    let held = |item: u32| rows.iter().filter(|row| row.0 == item).fold(0u32, |sum, row| sum.saturating_add(row.1));
    let mut spend = BTreeMap::new();
    let mut short: Vec<(u32, u32)> = Vec::new();
    for &(item, need) in demand {
        let loose = held(item).min(need);
        if loose > 0 {
            spend.insert(item, loose);
        }
        if loose < need {
            short.push((item, need - loose));
        }
    }
    let mut broken: BTreeMap<u32, u32> = BTreeMap::new();
    let mut credit: BTreeMap<u32, u32> = BTreeMap::new();
    if !short.is_empty() {
        let kept = byroredux_scripting::quest_object_items(world);
        let breakable = |item: u32| held(item).saturating_sub(kept.get(&item).copied().unwrap_or(0));
        // An item the recipe itself asks for is not broken. The sort is stable, so equal values keep the order the
        // inventory stores them in; retail's order among equal values is not known.
        let mut candidates: Vec<(u32, &Junk)> = Vec::new();
        for &(item, _) in &rows {
            let Some(entry) = junk.get(&item) else {
                continue;
            };
            if !demand.iter().any(|&(wanted, _)| wanted == item) && !candidates.iter().any(|&(seen, _)| seen == item) {
                candidates.push((item, entry));
            }
        }
        candidates.sort_by_key(|&(_, entry)| entry.value);
        let covered = |credit: &BTreeMap<u32, u32>| short.iter().all(|(component, missing)| credit.get(component).is_some_and(|have| have >= missing));
        // Whole items, one at a time, while the item yields something still missing.
        let mut picks: Vec<(u32, &Junk)> = Vec::new();
        for &(item, entry) in &candidates {
            let wanted = |credit: &BTreeMap<u32, u32>| {
                entry.yields.iter().any(|&(part, _)| {
                    short.iter().any(|&(component, missing)| component == part && credit.get(&part).copied().unwrap_or(0) < missing)
                })
            };
            for _ in 0..breakable(item) {
                if !wanted(&credit) {
                    break;
                }
                for &(part, each) in &entry.yields {
                    let slot = credit.entry(part).or_insert(0);
                    *slot = slot.saturating_add(each);
                }
                picks.push((item, entry));
            }
        }
        if let Some(&(component, _)) = short.iter().find(|&&(component, missing)| credit.get(&component).copied().unwrap_or(0) < missing) {
            let loose = spend.get(&component).copied().unwrap_or(0);
            let need = demand.iter().find(|&&(item, _)| item == component).map_or(0, |&(_, need)| need);
            return Err(format!("not enough {} ({loose} of {need})", item_name(world, component)));
        }
        // Leave whole what the other picks make unnecessary, cheapest first.
        for (item, entry) in picks {
            let mut without = credit.clone();
            for &(part, each) in &entry.yields {
                let slot = without.entry(part).or_insert(0);
                *slot = slot.saturating_sub(each);
            }
            if covered(&without) {
                credit = without;
            } else {
                *broken.entry(item).or_insert(0) += 1;
            }
        }
        for &(component, missing) in &short {
            if let Some(have) = credit.get_mut(&component) {
                *have = have.saturating_sub(missing);
            }
        }
    }
    Ok(Sourced {
        spend: spend.into_iter().collect(),
        breakdown: broken.into_iter().collect(),
        returns: credit.into_iter().filter(|&(_, count)| count > 0).collect(),
    })
}
