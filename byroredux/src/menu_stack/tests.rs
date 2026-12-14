use super::*;
use crate::extensions::ui_menu_snapshot;
use byroredux_sdk::compatibility::adapt_papyrus_ui_is_menu_open;
use byroredux_core::ecs::resources::menu_registry::MenuGame;

/// A world holding a registry for `game` with these native layers published.
fn published(game: MenuGame, state: &NativeMenuState) -> World {
    let mut world = World::new();
    let mut registry = MenuRegistry::new(game);
    let open = native_menus(&registry, state);
    registry.publish(open);
    world.insert_resource(registry);
    world
}

fn page(page: GameMenuPage) -> NativeMenuState {
    NativeMenuState { page: Some(page), ..Default::default() }
}

fn is_menu_open(world: &World, name: &str) -> bool {
    adapt_papyrus_ui_is_menu_open(&ui_menu_snapshot(world), name)
}

fn registry(world: &World) -> byroredux_core::ecs::ResourceRead<'_, MenuRegistry> {
    world.resource::<MenuRegistry>()
}

/// M48 A2 (GUI-REG-001/002/003/011, GUI-PAGE-001) — one registry answers the extender's
/// `UI.IsMenuOpen`, ObScript's `MenuMode` and Papyrus's `Utility.IsInMenuMode` alike: a native page
/// is visible to `UI.IsMenuOpen` under its game-facing name, a movie is visible to menu mode, the
/// HUD stays open under a modal, and the dialogue menu is open without being menu mode to Papyrus.
#[test]
fn menu_registry_answers_is_menu_open_and_menu_mode_alike() {
    // Skyrim: the native inventory page over the HUD.
    let world = published(MenuGame::Skyrim, &page(GameMenuPage::Inventory));
    assert!(is_menu_open(&world, "InventoryMenu"), "a native page is open to UI.IsMenuOpen");
    assert!(is_menu_open(&world, "HUD Menu"), "the HUD stays open under the modal");
    assert!(registry(&world).menu_mode() && registry(&world).papyrus_in_menu_mode());
    assert_eq!(registry(&world).input_owner().map(|open| open.name.as_str()), Some("InventoryMenu"));

    // The HUD alone is open but no menu mode.
    let world = published(MenuGame::Skyrim, &NativeMenuState::default());
    assert!(is_menu_open(&world, "HUD Menu"));
    assert!(!registry(&world).menu_mode() && !registry(&world).papyrus_in_menu_mode());
    assert!(registry(&world).input_owner().is_none(), "the HUD claims no input");

    // The dialogue menu: open, takes input, but IsInMenuMode is false (CK *IsInMenuMode*).
    let world = published(MenuGame::Skyrim, &page(GameMenuPage::Dialogue));
    assert!(is_menu_open(&world, "Dialogue Menu"));
    assert!(!registry(&world).papyrus_in_menu_mode() && !registry(&world).paused());

    // A Scaleform movie is a menu to every question, not only to UI.IsMenuOpen.
    let world = published(MenuGame::Skyrim, &NativeMenuState::default());
    world.resource_mut::<MenuRegistry>().open(
        "MessageBoxMenu",
        MenuSurface::Movie { path: "interface\\messagebox.swf".into(), profile: "SkyrimAvm1".into() },
    );
    assert!(is_menu_open(&world, "MessageBoxMenu") && registry(&world).papyrus_in_menu_mode());

    // New Vegas: the same page answers ObScript's codes and types through the code table.
    let world = published(MenuGame::Fallout3NV, &page(GameMenuPage::Inventory));
    assert!(is_menu_open(&world, "InventoryMenu"));
    let menus = registry(&world);
    assert!(menus.menu_mode_query(0) && menus.menu_mode_query(1) && menus.menu_mode_query(1002));
    assert!(!menus.menu_mode_query(2) && !menus.menu_mode_query(1013));
    drop(menus);
    let world = published(MenuGame::Fallout3NV, &NativeMenuState::default());
    assert!(registry(&world).menu_mode_query(1004), "HUDMainMenu (1004) is open");
    assert!(!registry(&world).menu_mode_query(0), "but the HUD alone is not menu mode");

    // The operator overlay answers MenuMode 3 and nothing that pauses or stops GameMode.
    let world = published(MenuGame::Fallout3NV, &NativeMenuState { overlay: true, ..Default::default() });
    assert!(registry(&world).menu_mode_query(3) && !registry(&world).menu_mode() && !registry(&world).paused());
}

