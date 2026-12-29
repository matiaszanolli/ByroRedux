//! `--import-load-order <source>`: import a legacy load order into a mod profile (PRD legacy-mod-compatibility
//! LMC-ID-006, #6670), then exit. No window, no Vulkan.
//!
//! ```text
//! byroredux --game fnv --import-load-order ~/MO2/profiles/Default [--write ~/.byroredux/boot.toml]
//! byroredux --game fo4 --import-load-order "<Data>/vortex.deployment.json" --import-load-order <Plugins.txt>
//! byroredux --boot ~/.byroredux/boot.toml --cell GSProspectorSaloonInterior
//! ```
//!
//! A source is a `plugins.txt`, a `loadorder.txt`, a Mod Organizer 2 profile directory or a Vortex deployment
//! (`vortex.deployment.json`, or the `Data` directory holding it); the flag repeats, so a Vortex deployment takes the
//! game's own `plugins.txt` beside it. The game is the one the session's base master names (`--game`), and its rules
//! decide the order ([`byroredux_plugin::load_order_import`]), and the order is then activated as boot will activate it
//! (LMC-ID-011, #7596): a plugin with a missing or disabled master is left out with its dependents, a master listed
//! late moves ahead of its dependent, and each change is a note, so the last plugin, which boot gives to `--esm`, is
//! one that can load last. The command prints the active plugins in load order with
//! the root each comes from, the mod roots lowest priority first, and one note per entry it could not resolve.
//! `--write <path>` stores the profile in the launcher's boot request (its `[mods]` table; the rest of an existing
//! request is kept), which `--boot <path>` expands into `--master` / `--esm` / `--mod-root` like any profile. The
//! launcher reads `boot.toml` for that game's `[mods]` and writes its own `launcher-boot.toml` (#7746).

use std::path::{Path, PathBuf};

use anyhow::Context;
use byroredux_boot_request::{BootRequest, ModsSpec};
use byroredux_plugin::load_order_import::{
    activate_imported, import, rules_for, ImportSource, ImportedProfile, LoadOrderMethod,
};

use crate::cli_args::{parse_all_string_args, parse_string_arg};

/// The flag naming a source, repeatable.
pub(crate) const IMPORT_FLAG: &str = "--import-load-order";
/// Where to store the imported profile.
const WRITE_FLAG: &str = "--write";

pub(crate) fn run(args: &[String]) -> anyhow::Result<()> {
    // The game's base master: `--game` appends it as an `--esm`, after any the command line gave.
    let base = parse_all_string_args(args, "--esm")
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
        .context("--import-load-order needs --game <key> (or --esm <base master path>) to name the game")?;
    let data_dir = base.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_path_buf();
    let (header, game) = byroredux_plugin::activation::read_plugin_header(&base)?;
    let rules = rules_for(game, header.hedr_version, header.record_version)
        .with_context(|| format!("{}: no load-order import for {game:?}", base.display()))?;
    let given = parse_all_string_args(args, IMPORT_FLAG);
    anyhow::ensure!(!given.is_empty(), "{IMPORT_FLAG} needs a source");
    let sources: Vec<ImportSource> =
        given.iter().map(|source| ImportSource::detect(Path::new(source))).collect::<anyhow::Result<_>>()?;
    let mut imported = import(&sources, &data_dir, &rules);
    // #7596 — the profile is written as it will activate: boot gives the last plugin to `--esm`, which must activate
    // and load last, so an unmet master there would refuse the whole profile.
    activate_imported(&mut imported, &data_dir);
    let method = match rules.method {
        LoadOrderMethod::Timestamp => "file-time order",
        LoadOrderMethod::Textfile => "loadorder.txt order",
        LoadOrderMethod::Asterisk => "asterisk plugins.txt order",
    };
    println!("load-order import: {game:?} ({method}), Data {}", data_dir.display());
    report_lines(&imported).iter().for_each(|line| println!("{line}"));
    if let Some(path) = parse_string_arg(args, WRITE_FLAG) {
        // `--game` was consumed by the profile expander; read it from the command line as typed.
        let typed: Vec<String> = std::env::args().collect();
        let key = parse_string_arg(&typed, "--game");
        let defaults = crate::game_profiles::load_launch_defaults();
        let typed_games_root = parse_string_arg(&typed, "--games-root");
        let profile_dir = |profile: &str| profile_data_dir(profile, typed_games_root.as_deref(), &defaults);
        write_request(Path::new(&path), &imported, &given, &profile_name(&sources), key.as_deref(), &data_dir, &profile_dir)?;
        println!("load-order import: wrote [mods] to {path}; launch with --boot {path}");
    }
    Ok(())
}

