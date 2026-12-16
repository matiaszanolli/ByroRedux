//! MCM Helper's files for the session (LMC-UI-002 slice 4, `docs/engine/mcm-host.md` §5.1): the
//! scripting crate's [`McmHelperStore`] reads a mod's `MCM/Config/<mod>/config.json` and
//! `settings.ini`, and any `MCM/Settings/<mod>.ini` an earlier MCM Helper install left, through the
//! profile's mod roots (MCM Helper reads loose files only), and writes the player's values to the
//! profile's own directory.
//!
//! The profile directory is `<settings.toml's directory>/mcm/<base master>/<profile>/` (owner's decision
//! §6.4): `<profile>` is `--profile-name` (a boot request's `[mods] name`), `default` without one. The
//! base master's stem names the game, so New Vegas and Fallout 3 keep their settings apart.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use byroredux_core::atomic_file;
use byroredux_core::ecs::{Resource, World};
use byroredux_plugin::esm::reader::GlobalSlot;
use byroredux_scripting::json_util;
use byroredux_scripting::mcm::helper::settings::HelperFiles;
use byroredux_scripting::mcm::helper::McmHelperStore;
use byroredux_scripting::mcm::McmHost;

use crate::asset_provider::{loose_dirs, loose_matches, LayeredSources};
use crate::cell_loader::load_order::ActiveLoadOrder;

/// Names the profile whose settings a session reads and writes.
pub(crate) const PROFILE_NAME_FLAG: &str = "--profile-name";

/// The session's MCM Helper files.
struct McmFiles {
    sources: LayeredSources,
    profile_dir: PathBuf,
}

impl McmFiles {
    fn read(&self, path: String) -> Option<Vec<u8>> {
        self.sources.extract(&path.to_ascii_lowercase())
    }

    fn profile_file(&self, mod_name: &str) -> PathBuf {
        self.profile_dir.join(format!("{}.ini", path_safe(mod_name)))
    }
}

impl HelperFiles for McmFiles {
    fn config(&self, mod_name: &str) -> Option<Vec<u8>> {
        self.read(format!("mcm\\config\\{mod_name}\\config.json"))
    }
    fn defaults(&self, mod_name: &str) -> Option<Vec<u8>> {
        self.read(format!("mcm\\config\\{mod_name}\\settings.ini"))
    }
    fn legacy_settings(&self, mod_name: &str) -> Option<Vec<u8>> {
        self.read(format!("mcm\\settings\\{mod_name}.ini"))
    }
    fn profile_settings(&self, mod_name: &str) -> Result<Option<Vec<u8>>, String> {
        read_profile_file(&self.profile_file(mod_name))
    }
    fn write_profile_settings(&self, mod_name: &str, text: &str) -> Result<(), String> {
        let path = self.profile_file(mod_name);
        write_atomically(&path, text).map_err(|error| format!("{}: {error}", path.display()))
    }
    fn keybinds(&self, mod_name: &str) -> Option<Vec<u8>> {
        self.read(format!("mcm\\config\\{mod_name}\\keybinds.json"))
    }
    fn legacy_registrations(&self) -> Option<Vec<u8>> {
        self.read("mcm\\settings\\keybinds.json".to_owned())
    }
    fn profile_registrations(&self) -> Result<Option<Vec<u8>>, String> {
        read_profile_file(&self.profile_dir.join(BINDINGS_FILE))
    }
    fn write_profile_registrations(&self, text: &str) -> Result<(), String> {
        let path = self.profile_dir.join(BINDINGS_FILE);
        write_atomically(&path, text).map_err(|error| format!("{}: {error}", path.display()))
    }
}

/// The profile's hotkey bindings (slice 4b), beside its mods' `<mod>.ini` files.
const BINDINGS_FILE: &str = "keybinds.json";

