use super::*;

fn native(page: NativeMenu) -> MenuSurface {
    MenuSurface::Native { page: page.page().to_owned() }
}

fn def(game: MenuGame, name: &str) -> MenuDef {
    tables::table(game).by_name(name).unwrap_or_else(|| panic!("{} has no menu {name}", game.label())).clone()
}

const ALL_GAMES: [MenuGame; 4] = [MenuGame::Oblivion, MenuGame::Fallout3NV, MenuGame::Skyrim, MenuGame::Fallout4];

/// GUI-REG-004 / -006 — the compiled-in Phase 0 tables parse, and the rows the design names carry
/// the flags it states.
#[test]
fn phase0_tables_parse_with_the_flags_the_design_states() {
    // Row counts of the checked-in flags tables (plus the console row the coded games add).
    assert_eq!(tables::table(MenuGame::Skyrim).menus().iter().filter(|d| d.basis == FlagsBasis::Sourced).count(), 34);
    assert_eq!(tables::table(MenuGame::Fallout4).menus().iter().filter(|d| d.basis == FlagsBasis::Sourced).count(), 29);

    // Skyrim: the HUD (0x18902) carries neither kModal nor kPausesGame; InventoryMenu keeps
    // CommonLibSSE's 0xA481; the dialogue menu (0x4400) does not pause but shows a cursor.
    let hud = def(MenuGame::Skyrim, "HUD Menu");
    assert_eq!(hud.flags, MenuFlags::HUD | MenuFlags::ALLOWS_SAVING);
    assert_eq!(hud.target, TargetSurface::Movie);
    let inventory = def(MenuGame::Skyrim, "InventoryMenu");
    assert!(inventory.flags.contains(MenuFlags::PAUSES_GAME | MenuFlags::MENU_MODE | MenuFlags::CLAIMS_INPUT));
    assert_eq!(inventory.target, TargetSurface::Native("Inventory".into()));
    let dialogue = def(MenuGame::Skyrim, "Dialogue Menu");
    assert!(!dialogue.flags.contains(MenuFlags::PAUSES_GAME) && dialogue.flags.contains(MenuFlags::CLAIMS_INPUT));
    assert_eq!(def(MenuGame::Skyrim, "MessageBoxMenu").target, TargetSurface::Movie);
    assert_eq!(def(MenuGame::Skyrim, "MessageBoxMenu").document.as_deref(), Some("interface\\messagebox.swf"));
    assert_eq!(def(MenuGame::Skyrim, "Top Menu").basis, FlagsBasis::EngineDefault);
    assert_eq!(def(MenuGame::Skyrim, "Top Menu").flags, MenuFlags::NONE);
    assert_eq!(tables::table(MenuGame::Skyrim).by_document("Interface/HUDMenu.swf").map(|d| d.name.as_str()), Some("HUD Menu"));

    // Fallout 4: the VATS menu never pauses (VATS-UI-007); MessageBoxMenu 0x080184dd does.
    assert!(!def(MenuGame::Fallout4, "VATSMenu").flags.contains(MenuFlags::PAUSES_GAME));
    assert!(def(MenuGame::Fallout4, "MessageBoxMenu").flags.contains(MenuFlags::PAUSES_GAME));
    assert!(!def(MenuGame::Fallout4, "HUDMenu").flags.contains(MenuFlags::MENU_MODE));

    // Fallout 3 / New Vegas: codes joined by xNVSE name; everything modal except the overlays,
    // the VATS menu (no pause by policy) and the dialogue menu (no pause by engine default).
    let fallout = |name: &str| def(MenuGame::Fallout3NV, name);
    assert_eq!(fallout("MessageMenu").code, Some(1001));
    assert_eq!((fallout("InventoryMenu").code, fallout("InventoryMenu").class), (Some(1002), MenuClass::BigFour));
    let pause = fallout("StartMenu");
    assert_eq!(pause.code, Some(1013));
    assert_eq!(pause.document.as_deref(), Some(r"menus\options\start_menu.xml"));
    assert_eq!(pause.target, TargetSurface::MenuXml);
    assert_eq!(pause.fallback, TargetSurface::Native(NativeMenu::Pause.page().into()));
    assert_eq!(fallout("BarterMenu").code, Some(1053));
    assert_eq!(fallout("CreditsMenu").code, Some(1047));
    assert_eq!(fallout("LockPickMenu").code, Some(1014));
    assert_eq!(fallout("RaceSexMenu").code, Some(1036));
    assert_eq!(fallout("HUDMainMenu").code, Some(1004));
    assert_eq!(fallout("HUDMainMenu").flags, MenuFlags::HUD);
    assert_eq!(fallout("InventoryMenu").document.as_deref(), Some("menus\\main\\inventory_menu.xml"));
    assert_eq!(fallout("InventoryMenu").target, TargetSurface::MenuXml);
    assert_eq!(fallout("InventoryMenu").fallback, TargetSurface::Native("Inventory".into()));
    assert_eq!(fallout("DialogMenu").flags, MenuFlags::MENU_MODE | MenuFlags::CLAIMS_INPUT);
    assert_eq!(fallout("VATSMenu").flags, MenuFlags::MENU_MODE | MenuFlags::CLAIMS_INPUT);
    assert_eq!(pause.flags, MenuFlags::PAUSES_GAME | MenuFlags::MENU_MODE | MenuFlags::CLAIMS_INPUT);
    assert_eq!(fallout("QuickKeysMenu").flags, MenuFlags::NONE);

    // Oblivion: codes joined by the CS name; barter is the container menu 1008.
    let oblivion = |name: &str| def(MenuGame::Oblivion, name);
    assert_eq!(oblivion("ContainerMenu").code, Some(1008));
    assert_eq!(oblivion("PauseMenu").code, Some(1013));
    assert_eq!(oblivion("OptionsMenu").code, Some(1015));
    assert_eq!(oblivion("MessageMenu").code, Some(1001));
    assert_eq!(oblivion("MagicMenu").class, MenuClass::BigFour);
    assert_eq!(oblivion("HUDReticleMenu").code, Some(1006));
    for (page, code) in [(NativeMenu::SleepWait, 1012), (NativeMenu::LevelUp, 1027)] {
        let menu = oblivion(page.menu_name(MenuGame::Oblivion));
        assert_eq!(menu.code, Some(code));
        assert_eq!(menu.target, TargetSurface::MenuXml);
        assert_eq!(menu.fallback, TargetSurface::Native(page.page().into()));
        assert!(menu.flags.contains(MenuFlags::PAUSES_GAME | MenuFlags::CLAIMS_INPUT));
    }
}

