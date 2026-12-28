//! Skyrim's Loading Menu movie over the transition's original LSCR model stage.

use byroredux_core::character::{CharacterLevel, CharacterRuleset};
use byroredux_core::ecs::World;
use byroredux_core::ecs::resources::menu_registry::{MenuGame, MenuRegistry, TargetSurface};
use byroredux_ui::{PathOp, PathOutcome, ScaleformValue as Value, UiLayer, UiManager, WhenAbsent};

pub(crate) const MENU: &str = "Loading Menu";
const ROOT: &str = "_root.Menu_mc";

pub(crate) struct LoadingMovie {
    pub(crate) layer: String,
    pub(crate) ready: bool,
    attempts: u8,
}

fn player_info(world: &World) -> [Value; 3] {
    // Copied out: `CharacterRuleset` is taken before `CharacterLevel` elsewhere, so no level borrow is held
    // while reading it (#8116).
    let Some(level) = crate::systems::PlayerEntity::get(world)
        .and_then(|player| world.get::<CharacterLevel>(player).map(|level| *level))
    else {
        return [Value::Undefined, Value::Undefined, Value::Bool(false)];
    };
    let threshold = world
        .try_resource::<CharacterRuleset>()
        .map(|ruleset| ruleset.leveling.xp_to_next(level.level));
    let progress = threshold
        .filter(|threshold| threshold.is_finite() && *threshold > 0.0)
        .map_or(0.0, |threshold| {
            (f64::from(level.xp) * 100.0 / f64::from(threshold)).clamp(0.0, 100.0)
        });
    [
        Value::String(level.level.to_string()),
        Value::Number(progress),
        Value::Bool(true),
    ]
}

fn configure(layer: &mut UiLayer, tip: Option<&str>, player: [Value; 3]) {
    layer.set_stage_transparent();
    let bridge = layer.host_bridge();
    let tip = tip.map_or(Value::Null, |tip| Value::String(tip.to_owned()));
    bridge.set_response("RequestLoadingText", tip);
    bridge.set_response_values("RequestPlayerInfo", player);
}

fn start(layer: &mut UiLayer) -> bool {
    let stage = [
        ("x".into(), Value::Number(0.0)),
        ("y".into(), Value::Number(0.0)),
        ("width".into(), Value::Number(1280.0)),
        ("height".into(), Value::Number(720.0)),
    ];
    layer.path_op(
        PathOp::Set(
            "Stage.visibleRect".into(),
            Value::Object(stage.into_iter().collect()),
        ),
        WhenAbsent::Refuse,
    );
    matches!(
        layer.path_op(
            PathOp::Call(format!("{ROOT}.FadeInMenu"), vec![]),
            WhenAbsent::Refuse
        ),
        PathOutcome::Found(_)
    )
}

