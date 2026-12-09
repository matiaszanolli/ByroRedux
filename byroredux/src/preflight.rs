//! `--preflight [--preflight-json <file>]`: check a mod profile without a renderer and without running any of its code
//! (PRD legacy-mod-compatibility LMC-DX-001, LMC-SCR-005, LMC-EXT-001, LMC-SET-001; #6671), then exit.
//!
//! ```text
//! byroredux --game fnv --mod-root ~/mods/YUP --esm "YUP - Base Game + All DLC.esm" --preflight
//! byroredux --boot ~/.byroredux/boot.toml --preflight --preflight-json preflight.json
//! ```
//!
//! It prints the plugin report first (`--plugin-report`: activation, the profile's roots, record conflicts and their
//! winners, merged lists, reverts), then, per mod root, every file the root ships classified by the mechanism catalog
//! (`assets/legacy_mod_compat/mechanisms.toml`, read through [`byroredux_plugin::mod_catalog`]) with its disposition:
//! plugins with their activation state, archives with whether a plugin pairs with them, native DLLs (LMC-EXT-001), the
//! keys of a plugin-named INI (LMC-SET-001), and the rest. Winning Papyrus scripts from the root's loose files and
//! mounted archives, and every ObScript SCPT record of its active plugins, are scanned for extender calls
//! (LMC-SCR-005). Then the files beside the game's executable the catalog
//! names (extender loaders, renderer injectors), every asset path two sources ship with the one that wins
//! (LMC-AST-010), the profile's crafting recipes with their status ([`crate::crafting::report`]), and a coverage
//! summary per disposition. A file, INI key or script call the catalog has no entry for
//! is *unclassified*: §7.3 rule 2 fails on it until the catalog says what it is. A Papyrus static call counts as one
//! when no adapter, catalog row, own script or script of the game or profile explains its provider (#7601), and the
//! scan says what it cannot see (another plugin's ObScript commands, expression syntax with no command name). Nothing
//! a mod ships is executed; DLLs are named, never loaded.
//!
//! The scan excludes files and scripts in the unmanaged `Data` root because it cannot distinguish a mod's files
//! from the game's own (LMC-REC-008). The report identifies this gap. Install a mod as a `--mod-root` to preflight it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Context;
use byroredux_core::form_id::plugin_key;
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::mod_catalog::{ini_keys, Classified, ModCatalog};
use byroredux_scripting::compatibility::{CompatibilityDisposition, CompatibilityReport, ExtenderFamily};

use crate::cli_args::parse_string_arg;
use crate::asset_provider::{ScriptProvider, is_loose_asset_path, walk_mod_files};
use crate::mod_roots::ModRoot;

/// The flag that runs the preflight.
pub(crate) const PREFLIGHT_FLAG: &str = "--preflight";
/// Where to write the preflight as JSON.
const JSON_FLAG: &str = "--preflight-json";
/// Lines of examples a section prints.
const EXAMPLES: usize = 5;

/// The catalog's name for the session's game.
fn catalog_game(kind: GameKind, base_master: &Path) -> Option<&'static str> {
    let name = base_master.file_name()?.to_string_lossy().to_lowercase();
    Some(match kind {
        GameKind::Oblivion => "oblivion",
        GameKind::Fallout3NV if name == "fallout3.esm" => "fo3",
        GameKind::Fallout3NV => "fnv",
        GameKind::Skyrim => "skyrim",
        GameKind::Fallout4 => "fo4",
        GameKind::Starfield => "starfield",
        GameKind::Fallout76 => return None,
    })
}

/// #7882 — which menu files the engine reads: the movie or document of a menu it opens a surface for. A file the
/// game's menu table joins to a menu the engine draws on a native page, or does not open, is never read, so a
/// replacement of it has no effect.
pub(crate) struct MenuFiles {
    registry: byroredux_core::ecs::resources::MenuRegistry,
    barter: bool,
    fallout4: bool,
    /// The documents the MenuXml HUD reads outside the menu table, lower-case with `\\` separators.
    hud_documents: Vec<String>,
}

impl MenuFiles {
    pub(crate) fn new(kind: GameKind, barter: bool) -> Self {
        Self {
            registry: byroredux_core::ecs::resources::MenuRegistry::new(crate::menu_stack::menu_game(kind)),
            barter,
            fallout4: kind == GameKind::Fallout4,
            hud_documents: match kind {
                GameKind::Oblivion => Some(crate::hud::HudGameProfile::oblivion()),
                GameKind::Fallout3NV => Some(crate::hud::HudGameProfile::fallout_nv()),
                _ => None,
            }
            .into_iter()
            .flat_map(|profile| profile.documents().map(normalize_menu_path).collect::<Vec<_>>())
            .collect(),
        }
    }

    /// Why the engine never reads `relative`, a mod's menu movie or document; `None` when it does, or when the menu
    /// table joins no menu to the file (a prefab, an include, a file of a menu not inventoried).
    fn unread(&self, relative: &str) -> Option<&'static str> {
        if self.hud_documents.contains(&normalize_menu_path(relative)) {
            return None;
        }
        let def = self.registry.table().by_document(relative)?;
        match crate::menu_drivers::menu_surface(&self.registry, def, self.barter, self.fallout4) {
            surface if surface.reads_document() => None,
            crate::menu_drivers::MenuSurfaceKind::Native => Some("the engine draws this menu on its own page"),
            _ => Some("the engine does not open this menu yet"),
        }
    }
}

fn normalize_menu_path(path: &str) -> String {
    path.replace('/', "\\").to_ascii_lowercase()
}

/// One classified item counted under its mechanism.
#[derive(Default)]
struct Tally {
    count: usize,
    examples: Vec<String>,
}

impl Tally {
    fn add(&mut self, example: String) {
        self.count += 1;
        if self.examples.len() < EXAMPLES {
            self.examples.push(example);
        }
    }
}

/// One extender call aggregate: the first spelling seen, occurrences and the scripts that make it.
#[derive(Default)]
struct CallTally {
    spelling: String,
    occurrences: usize,
    scripts: BTreeSet<String>,
}

