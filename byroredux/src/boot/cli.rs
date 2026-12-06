//! CLI argument expansion (#3855, split from `boot.rs`).
//!
//! Two expanders sit in front of the real arg parser: `expand_boot_request`
//! turns a `--boot <request>` seam into the equivalent command line, and
//! `expand_game_profile_args` resolves `--game <profile>` into the explicit
//! ESM/BSA flags. Both are pure `Vec<String> -> Vec<String>`, which is what
//! makes the equivalence tests at the bottom of this file possible.

use std::path::Path;

use anyhow::{Context, Result};
use byroredux_boot_request::{merge_generated_args, BootRequest};

use crate::cli_args::parse_string_arg;
use crate::settings_io;

/// Phase 20 — `--game <key>` CLI expansion. Looks up the named
/// profile in `assets/debug_profiles.toml` (+ per-user override at
/// `~/.byroredux/profiles.toml`), resolves `<games-root>/<subdir>`,
/// and adds synthetic archive args to the input list. With
/// `--new-game`, it also expands the profile's authored intro
/// worldspace/grid/radius. The user's own flags
/// keep priority: a user `--esm Custom.esm` beats the profile default, and
/// a user archive beats the profile's for a file both ship
/// ([`merge_generated_args`]). No-op when `--game` is absent.
///
/// `--games-root <path>` and `BYROREDUX_GAMES_ROOT` env var
/// override the default `/mnt/data/SteamLibrary/steamapps/common`.
/// Both stripped from the returned arg list — the rest of the
/// engine doesn't read them.
///
/// Missing profile / non-existent paths → log a warning and
/// return the input unchanged so the engine still boots (the
/// user can correct + retry without a re-build cycle).
/// Expand `--boot <path>` — the launcher handoff — into engine argv.
///
/// Runs *before* [`expand_game_profile_args`] so a request may legitimately
/// emit `--game <key>` and let the already-tested profile expander do the
/// archive fan-out; a self-contained request emits resolved paths instead and
/// the profile expander then sees `--esm` and leaves it alone. Nothing
/// downstream of these two functions learns that a launcher exists.
///
/// Generated flags are added so an explicit command-line flag keeps priority
/// over its counterpart in the request file ([`merge_generated_args`]). See
/// `docs/engine/launcher.md` §2.
///
/// A request that cannot be read, parsed, or version-matched is a hard error
/// rather than a warning: the launcher wrote it, so a bad one means the two
/// binaries disagree, and half-loading it would strand the user in a scene they
/// did not ask for with no indication why.
pub(super) fn expand_boot_request(args: Vec<String>) -> Result<Vec<String>> {
    let Some(path) = parse_string_arg(&args, "--boot") else {
        return Ok(args);
    };
    let request = BootRequest::load(&path)
        .with_context(|| format!("--boot {path}: could not load the launcher boot request"))?;

    let args = strip_flag_and_value(args, "--boot");

    // The settings registry is read from this path before `VulkanContext` is
    // created, so pointing at it here is what lets a launcher steer renderer
    // setup. An explicit env var still wins — same precedence as argv.
    if let Some(settings_path) = request.settings_path() {
        if std::env::var_os(settings_io::SETTINGS_PATH_ENV).is_none() {
            // SAFETY: argv expansion runs on the main thread at the top of `boot::run`,
            // before this process starts any other thread, so nothing can read the
            // environment concurrently with this write.
            unsafe { std::env::set_var(settings_io::SETTINGS_PATH_ENV, settings_path) };
        } else {
            eprintln!(
                "--boot {path}: settings path {settings_path:?} suppressed; \
                 {} is set in the environment",
                settings_io::SETTINGS_PATH_ENV
            );
        }
    }

    let expansion = request.to_args(&args);
    for note in &expansion.notes {
        eprintln!("--boot {path}: {note}");
    }
    eprintln!(
        "--boot {path}: expanded to {} argument(s)",
        expansion.args.len()
    );
    Ok(merge_generated_args(args, expansion.args))
}

