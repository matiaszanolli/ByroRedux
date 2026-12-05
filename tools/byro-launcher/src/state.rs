//! Launcher state and every decision it makes.
//!
//! Discovery, validation, persistence, and launch decisions are testable
//! without a window or a GPU.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use byroredux_boot_request::{Action, BootRequest, BootRequestError, DEFAULT_FILE_NAME};
use byroredux_core::ecs::{GameProfileEntry, GameProfileRegistry};
use byroredux_game_detect as detect;
use byroredux_game_detect::validate::{Severity, ValidationReport};

/// One game as the Library screen sees it.
pub struct Entry {
    pub candidate: detect::Candidate,
    pub report: ValidationReport,
    /// The registry profile, or `None` when a browsed folder does not match a
    /// known profile — which is a real state, not an error, and the UI has to
    /// say so rather than crash.
    pub profile: Option<GameProfileEntry>,
}

impl Entry {
    pub fn title(&self) -> &str {
        match self.candidate.source {
            detect::Source::Steam => &self.candidate.display_name,
            detect::Source::Configured | detect::Source::Manual => &self.report.profile,
        }
    }

    pub fn is_launchable(&self) -> bool {
        self.profile.is_some() && self.report.is_launchable()
    }

    /// File status shown in the library and the validation report.
    pub fn verdict(&self) -> &'static str {
        if self.profile.is_none() {
            return "Unknown game";
        }
        match self.report.verdict() {
            Severity::Ok => "Files ready",
            Severity::Warn => "Files ready with warnings",
            Severity::Fail => "Files need attention",
        }
    }

    /// Ways to start this game, in the order the Play menu shows them.
    ///
    /// Driven entirely by what the profile actually authors: `New game` is
    /// offered only where the profile carries a new-game placement (a cell for
    /// New Vegas, Fallout 3 and Oblivion; a worldspace grid for Skyrim SE),
    /// because everywhere else the flag would resolve to nothing. Each sample
    /// cell supplies an `Explore` action.
    pub fn play_options(&self) -> Vec<(String, Action)> {
        let Some(profile) = &self.profile else {
            return Vec::new();
        };
        let mut options = Vec::new();
        if profile.has_new_game_target() {
            options.push(("New game".to_owned(), Action::NewGame));
        }
        for cell in &profile.sample_cells {
            options.push((
                format!("Explore {cell}"),
                Action::Cell { edid: cell.clone() },
            ));
        }
        options
    }
}

/// Everything the launcher knows.
pub struct LauncherState {
    pub registry: GameProfileRegistry,
    pub entries: Vec<Entry>,
    pub profiles_path: PathBuf,
    pub selected: Option<usize>,
}

impl LauncherState {
    /// Read the registry, find the games, check them.
    ///
    /// #5476 — the registry comes from the SAME file this state was given
    /// (`load_with_user_path`), not from this process's own environment
    /// or home: a `[profiles.<key>]` block that exists only in the
    /// `--profiles` file must validate as known here, and the engine the
    /// launcher spawns — which gets `$BYRO_PROFILES` pointed at that
    /// file — must agree.
    pub fn load(profiles_path: impl Into<PathBuf>) -> Self {
        let profiles_path = profiles_path.into();
        let registry = detect::profiles::load_with_user_path(Some(&profiles_path));
        let entries = build_entries(&registry, &detect::detect_all(&profiles_path));
        Self {
            registry,
            entries,
            profiles_path,
            selected: None,
        }
    }

    /// Re-run detection and validation, keeping the selection where possible.
    pub fn refresh(&mut self) {
        let selected_profile = self
            .selected
            .and_then(|index| self.entries.get(index))
            .map(|entry| entry.candidate.profile.clone());
        self.registry = detect::profiles::load_with_user_path(Some(&self.profiles_path));
        self.entries = build_entries(&self.registry, &detect::detect_all(&self.profiles_path));
        self.selected = selected_profile.and_then(|profile| {
            self.entries
                .iter()
                .position(|entry| entry.candidate.profile == profile)
        });
    }