#[derive(Default)]
struct RootScan {
    label: String,
    disabled: bool,
    unmanaged: bool,
    files: usize,
    /// mechanism id → items.
    mechanisms: BTreeMap<String, Tally>,
    /// mechanism id → D1 items that will not load (a plugin disabled or outside the profile, an archive no enabled
    /// plugin pairs with): kept out of `mechanisms`, so the coverage line does not count them as working (#7603).
    not_loaded: BTreeMap<String, Tally>,
    unclassified: Vec<String>,
    not_game_data: usize,
    notes: Vec<String>,
    incomplete: Tally,
    papyrus_scripts: usize,
    obscript_scripts: usize,
    /// Calls to functions the base game's own scripts declare, which the SDK adapts but no extender provides.
    base_game_calls: usize,
    /// (mechanism, family, function case-folded (Papyrus names are case-insensitive), disposition) → calls.
    calls: BTreeMap<(String, String, String, String), CallTally>,
    /// LMC-SCR-005 — every call the extender catalog resolves (`docs/engine/extender-catalog.md` §2), by catalog row.
    catalog_calls: BTreeMap<CatalogKey, CatalogTally>,
    /// Mechanisms assigned by the compatibility report to each resolved catalog function.
    catalog_mechanisms: BTreeMap<CatalogKey, BTreeSet<&'static str>>,
    /// Method calls whose receiver's declared type neither the mod's scripts nor the game's hierarchy names.
    unresolved_receivers: usize,
    /// Static calls (`provider.function`, case-folded) already reported as unknown, so each is listed once per root.
    unknown_static_calls: BTreeSet<String>,
}

/// (family, script or `-`, function), case-folded.
type CatalogKey = (String, String, String);

fn catalog_key(row: &byroredux_scripting::extender_catalog::CatalogRow) -> CatalogKey {
    (row.family.clone(), row.script.as_deref().unwrap_or("-").to_lowercase(), row.function.to_lowercase())
}

/// One catalogued function a root's scripts call.
struct CatalogTally {
    row: &'static byroredux_scripting::extender_catalog::CatalogRow,
    served: bool,
    occurrences: usize,
    scripts: BTreeSet<String>,
}

impl RootScan {
    /// LMC-SCR-005 — fold one catalogued call in.
    fn add_catalog_call(&mut self, row: &'static byroredux_scripting::extender_catalog::CatalogRow, script: &str) {
        let tally = self.catalog_calls.entry(catalog_key(row)).or_insert_with(|| CatalogTally {
            row,
            served: byroredux_scripting::extender_catalog::served_cached(row),
            occurrences: 0,
            scripts: BTreeSet::new(),
        });
        tally.occurrences += 1;
        tally.scripts.insert(script.to_owned());
    }
}

impl RootScan {
    /// The catalogued calls grouped by family.
    fn catalog_families(&self) -> BTreeMap<&str, Vec<&CatalogTally>> {
        let mut families: BTreeMap<&str, Vec<&CatalogTally>> = BTreeMap::new();
        for tally in self.catalog_calls.values() {
            families.entry(tally.row.family.as_str()).or_default().push(tally);
        }
        families
    }

    /// #7601 — a static call to a script that nothing explains is unclassified, so the verdict cannot say "every item is
    /// classified" over it: the SDK has no adapter for it, the extender catalog no row, the mod's own scripts do not
    /// define it, and no script of that name is supplied by the game or any root or archive of the profile (a library
    /// the mod needs but the profile lacks). A static call to a library whose script the profile does ship, with natives
    /// the engine may not serve, is not seen here.
    fn add_unknown_static_calls(
        &mut self,
        game: &str,
        label: &str,
        calls: Vec<byroredux_pex::CallSite>,
        own: &dyn Fn(&str) -> Option<String>,
        defined: &dyn Fn(&str) -> bool,
    ) {
        for call in calls {
            let byroredux_pex::CallTarget::StaticType(provider) = &call.target else { continue };
            let known = byroredux_sdk::compatibility::classify_static_call(provider, &call.function).is_some()
                || byroredux_sdk::compatibility::is_base_game_papyrus_function(game, provider, &call.function)
                || byroredux_scripting::extender_catalog::resolve_pex_call(game, &call, own).is_some()
                || own(provider).is_some()
                || defined(provider);
            if known || !self.unknown_static_calls.insert(format!("{provider}.{}", call.function).to_lowercase()) {
                continue;
            }
            self.unclassified.push(format!(
                "{label}: calls {provider}.{}, a script the profile does not supply, the catalog does not list and no \
                 SDK adapter covers (is its library installed?)",
                call.function
            ));
        }
    }

    /// [`Self::classify`] for an item that will not load: one the catalog files as D1 (it works when loaded) is counted
    /// as not loaded instead; a mechanism the engine does not run anyway (D2 and below) keeps its own disposition.
    fn classify_unloaded(&mut self, classified: Classified<'_>, example: String, game: &str) {
        match classified {
            Classified::Mechanism(mechanism) if mechanism.disposition_for(game) == "D1" => {
                self.not_loaded.entry(mechanism.id.clone()).or_default().add(example);
            }
            other => self.classify(other, example),
        }
    }

    /// [`Self::classify`], or [`Self::classify_unloaded`] for an item of a disabled root (LMC-ID-011, #7622).
    fn classify_in_root(&mut self, disabled: bool, classified: Classified<'_>, example: String, game: &str) {
        if disabled {
            self.classify_unloaded(classified, example, game);
        } else {
            self.classify(classified, example);
        }
    }

    fn classify(&mut self, classified: Classified<'_>, example: String) {
        match classified {
            Classified::Mechanism(mechanism) => self.mechanisms.entry(mechanism.id.clone()).or_default().add(example),
            Classified::NotGameData => self.not_game_data += 1,
            Classified::Unclassified => self.unclassified.push(example),
        }
    }

