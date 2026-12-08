//! TOML loader for the [`GameProfileRegistry`].
//!
//! The registry resource itself lives in `byroredux-core` (so the debug-server
//! can read it without depending on this crate); this module parses
//! `assets/debug_profiles.toml`, the per-user override
//! `~/.byroredux/profiles.toml`, and the `[roots]` table detection writes,
//! into core's [`GameProfileEntry`] values. Every file missing = an empty
//! registry, never an error.
//!
//! Lives here rather than in the engine binary because the launcher needs the
//! *same* registry the engine will launch from: two readers of one file would
//! be free to disagree about which archives a game needs, which is exactly the
//! class of bug a pre-launch validator exists to catch (see
//! `docs/engine/launcher.md` §12 Q6).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use byroredux_core::ecs::{GameProfileEntry, GameProfileRegistry, GameRelease};
use serde::Deserialize;

/// Path inside the engine source tree where the default profile
/// file lives. The loader tries the per-user override after the
/// shipped file so user-edited entries replace defaults with the
/// same key.
pub const DEFAULT_PROFILES_PATH: &str = "assets/debug_profiles.toml";

/// Default shared games root when neither `--games-root`, `[defaults].games_root` nor
/// `BYROREDUX_GAMES_ROOT` is set: one developer's Linux Steam library, so on any other machine
/// it names a missing directory (the engine says so and points at `byro-detect --write`). Phase 20.
pub const DEFAULT_GAMES_ROOT: &str = "/mnt/data/SteamLibrary/steamapps/common";

/// Resolve the shared games root, in priority order (#7189: four tiers, the first two folded
/// into `cli_arg` by the caller):
///   1. `--games-root <path>` on the command line
///   2. `[defaults].games_root` in the profiles config (the engine passes
///      `--games-root` or else this as `cli_arg`)
///   3. `BYROREDUX_GAMES_ROOT` environment variable
///   4. [`DEFAULT_GAMES_ROOT`]
///
/// A profile's own root (its `[roots]` override, or `byro-detect --write`'s record) is resolved
/// separately and wins over this shared root for that game (`resolve_profile_root`).
///
/// Used by `--game <key>` CLI expansion to turn a profile's
/// `subdir` into an absolute path. Phase 20.
pub fn resolve_games_root(cli_arg: Option<&str>) -> PathBuf {
    if let Some(path) = cli_arg {
        return PathBuf::from(path);
    }
    if let Ok(env) = std::env::var("BYROREDUX_GAMES_ROOT")
        && !env.is_empty() {
            return PathBuf::from(env);
        }
    PathBuf::from(DEFAULT_GAMES_ROOT)
}

/// Resolve a value against the current directory when it is relative.
/// #5476: the launcher spawns the engine with
/// `current_dir(engine.parent())`, so a relative `--profiles` path would
/// otherwise resolve against the ENGINE's directory; `current_dir`
/// failing leaves the value untouched so the downstream error message
/// names what was actually attempted. Shared by byro-detect and
/// byro-launcher (previously two hand-synced copies, both edited by
/// #5476 on the same day).
pub fn absolutise_against_cwd(value: impl AsRef<std::path::Path>) -> PathBuf {
    let value = value.as_ref();
    if value.is_absolute() {
        return value.to_path_buf();
    }
    std::env::current_dir()
        .map(|cwd| cwd.join(value))
        .unwrap_or_else(|_| value.to_path_buf())
}

/// #5739 — the strict `--profiles <path>` argument arm both tools share.
/// The caller has already consumed the `--profiles` flag; this takes the
/// value (a following flag is a usage error — #5167/#5294: a mistyped
/// flag must not silently retarget real writes at the default profiles
/// file) and absolutises it (#5476). A second occurrence is the
/// caller's distinct error to report, so this returns the parsed path
/// only.
pub fn parse_profiles_arg<'a>(
    args: &mut impl Iterator<Item = &'a std::ffi::OsString>,
) -> Result<PathBuf, String> {
    let value = args
        .next()
        .filter(|value| {
            !value.is_empty() && !value.to_string_lossy().starts_with('-')
        })
        .ok_or_else(|| "--profiles needs a path".to_string())?;
    Ok(absolutise_against_cwd(value))
}

