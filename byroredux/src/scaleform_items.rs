//! Feed Skyrim's installed inventory, container and barter movies through their shared item lists.

use byroredux_core::ecs::resources::MenuRegistry;
use byroredux_core::ecs::{
    EntityId, World,
    components::{ActorValues, Inventory, InventoryIndex, ItemStack, Locked},
};
use byroredux_native_ui::{
    BarterItemView, BarterSnapshot, InventoryAction, InventoryItemView, InventorySnapshot,
};
use byroredux_ui::{
    PathOp, PathOutcome, ScaleformHostCall, ScaleformValue as Value, UiInputEvent, UiLayer,
    UiLogicalKey, UiNamedKey, WhenAbsent,
};

use crate::barter::{self, TradeSide};
use crate::inventory::{self, LootSelection};

const MENU: &str = "_root.Menu_mc";
const LISTS: &str = "_root.Menu_mc.InventoryLists_mc";
const ITEMS: &str = "_root.Menu_mc.InventoryLists_mc._ItemsList";
const CATEGORIES: &str = "_root.Menu_mc.InventoryLists_mc._CategoriesList";
const CARD: &str = "_root.Menu_mc.ItemCard_mc";
const INVENTORY_GROUPS: &[(&str, &str, &str)] = &[
    ("Weapon", "sWeapons", "Weapons"),
    ("Armor", "sApparel", "Apparel"),
    ("Aid", "sPotions", "Potions"),
    ("Ingredient", "sIngredients", "Ingredients"),
    ("Book", "sBooks", "Books"),
    ("Key", "sKeys", "Keys"),
    ("Misc", "sMisc", "Misc"),
];
const METHODS: &[&str] = &[
    "CheckForMouseEquip",
    "CloseMenu",
    "CloseTweenMenu",
    "EquipItem",
    "GetRawDealWarningString",
    "ItemDrop",
    "ItemSelect",
    "ItemTransfer",
    "QuantitySliderOpen",
    "RequestItemCardInfo",
    "ShowTweenMenu",
    "TakeAllItems",
];

#[derive(Debug, Clone, PartialEq)]
struct Row {
    entity: EntityId,
    view: InventoryItemView,
    stack: ItemStack,
    quote: Option<BarterItemView>,
}

pub(crate) struct ItemsMovie {
    pub(crate) layer: String,
    source: Option<EntityId>,
    barter: bool,
    title: String,
    rows: Vec<Row>,
    ready: bool,
    wait: u16,
    close_requested: bool,
    quantity_open: bool,
    confirmation_open: bool,
    balances: Option<(u32, u32)>,
}

fn item_rows(
    world: &World,
    entity: EntityId,
    snapshot: InventorySnapshot,
) -> impl Iterator<Item = Row> {
    let stacks = world
        .get::<Inventory>(entity)
        .map(|inventory| inventory.items.clone())
        .unwrap_or_default();
    snapshot.items.into_iter().filter_map(move |view| {
        let stack = *stacks.get(view.index as usize)?;
        (stack.base_form_id == view.form_id).then_some(Row {
            entity,
            view,
            stack,
            quote: None,
        })
    })
}

fn quoted_rows(world: &World, entity: EntityId, quotes: &[BarterItemView]) -> Vec<Row> {
    let Some(snapshot) = inventory::snapshot_for(world, entity) else {
        return Vec::new();
    };
    let mut by_form = std::collections::HashMap::new();
    for row in item_rows(world, entity, snapshot) {
        by_form.entry(row.view.form_id).or_insert(row);
    }
    quotes
        .iter()
        .filter_map(|quote| {
            let mut row = by_form.remove(&quote.form_id)?;
            row.view.count = quote.count;
            row.quote = Some(quote.clone());
            Some(row)
        })
        .collect()
}