    /// Fold one script's extender findings in, each call under the mechanism the engine's own measure files it as
    /// (#7600). `resolve` finds the call's extender catalog row: a catalogued call is S4.covered when the engine serves
    /// it (`extender_catalog::served`: the VM that runs the script serves it, or, for a Papyrus function, an SDK
    /// adapter is `Native`) and S4.uncovered when it does not, so a `Mapped` call that no VM runs is not covered. A
    /// script-library DLL's API (PapyrusUtil, JContainers), which the catalog has no rows for, stays S5 with the SDK's
    /// disposition in its label, because the engine has no per-call measure of what those VM classes serve; any other
    /// call with no row is judged by the SDK alone, `Native` covered and anything else not. A base-game function
    /// (`Game.GetPlayer`, and per game `Game.IsPluginInstalled` on Fallout 4) is no extender call and is only counted.
    /// Malformed call metadata is unclassified: the scan could not say what the call is.
    fn add_report(
        &mut self,
        game: &str,
        script: &str,
        report: &CompatibilityReport,
        resolve: &dyn Fn(&byroredux_pex::CallSite) -> Option<&'static byroredux_scripting::extender_catalog::CatalogRow>,
    ) {
        for finding in &report.findings {
            let compatibility = &finding.compatibility;
            let base_game = compatibility.family == ExtenderFamily::BaseGame
                || matches!(&finding.call.target, byroredux_pex::CallTarget::StaticType(provider)
                    if byroredux_sdk::compatibility::is_base_game_papyrus_function(game, provider, &finding.call.function));
            if base_game {
                self.base_game_calls += 1;
                continue;
            }
            let library = matches!(compatibility.family, ExtenderFamily::PapyrusUtil | ExtenderFamily::JContainers);
            let row = resolve(&finding.call);
            let (mechanism, verdict) = match row.map(byroredux_scripting::extender_catalog::served_cached) {
                Some(true) if library => ("S5", "served"),
                Some(true) => ("S4.covered", "served"),
                Some(false) => ("S4.uncovered", "not served"),
                None if library => ("S5", "not catalogued"),
                None if compatibility.disposition == CompatibilityDisposition::Native => ("S4.covered", "not catalogued"),
                None => ("S4.uncovered", "not catalogued"),
            };
            if let Some(row) = row {
                self.catalog_mechanisms.entry(catalog_key(row)).or_default().insert(mechanism);
            }
            let key = (
                mechanism.to_owned(),
                format!("{:?}", compatibility.family),
                finding.call.function.to_lowercase(),
                format!("{verdict}; SDK {:?}", compatibility.disposition),
            );
            let tally = self.calls.entry(key).or_default();
            if tally.spelling.is_empty() {
                tally.spelling.clone_from(&finding.call.function);
            }
            tally.occurrences += 1;
            tally.scripts.insert(script.to_owned());
        }
        for malformed in &report.malformed_calls {
            self.unclassified.push(format!("{script}: unreadable call metadata: {malformed:?}"));
        }
    }
}

/// The files under `dir`, ordered by relative path. Record unreadable paths and traversal limits.
fn walk(dir: &Path, skip: impl Fn(&Path) -> bool, incomplete: &mut Tally) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    walk_mod_files(
        dir,
        skip,
        |path| {
            let relative = path.strip_prefix(dir).expect("walk stays under its root by path");
            out.push((relative.to_string_lossy().replace(std::path::MAIN_SEPARATOR, "/"), path));
        },
        |path, why| incomplete.add(format!("{}: {why}", path.display())),
    );
    out.sort();
    out
}

/// One asset path's sources, for the conflict section: (root position, `None` for a loose file or the archive's name,
/// the archive's position in load order).
type Sources = Vec<(usize, Option<(String, usize)>)>;

pub(crate) fn run(plugin_paths: &[String], args: &[String]) -> anyhow::Result<()> {
    let (mut index, order) = crate::commands::plugins::report_load_order(plugin_paths, &[])?;
    let report = crate::plugin_activation::activation_report()
        .context("--preflight needs a plugin profile: --game <key>, --esm <plugin> or --boot <request>")?;
    let base = PathBuf::from(report.order.first().context("--preflight: the profile has no plugin")?);
    let (_, kind) = byroredux_plugin::activation::read_plugin_header(&base)?;
    let game = catalog_game(kind, &base).with_context(|| format!("--preflight: no mechanism catalog for {kind:?}"))?;
    let catalog = ModCatalog::embedded();

    // The archives that open, by case-folded path, in load order (LMC-AST-002). By path, not file name: a higher
    // root's archive replaces a lower root's of the same name, and only the higher one opens (#7590).
    let paired: Vec<String> = opened_archives(report);
    let paired_position: HashMap<&str, usize> = paired.iter().enumerate().map(|(i, name)| (name.as_str(), i)).collect();

    // #7620 — use the runtime provider for the root's scripts and for the script-name lookups those scripts make.
    let script_provider = crate::asset_provider::build_script_provider(args);
    let menus = MenuFiles::new(kind, crate::barter::BarterRules::from_index(&index).is_some());

    let mut scans = Vec::new();
    let mut sources: BTreeMap<String, Sources> = BTreeMap::new();
    for (position, root) in report.roots.iter().enumerate() {
        let mut scan = RootScan {
            label: root.label(),
            disabled: root.disabled,
            unmanaged: root.unmanaged,
            ..RootScan::default()
        };
        if root.unmanaged {
            scan.incomplete.add(format!(
                "{} plugin(s), {} archive(s). Unmanaged Data files are not classified and their loose, archived and \
                 plugin scripts are not scanned (LMC-REC-008). Install a mod as a --mod-root to preflight it.",
                root.plugins.len(),
                root.archives.len()
            ));
        } else {
            scan_root(root, position, game, catalog, &paired_position, Some(&script_provider), Some(&menus), &mut scan, &mut sources);
            if scan.obscript_scripts > 0 {
                scan.notes.push(
                    "ObScript calls are counted by command name against the catalogued extender families: a command of \
                     another NVSE/OBSE plugin, expression syntax with no command name (`:=`, `a[0]`), scripts embedded in \
                     records the plugin parser does not decode (terminal menu items, packages) and, for a script with no \
                     source text, any command beyond the decoder's short list are not seen (#7601, #7602)"
                        .to_owned(),
                );
            }
        }
        scans.push(scan);
    }
    let game_dir = scan_game_dir(&report.roots, game, catalog);
    let conflicts = conflict_lines(&sources, &report.roots);

    crate::crafting::report::index_unrouted_references(&mut index, &order, plugin_paths)?;
    let recipes = crate::crafting::report::recipe_entries(&index, |form_id| {
        crate::commands::plugins::winning_plugin(&order, form_id)
    });
    let lines = report_lines(game, catalog, &scans, &game_dir, &conflicts);
    // The crafting section stands before the closing verdict, which stays the last line.
    let (verdict, body) = lines.split_last().context("--preflight: an empty report")?;
    body.iter()
        .chain(&crate::crafting::report::report_lines(game, &recipes))
        .chain(std::iter::once(verdict))
        .for_each(|line| println!("{line}"));
    if let Some(path) = parse_string_arg(args, JSON_FLAG) {
        let mut json = report_json(game, catalog, &scans, &game_dir, &conflicts);
        json["crafting"] = crate::crafting::report::report_json(game, &recipes);
        std::fs::write(&path, serde_json::to_string_pretty(&json)?).with_context(|| format!("{JSON_FLAG} {path}"))?;
        println!("preflight: wrote {path}");
    }
    Ok(())
}

