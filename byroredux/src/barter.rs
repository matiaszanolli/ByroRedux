//! Barter sessions share merchant stock, pricing, and inventory transfers.
//! Fallout 3/New Vegas use the placed actor's `XMRC` and the Barter skill.
//!
//! **Vendors.** A Skyrim / Fallout 4 `FACT` names its "Merchant Container"
//! (`VENC`, a `REFR`) and its "Vendor Buy/Sell List" (`VEND`, an `FLST`);
//! `VENV`'s "Not/Sell Buy" flag (FO4: "Buy/Sell Everything Not In List?")
//! makes the list name what the vendor does *not* trade. The vendor sells what
//! its container holds, gold included, and buys the player's items the list
//! admits: an item matches by its own FormID or by one of its `KWDA` keywords.
//!
//! **Prices.** UESP *Skyrim:Speech* §Prices:
//!
//! ```text
//! price factor = fBarterMax - (fBarterMax - fBarterMin) * min(skill, 100) / 100
//! buy price    = round(value * buy modifier * price factor)
//! sell price   = round(value * sell modifier / price factor)
//! ```
//!
//! with Skyrim.esm's fBarterMax 3.3 / fBarterMin 2.0 and the modifiers the
//! perks' *Mod Buy Prices* (8) / *Mod Sell Prices* (60) entry points compose
//! from 1.0 (vanilla `Haggling*` / `Allure` condition tab 1 on the vendor,
//! `crates/plugin/examples/perk_entry_census.rs`). Fallout 4 is the same
//! shape over Charisma (Fallout wiki *Charisma (Fallout 4)*: "Buying Price
//! Modifier = 3.50 - Charisma × 0.15", the selling modifier its reciprocal),
//! i.e. Fallout4.esm's fBarterMax 3.5 / fBarterMin 2.0 over Charisma / 10,
//! uncapped. "The minimum purchase price is 120% of the item's value and the
//! maximum selling price is 80%": Fallout4.esm's `fBarterBuyMax` 1.2 and
//! `fBarterSellMax` 0.8; Skyrim's executable carries the same pair as
//! `fBarterBuyMin` 1.05 / `fBarterSellMax` 0.95, applied the same way.
//!
//! **Stock.** A merchant container usually sits in a holding cell that is not
//! loaded. Its contents then live in the reference's parked state
//! ([`crate::cell_loader::reference_state`]): the session stands an entity in
//! for the chest under the chest's own FormID, seeds it from the `CONT` and
//! the parked row exactly as a cell load would, and parks it again when the
//! menu closes — so the stock a later cell load restores is the stock the
//! player traded with.
//!
//! Fallout 3/New Vegas stage individual inventory rows and price each copy by
//! its condition. Skyrim and Fallout 4 group their offers by base form.
//! Vendor hours and radius, stolen-goods rules, restocking, and Fallout 4 perk
//! prices remain open.

use std::collections::{HashMap, HashSet};

use byroredux_core::character::BarterModel;
use byroredux_core::ecs::components::{FactionRanks, FormIdComponent, Inventory};
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::{Resource, World};
use byroredux_core::form_id::FormIdPool;
use byroredux_plugin::esm::records::{EsmIndex, VendorData};
use byroredux_scripting::condition::{evaluate_function, ConditionFunction};

mod cart;
mod fallout;
pub(crate) use cart::{BarterCart, TradeSide, apply_cart};

// Gold (Skyrim `Gold001`) and caps (Fallout 4 `Caps001`).
use byroredux_scripting::guards::CURRENCY_FORM as CURRENCY;

