//! Where a component recipe's materials come from (crafting-support PRD CRFT-TXN-005, interim rule §6.1).
//!
//! A recipe's materials are the loose components the player holds. A shortfall of one component is met by
//! breaking down whole junk items that author it, in the order the inventory stores them, as the CK's
//! `RemoveComponents` does; every component of a broken item beyond the need comes back loose. The engine keeps
//! no workshop stock, so the player's inventory is the only source. The rule is interim until a retail trace
//! (#7664) replaces it.

use super::*;
use std::collections::BTreeMap;

/// A junk item's yield when it is broken down: the loose components (their scrap items) and counts.
pub(crate) type JunkTable = HashMap<u32, Vec<(u32, u32)>>;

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
    for &(component, mut missing) in &short {
        let have = credit.entry(component).or_insert(0);
        let used = (*have).min(missing);
        *have -= used;
        missing -= used;
        // Whole items, in the order the inventory stores them; an item the recipe itself asks for is not broken.
        for &(item, count) in &rows {
            if missing == 0 {
                break;
            }
            let Some(yields) = junk.get(&item).filter(|yields| yields.iter().any(|&(part, _)| part == component)) else {
                continue;
            };
            if demand.iter().any(|&(wanted, _)| wanted == item) {
                continue;
            }
            while missing > 0 && broken.get(&item).copied().unwrap_or(0) < count {
                *broken.entry(item).or_insert(0) += 1;
                for &(part, each) in yields {
                    let slot = credit.entry(part).or_insert(0);
                    *slot = slot.saturating_add(each);
                }
                let have = credit.entry(component).or_insert(0);
                let used = (*have).min(missing);
                *have -= used;
                missing -= used;
            }
        }
        if missing > 0 {
            let loose = spend.get(&component).copied().unwrap_or(0);
            let need = demand.iter().find(|&&(item, _)| item == component).map_or(0, |&(_, need)| need);
            return Err(format!("not enough {} ({loose} of {need})", item_name(world, component)));
        }
    }
    Ok(Sourced {
        spend: spend.into_iter().collect(),
        breakdown: broken.into_iter().collect(),
        returns: credit.into_iter().filter(|&(_, count)| count > 0).collect(),
    })
}