/// Compose a profile's data directory from `games_root` + the
/// profile's `subdir` field. Used at `--game <key>` expansion
/// time when the profile's `root` is empty. Returns the explicit
/// `entry.root` unchanged when set (per-user override path). Phase 20.
pub fn resolve_profile_root(entry: &GameProfileEntry, games_root: &Path) -> PathBuf {
    if !entry.root.is_empty() {
        return PathBuf::from(&entry.root);
    }
    if !entry.subdir.is_empty() {
        return games_root.join(&entry.subdir);
    }
    PathBuf::new()
}

/// Serde landing type for one profile block — same shape as
/// [`GameProfileEntry`] but with serde derives. The loader maps
/// this onto the core type so the protocol crate's wire format
/// and the in-engine resource share one source of truth (the
/// core type), without dragging serde into core.
#[derive(Debug, Deserialize)]
struct ProfileEntryDe {
    name: String,
    #[serde(default)]
    root: String,
    /// Game folder under the shared games root (e.g. `Fallout 4/Data`).
    /// Combined with `BYROREDUX_GAMES_ROOT` / `--games-root` at
    /// load time when `root` is empty. Phase 20.
    #[serde(default)]
    subdir: String,
    esm: String,
    #[serde(default)]
    default_bsas: Vec<String>,
    #[serde(default)]
    default_textures_bsas: Vec<String>,
    #[serde(default)]
    default_scripts_bsas: Vec<String>,
    #[serde(default)]
    default_sounds_bsas: Vec<String>,
    #[serde(default)]
    default_materials_bsas: Vec<String>,
    /// Present-only add-on archives (AE resource pack / Creation Club).
    /// See `GameProfileEntry::optional_bsas` — #3924.
    #[serde(default)]
    optional_bsas: Vec<String>,
    #[serde(default)]
    new_game_worldspace: Option<String>,
    #[serde(default)]
    new_game_grid: Option<String>,
    #[serde(default)]
    new_game_radius: Option<u32>,
    #[serde(default)]
    new_game_cell: Option<String>,
    #[serde(default)]
    sample_cells: Vec<String>,
    /// `[[profiles.<key>.releases]]` — alternate releases chosen by the
    /// files present. See `GameProfileEntry::releases`.
    #[serde(default)]
    releases: Vec<ReleaseDe>,
}

/// Serde landing type for one `[[profiles.<key>.releases]]` block. An absent
/// list inherits the profile's own, which is not the same as an empty one.
#[derive(Debug, Deserialize)]
struct ReleaseDe {
    name: String,
    default_bsas: Option<Vec<String>>,
    default_textures_bsas: Option<Vec<String>>,
    default_scripts_bsas: Option<Vec<String>>,
    default_sounds_bsas: Option<Vec<String>>,
    default_materials_bsas: Option<Vec<String>>,
}

impl From<ReleaseDe> for GameRelease {
    fn from(de: ReleaseDe) -> Self {
        Self {
            name: de.name,
            default_bsas: de.default_bsas,
            default_textures_bsas: de.default_textures_bsas,
            default_scripts_bsas: de.default_scripts_bsas,
            default_sounds_bsas: de.default_sounds_bsas,
            default_materials_bsas: de.default_materials_bsas,
        }
    }
}

impl From<ProfileEntryDe> for GameProfileEntry {
    fn from(de: ProfileEntryDe) -> Self {
        Self {
            name: de.name,
            root: de.root,
            subdir: de.subdir,
            esm: de.esm,
            default_bsas: de.default_bsas,
            default_textures_bsas: de.default_textures_bsas,
            default_scripts_bsas: de.default_scripts_bsas,
            default_sounds_bsas: de.default_sounds_bsas,
            default_materials_bsas: de.default_materials_bsas,
            optional_bsas: de.optional_bsas,
            new_game_worldspace: de.new_game_worldspace,
            new_game_grid: de.new_game_grid,
            new_game_radius: de.new_game_radius,
            new_game_cell: de.new_game_cell,
            sample_cells: de.sample_cells,
            releases: de.releases.into_iter().map(GameRelease::from).collect(),
        }
    }
}