#[cfg(test)]
mod boot_request_seam_tests {
    //! The `--boot` seam, tested as *equivalence* rather than against literal
    //! flag vectors.
    //!
    //! The profiles are the shipped `assets/debug_profiles.toml` resolved
    //! against a scratch games root: the engine's own lookup does not find that
    //! file from the directory `cargo test` runs in, and the developer's
    //! per-user file and games root must not decide the result (#7771).
    //! Comparing a request-driven expansion against the equivalent hand-typed
    //! command line asserts the property that actually matters: **a boot
    //! request reaches the same engine state as the documented CLI.**

    use std::path::Path;

    use super::{expand_boot_request, expand_game_profile_args_from};
    use byroredux_boot_request::{Action, BootRequest};
    use byroredux_game_detect::profiles::{load_with_user_path, LaunchDefaults};

    fn argv(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    /// `--game` expansion over the shipped profiles, installed under `games_root`.
    fn expand_profile(args: Vec<String>, games_root: &Path) -> Vec<String> {
        let defaults = LaunchDefaults {
            games_root: Some(games_root.to_string_lossy().into_owned()),
            ..LaunchDefaults::default()
        };
        let shipped = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../assets/debug_profiles.toml"));
        expand_game_profile_args_from(args, &defaults, || load_with_user_path(Some(shipped)))
    }

    /// The equivalence below means nothing unless the profile really expanded.
    fn assert_profile_expanded(args: &[String], games_root: &Path, master: &str) {
        let master = games_root.join(master).to_string_lossy().into_owned();
        assert!(args.windows(2).any(|pair| pair[0] == "--esm" && pair[1] == master), "{args:?}");
        assert!(args.iter().any(|arg| arg == "--bsa"), "{args:?}");
        assert!(!args.iter().any(|arg| arg == "--game"), "{args:?}");
    }

    /// Expand a request written to a scratch file, exactly as `run()` does.
    fn expand_via_file(request: &BootRequest, extra: &[&str], games_root: &Path) -> Vec<String> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("boot.toml");
        request.save(&path).unwrap();

        let mut args = argv(&["byroredux", "--boot"]);
        args.push(path.to_string_lossy().into_owned());
        args.extend(argv(extra));
        expand_profile(expand_boot_request(args).unwrap(), games_root)
    }

    /// The P1 gate: `--boot` with a profile request lands on the same argv as
    /// the equivalent `--game <key> --cell <edid>` invocation from the README.
    #[test]
    fn a_profile_request_expands_to_the_same_argv_as_the_documented_cli() {
        let request = BootRequest::for_profile("skyrim_se").with_action(Action::Cell {
            edid: "WhiterunBanneredMare".into(),
        });
        let root = tempfile::tempdir().unwrap();
        let typed = expand_profile(
            argv(&["byroredux", "--game", "skyrim_se", "--cell", "WhiterunBanneredMare"]),
            root.path(),
        );
        assert_profile_expanded(&typed, root.path(), "Skyrim Special Edition/Data/Skyrim.esm");
        assert_eq!(expand_via_file(&request, &[], root.path()), typed);
    }

    /// Same property for an exterior grid, which exercises the multi-flag
    /// `--wrld` / `--grid` / `--radius` triple.
    #[test]
    fn a_grid_request_expands_to_the_same_argv_as_the_documented_cli() {
        let request = BootRequest::for_profile("fnv").with_action(Action::Grid {
            worldspace: "WastelandNV".into(),
            x: 0,
            y: 0,
            radius: Some(3),
        });
        let root = tempfile::tempdir().unwrap();
        let typed = expand_profile(
            argv(&["byroredux", "--game", "fnv", "--wrld", "WastelandNV", "--grid", "0,0", "--radius", "3"]),
            root.path(),
        );
        assert_profile_expanded(&typed, root.path(), "Fallout New Vegas/Data/FalloutNV.esm");
        assert_eq!(expand_via_file(&request, &[], root.path()), typed);
    }