/// A profile file's bytes. `Ok(None)` is no file; any other failure is an error, so that a writer does not
/// take an unreadable file for a missing one and replace it (#7751).
fn read_profile_file(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// Create the profile directory on first write and durably replace its file.
fn write_atomically(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp_path = atomic_file::atomic_temp_path(path);
    atomic_file::atomic_write(path, &temp_path, text.as_bytes())
}

/// A name usable as one path component: separators and characters Windows refuses become `_`.
fn path_safe(name: &str) -> String {
    let safe: String = name
        .trim()
        .chars()
        .map(|c| if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { '_' } else { c })
        .collect();
    match safe.as_str() {
        "" | "." | ".." => "_".to_owned(),
        _ => safe,
    }
}

/// The profile's directory for `area` (`mcm`, `moddata`) under `settings_dir`, for the game whose base master is
/// `base_master`.
fn profile_dir(settings_dir: &Path, area: &str, base_master: &str, profile: Option<&str>) -> PathBuf {
    let game = base_master.rsplit_once('.').map_or(base_master, |(stem, _)| stem).to_ascii_lowercase();
    let profile = profile.map(str::trim).filter(|name| !name.is_empty()).unwrap_or("default");
    settings_dir.join(area).join(path_safe(&game)).join(path_safe(profile))
}

/// The profile and FormID slots shared by the MCM host and its installed helper.
/// Overflow plugins (LMC-ID-004) have no slots and are not included.
#[derive(PartialEq, Eq)]
struct McmInstallation {
    profile_dir: PathBuf,
    plugins: Vec<String>,
    slots: Vec<GlobalSlot>,
}

impl Resource for McmInstallation {}

/// Install the MCM helper for the active profile and load order. A cell load
/// keeps the open page, hotkeys and config-quest registrations together (#7476).
/// Overflow plugins (LMC-ID-004) have no slots and are not included.
pub(crate) fn install(world: &mut World) {
    let Some((plugins, slots)) = world
        .try_resource::<ActiveLoadOrder>()
        // By file name: a plugin the load order holds by path is keyed by its name, as the identity is.
        .map(|order| {
            let plugins = order.0.iter()
                .map(|name| Path::new(name).file_name().map_or_else(|| name.clone(), |file| file.to_string_lossy().into_owned()))
                .collect::<Vec<_>>();
            let slots = order.0.slots().iter().filter_map(|s| *s).collect::<Vec<_>>();
            (plugins, slots)
        })
    else {
        return;
    };
    let args = crate::cli_args::effective_args();
    let settings = crate::settings_io::SettingsPersistence::discover();
    let settings_dir = settings.path().parent().map(Path::to_path_buf).unwrap_or_default();
    let profile = crate::cli_args::parse_string_arg(&args, PROFILE_NAME_FLAG);
    let installation = McmInstallation {
        profile_dir: profile_dir(&settings_dir, "mcm", plugins.first().map_or("", String::as_str), profile.as_deref()),
        plugins,
        slots,
    };
    let changed = world
        .try_resource::<McmInstallation>()
        .map(|previous| *previous != installation);
    if changed == Some(false) {
        return;
    }
    let files = McmFiles {
        sources: LayeredSources::over(Vec::new(), &args, &["mcm\\"], &[]),
        profile_dir: installation.profile_dir.clone(),
    };
    log::debug!("MCM: {} loose tier(s); settings in {}", files.sources.tier_count(), files.profile_dir.display());
    // Fallout 4 MCM's menus are folders, not scripts (`docs/engine/mcm-host.md` §5.2): the configs under the
    // mod roots, by folder name.
    let fallout4 = installation.plugins.first().is_some_and(|base| base.eq_ignore_ascii_case("Fallout4.esm"));
    let configs = if fallout4 { config_folders(&files.sources.list("mcm\\config\\")) } else { Vec::new() };
    let store = McmHelperStore::new(Arc::new(files), &installation.plugins);
    let store = if fallout4 {
        log::info!("FO4 MCM: {} config(s) under the mod roots", configs.len());
        store.for_fallout4(configs)
    } else {
        store
    };
    if changed == Some(true)
        && let Some(mut host) = world.try_resource_mut::<McmHost>()
    {
        host.reset_session();
    }
    world.insert_resource(store);
    world.insert_resource(installation);
}

/// A successful save load re-registers menus against the restored quest state.
pub(crate) fn reset_session(world: &mut World) {
    if let Some(mut host) = world.try_resource_mut::<McmHost>() {
        host.reset_session();
    }
    world.remove_resource::<McmInstallation>();
    world.insert_resource(McmHelperStore::default());
    install(world);
}

/// The mod data files PapyrusUtil's `JsonUtil` and JContainers read and write (LMC PRD Q5,
/// [`byroredux_scripting::json_util`]): the profile's own copy under `<settings.toml's directory>/moddata/<base
/// master>/<profile>/`, by its path under `Data/`, over a mod root's shipped file (loose files, as both read them).
struct JsonFiles {
    /// The loose directories a shipped file is read from, highest priority first. Mod data can sit anywhere under
    /// `Data/`, so it is looked up in them, not in the asset index, which holds the asset folders only (#7592).
    shipped: Vec<PathBuf>,
    data_dir: PathBuf,
}

impl JsonFiles {
    fn new(args: &[String], data_dir: PathBuf) -> Self {
        let mut shipped = loose_dirs(args);
        shipped.reverse();
        Self { shipped, data_dir }
    }

    /// The file a mod ships at a resolved path: the highest loose directory's.
    fn shipped_file(&self, path: &str) -> Option<PathBuf> {
        self.shipped.iter().find_map(|dir| loose_matches(dir, path).into_iter().rfind(|file| file.is_file()))
    }

    /// The profile's copy of a resolved path (lowercase, `/`-separated, never above `Data/`).
    fn profile_path(&self, path: &str) -> PathBuf {
        path.split('/').fold(self.data_dir.clone(), |dir, part| dir.join(part))
    }
}

impl byroredux_scripting::json_util::JsonUtilFiles for JsonFiles {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        let profile = read_profile_file(&self.profile_path(path)).unwrap_or_else(|error| {
            log::warn!("mod data: {error}");
            None
        });
        profile.or_else(|| {
            let file = self.shipped_file(path)?;
            read_bounded(&file).map_err(|error| log::warn!("mod data: {}: {error}", file.display())).ok()
        })
    }
    fn profile_root(&self) -> Option<&Path> {
        Some(&self.data_dir)
    }
    fn write(&self, path: &str, text: &str) -> Result<(), String> {
        let target = self.profile_path(path);
        // #7751: JsonUtil and JContainers both write through here. A copy neither could have read is kept.
        if let Some(fault) = read_profile_file(&target)?.as_deref().and_then(json_util::json_fault) {
            return Err(format!("{}: kept as it is, it does not read: {fault}", target.display()));
        }
        write_atomically(&target, text).map_err(|error| format!("{}: {error}", target.display()))
    }
    fn list(&self, folder: &str) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.profile_path(folder))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .chain(
                self.shipped
                    .iter()
                    .flat_map(|dir| loose_matches(dir, folder))
                    .filter_map(|found| std::fs::read_dir(found).ok())
                    .flat_map(|listing| listing.flatten())
                    .filter(|entry| entry.path().is_file())
                    .filter_map(|entry| entry.file_name().into_string().ok()),
            )
            .filter(|name| name.to_ascii_lowercase().ends_with(".json"))
            .map(|name| name.to_ascii_lowercase())
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }
}

