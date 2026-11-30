//! Validate displayed quotes and settle both inventories together.

use byroredux_core::ecs::components::{InventoryIndex, ItemStack};
use byroredux_native_ui::{BarterItemView, BarterSnapshot};
use byroredux_scripting::ItemTransfer;

use super::{CURRENCY, EntityId, Inventory, World};
use crate::inventory::{can_receive_stack, move_stack, update_transferred_equipment};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TradeSide {
    Sell,
    #[default]
    Buy,
}

impl TradeSide {
    pub(crate) fn items(self, view: &BarterSnapshot) -> &[BarterItemView] {
        match self {
            Self::Sell => &view.sell,
            Self::Buy => &view.buy,
        }
    }
}

#[derive(Default)]
pub(crate) struct BarterCart {
    buy: Vec<Line>,
    sell: Vec<Line>,
}

struct Line {
    item: BarterItemView,
    count: u32,
}

fn same_row(left: &BarterItemView, right: &BarterItemView) -> bool {
    left.form_id == right.form_id
        && left.stack.map(|(row, _)| row) == right.stack.map(|(row, _)| row)
}

impl BarterCart {
    pub(crate) fn count(&self, side: TradeSide, item: &BarterItemView) -> u32 {
        self.lines(side)
            .iter()
            .find(|line| same_row(&line.item, item))
            .map_or(0, |line| line.count)
    }

    pub(crate) fn change(&mut self, side: TradeSide, item: &BarterItemView, add: bool) {
        let lines = match side {
            TradeSide::Buy => &mut self.buy,
            TradeSide::Sell => &mut self.sell,
        };
        let unit = if item
            .stack
            .is_some_and(|(_, stack)| stack.instance.is_some())
        {
            item.count
        } else {
            1
        };
        if let Some(position) = lines.iter().position(|line| same_row(&line.item, item)) {
            let line = &mut lines[position];
            line.count = if add {
                line.count.saturating_add(unit).min(item.count)
            } else {
                line.count.saturating_sub(unit)
            };
            if line.count == 0 {
                lines.remove(position);
            }
        } else if add && item.count > 0 {
            lines.push(Line {
                item: item.clone(),
                count: unit,
            });
        }
    }

    fn lines(&self, side: TradeSide) -> &[Line] {
        match side {
            TradeSide::Buy => &self.buy,
            TradeSide::Sell => &self.sell,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.buy.is_empty() && self.sell.is_empty()
    }

    pub(super) fn single(side: TradeSide, item: &BarterItemView, count: u32) -> Option<Self> {
        if count == 0 || count > item.count {
            return None;
        }
        let line = Line {
            item: item.clone(),
            count,
        };
        let mut cart = Self::default();
        match side {
            TradeSide::Buy => cart.buy.push(line),
            TradeSide::Sell => cart.sell.push(line),
        }
        Some(cart)
    }

    /// Positive means the player owes caps. Negative means the vendor pays.
    pub(crate) fn balance(&self, view: &BarterSnapshot) -> Option<i128> {
        let total = |side: TradeSide| {
            self.lines(side).iter().try_fold(0i128, |sum, line| {
                let item = side.items(view).iter().find(|item| {
                    same_row(item, &line.item)
                        && item.stack == line.item.stack
                        && item.price == line.item.price
                        && item.count >= line.count
                })?;
                Some(sum + i128::from(item.price) * i128::from(line.count))
            })
        };
        Some(total(TradeSide::Buy)? - total(TradeSide::Sell)?)
    }
}

#[derive(Default)]
struct Outgoing {
    stacks: Vec<ItemStack>,
    equipment: Vec<(InventoryIndex, u32, u32)>,
    events: Vec<(u32, u32)>,
}

impl Outgoing {
    fn extract_line(&mut self, inventory: &mut Inventory, line: &Line) -> Option<()> {
        let form = line.item.form_id;
        let Some((index, expected)) = line.item.stack else {
            return self.extract(inventory, form, line.count);
        };
        let (moved, left) = move_stack(inventory, index, expected, line.count)?;
        self.stacks.push(moved);
        self.equipment.push((index, form, left));
        self.events.push((form, line.count));
        Some(())
    }