/// #6620 — the barter page answers the load order's code and no other: 1008 on Oblivion (where
/// 1053 is not a code), 1053 on Fallout 3 / New Vegas (where 1008 is the container menu).
#[test]
fn the_barter_code_is_selected_by_the_load_order() {
    let mut world = World::new();
    install_menu_registry(&mut world, GameKind::Oblivion);
    let state = page(GameMenuPage::Barter);
    let open = native_menus(&registry(&world), &state);
    world.resource_mut::<MenuRegistry>().publish(open);
    assert!(registry(&world).menu_mode_query(1008) && !registry(&world).menu_mode_query(1053));
    assert!(registry(&world).menu_mode_query(0) && registry(&world).menu_mode_query(2), "still a menu");

    install_menu_registry(&mut world, GameKind::Fallout3NV);
    let open = native_menus(&registry(&world), &state);
    world.resource_mut::<MenuRegistry>().publish(open);
    assert!(registry(&world).menu_mode_query(1053) && !registry(&world).menu_mode_query(1008));

    // A barter session open behind no page still counts; with it shut the code is shut.
    let open = NativeMenuState { barter_open: true, ..Default::default() };
    let world = published(MenuGame::Fallout3NV, &open);
    assert!(registry(&world).menu_mode_query(1053));
    let world = published(MenuGame::Fallout3NV, &NativeMenuState::default());
    assert!(!registry(&world).menu_mode_query(1053));
}

/// #6576 — the crafting page is a menu but never the Pause menu, and each page registers exactly
/// its own menu; a waiting message box registers only when no other page is up.
#[test]
fn each_native_page_registers_exactly_its_own_menu() {
    let names = |game, state: &NativeMenuState| -> Vec<String> {
        registry(&published(game, state)).entries().iter().map(|open| open.name.clone()).collect()
    };
    assert_eq!(names(MenuGame::Skyrim, &page(GameMenuPage::Crafting)), ["HUD Menu", "Crafting Menu"]);
    assert_eq!(names(MenuGame::Fallout3NV, &page(GameMenuPage::Pause)), ["HUDMainMenu", "StartMenu"]);
    assert_eq!(names(MenuGame::Oblivion, &page(GameMenuPage::Settings)), ["HUDMainMenu", "OptionsMenu"]);
    assert_eq!(names(MenuGame::Fallout4, &page(GameMenuPage::Inventory)), ["HUDMenu", "PipboyMenu"]);
    let world = published(MenuGame::Fallout3NV, &page(GameMenuPage::Crafting));
    assert!(registry(&world).menu_mode_query(0) && registry(&world).menu_mode_query(2), "a bench is a menu");
    assert!(!registry(&world).menu_mode_query(1013) && !registry(&world).menu_mode_query(1));

    // The character-creation page is the screen's own menu, by its code.
    let chargen = NativeMenuState { page: Some(GameMenuPage::CharGen), chargen_code: Some(1036), ..Default::default() };
    assert_eq!(names(MenuGame::Fallout3NV, &chargen), ["HUDMainMenu", "RaceSexMenu"]);
    assert_eq!(names(MenuGame::Skyrim, &chargen), ["HUD Menu", "RaceSex Menu"]);

    // A message box waiting with no page up is open; behind the dialogue page it is not yet.
    let waiting = NativeMenuState { message_pending: true, ..Default::default() };
    assert_eq!(names(MenuGame::Fallout3NV, &waiting), ["HUDMainMenu", "MessageMenu"]);
    let behind = NativeMenuState { message_pending: true, ..page(GameMenuPage::Dialogue) };
    assert_eq!(names(MenuGame::Fallout3NV, &behind), ["HUDMainMenu", "DialogMenu"]);
}

/// `statement(op, payload)`: one compiled ObScript statement.
fn statement(op: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = op.to_le_bytes().to_vec();
    out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    out.extend_from_slice(payload);
    out
}

/// `Begin <block> / set s<slot> to s<slot> + 1 / End`, compiled.
fn counting_block(block_type: u16, slot: u8) -> Vec<u8> {
    let expression = [b' ', b's', slot, 0, b' ', b'1', b' ', b'+'];
    let mut payload = vec![b's'];
    payload.extend_from_slice(&u16::from(slot).to_le_bytes());
    payload.extend_from_slice(&(expression.len() as u16).to_le_bytes());
    payload.extend_from_slice(&expression);
    let assignment = statement(0x15, &payload);
    let mut begin = block_type.to_le_bytes().to_vec();
    begin.extend_from_slice(&(assignment.len() as u32).to_le_bytes());
    [statement(0x10, &begin), assignment, statement(0x11, &[])].concat()
}