    /// Recognise a game from its install or data folder and remember it before
    /// updating the library. An incomplete install still gets a validation report.
    pub fn add_manual(&mut self, folder: &Path) -> Result<usize, String> {
        let (data_dir, (key, profile)) = data_folders(folder)
            .into_iter()
            .find_map(|dir| identify(&self.registry, &dir).map(|matched| (dir, matched)))
            .ok_or_else(|| {
                format!(
                    "No recognised game data in {}. Select a game folder or its Data folder.",
                    folder.display()
                )
            })?;
        self.save_install(detect::Candidate {
            display_name: profile.name,
            profile: key,
            data_dir,
            source: detect::Source::Manual,
        })
    }

    /// Replace the selected game's folder only if it contains that game's main plugin.
    pub fn relink(&mut self, index: usize, folder: &Path) -> Result<usize, String> {
        let entry = &self.entries[index];
        let profile = entry
            .profile
            .as_ref()
            .ok_or_else(|| format!("{} has no engine profile.", entry.candidate.display_name))?;
        let data_dir = data_folders(folder)
            .into_iter()
            .find(|dir| has_main_plugin(profile, dir))
            .ok_or_else(|| format!("{} is missing from {}.", profile.esm, folder.display()))?;
        self.save_install(detect::Candidate {
            data_dir,
            source: detect::Source::Manual,
            ..entry.candidate.clone()
        })
    }

    fn save_install(&mut self, candidate: detect::Candidate) -> Result<usize, String> {
        let entry = build_entry(&self.registry, candidate);
        remember_root(&self.profiles_path, &entry.candidate)?;
        let index = match self
            .entries
            .iter()
            .position(|existing| existing.candidate.profile == entry.candidate.profile)
        {
            Some(index) => {
                self.entries[index] = entry;
                index
            }
            None => {
                let index = self.entries.len();
                self.entries.push(entry);
                index
            }
        };
        self.selected = Some(index);
        Ok(index)
    }

    pub fn revalidate(&mut self, index: usize) {
        let entry = &mut self.entries[index];
        if let Some(profile) = &entry.profile {
            entry.report = detect::validate::validate(profile, &entry.candidate.data_dir);
        }
    }

    /// A launcher file's path: beside the profiles file.
    pub fn config_path(&self, name: &str) -> PathBuf {
        self.profiles_path.parent().unwrap_or_else(|| Path::new(".")).join(name)
    }