/// The load order's vendors and price rules. `NOT_SAVED_BY_DESIGN`: rebuilt
/// from the records every boot.
#[derive(Debug, Clone)]
pub(crate) struct BarterRules {
    /// The actor value prices scale with (Speechcraft / Charisma).
    skill: u32,
    /// The skill value that reaches `barter_min`.
    skill_scale: f32,
    /// Skyrim: "skill levels over 100 have no effect".
    skill_cap: Option<f32>,
    barter_max: f32,
    barter_min: f32,
    /// Purchase price floor, a multiple of the item's value.
    buy_floor: f32,
    buy_minimum: u32,
    /// Sale price ceiling, a multiple of the item's value.
    sell_ceiling: f32,
    /// The (buy, sell) perk entry points, where the game's are decoded.
    perk_hooks: Option<(u8, u8)>,
    /// Vendor faction → its merchant data.
    vendors: HashMap<u32, VendorData>,
    /// Merchant container `REFR` → its base `CONT`.
    containers: HashMap<u32, u32>,
    /// `VEND` lists' entries.
    lists: HashMap<u32, HashSet<u32>>,
    /// Item → its keywords.
    item_keywords: HashMap<u32, Vec<u32>>,
    fallout: Option<FalloutTrade>,
}

#[derive(Debug, Clone)]
struct FalloutTrade {
    stock: HashMap<u32, u32>,
    buy_base: f32,
    buy_mult: f32,
    sell_base: f32,
    sell_mult: f32,
    condition_value: fallout::ConditionValue,
}

impl FalloutTrade {
    fn prices(&self, value: u32, skill: f32, discount: i32) -> (u32, u32) {
        if discount == 100 {
            return (0, 0);
        }
        let skill = skill.clamp(0.0, 100.0) / 100.0;
        let adjustment = discount as f32 / 100.0;
        let buy = (self.buy_base + skill * self.buy_mult).max(1.0) * (1.0 - adjustment);
        let sell = (self.sell_base + skill * self.sell_mult).min(1.0) * (1.0 + adjustment);
        let value = value as f32;
        ((value * buy).round() as u32, (value * sell).round() as u32)
    }
}

impl Resource for BarterRules {}

impl BarterRules {
    pub(crate) fn from_index(index: &EsmIndex) -> Option<Self> {
        // #5921 / #7550 — the price path and its numbers are the character profile's row: executable
        // defaults, overridden by the masters' GMSTs. Nothing here asks which game is loaded.
        let model = index
            .character_rules
            .barter()?
            .with_gmst(|name| index.game_setting_float(name));
        let (factor, lines) = match model {
            BarterModel::PriceFactor(factor) => (Some(factor), None),
            BarterModel::SkillLines(lines) => (None, Some(lines)),
        };
        let cells = &index.cells;
        let placements = || cells.cells.values()
            .chain(cells.exterior_cells.values().flat_map(HashMap::values))
            .chain(cells.worldspace_persistent_cells.values())
            .flat_map(|cell| &cell.references);
        let fallout = lines.map(|lines| FalloutTrade {
            stock: placements().filter_map(|placed| Some((placed.form_id, placed.merchant_container?))).collect(),
            buy_base: lines.buy_base,
            buy_mult: lines.buy_mult,
            sell_base: lines.sell_base,
            sell_mult: lines.sell_mult,
            condition_value: fallout::ConditionValue {
                base: lines.condition_base,
                multiplier: lines.condition_mult,
                exponent: lines.condition_exponent,
            },
        });
        let vendors: HashMap<u32, VendorData> = index
            .factions
            .values()
            .filter_map(|faction| Some((faction.form_id, faction.vendor.clone()?)))
            .filter(|(_, vendor)| vendor.container != 0)
            .collect();
        let mut wanted: HashSet<u32> = vendors.values().map(|vendor| vendor.container).collect();
        wanted.extend(fallout.iter().flat_map(|legacy| legacy.stock.values().copied()));
        let containers = placements().filter(|placed| wanted.contains(&placed.form_id))
            .map(|placed| (placed.form_id, placed.base_form_id)).collect();
        let lists = vendors
            .values()
            .filter(|vendor| vendor.buy_sell_list != 0)
            .filter_map(|vendor| {
                let list = index.form_lists.get(&vendor.buy_sell_list)?;
                Some((list.form_id, list.entries.iter().copied().collect()))
            })
            .collect();
        let item_keywords = index
            .items
            .values()
            .filter(|item| !item.common.keywords.is_empty())
            .map(|item| (item.form_id, item.common.keywords.clone()))
            .collect();
        // The price-factor fields are unused on the skill-lines path.
        Some(Self {
            skill: index.actor_value_form_id(model.skill())?,
            skill_scale: factor.map_or(100.0, |factor| factor.skill_scale),
            skill_cap: factor.and_then(|factor| factor.skill_cap),
            barter_max: factor.map_or(1.0, |factor| factor.barter_max),
            barter_min: factor.map_or(1.0, |factor| factor.barter_min),
            buy_floor: factor.map_or(1.0, |factor| factor.buy_floor),
            buy_minimum: factor.map_or(0, |factor| factor.minimum_price),
            sell_ceiling: factor.map_or(1.0, |factor| factor.sell_ceiling),
            perk_hooks: factor.and_then(|factor| factor.perk_hooks),
            vendors,
            containers,
            lists,
            item_keywords,
            fallout,
        })
    }

