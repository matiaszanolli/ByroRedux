//! Skyrim `hudmenu.swf` protocol pins (M48.6).
//!
//! Needs a real Skyrim SE `Data/` directory (`BYROREDUX_SKYRIMSE_DATA`, else
//! the canonical install path), so the pin is `#[ignore]`d: plain `cargo test`
//! stays hermetic, and the real-data lane's `--ignored` run fails on a
//! missing archive instead of skipping green (#6999).
//!
//! Pins the menu→engine half of the Scaleform HUD protocol from the
//! installed vanilla movie: every `GameDelegate.call` site in
//! `hudmenu.swf`'s bytecode — the requests the driver
//! (`byroredux/src/scaleform_hud.rs`) must answer through its
//! `ScaleformHostBridge` response handlers.
//!
//! The engine→movie half is pinned live: vanilla hudmenu registers only
//! the standard GameDelegate pair (`call`, `respond`) on
//! ExternalInterface, asserted by the `hud.debug` gate in
//! `docs/smoke-tests/m48-6-skyrim-hud.sh` — `respond` is the driver's
//! push surface (Ruffle has no GFx object-path invoke).

use byroredux_ui::avm1_host::referenced_host_methods;
use byroredux_ui::ScaleformHostCatalog;
use byroredux_ui::ScaleformProfile;
use byroredux_ui::{PathOp, PathOutcome, ScaleformValue, SwfPlayer};

/// The game's `Data/` directory; an explicitly set override must exist.
fn data_dir() -> std::path::PathBuf {
    use byroredux_plugin::esm::test_paths::{data_dir, SKYRIM_SE_DEFAULT, SKYRIM_SE_ENV};
    data_dir(SKYRIM_SE_ENV, SKYRIM_SE_DEFAULT)
}

#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn hudmenu_host_calls_are_pinned_and_cataloged() {
    let dir = data_dir();
    let archive =
        byroredux_bsa::BsaArchive::open(dir.join("Skyrim - Interface.bsa")).expect("open Interface BSA");
    let swf = archive.extract("interface\\hudmenu.swf").expect("extract hudmenu.swf");

    let inventory = referenced_host_methods(&swf).expect("hudmenu.swf scans as AVM1");
    let methods: Vec<&str> = inventory.methods.iter().map(String::as_str).collect();
    assert_eq!(
        methods,
        ["GetButtonFromUserEvent", "PlaySound", "RegisterHUDComponents", "myLog"],
        "vanilla hudmenu's full host-call surface — a new name here means the \
         driver's protocol service needs review"
    );
    // Two dynamic call sites the walk cannot see; documented, not pinned
    // to zero — hudmenu builds some method names at runtime.
    assert_eq!(inventory.unresolved, 2);

    let catalog = ScaleformHostCatalog::for_profile(ScaleformProfile::SkyrimAvm1);
    for name in &methods {
        assert!(
            catalog.find(name).is_some(),
            "hudmenu calls '{name}' — the catalog must know it"
        );
    }
}

/// #6826 — the registered `call` callback reaches the HUD handlers through
/// `GameDelegate.receiveCall`, but only after `_root.InitExtensions()` has registered their keys.
/// The engine feeds the members by path and runs neither, so nothing depends on this route.
#[test]
#[ignore = "needs Skyrim SE game data on disk and a wgpu device"]
fn the_call_callback_reaches_the_hud_handlers_only_after_init_extensions() {
    const HEALTH: &str = "_root.HUDMovieBaseInstance.lastHealthMeterPercent";
    const COMPASS: &str = "_root.HUDMovieBaseInstance.CompassRect._x";
    let archive = byroredux_bsa::BsaArchive::open(data_dir().join("Skyrim - Interface.bsa"))
        .expect("open Interface BSA");
    let mut player = SwfPlayer::from_resource_provider(
        std::sync::Arc::new(archive),
        "interface\\hudmenu.swf",
        1280,
        720,
        None,
    )
    .expect("load hudmenu.swf with its imports");
    let tick = |player: &mut SwfPlayer| (0..10).for_each(|_| player.tick(1.0 / 30.0));
    let read = |player: &mut SwfPlayer, path: &str| match player.path_op(&PathOp::Get(path.into())) {
        PathOutcome::Found(ScaleformValue::Number(value)) => value,
        other => panic!("{path}: {other:?}"),
    };
    let feed = |player: &mut SwfPlayer| {
        let number = ScaleformValue::Number;
        for (name, arguments) in [
            ("SetHealthMeterPercent", vec![number(35.0), ScaleformValue::Bool(false)]),
            ("SetCompassAngle", vec![number(90.0), number(90.0), ScaleformValue::Bool(true)]),
        ] {
            let mut call = vec![ScaleformValue::String(name.into())];
            call.extend(arguments);
            assert!(
                player.invoke_callback("call", call).is_some(),
                "the movie registers the `call` callback"
            );
        }
    };

    tick(&mut player);
    let before = (read(&mut player, HEALTH), read(&mut player, COMPASS));
    feed(&mut player);
    tick(&mut player);
    assert_eq!((read(&mut player, HEALTH), read(&mut player, COMPASS)), before);

    player.path_op(&PathOp::Call("_root.InitExtensions".into(), Vec::new()));
    tick(&mut player);
    feed(&mut player);
    tick(&mut player);
    assert_eq!(read(&mut player, HEALTH), 35.0);
    assert_ne!(read(&mut player, COMPASS), before.1);
}