/// Every vanilla menu code of the code tables is some menu's code (no code is dropped by the join).
#[test]
fn every_vanilla_menu_code_names_a_menu() {
    for (game, tsv) in [(MenuGame::Fallout3NV, tables_tsv::FALLOUT), (MenuGame::Oblivion, tables_tsv::OBLIVION)] {
        for line in tsv.lines().skip(1) {
            let cells: Vec<&str> = line.split('\t').collect();
            let Ok(code) = cells[0].parse::<u32>() else { continue };
            if code < 1000 || cells[4] != "yes" {
                continue;
            }
            assert!(tables::table(game).by_code(code).is_some(), "{}: code {code} names no menu", game.label());
        }
    }
}

mod tables_tsv {
    pub const FALLOUT: &str = include_str!("../../../../../../docs/data/game-ui/menu-codes-fnv-fo3.tsv");
    pub const OBLIVION: &str = include_str!("../../../../../../docs/data/game-ui/menu-codes-oblivion.tsv");
}

/// GUI-PAGE-001 — every native page registers under a menu the game's table lists, except the
/// crafting page where the game has no crafting menu (an engine name with the default flags).
#[test]
fn native_pages_register_under_the_game_menu_names() {
    use NativeMenu::*;
    for game in ALL_GAMES {
        for page in [Pause, Settings, Inventory, Dialogue, MessageBox, Barter, Crafting, CharGen, Console, Loading, Hud] {
            let name = page.menu_name(game);
            let engine_coined = page == Crafting && matches!(game, MenuGame::Oblivion | MenuGame::Fallout4);
            assert_eq!(tables::table(game).by_name(name).is_some(), !engine_coined, "{} {page:?} -> {name}", game.label());
        }
    }
    assert_eq!(Dialogue.menu_name(MenuGame::Fallout3NV), "DialogMenu");
    assert_eq!(tables::table(MenuGame::Fallout3NV).by_name("DialogMenu").unwrap().code, Some(1009));
}

#[test]
fn the_sleep_wait_page_pauses_and_claims_input_in_each_menu_family() {
    for game in ALL_GAMES {
        let mut registry = MenuRegistry::new(game);
        let name = NativeMenu::SleepWait.menu_name(game);
        registry.publish([(name.to_owned(), native(NativeMenu::SleepWait))]);
        assert!(registry.paused(), "{} rest should pause", game.label());
        assert_eq!(registry.input_owner().map(|entry| entry.name.as_str()), Some(name));
    }
}