    /// `--boot` itself must not survive into the expanded argv — every
    /// downstream parser walks the whole vector, and an unrecognised flag
    /// followed by a path is exactly the shape that confuses positional
    /// mesh-path handling.
    #[test]
    fn the_boot_flag_and_its_value_are_stripped() {
        let root = tempfile::tempdir().unwrap();
        let expanded = expand_via_file(&BootRequest::for_profile("fnv"), &[], root.path());
        assert!(!expanded.iter().any(|arg| arg == "--boot"));
        assert!(!expanded.iter().any(|arg| arg.ends_with("boot.toml")));
    }

    /// §2.4 — an explicit flag overrides its request counterpart, so one field
    /// can be changed without editing the file.
    #[test]
    fn an_explicit_cell_overrides_the_request_action() {
        let request = BootRequest::for_profile("skyrim_se").with_action(Action::Cell {
            edid: "WhiterunBanneredMare".into(),
        });
        let root = tempfile::tempdir().unwrap();
        let expanded = expand_via_file(&request, &["--cell", "BleakFallsBarrow01"], root.path());
        assert!(expanded
            .windows(2)
            .any(|pair| pair == ["--cell", "BleakFallsBarrow01"]));
        assert!(!expanded.iter().any(|arg| arg == "WhiterunBanneredMare"));
    }

    /// A version skew means the launcher and engine are from different builds.
    /// It must stop the launch, not degrade it — a half-loaded request would
    /// strand the user in a scene they did not ask for.
    #[test]
    fn a_version_mismatch_refuses_the_launch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("boot.toml");
        std::fs::write(&path, "version = 99\n[game]\nprofile = \"fnv\"\n").unwrap();

        let mut args = argv(&["byroredux", "--boot"]);
        args.push(path.to_string_lossy().into_owned());
        let error = expand_boot_request(args).unwrap_err();
        let rendered = format!("{error:#}");
        assert!(rendered.contains("99"), "{rendered}");
        assert!(rendered.contains("different builds"), "{rendered}");
    }

    /// A `--boot` pointing at nothing is a hard error naming the path, not a
    /// silent fallback to the default scene.
    #[test]
    fn a_missing_request_file_refuses_the_launch() {
        let args = argv(&["byroredux", "--boot", "/nonexistent/boot.toml"]);
        let rendered = format!("{:#}", expand_boot_request(args).unwrap_err());
        assert!(rendered.contains("/nonexistent/boot.toml"), "{rendered}");
    }

    /// No `--boot` at all must leave argv byte-for-byte untouched, so the seam
    /// is inert for every existing invocation.
    #[test]
    fn argv_without_the_flag_passes_through_unchanged() {
        let args = argv(&[
            "byroredux",
            "--mesh",
            "sweetroll.nif",
            "--bench-frames",
            "10",
        ]);
        assert_eq!(expand_boot_request(args.clone()).unwrap(), args);
    }
}

/// Expand a profile's present-only [`GameProfileEntry::optional_bsas`] tier
/// into archive args, skipping every entry that is not on disk (#3924).
///
/// Split out of [`expand_game_profile_args`] because that function reads the
/// real profile registry and the real games root, so the present-only rule —
/// the whole point of this tier — could not otherwise be exercised without
/// a particular game installed.
fn push_optional_archive_args(
    args: &mut Vec<String>,
    data_dir: &std::path::Path,
    optional_bsas: &[String],
    game_key: &str,
    game: Option<byroredux_plugin::esm::reader::GameKind>,
) {
    let mut present = Vec::new();
    for bsa in optional_bsas {
        let path = data_dir.join(bsa);
        if !path.is_file() {
            eprintln!("--game {game_key}: optional archive {bsa} not present, skipping");
            continue;
        }
        present.push(path.to_string_lossy().into_owned());
    }
    // Every provider that can read it, not `--bsa` alone: a Creation Club
    // archive is a mod bundle rather than a category archive, so one file
    // carries that mod's meshes, textures and sounds together, and on Skyrim
    // its compiled scripts too (#7591: Fishing, Saints & Seducers and
    // Survival Mode ship theirs only there). The same rule as a plugin's
    // paired archives, which skip an archive the args already name. The
    // already-opened sets in `build_texture_provider` are per pool (#2584),
    // so naming one path in two of them opens it in both rather than
    // deduplicating it away.
    let present: Vec<&str> = present.iter().map(String::as_str).collect();
    *args = crate::plugin_activation::with_bundle_archives(std::mem::take(args), &present, game);
}