    /// The price factor at `skill`.
    fn price_factor(&self, skill: f32) -> f32 {
        let skill = self.skill_cap.map_or(skill, |cap| skill.min(cap)).max(0.0);
        self.barter_max - (self.barter_max - self.barter_min) * skill / self.skill_scale
    }

    /// What the player pays for an item worth `value`.
    fn buy_price(&self, value: u32, factor: f32, modifier: f32) -> u32 {
        let value = value as f32;
        ((value * modifier * factor).round().max((value * self.buy_floor).round()) as u32)
            .max(self.buy_minimum)
    }

    /// What the player is paid for an item worth `value`.
    fn sell_price(&self, value: u32, factor: f32, modifier: f32) -> u32 {
        let value = value as f32;
        (value * modifier / factor)
            .round()
            .min((value * self.sell_ceiling).round()) as u32
    }

    /// Whether `vendor` buys `item`.
    fn buys(&self, vendor: &VendorData, item: u32) -> bool {
        let in_list = self.lists.get(&vendor.buy_sell_list).is_some_and(|list| {
            list.contains(&item)
                || self
                    .item_keywords
                    .get(&item)
                    .is_some_and(|keywords| keywords.iter().any(|k| list.contains(k)))
        });
        in_list != vendor.everything_not_in_list
    }
}

/// Install (or remove) [`BarterRules`]; returns how many vendor factions.
pub(crate) fn install_barter_rules(world: &mut World, index: &EsmIndex) -> usize {
    match BarterRules::from_index(index) {
        Some(rules) => {
            let count = rules.fallout.as_ref().map_or(rules.vendors.len(), |legacy| legacy.stock.len());
            world.insert_resource(rules);
            count
        }
        None => {
            world.remove_resource::<BarterRules>();
            0
        }
    }
}

/// The open barter: the vendor, its faction, and the entity holding its
/// stock (the merchant container, or a stand-in for an unloaded one).
#[derive(Debug, Clone, Copy)]
struct BarterSession {
    vendor: EntityId,
    faction: Option<u32>,
    stock: EntityId,
    stand_in: bool,
    discount: i32,
}

/// The barter session in progress. `NOT_SAVED_BY_DESIGN`: player save
/// ingresses are blocked while the page is open; a console save taken then
/// captures the stand-in merchant container, which loads back as an unresolved
/// row that `park_unresolved_snapshot_rows` parks (#5054).
#[derive(Debug, Default)]
pub(crate) struct ActiveBarter(Option<BarterSession>);

impl Resource for ActiveBarter {}

impl ActiveBarter {
    /// Whether a barter session is in progress.
    pub(crate) fn is_open(&self) -> bool {
        self.0.is_some()
    }
}