/// The import as the command prints it.
fn report_lines(imported: &ImportedProfile) -> Vec<String> {
    let root_label = |index: Option<usize>| match index {
        None => "Data".to_owned(),
        Some(i) => imported.roots[i].path.file_name().map_or("?".to_owned(), |n| n.to_string_lossy().to_lowercase()),
    };
    let mut lines = vec![format!("plugins ({}), load order:", imported.plugins.len())];
    lines.extend(
        imported
            .plugins
            .iter()
            .enumerate()
            .map(|(position, plugin)| format!("  {position:3}  {}  [{}]", plugin.name, root_label(plugin.root))),
    );
    lines.push(format!("mod roots ({}), lowest priority first:", imported.roots.len()));
    lines.extend(imported.roots.iter().enumerate().map(|(position, root)| {
        format!("  {position:3}  {}  {}  {}", root_label(Some(position)), root.kind, root.path.display())
    }));
    lines.push(format!("notes ({}):", imported.notes.len()));
    lines.extend(imported.notes.iter().map(|note| format!("  {note}")));
    lines
}

/// Store the profile in the boot request at `path`: its `[mods]` replaced, the rest of an existing request kept. A new
/// request names the game by the `--game` key the command line gave. An existing request for another game or install
/// is refused (#7597): its `[game]` and `[action]` would carry over, and the profile written beside them would pair
/// this game's plugins with the other game's session, which boot then refuses. `game_key` is that `--game` key and
/// `data_dir` the Data directory the import ran for; `name` is [`profile_name`]. With no `--game` (the game named by
/// `--esm`), an existing profile request is kept only when `profile_dir` resolves its profile to `data_dir` (#7881).
fn write_request(
    path: &Path,
    imported: &ImportedProfile,
    sources: &[String],
    name: &str,
    game_key: Option<&str>,
    data_dir: &Path,
    profile_dir: &dyn Fn(&str) -> Option<PathBuf>,
) -> anyhow::Result<()> {
    let mut request = if path.exists() {
        let existing = BootRequest::load(path)
            .with_context(|| format!("{WRITE_FLAG} {}: read the existing request", path.display()))?;
        if let Some(other) = existing.other_install(game_key, data_dir) {
            anyhow::bail!(
                "{WRITE_FLAG} {}: the existing boot request is for {other}, not the game this import ran for; writing \
                 would keep its [game] and [action] beside this profile. Write to another path, or delete the file",
                path.display()
            );
        }
        // `other_install` takes a profile request as matching when no key is given; the profile's own Data directory
        // tells instead.
        if game_key.is_none() && !existing.is_self_contained() {
            let theirs = existing.game.profile.trim();
            let canonical = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            if profile_dir(theirs).is_none_or(|dir| canonical(&dir) != canonical(data_dir)) {
                anyhow::bail!(
                    "{WRITE_FLAG} {}: the existing boot request is for profile '{theirs}', whose Data directory is not \
                     {}; writing would keep its [game] and [action] beside this profile. Give --game <key> for this \
                     game, write to another path, or delete the file",
                    path.display(),
                    data_dir.display()
                );
            }
        }
        existing
    } else {
        let key = game_key
            .with_context(|| format!("{WRITE_FLAG} needs --game <key> to name the game of a new boot request"))?;
        BootRequest::for_profile(key)
    };
    request.mods = mods_spec(imported, sources, name);
    request.save(path).with_context(|| format!("{WRITE_FLAG} {}", path.display()))?;
    Ok(())
}

/// The Data directory profile `key` resolves to, as `--game` would resolve it: `games_root` is a typed
/// `--games-root` and `defaults` supplies `[defaults].games_root` before the environment/default tiers.
/// `None` for a key the registry does not hold.
fn profile_data_dir(
    key: &str,
    games_root: Option<&str>,
    defaults: &byroredux_game_detect::profiles::LaunchDefaults,
) -> Option<PathBuf> {
    let registry = crate::game_profiles::load_default();
    profile_data_dir_from(key, games_root, defaults, &registry)
}

/// [`profile_data_dir`] with the registry handed in, so tests can pin the games-root tiers without
/// reading the machine's profiles file (#8055).
fn profile_data_dir_from(
    key: &str,
    games_root: Option<&str>,
    defaults: &byroredux_game_detect::profiles::LaunchDefaults,
    registry: &byroredux_core::ecs::GameProfileRegistry,
) -> Option<PathBuf> {
    let entry = registry.get(key).or_else(|| registry.get(&key.to_ascii_lowercase()))?;
    let root = crate::game_profiles::resolve_launch_games_root(games_root, defaults);
    let dir = crate::game_profiles::resolve_profile_root(entry, &root);
    (!dir.as_os_str().is_empty()).then_some(dir)
}