    /// Compose the request for a Play click, `None` when the entry cannot launch.
    ///
    /// The engine's profile expander reads the remembered path from `[roots]`
    /// and resolves the ESM and archives. When `boot.toml` names this install,
    /// its imported `[mods]` and `[settings]` go with the request (#7746). That
    /// file is only read, so another game's Play leaves it as it was. One that
    /// exists and cannot be read is an error: launching without it would drop
    /// the player's mods unannounced.
    pub fn boot_request(&self, index: usize, action: Action) -> Result<Option<BootRequest>, String> {
        let Some(entry) = self.entries.get(index).filter(|entry| entry.is_launchable()) else {
            return Ok(None);
        };
        let mut request = BootRequest::for_profile(entry.candidate.profile.clone()).with_action(action);
        let stored_path = self.config_path(DEFAULT_FILE_NAME);
        match BootRequest::load(&stored_path) {
            Ok(stored) => {
                if stored.other_install(Some(&entry.candidate.profile), &entry.candidate.data_dir).is_none() {
                    request.mods = stored.mods;
                    request.settings = stored.settings;
                }
            }
            Err(BootRequestError::Read { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("Could not read {}: {error}", stored_path.display())),
        }
        Ok(Some(request))
    }

    /// Persist the selected path so the engine resolves the same install.
    pub fn remember(&self, index: usize) -> Result<(), String> {
        remember_root(&self.profiles_path, &self.entries[index].candidate)
    }
}

fn remember_root(profiles_path: &Path, candidate: &detect::Candidate) -> Result<(), String> {
    let path = detect::profiles::absolutise_against_cwd(&candidate.data_dir);
    let root = path.to_str().ok_or_else(|| {
        format!(
            "The game folder {} cannot be saved as text.",
            path.display()
        )
    })?;
    detect::RootOverrides {
        roots: BTreeMap::from([(candidate.profile.clone(), root.to_owned())]),
    }
    .merge_into_file(profiles_path)
    .map_err(|error| format!("Could not save the game folder. {error}"))
}

fn build_entries(registry: &GameProfileRegistry, candidates: &[detect::Candidate]) -> Vec<Entry> {
    candidates
        .iter()
        .cloned()
        .map(|candidate| build_entry(registry, candidate))
        .collect()
}

fn build_entry(registry: &GameProfileRegistry, candidate: detect::Candidate) -> Entry {
    let profile = registry.get(&candidate.profile).cloned();
    let report = match &profile {
        Some(entry) => detect::validate::validate(entry, &candidate.data_dir),
        // No profile means nothing to validate against; say that in the report
        // rather than leaving an empty one that reads as "ready".
        None => ValidationReport {
            profile: candidate.display_name.clone(),
            data_dir: candidate.data_dir.clone(),
            checks: vec![detect::Check {
                severity: Severity::Fail,
                label: "Profile".to_owned(),
                detail: format!(
                    "no profile named {:?}; this folder is not a game the engine knows",
                    candidate.profile
                ),
            }],
        },
    };
    Entry {
        candidate,
        report,
        profile,
    }
}

/// Which profile, if any, describes the game in this folder.
///
/// Decided by the main plugin's presence, since that is the one file every
/// profile names and no two vanilla games share.
pub fn identify(
    registry: &GameProfileRegistry,
    data_dir: &Path,
) -> Option<(String, GameProfileEntry)> {
    registry
        .iter()
        .find(|(_, entry)| has_main_plugin(entry, data_dir))
        .map(|(key, entry)| (key.to_string(), entry.clone()))
}

fn has_main_plugin(profile: &GameProfileEntry, data_dir: &Path) -> bool {
    !profile.esm.is_empty() && data_dir.join(&profile.esm).is_file()
}

fn data_folders(folder: &Path) -> [PathBuf; 3] {
    let folder = detect::profiles::absolutise_against_cwd(folder);
    [folder.join("Data"), folder.join("data"), folder]
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_boot_request::LAUNCHER_FILE_NAME;

    fn registry() -> GameProfileRegistry {
        GameProfileRegistry::new(BTreeMap::from([
            (
                "fnv".to_owned(),
                GameProfileEntry {
                    name: "Fallout New Vegas".into(),
                    esm: "FalloutNV.esm".into(),
                    sample_cells: vec!["GSDocMitchellHouse".into()],
                    ..GameProfileEntry::default()
                },
            ),
            (
                "skyrim_se".to_owned(),
                GameProfileEntry {
                    name: "Skyrim Special Edition".into(),
                    esm: "Skyrim.esm".into(),
                    new_game_worldspace: Some("Tamriel".into()),
                    new_game_grid: Some("5,-24".into()),
                    sample_cells: vec!["WhiterunBanneredMare".into()],
                    ..GameProfileEntry::default()
                },
            ),
        ]))
    }

    fn entry_for(key: &str, data_dir: PathBuf) -> Entry {
        build_entry(
            &registry(),
            detect::Candidate {
                profile: key.to_owned(),
                display_name: key.to_owned(),
                data_dir,
                source: detect::Source::Manual,
            },
        )
    }

    fn test_state(profiles_path: PathBuf) -> LauncherState {
        LauncherState {
            registry: registry(),
            entries: Vec::new(),
            profiles_path,
            selected: None,
        }
    }

    fn write_esm(path: &Path) {
        let mut header = [0u8; 24];
        header[..4].copy_from_slice(b"TES4");
        std::fs::write(path, header).unwrap();
    }

    /// New game is offered only where the profile authors a placement;
    /// offering it everywhere would give five of six games a button that
    /// silently does nothing.
    #[test]
    fn new_game_is_offered_only_where_the_profile_has_a_target() {
        let skyrim = entry_for("skyrim_se", PathBuf::from("/nope"));
        assert_eq!(skyrim.play_options()[0].0, "New game");
        assert_eq!(
            skyrim.play_options()[1].1,
            Action::Cell {
                edid: "WhiterunBanneredMare".into()
            }
        );

        let fnv = entry_for("fnv", PathBuf::from("/nope"));
        assert!(
            fnv.play_options()
                .iter()
                .all(|(label, _)| label != "New game")
        );
        assert_eq!(fnv.play_options().len(), 1);
    }

    /// A configured root can outlive the profile it referred to.
    #[test]
    fn an_unrecognised_folder_reports_why_rather_than_looking_ready() {
        let entry = entry_for("not-a-game", PathBuf::from("/tmp"));
        assert!(entry.profile.is_none());
        assert!(!entry.is_launchable());
        assert_eq!(entry.verdict(), "Unknown game");
        assert_eq!(entry.report.verdict(), Severity::Fail);
        assert!(entry.play_options().is_empty());
    }

    #[test]
    fn a_folder_is_identified_by_its_main_plugin() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Skyrim.esm"), b"TES4").unwrap();
        let (key, entry) = identify(&registry(), dir.path()).unwrap();
        assert_eq!(key, "skyrim_se");
        assert_eq!(entry.name, "Skyrim Special Edition");

        let empty = tempfile::tempdir().unwrap();
        assert!(identify(&registry(), empty.path()).is_none());
    }