/// A shipped mod data file's bytes, read no further than one byte past [`json_util::MAX_FILE_BYTES`]: enough for
/// the caller to see that it is over the bound and say so.
fn read_bounded(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(json_util::MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Install the session's PapyrusUtil `JsonUtil` store (LMC PRD Q5) for the active load order's game and the
/// session's profile.
///
/// #7472 — this runs on every cell load. The store holds the session's open files with their unsaved changes,
/// so one that already serves this profile stays; only a load of another game (byro-dbg's `LoadInteriorCell` /
/// `LoadExteriorCell` name their own plugin) replaces it.
pub(crate) fn install_json_util(world: &mut byroredux_core::ecs::world::World) {
    let Some(base_master) = world
        .try_resource::<crate::cell_loader::load_order::ActiveLoadOrder>()
        .and_then(|order| order.0.first().map(|name| Path::new(name).file_name().map_or_else(|| name.clone(), |file| file.to_string_lossy().into_owned())))
    else {
        return;
    };
    let args = crate::cli_args::effective_args();
    let settings = crate::settings_io::SettingsPersistence::discover();
    let settings_dir = settings.path().parent().map(Path::to_path_buf).unwrap_or_default();
    let profile = crate::cli_args::parse_string_arg(&args, PROFILE_NAME_FLAG);
    let data_dir = profile_dir(&settings_dir, "moddata", &base_master, profile.as_deref());
    if world
        .try_resource::<byroredux_scripting::json_util::JsonUtilStore>()
        .is_some_and(|store| store.serves(&data_dir))
    {
        return;
    }
    let files = JsonFiles::new(&args, data_dir);
    log::debug!("JsonUtil: {} loose folder(s); files in {}", files.shipped.len(), files.data_dir.display());
    world.insert_resource(byroredux_scripting::json_util::JsonUtilStore::new(Arc::new(files)));
}

/// The folders under `mcm\config\` that hold a `config.json`, from the listed paths.
fn config_folders(paths: &[String]) -> Vec<String> {
    let mut folders: Vec<String> = paths
        .iter()
        .filter_map(|path| path.strip_prefix("mcm\\config\\")?.strip_suffix("\\config.json"))
        .filter(|folder| !folder.is_empty() && !folder.contains('\\'))
        .map(str::to_owned)
        .collect();
    folders.sort_unstable();
    folders.dedup();
    folders
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell_loader::load_order::LoadOrder;

    #[test]
    fn a_cell_load_keeps_registered_mcm_hotkeys_and_the_open_page() {
        use byroredux_core::form_id::PluginId;
        use byroredux_plugin::esm::records::script_instance::{ScriptInstance, ScriptInstanceData};
        use byroredux_plugin::esm::records::{EsmIndex, QustRecord};
        use byroredux_scripting::mcm::{self, helper::hotkey_events};
        use byroredux_scripting::quest_stages::{QuestObjectiveState, QuestStageState};
        use byroredux_scripting::{
            check_quest_script, LoadOrderIdentity, QuestFormId, QuestOwnScripts, QuestScript,
            QuestScriptVariables, QuestStageFragments, DELIVERED_QUEST_EVENTS,
        };

        let plugins = vec!["Fallout4.esm".to_owned(), "ByroHotkeyFixture.esp".to_owned()];
        let order = || ActiveLoadOrder(Arc::new(LoadOrder::all_regular(plugins.clone())));
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.init_resource::<QuestStageState>();
        world.init_resource::<QuestObjectiveState>();
        world.insert_resource(order());
        world.insert_resource(LoadOrderIdentity::new(vec![(
            GlobalSlot::Regular(1),
            PluginId::from_filename(&plugins[1]),
        )]));
        let quest = QuestFormId(0x0100_0800);
        let vmad = ScriptInstanceData {
            version: 5,
            object_format: 2,
            scripts: vec![ScriptInstance {
                name: "HotkeyFixture".into(),
                status: 0,
                properties: Vec::new(),
            }],
        };
        let mut index = EsmIndex::default();
        index.quests.insert(quest.0, QustRecord {
            form_id: quest.0,
            script_instance: Some(vmad.clone()),
            ..Default::default()
        });
        crate::scene::populate_scene_runtime(&mut world, &index);

        // Use isolated files for the installed test store, including its
        // writable profile. The next scene setup uses the real installer.
        let dir = tempfile::tempdir().unwrap();
        let mod_dir = dir.path().join("mcm/config/byrohotkeyfixture");
        std::fs::create_dir_all(&mod_dir).unwrap();
        std::fs::write(
            mod_dir.join("config.json"),
            r#"{ "modName": "ByroHotkeyFixture", "content": [{"type": "text", "text": "Fixture"}] }"#,
        ).unwrap();
        std::fs::write(
            mod_dir.join("keybinds.json"),
            r#"{ "modName": "ByroHotkeyFixture", "keybinds": [
                { "id": "bump", "action": { "type": "CallFunction", "form": "ByroHotkeyFixture.esp|800",
                                             "scriptName": "HotkeyFixture", "function": "Bump" } }
            ] }"#,
        ).unwrap();
        let args = [crate::mod_roots::LOOSE_ROOT_FLAG.to_owned(), dir.path().display().to_string()];
        let files = McmFiles {
            sources: LayeredSources::over(Vec::new(), &args, &["mcm\\"], &[]),
            profile_dir: dir.path().join("profile"),
        };
        let configs = config_folders(&files.sources.list("mcm\\config\\"));
        assert_eq!(configs, ["byrohotkeyfixture"]);
        world.insert_resource(
            McmHelperStore::new(Arc::new(files), &plugins).for_fallout4(configs),
        );

        let (script, errors) = byroredux_papyrus::parse_script(
            "ScriptName HotkeyFixture extends Quest\n\
             Int Property Presses Auto\n\
             Event OnInit()\nEndEvent\n\
             Function Bump()\nPresses += 1\nEndFunction\n",
        ).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let (events, scripts) = check_quest_script(Arc::new(script), &DELIVERED_QUEST_EVENTS, None).unwrap();
        for script in scripts {
            world.resource_mut::<QuestStageFragments>().insert_vm_script(script);
        }
        world.resource_mut::<QuestOwnScripts>().set_checked(quest, vec![QuestScript {
            script: "HotkeyFixture".into(),
            vmad: Arc::new(vmad),
            events,
            extends: Vec::new(),
        }]);
        mcm::mcm_registration_system(&world, 0.0);
        assert_eq!(world.resource::<McmHost>().mods.len(), 1);
        mcm::open(&world, 0).unwrap();
        let keycode = 0x22;
        world.resource_mut::<McmHelperStore>().bind_key("ByroHotkeyFixture", "bump", keycode);

        let presses = |world: &World| {
            world.resource::<QuestScriptVariables>()
                .get(quest, QuestScriptVariables::property_key("Presses"))
        };
        hotkey_events(&world, &[keycode], &[]);
        assert_eq!(presses(&world), Some(1.0));

        world.insert_resource(order());
        crate::scene::populate_scene_runtime(&mut world, &index);
        assert!(world.resource::<McmHost>().open.is_some());
        hotkey_events(&world, &[keycode], &[]);
        assert_eq!(presses(&world), Some(2.0), "the same binding runs after scene setup");

        // A new slot assignment invalidates both the registered menus and
        // the helper's form-dependent registrations.
        world.insert_resource(ActiveLoadOrder(Arc::new(LoadOrder::new(
            plugins, vec![Some(GlobalSlot::Regular(0)), Some(GlobalSlot::Light(0))],
        ))));
        crate::scene::populate_scene_runtime(&mut world, &index);
        let host = world.resource::<McmHost>();
        assert!(host.mods.is_empty());
        assert!(host.open.is_none());
    }

    /// #7472 — the installer runs on every cell load, so a script's unsaved `JsonUtil` changes must come through
    /// it; only a load of another game replaces the store. Nothing here saves, so no profile file is written.
    #[test]
    fn a_cell_load_keeps_the_json_util_files_a_script_has_changed() {
        use byroredux_scripting::json_util::{resolve, JsonUtilStore, Kind};
        use crate::cell_loader::load_order::{ActiveLoadOrder, LoadOrder};
        let load_order = |base: &str| ActiveLoadOrder(Arc::new(LoadOrder::all_regular(vec![base.to_owned()])));
        let mut world = byroredux_core::ecs::world::World::new();
        world.insert_resource(load_order("ByroJsonUtilTest.esm"));
        install_json_util(&mut world);
        let path = resolve("MyMod/Settings").unwrap();
        world.resource_mut::<JsonUtilStore>().doc(&path).unwrap().set(Kind::Int, "difficulty", serde_json::json!(5));

        install_json_util(&mut world);
        assert!(world.resource::<JsonUtilStore>().is_pending_save(&path), "the next cell load kept the change");

        world.insert_resource(load_order("ByroJsonUtilOther.esm"));
        install_json_util(&mut world);
        assert!(!world.resource::<JsonUtilStore>().is_pending_save(&path), "another game gets its own files");
    }

    #[test]
    fn the_profile_directory_is_per_game_and_named_profile() {
        let root = Path::new("/home/u/.config/byroredux");
        assert_eq!(profile_dir(root, "mcm", "Skyrim.esm", None), root.join("mcm/skyrim/default"));
        assert_eq!(profile_dir(root, "mcm", "FalloutNV.esm", Some("Survival")), root.join("mcm/falloutnv/Survival"));
        assert_eq!(profile_dir(root, "mcm", "Fallout3.esm", Some("  ")), root.join("mcm/fallout3/default"));
        assert_eq!(profile_dir(root, "mcm", "Skyrim.esm", Some("../evil")), root.join("mcm/skyrim/.._evil"), "no escape from the directory");
    }

    /// LMC Q5 — JsonUtil's files live in the profile's own `moddata` directory, under `skse/plugins/`, by the
    /// resolved path; a written file reads back and lists with its folder.
    #[test]
    fn json_util_files_write_and_list_in_the_profile_directory() {
        use byroredux_scripting::json_util::{resolve, resolve_folder, JsonUtilFiles};
        let root = std::env::temp_dir().join(format!("byro-jsonutil-{}", std::process::id()));
        let data_dir = profile_dir(&root, "moddata", "Skyrim.esm", Some("Main"));
        assert_eq!(data_dir, root.join("moddata/skyrim/Main"));
        let plugins_dir = data_dir.join("skse").join("plugins");
        let files = JsonFiles::new(&[], data_dir);
        let path = resolve("MyMod/Settings").unwrap();
        assert!(files.read(&path).is_none());
        files.write(&path, "{\"int\":{\"a\":1}}").unwrap();
        assert_eq!(files.read(&path).as_deref(), Some(&b"{\"int\":{\"a\":1}}"[..]));
        assert!(plugins_dir.join("storageutildata/mymod/settings.json").is_file());
        assert_eq!(files.list(&resolve_folder("MyMod").unwrap()), vec!["settings.json".to_owned()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// #7592 — a mod's shipped JSON lives outside the asset folders (`SKSE/`, a folder of its own, or the top of
    /// `Data/`), so it is read from the loose directories themselves: in any letter case, the highest root first,
    /// under the profile's copy.
    #[test]
    fn a_mod_roots_shipped_json_is_read_and_listed_whatever_folder_it_is_in() {
        use byroredux_scripting::json_util::{resolve, resolve_data_path, resolve_folder, JsonUtilFiles};
        let tmp = tempfile::tempdir().unwrap();
        let ship = |root: &Path, relative: &str, text: &str| {
            let path = root.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let (data, preset, over) = (tmp.path().join("Data"), tmp.path().join("Preset"), tmp.path().join("Override"));
        ship(&data, "TopLevel.json", "top");
        ship(&data, "SKSE/Plugins/StorageUtilData/MyMod/FromData.json", "data");
        // A second spelling of the same folders in one root, as unpacking two mods into `Data/` leaves it.
        ship(&data, "skse/plugins/storageutildata/mymod/otherCase.json", "other case");
        ship(&data, "SKSE/Plugins/StorageUtilData/MyMod/Shared.json", "data's");
        // Roots that ship no asset folder at all.
        ship(&preset, "SKSE/Plugins/StorageUtilData/MyMod/Shared.json", "preset's");
        ship(&preset, "SKSE/Plugins/StorageUtilData/MyMod/Nested/Deeper.json", "deeper");
        ship(&preset, "SKSE/Plugins/StorageUtilData/MyMod/readme.txt", "not json");
        ship(&over, "McmRecorder/Recording/Step1.json", "step");
        ship(tmp.path(), "outside.json", "not under any root");
        let args: Vec<String> = [&data, &preset, &over]
            .iter()
            .flat_map(|root| ["--loose-root".to_owned(), root.to_string_lossy().into_owned()])
            .collect();
        let files = JsonFiles::new(&args, tmp.path().join("moddata"));
        let text = |path: &str| files.read(path).map(|bytes| String::from_utf8(bytes).unwrap());

        let jsonutil = |name: &str| text(&resolve(name).unwrap());
        assert_eq!(jsonutil("MyMod/FromData").as_deref(), Some("data"));
        assert_eq!(jsonutil("mymod/OTHERCASE").as_deref(), Some("other case"));
        assert_eq!(jsonutil("MyMod/Shared").as_deref(), Some("preset's"), "the later root wins");
        // JContainers names any file under `Data/`.
        let jcontainers = |name: &str| text(&resolve_data_path(name).unwrap());
        assert_eq!(jcontainers("Data/McmRecorder/Recording/step1.json").as_deref(), Some("step"));
        assert_eq!(jcontainers("Data/toplevel.json").as_deref(), Some("top"));
        assert_eq!(files.list(&resolve_data_path("Data/McmRecorder/Recording").unwrap()), ["step1.json"]);
        // Every root's and spelling's files, each once, without sub-folders or other types.
        let folder = resolve_folder("MyMod").unwrap();
        assert_eq!(files.list(&folder), ["fromdata.json", "othercase.json", "shared.json"]);

        // The profile's copy comes before any root's.
        files.write(&resolve("MyMod/Shared").unwrap(), "profile's").unwrap();
        assert_eq!(jsonutil("MyMod/Shared").as_deref(), Some("profile's"));
        assert_eq!(files.list(&folder), ["fromdata.json", "othercase.json", "shared.json"]);

        // Absent stays absent, and the shipped lookup never leaves a root (`read` takes resolved paths only,
        // which the resolvers keep under `Data/`).
        assert_eq!(jsonutil("MyMod/Missing"), None);
        assert_eq!(text("mcmrecorder"), None, "a folder is not a file");
        assert_eq!(resolve_data_path("Data/../outside.json"), None);
        for escape in ["../outside.json", "mcmrecorder/../../outside.json", ".."] {
            assert_eq!(files.shipped_file(escape), None, "{escape}");
        }
    }

    /// Without mod roots the shipped file is the one beside the `--esm`, and an oversize file is cut one byte past
    /// the bound, so the caller still sees it is over without the whole file being read.
    #[test]
    fn shipped_json_beside_the_esm_is_read_up_to_the_size_bound() {
        use byroredux_scripting::json_util::{resolve, JsonUtilFiles, MAX_FILE_BYTES};
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("SKSE/Plugins/StorageUtilData");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Huge.json"), vec![b' '; MAX_FILE_BYTES + 4096]).unwrap();
        let args = ["--esm".to_owned(), tmp.path().join("Skyrim.esm").to_string_lossy().into_owned()];
        let files = JsonFiles::new(&args, tmp.path().join("moddata"));
        assert_eq!(files.read(&resolve("huge").unwrap()).map(|bytes| bytes.len()), Some(MAX_FILE_BYTES + 1));
    }

    #[test]
    fn config_folders_are_the_ones_holding_a_config() {
        let paths = [
            "mcm\\config\\frost\\config.json",
            "mcm\\config\\frost\\settings.ini",
            "mcm\\config\\onlyini\\settings.ini",
            "mcm\\config\\deep\\nested\\config.json",
            "mcm\\config\\config.json",
            "mcm\\config\\ash\\config.json",
        ]
        .map(str::to_owned);
        assert_eq!(config_folders(&paths), ["ash", "frost"]);
    }

    #[test]
    fn path_components_are_made_safe() {
        assert_eq!(path_safe("Frost Fall"), "Frost Fall");
        assert_eq!(path_safe("a/b\\c:d"), "a_b_c_d");
        assert_eq!(path_safe(".."), "_");
        assert_eq!(path_safe(""), "_");
    }

    #[test]
    fn profile_settings_round_trip_through_the_directory() {
        let dir = tempfile::tempdir().unwrap();
        let files = McmFiles { sources: LayeredSources::over(Vec::new(), &[], &["mcm\\"], &[]), profile_dir: dir.path().join("mcm/skyrim/default") };
        assert_eq!(files.profile_settings("Frost"), Ok(None));
        files.write_profile_settings("Frost", "[Main]\niLevel=3\n").unwrap();
        assert_eq!(files.profile_settings("Frost"), Ok(Some(b"[Main]\niLevel=3\n".to_vec())));
        assert_eq!(files.profile_registrations(), Ok(None));
        files.write_profile_registrations("{}\n").unwrap();
        assert_eq!(files.profile_registrations(), Ok(Some(b"{}\n".to_vec())));
        assert!(dir.path().join("mcm/skyrim/default/keybinds.json").is_file());
        assert_eq!(std::fs::read_dir(&files.profile_dir).unwrap().count(), 2);
    }

    /// #7751: a profile file that does not parse or read is left on disk as it was, whatever the session
    /// then changes.
    #[test]
    fn a_profile_file_that_does_not_read_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let profile_dir = dir.path().join("mcm");
        std::fs::create_dir_all(&profile_dir).unwrap();
        let bindings = profile_dir.join(BINDINGS_FILE);
        let broken = r#"{ "keybinds": [ { "keycode": 34, "modName": "Frost", "id": "warm" }, ] }"#;
        std::fs::write(&bindings, broken).unwrap();
        // A directory where the mod's ini should be: it exists and cannot be read.
        std::fs::create_dir(profile_dir.join("Frost.ini")).unwrap();
        let files = McmFiles { sources: LayeredSources::over(Vec::new(), &[], &["mcm\\"], &[]), profile_dir };
        assert!(files.profile_settings("Frost").is_err(), "not the same as no file");

        let mut store = McmHelperStore::new(Arc::new(files), &[]);
        store.bind_key("Frost", "map", 36);
        assert_eq!(store.bound_key("Frost", "map"), 36, "bound for the session");
        assert_eq!(std::fs::read_to_string(&bindings).unwrap(), broken);

        let data = JsonFiles::new(&[], dir.path().join("moddata"));
        let path = "skse/plugins/storageutildata/mymod.json";
        let target = data.profile_path(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        let broken = r#"{ "int": { "difficulty": 3, } }"#;
        std::fs::write(&target, broken).unwrap();
        let mut store = json_util::JsonUtilStore::new(Arc::new(data));
        store.doc(path).unwrap().set(json_util::Kind::Int, "other", 1.into());
        assert!(!store.save(path, false));
        assert_eq!(store.save_modified(), 0);
        assert_eq!(std::fs::read_to_string(&target).unwrap(), broken);
        // Mended while the session runs: the document in memory still lacks its content.
        let mended = r#"{ "int": { "difficulty": 3 } }"#;
        std::fs::write(&target, mended).unwrap();
        assert!(!store.save(path, false));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), mended);
        // Reopened, it is read and written as usual.
        assert!(store.unload(path, false, false));
        store.doc(path).unwrap().set(json_util::Kind::Int, "other", 1.into());
        assert!(store.save(path, false));
        assert!(std::fs::read_to_string(&target).unwrap().contains("difficulty"));
    }

    #[test]
    fn profile_writes_use_the_shared_durable_writer() {
        atomic_file::assert_no_clobber_fallback(include_str!("mcm_files.rs"));
    }

    #[test]
    fn failed_profile_replace_cleans_up_the_staged_file() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join("settings.ini");
        std::fs::create_dir(&blocked).unwrap();

        assert!(write_atomically(&blocked, "[Main]\niLevel=3\n").is_err());
        assert!(blocked.is_dir());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