/// The archive flags a profile expands into for `data_dir`: `--bsa`,
/// `--textures-bsa`, `--scripts-bsa`, `--sounds-bsa`, `--materials-ba2`, then
/// the present-only tier. Shared by `--game` expansion and the Studio gallery,
/// which opens every installed title exactly the way a launch of it would.
pub(crate) fn profile_archive_args(
    entry: &byroredux_core::ecs::GameProfileEntry,
    data_dir: &std::path::Path,
    game_key: &str,
) -> Vec<String> {
    let mut args = Vec::new();
    let lists = [
        ("--bsa", &entry.default_bsas),
        ("--textures-bsa", &entry.default_textures_bsas),
        ("--scripts-bsa", &entry.default_scripts_bsas),
        ("--sounds-bsa", &entry.default_sounds_bsas),
        ("--materials-ba2", &entry.default_materials_bsas),
    ];
    for (flag, archives) in lists {
        for archive in archives {
            args.push(flag.to_string());
            args.push(data_dir.join(archive).to_string_lossy().into_owned());
        }
    }

    // #3924 — the present-only tier. AE ships `_ResourcePack.bsa` and a
    // per-account set of `cc*.bsa` Creation Club bundles that no naming rule
    // can reach: none is a numeric sibling of a listed archive, so
    // `numeric_sibling_paths` cannot find them, and until this list existed
    // the runtime had no way to name them at all. The NIF corpus gate has
    // swept exactly this tier since #3369, which left it measuring content
    // the engine could not open.
    //
    // Appended last so #3637's last-wins precedence puts add-on content on
    // top of vanilla. Skipped in silence when absent — which of these an
    // install carries depends on the account and edition, so a miss is the
    // normal case, unlike a `default_bsas` miss, which is a broken install.
    //
    // Expanded into every provider a mod bundle feeds in the base master's
    // game (see `push_optional_archive_args`); with no readable base master,
    // the three content providers.
    let game = byroredux_plugin::activation::read_plugin_header(&data_dir.join(&entry.esm)).ok().map(|(_, kind)| kind);
    push_optional_archive_args(&mut args, data_dir, &entry.optional_bsas, game_key, game);
    args
}

/// `args` with the profile's `--esm` and archives added below what was typed: a
/// user's `--esm` wins on first occurrence, and their archives keep priority
/// through [`merge_generated_args`] (#7747).
fn add_profile_content(
    args: Vec<String>,
    entry: &byroredux_core::ecs::GameProfileEntry,
    data_dir: &std::path::Path,
    game_key: &str,
) -> Vec<String> {
    let mut generated = vec!["--esm".to_owned(), data_dir.join(&entry.esm).to_string_lossy().into_owned()];
    generated.extend(profile_archive_args(entry, data_dir, game_key));
    merge_generated_args(args, generated)
}

pub(super) fn expand_game_profile_args(args: Vec<String>) -> Vec<String> {
    // The profile registry is the same loader the App uses at world init; safe to call before logging is initialised
    // (uses eprintln internally on failure). It is read only once a game key is chosen.
    expand_game_profile_args_from(args, &crate::game_profiles::load_launch_defaults(), crate::game_profiles::load_default)
}