    /// Play emits a profile-driven request, so the engine's own expander does
    /// the archive fan-out and the launcher never learns a second answer.
    #[test]
    fn a_play_click_requests_a_profile_not_a_path() {
        let dir = tempfile::tempdir().unwrap();
        let esm = dir.path().join("FalloutNV.esm");
        write_esm(&esm);
        let mut state = test_state(dir.path().join("profiles.toml"));
        let index = state.add_manual(dir.path()).unwrap();
        let action = Action::Cell {
            edid: "GSDocMitchellHouse".into(),
        };
        let request = state.boot_request(index, action.clone()).unwrap().unwrap();
        assert!(
            !request.is_self_contained(),
            "must defer to the profile expander"
        );
        assert_eq!(request.game.profile, "fnv");
        assert_eq!(request.action, Some(action.clone()));

        std::fs::remove_file(&esm).unwrap();
        state.revalidate(index);
        assert!(state.boot_request(index, action).unwrap().is_none());
    }

    /// #7746 — Play carries the imported profile of its own install and never
    /// writes the file that holds it.
    #[test]
    fn a_play_click_carries_the_imported_profile_and_leaves_its_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        write_esm(&dir.path().join("FalloutNV.esm"));
        let mut state = test_state(dir.path().join("profiles.toml"));
        let index = state.add_manual(dir.path()).unwrap();
        let stored_path = state.config_path(DEFAULT_FILE_NAME);
        assert_ne!(state.config_path(LAUNCHER_FILE_NAME), stored_path);

        let mut stored = BootRequest::for_profile("fnv");
        stored.mods.load_order = vec!["FalloutNV.esm".into(), "WMX.esp".into()];
        stored.mods.roots = vec!["/mo2/mods/WMX".into()];
        stored.settings.path = "/home/u/settings.toml".into();
        stored.save(&stored_path).unwrap();
        let before = std::fs::read(&stored_path).unwrap();
        let request = state.boot_request(index, Action::NewGame).unwrap().unwrap();
        assert_eq!(request.mods, stored.mods);
        assert_eq!(request.settings, stored.settings);
        assert_eq!(request.action, Some(Action::NewGame));
        assert_eq!(std::fs::read(&stored_path).unwrap(), before);

        // Another game's profile does not go with this one.
        stored.game.profile = "skyrim_se".into();
        stored.save(&stored_path).unwrap();
        let request = state.boot_request(index, Action::NewGame).unwrap().unwrap();
        assert!(request.mods.is_empty() && request.settings.is_empty());