/// Open a barter session with `vendor`'s merchant faction.
pub(crate) fn begin_barter(world: &mut World, vendor: EntityId, discount: i32) -> Result<(), &'static str> {
    end_barter(world);
    // #5867 — no trading with a corpse, a fighter or an unconscious vendor
    // (a dead speaker's OnEnd fragment can reach `ShowBarterMenu`).
    if let Some(reason) = crate::systems::npc_dialogue::npc_refuses_dialogue(world, vendor) {
        return Err(reason);
    }
    let (faction, container) = {
        let rules = world
            .try_resource::<BarterRules>()
            .ok_or("this game has no barter rules")?;
        if let Some(fallout) = &rules.fallout {
            let form = byroredux_scripting::obscript_state::reference_form(world, vendor).ok_or("vendor has no placed reference")?;
            (None, fallout.stock.get(&form).copied())
        } else {
            let ranks = world.get::<FactionRanks>(vendor).ok_or("not a vendor")?;
            ranks.0.iter().find_map(|(faction, _)| Some((Some(*faction), Some(rules.vendors.get(faction)?.container))))
                .ok_or("not a vendor")?
        }
    };
    let (stock, stand_in) = match container {
        Some(container) => match byroredux_scripting::condition::resolve_entity_by_global_form_id(world, container) {
            Some(stock) => (stock, false),
            None => (stand_in_container(world, container)?, true),
        },
        // Script-opened vendors may offer their own inventory without an XMRC.
        None => (vendor, false),
    };
    if Some(stock) == crate::systems::PlayerEntity::get(world) || world.get::<Inventory>(stock).is_none() {
        return Err("merchant has no stock inventory");
    }
    world.init_resource::<ActiveBarter>();
    world.resource_mut::<ActiveBarter>().0 = Some(BarterSession {
        vendor,
        faction,
        stock,
        stand_in,
        discount,
    });
    Ok(())
}

/// Stand an entity in for the unloaded merchant container `container`: its
/// own FormID, its `CONT` contents, then its parked state, as a cell load
/// would attach them.
fn stand_in_container(world: &mut World, container: u32) -> Result<EntityId, &'static str> {
    let base = world
        .try_resource::<BarterRules>()
        .and_then(|rules| rules.containers.get(&container).copied())
        .ok_or("merchant container not placed")?;
    let pair = world
        .try_resource::<crate::cell_loader::load_order::GlobalFormIdResolver>()
        .and_then(|resolver| resolver.resolve(container))
        .ok_or("merchant container outside the load order")?;
    let index = world
        .try_resource::<crate::cell_loader::LoadedCellIndex>()
        .map(|index| std::sync::Arc::clone(&index.0))
        .ok_or("no record index")?;
    world.init_resource::<FormIdPool>();
    let id = world.resource_mut::<FormIdPool>().intern(pair);
    let entity = world.spawn();
    world.insert(entity, FormIdComponent(id));
    if !crate::cell_loader::references::attach_container_inventory(world, entity, base, &index) {
        world.despawn(entity);
        return Err("merchant container has no CONT record");
    }
    Ok(entity)
}

/// Close the barter session, parking a stand-in's stock again.
pub(crate) fn end_barter(world: &mut World) {
    let Some(session) = world
        .try_resource_mut::<ActiveBarter>()
        .and_then(|mut active| active.0.take())
    else {
        return;
    };
    if session.stand_in {
        crate::cell_loader::reference_state::capture(world, &[session.stock]);
        crate::cell_loader::unload::release_victim_item_instances(world, &[session.stock]);
        world.despawn(session.stock);
    }
}

fn session(world: &World) -> Option<BarterSession> {
    world
        .try_resource::<ActiveBarter>()
        .and_then(|active| active.0)
}

pub(crate) fn stock_entity(world: &World) -> Option<EntityId> {
    session(world).map(|session| session.stock)
}

pub(crate) fn trade_quote(
    world: &World,
    side: TradeSide,
    item: &byroredux_native_ui::BarterItemView,
    count: u32,
) -> Result<(), std::borrow::Cow<'static, str>> {
    let cart = BarterCart::single(side, item, count).ok_or("The selected quantity is unavailable.")?;
    let total = i128::from(item.price) * i128::from(count);
    apply_cart(world, &cart, if side == TradeSide::Buy { total } else { -total })
}

/// Item counts by base form, in first-held order.
fn grouped(world: &World, entity: EntityId) -> Vec<(u32, u32)> {
    let mut rows: Vec<(u32, u32)> = Vec::new();
    if let Some(inventory) = world.get::<Inventory>(entity) {
        for stack in inventory.items.iter().filter(|stack| stack.count > 0) {
            match rows
                .iter_mut()
                .find(|(form, _)| *form == stack.base_form_id)
            {
                Some(row) => row.1 = row.1.saturating_add(stack.count),
                None => rows.push((stack.base_form_id, stack.count)),
            }
        }
    }
    rows
}