/// What to tell someone whose `--game` data dir is not on disk (#7754). A profile's own `root` (a `[roots]` entry,
/// which `byro-detect --write` records) is read before any shared games root, so `--games-root`,
/// `[defaults].games_root` and `BYROREDUX_GAMES_ROOT` do nothing for it; offering them would send the reader to a
/// remedy that cannot work. The message says where the path came from and names the file to fix.
fn missing_data_dir_message(
    game_key: &str,
    data_dir: &Path,
    from_profile_root: bool,
    profiles_file: Option<&Path>,
) -> String {
    let shown = data_dir.display();
    if !from_profile_root {
        return format!(
            "--game {game_key}: resolved data dir does not exist: {shown} \
             (run `byro-detect --write` to record where the game is installed, or set \
              --games-root / `[defaults].games_root` / BYROREDUX_GAMES_ROOT, or override \
              the profile's root in your profiles file)"
        );
    }
    let file = profiles_file.map_or_else(|| "your profiles file".to_owned(), |path| path.display().to_string());
    format!(
        "--game {game_key}: resolved data dir does not exist: {shown}, the root recorded for this profile \
         (`[roots]` in {file}). A recorded root is used as it is, so --games-root, `[defaults].games_root` and \
         BYROREDUX_GAMES_ROOT do not apply to it. Run `byro-detect --write` to replace it with the Steam install \
         it finds, or correct or delete the `{game_key}` line under `[roots]` in {file}"
    )
}

/// [`expand_game_profile_args`] with the launch defaults and the profile registry handed in, so a test can expand the
/// shipped profiles against a scratch games root rather than whatever the machine running it has (#7771).
fn expand_game_profile_args_from(
    mut args: Vec<String>,
    defaults: &byroredux_game_detect::profiles::LaunchDefaults,
    load_registry: impl FnOnce() -> byroredux_core::ecs::GameProfileRegistry,
) -> Vec<String> {
    let new_game = args.iter().any(|arg| arg == "--new-game");
    // Launch defaults from the `[defaults]` table (profiles.toml,
    // shipped + per-user override). Let an explicit `--game` win; fall
    // back to `[defaults].game` ONLY when no other content-loading flag
    // is present, so `--mesh foo.nif`, `--cmd`, an explicit `--esm`, or
    // a master-only run aren't hijacked into loading the default cell.
    let has_other_load_flags = [
        "--esm",
        "--mesh",
        "--tree",
        "--menu",
        "--kf",
        "--cmd",
        "--master",
        "--studio",
    ]
    .iter()
    .any(|f| args.iter().any(|a| a == f))
        // #7186 — every renderer harness, through the predicate the scene dispatches by.
        || crate::cornell::is_harness_launch(&args);
    let game_key = match parse_string_arg(&args, "--game") {
        Some(k) => k,
        None => match defaults.game.clone() {
            Some(k) if !has_other_load_flags => {
                eprintln!("[defaults] game = {k:?} (no --game / load flag given)");
                k
            }
            _ => return args,
        },
    };
    // `--games-root` CLI wins; else the config `[defaults].games_root`.
    let games_root_cli =
        parse_string_arg(&args, "--games-root").or_else(|| defaults.games_root.clone());

    // Strip the two new flags + their values from the returned
    // args; downstream code doesn't recognise them.
    args = strip_flag_and_value(args, "--game");
    args = strip_flag_and_value(args, "--games-root");
    // `--new-game` stays: the scene setup reads it to tell the opening's
    // location from a launch that names one (`ExplicitStartPin`).

    let registry = load_registry();
    let entry = match registry.get(&game_key) {
        Some(e) => e.clone(),
        None => {
            eprintln!(
                "--game {}: profile not found in `assets/debug_profiles.toml` \
                 or `~/.byroredux/profiles.toml`. Known keys: {:?}",
                game_key,
                registry.iter().map(|(k, _)| k).collect::<Vec<_>>()
            );
            return args;
        }
    };

    let games_root = crate::game_profiles::resolve_games_root(games_root_cli.as_deref());
    let data_dir = crate::game_profiles::resolve_profile_root(&entry, &games_root);

    if data_dir.as_os_str().is_empty() {
        eprintln!(
            "--game {}: profile carries neither `root` nor `subdir`; cannot resolve data dir",
            game_key,
        );
        return args;
    }
    if !data_dir.exists() {
        eprintln!(
            "{}",
            missing_data_dir_message(
                &game_key,
                &data_dir,
                !entry.root.is_empty(),
                crate::game_profiles::selected_user_path().as_deref(),
            )
        );
        // Fall through anyway — let downstream loaders report
        // specific missing files for clearer diagnostics.
    }
    // Alternate releases (e.g. 2011 Skyrim vs Special Edition) share the
    // profile key; the archives on disk decide which list set applies.
    let entry = entry.for_data_dir(&data_dir);

    eprintln!(
        "--game {} expanding from {} (data dir: {})",
        game_key,
        entry.name,
        data_dir.display(),
    );
    args = add_profile_content(args, &entry, &data_dir, &game_key);

    if new_game {
        let has_location = ["--cell", "--grid", "--wrld"]
            .iter()
            .any(|flag| args.iter().any(|arg| arg == flag));
        if !entry.has_new_game_target() {
            eprintln!("--game {game_key} --new-game: profile has no new-game cell or worldspace/grid");
        } else if has_location {
            eprintln!(
                "--new-game: explicit location flags override the profile target; it is still a new game \
                 (the opening's scripts run there and may move the player)"
            );
        } else if let Some(cell) = &entry.new_game_cell {
            args.push("--cell".to_string());
            args.push(cell.clone());
        } else if let (Some(worldspace), Some(grid)) = (&entry.new_game_worldspace, &entry.new_game_grid) {
            args.push("--wrld".to_string());
            args.push(worldspace.clone());
            args.push("--grid".to_string());
            args.push(grid.clone());
            if !args.iter().any(|arg| arg == "--radius")
                && let Some(radius) = entry.new_game_radius {
                    args.push("--radius".to_string());
                    args.push(radius.to_string());
                }
        }
    }

    // Default cell: inject `[defaults].cell` only when the profile was
    // resolved and no explicit location flag is present. A bare
    // `--game fnv` (or a no-arg default-game launch) then boots
    // straight into the configured cell.
    if !args.iter().any(|arg| arg == "--studio")
        && let Some(cell) = &defaults.cell {
            let has_location = ["--cell", "--grid", "--wrld"]
                .iter()
                .any(|f| args.iter().any(|a| a == f));
            if !has_location {
                eprintln!("[defaults] cell = {cell:?} (no --cell / --grid / --wrld given)");
                args.push("--cell".to_string());
                args.push(cell.clone());
            }
        }
    args
}