/// M48 A10 (GUI-REG-010, GUI-EVT-006) — the simulation pauses by the open registry menus' PauseGame
/// flags whatever their surface; `Begin MenuMode` blocks run on the frames a menu-mode menu is
/// open, the paused ones included, and `Begin GameMode` blocks never do.
#[test]
fn menu_mode_blocks_and_pause_follow_the_registry() {
    use byroredux_plugin::esm::records::{QustRecord, ScriptLocalVar, ScriptRecord, ScriptType};
    use byroredux_scripting::obscript_quests::{install_quest_scripts, obscript_quest_tick_system, ObScriptQuestLocals};
    use byroredux_scripting::obscript_vm::{BLOCK_GAME_MODE, BLOCK_MENU_MODE};
    use byroredux_scripting::quest_stages::{QuestFormId, QuestStageState};
    const QUEST: u32 = 0x0001_0F00;
    const SCRIPT: u32 = 0x0001_0F01;
    const GAME_MODE_RUNS: u16 = 1;
    const MENU_MODE_RUNS: u16 = 2;

    let compiled = [counting_block(BLOCK_GAME_MODE, 1), counting_block(BLOCK_MENU_MODE, 2)].concat();
    let local = |index: u32, name: &str| ScriptLocalVar { index, var_type: 1, name: name.into() };
    let script = ScriptRecord {
        form_id: SCRIPT,
        script_type: ScriptType::Quest,
        compiled_size: compiled.len() as u32,
        compiled,
        locals: vec![local(1, "gameMode"), local(2, "menuMode")],
        ..Default::default()
    };
    let quest = QustRecord { form_id: QUEST, script_ref: SCRIPT, ..Default::default() };
    let mut world = World::new();
    world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Fallout3NV));
    install_quest_scripts(
        &mut world,
        &std::collections::HashMap::from([(QUEST, quest)]),
        &std::collections::HashMap::from([(SCRIPT, script)]),
    );
    let mut stages = QuestStageState::default();
    stages.start_quest(QuestFormId(QUEST), None);
    world.insert_resource(stages);
    install_menu_registry(&mut world, GameKind::Fallout3NV);

    let publish = |world: &World, state: &NativeMenuState| {
        let open = native_menus(&world.resource::<MenuRegistry>(), state);
        world.resource_mut::<MenuRegistry>().publish(open);
    };
    let runs = |world: &World| {
        let locals = world.resource::<ObScriptQuestLocals>();
        (locals.get(QUEST, GAME_MODE_RUNS), locals.get(QUEST, MENU_MODE_RUNS))
    };
    // One frame as `about_to_wait` runs it: the scheduler's quest systems unless a menu pauses
    // the game, the paused frame's menu-mode step if one does.
    let frame = |world: &World| {
        if simulation_paused(world, false) {
            run_menu_mode_frame(world, 10.0);
        } else {
            obscript_quest_tick_system(world, 10.0);
            byroredux_scripting::obscript_quests::obscript_quest_menu_mode_system(world, 10.0);
        }
    };

    // No menu but the HUD: the world runs and GameMode runs.
    publish(&world, &NativeMenuState::default());
    assert!(!simulation_paused(&world, false));
    frame(&world);
    assert_eq!(runs(&world), (1.0, 0.0), "GameMode, not MenuMode");

    // The pause page: the world pauses, and the paused frame runs MenuMode, never GameMode.
    publish(&world, &page(GameMenuPage::Pause));
    assert!(simulation_paused(&world, false));
    frame(&world);
    assert_eq!(runs(&world), (1.0, 1.0));

    // The dialogue menu: menu mode without a pause. The world advances, GameMode still waits.
    publish(&world, &page(GameMenuPage::Dialogue));
    assert!(!simulation_paused(&world, false));
    frame(&world);
    assert_eq!(runs(&world), (1.0, 2.0), "menu mode on an advancing frame runs MenuMode only");

    // The VATS menu pauses nothing on its own account (VATS-UI-007).
    let mut vats = MenuRegistry::new(MenuGame::Fallout3NV);
    vats.open("VATSMenu", MenuSurface::MenuXml { path: "menus\\vats_menu.xml".into() });
    assert!(!vats.paused() && vats.menu_mode());

    // A pausing menu on another surface pauses alike: a movie.
    world.resource_mut::<MenuRegistry>().open(
        "StartMenu",
        MenuSurface::Movie { path: "interface\\startmenu.swf".into(), profile: "test".into() },
    );
    assert!(simulation_paused(&world, false));
    // The loading cover holds the game its own way (the scheduler runs at a held clock), and its
    // own entry left over for the frame after it drops pauses nothing.
    assert!(!simulation_paused(&world, true));
    let cover = MenuRegistry::new(MenuGame::Skyrim);
    let mut cover_world = World::new();
    cover_world.insert_resource(cover);
    let open = native_menus(&cover_world.resource::<MenuRegistry>(), &NativeMenuState { loading: true, ..Default::default() });
    cover_world.resource_mut::<MenuRegistry>().publish(open);
    assert!(cover_world.resource::<MenuRegistry>().paused(), "ui.menus reports the load as paused");
    assert!(!simulation_paused(&cover_world, false), "but the cover, not the registry, holds the scheduler");

    // Back to the world: GameMode resumes.
    publish(&world, &NativeMenuState::default());
    frame(&world);
    assert_eq!(runs(&world), (2.0, 2.0));
}

