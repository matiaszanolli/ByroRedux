//! Feed the installed Fallout 4 ContainerMenu movie from live inventories.

use std::{cell::RefCell, rc::Rc};

use byroredux_core::ecs::{
    EntityId, World,
    components::{Inventory, InventoryIndex, ItemStack},
    resources::menu_registry::MenuGame,
};
use byroredux_native_ui::InventoryItemView;
use byroredux_ui::{
    PathOp, PathOutcome, ScaleformValue as Value, UiInputEvent, UiLayer, UiLogicalKey, UiManager,
    UiNamedKey, WhenAbsent,
};

use crate::inventory::{self, LootSelection};
use crate::menuxml_container::{PendingTransfer, can_browse, source_title};

const PATH: &str = "interface\\containermenu.swf";
const PLAYER_LIST: &str = "PlayerInventory_mc.PlayerList_mc.entryList";
const SOURCE_LIST: &str = "ContainerList_mc.entryList";
use byroredux_scripting::guards::CURRENCY_FORM as CAPS;

#[derive(Clone, PartialEq)]
struct Row {
    view: InventoryItemView,
    stack: ItemStack,
}

type Lists = [Vec<Row>; 2];

pub(crate) struct ContainerMovie {
    pub(crate) layer: String,
    source: EntityId,
    title: String,
    lists: Rc<RefCell<Lists>>,
    initialized: bool,
    wait: u16,
    sort_by_value: [bool; 2],
    totals: Option<(u32, u32, u32)>,
}

pub(crate) fn supported(world: &World) -> bool {
    world
        .try_resource::<crate::components::LoadedCellIndex>()
        .is_some_and(|index| index.0.game == byroredux_plugin::esm::reader::GameKind::Fallout4)
}

fn rows(world: &World, entity: EntityId, sort_by_value: bool, player_side: bool) -> Vec<Row> {
    let Some(snapshot) = inventory::snapshot_for(world, entity) else {
        return Vec::new();
    };
    let Some(inventory) = world.get::<Inventory>(entity) else {
        return Vec::new();
    };
    // Non-playable rows are already left out of the snapshot (#7837).
    let mut rows: Vec<_> = snapshot
        .items
        .into_iter()
        .filter_map(|view| {
            if player_side && view.form_id == CAPS {
                return None;
            }
            let stack = *inventory.get(InventoryIndex(view.index))?;
            (stack.base_form_id == view.form_id && stack.count == view.count)
                .then_some(Row { view, stack })
        })
        .collect();
    if sort_by_value {
        rows.sort_by_key(|row| std::cmp::Reverse(row.view.value));
    }
    rows
}

fn list_value(rows: &[Row], in_container: bool) -> Value {
    Value::List(
        rows.iter()
            .map(|row| {
                let item = &row.view;
                let category = match item.category {
                    "Weapon" => 1,
                    "Armor" => 2,
                    "Aid" => 3,
                    "Junk" => 10,
                    "Mods" => 11,
                    "Ammo" => 12,
                    _ => 9,
                };
                Value::Object(
                    [
                        ("text".into(), Value::String(item.name.clone())),
                        ("count".into(), number(item.count)),
                        ("equipState".into(), number(u32::from(item.equipped))),
                        ("inContainer".into(), Value::Bool(in_container)),
                        ("filterFlag".into(), number(1u32 << category)),
                        (
                            "suppressQuantityMenu".into(),
                            Value::Bool(row.stack.instance.is_some()),
                        ),
                        (
                            "ItemCardInfoList".into(),
                            Value::List(vec![
                                stat("$ItemInfo_WT", Value::Number(f64::from(item.weight)), 1),
                                stat("$ItemInfo_VAL", number(item.value), 0),
                            ]),
                        ),
                    ]
                    .into(),
                )
            })
            .collect(),
    )
}

fn stat(label: &str, value: Value, precision: u32) -> Value {
    Value::Object(
        [
            ("text".into(), Value::String(label.into())),
            ("value".into(), value),
            ("precision".into(), number(precision)),
        ]
        .into(),
    )
}

fn quantity_open(layer: &mut UiLayer) -> bool {
    matches!(
        layer.path_op(
            PathOp::Get("QuantityMenu_mc.opened".into()),
            WhenAbsent::Refuse
        ),
        PathOutcome::Found(Value::Bool(true))
    )
}

fn number(value: u32) -> Value {
    Value::Number(f64::from(value))
}

fn uint(value: &Value) -> Option<u32> {
    match *value {
        Value::Number(value)
            if value >= 0.0 && value <= f64::from(u32::MAX) && value.fract() == 0.0 =>
        {
            Some(value as u32)
        }
        _ => None,
    }
}

fn list_index(value: &Value) -> Option<usize> {
    match value {
        Value::Bool(source) => Some(usize::from(*source)),
        _ => None,
    }
}