#[test]
fn the_skyrim_sleep_wait_movie_owns_input() {
    let mut registry = MenuRegistry::new(MenuGame::Skyrim);
    let name = NativeMenu::SleepWait.menu_name(MenuGame::Skyrim);
    registry.publish([(name.to_owned(), MenuSurface::Movie {
        path: "interface\\sleepwaitmenu.swf".to_owned(),
        profile: "SkyrimAvm1".to_owned(),
    })]);
    assert!(registry.paused());
    assert_eq!(registry.input_owner().map(|entry| entry.name.as_str()), Some(name));
}

/// GUI-REG-001/002/003/009/011 — the stack, the derived answers, and the HUD under a modal.
#[test]
fn registry_answers_from_the_stack() {
    let mut registry = MenuRegistry::new(MenuGame::Skyrim);
    registry.publish([("HUD Menu".to_owned(), native(NativeMenu::Hud))]);
    assert!(registry.is_open("hud menu"));
    assert!(!registry.menu_mode() && !registry.paused() && !registry.menu_mode_query(0));
    assert!(registry.input_owner().is_none());

    // A modal over the HUD: both open, the modal owns input, the game pauses.
    registry.publish([
        ("HUD Menu".to_owned(), native(NativeMenu::Hud)),
        ("InventoryMenu".to_owned(), native(NativeMenu::Inventory)),
    ]);
    assert_eq!(registry.entries().iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["HUD Menu", "InventoryMenu"]);
    assert!(registry.is_open("HUD Menu") && registry.is_open("InventoryMenu"));
    assert_eq!(registry.input_owner().map(|e| e.name.as_str()), Some("InventoryMenu"));
    assert!(registry.paused() && registry.papyrus_in_menu_mode() && registry.menu_mode());

    // A message box opened on top takes input; closing it returns input to the inventory.
    registry.open("MessageBoxMenu", MenuSurface::Movie { path: "interface\\messagebox.swf".into(), profile: "Skyrim".into() });
    assert_eq!(registry.input_owner().map(|e| e.name.as_str()), Some("MessageBoxMenu"));
    assert!(registry.close("messageboxmenu").is_some());
    assert_eq!(registry.input_owner().map(|e| e.name.as_str()), Some("InventoryMenu"));

    // The dialogue menu: open and claiming input, but no pause, so IsInMenuMode is false.
    registry.publish([
        ("HUD Menu".to_owned(), native(NativeMenu::Hud)),
        ("Dialogue Menu".to_owned(), native(NativeMenu::Dialogue)),
    ]);
    assert!(!registry.is_open("InventoryMenu"));
    assert!(!registry.papyrus_in_menu_mode());
    assert_eq!(registry.input_owner().map(|e| e.name.as_str()), Some("Dialogue Menu"));

    // A HUD published after a modal still goes under it.
    registry.publish([("Dialogue Menu".to_owned(), native(NativeMenu::Dialogue))]);
    registry.publish([
        ("Dialogue Menu".to_owned(), native(NativeMenu::Dialogue)),
        ("HUD Menu".to_owned(), native(NativeMenu::Hud)),
    ]);
    assert_eq!(registry.entries()[0].name, "HUD Menu");
}

/// GUI-REG-002 — `MenuMode` types and codes on a coded game; the operator overlay answers only
/// `MenuMode 3`.
#[test]
fn menu_mode_types_and_codes() {
    let mut registry = MenuRegistry::new(MenuGame::Fallout3NV);
    registry.publish([
        ("HUDMainMenu".to_owned(), native(NativeMenu::Hud)),
        ("Console".to_owned(), native(NativeMenu::Console)),
    ]);
    assert!(registry.menu_mode_query(1004), "the HUD answers its own code");
    assert!(registry.menu_mode_query(3), "the overlay answers the console type");
    assert!(!registry.menu_mode_query(0) && !registry.menu_mode() && !registry.paused());
    assert_eq!(registry.input_owner().map(|e| e.name.as_str()), Some("Console"));

    registry.open("InventoryMenu", native(NativeMenu::Inventory));
    assert!(registry.menu_mode_query(0) && registry.menu_mode_query(1) && registry.menu_mode_query(1002));
    assert!(!registry.menu_mode_query(2) && !registry.menu_mode_query(1001));
    assert!(registry.menu_mode_block_runs(None) && registry.menu_mode_block_runs(Some(1002)));
    assert!(!registry.menu_mode_block_runs(Some(1004)), "the HUD is not a menu-mode menu");
    registry.close("InventoryMenu");

    let race = registry.name_for_code(1036).unwrap();
    registry.open(race, native(NativeMenu::CharGen));
    assert!(registry.menu_mode_query(2) && registry.menu_mode_query(1036) && registry.paused());

    let report = registry.report();
    assert!(report[0].starts_with("ui.menus: game=fallout3nv open=3 input_owner=RaceSexMenu paused=yes menu_mode=yes devices=0"), "{report:?}");
    assert!(report[1].contains("HUDMainMenu code=1004 surface=native Hud flags=hud basis=default"), "{report:?}");
}