/// `Begin MenuMode / SetPCSleepHours 0 / End`, compiled: the wake-up Fallout 3's Oasis quest runs from its `MenuMode` block
/// (`SetPCSleepHours`, `0x10bd`, one literal argument `n` + an i32).
fn wake_block() -> Vec<u8> {
    let wake = statement(0x10bd, &[1, 0, b'n', 0, 0, 0, 0]);
    let mut begin = byroredux_scripting::obscript_vm::BLOCK_MENU_MODE.to_le_bytes().to_vec();
    begin.extend_from_slice(&(wake.len() as u32).to_le_bytes());
    [statement(0x10, &begin), wake, statement(0x11, &[])].concat()
}

/// #7834 — a bed sleep the player confirmed reaches the `Begin MenuMode` blocks that run under the rest menu before its hours
/// are applied (the rest menu holds the game, so these paused frames are the only scripts that run), and a block that wakes the
/// player with `SetPCSleepHours 0`, as the Oasis quest's does, cancels the sleep: the clock never runs.
///
/// #8034 — the menu has been up for some ordinary frames by the time of the click, so the quest is part way through its
/// script cadence, and its block still has to run on the one paused frame the sleep lasts.
#[test]
fn a_confirmed_bed_sleep_reaches_the_menu_mode_blocks_and_can_be_woken_there() {
    use byroredux_core::character::{CharacterRuleset, LevelingModel};
    use byroredux_core::ecs::components::{Furniture, FurnitureMarker, FurnitureMarkerKind};
    use byroredux_native_ui::RestAction;
    use byroredux_plugin::esm::records::{QustRecord, ScriptRecord, ScriptType};
    use byroredux_scripting::obscript_more::PendingSleep;
    use byroredux_scripting::obscript_quests::install_quest_scripts;
    use byroredux_scripting::oblivion_skill_use::SleepCompletions;
    use byroredux_scripting::quest_stages::{QuestFormId, QuestStageState};
    use crate::oblivion_rest::{apply, bed_use_system, snapshot};
    const QUEST: u32 = 0x0001_0F00;
    const SCRIPT: u32 = 0x0001_0F01;
    const FRAME: f32 = 1.0 / 60.0;

    let publish = |world: &World, state: &NativeMenuState| {
        let open = native_menus(&world.resource::<MenuRegistry>(), state);
        world.resource_mut::<MenuRegistry>().publish(open);
    };
    // The player in a bed, asleep for six hours in the rest menu; a quest whose `MenuMode` block wakes them, or none.
    let confirmed_sleep = |quest_wakes_the_player: bool| {
        let mut world = World::new();
        world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Fallout3NV));
        if quest_wakes_the_player {
            let compiled = wake_block();
            let script = ScriptRecord {
                form_id: SCRIPT,
                script_type: ScriptType::Quest,
                compiled_size: compiled.len() as u32,
                compiled,
                ..Default::default()
            };
            let quest = QustRecord { form_id: QUEST, script_ref: SCRIPT, ..Default::default() };
            install_quest_scripts(
                &mut world,
                &std::collections::HashMap::from([(QUEST, quest)]),
                &std::collections::HashMap::from([(SCRIPT, script)]),
            );
            let mut stages = QuestStageState::default();
            stages.start_quest(QuestFormId(QUEST), None);
            world.insert_resource(stages);
        }
        install_menu_registry(&mut world, GameKind::Fallout3NV);
        let player = world.spawn();
        world.insert_resource(crate::components::PlayerEntity(Some(player)));
        world.insert_resource(CharacterRuleset::new(LevelingModel::FO3));
        world.insert_resource(crate::oblivion_rest::RestSession::default());
        world.insert_resource(crate::components::GameTimeRes::frozen_at(23.0));
        world.insert_resource(PendingSleep::default());
        world.insert_resource(SleepCompletions::default());
        let bed = world.spawn();
        world.insert(
            bed,
            Furniture {
                markers: vec![FurnitureMarker {
                    local_offset: [0.0; 3],
                    heading_z_radians: None,
                    animation_type: 2,
                    kind: FurnitureMarkerKind::Sleep,
                }],
            },
        );
        world.insert(bed, byroredux_scripting::ActivateEvent { activator: player });
        bed_use_system(&world, 0.0);
        apply(&world, RestAction::SetHours(6));
        publish(&world, &page(GameMenuPage::SleepWait));
        assert!(simulation_paused(&world, false), "the rest menu holds the game");
        // Half a second choosing hours: the quest's block runs as the menu opens and is not due again for five seconds.
        for _ in 0..30 {
            run_menu_mode_frame(&world, FRAME);
        }
        apply(&world, RestAction::Confirm);
        world
    };
    let queued = |world: &World| world.resource::<PendingSleep>().0;
    let clock = |world: &World| world.resource::<crate::components::GameTimeRes>().absolute_hours();
    let completions = |world: &World| world.resource::<SleepCompletions>().0.len();

    // Slept through: no script objects, so the paused frame runs the clock.
    let world = confirmed_sleep(false);
    assert_eq!((queued(&world), clock(&world)), (6.0, 23.0), "queued for scripts to read, the clock not yet run");
    assert!(snapshot(&world).is_some(), "the surface stays up until the clock runs");
    run_menu_mode_frame(&world, FRAME);
    assert_eq!((queued(&world), clock(&world), completions(&world)), (0.0, 29.0, 1));
    assert!(snapshot(&world).is_none(), "the session ends with the sleep");

    // Woken: the quest's block ran first, emptied the queue, and the sleep never happened.
    let world = confirmed_sleep(true);
    assert_eq!((queued(&world), clock(&world)), (6.0, 23.0));
    run_menu_mode_frame(&world, FRAME);
    assert_eq!((queued(&world), clock(&world), completions(&world)), (0.0, 23.0, 0), "woken before the clock ran");
    assert!(snapshot(&world).is_none());
}