fn row(lists: &Lists, index: &Value, source: &Value) -> Option<Row> {
    lists[list_index(source)?]
        .get(uint(index)? as usize)
        .cloned()
}

fn call(layer: &mut UiLayer, path: &str, args: Vec<Value>) -> PathOutcome {
    layer.path_op(PathOp::Call(path.into(), args), WhenAbsent::Refuse)
}

fn install(layer: &mut UiLayer, lists: &Rc<RefCell<Lists>>) {
    let bridge = layer.host_bridge();
    for method in [
        "transferItem",
        "takeAllItems",
        "exitMenu",
        "sortItems",
        "inspectItem",
    ] {
        bridge.register_method(method);
    }
    let lists = Rc::clone(lists);
    bridge.set_response_handler("getItemValue", move |args| {
        let value = match args {
            [index, source, ..] => {
                row(&lists.borrow(), index, source).map_or(0, |row| row.view.value)
            }
            _ => 0,
        };
        vec![number(value)]
    });
}

impl ContainerMovie {
    pub(crate) fn route(&self, layer: &mut UiLayer, event: &UiInputEvent) -> bool {
        use UiLogicalKey::{Character, Named};
        use UiNamedKey::{Enter, Escape, Tab};
        let (key, down) = match event {
            UiInputEvent::KeyDown { key } => (&key.logical_key, true),
            UiInputEvent::KeyUp { key } => (&key.logical_key, false),
            _ => return false,
        };
        if !matches!(
            key,
            Named(Escape | Tab | Enter) | Character('e' | 'E' | 'r' | 'R' | 'z' | 'Z')
        ) {
            return false;
        }
        let quantity = quantity_open(layer);
        let method = match (key, quantity) {
            (Named(Escape | Tab), true) => "onQuantityCanceled",
            (Named(Enter) | Character('e' | 'E'), true) => "onQuantityAccepted",
            (Named(Escape | Tab), false) => "onExitMenu",
            (Named(Enter) | Character('e' | 'E'), false) => "onAccept",
            (Character('r' | 'R'), false) => "onTakeAll",
            (Character('z' | 'Z'), false) => "requestSort",
            _ => return false,
        };
        if down && self.initialized && self.wait == 0 {
            call(layer, method, Vec::new());
        }
        true
    }

    fn feed(&mut self, layer: &mut UiLayer, world: &World, player: EntityId) -> bool {
        if !self.initialized {
            let mode = u32::from(inventory::foreign_owner(world, player, self.source).is_some());
            let initialized = call(
                layer,
                "SetContainerInfo",
                vec![Value::String(self.title.clone()), number(mode)],
            );
            if !matches!(initialized, PathOutcome::Found(_)) {
                return false;
            }
            layer.set_stage_transparent();
            call(layer, "SetPlatform", vec![number(0), Value::Bool(false)]);
            layer.path_op(
                PathOp::Set("playFocusSounds".into(), Value::Bool(false)),
                WhenAbsent::Refuse,
            );
        }
        let lists = [
            rows(world, player, self.sort_by_value[0], true),
            rows(world, self.source, self.sort_by_value[1], false),
        ];
        if !self.initialized || (*self.lists.borrow() != lists && !quantity_open(layer)) {
            for (index, path) in [PLAYER_LIST, SOURCE_LIST].into_iter().enumerate() {
                let value = list_value(&lists[index], index == 1);
                if !matches!(
                    layer.path_op(PathOp::Set(path.into(), value), WhenAbsent::Refuse),
                    PathOutcome::Found(_)
                ) {
                    return false;
                }
            }
            let old_lists = self.lists.replace(lists);
            if !matches!(
                call(layer, "InvalidateLists", Vec::new()),
                PathOutcome::Found(_)
            ) {
                self.lists.replace(old_lists);
                return false;
            }
            if !self.initialized {
                call(layer, "SwitchToContainerList", vec![Value::Bool(false)]);
            }
        }
        let encumbrance = world
            .try_resource::<crate::encumbrance::PlayerEncumbrance>()
            .map(|encumbrance| *encumbrance)
            .unwrap_or_default();
        let caps = world
            .get::<Inventory>(player)
            .map_or(0, |inv| inv.count_of(CAPS));
        let totals = (
            encumbrance.weight.round() as u32,
            encumbrance.capacity.round() as u32,
            caps,
        );
        if self.totals != Some(totals) {
            call(
                layer,
                "UpdateEncumbranceAndCaps",
                vec![
                    Value::Bool(false),
                    number(totals.0),
                    number(totals.1),
                    number(totals.2),
                    number(0),
                ],
            );
            self.totals = Some(totals);
        }
        if !self.initialized {
            log::info!("Fallout 4 ContainerMenu initialized its item lists");
            self.initialized = true;
        }
        true
    }
}

