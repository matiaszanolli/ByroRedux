//! Game-profile loading, re-exported from `byroredux-game-detect`.
//!
//! The loader moved out of the binary so the launcher reads the same registry
//! the engine launches from (`docs/engine/launcher.md` §12 Q6). This shim
//! keeps `crate::game_profiles::…` working for every existing call site.

use std::path::PathBuf;

pub use byroredux_game_detect::profiles::{
    load_default, load_launch_defaults, resolve_games_root, resolve_profile_root, selected_user_path,
};
use byroredux_game_detect::profiles::LaunchDefaults;

/// Resolve the shared games root exactly as a `--game` launch does: a typed
/// `--games-root` wins, then the config's `[defaults].games_root`, then the
/// environment and built-in tiers of [`resolve_games_root`]. The profile
/// expander, the load-order import's profile check and the Studio gallery all
/// go through this one helper so their tiers cannot drift apart (#8055).
pub(crate) fn resolve_launch_games_root(
    cli_games_root: Option<&str>,
    defaults: &LaunchDefaults,
) -> PathBuf {
    resolve_games_root(cli_games_root.or(defaults.games_root.as_deref()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #8055 — the shared resolver keeps `--games-root` above the config's
    /// `[defaults].games_root` and uses the config tier when no flag was typed.
    #[test]
    fn launch_games_root_takes_the_cli_then_the_config_default() {
        let defaults = LaunchDefaults {
            games_root: Some("/config/games".to_owned()),
            ..LaunchDefaults::default()
        };
        assert_eq!(
            resolve_launch_games_root(Some("/cli/games"), &defaults),
            PathBuf::from("/cli/games")
        );
        assert_eq!(
            resolve_launch_games_root(None, &defaults),
            PathBuf::from("/config/games")
        );
    }
}