/// The archives that open, by [`crate::plugin_activation::archive_identity`], in load order: the ones the args name
/// (the game's official list, a boot request's, the command line's) first, then each plugin's paired archives. By
/// identity, so one archive reached by two spellings is one and a same-named archive in another root is another
/// (#7590, #7604).
fn opened_archives(report: &crate::plugin_activation::PluginActivationReport) -> Vec<String> {
    let mut seen = HashSet::new();
    report
        .listed
        .iter()
        .chain(report.paired.iter().flat_map(|entry| entry.archives.iter()))
        .map(|path| crate::plugin_activation::archive_identity(path))
        .filter(|identity| seen.insert(identity.clone()))
        .collect()
}

/// Whether a script of this name is supplied by the game, a root or an archive of the profile; `None` when the profile
/// lists no scripts archive to ask (#7601).
type ScriptDefined<'a> = Option<&'a dyn Fn(&str) -> bool>;

#[allow(clippy::too_many_arguments)] // one root's scan: its place, the shared catalog and script lookups, and two accumulators
fn scan_root(
    root: &ModRoot,
    position: usize,
    game: &str,
    catalog: &ModCatalog,
    paired_position: &HashMap<&str, usize>,
    scripts: Option<&ScriptProvider>,
    menus: Option<&MenuFiles>,
    scan: &mut RootScan,
    sources: &mut BTreeMap<String, Sources>,
) {
    let kept: HashMap<String, bool> =
        root.profile_plugins.iter().map(|(name, kept)| (plugin_key(name), *kept)).collect();
    let plugin_stems: HashSet<String> = root
        .plugins
        .iter()
        .filter_map(|name| name.rsplit_once('.').map(|(stem, _)| stem.to_lowercase()))
        .collect();

    for (relative, path) in walk(&root.path, |_| false, &mut scan.incomplete) {
        scan.files += 1;
        let lower = relative.to_lowercase();
        let top_level = !lower.contains('/');
        let extension = lower.rsplit_once('.').map_or("", |(_, ext)| ext);
        match extension {
            "esm" | "esp" | "esl" | "esh" if top_level => {
                let state = match kept.get(&lower) {
                    Some(true) => "loaded",
                    Some(false) => "disabled by activation",
                    None => "not in the profile",
                };
                let classified = catalog.classify_path(game, &lower);
                if state == "loaded" {
                    scan.classify(classified, format!("{relative} ({state})"));
                } else {
                    scan.classify_unloaded(classified, format!("{relative} ({state})"), game);
                    scan.notes.push(format!("{relative}: {state}"));
                }
            }
            "bsa" | "ba2" if top_level => {
                let key = crate::plugin_activation::archive_identity(&path.to_string_lossy());
                let classified = catalog.classify_path(game, &lower);
                let Some(&order) = paired_position.get(key.as_str()) else {
                    scan.classify_unloaded(classified, relative.clone(), game);
                    let replaced = paired_position.keys().any(|opened| opened.rsplit(['/', '\\']).next() == Some(lower.as_str()));
                    scan.notes.push(if replaced {
                        format!("{relative}: a higher root's archive of the same name replaces it, so it does not open")
                    } else {
                        format!("{relative}: no enabled plugin pairs with it, so it does not open")
                    });
                    continue;
                };
                scan.classify(classified, relative.clone());
                scan_archive(&path, &relative, position, order, scan, sources);
            }
            "ini" if top_level && lower.rsplit_once('.').is_some_and(|(stem, _)| plugin_stems.contains(stem)) => {
                // A plugin-named INI sets game INI values (LMC-SET-001): each key is its own item.
                match std::fs::read(&path) {
                    Ok(bytes) => {
                        for key in ini_keys(&String::from_utf8_lossy(&bytes)) {
                            let classified = catalog.classify_ini_key(game, &key);
                            scan.classify_in_root(root.disabled, classified, format!("{relative} [{key}]"), game);
                        }
                    }
                    Err(error) => scan.incomplete.add(format!("{relative}: cannot read plugin INI: {error}")),
                }
            }
            _ => {
                let classified = catalog.classify_path(game, &lower);
                // #7882 — a menu replacement (U1 movie, U3 document) the engine never reads counts as not loaded.
                let unread = match classified {
                    Classified::Mechanism(mechanism) if matches!(mechanism.id.as_str(), "U1" | "U3") && !root.disabled => {
                        menus.and_then(|menus| menus.unread(&lower))
                    }
                    _ => None,
                };
                if let Some(reason) = unread {
                    scan.classify_unloaded(classified, relative.clone(), game);
                    scan.notes.push(format!("{relative}: {reason}, so the replacement is never read"));
                    continue;
                }
                scan.classify_in_root(root.disabled, classified, relative.clone(), game);
                if !root.disabled && is_loose_asset_path(&relative) {
                    let from = sources.entry(asset_key(&relative)).or_default();
                    if !from.contains(&(position, None)) {
                        from.push((position, None));
                    }
                }
            }
        }
    }

    if !root.disabled && let Some(scripts) = scripts {
        let defined = |name: &str| scripts.resolve_pex(name).is_some();
        for (label, script) in scripts.root_scripts(&root.path) {
            match script {
                Ok(bytes) => scan_papyrus(game, &label, &bytes, Some(&defined), scan),
                Err(error) => scan.incomplete.add(format!("{label}: cannot read compiled script: {error}")),
            }
        }
    }

    // ObScript scripts of the root's loaded plugins: SCPT records and the scripts quests, dialogue and perks embed
    // (Oblivion, FO3, FNV).
    if matches!(game, "oblivion" | "fo3" | "fnv") {
        // LMC-REC-009 — read as the profile's game, as the fold reads it.
        use byroredux_plugin::esm::reader::GameKind;
        let kind = if game == "oblivion" { GameKind::Oblivion } else { GameKind::Fallout3NV };
        let options = byroredux_plugin::esm::records::ParseOptions { game: Some(kind), ..Default::default() };
        for (name, _) in root.profile_plugins.iter().filter(|(_, kept)| *kept) {
            let file = match byroredux_plugin::esm::PluginFile::open(name) {
                Ok(file) => file,
                Err(error) => {
                    scan.incomplete.add(format!("{name}: cannot read plugin for the script scan: {error}"));
                    continue;
                }
            };
            let index = match byroredux_plugin::esm::records::parse_esm_file(&file, None, options.clone()) {
                Ok(index) => index,
                Err(error) => {
                    scan.incomplete.add(format!("{name}: cannot parse plugin for the script scan: {error}"));
                    continue;
                }
            };
            let dialect = crate::cell_loader::references::obscript_dialect_for(index.game, index.character_rules);
            let found = obscript_sources(&index, name);
            for (label, script) in found {
                if script.source.is_none() && script.compiled.is_empty() {
                    continue;
                }
                scan.obscript_scripts += 1;
                // LMC-SCR-005 — the catalogued commands its source names.
                if let Some(source) = script.source.as_deref() {
                    for row in byroredux_scripting::extender_catalog::obscript_source_calls(game, source) {
                        scan.add_catalog_call(row, &label);
                    }
                }
                let report = match (script.source.as_deref(), dialect) {
                    (Some(source), _) => byroredux_scripting::compatibility::analyze_obscript_compatibility(&script.editor_id, source),
                    (None, Some(dialect)) => byroredux_scripting::compatibility::analyze_obscript_bytecode_compatibility(
                        &script.editor_id,
                        &script.compiled,
                        dialect,
                    ),
                    (None, None) => {
                        scan.incomplete.add(format!("{label}: no dialect for the compiled script"));
                        continue;
                    }
                };
                scan.add_report(game, &label, &report, &|call| byroredux_scripting::extender_catalog::obscript_row(game, &call.function));
            }
        }
    }
}