/// Serde landing type for the optional `[defaults]` table — the
/// launch defaults that let `cargo run` (and `--bench-hold`) boot
/// straight into a game/cell with no CLI flags. Every field is
/// optional; an absent table or field falls back to the engine's
/// built-in behaviour (the spinning-cube demo when no game is set).
#[derive(Debug, Default, Deserialize)]
struct DefaultsDe {
    /// Profile key (a `[profiles.<key>]` block) loaded when no
    /// `--game` / `--esm` / `--mesh` / `--cmd` flag is given.
    #[serde(default)]
    game: Option<String>,
    /// Cell editor ID loaded when a profile is resolved and no
    /// `--cell` / `--grid` / `--wrld` flag is given.
    #[serde(default)]
    cell: Option<String>,
    /// Shared games root override (same role as `--games-root` /
    /// `BYROREDUX_GAMES_ROOT`). Lets a non-Steam install point the
    /// whole registry at one folder from the config file.
    #[serde(default)]
    games_root: Option<String>,
    /// REND-#1451 — initial point/spot attenuation knee fraction for
    /// the `LightTuning` resource, so a benched value persists across
    /// runs without a `light.atten` command each session.
    #[serde(default)]
    light_atten_knee: Option<f32>,
    /// REND-#1451 — start with the legacy window-only attenuation.
    #[serde(default)]
    light_atten_legacy: Option<bool>,
}

/// Resolved launch defaults (the `[defaults]` table), merged across
/// the shipped file and the per-user override (user fields win when
/// present). All fields optional — callers apply only what is set.
#[derive(Debug, Default, Clone)]
pub struct LaunchDefaults {
    pub game: Option<String>,
    pub cell: Option<String>,
    pub games_root: Option<String>,
    pub light_atten_knee: Option<f32>,
    pub light_atten_legacy: Option<bool>,
}

impl LaunchDefaults {
    /// Overlay `other` onto `self`: every `Some` field in `other`
    /// replaces `self`'s value. Used to let the per-user override's
    /// `[defaults]` win over the shipped file's, field by field.
    fn overlay(&mut self, other: DefaultsDe) {
        if other.game.is_some() {
            self.game = other.game;
        }
        if other.cell.is_some() {
            self.cell = other.cell;
        }
        if other.games_root.is_some() {
            self.games_root = other.games_root;
        }
        if other.light_atten_knee.is_some() {
            self.light_atten_knee = other.light_atten_knee;
        }
        if other.light_atten_legacy.is_some() {
            self.light_atten_legacy = other.light_atten_legacy;
        }
    }
}

#[derive(Debug, Deserialize)]
struct ProfilesFile {
    #[serde(default)]
    profiles: BTreeMap<String, ProfileEntryDe>,
    #[serde(default)]
    defaults: DefaultsDe,
}

/// Load profiles using the engine-default + user-override merge
/// rule. User-override entries replace shipped entries with the
/// same key; keys appearing in only one file pass through.
/// Apply `[roots]` entries over an already-merged registry, replacing only
/// each entry's `root`.
///
/// Split out of [`load_default`] because that function reads the real user's
/// home directory; this is the part with the actual rule in it. An override
/// naming no known profile is reported and skipped individually, so one stale
/// key cannot cost the user every other detected path.
fn apply_root_overrides(
    roots: BTreeMap<String, String>,
    out: &mut BTreeMap<String, GameProfileEntry>,
) {
    for (key, root) in roots {
        match out.get_mut(&key) {
            Some(entry) => entry.root = root,
            None => eprintln!(
                "[roots] {key:?} names no known profile; ignoring (known keys: {:?})",
                out.keys().collect::<Vec<_>>()
            ),
        }
    }
}

/// [`load_default`] with the per-user layer named explicitly — the seam
/// the launcher and `byro-detect` use (#5476) so the registry they
/// validate against comes from the SAME file they were pointed at,
/// rather than from this process's own environment/home. `load_default`
/// delegates with the selected user path.
pub fn load_with_user_path(user_path: Option<&std::path::Path>) -> GameProfileRegistry {
    load_default_from(user_path)
}

pub fn load_default() -> GameProfileRegistry {
    load_default_from(selected_user_path().as_deref())
}