fn text(text: impl Into<String>) -> Value {
    Value::String(text.into())
}
fn number(number: impl Into<f64>) -> Value {
    Value::Number(number.into())
}
fn object(fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Object(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

fn call(layer: &mut UiLayer, path: impl Into<String>, args: Vec<Value>) -> PathOutcome {
    layer.path_op(PathOp::Call(path.into(), args), WhenAbsent::Refuse)
}

fn set(layer: &mut UiLayer, path: impl Into<String>, value: Value) -> PathOutcome {
    layer.path_op(PathOp::Set(path.into(), value), WhenAbsent::Refuse)
}

fn init_stage(layer: &mut UiLayer) {
    // Skyrim positions these movies in their 1280×720 authoring space. Ruffle
    // scales that space to the viewport and does not expose the GFx rectangles.
    set(
        layer,
        "Stage.visibleRect",
        object([
            ("x", number(0)),
            ("y", number(0)),
            ("width", number(1280)),
            ("height", number(720)),
        ]),
    );
    set(
        layer,
        "Stage.safeRect",
        object([("x", number(0)), ("y", number(0))]),
    );
}

impl ItemsMovie {
    pub(crate) fn route(&mut self, layer: &mut UiLayer, event: &UiInputEvent) -> bool {
        use UiLogicalKey::{Character, Named};

        let UiInputEvent::KeyDown { key } = event else {
            return false;
        };
        if self.quantity_open || self.confirmation_open {
            let card_handler = if self.confirmation_open {
                "HandleConfirmMessageInput"
            } else {
                "HandleQuantityMenuInput"
            };
            let (nav, value, handler) = match key.logical_key {
                Named(UiNamedKey::Tab | UiNamedKey::Escape) => ("tab", "keyDown", card_handler),
                Named(UiNamedKey::Enter) | Character('e' | 'E') => {
                    ("enter", "keyDown", card_handler)
                }
                Named(key) if !self.confirmation_open => {
                    let (nav, value) = match key {
                        UiNamedKey::ArrowLeft => ("left", "keyDown"),
                        UiNamedKey::ArrowRight => ("right", "keyDown"),
                        UiNamedKey::PageDown => ("pageDown", "keyDown"),
                        UiNamedKey::PageUp => ("pageUp", "keyDown"),
                        UiNamedKey::Home => ("home", "keyUp"),
                        UiNamedKey::End => ("end", "keyUp"),
                        _ => return false,
                    };
                    (nav, value, "QuantitySlider_mc.handleInput")
                }
                _ => return false,
            };
            call(
                layer,
                format!("{CARD}.{handler}"),
                vec![object([
                    ("navEquivalent", text(nav)),
                    ("value", text(value)),
                ])],
            );
            return true;
        }
        if matches!(key.logical_key, Named(UiNamedKey::Escape | UiNamedKey::Tab)) {
            self.close_requested = true;
            return true;
        }
        if !self.ready {
            return false;
        }
        match key.logical_key {
            Named(UiNamedKey::ArrowUp | UiNamedKey::ArrowDown) => {
                let direction = if key.logical_key == Named(UiNamedKey::ArrowUp) {
                    "Up"
                } else {
                    "Down"
                };
                call(
                    layer,
                    format!("{ITEMS}.moveSelection{direction}"),
                    Vec::new(),
                );
            }
            Named(UiNamedKey::ArrowLeft | UiNamedKey::ArrowRight) => {
                let direction = if key.logical_key == Named(UiNamedKey::ArrowLeft) {
                    "Up"
                } else {
                    "Down"
                };
                call(
                    layer,
                    format!("{CATEGORIES}.moveSelection{direction}"),
                    Vec::new(),
                );
                call(
                    layer,
                    format!("{LISTS}.ShowItemsList"),
                    vec![Value::Bool(false), Value::Bool(false)],
                );
            }
            Named(UiNamedKey::Enter) | Character('e' | 'E') => {
                if let Some(row) = selected(layer, &self.rows) {
                    call(
                        layer,
                        format!("{MENU}.onItemSelect"),
                        vec![object([
                            (
                                "entry",
                                object([
                                    ("enabled", Value::Bool(true)),
                                    ("count", number(row.view.count)),
                                ]),
                            ),
                            ("keyboardOrMouse", number(1)),
                        ])],
                    );
                }
            }
            Character('r' | 'R') if !self.barter => {
                let method = if self.source.is_some() {
                    "onXButtonPress"
                } else {
                    "DropItem"
                };
                call(layer, format!("{MENU}.{method}"), Vec::new());
            }
            _ => return false,
        }
        true
    }
}

fn feed_rows(layer: &mut UiLayer, rows: &[Row], source: Option<EntityId>) -> bool {
    let entries = rows
        .iter()
        .enumerate()
        .map(|(token, row)| {
            let item = &row.view;
            let equipped = match (item.in_left, item.in_right, item.equipped) {
                (true, true, _) => 4,
                (true, _, _) => 2,
                (_, true, _) => 3,
                (_, _, true) => 1,
                _ => 0,
            };
            let category = match item.category {
                "Ammo" => "Weapon",
                known
                    if INVENTORY_GROUPS
                        .iter()
                        .any(|(category, ..)| *category == known) =>
                {
                    known
                }
                _ => "Misc",
            };
            let filter = match source {
                Some(source) if source == row.entity => 1,
                Some(_) => 2,
                None => {
                    2 | INVENTORY_GROUPS
                        .iter()
                        .position(|(group, ..)| *group == category)
                        .map_or(0, |index| 8u32 << index)
                }
            };
            object([
                ("text", text(&item.name)),
                ("count", number(item.count)),
                ("enabled", Value::Bool(true)),
                ("equipState", number(equipped)),
                ("filterFlag", number(filter)),
                ("byroRow", number(token as u32)),
            ])
        })
        .collect();
    if !matches!(
        layer.path_op(
            PathOp::Set(format!("{ITEMS}.entryList"), Value::List(entries)),
            WhenAbsent::Refuse
        ),
        PathOutcome::Found(_)
    ) {
        return false;
    }
    matches!(
        call(layer, format!("{LISTS}.InvalidateListData"), Vec::new()),
        PathOutcome::Found(_)
    )
}

fn selected(layer: &mut UiLayer, rows: &[Row]) -> Option<Row> {
    let PathOutcome::Found(Value::Number(row)) = layer.path_op(
        PathOp::Get(format!("{ITEMS}.selectedEntry.byroRow")),
        WhenAbsent::Refuse,
    ) else {
        return None;
    };
    if row < 0.0 || row.fract() != 0.0 {
        return None;
    }
    rows.get(row as usize).cloned()
}

fn item_card(world: &World, layer: &mut UiLayer, row: &Row) {
    use byroredux_plugin::esm::records::ItemKind;

    let item = &row.view;
    let kind = match item.category {
        "Armor" => 1,
        "Weapon" => 2,
        "Book" => 4,
        "Aid" => 6,
        "Ingredient" => 8,
        "Key" => 9,
        _ => 3,
    };
    let mut fields = vec![
        ("name", text(&item.name)),
        ("count", number(item.count)),
        ("type", number(kind)),
        ("weight", number(item.weight)),
        (
            "value",
            number(row.quote.as_ref().map_or(item.value, |quote| quote.price)),
        ),
        ("description", text(&item.details)),
        ("effects", text("")),
        ("skillText", text("")),
    ];
    let index = world.try_resource::<crate::components::LoadedCellIndex>();
    match index
        .as_ref()
        .and_then(|index| index.0.items.get(&item.form_id))
        .map(|item| &item.kind)
    {
        Some(ItemKind::Armor {
            armor_rating_x100, ..
        }) => fields.push(("armor", number(*armor_rating_x100 as f32 / 100.0))),
        Some(ItemKind::Weapon { damage, .. }) => fields.push(("damage", number(*damage))),
        _ => {}
    }
    layer.invoke_callback("call", [text("UpdateItemCardInfo"), object(fields)]);
}

fn player_info(world: &World, player: EntityId, total_weight: f32, rows: &[Row]) -> Value {
    let capacity = world
        .try_resource::<crate::encumbrance::PlayerEncumbrance>()
        .map_or(0.0, |encumbrance| encumbrance.capacity);
    let mut info = vec![
        ("encumbrance", number(total_weight)),
        ("maxEncumbrance", number(capacity)),
        (
            "gold",
            number(
                rows.iter()
                    .filter(|row| row.stack.base_form_id == byroredux_scripting::guards::CURRENCY_FORM)
                    .map(|row| u64::from(row.stack.count))
                    .sum::<u64>() as f64,
            ),
        ),
        (
            "armor",
            number(crate::armor::totals(world, player).displayed_rating),
        ),
        (
            "damage",
            number(crate::combat::attack_damage(world, player)),
        ),
    ];
    // `ActorValues` before `ActorValueNames`: the settled order (`docs/engine/ecs.md`, #7872).
    if let (Some(values), Some(names)) = (
        world.get::<ActorValues>(player),
        world.try_resource::<byroredux_scripting::ActorValueNames>(),
    ) {
        for (av, current, maximum) in [
            ("Health", "health", "maxHealth"),
            ("Magicka", "magicka", "maxMagicka"),
            ("Stamina", "stamina", "maxStamina"),
        ] {
            if let Some(value) = names.resolve(av).and_then(|id| values.get(id)) {
                info.push((current, number(value.current())));
                info.push((maximum, number(value.undamaged())));
            }
        }
    }
    object(info)
}

fn exact_row(world: &World, row: &Row) -> bool {
    world
        .get::<Inventory>(row.entity)
        .and_then(|inv| inv.get(InventoryIndex(row.view.index)).copied())
        == Some(row.stack)
}

fn quantity(call: &ScaleformHostCall, argument: usize, stack_count: u32) -> Option<u32> {
    match call.arguments.get(argument) {
        None => Some(1),
        Some(Value::Number(count))
            if count.fract() == 0.0 && *count >= 1.0 && *count <= f64::from(stack_count) =>
        {
            Some(*count as u32)
        }
        _ => None,
    }
}

fn can_open(world: &World, source: EntityId) -> bool {
    crate::systems::player_can_act(world)
        && inventory::is_loot_source(world, source)
        && world.get::<Inventory>(source).is_some()
        && world.get::<Locked>(source).is_none()
        && !byroredux_scripting::default_activation_blocked(world, source)
}

fn trade_error(layer: &mut UiLayer, message: &str) {
    set(layer, format!("{MENU}.iConfirmAmount"), number(0));
    call(
        layer,
        format!("{CARD}.ShowConfirmMessage"),
        vec![text(message)],
    );
}

fn trade_selected(
    world: &World,
    movie: &mut ItemsMovie,
    layer: &mut UiLayer,
    row: &Row,
    call: &ScaleformHostCall,
) {
    let Some(quote) = &row.quote else { return };
    let Some(count) = quantity(call, 0, quote.count) else {
        return;
    };
    let buy = movie.source == Some(row.entity);
    if call.arguments.get(1) != Some(&number(quote.price))
        || call.arguments.get(2) != Some(&Value::Bool(buy))
    {
        return;
    }
    let side = if buy { TradeSide::Buy } else { TradeSide::Sell };
    if let Err(error) = barter::trade_quote(world, side, quote, count) {
        movie.confirmation_open = true;
        trade_error(layer, &error);
    }
}

/// What one callback from the movie asks for, before any row is looked up.
#[derive(Debug, PartialEq)]
enum MenuRequest {
    Close,
    TakeAll(EntityId),
    QuantitySlider(bool),
    /// About the highlighted row; [`row_request`] says what.
    Row,
    Ignore,
}

fn menu_request(
    request: &ScaleformHostCall,
    barter: bool,
    source: Option<EntityId>,
) -> MenuRequest {
    match request.method.as_str() {
        "CloseMenu" | "CloseTweenMenu" | "ShowTweenMenu" => MenuRequest::Close,
        "TakeAllItems" => match source {
            Some(source) if !barter => MenuRequest::TakeAll(source),
            _ => MenuRequest::Ignore,
        },
        "QuantitySliderOpen" => {
            MenuRequest::QuantitySlider(request.arguments.first() == Some(&Value::Bool(true)))
        }
        _ => MenuRequest::Row,
    }
}

/// What a callback about the highlighted row asks the engine to do with it.
#[derive(Debug, PartialEq)]
enum RowRequest {
    ShowCard,
    Trade,
    WarnRawDeal { amount: u64 },
    AttemptEquip { hand: f64 },
    Take { source: EntityId, count: u32 },
    Deposit { source: EntityId, count: u32 },
    Apply { action: InventoryAction, close: bool },
    Ignore,
}

fn row_request(
    request: &ScaleformHostCall,
    row: &Row,
    barter: bool,
    source: Option<EntityId>,
    player: EntityId,
) -> RowRequest {
    let method = request.method.as_str();
    let first = request.arguments.first();
    if method == "RequestItemCardInfo" {
        return RowRequest::ShowCard;
    }
    if barter {
        return match method {
            "ItemSelect" => RowRequest::Trade,
            "GetRawDealWarningString" => RowRequest::WarnRawDeal {
                amount: match first {
                    Some(Value::Number(value)) => *value as u64,
                    _ => 0,
                },
            },
            _ => RowRequest::Ignore,
        };
    }
    let item = &row.view;
    match method {
        "CheckForMouseEquip" => match first {
            Some(Value::Number(hand)) => RowRequest::AttemptEquip { hand: *hand },
            _ => RowRequest::Ignore,
        },
        "ItemTransfer" => match (source, quantity(request, 0, row.stack.count)) {
            (Some(source), Some(count)) if row.entity == source => {
                RowRequest::Take { source, count }
            }
            (Some(source), Some(count)) => RowRequest::Deposit { source, count },
            _ => RowRequest::Ignore,
        },
        "ItemSelect" | "EquipItem" if row.entity == player => {
            let action = if item.equippable {
                if item.either_hand && first == Some(&number(1)) {
                    InventoryAction::EquipLeft { index: item.index }
                } else {
                    InventoryAction::ToggleEquip { index: item.index }
                }
            } else if item.consumable || item.readable {
                InventoryAction::Consume {
                    index: item.index,
                    form_id: item.form_id,
                }
            } else {
                return RowRequest::Ignore;
            };
            // Reading opens the book over the world, so the menu gets out of its way.
            let close = !item.equippable && item.readable;
            RowRequest::Apply { action, close }
        }
        "ItemDrop" if row.entity == player && first.is_none_or(|arg| *arg == number(1)) => {
            RowRequest::Apply {
                action: InventoryAction::Drop {
                    index: item.index,
                    form_id: item.form_id,
                },
                close: false,
            }
        }
        _ => RowRequest::Ignore,
    }
}

fn warn_raw_deal(world: &World, movie: &mut ItemsMovie, layer: &mut UiLayer, amount: u64) {
    movie.confirmation_open = true;
    let labels = world.try_resource::<byroredux_core::ui_labels::UiLabels>();
    let gold = movie.balances.map_or(0, |(_, gold)| gold);
    let warning = labels.map_or_else(
        || "The merchant can't afford that.".to_owned(),
        |labels| labels.format("The merchant can't afford that.", &[&amount, &gold]),
    );
    trade_error(layer, &warning);
}

/// Carries out `asked` on the highlighted row; `true` closes the menu.
fn run_row_request(
    world: &mut World,
    movie: &mut ItemsMovie,
    layer: &mut UiLayer,
    row: &Row,
    request: &ScaleformHostCall,
    player: EntityId,
) -> bool {
    let index = InventoryIndex(row.view.index);
    match row_request(request, row, movie.barter, movie.source, player) {
        RowRequest::ShowCard => {
            item_card(world, layer, row);
            if movie.barter {
                let label = if movie.source == Some(row.entity) {
                    "$Buy"
                } else {
                    "$Sell"
                };
                call(
                    layer,
                    format!("{MENU}.BottomBar_mc.SetButtonText"),
                    vec![text(label), number(0)],
                );
            }
        }
        RowRequest::Trade => trade_selected(world, movie, layer, row, request),
        RowRequest::WarnRawDeal { amount } => warn_raw_deal(world, movie, layer, amount),
        RowRequest::AttemptEquip { hand } => {
            call(
                layer,
                format!("{MENU}.AttemptEquip"),
                vec![number(hand), Value::Bool(false)],
            );
        }
        RowRequest::Take { source, count } => {
            let selection = LootSelection::Amount {
                index,
                expected: row.stack,
                count,
            };
            inventory::transfer_loot(world, player, source, selection);
        }
        RowRequest::Deposit { source, count } => {
            inventory::deposit_stack(world, player, source, index, row.stack, count);
        }
        RowRequest::Apply { action, close } => {
            inventory::apply_action(world, action);
            return close;
        }
        RowRequest::Ignore => {}
    }
    false
}

/// Whether what the menu was opened over is still there to show.
fn still_open(world: &World, movie: &ItemsMovie) -> bool {
    if movie.barter {
        movie.source == barter::stock_entity(world)
    } else {
        movie.source.is_none_or(|source| can_open(world, source))
    }
}

/// The rows the movie lists — the source's, then the player's — with the index
/// where the player's start and the weight the player carries.
fn menu_rows(
    world: &World,
    movie: &ItemsMovie,
    player: EntityId,
    trade: Option<&BarterSnapshot>,
) -> (Vec<Row>, usize, f32) {
    let mut rows = Vec::new();
    if let Some(source) = movie.source {
        if let Some(trade) = trade {
            rows.extend(quoted_rows(world, source, &trade.buy));
        } else if !movie.barter
            && let Some(snapshot) = inventory::snapshot_for(world, source)
        {
            rows.extend(item_rows(world, source, snapshot));
        }
    }
    let snapshot = inventory::snapshot_for(world, player).unwrap_or_default();
    let total_weight = snapshot.total_weight;
    let player_rows = rows.len();
    if let Some(trade) = trade {
        rows.extend(quoted_rows(world, player, &trade.sell));
    } else if !movie.barter {
        rows.extend(item_rows(world, player, snapshot));
    }
    (rows, player_rows, total_weight)
}

/// `SetCategoriesList`'s arguments: name, filter flag and enabled state per category.
fn categories(world: &World, source: Option<EntityId>, title: &str) -> Vec<Value> {
    let mut categories = Vec::new();
    if source.is_some() {
        categories.extend([
            text(title),
            number(1),
            Value::Bool(true),
            text(""),
            number(0),
            Value::Bool(false),
        ]);
    }
    if source.is_none() {
        // The original inventory treats its first category as Favorites.
        categories.extend([text("$Favorites"), number(4), Value::Bool(false)]);
    }
    let index = world.try_resource::<crate::components::LoadedCellIndex>();
    let label = |key: &str, fallback: &str| {
        text(
            index
                .as_ref()
                .and_then(|index| index.0.game_setting_string(key))
                .unwrap_or(fallback),
        )
    };
    categories.extend([
        if source.is_some() {
            label("sInventory", "Inventory")
        } else {
            label("sAllItems", "All")
        },
        number(2),
        Value::Bool(true),
    ]);
    if source.is_none() {
        for (index, (_, key, fallback)) in INVENTORY_GROUPS.iter().enumerate() {
            categories.extend([
                label(key, fallback),
                number(8u32 << index),
                Value::Bool(false),
            ]);
        }
    }
    categories
}

/// First contact with a loaded movie: stage, platform, categories and the first
/// rows. `movie.ready` stays false until the item list accepts them.
fn init_movie(world: &World, movie: &mut ItemsMovie, layer: &mut UiLayer, rows: Vec<Row>) {
    init_stage(layer);
    call(layer, "_root.InitExtensions", Vec::new());
    if movie.barter {
        // The quote already includes Speech, perks and the minimum price.
        layer.invoke_callback(
            "call",
            [text("SetBarterMultipliers"), number(1), number(1)],
        );
        call(
            layer,
            format!("{MENU}.BottomBar_mc.SetButtonArt"),
            vec![object([("PCArt", text("E"))]), number(0)],
        );
    }
    call(
        layer,
        "_root.SetPlatform",
        vec![number(0), Value::Bool(false)],
    );
    let list = categories(world, movie.source, &movie.title);
    call(layer, format!("{LISTS}.SetCategoriesList"), list);
    movie.ready = feed_rows(layer, &rows, movie.source);
    if movie.ready {
        let category = if movie.source.is_some() { 0 } else { 1 };
        call(
            layer,
            format!("{MENU}.SelectCategory"),
            vec![number(category)],
        );
        movie.rows = rows;
    }
}

fn push_player_info(
    movie: &mut ItemsMovie,
    layer: &mut UiLayer,
    player_info: Value,
    balances: Option<(u32, u32)>,
) {
    if let Some((player_gold, vendor_gold)) = balances {
        layer.invoke_callback(
            "call",
            [
                text("UpdatePlayerInfo"),
                number(player_gold),
                number(vendor_gold),
                text(&movie.title),
                player_info,
            ],
        );
        movie.balances = balances;
    } else {
        call(layer, format!("{MENU}.UpdatePlayerInfo"), vec![player_info]);
    }
}

impl crate::App {
    pub(crate) fn open_skyrim_container(&mut self, source: EntityId) {
        if can_open(&self.world, source)
            && !self.open_skyrim_items(Some(source))
            && let Some(player) = crate::systems::PlayerEntity::get(&self.world)
        {
            inventory::transfer_loot(&self.world, player, source, LootSelection::All);
        }
    }

    pub(crate) fn open_skyrim_items(&mut self, source: Option<EntityId>) -> bool {
        self.open_skyrim_item_movie(source, None)
    }

    pub(crate) fn open_skyrim_barter(&mut self) -> bool {
        let Some(source) = barter::stock_entity(&self.world) else {
            return false;
        };
        let Some(snapshot) = barter::snapshot(&self.world) else {
            return false;
        };
        self.open_skyrim_item_movie(Some(source), Some(snapshot.vendor_name))
    }

    fn open_skyrim_item_movie(&mut self, source: Option<EntityId>, vendor: Option<String>) -> bool {
        use byroredux_core::ecs::resources::menu_registry::MenuGame;
        if !self
            .world
            .try_resource::<MenuRegistry>()
            .is_some_and(|registry| registry.game() == MenuGame::Skyrim)
        {
            return false;
        }
        let barter = vendor.is_some();
        if !barter && source.is_some_and(|source| !can_open(&self.world, source)) {
            return false;
        }
        if self
            .ui
            .skyrim_items
            .as_ref()
            .is_some_and(|movie| movie.source == source && movie.barter == barter)
        {
            return true;
        }
        self.close_skyrim_items();
        let (name, path, title) = match (source, vendor) {
            (_, Some(vendor)) => ("BarterMenu", "interface\\bartermenu.swf", vendor),
            (None, None) => (
                "InventoryMenu",
                "interface\\inventorymenu.swf",
                String::new(),
            ),
            (Some(source), None) => (
                "ContainerMenu",
                "interface\\containermenu.swf",
                crate::menuxml_container::source_title(&self.world, source),
            ),
        };
        match self.open_movie_menu(name, Some(path), MenuGame::Skyrim) {
            Ok(line) => log::info!("{line} — Skyrim items"),
            Err(error) => {
                log::warn!("{error}");
                return false;
            }
        }
        let layer = byroredux_ui::UiManager::installed_menu_name(path);
        if let Some(movie) = self
            .ui
            .manager
            .as_mut()
            .and_then(|manager| manager.layer_mut(&layer))
        {
            movie.set_stage_transparent();
            let bridge = movie.host_bridge();
            for method in METHODS {
                bridge.register_method(*method);
            }
        }
        self.leave_open_dialogue();
        if let Some(ui) = self.debug_ui.as_mut() {
            ui.close_game_menu();
        }
        self.ui.movie_calls.insert(layer.clone(), Vec::new());
        self.ui.skyrim_items = Some(ItemsMovie {
            layer,
            source,
            barter,
            title,
            rows: Vec::new(),
            ready: false,
            wait: 0,
            close_requested: false,
            quantity_open: false,
            confirmation_open: false,
            balances: None,
        });
        self.release_world_input_for_ui();
        true
    }

    pub(crate) fn close_skyrim_items(&mut self) {
        if let Some(movie) = self.ui.skyrim_items.take() {
            self.ui.movie_calls.remove(&movie.layer);
            self.drop_movie_layer(&movie.layer);
            if movie.barter {
                barter::end_barter(&mut self.world);
            }
            self.capture_world_input();
        }
    }

    pub(crate) fn step_skyrim_items(&mut self) {
        let Some(mut movie) = self.ui.skyrim_items.take() else {
            return;
        };
        let player = crate::systems::PlayerEntity::get(&self.world)
            .filter(|_| !movie.close_requested && still_open(&self.world, &movie));
        let Some(player) = player else {
            self.close_taken_skyrim_items(movie);
            return;
        };
        if self.run_skyrim_item_requests(&mut movie, player) {
            self.close_taken_skyrim_items(movie);
            return;
        }
        self.feed_skyrim_items(movie, player);
    }

    /// Closes a menu `step_skyrim_items` has taken out of `self.ui`.
    fn close_taken_skyrim_items(&mut self, movie: ItemsMovie) {
        self.ui.skyrim_items = Some(movie);
        self.close_skyrim_items();
    }

    /// Runs the movie's queued callbacks; `true` closes the menu.
    fn run_skyrim_item_requests(&mut self, movie: &mut ItemsMovie, player: EntityId) -> bool {
        let calls = self
            .ui
            .movie_calls
            .get_mut(&movie.layer)
            .map(std::mem::take)
            .unwrap_or_default();
        let mut close = false;
        for request in calls {
            match menu_request(&request, movie.barter, movie.source) {
                MenuRequest::Close => return true,
                MenuRequest::TakeAll(source) => {
                    inventory::transfer_loot(&self.world, player, source, LootSelection::All);
                    close = true;
                }
                MenuRequest::QuantitySlider(open) => {
                    movie.quantity_open = open;
                    movie.confirmation_open &= open;
                }
                MenuRequest::Row => {
                    let Some(layer) = self
                        .ui
                        .manager
                        .as_mut()
                        .and_then(|manager| manager.layer_mut(&movie.layer))
                    else {
                        break;
                    };
                    let Some(row) = selected(layer, &movie.rows)
                        .filter(|row| movie.barter || exact_row(&self.world, row))
                    else {
                        continue;
                    };
                    close |=
                        run_row_request(&mut self.world, movie, layer, &row, &request, player);
                }
                MenuRequest::Ignore => {}
            }
        }
        close
    }

    /// Brings the movie's lists and footer up to date and puts the menu back.
    fn feed_skyrim_items(&mut self, mut movie: ItemsMovie, player: EntityId) {
        let trade = movie
            .barter
            .then(|| barter::snapshot(&self.world))
            .flatten();
        let (rows, player_rows, total_weight) =
            menu_rows(&self.world, &movie, player, trade.as_ref());
        let balances = trade
            .as_ref()
            .map(|trade| (trade.player_gold, trade.vendor_gold));
        let player_info = (!movie.ready || movie.rows != rows || balances != movie.balances)
            .then(|| player_info(&self.world, player, total_weight, &rows[player_rows..]));
        let Some(layer) = self
            .ui
            .manager
            .as_mut()
            .and_then(|manager| manager.layer_mut(&movie.layer))
        else {
            self.ui.movie_calls.remove(&movie.layer);
            if movie.barter {
                barter::end_barter(&mut self.world);
            }
            return;
        };
        if !movie.ready {
            movie.wait += 1;
            let found = matches!(
                layer.path_op(PathOp::Get(ITEMS.into()), WhenAbsent::Refuse),
                PathOutcome::Found(_)
            );
            if found {
                init_movie(&self.world, &mut movie, layer, rows);
            }
            if !movie.ready && movie.wait >= crate::movie_readiness::READY_FRAMES {
                self.abandon_skyrim_items(movie, player);
                return;
            }
        } else if movie.rows != rows && feed_rows(layer, &rows, movie.source) {
            movie.rows = rows;
        }
        if movie.ready
            && let Some(player_info) = player_info
        {
            push_player_info(&mut movie, layer, player_info, balances);
        }
        self.ui.skyrim_items = Some(movie);
    }

    /// The movie never produced its item list: hand barter and the inventory to
    /// the overlay menus, and take everything from a container.
    fn abandon_skyrim_items(&mut self, movie: ItemsMovie, player: EntityId) {
        log::warn!("{} did not initialize its item list", movie.layer);
        let source = movie.source;
        if movie.barter {
            self.ui.movie_calls.remove(&movie.layer);
            self.drop_movie_layer(&movie.layer);
            if let Some(ui) = self.debug_ui.as_mut() {
                ui.open_barter_menu();
            } else {
                barter::end_barter(&mut self.world);
                self.capture_world_input();
            }
            return;
        }
        self.close_taken_skyrim_items(movie);
        if let Some(source) = source {
            inventory::transfer_loot(&self.world, player, source, LootSelection::All);
        } else if let Some(ui) = self.debug_ui.as_mut() {
            ui.open_inventory_menu();
            self.release_world_input_for_ui();
        }
    }
}

impl ItemsMovie {
    pub(crate) fn is_barter(&self) -> bool {
        self.barter
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_plugin::esm::records::{AvifRecord, EsmIndex};
    use byroredux_ui::{HostClass, ScaleformHostDispatch, ScaleformProfile};

    /// #7872 — the vitals gather held `ActorValueNames` while it took `ActorValues`, against the
    /// settled order (`docs/engine/ecs.md`). That order is recorded first, so the gather closes a
    /// cycle in CI's `BYRO_LOCK_ORDER_CHECK` lane if it is reversed again.
    #[test]
    fn player_info_takes_actor_values_before_their_names() {
        let mut index = EsmIndex::default();
        index.actor_values.insert(0x3E8, AvifRecord { form_id: 0x3E8, editor_id: "AVHealth".into(), ..Default::default() });
        let mut world = World::new();
        byroredux_scripting::install_actor_value_names(&mut world, &index);
        let player = world.spawn();
        let mut values = ActorValues::new();
        values.set_base(0x3E8, 80.0);
        world.insert(player, values);
        {
            let _values = world.get::<ActorValues>(player);
            let _names = world.resource::<byroredux_scripting::ActorValueNames>();
        }

        let Value::Object(info) = player_info(&world, player, 0.0, &[]) else {
            panic!("player info is an object");
        };
        assert_eq!(info.get("health"), Some(&number(80.0)));
        assert_eq!(info.get("maxHealth"), Some(&number(80.0)));
    }

    const PLAYER: EntityId = 1;
    const CHEST: EntityId = 2;

    fn host(method: &str, arguments: Vec<Value>) -> ScaleformHostCall {
        ScaleformHostCall {
            sequence: 0,
            profile: ScaleformProfile::SkyrimAvm1,
            transport_method: method.into(),
            method: method.into(),
            host_object: None,
            request_id: None,
            arguments,
            dispatch: ScaleformHostDispatch::Queued,
            class: HostClass::Served,
        }
    }

    fn row(entity: EntityId) -> Row {
        Row {
            entity,
            view: InventoryItemView {
                index: 3,
                form_id: 0x1234,
                name: "Iron Sword".into(),
                category: "Weapons",
                details: String::new(),
                count: 5,
                value: 25,
                weight: 9.0,
                equipped: false,
                equippable: true,
                consumable: false,
                readable: false,
                either_hand: true,
                in_left: false,
                in_right: false,
            },
            stack: ItemStack::new(0x1234, 5),
            quote: None,
        }
    }

    /// #7919 — the callbacks that need no row: closing, Take All (never in
    /// barter or the player's own inventory) and the quantity slider.
    #[test]
    fn menu_callbacks_decide_without_a_row() {
        for method in ["CloseMenu", "CloseTweenMenu", "ShowTweenMenu"] {
            let asked = menu_request(&host(method, Vec::new()), false, None);
            assert_eq!(asked, MenuRequest::Close, "{method}");
        }
        let take_all = host("TakeAllItems", Vec::new());
        assert_eq!(menu_request(&take_all, false, Some(CHEST)), MenuRequest::TakeAll(CHEST));
        assert_eq!(menu_request(&take_all, true, Some(CHEST)), MenuRequest::Ignore);
        assert_eq!(menu_request(&take_all, false, None), MenuRequest::Ignore);
        let slider = host("QuantitySliderOpen", vec![Value::Bool(true)]);
        assert_eq!(menu_request(&slider, false, None), MenuRequest::QuantitySlider(true));
        assert_eq!(menu_request(&host("ItemDrop", Vec::new()), false, None), MenuRequest::Row);
    }

    /// #7919 — a transfer takes from the source or deposits into it by whose row
    /// is highlighted, and a count beyond the stack does nothing.
    #[test]
    fn item_transfer_follows_the_row_owner() {
        let transfer = host("ItemTransfer", vec![number(2)]);
        let from = |entity, request: &ScaleformHostCall| {
            row_request(request, &row(entity), false, Some(CHEST), PLAYER)
        };
        assert_eq!(from(CHEST, &transfer), RowRequest::Take { source: CHEST, count: 2 });
        assert_eq!(from(PLAYER, &transfer), RowRequest::Deposit { source: CHEST, count: 2 });
        assert_eq!(from(CHEST, &host("ItemTransfer", vec![number(6)])), RowRequest::Ignore);
        let inventory = row_request(&transfer, &row(PLAYER), false, None, PLAYER);
        assert_eq!(inventory, RowRequest::Ignore);
    }

    /// #7919 — equip, read, eat and drop act only on the player's own rows.
    #[test]
    fn item_use_acts_on_the_players_rows() {
        let ask = |request: &ScaleformHostCall, row: &Row| {
            row_request(request, row, false, Some(CHEST), PLAYER)
        };
        let apply = |action, close| RowRequest::Apply { action, close };
        let select = host("ItemSelect", vec![number(0)]);
        let left = host("EquipItem", vec![number(1)]);
        let mut item = row(PLAYER);
        assert_eq!(ask(&select, &item), apply(InventoryAction::ToggleEquip { index: 3 }, false));
        assert_eq!(ask(&left, &item), apply(InventoryAction::EquipLeft { index: 3 }, false));
        let consume = InventoryAction::Consume { index: 3, form_id: 0x1234 };
        item.view.equippable = false;
        assert_eq!(ask(&select, &item), RowRequest::Ignore);
        item.view.consumable = true;
        assert_eq!(ask(&select, &item), apply(consume, false));
        item.view.readable = true;
        assert_eq!(ask(&select, &item), apply(consume, true));
        let drop = InventoryAction::Drop { index: 3, form_id: 0x1234 };
        assert_eq!(ask(&host("ItemDrop", vec![number(1)]), &item), apply(drop, false));
        assert_eq!(ask(&host("ItemDrop", vec![number(2)]), &item), RowRequest::Ignore);
        assert_eq!(ask(&select, &row(CHEST)), RowRequest::Ignore);
    }

    /// #7919 — barter trades and warns; it never equips, drops or transfers.
    #[test]
    fn barter_rows_only_trade() {
        let ask = |method: &str, arguments| {
            row_request(&host(method, arguments), &row(PLAYER), true, Some(CHEST), PLAYER)
        };
        assert_eq!(ask("RequestItemCardInfo", Vec::new()), RowRequest::ShowCard);
        assert_eq!(ask("ItemSelect", Vec::new()), RowRequest::Trade);
        let warning = ask("GetRawDealWarningString", vec![number(40)]);
        assert_eq!(warning, RowRequest::WarnRawDeal { amount: 40 });
        for method in ["ItemDrop", "ItemTransfer", "EquipItem", "CheckForMouseEquip"] {
            assert_eq!(ask(method, vec![number(1)]), RowRequest::Ignore, "{method}");
        }
    }

    /// #7919 — a container leads with its own name, the inventory with Favorites
    /// and one filter per item group.
    #[test]
    fn categories_differ_between_container_and_inventory() {
        let world = World::new();
        let container = categories(&world, Some(CHEST), "Chest");
        assert_eq!(container.len(), 9);
        assert_eq!(container[0], text("Chest"));
        assert_eq!(container[6], text("Inventory"));
        let inventory = categories(&world, None, "");
        assert_eq!(inventory.len(), 6 + 3 * INVENTORY_GROUPS.len());
        assert_eq!(inventory[0], text("$Favorites"));
        assert_eq!(inventory[3], text("All"));
    }
}