/// Every ObScript script a plugin's records carry, labelled by where it lives, in form-ID order: the `SCPT` records, then
/// the scripts records embed (#7602): a quest stage item's result script, an INFO's begin and end result scripts and a
/// perk entry point's script, which the engine runs like any other.
fn obscript_sources<'a>(
    index: &'a byroredux_plugin::esm::records::EsmIndex,
    name: &str,
) -> Vec<(String, &'a byroredux_plugin::esm::records::ScriptRecord)> {
    let mut found: Vec<(String, &byroredux_plugin::esm::records::ScriptRecord)> = Vec::new();
    let mut scpt: Vec<_> = index.scripts.values().collect();
    scpt.sort_by_key(|script| script.form_id);
    found.extend(scpt.into_iter().map(|script| (format!("{name} SCPT {}", script.editor_id), script)));
    let mut quests: Vec<_> = index.quests.values().collect();
    quests.sort_by_key(|quest| quest.form_id);
    for quest in quests {
        for stage in &quest.stages {
            for (item, entry) in stage.log_entries.iter().enumerate() {
                if let Some(script) = entry.result_script.as_deref() {
                    found.push((format!("{name} QUST {} stage {} item {item}", quest.editor_id, stage.index), script));
                }
            }
        }
    }
    let mut topics: Vec<_> = index.dialogues.values().collect();
    topics.sort_by_key(|topic| topic.form_id);
    for topic in topics {
        for info in &topic.infos {
            for (slot, script) in [("begin", &info.result_script_begin), ("end", &info.result_script_end)] {
                if let Some(script) = script.as_deref() {
                    found.push((format!("{name} INFO {:08X} (topic {}) {slot}", info.form_id, topic.editor_id), script));
                }
            }
        }
    }
    let mut perks: Vec<_> = index.perks.values().collect();
    perks.sort_by_key(|perk| perk.form_id);
    for perk in perks {
        for entry in &perk.entries {
            if let byroredux_plugin::esm::records::PerkEntryBody::EntryPoint { details, .. } = &entry.body
                && let Some(script) = details.script.as_deref()
            {
                found.push((format!("{name} PERK {} entry", perk.editor_id), script));
            }
        }
    }
    found
}

/// The runtime archive key, with slashes for the report.
fn asset_key(path: &str) -> String {
    byroredux_bsa::normalize_path(path).replace('\\', "/")
}

fn scan_archive(
    path: &Path,
    relative: &str,
    root_position: usize,
    order: usize,
    scan: &mut RootScan,
    sources: &mut BTreeMap<String, Sources>,
) {
    // The provider layer owns the archive readers (#5009): BSA/BA2 dispatch, entry extraction.
    let archive = match crate::asset_provider::Archive::open(&path.to_string_lossy()) {
        Ok(archive) => archive,
        Err(error) => {
            scan.incomplete.add(format!("{relative}: cannot be read: {error}"));
            return;
        }
    };
    let name = relative.to_lowercase();
    for entry in archive.all_paths() {
        let file = asset_key(entry);
        sources.entry(file).or_default().push((root_position, Some((name.clone(), order))));
    }
}