/// GUI-EVT-001 — every opening and closing, whether published or opened / closed directly, leaves
/// one transition under the table's spelling; a menu that stays up, or takes a new surface, leaves
/// none. The queue is bounded.
#[test]
fn openings_and_closings_leave_transitions_for_the_script_events() {
    let transition = |name: &str, opening: bool| MenuTransition { name: name.to_owned(), opening };
    let mut registry = MenuRegistry::new(MenuGame::Fallout4);
    registry.publish([("HUDMenu".to_owned(), native(NativeMenu::Hud))]);
    registry.publish([("hudmenu".to_owned(), native(NativeMenu::Hud))]);
    registry.open("containermenu", MenuSurface::Movie { path: "interface\\containermenu.swf".into(), profile: "Fallout 4".into() });
    registry.open("ContainerMenu", native(NativeMenu::Inventory));
    assert_eq!(registry.drain_transitions(), [transition("HUDMenu", true), transition("ContainerMenu", true)]);
    assert!(registry.drain_transitions().is_empty(), "drained");

    // A publish that leaves the container out closes it; a direct close of an absent menu is silent.
    registry.publish([("HUDMenu".to_owned(), native(NativeMenu::Hud))]);
    assert!(registry.close("ContainerMenu").is_none());
    assert_eq!(registry.drain_transitions(), [transition("ContainerMenu", false)]);

    for _ in 0..(MAX_PENDING_MENU_TRANSITIONS + 10) {
        registry.open("PauseMenu", native(NativeMenu::Pause));
        registry.close("PauseMenu");
    }
    let kept = registry.drain_transitions();
    assert_eq!(kept.len(), MAX_PENDING_MENU_TRANSITIONS);
    assert_eq!(kept.last(), Some(&transition("PauseMenu", false)), "the newest are kept");
}

/// GUI-EVT-003 — a script function resolves to the menu the per-game inventory says it opens, by
/// that menu's game-facing name (and code, on a coded game), case-insensitively.
#[test]
fn script_functions_resolve_to_the_inventory_menu() {
    let named = |game: MenuGame, function: &str| tables::table(game).by_script_function(function).map(|def| (def.name.clone(), def.code));
    assert_eq!(named(MenuGame::Skyrim, "ShowRaceMenu").map(|(n, _)| n), Some("RaceSex Menu".to_owned()));
    assert_eq!(named(MenuGame::Skyrim, "showgiftmenu").map(|(n, _)| n), Some("GiftMenu".to_owned()));
    assert_eq!(named(MenuGame::Fallout4, "ShowRaceMenu").map(|(n, _)| n), Some("LooksMenu".to_owned()));
    assert_eq!(named(MenuGame::Fallout4, "ShowSPECIALMenu").map(|(n, _)| n), Some("SPECIALMenu".to_owned()));
    assert_eq!(named(MenuGame::Fallout3NV, "ShowSPECIALBookMenuParams").and_then(|(_, code)| code), Some(1060));
    assert_eq!(named(MenuGame::Fallout3NV, "ShowRecipeMenu").and_then(|(_, code)| code), Some(1077));
    assert_eq!(named(MenuGame::Oblivion, "ShowBirthsignMenu").and_then(|(_, code)| code), Some(1029));
    assert_eq!(named(MenuGame::Skyrim, "NotAMenuFunction"), None);
}

/// #7521 — `ui.open` opens an `S3:<page>` target through [`NativeMenu::from_page`], so every
/// page name a Phase 0 inventory gives has to parse. An absent menu reports the one fallback the
/// registry produces.
#[test]
fn every_inventory_native_page_parses_and_an_absent_menu_reports_recorded() {
    let mut pages = 0;
    for game in ALL_GAMES {
        for menu in tables::table(game).menus() {
            for surface in [&menu.target, &menu.fallback] {
                if let TargetSurface::Native(page) = surface {
                    let parsed = NativeMenu::from_page(page);
                    assert_eq!(parsed.map(NativeMenu::page), Some(page.as_str()), "{}: {}", game.label(), menu.name);
                    pages += 1;
                }
            }
        }
    }
    assert!(pages > 0, "no inventory row names a native page");
    assert_eq!(MenuSurface::Absent.to_string(), "absent fallback=recorded");
}