/// The session's (price factor, buy modifier, sell modifier).
fn price_terms(
    world: &World,
    rules: &BarterRules,
    player: EntityId,
    vendor: EntityId,
) -> (f32, f32, f32) {
    let skill = evaluate_function(
        ConditionFunction::GetActorValue,
        &byroredux_plugin::esm::records::condition::Condition {
            param_1: rules.skill,
            ..Default::default()
        },
        player,
        world,
    );
    let (buy, sell) = rules.perk_hooks.map_or((1.0, 1.0), |(buy, sell)| {
        let subjects = [Some(vendor)];
        (
            byroredux_scripting::perk_entry_points::compose_entry_point(
                world, player, buy, 1.0, &subjects,
            ),
            byroredux_scripting::perk_entry_points::compose_entry_point(
                world, player, sell, 1.0, &subjects,
            ),
        )
    });
    (skill, buy, sell)
}

/// The barter page's view of the open session.
pub(crate) fn snapshot(world: &World) -> Option<byroredux_native_ui::BarterSnapshot> {
    let session = session(world)?;
    let player = crate::systems::PlayerEntity::get(world)?;
    let rules = world.try_resource::<BarterRules>()?;
    let vendor_data = session.faction.and_then(|faction| rules.vendors.get(&faction));
    let (skill, buy_mod, sell_mod) = price_terms(world, &rules, player, session.vendor);
    let factor = rules.price_factor(skill);
    let prices = |value| match &rules.fallout {
        Some(fallout) => fallout.prices(value, skill, session.discount),
        None => (rules.buy_price(value, factor, buy_mod), rules.sell_price(value, factor, sell_mod)),
    };
    let catalog = world.try_resource::<crate::inventory::InventoryCatalog>()?;
    let view = |form: u32, count: u32, price: u32, stack| {
        let name = catalog
            .sdk_metadata(form)
            .map_or_else(|| format!("{form:08X}"), |item| item.name().to_owned());
        byroredux_native_ui::BarterItemView {
            form_id: form,
            name,
            count,
            price,
            stack,
        }
    };
    let value = |form: u32| catalog.sdk_metadata(form).map(|item| item.value());
    let index = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone());
    let vendor_base = byroredux_scripting::relationships::actor_base(world, session.vendor);
    let services = vendor_base.and_then(|base| fallout::services(index.as_deref()?, base));
    let fallout_rows = |legacy: &FalloutTrade, entity, buy: bool| {
        use byroredux_core::ecs::components::InventoryIndex;
        use byroredux_core::ecs::resources::ItemInstancePool;
        let inventory = world.get::<Inventory>(entity).map(|inventory| inventory.items.clone()).unwrap_or_default();
        let pool = world.try_resource::<ItemInstancePool>();
        inventory.into_iter().enumerate().filter_map(|(row, stack)| {
            let form = stack.base_form_id;
            if form == CURRENCY || stack.count == 0 {
                return None;
            }
            if let Some(item) = index.as_ref().and_then(|index| index.items.get(&form))
                && ((buy && !fallout::sells(services, item)) || (!buy && (item.common.non_playable || item.common.quest_item)))
            {
                return None;
            }
            let condition = stack.instance.and_then(|id| pool.as_ref()?.get(id)?.condition);
            let value = legacy.condition_value.apply(value(form)?, condition);
            let (bid, ask) = legacy.prices(value, skill, session.discount);
            let mut item = view(form, stack.count, if buy { bid } else { ask }, Some((InventoryIndex(u32::try_from(row).ok()?), stack)));
            if let Some(condition) = condition {
                item.name = format!("{} ({:.0}%)", item.name, condition * 100.0);
            }
            Some(item)
        }).collect()
    };
    let (buy, sell) = if let Some(legacy) = &rules.fallout {
        (fallout_rows(legacy, session.stock, true), fallout_rows(legacy, player, false))
    } else {
    // The restriction is on what the player gives up: a vendor's own quest-flagged stock can still be bought.
    let buy = grouped(world, session.stock)
        .into_iter()
        .filter(|(form, _)| *form != CURRENCY)
        .filter(|(form, _)| !index.as_deref().is_some_and(|index| crate::inventory::non_playable_item(index, *form)))
        .filter_map(|(form, count)| {
            Some(view(
                form,
                count,
                prices(value(form)?).0,
                None,
            ))
        })
        .collect();
    let sell = grouped(world, player)
        .into_iter()
        .filter(|(form, _)| *form != CURRENCY && vendor_data.is_none_or(|vendor| rules.buys(vendor, *form)))
        .filter(|(form, _)| crate::inventory::item_transfer_restriction(world, *form).is_none())
        .filter_map(|(form, count)| {
            Some(view(
                form,
                count,
                prices(value(form)?).1,
                None,
            ))
        })
        .collect();
    (buy, sell)
    };
    let vendor_name = vendor_base
        .and_then(|base| {
            world
                .try_resource::<byroredux_scripting::MessageCatalog>()?
                .display_name(base)
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "Merchant".to_owned());
    Some(byroredux_native_ui::BarterSnapshot {
        vendor_name,
        player_gold: world.get::<Inventory>(player).map_or(0, |inventory| inventory.count_of(CURRENCY)),
        vendor_gold: world.get::<Inventory>(session.stock).map_or(0, |inventory| inventory.count_of(CURRENCY)),
        buy,
        sell,
    })
}