    fn extract(&mut self, inventory: &mut Inventory, form: u32, count: u32) -> Option<()> {
        let mut remaining = count;
        // Match the script transfer order, preserving each selected instance.
        for instanced in [false, true] {
            for index in 0..inventory.items.len() {
                if remaining == 0 {
                    break;
                }
                let stack = inventory.items[index];
                if stack.base_form_id != form
                    || stack.count == 0
                    || stack.instance.is_some() != instanced
                {
                    continue;
                }
                let take = remaining.min(stack.count);
                let index = InventoryIndex(u32::try_from(index).ok()?);
                let (moved, left) = move_stack(inventory, index, stack, take)?;
                self.stacks.push(moved);
                self.equipment.push((index, form, left));
                remaining -= take;
            }
        }
        if remaining != 0 {
            return None;
        }
        if count > 0 {
            self.events.push((form, count));
        }
        Some(())
    }

    fn deliver(&self, inventory: &mut Inventory) -> Option<()> {
        for &stack in &self.stacks {
            can_receive_stack(inventory, stack, stack.count)?;
            inventory.add(stack);
        }
        Some(())
    }

    fn publish(self, world: &World, from: EntityId, to: EntityId) {
        for (index, form, count) in self.equipment {
            update_transferred_equipment(world, from, index, form, count);
        }
        let events = |added| {
            self.events
                .iter()
                .map(move |&(item_form_id, count)| ItemTransfer {
                    item_form_id,
                    count,
                    added,
                    stolen: false,
                })
        };
        byroredux_scripting::emit_item_transfers(world, from, events(false));
        byroredux_scripting::emit_item_transfers(world, to, events(true));
    }
}

pub(crate) fn apply_cart(
    world: &World,
    cart: &BarterCart,
    expected_balance: i128,
) -> Result<(), std::borrow::Cow<'static, str>> {
    if cart.is_empty() {
        return Ok(());
    }
    let view = super::snapshot(world).ok_or("No barter in progress.")?;
    let balance = cart.balance(&view).ok_or("The selected stock changed.")?;
    if balance != expected_balance {
        return Err("Prices changed. Review the trade and try again.".into());
    }
    if balance > i128::from(view.player_gold) {
        return Err(super::labels(world)
            .format("You can't afford that.", &[&balance, &view.player_gold])
            .into());
    }
    if -balance > i128::from(view.vendor_gold) {
        return Err(super::labels(world)
            .format(
                "The merchant can't afford that.",
                &[&-balance, &view.vendor_gold],
            )
            .into());
    }
    let session = super::session(world).ok_or("No barter in progress.")?;
    let player = crate::systems::PlayerEntity::get(world).ok_or("No player inventory.")?;
    let stock = session.stock;
    if player == stock {
        return Err("The merchant has no stock inventory.".into());
    }
    // Make every withdrawal and deposit on copies while both rows are locked.
    // A stale stack, insufficient funds or a full stack leaves both inventories intact.
    let settle = || -> Option<(Outgoing, Outgoing)> {
        let mut inventories = world.query_mut::<Inventory>()?;
        let mut player_inventory = inventories.get(player)?.clone();
        let mut stock_inventory = inventories.get(stock)?.clone();
        let mut sold = Outgoing::default();
        let mut bought = Outgoing::default();
        for line in &cart.sell {
            sold.extract_line(&mut player_inventory, line)?;
        }
        for line in &cart.buy {
            bought.extract_line(&mut stock_inventory, line)?;
        }
        sold.extract(&mut player_inventory, CURRENCY, balance.max(0) as u32)?;
        bought.extract(&mut stock_inventory, CURRENCY, (-balance).max(0) as u32)?;
        sold.deliver(&mut stock_inventory)?;
        bought.deliver(&mut player_inventory)?;
        *inventories
            .get_mut(player)
            .expect("validated under the same guard") = player_inventory;
        *inventories
            .get_mut(stock)
            .expect("validated under the same guard") = stock_inventory;
        Some((sold, bought))
    };
    let (sold, bought) = settle().ok_or("The trade could not be completed.")?;
    sold.publish(world, player, stock);
    bought.publish(world, stock, player);
    Ok(())
}