/// The profile's name (LMC-SET-004): the folder of the MO2 profile among the sources, taken from the path
/// [`ImportSource::detect`] resolved (absolute, `.` and `..` gone) and not from the string as typed (#7753).
/// Typed, a Vortex deployment given as its `Data` directory was named `Data`, an MO2 profile given as `.` had no
/// name at all, and the profile's MCM and JsonUtil data, keyed by this name, moved with the spelling. A load
/// order with no MO2 profile has no folder to name it, and takes the default profile.
fn profile_name(sources: &[ImportSource]) -> String {
    sources
        .iter()
        .find_map(|source| match source {
            ImportSource::Mo2Profile(dir) => dir.file_name(),
            _ => None,
        })
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn mods_spec(imported: &ImportedProfile, sources: &[String], name: &str) -> ModsSpec {
    ModsSpec {
        load_order: imported.plugins.iter().map(|plugin| plugin.name.clone()).collect(),
        roots: imported.roots.iter().map(|root| root.path.to_string_lossy().into_owned()).collect(),
        imported_from: sources.join("; "),
        name: name.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_plugin::load_order_import::{ImportedPlugin, ImportedRoot};

    /// A profile registry that holds nothing.
    fn no_profiles(_: &str) -> Option<PathBuf> {
        None
    }

    /// #8055 — the no-`--game` ownership check resolves the stored profile through the same
    /// games-root tiers as `--game`: `--games-root` first, then `[defaults].games_root`.
    #[test]
    fn the_stored_profile_resolves_through_the_config_default_games_root() {
        use std::collections::BTreeMap;

        let registry = byroredux_core::ecs::GameProfileRegistry::new(BTreeMap::from([(
            "skyrim_se".to_owned(),
            byroredux_core::ecs::GameProfileEntry {
                name: "Skyrim Special Edition".into(),
                subdir: "Skyrim Special Edition/Data".into(),
                ..Default::default()
            },
        )]));
        let defaults = byroredux_game_detect::profiles::LaunchDefaults {
            games_root: Some("/config/games".to_owned()),
            ..Default::default()
        };
        assert_eq!(
            profile_data_dir_from("skyrim_se", None, &defaults, &registry),
            Some(PathBuf::from("/config/games/Skyrim Special Edition/Data"))
        );
        assert_eq!(
            profile_data_dir_from("skyrim_se", Some("/cli/games"), &defaults, &registry),
            Some(PathBuf::from("/cli/games/Skyrim Special Edition/Data")),
            "--games-root wins over [defaults].games_root"
        );
        assert_eq!(
            profile_data_dir_from("missing", None, &defaults, &registry),
            None
        );
    }

    fn imported() -> ImportedProfile {
        ImportedProfile {
            plugins: vec![
                ImportedPlugin { name: "FalloutNV.esm".into(), root: None },
                ImportedPlugin { name: "WMX.esp".into(), root: Some(0) },
            ],
            roots: vec![ImportedRoot { path: PathBuf::from("/mo2/mods/WMX"), kind: "MO2 mod" }],
            notes: vec!["MO2: 1 disabled mod(s) left out".into()],
        }
    }

    #[test]
    fn the_report_names_each_plugin_with_its_root() {
        let lines = report_lines(&imported());
        assert_eq!(lines[1], "    0  FalloutNV.esm  [Data]");
        assert_eq!(lines[2], "    1  WMX.esp  [wmx]");
        assert!(lines.contains(&"    0  wmx  MO2 mod  /mo2/mods/WMX".to_owned()), "{lines:?}");
        assert_eq!(lines.last().unwrap(), "  MO2: 1 disabled mod(s) left out");
    }

    /// Writing into an existing request replaces its `[mods]` and keeps everything else.
    #[test]
    fn writing_keeps_the_rest_of_an_existing_request() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("boot.toml");
        let existing = BootRequest::for_profile("fnv")
            .with_action(byroredux_boot_request::Action::Cell { edid: "GSProspectorSaloonInterior".into() });
        existing.save(&path).unwrap();
        write_request(&path, &imported(), &["/mo2/profiles/Default".to_owned()], "Default", Some("fnv"), Path::new("/fnv/Data"), &no_profiles)
            .unwrap();
        let written = BootRequest::load(&path).unwrap();
        assert_eq!(written.action, existing.action);
        assert_eq!(written.mods.load_order, vec!["FalloutNV.esm", "WMX.esp"]);
        assert_eq!(written.mods.roots, vec!["/mo2/mods/WMX"]);
        assert_eq!(written.mods.imported_from, "/mo2/profiles/Default");
        assert_eq!(written.mods.name, "Default");
    }

    /// #7753 — the profile is named by the MO2 profile folder `detect` resolved, however the path was typed; a
    /// Vortex deployment, alone or beside the game's plugins.txt, names nothing.
    #[test]
    fn the_profile_is_named_by_the_resolved_mo2_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("profiles/Survival");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join("modlist.txt"), "").unwrap();
        let vortex = tmp.path().join("Data");
        std::fs::create_dir_all(&vortex).unwrap();
        std::fs::write(vortex.join("vortex.deployment.json"), "{}").unwrap();
        let plugins = tmp.path().join("plugins.txt");
        std::fs::write(&plugins, "").unwrap();

        let detect = |path: &Path| ImportSource::detect(path).unwrap();
        // Typed with a trailing `..`, as the profile folder, or as its modlist.txt: one name.
        let spellings = [
            profile.clone(),
            profile.join("../Survival"),
            profile.join("modlist.txt"),
        ];
        for spelling in &spellings {
            assert_eq!(profile_name(&[detect(spelling)]), "Survival", "{}", spelling.display());
        }
        // Not the first source's spelling: the MO2 profile still names it.
        assert_eq!(profile_name(&[detect(&plugins), detect(&profile)]), "Survival");
        // A Vortex deployment given as its `Data` directory is not called `Data`.
        assert_eq!(profile_name(&[detect(&vortex)]), "");
        assert_eq!(profile_name(&[detect(&vortex), detect(&plugins)]), "");
        assert_eq!(profile_name(&[]), "");
    }

    /// #7597 — an existing request for another game or install is refused and left as it was, so the other game's
    /// `[game]` and `[action]` never sit beside this game's plugins; the same game, in any letter case, is kept.
    #[test]
    fn writing_into_another_games_request_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("boot.toml");
        let skyrim = BootRequest::for_profile("skyrim_se")
            .with_action(byroredux_boot_request::Action::Cell { edid: "WhiterunDragonsreach".into() });
        skyrim.save(&path).unwrap();
        let before = std::fs::read(&path).unwrap();
        let sources = ["/mo2/profiles/Default".to_owned()];
        let error = write_request(&path, &imported(), &sources, "Default", Some("fnv"), Path::new("/fnv/Data"), &no_profiles).unwrap_err();
        assert!(error.to_string().contains("profile 'skyrim_se'"), "{error:#}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "a refused write leaves the file alone");
        write_request(&path, &imported(), &sources, "Default", Some("SKYRIM_SE"), Path::new("/skyrim/Data"), &no_profiles).unwrap();
        assert_eq!(BootRequest::load(&path).unwrap().action, skyrim.action);

        // A self-contained request names its install by Data directory.
        let mut contained = BootRequest::for_profile("fnv");
        contained.game.data_dir = tmp.path().join("Other/Data").to_string_lossy().into_owned();
        contained.save(&path).unwrap();
        let error = write_request(&path, &imported(), &sources, "Default", Some("fnv"), &tmp.path().join("Mine/Data"), &no_profiles).unwrap_err();
        assert!(error.to_string().contains("the install at"), "{error:#}");
        write_request(&path, &imported(), &sources, "Default", Some("fnv"), &tmp.path().join("Other/Data"), &no_profiles).unwrap();
    }

    /// #7881 — with no `--game` (the game named by `--esm`), an existing profile request is kept only when its
    /// profile resolves to the Data directory the import ran for; one that resolves elsewhere, or not at all, is
    /// refused and left as it was.
    #[test]
    fn with_no_game_key_the_stored_profile_must_resolve_to_this_data_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("boot.toml");
        let skyrim = BootRequest::for_profile("skyrim_se")
            .with_action(byroredux_boot_request::Action::Cell { edid: "WhiterunDragonsreach".into() });
        skyrim.save(&path).unwrap();
        let before = std::fs::read(&path).unwrap();
        let sources = ["/mo2/profiles/Default".to_owned()];
        let registry = |key: &str| (key == "skyrim_se").then(|| PathBuf::from("/skyrim/Data"));

        let error = write_request(&path, &imported(), &sources, "Default", None, Path::new("/fnv/Data"), &registry).unwrap_err();
        assert!(error.to_string().contains("profile 'skyrim_se'") && error.to_string().contains("--game"), "{error:#}");
        let error = write_request(&path, &imported(), &sources, "Default", None, Path::new("/skyrim/Data"), &no_profiles).unwrap_err();
        assert!(error.to_string().contains("profile 'skyrim_se'"), "an unresolvable profile is refused: {error:#}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "a refused write leaves the file alone");

        write_request(&path, &imported(), &sources, "Default", None, Path::new("/skyrim/Data"), &registry).unwrap();
        assert_eq!(BootRequest::load(&path).unwrap().action, skyrim.action);
    }
}