fn load_default_from(user_path: Option<&std::path::Path>) -> GameProfileRegistry {
    let mut out: BTreeMap<String, GameProfileEntry> = BTreeMap::new();

    // Shipped defaults: CWD-relative first (cargo run from repo root), then
    // binary-parent-relative (release ships) — `byroredux_core::paths`.
    if let Some(shipped) = byroredux_core::paths::shipped_asset(DEFAULT_PROFILES_PATH) {
        merge_from(&shipped, &mut out);
    }

    // Per-user override (#5294 — $BYRO_PROFILES when the launcher pointed
    // the engine at a different file, else the home default; #5476 —
    // this is the layer `load_with_user_path` names explicitly).
    if let Some(user_path) = user_path
        && user_path.exists() {
            merge_from(user_path, &mut out);
        }

    // Root overrides from the selected user file. An explicit path is the
    // file the caller was pointed at; only the default loader falls back to
    // `$BYRO_PROFILES` / the home file. Applied *after* both merges and
    // touching only `root`,
    // which is the whole reason detection writes a narrow table instead of a
    // full `[profiles.<key>]` block: a shipped profile that later gains an
    // archive must still gain it on a machine detection has touched. See
    // `byroredux_game_detect::overrides`.
    if let Some(user_path) = root_overrides_path(user_path, selected_user_path()) {
        match crate::RootOverrides::load(&user_path) {
            Ok(overrides) => apply_root_overrides(overrides.roots, &mut out),
            Err(error) => eprintln!("[roots] could not read {}: {error}", user_path.display()),
        }
    }

    // Expand `~/...` prefixes on roots so the registry's consumers
    // get a ready-to-use absolute path.
    for entry in out.values_mut() {
        entry.root = expand_home(&entry.root);
    }

    GameProfileRegistry::new(out)
}

fn root_overrides_path(
    user_path: Option<&std::path::Path>,
    selected_path: Option<PathBuf>,
) -> Option<PathBuf> {
    user_path.map(std::path::Path::to_path_buf).or(selected_path)
}

fn merge_from(path: &Path, out: &mut BTreeMap<String, GameProfileEntry>) {
    let contents = match std::fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => {
            log::warn!("debug profiles: failed to read {}: {}", path.display(), e);
            return;
        }
    };
    let parsed: ProfilesFile = match toml::from_str(&contents) {
        Ok(p) => p,
        Err(e) => {
            log::warn!("debug profiles: failed to parse {}: {}", path.display(), e);
            return;
        }
    };
    let added = parsed.profiles.len();
    for (k, v) in parsed.profiles {
        out.insert(k, GameProfileEntry::from(v));
    }
    log::info!(
        "debug profiles: loaded {} entries from {}",
        added,
        path.display(),
    );
}

/// The ordered config files to read, shipped-first then per-user
/// override: `[assets/debug_profiles.toml (CWD or exe-parent), <selected
/// per-user file>]`, filtered to those that exist. [`load_launch_defaults`]
/// consumes this so the `[defaults]` layer stays in lockstep with the
/// profile merge's file selection — and (#5476, completing #5294) the
/// per-user layer follows the SAME `selected_user_path()` selector the
/// profile merge uses, so `$BYRO_PROFILES` redirects `[defaults]` too
/// instead of leaving it on the home file. `user_path` is the injected
/// per-user layer (the test seam; production callers pass
/// `selected_user_path().as_deref()`).
fn ordered_config_paths_with(user_path: Option<&std::path::Path>) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    paths.extend(byroredux_core::paths::shipped_asset(DEFAULT_PROFILES_PATH));
    if let Some(user_path) = user_path
        && user_path.exists() {
            paths.push(user_path.to_path_buf());
        }
    paths
}

/// Load the merged `[defaults]` launch table from the shipped file +
/// per-user override (user fields win, field by field). Missing files
/// / missing table → all-`None` defaults (engine keeps its built-in
/// behaviour). Parse failures log a warning and are skipped — never an
/// error, so a typo in the config can't brick the launch.
pub fn load_launch_defaults() -> LaunchDefaults {
    load_launch_defaults_from(selected_user_path().as_deref())
}