/// `--rotation-mode N` — the REFR Euler→Y-up diagnostic switch (see
/// `zup_yup::euler_zup_to_quat_yup_refr` for what each mode means).
///
/// Returned **unclamped** (#4126): an out-of-range value must reach
/// `euler_zup_to_quat_yup_mode`'s own `_ =>` arm, which falls back to the
/// shipping formula (mode 0). A `.min(3)` here used to turn e.g. `4` into
/// mode 3 — one of the explicitly-wrong CCW diagnostic conventions.
pub(super) fn rotation_mode_arg(args: &[String]) -> Option<u8> {
    crate::cli_args::parse_string_arg(args, "--rotation-mode")?
        .parse::<u8>()
        .ok()
}

/// Remove every `<flag> <value>` pair from the args list. Used
/// by `--game` expansion to strip the new flags before downstream
/// parsers see them.
fn strip_flag_and_value(args: Vec<String>, flag: &str) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut iter = args.into_iter();
    while let Some(a) = iter.next() {
        if a == flag {
            // Also discard the next arg (the value).
            let _ = iter.next();
            continue;
        }
        out.push(a);
    }
    out
}

#[cfg(test)]
mod optional_archive_tier_tests {
    use super::push_optional_archive_args;

    /// #3924 — the present-only rule. Which Creation Club archives an
    /// install carries depends on the account and the edition, so an absent
    /// entry is the normal case and must not reach the archive layer at all:
    /// `open_with_numeric_siblings` would `log::warn!` per miss, training
    /// operators to ignore the one warning that means a broken install.
    #[test]
    fn an_absent_optional_archive_contributes_no_args() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("present.bsa"), b"x").unwrap();

        let mut args = Vec::new();
        push_optional_archive_args(
            &mut args,
            dir.path(),
            &["absent.bsa".to_owned(), "present.bsa".to_owned()],
            "test",
            None,
        );

        assert!(
            !args.iter().any(|a| a.contains("absent.bsa")),
            "an archive that is not on disk must be skipped silently: {args:?}"
        );
        assert_eq!(
            args.iter().filter(|a| a.contains("present.bsa")).count(),
            3,
            "a present archive is a mod bundle, so it is expanded into the \
             mesh, texture and sound pools alike: {args:?}"
        );
    }

    /// A directory entry is not an archive. `is_file` rather than `exists`
    /// is what keeps a stray `cc*.bsa/` folder from being handed to the
    /// archive opener as a path.
    #[test]
    fn a_directory_is_not_mistaken_for_an_archive() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("notanarchive.bsa")).unwrap();

        let mut args = Vec::new();
        push_optional_archive_args(
            &mut args,
            dir.path(),
            &["notanarchive.bsa".to_owned()],
            "test",
            None,
        );
        assert!(args.is_empty(), "{args:?}");
    }

    /// Each present entry is expanded once per pool, and the three flags
    /// name the same resolved path — the pools dedupe independently (#2584),
    /// so one file legitimately lands in all three.
    #[test]
    fn every_pool_receives_the_same_resolved_path() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("cc.bsa"), b"x").unwrap();

        let mut args = Vec::new();
        push_optional_archive_args(&mut args, dir.path(), &["cc.bsa".to_owned()], "test", None);

        let expected = dir.path().join("cc.bsa").to_string_lossy().into_owned();
        assert_eq!(
            args,
            vec![
                "--bsa".to_owned(),
                expected.clone(),
                "--textures-bsa".to_owned(),
                expected.clone(),
                "--sounds-bsa".to_owned(),
                expected,
            ]
        );
    }

    /// #7591 — on Skyrim a Creation Club archive also reaches the script
    /// provider, ahead of the vanilla scripts archive (first-listed wins
    /// there), so its quests' compiled scripts load. Pairing skips an archive
    /// the args already name, so this tier is the only route for them under
    /// `--game`. New Vegas compiles its scripts into the plugin.
    #[test]
    fn a_skyrim_bundle_also_feeds_the_script_provider() {
        use byroredux_plugin::esm::reader::GameKind;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("cc.bsa"), b"x").unwrap();
        let cc = dir.path().join("cc.bsa").to_string_lossy().into_owned();
        let vanilla = || vec!["--scripts-bsa".to_owned(), "Skyrim - Misc.bsa".to_owned()];

        let mut args = vanilla();
        push_optional_archive_args(&mut args, dir.path(), &["cc.bsa".to_owned()], "test", Some(GameKind::Skyrim));
        assert_eq!(&args[..4], ["--scripts-bsa", cc.as_str(), "--scripts-bsa", "Skyrim - Misc.bsa"]);
        assert_eq!(args.iter().filter(|arg| *arg == &cc).count(), 4, "{args:?}");

        let mut args = vanilla();
        push_optional_archive_args(&mut args, dir.path(), &["cc.bsa".to_owned()], "test", Some(GameKind::Fallout3NV));
        assert_eq!(args.iter().filter(|arg| *arg == "--scripts-bsa").count(), 1, "{args:?}");
    }
}