fn scan_papyrus(game: &str, label: &str, bytes: &[u8], script_defined: ScriptDefined, scan: &mut RootScan) {
    scan.papyrus_scripts += 1;
    match byroredux_pex::parse(bytes) {
        Ok(pex) => {
            let own = |script: &str| {
                pex.objects.iter().find(|object| object.name.eq_ignore_ascii_case(script)).map(|object| object.parent_class_name.clone())
            };
            let report = byroredux_scripting::compatibility::analyze_pex_compatibility(&pex);
            scan.add_report(game, label, &report, &|call| byroredux_scripting::extender_catalog::resolve_pex_call(game, call, &own));
            // LMC-SCR-005 — every call resolved against the extender catalog, through the receiver's declared type.
            let calls = byroredux_scripting::extender_catalog::pex_catalog_calls(game, &pex);
            for row in calls.rows {
                scan.add_catalog_call(row, label);
            }
            scan.unresolved_receivers += calls.unresolved_receivers;
            if let Some(defined) = script_defined {
                scan.add_unknown_static_calls(game, label, pex.call_sites().calls, &own, defined);
            }
        }
        Err(error) => scan.unclassified.push(format!("{label}: not a readable compiled script: {error}")),
    }
}

#[derive(Default)]
struct GameDirScan {
    items: Vec<(String, String)>,
    incomplete: Tally,
}

/// Resolve a relative Data path (including "." from a bare --esm) before taking its parent.
fn game_dir_for(data: &Path) -> anyhow::Result<PathBuf> {
    let data = std::path::absolute(data)?;
    Ok(data.parent().context("Data directory has no parent")?.to_path_buf())
}

/// Files beside the game's executable named by the catalog, as `(relative path, mechanism id)`.
fn scan_game_dir(roots: &[ModRoot], game: &str, catalog: &ModCatalog) -> GameDirScan {
    let mut scan = GameDirScan::default();
    let Some(data) = roots.iter().find(|root| root.unmanaged) else {
        scan.incomplete.add("no unmanaged Data root to locate the game directory".to_owned());
        return scan;
    };
    let game_dir = match game_dir_for(&data.path) {
        Ok(path) => path,
        Err(error) => {
            scan.incomplete.add(format!("{}: cannot locate game directory: {error}", data.path.display()));
            return scan;
        }
    };
    let skip_data = |path: &Path| {
        path.parent() == Some(game_dir.as_path())
            && path.file_name().is_some_and(|name| name.eq_ignore_ascii_case("data"))
    };
    for (file, _) in walk(&game_dir, skip_data, &mut scan.incomplete) {
        if let Classified::Mechanism(mechanism) = catalog.classify_game_dir(game, &file) {
            scan.items.push((file, mechanism.id.clone()));
        }
    }
    scan
}

/// Every asset path more than one source ships, with the one that wins (LMC-AST-010: the later root's loose file over
/// an earlier root's, any loose file over any archive, a later archive over an earlier one) and the ones it shadows.
fn conflict_lines(sources: &BTreeMap<String, Sources>, roots: &[ModRoot]) -> Vec<String> {
    let label = |(root, archive): &(usize, Option<(String, usize)>)| match archive {
        None => format!("{} (loose)", roots[*root].label()),
        Some((name, _)) => format!("{} ({name})", roots[*root].label()),
    };
    sources
        .iter()
        .filter(|(_, from)| from.len() > 1)
        .map(|(path, from)| {
            let winner = from
                .iter()
                .max_by_key(|(root, archive)| match archive {
                    None => (1, *root, 0),
                    Some((_, order)) => (0, 0, *order),
                })
                .expect("more than one source");
            let losers: Vec<String> = from.iter().filter(|source| *source != winner).map(&label).collect();
            format!("{path}: {} over {}", label(winner), losers.join(", "))
        })
        .collect()
}

fn disposition_of<'a>(catalog: &'a ModCatalog, game: &str, id: &str) -> (&'a str, &'a str) {
    catalog.get(id).map_or(("D?", "?"), |m| (m.disposition_for(game), m.name.as_str()))
}

/// [`disposition_of`] for the printed report, where an unmeasured D1 says so (#7632).
fn label_of<'a>(catalog: &'a ModCatalog, game: &str, id: &str) -> (&'a str, &'a str) {
    catalog.get(id).map_or(("D?", "?"), |m| (m.disposition_label(game), m.name.as_str()))
}

fn unmeasured(catalog: &ModCatalog, game: &str, id: &str) -> bool {
    catalog.get(id).is_some_and(|m| m.unmeasured_for(game))
}