impl crate::App {
    pub(crate) fn open_fo4_container(&mut self, source: EntityId) {
        if self.ui.fo4_container.is_some() || !can_browse(&self.world, source) {
            return;
        }
        match self.open_movie_menu("ContainerMenu", Some(PATH), MenuGame::Fallout4) {
            Ok(message) => log::info!("{message}"),
            Err(error) => {
                log::warn!("{error}");
                if let Some(player) = crate::systems::PlayerEntity::get(&self.world) {
                    inventory::transfer_loot(&self.world, player, source, LootSelection::All);
                }
                return;
            }
        }
        let layer_name = UiManager::installed_menu_name(PATH);
        let lists = Rc::new(RefCell::new(Lists::default()));
        if let Some(layer) = self
            .ui
            .manager
            .as_mut()
            .and_then(|manager| manager.layer_mut(&layer_name))
        {
            install(layer, &lists);
        }
        self.ui.movie_calls.insert(layer_name.clone(), Vec::new());
        self.ui.fo4_container = Some(ContainerMovie {
            layer: layer_name,
            source,
            title: source_title(&self.world, source),
            lists,
            initialized: false,
            wait: 0,
            sort_by_value: [false; 2],
            totals: None,
        });
        self.leave_open_dialogue();
        crate::barter::end_barter(&mut self.world);
        crate::crafting::end_crafting(&self.world);
        if let Some(ui) = self.debug_ui.as_mut() {
            ui.close_game_menu();
        }
        self.release_world_input_for_ui();
    }

    pub(crate) fn close_fo4_container(&mut self) {
        if let Some(movie) = self.ui.fo4_container.take() {
            self.ui.movie_calls.remove(&movie.layer);
            self.drop_movie_layer(&movie.layer);
            self.capture_world_input();
        }
    }

    pub(crate) fn step_fo4_container(&mut self) {
        let Some(mut menu) = self.ui.fo4_container.take() else {
            return;
        };
        let Some(player) = crate::systems::PlayerEntity::get(&self.world)
            .filter(|_| can_browse(&self.world, menu.source))
        else {
            self.ui.fo4_container = Some(menu);
            self.close_fo4_container();
            return;
        };
        let calls = self
            .ui
            .movie_calls
            .get_mut(&menu.layer)
            .map(std::mem::take)
            .unwrap_or_default();
        let Some(layer) = self
            .ui
            .manager
            .as_mut()
            .and_then(|manager| manager.layer_mut(&menu.layer))
        else {
            self.ui.movie_calls.remove(&menu.layer);
            return;
        };
        for request in calls {
            match (request.method.as_str(), request.arguments.as_slice()) {
                ("exitMenu", _) | ("takeAllItems", _) if menu.initialized => {
                    if request.method == "takeAllItems" && menu.wait == 0 {
                        inventory::transfer_loot(
                            &self.world,
                            player,
                            menu.source,
                            LootSelection::All,
                        );
                    }
                    self.ui.fo4_container = Some(menu);
                    self.close_fo4_container();
                    return;
                }
                ("transferItem", [index, count, side, ..])
                    if menu.initialized && menu.wait == 0 =>
                {
                    if let Some(row) = row(&menu.lists.borrow(), index, side)
                        && let Some(count) = uint(count)
                        && count > 0
                    {
                        let transfer = PendingTransfer::new(
                            *side == Value::Bool(false),
                            InventoryIndex(row.view.index),
                            row.stack,
                        );
                        Self::transfer_container_stack(
                            &self.world,
                            player,
                            menu.source,
                            transfer,
                            count,
                        );
                    }
                }
                ("sortItems", [side, _, Value::Bool(true), ..]) => {
                    if let Some(side) = list_index(side) {
                        menu.sort_by_value[side] = !menu.sort_by_value[side];
                        let value = if menu.sort_by_value[side] {
                            "$VAL"
                        } else {
                            "$SORT"
                        };
                        layer.path_op(
                            PathOp::Set("sortButtonLabel".into(), Value::String(value.into())),
                            WhenAbsent::Refuse,
                        );
                    }
                }
                ("inspectItem", _) => {
                    call(layer, "onEndInspect", Vec::new());
                }
                _ => {}
            }
        }
        if !menu.feed(layer, &self.world, player) {
            menu.wait += 1;
            if menu.wait >= crate::movie_readiness::READY_FRAMES {
                log::warn!("Fallout 4 ContainerMenu did not expose its item lists");
                let (source, never_shown) = (menu.source, !menu.initialized);
                self.ui.fo4_container = Some(menu);
                self.close_fo4_container();
                // #7861 — lists that never appeared could not be looted: take everything, as when
                // the movie does not load. A movie that showed them and then stalled closes, and
                // the container can be opened again.
                if never_shown {
                    inventory::transfer_loot(&self.world, player, source, LootSelection::All);
                }
                return;
            }
        } else {
            menu.wait = 0;
        }
        self.ui.fo4_container = Some(menu);
    }
}