#[cfg(test)]
mod profile_precedence_tests {
    use super::add_profile_content;
    use std::path::Path;

    /// #7747 — the shipped profile's archives go below the typed ones in every
    /// pool. Order only, so no game needs to be installed. The profile file is
    /// named outright: the test's directory holds none.
    #[test]
    fn a_typed_archive_outranks_the_profile_archives() {
        let shipped = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/debug_profiles.toml");
        let registry = byroredux_game_detect::profiles::load_with_user_path(Some(&shipped));
        let entry = registry.get("fnv").expect("the shipped profiles describe fnv");
        let pools = ["--bsa", "--textures-bsa", "--sounds-bsa"];
        let mut args = vec!["byroredux".to_owned()];
        for flag in pools {
            args.extend([flag.to_owned(), format!("mine{flag}.bsa")]);
        }
        let expanded = add_profile_content(args, entry, Path::new("/no/install"), "fnv");
        for flag in pools {
            let listed: Vec<&String> =
                expanded.windows(2).filter(|pair| pair[0] == flag).map(|pair| &pair[1]).collect();
            assert!(listed.len() > 1, "the profile lists {flag} archives: {expanded:?}");
            assert_eq!(**listed.last().unwrap(), format!("mine{flag}.bsa"), "{expanded:?}");
        }
    }
}