fn labels(world: &World) -> byroredux_core::ui_labels::UiLabels {
    world.try_resource::<byroredux_core::ui_labels::UiLabels>().map(|labels| labels.clone()).unwrap_or_default()
}

/// Buy or sell one item; `Err` says why the trade was refused. The two refusals the player
/// sees in a vanilla barter menu read the game's own text (GUI-PAGE-005: `sItemTooExpensive` /
/// `sNotEnoughCaps`, `sNotEnoughVendorGold` / `sMerchantNoGold`, filled with the price and the
/// purse); the rest are engine wording.
pub(crate) fn apply_action(
    world: &World,
    action: byroredux_native_ui::BarterAction,
) -> Result<(), std::borrow::Cow<'static, str>> {
    use byroredux_native_ui::BarterAction;
    let snapshot = snapshot(world).ok_or("no barter in progress")?;
    let session = session(world).ok_or("no barter in progress")?;
    let player = crate::systems::PlayerEntity::get(world).ok_or("no player")?;
    match action {
        BarterAction::TradeStack { buy, index, stack } => {
            let side = if buy { TradeSide::Buy } else { TradeSide::Sell };
            let item = side.items(&snapshot).iter().find(|item| item.stack == Some((index, stack)))
                .ok_or("The selected stock changed.")?;
            let mut cart = BarterCart::default();
            cart.change(side, item, true);
            let balance = cart.balance(&snapshot).ok_or("The selected stock changed.")?;
            apply_cart(world, &cart, balance)?;
        }
        BarterAction::Buy { form_id } => {
            let item = snapshot
                .buy
                .iter()
                .find(|item| item.form_id == form_id)
                .ok_or("the merchant has none left")?;
            if snapshot.player_gold < item.price {
                return Err(labels(world).format("You can't afford that.", &[&item.price, &snapshot.player_gold]).into());
            }
            byroredux_scripting::remove_items(world, session.stock, form_id, 1, Some(player));
            byroredux_scripting::remove_items(
                world,
                player,
                CURRENCY,
                item.price,
                Some(session.stock),
            );
        }
        BarterAction::Sell { form_id } => {
            let item = snapshot
                .sell
                .iter()
                .find(|item| item.form_id == form_id)
                .ok_or("the merchant won't buy that")?;
            if snapshot.vendor_gold < item.price {
                return Err(labels(world).format("The merchant can't afford that.", &[&item.price, &snapshot.vendor_gold]).into());
            }
            byroredux_scripting::remove_items(world, player, form_id, 1, Some(session.stock));
            byroredux_scripting::remove_items(
                world,
                session.stock,
                CURRENCY,
                item.price,
                Some(player),
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