impl crate::App {
    pub(crate) fn step_loading_movie(&mut self) {
        if !self.loading_screen.active() {
            if let Some(movie) = self.ui.loading_movie.take() {
                self.drop_movie_layer(&movie.layer);
            }
            return;
        }
        if let Some(movie) = self.ui.loading_movie.as_mut() {
            if !movie.ready
                && let Some(layer) = self
                    .ui
                    .manager
                    .as_mut()
                    .and_then(|manager| manager.layer_mut(&movie.layer))
            {
                movie.ready = start(layer);
                if movie.ready {
                    log::info!("{MENU}: fed the current loading tip and player level");
                } else {
                    movie.attempts += 1;
                    if movie.attempts == 8 {
                        log::warn!(
                            "{MENU}: the movie could not be initialized; the loading cover uses its native presentation"
                        );
                        let name = movie.layer.clone();
                        self.ui.loading_movie = None;
                        self.drop_movie_layer(&name);
                    }
                }
            }
            return;
        }
        // Select a surface only on the opening beat. A failed movie uses the
        // same loading cover until that transition finishes.
        if !self.loading_screen.waiting_for_presentation()
            || self.loading_screen.active_stage().is_none()
        {
            return;
        }
        let path = self
            .world
            .try_resource::<MenuRegistry>()
            .and_then(|registry| {
                let def = registry.table().by_name(MENU)?;
                (registry.game() == MenuGame::Skyrim && def.target == TargetSurface::Movie)
                    .then(|| def.document.clone())
                    .flatten()
            });
        let Some(path) = path else { return };
        let line = match self.open_movie_menu(MENU, Some(&path), MenuGame::Skyrim) {
            Ok(line) => line,
            Err(error) => {
                log::warn!("{error}; the loading cover uses its native presentation");
                return;
            }
        };
        let name = UiManager::installed_menu_name(&path);
        let Some(manager) = self.ui.manager.as_mut() else {
            return;
        };
        let layer = manager.layer_mut(&name).expect("loading movie just opened");
        if layer.texture().is_none() {
            self.drop_movie_layer(&name);
            return;
        }
        configure(layer, self.loading_screen.tip(), player_info(&self.world));
        // Bind the first timeline frame before the presentation gate can
        // advance the scene transition.
        manager.tick_layer(&name, 1.0 / 30.0);
        let ready = manager.layer_mut(&name).is_some_and(start);
        if ready {
            log::info!("{MENU}: fed the current loading tip and player level");
        }
        log::info!("{line} — the loading cover");
        self.ui.loading_movie = Some(LoadingMovie {
            layer: name,
            ready,
            attempts: 1,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #8116 — `GetXPForNextLevel` reads `CharacterRuleset` then `CharacterLevel`. The loading screen reads both too
    /// and must not keep the level borrowed across the ruleset; running both records the orders for the detector.
    #[test]
    fn player_info_and_the_xp_condition_share_the_lock_order() {
        use byroredux_core::character::LevelingModel;
        use byroredux_scripting::condition::{ConditionFunction, evaluate_function};

        let mut world = World::new();
        world.insert_resource(CharacterRuleset::new(LevelingModel::FNV));
        let player = world.spawn();
        // FNV curve: level 10 needs 1550 XP for the next, so 155 is a tenth.
        world.insert(player, CharacterLevel { level: 10, xp: 155 });
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));

        let threshold = evaluate_function(ConditionFunction::GetXPForNextLevel, &Default::default(), player, &world);
        assert_eq!(threshold, 1550.0);
        assert_eq!(
            player_info(&world),
            [Value::String("10".into()), Value::Number(10.0), Value::Bool(true)]
        );
    }

    #[test]
    #[ignore = "needs Skyrim SE's installed interface archive and a Vulkan device"]
    fn installed_skyrim_loading_movie_requests_and_displays_the_tip_and_level() {
        let path = "interface\\loadingmenu.swf";
        let data = byroredux_plugin::esm::test_paths::skyrim_se_data_dir();
        let archive = byroredux_bsa::BsaArchive::open(data.join("Skyrim - Interface.bsa")).unwrap();
        let mut manager = UiManager::new(640, 360);
        manager
            .load_swf_from_resource_provider(std::sync::Arc::new(archive), path, path, None)
            .unwrap();
        let name = UiManager::installed_menu_name(path);
        for _ in 0..4 {
            manager.tick_layer(&name, 1.0 / 30.0);
        }
        let layer = manager.layer_mut(&name).unwrap();
        configure(
            layer,
            Some("Loading test tip"),
            [
                Value::String("12".into()),
                Value::Number(25.0),
                Value::Bool(true),
            ],
        );
        assert!(start(layer));
        let calls = layer.drain_host_calls();
        for method in ["RequestPlayerInfo", "RequestLoadingText"] {
            assert!(
                calls
                    .iter()
                    .any(|call| call.method == method
                        && call.class == byroredux_ui::HostClass::Served)
            );
        }
        for (path, expected) in [
            ("LoadingText.text", "Loading test tip"),
            ("LevelMeterRect.LevelNumberLabel.text", "12"),
        ] {
            assert_eq!(
                layer.path_op(PathOp::Get(format!("{ROOT}.{path}")), WhenAbsent::Refuse),
                PathOutcome::Found(Value::String(expected.into()))
            );
        }
    }
}