#[cfg(test)]
mod missing_data_dir_message_tests {
    use super::missing_data_dir_message;
    use std::path::Path;

    /// #7754 — a recorded root is read before any shared games root, so the message for one must not send the
    /// reader to `--games-root` as a remedy, and must name the file that holds the entry; a path built from the
    /// shared root keeps all four remedies.
    #[test]
    fn a_recorded_root_is_named_and_not_offered_the_games_root_remedies() {
        let file = Path::new("/home/x/.byroredux/profiles.toml");
        let recorded = missing_data_dir_message("fnv", Path::new("/old/FNV/Data"), true, Some(file));
        assert!(recorded.contains("/old/FNV/Data"), "{recorded}");
        assert!(recorded.contains("/home/x/.byroredux/profiles.toml"), "{recorded}");
        assert!(recorded.contains("`[roots]`"), "{recorded}");
        assert!(recorded.contains("do not apply"), "{recorded}");
        assert!(recorded.contains("byro-detect --write"), "{recorded}");
        assert!(!recorded.contains("or set"), "no remedy that cannot work: {recorded}");

        let derived = missing_data_dir_message("fnv", Path::new("/games/Fallout New Vegas/Data"), false, Some(file));
        for remedy in ["byro-detect --write", "--games-root", "[defaults].games_root", "BYROREDUX_GAMES_ROOT"] {
            assert!(derived.contains(remedy), "{remedy}: {derived}");
        }
        assert!(!derived.contains("[roots]"), "{derived}");

        // With no profiles file to name, the message still says where to look.
        assert!(missing_data_dir_message("fnv", Path::new("/x"), true, None).contains("your profiles file"));
    }
}

#[cfg(test)]
mod rotation_mode_arg_tests {
    use super::rotation_mode_arg;
    use byroredux_core::math::coord::{euler_zup_to_quat_yup_mode, REFR_ROTATION_MODE_SHIP};

    fn argv(values: &[&str]) -> Vec<String> {
        values.iter().map(|v| v.to_string()).collect()
    }

    /// #4126 — an out-of-range mode is passed through, and the value that
    /// reaches the library resolves to the shipping formula rather than to
    /// mode 3.
    #[test]
    fn an_out_of_range_mode_reaches_the_library_fallback() {
        let (rx, ry, rz) = (0.3, -1.1, 2.2);
        let ship = euler_zup_to_quat_yup_mode(REFR_ROTATION_MODE_SHIP, rx, ry, rz);
        let mode_3 = euler_zup_to_quat_yup_mode(3, rx, ry, rz);
        for raw in ["4", "9", "255"] {
            let mode = rotation_mode_arg(&argv(&["byroredux", "--rotation-mode", raw])).unwrap();
            assert_eq!(mode.to_string(), raw, "must not be clamped");
            let q = euler_zup_to_quat_yup_mode(mode, rx, ry, rz);
            assert!(
                q.abs_diff_eq(ship, 1e-6),
                "mode {raw} must fall back to ship"
            );
            assert!(
                !q.abs_diff_eq(mode_3, 1e-3),
                "mode {raw} must not become mode 3"
            );
        }
    }

    #[test]
    fn in_range_absent_and_unparsable_modes() {
        assert_eq!(
            rotation_mode_arg(&argv(&["byroredux", "--rotation-mode", "2"])),
            Some(2)
        );
        assert_eq!(rotation_mode_arg(&argv(&["byroredux"])), None);
        assert_eq!(
            rotation_mode_arg(&argv(&["byroredux", "--rotation-mode"])),
            None
        );
        assert_eq!(
            rotation_mode_arg(&argv(&["byroredux", "--rotation-mode", "x"])),
            None
        );
    }
}