/// [`load_launch_defaults`] with the per-user layer named explicitly
/// (the #5476 test seam; production callers go through the selector).
fn load_launch_defaults_from(user_path: Option<&std::path::Path>) -> LaunchDefaults {
    let mut out = LaunchDefaults::default();
    for path in ordered_config_paths_with(user_path) {
        let contents = match std::fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) => {
                log::warn!("launch defaults: failed to read {}: {}", path.display(), e);
                continue;
            }
        };
        match toml::from_str::<ProfilesFile>(&contents) {
            Ok(parsed) => out.overlay(parsed.defaults),
            Err(e) => {
                log::warn!("launch defaults: failed to parse {}: {}", path.display(), e);
            }
        }
    }
    // Expand a leading `~/` on games_root so callers get an absolute
    // path (mirrors the profile-root expansion in `load_default`).
    out.games_root = out.games_root.as_deref().map(expand_home);
    out
}

/// `path` with a leading `~/` replaced by the home directory; unchanged
/// otherwise, or when there is no home directory. Every reader of a
/// hand-written path in the profiles file goes through this, so the engine,
/// the launcher and `byro-detect` agree on what it names (#7755).
pub(crate) fn expand_home(path: &str) -> String {
    match (path.strip_prefix("~/"), home_dir()) {
        (Some(rest), Some(home)) => home.join(rest).to_string_lossy().into_owned(),
        _ => path.to_owned(),
    }
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// The per-user profiles file the engine reads when the standard location
/// is right: `~/.byroredux/profiles.toml` (#5294). `None` when no home
/// directory can be determined — the engine then simply skips the
/// per-user layer, while callers that must *write* the file (the
/// launcher, `byro-detect --write`) treat that as an error rather than
/// falling back to a cwd-relative path the engine never reads.
pub fn user_profiles_path() -> Option<PathBuf> {
    home_dir().map(|home| home.join(".byroredux").join("profiles.toml"))
}

/// Environment override that selects the profiles file the engine reads
/// (#5294): the launcher exports it on the engine it spawns whenever its
/// own `--profiles` names a different file, so "ready" in a custom-file
/// launcher and the engine it starts agree. Every per-user layer of
/// [`load_default`] — the profile merge and both `[roots]` passes —
/// follows this one selector, so a custom file stays self-consistent
/// across profiles and roots.
pub const PROFILES_ENV: &str = "BYRO_PROFILES";

/// The per-user profiles file the engine reads this run: `$BYRO_PROFILES` when set, else
/// [`user_profiles_path`]. What a "this entry came from your profiles file" message names (#7754).
pub fn selected_user_path() -> Option<PathBuf> {
    selected_user_path_from(std::env::var_os(PROFILES_ENV))
}

fn selected_user_path_from(env: Option<std::ffi::OsString>) -> Option<PathBuf> {
    env.map(PathBuf::from).or_else(user_profiles_path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// #5476 — `[defaults]` follows the selected per-user file, not the
    /// home default: `load_launch_defaults` consumes
    /// `ordered_config_paths`, whose per-user layer now runs through the
    /// same `selected_user_path()` selector the profile merge uses.
    /// Pre-fix an engine started with `BYRO_PROFILES=X` took profiles and
    /// `[roots]` from X but `game`/`games_root`/light defaults from
    /// `~/.byroredux/profiles.toml`.
    #[test]
    fn launch_defaults_follow_the_selected_user_file() {
        let dir = tempfile::tempdir().unwrap();
        let selected = dir.path().join("selected.toml");
        std::fs::write(
            &selected,
            "[defaults]\ngame = \"starfield\"\ngames_root = \"/selected/root\"\n",
        )
        .unwrap();
        let home_file = dir.path().join("home-profiles.toml");
        std::fs::write(
            &home_file,
            "[defaults]\ngame = \"fallout4\"\ngames_root = \"/home/root\"\n",
        )
        .unwrap();

        // The selected file wins even though a home file exists.
        let defaults = load_launch_defaults_from(Some(&selected));
        assert_eq!(defaults.game.as_deref(), Some("starfield"));
        assert_eq!(
            defaults.games_root.as_deref(),
            Some("/selected/root"),
            "[defaults] must come from the selected file, not the home default (#5476)"
        );

        // Unset → the home default (unchanged behaviour).
        let defaults = load_launch_defaults_from(Some(&home_file));
        assert_eq!(defaults.game.as_deref(), Some("fallout4"));
    }

    /// #5294 — `$BYRO_PROFILES` selects the per-user file `load_default`
    /// reads (profile merge and both `[roots]` passes); unset falls back
    /// to the home default, and neither invents a cwd-relative path.
    #[test]
    fn selected_user_path_prefers_the_env_override() {
        let from_env =
            |value: Option<&str>| selected_user_path_from(value.map(std::ffi::OsString::from));
        assert_eq!(
            from_env(Some("/tmp/alt-profiles.toml")),
            Some(PathBuf::from("/tmp/alt-profiles.toml"))
        );
        let fallback = from_env(None).expect("this machine has a home dir");
        assert_eq!(fallback, user_profiles_path().unwrap());
        assert!(
            fallback.ends_with(".byroredux/profiles.toml"),
            "the default is the per-user file the engine documents, not a \
             cwd-relative path: {}",
            fallback.display()
        );
    }

    #[test]
    fn explicit_profile_file_also_supplies_root_overrides() {
        let explicit = PathBuf::from("explicit-profiles.toml");
        let selected = PathBuf::from("selected-profiles.toml");
        assert_eq!(
            root_overrides_path(Some(&explicit), Some(selected.clone())),
            Some(explicit),
            "an explicit --profiles file owns its [roots] overlay"
        );
        assert_eq!(
            root_overrides_path(None, Some(selected.clone())),
            Some(selected),
            "the default loader falls back to the selected user file"
        );
        assert_eq!(root_overrides_path(None, None), None);
    }

    #[test]
    fn shipped_profiles_name_each_new_game_target() {
        // #7188 — the cell form (FNV, FO3, Oblivion) had no test: a typo here falls through to the
        // empty default scene silently. Each value cites its vanilla record in the shipped file.
        let mut parsed: ProfilesFile =
            toml::from_str(include_str!("../../../assets/debug_profiles.toml")).expect("the shipped profiles parse");
        let mut target = |key: &str| {
            let entry: GameProfileEntry = parsed.profiles.remove(key).unwrap_or_else(|| panic!("{key}")).into();
            (
                entry.has_new_game_target(),
                entry.new_game_cell,
                entry.new_game_worldspace,
                entry.new_game_grid,
            )
        };
        let cell = |name: &str| (true, Some(name.to_owned()), None, None);
        assert_eq!(target("fnv"), cell("GSDocMitchellHouse"));
        assert_eq!(target("fo3"), cell("Vault101d"));
        assert_eq!(target("oblivion"), cell("ImperialDungeon01"));
        assert_eq!(target("skyrim_se"), (true, None, Some("Tamriel".to_owned()), Some("5,-24".to_owned())));
        assert_eq!(
            target("fo4"),
            (true, None, Some("SanctuaryHillsWorld".to_owned()), Some("-20,22".to_owned()))
        );
        assert_eq!(target("starfield"), (false, None, None, None), "no new-game target authored");
    }

    #[test]
    fn parses_in_memory_toml() {
        let toml = r#"
[profiles.fnv]
name = "FNV"
root = "/tmp/nonexistent-path-for-test"
esm = "FalloutNV.esm"
default_bsas = ["Fallout - Meshes.bsa"]
default_textures_bsas = []
default_scripts_bsas = ["Fallout - Misc.bsa"]
default_sounds_bsas = ["Fallout - Sound.bsa"]
new_game_worldspace = "WastelandNV"
new_game_grid = "0,0"
new_game_radius = 2
sample_cells = ["GSDocMitchellHouse"]
        "#;
        let parsed: ProfilesFile = toml::from_str(toml).expect("parse");
        assert_eq!(parsed.profiles.len(), 1);
        let p = &parsed.profiles["fnv"];
        assert_eq!(p.name, "FNV");
        assert_eq!(p.default_bsas, vec!["Fallout - Meshes.bsa"]);
        assert_eq!(p.default_scripts_bsas, vec!["Fallout - Misc.bsa"]);
        assert_eq!(p.default_sounds_bsas, vec!["Fallout - Sound.bsa"]);
        assert_eq!(p.new_game_worldspace.as_deref(), Some("WastelandNV"));
        assert_eq!(p.new_game_grid.as_deref(), Some("0,0"));
        assert_eq!(p.new_game_radius, Some(2));
        // is_usable lives on core's GameProfileEntry — round-
        // trip the converted entry to exercise it.
        let entry: GameProfileEntry = ProfileEntryDe {
            name: p.name.clone(),
            root: p.root.clone(),
            subdir: p.subdir.clone(),
            esm: p.esm.clone(),
            default_bsas: p.default_bsas.clone(),
            default_textures_bsas: p.default_textures_bsas.clone(),
            default_scripts_bsas: p.default_scripts_bsas.clone(),
            default_sounds_bsas: p.default_sounds_bsas.clone(),
            default_materials_bsas: p.default_materials_bsas.clone(),
            optional_bsas: p.optional_bsas.clone(),
            new_game_worldspace: p.new_game_worldspace.clone(),
            new_game_grid: p.new_game_grid.clone(),
            new_game_radius: p.new_game_radius,
            new_game_cell: p.new_game_cell.clone(),
            sample_cells: p.sample_cells.clone(),
            releases: Vec::new(),
        }
        .into();
        assert!(!entry.is_usable());
    }

    /// An omitted list in a release inherits the profile's; a written one —
    /// even empty — replaces it.
    #[test]
    fn a_release_replaces_only_the_lists_it_names() {
        let toml = r#"
[profiles.skyrim_se]
name = "Skyrim Special Edition"
esm = "Skyrim.esm"
default_bsas = ["Skyrim - Meshes0.bsa"]
default_scripts_bsas = ["Skyrim - Misc.bsa"]
default_sounds_bsas = ["Skyrim - Voices_en0.bsa"]

[[profiles.skyrim_se.releases]]
name = "Skyrim (2011)"
default_bsas = ["Skyrim - Meshes.bsa"]
default_sounds_bsas = []
        "#;
        let mut parsed: ProfilesFile = toml::from_str(toml).expect("parse");
        let entry = GameProfileEntry::from(parsed.profiles.remove("skyrim_se").unwrap());
        assert_eq!(entry.releases.len(), 1);

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Skyrim - Meshes.bsa"), b"x").unwrap();
        let chosen = entry.for_data_dir(dir.path());
        assert_eq!(chosen.name, "Skyrim (2011)");
        assert_eq!(chosen.default_bsas, ["Skyrim - Meshes.bsa"]);
        assert_eq!(
            chosen.default_scripts_bsas,
            ["Skyrim - Misc.bsa"],
            "inherited"
        );
        assert!(
            chosen.default_sounds_bsas.is_empty(),
            "written empty replaces"
        );
        assert_eq!(chosen.esm, "Skyrim.esm");
    }

    #[test]
    fn parses_defaults_table() {
        let toml = r#"
[defaults]
game = "fnv"
cell = "GSProspectorSaloonInterior"
light_atten_knee = 0.4

[profiles.fnv]
name = "FNV"
esm = "FalloutNV.esm"
        "#;
        let parsed: ProfilesFile = toml::from_str(toml).expect("parse");
        assert_eq!(parsed.defaults.game.as_deref(), Some("fnv"));
        assert_eq!(
            parsed.defaults.cell.as_deref(),
            Some("GSProspectorSaloonInterior")
        );
        assert_eq!(parsed.defaults.light_atten_knee, Some(0.4));
        assert_eq!(parsed.defaults.games_root, None);
    }

    #[test]
    fn missing_defaults_table_is_all_none() {
        let toml = "[profiles.fnv]\nname = \"FNV\"\nesm = \"FalloutNV.esm\"\n";
        let parsed: ProfilesFile = toml::from_str(toml).expect("parse");
        assert!(parsed.defaults.game.is_none());
        assert!(parsed.defaults.cell.is_none());
        assert!(parsed.defaults.light_atten_knee.is_none());
    }

    #[test]
    fn launch_defaults_overlay_user_wins_field_by_field() {
        // Shipped sets game+cell; user overrides only cell + adds knee.
        let mut acc = LaunchDefaults::default();
        let shipped: ProfilesFile =
            toml::from_str("[defaults]\ngame = \"fnv\"\ncell = \"ShippedCell\"\n").unwrap();
        acc.overlay(shipped.defaults);
        let user: ProfilesFile =
            toml::from_str("[defaults]\ncell = \"UserCell\"\nlight_atten_knee = 0.35\n").unwrap();
        acc.overlay(user.defaults);

        assert_eq!(
            acc.game.as_deref(),
            Some("fnv"),
            "shipped game survives (user didn't set it)"
        );
        assert_eq!(acc.cell.as_deref(), Some("UserCell"), "user cell wins");
        assert_eq!(acc.light_atten_knee, Some(0.35), "user-only field applies");
    }

    #[test]
    fn user_override_replaces_shipped_entry() {
        let mut out = BTreeMap::new();
        let mut shipped = tempfile::NamedTempFile::new().unwrap();
        writeln!(
            shipped,
            "[profiles.fnv]\nname = \"shipped FNV\"\nroot = \"\"\nesm = \"FalloutNV.esm\"\n"
        )
        .unwrap();
        merge_from(shipped.path(), &mut out);
        assert_eq!(out["fnv"].name, "shipped FNV");

        let mut user = tempfile::NamedTempFile::new().unwrap();
        writeln!(
            user,
            "[profiles.fnv]\nname = \"user FNV\"\nroot = \"/games/fnv\"\nesm = \"FalloutNV.esm\"\n"
        )
        .unwrap();
        merge_from(user.path(), &mut out);
        assert_eq!(out["fnv"].name, "user FNV");
        assert_eq!(out["fnv"].root, "/games/fnv");
    }
}

#[cfg(test)]
mod root_override_tests {
    use super::*;

    fn registry() -> BTreeMap<String, GameProfileEntry> {
        BTreeMap::from([(
            "fnv".to_owned(),
            GameProfileEntry {
                name: "Fallout New Vegas".into(),
                subdir: "Fallout New Vegas/Data".into(),
                esm: "FalloutNV.esm".into(),
                default_bsas: vec!["Fallout - Meshes.bsa".into()],
                ..GameProfileEntry::default()
            },
        )])
    }

    /// The reason detection writes `[roots]` rather than a full profile block:
    /// the override sets the path and leaves the curated archive lists intact,
    /// so a later engine update that adds an archive still takes effect.
    #[test]
    fn an_override_sets_the_root_and_preserves_everything_else() {
        let mut out = registry();
        apply_root_overrides(
            BTreeMap::from([("fnv".to_owned(), "/detected/FNV/Data".to_owned())]),
            &mut out,
        );
        let entry = &out["fnv"];
        assert_eq!(entry.root, "/detected/FNV/Data");
        assert_eq!(entry.esm, "FalloutNV.esm");
        assert_eq!(entry.default_bsas, vec!["Fallout - Meshes.bsa".to_owned()]);
        assert_eq!(entry.subdir, "Fallout New Vegas/Data");
    }

    /// `resolve_profile_root` prefers an explicit `root`, so an override is
    /// what actually redirects a `--game <key>` launch off the default games
    /// root — the point of the whole write-back.
    #[test]
    fn an_override_redirects_profile_root_resolution() {
        let mut out = registry();
        apply_root_overrides(
            BTreeMap::from([("fnv".to_owned(), "/detected/FNV/Data".to_owned())]),
            &mut out,
        );
        assert_eq!(
            resolve_profile_root(&out["fnv"], Path::new("/wrong/games/root")),
            PathBuf::from("/detected/FNV/Data")
        );
    }

    /// One stale key must not cost the user their other detected paths.
    #[test]
    fn an_unknown_key_is_skipped_without_disturbing_the_rest() {
        let mut out = registry();
        apply_root_overrides(
            BTreeMap::from([
                ("morrowind".to_owned(), "/nope".to_owned()),
                ("fnv".to_owned(), "/detected/FNV/Data".to_owned()),
            ]),
            &mut out,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out["fnv"].root, "/detected/FNV/Data");
    }
}