fn report_lines(
    game: &str,
    catalog: &ModCatalog,
    scans: &[RootScan],
    game_dir: &GameDirScan,
    conflicts: &[String],
) -> Vec<String> {
    let mut lines = vec![format!("preflight: {game}, mechanism catalog v{}", catalog.version)];
    let mut coverage: BTreeMap<String, usize> = BTreeMap::new();
    let mut unclassified = 0;
    for scan in scans {
        let state = if scan.disabled { ", disabled" } else { "" };
        lines.push(format!("root {}{state}: {} file(s)", scan.label, scan.files));
        for (id, tally) in &scan.mechanisms {
            let (disposition, name) = label_of(catalog, game, id);
            *coverage.entry(disposition.to_owned()).or_default() += tally.count;
            lines.push(format!("  {id} {disposition} {name}: {} — {}", tally.count, tally.examples.join(", ")));
        }
        for (id, tally) in &scan.not_loaded {
            let (_, name) = label_of(catalog, game, id);
            *coverage.entry("not loaded".to_owned()).or_default() += tally.count;
            lines.push(format!("  {id} not loaded {name}: {} — {}", tally.count, tally.examples.join(", ")));
        }
        if scan.papyrus_scripts + scan.obscript_scripts > 0 {
            lines.push(format!(
                "  scripts: {} Papyrus, {} ObScript; {} call(s) to base-game functions the engine adapts; extender calls:",
                scan.papyrus_scripts, scan.obscript_scripts, scan.base_game_calls
            ));
        }
        for ((id, family, _, compatibility), tally) in &scan.calls {
            let (disposition, _) = label_of(catalog, game, id);
            *coverage.entry(disposition.to_owned()).or_default() += tally.occurrences;
            lines.push(format!(
                "    {id} {disposition} {family} {} ({compatibility}): {} call(s) in {} script(s)",
                tally.spelling,
                tally.occurrences,
                tally.scripts.len()
            ));
        }
        lines.extend(catalog_lines(scan));
        if scan.not_game_data > 0 {
            lines.push(format!("  not game data (documentation, installer files): {}", scan.not_game_data));
        }
        unclassified += scan.unclassified.len();
        if !scan.unclassified.is_empty() {
            lines.push(format!("  UNCLASSIFIED: {}", scan.unclassified.len()));
            lines.extend(scan.unclassified.iter().take(EXAMPLES * 4).map(|item| format!("    {item}")));
        }
        lines.extend(scan.notes.iter().map(|note| format!("  note: {note}")));
        lines.extend(scan.incomplete.examples.iter().map(|note| format!("  scan incomplete: {note}")));
    }
    if !game_dir.items.is_empty() || game_dir.incomplete.count > 0 {
        lines.push("game directory:".to_owned());
        for (file, id) in &game_dir.items {
            let (disposition, name) = label_of(catalog, game, id);
            *coverage.entry(disposition.to_owned()).or_default() += 1;
            lines.push(format!("  {file}: {id} {disposition} {name}"));
        }
        lines.extend(game_dir.incomplete.examples.iter().map(|note| format!("  scan incomplete: {note}")));
    }
    let explained = explained_mechanisms(game, catalog, scans, &game_dir.items);
    if !explained.is_empty() {
        lines.push("why these are not D1 (LMC-CLS-004):".to_owned());
        for (id, disposition, name, reason) in &explained {
            lines.push(format!("  {id} {disposition} {name}: {}", if reason.is_empty() { "the catalog gives no reason" } else { reason }));
        }
    }
    lines.push(format!("asset paths more than one source ships: {}", conflicts.len()));
    lines.extend(conflicts.iter().take(EXAMPLES * 2).map(|line| format!("  {line}")));
    let summary: Vec<String> = coverage.iter().map(|(d, n)| format!("{d} {n}")).collect();
    lines.push(format!("coverage: {}; unclassified {unclassified}", summary.join(", ")));
    let incomplete = incomplete_count(scans, game_dir);
    let scripts_scanned = scans.iter().any(|scan| scan.papyrus_scripts + scan.obscript_scripts > 0);
    lines.push(if incomplete > 0 {
        format!("preflight: scan incomplete ({incomplete} coverage gap(s), {unclassified} unclassified item(s)); see scan notes")
    } else if unclassified == 0 && scripts_scanned {
        "preflight: every item the scan can see is classified (extender calls it cannot see are named in the notes)".to_owned()
    } else if unclassified == 0 {
        "preflight: every item is classified".to_owned()
    } else {
        format!("preflight: {unclassified} unclassified item(s) — the catalog has no entry for them (§7.3 rule 2)")
    });
    lines
}

fn incomplete_count(scans: &[RootScan], game_dir: &GameDirScan) -> usize {
    game_dir.incomplete.count + scans.iter().map(|scan| scan.incomplete.count).sum::<usize>()
}

/// LMC-SCR-005 — a root's catalogued calls per family: how many functions it calls, how many the engine serves, and
/// the unserved ones with the version that introduced them.
fn catalog_lines(scan: &RootScan) -> Vec<String> {
    let families = scan.catalog_families();
    let mut lines = Vec::new();
    if !families.is_empty() || scan.unresolved_receivers > 0 {
        lines.push(format!(
            "  extender catalog (LMC-SCR-005): {} method call(s) on receivers of a type no table names",
            scan.unresolved_receivers
        ));
    }
    for (family, tallies) in families {
        let served = tallies.iter().filter(|t| t.served).count();
        let unserved: Vec<String> = tallies
            .iter()
            .filter(|t| !t.served)
            .take(EXAMPLES * 2)
            .map(|t| format!("{} ({})", qualified(t.row), t.row.introduced))
            .collect();
        lines.push(format!(
            "    {family}: {} function(s) called, {served} served, {} not{}",
            tallies.len(),
            tallies.len() - served,
            if unserved.is_empty() { String::new() } else { format!(" — {}", unserved.join(", ")) }
        ));
        lines.push(probe_line(&probe_answer(family, &tallies)));
    }
    lines
}

/// LMC-SCR-010 — what `family`'s version probes answer a root that calls `tallies`.
fn probe_answer(family: &str, tallies: &[&CatalogTally]) -> byroredux_scripting::extender_catalog::ProbeAnswer {
    byroredux_scripting::extender_catalog::probe_answer(family, tallies.iter().map(|t| t.row), &|row| {
        tallies.iter().any(|t| std::ptr::eq(t.row, row) && t.served)
    })
}

/// The answer's level as a version, `absent` when there is none.
fn probe_level(answer: &byroredux_scripting::extender_catalog::ProbeAnswer) -> String {
    match &answer.level {
        Some(level) => level.iter().map(u32::to_string).collect::<Vec<_>>().join("."),
        None => "absent".to_owned(),
    }
}

/// LMC-SCR-010 — the probe answer and the calls that capped it.
fn probe_line(answer: &byroredux_scripting::extender_catalog::ProbeAnswer) -> String {
    let level = match answer.level {
        Some(_) => format!("{} (release {})", probe_level(answer), answer.release),
        None => probe_level(answer),
    };
    let capped: Vec<String> =
        answer.capped_by.iter().take(EXAMPLES * 2).map(|row| format!("{} ({})", qualified(row), row.introduced)).collect();
    if capped.is_empty() {
        format!("      probes answer {level}")
    } else {
        format!("      probes answer {level}, capped by {}", capped.join(", "))
    }
}

/// A catalog row as a script writes it.
fn qualified(row: &byroredux_scripting::extender_catalog::CatalogRow) -> String {
    match &row.script {
        Some(script) => format!("{script}.{}", row.function),
        None => row.function.clone(),
    }
}

