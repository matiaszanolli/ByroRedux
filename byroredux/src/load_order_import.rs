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
//! request is kept), which `--boot <path>` expands into `--master` / `--esm` / `--mod-root` like any profile.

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
        write_request(Path::new(&path), &imported, &given, key.as_deref(), &data_dir)?;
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
/// `data_dir` the Data directory the import ran for.
fn write_request(
    path: &Path,
    imported: &ImportedProfile,
    sources: &[String],
    game_key: Option<&str>,
    data_dir: &Path,
) -> anyhow::Result<()> {
    let mut request = if path.exists() {
        let existing = BootRequest::load(path)
            .with_context(|| format!("{WRITE_FLAG} {}: read the existing request", path.display()))?;
        if let Some(other) = other_install(&existing, game_key, data_dir) {
            anyhow::bail!(
                "{WRITE_FLAG} {}: the existing boot request is for {other}, not the game this import ran for; writing \
                 would keep its [game] and [action] beside this profile. Write to another path, or delete the file",
                path.display()
            );
        }
        existing
    } else {
        let key = game_key
            .with_context(|| format!("{WRITE_FLAG} needs --game <key> to name the game of a new boot request"))?;
        BootRequest::for_profile(key)
    };
    request.mods = mods_spec(imported, sources);
    request.save(path).with_context(|| format!("{WRITE_FLAG} {}", path.display()))?;
    Ok(())
}

/// What `request` names when it is not the install this import ran for, `None` when it is, or when it cannot be told
/// apart: a self-contained request is compared by its Data directory, a profile request by its `--game` key (an import
/// run without `--game` has none, and then a profile request is kept).
fn other_install(request: &BootRequest, game_key: Option<&str>, data_dir: &Path) -> Option<String> {
    if request.is_self_contained() {
        let canonical = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let theirs = Path::new(request.game.data_dir.trim());
        return (canonical(theirs) != canonical(data_dir)).then(|| format!("the install at {}", theirs.display()));
    }
    let key = game_key?.trim();
    let theirs = request.game.profile.trim();
    (!theirs.eq_ignore_ascii_case(key)).then(|| format!("profile '{theirs}'"))
}

fn mods_spec(imported: &ImportedProfile, sources: &[String]) -> ModsSpec {
    ModsSpec {
        load_order: imported.plugins.iter().map(|plugin| plugin.name.clone()).collect(),
        roots: imported.roots.iter().map(|root| root.path.to_string_lossy().into_owned()).collect(),
        imported_from: sources.join("; "),
        // An MO2 profile is a directory; its folder name names the profile (LMC-SET-004).
        name: sources
            .iter()
            .map(std::path::Path::new)
            .find(|source| source.is_dir())
            .and_then(|dir| dir.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_plugin::load_order_import::{ImportedPlugin, ImportedRoot};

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
        write_request(&path, &imported(), &["/mo2/profiles/Default".to_owned()], Some("fnv"), Path::new("/fnv/Data"))
            .unwrap();
        let written = BootRequest::load(&path).unwrap();
        assert_eq!(written.action, existing.action);
        assert_eq!(written.mods.load_order, vec!["FalloutNV.esm", "WMX.esp"]);
        assert_eq!(written.mods.roots, vec!["/mo2/mods/WMX"]);
        assert_eq!(written.mods.imported_from, "/mo2/profiles/Default");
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
        let error = write_request(&path, &imported(), &sources, Some("fnv"), Path::new("/fnv/Data")).unwrap_err();
        assert!(error.to_string().contains("profile 'skyrim_se'"), "{error:#}");
        assert_eq!(std::fs::read(&path).unwrap(), before, "a refused write leaves the file alone");
        write_request(&path, &imported(), &sources, Some("SKYRIM_SE"), Path::new("/skyrim/Data")).unwrap();
        assert_eq!(BootRequest::load(&path).unwrap().action, skyrim.action);

        // A self-contained request names its install by Data directory.
        let mut contained = BootRequest::for_profile("fnv");
        contained.game.data_dir = tmp.path().join("Other/Data").to_string_lossy().into_owned();
        contained.save(&path).unwrap();
        let error = write_request(&path, &imported(), &sources, Some("fnv"), &tmp.path().join("Mine/Data")).unwrap_err();
        assert!(error.to_string().contains("the install at"), "{error:#}");
        write_request(&path, &imported(), &sources, Some("fnv"), &tmp.path().join("Other/Data")).unwrap();
    }
}