/// #7730 — a movie's canvas is registered under a key, after the canvas a reloaded layer carried
/// over is released: an unkeyed slot is retired for good once released, and a key that is still held
/// yields a second slot. Tests have no GPU, so the order is pinned in the source; the registry's own
/// reuse rule is `keyed_rgba_slots_are_reused_only_after_release`.
#[test]
fn a_movie_canvas_takes_its_released_slot_back() {
    let src = include_str!("../menu_stack.rs");
    let body = src.split("pub(crate) fn open_movie_menu(").nth(1).expect("open_movie_menu");
    let body = body.split("pub(crate) fn drop_movie_layer(").next().unwrap();
    let release = body.find("drop_texture(&ctx.device, old)").expect("a carried-over canvas is released");
    let register = body.find("register_rgba_keyed(").expect("the canvas is keyed");
    assert!(release < register, "released before the keyed registration, or the key is still held");
    assert!(!body.contains(".register_rgba("), "no unkeyed canvas registration");
}

/// #7933 — `ui.close` on the Skyrim dialogue or message box movie runs that movie's own teardown (the conversation
/// ends; the box is answered and its surface closes), ahead of the bare layer drop that left the driver's handle set.
/// Tests have no movie stack, so the branch order is pinned in the source.
#[test]
fn closing_the_dialogue_or_message_box_movie_lets_its_driver_go() {
    let src = include_str!("../menu_stack.rs");
    let body = src.split("fn close_menu(").nth(1).expect("close_menu");
    let body = body.split("MenuSurface::Native { page } if page == NativeMenu::MessageBox.page()").next().unwrap();
    let bare_drop = body.find("self.drop_movie_layer(&menu)").expect("the generic movie arm");
    for teardown in ["self.close_dialogue_movie()", "self.close_message_box_surface()", "answer_message_box(&self.world, choice)"] {
        let at = body.find(teardown).unwrap_or_else(|| panic!("the movie branch runs {teardown}"));
        assert!(at < bare_drop, "{teardown} comes before the bare layer drop");
    }
    assert!(body.contains("Self::leave_dialogue_page(&self.world, true)"), "the conversation ends with the movie");
}