/// Every mechanism the report names with a disposition other than D1, once, as `(id, disposition, name, reason)`: the
/// mechanisms of the roots' files, the extender calls filed under them, the files beside the executable, and the items
/// that will not load stay out (they are D1 mechanisms). The reason is the catalog's own (#7606).
fn explained_mechanisms<'a>(
    game: &str,
    catalog: &'a ModCatalog,
    scans: &[RootScan],
    game_dir: &[(String, String)],
) -> Vec<(&'a str, &'a str, &'a str, &'a str)> {
    let ids: BTreeSet<&str> = scans
        .iter()
        .flat_map(|scan| scan.mechanisms.keys().map(String::as_str).chain(scan.calls.keys().map(|(id, ..)| id.as_str())))
        .chain(game_dir.iter().map(|(_, id)| id.as_str()))
        .collect();
    ids.into_iter()
        .filter_map(|id| catalog.get(id))
        .filter(|mechanism| mechanism.disposition_for(game) != "D1")
        .map(|mechanism| (mechanism.id.as_str(), mechanism.disposition_for(game), mechanism.name.as_str(), mechanism.reason.as_str()))
        .collect()
}

fn report_json(
    game: &str,
    catalog: &ModCatalog,
    scans: &[RootScan],
    game_dir: &GameDirScan,
    conflicts: &[String],
) -> serde_json::Value {
    let roots: Vec<serde_json::Value> = scans
        .iter()
        .map(|scan| {
            let mechanisms: serde_json::Map<String, serde_json::Value> = scan
                .mechanisms
                .iter()
                .map(|(id, tally)| {
                    let (disposition, _) = disposition_of(catalog, game, id);
                    let value = serde_json::json!({
                        "disposition": disposition, "unmeasured": unmeasured(catalog, game, id),
                        "count": tally.count, "examples": tally.examples,
                    });
                    (id.clone(), value)
                })
                .collect();
            let not_loaded: serde_json::Map<String, serde_json::Value> = scan
                .not_loaded
                .iter()
                .map(|(id, tally)| (id.clone(), serde_json::json!({"count": tally.count, "examples": tally.examples})))
                .collect();
            let calls: Vec<serde_json::Value> = scan
                .calls
                .iter()
                .map(|((id, family, _, compatibility), tally)| {
                    serde_json::json!({
                        "mechanism": id, "disposition": disposition_of(catalog, game, id).0,
                        "unmeasured": unmeasured(catalog, game, id), "family": family,
                        "function": tally.spelling, "compatibility": compatibility, "occurrences": tally.occurrences,
                        "scripts": tally.scripts.len(),
                    })
                })
                .collect();
            let catalog_calls: Vec<serde_json::Value> = scan
                .catalog_calls
                .iter()
                .map(|(key, t)| {
                    // A catalog row without an agreeing mechanism has no disposition to grant a D5 exception.
                    let disposition = scan.catalog_mechanisms.get(key).and_then(|mechanisms| {
                        let mut dispositions = mechanisms.iter().map(|id| disposition_of(catalog, game, id).0);
                        let first = dispositions.next()?;
                        dispositions.all(|disposition| disposition == first).then_some(first)
                    });
                    serde_json::json!({
                        "family": t.row.family, "function": qualified(t.row), "introduced": t.row.introduced,
                        "introduced_source": t.row.introduced_source, "served": t.served,
                        "disposition": disposition,
                        "occurrences": t.occurrences, "scripts": t.scripts.len(),
                    })
                })
                .collect();
            // LMC-SCR-010 — the version probes' answer per family, and the calls that capped it.
            let probe_answers: serde_json::Map<String, serde_json::Value> = scan
                .catalog_families()
                .into_iter()
                .map(|(family, tallies)| {
                    let answer = probe_answer(family, &tallies);
                    let capped: Vec<String> = answer.capped_by.iter().map(|row| qualified(row)).collect();
                    let value = serde_json::json!({
                        "level": answer.level.as_ref().map(|_| probe_level(&answer)), "release": answer.release,
                        "capped_by": capped,
                    });
                    (family.to_owned(), value)
                })
                .collect();
            serde_json::json!({
                "catalog_calls": catalog_calls, "unresolved_receivers": scan.unresolved_receivers,
                "probe_answers": probe_answers,
                "root": scan.label, "unmanaged": scan.unmanaged, "disabled": scan.disabled, "files": scan.files,
                "mechanisms": mechanisms, "not_loaded": not_loaded, "calls": calls, "papyrus_scripts": scan.papyrus_scripts,
                "obscript_scripts": scan.obscript_scripts, "base_game_calls": scan.base_game_calls,
                "not_game_data": scan.not_game_data,
                "unclassified": scan.unclassified, "notes": scan.notes,
                "incomplete_count": scan.incomplete.count, "incomplete_notes": scan.incomplete.examples,
            })
        })
        .collect();
    let game_dir_items: Vec<serde_json::Value> = game_dir.items
        .iter()
        .map(|(file, id)| {
            serde_json::json!({
                "file": file, "mechanism": id, "disposition": disposition_of(catalog, game, id).0,
                "unmeasured": unmeasured(catalog, game, id),
            })
        })
        .collect();
    let explained: serde_json::Map<String, serde_json::Value> = explained_mechanisms(game, catalog, scans, &game_dir.items)
        .into_iter()
        .map(|(id, disposition, name, reason)| (id.to_owned(), serde_json::json!({"disposition": disposition, "name": name, "reason": reason})))
        .collect();
    serde_json::json!({
        "explained": explained,
        "game": game, "catalog_version": catalog.version, "roots": roots, "game_dir": game_dir_items,
        "incomplete_count": incomplete_count(scans, game_dir), "game_dir_incomplete_count": game_dir.incomplete.count,
        "game_dir_incomplete_notes": game_dir.incomplete.examples,
        "asset_conflicts": conflicts.len(), "asset_conflict_examples": conflicts.iter().take(50).collect::<Vec<_>>(),
        "unclassified": scans.iter().map(|scan| scan.unclassified.len()).sum::<usize>(),
    })
}

#[cfg(test)]
#[path = "preflight_tests.rs"]
mod tests;