        std::fs::write(&stored_path, "not a request [").unwrap();
        let error = state.boot_request(index, Action::NewGame).unwrap_err();
        assert!(error.contains("boot.toml"), "{error}");
    }

    /// Browsing to a folder must not create a second card for a game already
    /// listed — the user is correcting a path, not adding a game.
    #[test]
    fn browsing_to_a_known_game_replaces_its_entry() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("FalloutNV.esm"), b"TES4").unwrap();
        let mut state = test_state(dir.path().join("profiles.toml"));
        let index = state.add_manual(dir.path()).unwrap();
        assert_eq!(state.add_manual(dir.path()).unwrap(), index);
        assert_eq!(state.entries.len(), 1);
        assert_eq!(state.entries[0].candidate.profile, "fnv");
    }

    #[test]
    fn an_unrecognised_folder_cannot_replace_a_matching_profile_key() {
        let dir = tempfile::tempdir().unwrap();
        write_esm(&dir.path().join("FalloutNV.esm"));
        let mut state = test_state(dir.path().join("profiles.toml"));
        let index = state.add_manual(dir.path()).unwrap();
        let unrelated = dir.path().join("fnv");
        std::fs::create_dir(&unrelated).unwrap();

        assert!(state.add_manual(&unrelated).is_err());
        assert_eq!(state.entries.len(), 1);
        assert_eq!(state.entries[index].candidate.data_dir, dir.path());
    }

    #[test]
    fn adding_an_install_folder_remembers_the_data_and_title_before_launch() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("Data");
        std::fs::create_dir(&data).unwrap();
        write_esm(&data.join("Custom.esm"));
        let path = dir.path().join("profiles.toml");
        std::fs::write(
            &path,
            "[profiles.custom]\nname = 'Custom Game'\nesm = 'Custom.esm'\n",
        )
        .unwrap();
        let mut state = LauncherState::load(&path);
        let index = state.add_manual(dir.path()).unwrap();

        assert_eq!(state.selected, Some(index));
        assert_eq!(state.entries[index].title(), "Custom Game");
        let reopened = LauncherState::load(&path);
        let entry = reopened
            .entries
            .iter()
            .find(|entry| entry.candidate.profile == "custom")
            .unwrap();
        assert_eq!(entry.title(), "Custom Game");
        assert_eq!(entry.candidate.data_dir, data);
    }

    #[test]
    fn relinking_requires_the_same_game_and_persists_the_new_folder() {
        let old = tempfile::tempdir().unwrap();
        write_esm(&old.path().join("FalloutNV.esm"));
        let new = tempfile::tempdir().unwrap();
        write_esm(&new.path().join("Skyrim.esm"));
        let mut state = test_state(old.path().join("profiles.toml"));
        let index = state.add_manual(old.path()).unwrap();

        assert!(state.relink(index, new.path()).is_err());
        assert_eq!(state.entries[index].candidate.data_dir, old.path());

        let new_data = new.path().join("data");
        std::fs::create_dir(&new_data).unwrap();
        // A recognised install can be saved while files still need attention.
        std::fs::write(new_data.join("FalloutNV.esm"), b"TES4").unwrap();
        assert_eq!(state.relink(index, new.path()).unwrap(), index);
        assert_eq!(state.entries.len(), 1);
        assert_eq!(state.entries[index].candidate.data_dir, new_data);
        assert!(!state.entries[index].is_launchable());
        assert_eq!(
            detect::configured(&state.profiles_path)[0].data_dir,
            new_data
        );
    }

    #[test]
    fn a_failed_save_leaves_the_library_entry_unchanged() {
        let old = tempfile::tempdir().unwrap();
        write_esm(&old.path().join("FalloutNV.esm"));
        let new = tempfile::tempdir().unwrap();
        write_esm(&new.path().join("FalloutNV.esm"));
        let mut state = test_state(old.path().join("profiles.toml"));
        let index = state.add_manual(old.path()).unwrap();

        std::fs::write(&state.profiles_path, b"[broken").unwrap();
        assert!(state.relink(index, new.path()).is_err());
        assert_eq!(state.entries[index].candidate.data_dir, old.path());
        assert_eq!(std::fs::read(&state.profiles_path).unwrap(), b"[broken");
    }

    #[test]
    fn a_refresh_keeps_the_selection_on_the_same_game() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profiles.toml");
        detect::RootOverrides {
            roots: BTreeMap::from([("fnv".to_owned(), "/games/FNV/Data".to_owned())]),
        }
        .merge_into_file(&path)
        .unwrap();

        let mut state = LauncherState::load(&path);
        let Some(index) = state
            .entries
            .iter()
            .position(|entry| entry.candidate.profile == "fnv")
        else {
            return; // no shipped registry available in this test environment
        };
        state.selected = Some(index);
        state.refresh();
        assert_eq!(
            state
                .selected
                .map(|index| state.entries[index].candidate.profile.clone()),
            Some("fnv".to_owned())
        );
    }
}
