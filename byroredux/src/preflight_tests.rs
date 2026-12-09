use super::*;

#[test]
fn the_catalog_game_comes_from_the_header_and_the_base_master() {
    assert_eq!(catalog_game(GameKind::Fallout3NV, Path::new("/d/FalloutNV.esm")), Some("fnv"));
    assert_eq!(catalog_game(GameKind::Fallout3NV, Path::new("/d/Fallout3.esm")), Some("fo3"));
    assert_eq!(catalog_game(GameKind::Skyrim, Path::new("/d/Skyrim.esm")), Some("skyrim"));
    assert_eq!(catalog_game(GameKind::Fallout76, Path::new("/d/SeventySix.esm")), None);
}

fn root(identity: &str, unmanaged: bool) -> ModRoot {
    ModRoot {
        identity: identity.to_owned(),
        path: PathBuf::from(format!("/mods/{identity}")),
        unmanaged,
        plugins: Vec::new(),
        archives: Vec::new(),
        profile_plugins: Vec::new(),
        disabled: false,
    }
}

/// LMC-AST-010: a later root's loose file wins over an earlier root's, any loose file over any archive, and a later
/// archive over an earlier one.
#[test]
fn an_asset_conflict_names_the_source_that_wins() {
    let roots = vec![root("unmanaged", true), root("moda", false), root("modb", false)];
    let mut sources: BTreeMap<String, Sources> = BTreeMap::new();
    sources.insert("textures/a.dds".into(), vec![(1, None), (2, None)]);
    sources.insert("textures/b.dds".into(), vec![(2, Some(("modb.bsa".into(), 1))), (1, None)]);
    sources.insert("textures/c.dds".into(), vec![(2, Some(("modb.bsa".into(), 1))), (1, Some(("moda.bsa".into(), 0)))]);
    sources.insert("textures/d.dds".into(), vec![(1, None)]);
    let lines = conflict_lines(&sources, &roots);
    assert_eq!(
        lines,
        vec![
            "textures/a.dds: modb (loose) over moda (loose)",
            "textures/b.dds: moda (loose) over modb (modb.bsa)",
            "textures/c.dds: modb (modb.bsa) over moda (moda.bsa)",
        ]
    );
}

/// #7622 — a disabled root leaves the session: none of its files is counted as working or wins a conflict. What the
/// catalog would run when loaded is counted as not loaded.
#[test]
fn a_disabled_roots_files_are_not_loaded() {
    let tmp = tempfile::tempdir().unwrap();
    let mut modded = root("mod", false);
    modded.path = tmp.path().to_path_buf();
    modded.plugins = vec!["MyMod.esp".into()];
    for (path, bytes) in [("textures/clutter/apple.dds", &b""[..]), ("MyMod.ini", b"[General]\nsFoo=1\n")] {
        let path = modded.path.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    let scan = |disabled: bool| {
        let mut this = modded.clone();
        this.disabled = disabled;
        let (mut scan, mut sources) = (RootScan::default(), BTreeMap::new());
        scan_root(&this, 0, "fnv", ModCatalog::embedded(), &HashMap::new(), None, None, &mut scan, &mut sources);
        (scan, sources.len())
    };
    let d1 = |scan: &RootScan| -> Vec<String> {
        let catalog = ModCatalog::embedded();
        scan.mechanisms.keys().filter(|id| catalog.get(id).is_some_and(|m| m.disposition_for("fnv") == "D1")).cloned().collect()
    };

    let (enabled, enabled_sources) = scan(false);
    let (disabled, disabled_sources) = scan(true);
    assert!(!d1(&enabled).is_empty() && enabled.not_loaded.is_empty(), "{:?}", enabled.mechanisms.keys());
    assert_eq!((enabled_sources, disabled_sources), (1, 0));
    assert!(d1(&disabled).is_empty(), "{:?}", disabled.mechanisms.keys());
    assert_eq!(disabled.not_loaded.keys().cloned().collect::<Vec<_>>(), d1(&enabled));
}

/// A generated New Vegas mod root: every file is classified by the catalog, an unknown DLL and an unknown INI key are
/// unclassified, documentation is set apart, and nothing is loaded.
#[test]
fn a_mod_root_is_classified_file_by_file() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("mymod");
    for (path, bytes) in [
        ("MyMod.esp", &b"not parsed in this test"[..]),
        ("Inactive.esp", b""),
        ("textures/clutter/apple.dds", b""),
        ("meshes/clutter/apple.nif", b""),
        ("NVSE/Plugins/nvac.dll", b""),
        ("NVSE/Plugins/mystery.dll", b""),
        ("NVSE/Plugins/mymod.ini", b""),
        ("Readme.txt", b""),
        ("bodyslide/project.osp", b""),
    ] {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    let mut mymod = root("mymod", false);
    mymod.path = dir.clone();
    mymod.plugins = vec!["Inactive.esp".into(), "MyMod.esp".into()];
    mymod.profile_plugins = vec![(dir.join("MyMod.esp").to_string_lossy().into_owned(), false)];

    let mut scan = RootScan::default();
    let mut sources = BTreeMap::new();
    scan_root(&mymod, 1, "fnv", ModCatalog::embedded(), &HashMap::new(), None, None, &mut scan, &mut sources);

    let counts: BTreeMap<&str, usize> = scan.mechanisms.iter().map(|(id, t)| (id.as_str(), t.count)).collect();
    assert_eq!(counts, BTreeMap::from([("A5", 1), ("A6", 1), ("N2", 1), ("T8", 1)]));
    // #7603 — the plugin activation disabled and the one outside the profile will not load: not counted as working.
    assert_eq!(scan.not_loaded["R1"].count, 2);
    assert_eq!(scan.unclassified, vec!["NVSE/Plugins/mystery.dll", "bodyslide/project.osp"]);
    assert_eq!(scan.not_game_data, 1);
    assert!(scan.notes.contains(&"Inactive.esp: not in the profile".to_owned()), "{:?}", scan.notes);
    assert!(scan.notes.contains(&"MyMod.esp: disabled by activation".to_owned()), "{:?}", scan.notes);
    // The loose assets are the conflict section's sources; DLLs and INIs are not assets.
    assert_eq!(sources.keys().collect::<Vec<_>>(), vec!["meshes/clutter/apple.nif", "textures/clutter/apple.dds"]);
}

#[test]
fn loose_conflicts_include_unclassified_assets_and_exclude_inactive_roots() {
    let tmp = tempfile::tempdir().unwrap();
    let mut roots = [root("low", false), root("high", false), root("disabled", false)];
    roots[2].disabled = true;
    let catalog = ModCatalog::embedded();
    let mut sources = BTreeMap::new();
    for (position, root) in roots.iter_mut().enumerate() {
        root.path = tmp.path().join(root.label());
        for relative in ["Materials/Shared.BGSM", "Meshes/Shared.tri", "mod-notes/Shared.bgsm"] {
            let path = root.path.join(relative);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"").unwrap();
        }
        let mut scan = RootScan::default();
        scan_root(root, position, "fo4", catalog, &HashMap::new(), None, None, &mut scan, &mut sources);
        assert!(scan.unclassified.iter().any(|file| file == "Materials/Shared.BGSM"));
    }
    assert_eq!(
        conflict_lines(&sources, &roots),
        ["materials/shared.bgsm: high (loose) over low (loose)", "meshes/shared.tri: high (loose) over low (loose)"]
    );
}

#[test]
fn preflight_reports_unreadable_plugins_and_withholds_a_complete_verdict() {
    let tmp = tempfile::tempdir().unwrap();
    let mut root = root("mod", false);
    root.path = tmp.path().to_path_buf();
    root.profile_plugins = vec![(root.path.join("Missing.esp").to_string_lossy().into_owned(), true)];
    let catalog = ModCatalog::embedded();
    let mut scan = RootScan::default();
    scan_root(&root, 0, "fnv", catalog, &HashMap::new(), None, None, &mut scan, &mut BTreeMap::new());
    assert!(scan.unclassified.is_empty());
    let scans = &[scan];
    let game_dir = GameDirScan::default();
    let lines = report_lines("fnv", catalog, scans, &game_dir, &[]);
    assert!(lines.iter().any(|line| line.contains("Missing.esp: cannot read plugin for the script scan")));
    assert!(lines.last().unwrap().starts_with("preflight: scan incomplete"));
    let json = report_json("fnv", catalog, scans, &game_dir, &[]);
    assert_eq!(json["incomplete_count"], 1);
    assert_eq!(json["roots"][0]["incomplete_count"], 1);
}

#[test]
fn preflight_json_carries_the_conformance_runner_fields_even_for_an_empty_root() {
    let scan = RootScan {
        label: "empty".to_owned(),
        ..RootScan::default()
    };
    let report = report_json("fnv", ModCatalog::embedded(), &[scan], &GameDirScan::default(), &[]);
    let root = &report["roots"][0];
    let expected = serde_json::json!({
        "root": "empty",
        "disabled": false,
        "files": 0,
        "incomplete_count": 0,
        "incomplete_notes": [],
        "unclassified": [],
        "mechanisms": {},
        "not_loaded": {},
        "calls": [],
        "catalog_calls": [],
    });
    for (field, value) in expected.as_object().unwrap() {
        assert_eq!(root.get(field), Some(value), "conformance field {field}");
    }
}

#[cfg(unix)]
#[test]
fn preflight_cuts_directory_cycles_and_reports_dangling_links() {
    use std::os::unix::fs::symlink;
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("present.txt"), b"").unwrap();
    symlink(".", tmp.path().join("loop-a")).unwrap();
    symlink(".", tmp.path().join("loop-b")).unwrap();
    symlink("missing.pex", tmp.path().join("dangling.pex")).unwrap();
    let mut incomplete = Tally::default();
    let entries = walk(tmp.path(), |_| false, &mut incomplete);
    assert_eq!(entries, [("present.txt".into(), tmp.path().join("present.txt"))]);
    assert_eq!(incomplete.count, 3);
    assert!(incomplete.examples.iter().any(|note| note.contains("dangling.pex:")));
    assert_eq!(incomplete.examples.iter().filter(|note| note.contains("points back to an ancestor")).count(), 2);
}

#[test]
fn game_directory_finds_fose_and_skyrim_le_skse_beside_data() {
    let tmp = tempfile::tempdir().unwrap();
    let mut data = root("unmanaged", true);
    data.path = tmp.path().join("Data");
    std::fs::create_dir(&data.path).unwrap();
    std::fs::write(data.path.join("skse_loader.exe"), b"").unwrap();
    assert_eq!(game_dir_for(Path::new(".")).unwrap(), std::env::current_dir().unwrap().parent().unwrap());
    let catalog = ModCatalog::embedded();
    for (game, binary) in [("fo3", "fose_1_7.dll"), ("skyrim", "skse_1_9_32.dll")] {
        let path = tmp.path().join(binary);
        std::fs::write(&path, b"").unwrap();
        let scan = scan_game_dir(std::slice::from_ref(&data), game, catalog);
        assert_eq!(scan.items, [(binary.to_owned(), "N1.binary".into())]);
        assert_eq!(scan.incomplete.count, 0);
        std::fs::remove_file(path).unwrap();
    }
}

/// #7590 — an archive opens by its path, not its file name: a lower root's archive that a higher root's of the same
/// name replaces says so, and one nothing pairs with keeps the plain note.
#[test]
fn a_replaced_archive_is_told_apart_from_an_unpaired_one() {
    let tmp = tempfile::tempdir().unwrap();
    let (low, high) = (tmp.path().join("low"), tmp.path().join("high"));
    for path in [low.join("Foo.bsa"), low.join("Stray.bsa"), high.join("foo.BSA")] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"").unwrap();
    }
    let mut root_low = root("low", false);
    root_low.path = low.clone();
    let opened = high.join("foo.BSA").to_string_lossy().to_lowercase();
    let paired_position = HashMap::from([(opened.as_str(), 0)]);

    let mut scan = RootScan::default();
    scan_root(&root_low, 1, "fnv", ModCatalog::embedded(), &paired_position, None, None, &mut scan, &mut BTreeMap::new());
    // #7603 — neither archive opens, so neither counts as a working A2.
    assert!(!scan.mechanisms.contains_key("A2"), "{:?}", scan.mechanisms.keys().collect::<Vec<_>>());
    assert_eq!(scan.not_loaded["A2"].count, 2);
    let mut notes = scan.notes.clone();
    notes.sort();
    assert_eq!(
        notes,
        [
            "Foo.bsa: a higher root's archive of the same name replaces it, so it does not open",
            "Stray.bsa: no enabled plugin pairs with it, so it does not open",
        ]
    );
}

/// LMC-SCR-005 — a root's catalogued calls are reported per family: how many functions, how many the engine serves,
/// and the unserved ones with the version that introduced them; method calls on types no table names are counted.
#[test]
fn catalogued_calls_are_reported_per_family_with_their_versions() {
    let rows = byroredux_scripting::extender_catalog::rows();
    let find = |script: &str, function: &str| {
        rows.iter().find(|row| row.family == "skse64" && row.script.as_deref() == Some(script) && row.function == function).unwrap()
    };
    let mut scan = RootScan::default();
    let invoke = find("UI", "InvokeString");
    scan.add_catalog_call(invoke, "a.pex");
    scan.add_catalog_call(invoke, "b.pex");
    scan.add_catalog_call(find("UI", "IsMenuOpen"), "a.pex");
    scan.unresolved_receivers = 2;
    let lines = catalog_lines(&scan);
    assert_eq!(lines[0], "  extender catalog (LMC-SCR-005): 2 method call(s) on receivers of a type no table names");
    assert_eq!(lines[1], "    skse64: 2 function(s) called, 1 served, 1 not — UI.InvokeString (1.1.0)");
    // LMC-SCR-010: InvokeString is from SKSE64's first release, so the probes answer absent.
    assert_eq!(lines[2], "      probes answer absent, capped by UI.InvokeString (1.1.0)");
    let tally = scan.catalog_calls.values().find(|t| t.row.function == "InvokeString").unwrap();
    assert_eq!((tally.occurrences, tally.scripts.len()), (2, 2));
}

/// A Skyrim script whose only call is a static extender function.
fn probe_pex(script: &str, provider: &str, function: &str) -> Vec<u8> {
    use byroredux_pex::OpCode;

    fn shorts(out: &mut Vec<u8>, values: &[u16]) {
        for value in values {
            out.extend_from_slice(&value.to_be_bytes());
        }
    }
    fn string(out: &mut Vec<u8>, value: &str) {
        shorts(out, &[value.len() as u16]);
        out.extend_from_slice(value.as_bytes());
    }

    let strings = [script, "ObjectReference", "", "None", "OnLoad", provider, function, "::nonevar"];
    let mut out = 0xDEC0_57FA_u32.to_le_bytes().to_vec();
    out.extend([3, 2]); // PEX version
    shorts(&mut out, &[0]); // game id
    out.extend(0i64.to_be_bytes());
    for value in [script, "byroredux", ""] {
        string(&mut out, value);
    }
    shorts(&mut out, &[strings.len() as u16]);
    for value in strings {
        string(&mut out, value);
    }
    out.push(0); // no debug data
    shorts(&mut out, &[0, 1, 0]); // no user flags, one object named by string 0
    out.extend(0u32.to_be_bytes()); // unused object size
    shorts(&mut out, &[1, 2]); // parent and doc string indices
    out.extend(0u32.to_be_bytes()); // user flags
    shorts(&mut out, &[2, 0, 0, 1, 2, 1, 4, 3, 2]); // default state with one function, returning None
    out.extend(0u32.to_be_bytes());
    out.push(0); // function flags
    shorts(&mut out, &[0, 0, 2]); // parameters, locals, instructions
    out.push(OpCode::CallStatic as u8);
    for identifier in [5, 6, 7] {
        out.push(1);
        shorts(&mut out, &[identifier]);
    }
    out.push(3); // integer argument count
    out.extend(0u32.to_be_bytes());
    out.extend([OpCode::Return as u8, 0]);
    out
}

#[test]
fn preflight_and_vm_answer_from_the_same_winning_scripts_per_mod() {
    use crate::asset_provider::{build_script_provider, install_extender_probes, tests::write_ba2};
    use crate::cell_loader::load_order::{ActiveLoadOrder, LoadOrder};
    use byroredux_core::ecs::World;
    use byroredux_scripting::extender_catalog::probe_answer_for;

    let tmp = tempfile::tempdir().unwrap();
    let mut roots = [root("mixed", false), root("override", false), root("disabled", false)];
    roots[2].disabled = true;
    for root in &mut roots {
        root.path = tmp.path().join(&root.identity);
        std::fs::create_dir_all(root.path.join("Scripts")).unwrap();
    }
    let write = |root: &ModRoot, name: &str, provider, function| {
        std::fs::write(root.path.join(format!("Scripts/{name}.pex")), probe_pex(name, provider, function)).unwrap();
    };
    write(&roots[0], "LooseProbe", "SKSE", "GetVersion");
    write(&roots[0], "LocalShadow", "SKSE", "GetVersion");
    write(&roots[1], "OtherShadow", "SKSE", "GetVersion");
    write(&roots[2], "DisabledProbe", "UI", "InvokeString");
    let archive = roots[0].path.join("Mixed.ba2");
    let archived = probe_pex("ArchiveProbe", "UI", "InvokeString");
    let shadow = probe_pex("Shadow", "UI", "InvokeInt");
    write_ba2(&archive, &[
        (r"scripts\archiveprobe.pex", &archived, false),
        (r"scripts\localshadow.pex", &shadow, false),
        (r"scripts\othershadow.pex", &shadow, false),
    ]);

    let args = vec![
        "--loose-root".into(), roots[0].path.display().to_string(),
        "--loose-root".into(), roots[1].path.display().to_string(),
        "--scripts-bsa".into(), archive.display().to_string(),
    ];
    let provider = build_script_provider(&args);
    let archive_key = crate::plugin_activation::archive_identity(&archive.to_string_lossy());
    let paired = HashMap::from([(archive_key.as_str(), 0)]);
    let mut scans = Vec::new();
    let mut sources = BTreeMap::new();
    for (position, root) in roots.iter().enumerate() {
        let mut scan = RootScan::default();
        scan_root(root, position, "skyrim", ModCatalog::embedded(), &paired, Some(&provider), None, &mut scan, &mut sources);
        assert!(scan.unclassified.is_empty(), "{:?}", scan.unclassified);
        scans.push(scan);
    }
    assert_eq!(scans.iter().map(|scan| scan.papyrus_scripts).collect::<Vec<_>>(), [3, 1, 0]);
    assert!(scans[2].catalog_calls.is_empty());

    let mut world = World::new();
    world.insert_resource(ActiveLoadOrder(LoadOrder::all_regular(vec!["Skyrim.esm".into()]).into()));
    world.insert_resource(provider);
    install_extender_probes(&mut world);
    for (position, scripts) in [(0, &["LooseProbe", "ArchiveProbe", "LocalShadow"][..]), (1, &["OtherShadow"][..])] {
        let families = scans[position].catalog_families();
        let expected = probe_answer("skse64", &families["skse64"]);
        assert_eq!(expected.level.is_none(), position == 0);
        for script in scripts {
            let actual = probe_answer_for(&world, "skse64", script);
            assert_eq!(actual.level, expected.level, "{script}");
            assert_eq!(actual.release, expected.release, "{script}");
            let capped_by = |answer: &byroredux_scripting::extender_catalog::ProbeAnswer| {
                answer.capped_by.iter().map(|row| row.function.clone()).collect::<Vec<_>>()
            };
            assert_eq!(capped_by(&actual), capped_by(&expected), "{script}");
        }
    }
}

fn extender_call(function: &str, target: byroredux_pex::CallTarget, receiver: Option<&str>) -> byroredux_pex::CallSite {
    byroredux_pex::CallSite {
        source_file: "Probe".into(),
        object: "Probe".into(),
        scope: byroredux_pex::CallScope::StateFunction { state: String::new(), function: "OnInit".into() },
        instruction_index: 0,
        source_line: None,
        target,
        function: function.into(),
        argument_count: 0,
        receiver_type: receiver.map(str::to_owned),
    }
}

/// #7600 — each extender call is filed by whether the engine serves it, not by the SDK adapter's disposition alone:
/// a catalogued `Mapped` command no VM runs is S4.uncovered, an `Unsupported` call the Papyrus VM serves is
/// S4.covered, a library call with no catalog row keeps S5 with the SDK's word in its label, and any other call with
/// no row is judged by the SDK alone.
#[test]
fn extender_calls_are_filed_by_what_the_engine_serves() {
    use byroredux_scripting::compatibility::{
        CompatibilityFinding, CompatibilityMatch, CompatibilityReport, ExtenderFamily,
    };
    use byroredux_scripting::extender_catalog::{self, CatalogRow};
    let matched = |family, disposition| CompatibilityMatch { family, disposition, service: None, guidance: "" };
    let finding = |call, family, disposition| CompatibilityFinding { call, compatibility: matched(family, disposition) };
    let static_call = |provider: &str, function: &str| extender_call(function, byroredux_pex::CallTarget::StaticType(provider.into()), None);
    let row_of = |family: &str, function: &str| -> &'static CatalogRow {
        extender_catalog::rows().iter().find(|row| row.family == family && row.function == function).unwrap()
    };

    let report = CompatibilityReport {
        findings: vec![
            // Mapped by the SDK, catalogued, and run by no VM.
            finding(static_call("xNVSE", "GetNVSEVersion"), ExtenderFamily::Xnvse, CompatibilityDisposition::Mapped),
            // Unsupported by the SDK, catalogued, and run by the Papyrus VM.
            finding(static_call("Form", "RegisterForMenu"), ExtenderFamily::Skse, CompatibilityDisposition::Unsupported),
            // Library calls the catalog has no rows for.
            finding(static_call("JValue", "solveStr"), ExtenderFamily::JContainers, CompatibilityDisposition::Mapped),
            finding(static_call("JValue", "evalLuaStr"), ExtenderFamily::JContainers, CompatibilityDisposition::Unsupported),
            // No row, no library: the SDK alone decides.
            finding(static_call("Other", "NativeThing"), ExtenderFamily::Skse, CompatibilityDisposition::Native),
            finding(static_call("Other", "MappedThing"), ExtenderFamily::Skse, CompatibilityDisposition::Mapped),
        ],
        ..CompatibilityReport::default()
    };
    let resolve = |call: &byroredux_pex::CallSite| match call.function.as_str() {
        "GetNVSEVersion" => Some(row_of("xnvse", "GetNVSEVersion")),
        "RegisterForMenu" => extender_catalog::rows()
            .iter()
            .find(|row| row.family == "skse64" && row.script.as_deref() == Some("Form") && row.function == "RegisterForMenu"),
        _ => None,
    };
    assert!(!extender_catalog::served_cached(row_of("xnvse", "GetNVSEVersion")), "no VM runs GetNVSEVersion");

    let mut scan = RootScan::default();
    scan.add_report("skyrim", "Probe", &report, &resolve);
    let filed: BTreeMap<&str, (&str, &str)> =
        scan.calls.keys().map(|(id, _, function, label)| (function.as_str(), (id.as_str(), label.as_str()))).collect();
    assert_eq!(filed["getnvseversion"], ("S4.uncovered", "not served; SDK Mapped"));
    assert_eq!(filed["registerformenu"], ("S4.covered", "served; SDK Unsupported"));
    assert_eq!(filed["solvestr"], ("S5", "not catalogued; SDK Mapped"));
    // No per-call measure exists for the library classes the VM serves: the SDK's word is shown, not trusted.
    assert_eq!(filed["evalluastr"], ("S5", "not catalogued; SDK Unsupported"));
    assert_eq!(filed["nativething"], ("S4.covered", "not catalogued; SDK Native"));
    assert_eq!(filed["mappedthing"], ("S4.uncovered", "not catalogued; SDK Mapped"));

    // #7625 — only a matching classification grants a D5 exception. A catalog-only sighting has no disposition.
    scan.add_catalog_call(row_of("xnvse", "GetNVSEVersion"), "Probe");
    scan.add_catalog_call(row_of("skse64", "SetName"), "Probe");
    let json = report_json("skyrim", ModCatalog::embedded(), &[scan], &GameDirScan::default(), &[]);
    let calls = json["roots"][0]["catalog_calls"].as_array().unwrap();
    let classified = calls.iter().find(|call| call["function"] == "GetNVSEVersion").unwrap();
    assert_eq!(classified["served"], false);
    assert_eq!(classified["disposition"], "D5");
    let catalog_only = calls.iter().find(|call| call["function"] == "Form.SetName").unwrap();
    assert_eq!(catalog_only["served"], false);
    assert!(catalog_only["disposition"].is_null());
}

/// #7601 — a static call to a script nothing explains is unclassified, once per `provider.function` per root: not one
/// the SDK covers, the catalog lists, the mod's own scripts define, or the game and the profile supply.
#[test]
fn a_static_call_to_a_script_nothing_supplies_is_unclassified() {
    use byroredux_pex::CallTarget;
    let call = |provider: &str, function: &str| extender_call(function, CallTarget::StaticType(provider.into()), Some(provider));
    let calls = vec![
        call("ConsoleUtil", "ExecuteCommand"),
        call("consoleutil", "executecommand"),
        call("ConsoleUtil", "PrintMessage"),
        call("Debug", "Notification"),
        call("OwnScript", "Helper"),
        call("LibraryShipped", "Thing"),
        call("Game", "GetPlayer"),
    ];
    let own = |script: &str| script.eq_ignore_ascii_case("OwnScript").then(String::new);
    let defined = |script: &str| matches!(script.to_lowercase().as_str(), "debug" | "libraryshipped");
    let mut scan = RootScan::default();
    scan.add_unknown_static_calls("skyrim", "Mod.pex", calls.clone(), &own, &defined);
    assert_eq!(scan.unclassified.len(), 2, "{:?}", scan.unclassified);
    assert!(scan.unclassified[0].contains("calls ConsoleUtil.ExecuteCommand"), "{:?}", scan.unclassified);
    assert!(scan.unclassified[1].contains("calls ConsoleUtil.PrintMessage"), "{:?}", scan.unclassified);
    scan.add_unknown_static_calls("skyrim", "Other.pex", calls, &own, &defined);
    assert_eq!(scan.unclassified.len(), 2, "a call already listed is not listed again");
}

/// #7602 — the ObScript scan walks the scripts records embed, not only `SCPT`: a quest stage item's result script, an
/// INFO's begin and end result scripts and a perk entry point's script, each labelled by its owner.
#[test]
fn the_obscript_scan_reaches_embedded_result_scripts() {
    use byroredux_plugin::esm::records::{
        DialRecord, EsmIndex, InfoRecord, PerkEntry, PerkEntryBody, PerkEntryDetails, PerkFunctionData, PerkRecord,
        QuestStage,
        QuestStageLogEntry, QustRecord, ScriptRecord,
    };
    use std::sync::Arc;
    let script = |source: &str| ScriptRecord { source: Some(source.to_owned()), ..ScriptRecord::default() };
    let mut index = EsmIndex::default();
    index.scripts.insert(1, ScriptRecord { form_id: 1, editor_id: "Plain".into(), ..script("Begin GameMode\nEnd") });
    index.quests.insert(
        2,
        QustRecord {
            form_id: 2,
            editor_id: "MyQuest".into(),
            stages: vec![QuestStage {
                index: 10,
                log_entries: vec![
                    QuestStageLogEntry::default(),
                    QuestStageLogEntry { result_script: Some(Arc::new(script("GetNVSEVersion"))), ..Default::default() },
                ],
                ..QuestStage::default()
            }],
            ..QustRecord::default()
        },
    );
    index.dialogues.insert(
        3,
        DialRecord {
            form_id: 3,
            editor_id: "MyTopic".into(),
            infos: vec![InfoRecord {
                form_id: 0x30,
                result_script_begin: Some(Arc::new(script("a"))),
                result_script_end: Some(Arc::new(script("b"))),
                ..InfoRecord::default()
            }],
            ..DialRecord::default()
        },
    );
    index.perks.insert(
        4,
        PerkRecord {
            form_id: 4,
            editor_id: "MyPerk".into(),
            entries: vec![PerkEntry {
                rank: 0,
                priority: 0,
                body: PerkEntryBody::EntryPoint {
                    entry_point_index: 0,
                    function: 0,
                    tab_count: 0,
                    param_type: 0,
                    function_data: PerkFunctionData::None,
                    formatter: Vec::new(),
                    extra_flags: Vec::new(),
                    details: PerkEntryDetails { script: Some(Box::new(script("c"))), ..PerkEntryDetails::default() },
                },
                condition_tabs: Vec::new(),
            }],
            ..PerkRecord::default()
        },
    );
    let labels: Vec<String> = obscript_sources(&index, "Mod.esp").into_iter().map(|(label, _)| label).collect();
    assert_eq!(
        labels,
        [
            "Mod.esp SCPT Plain",
            "Mod.esp QUST MyQuest stage 10 item 1",
            "Mod.esp INFO 00000030 (topic MyTopic) begin",
            "Mod.esp INFO 00000030 (topic MyTopic) end",
            "Mod.esp PERK MyPerk entry",
        ]
    );
}

/// #7603 — the redirection archive is the catalog's A4 (skipped with a note, D2), not a plugin-paired A2 that works, so
/// it stays a D2 item even though no plugin pairs with it; and the unloaded bucket takes only D1 items.
#[test]
fn the_redirection_archive_is_archive_invalidation_not_a_working_archive() {
    let catalog = ModCatalog::embedded();
    for game in ["oblivion", "fo3", "fnv"] {
        match catalog.classify_path(game, "ArchiveInvalidationInvalidated!.bsa") {
            Classified::Mechanism(mechanism) => assert_eq!((mechanism.id.as_str(), mechanism.disposition_for(game)), ("A4", "D2")),
            _ => panic!("{game}: the redirection archive is unclassified"),
        }
    }
    let mut scan = RootScan::default();
    scan.classify_unloaded(catalog.classify_path("fnv", "ArchiveInvalidationInvalidated!.bsa"), "x".into(), "fnv");
    scan.classify_unloaded(catalog.classify_path("fnv", "Mod.bsa"), "y".into(), "fnv");
    assert_eq!(scan.mechanisms["A4"].count, 1, "a D2 mechanism keeps its own disposition");
    assert_eq!(scan.not_loaded["A2"].count, 1);
}

/// #7604 — an archive the args name opens without pairing, so it is in the open set (ahead of the paired ones, as the
/// official list is), and an archive reached by two spellings is one: preflight no longer says a listed mod archive
/// "does not open", and a same-named archive in another root stays another.
#[test]
fn a_listed_archive_opens_and_is_not_reported_as_unpaired() {
    use crate::plugin_activation::{archive_identity, PairedArchives, PluginActivationReport};
    let tmp = tempfile::tempdir().unwrap();
    let (low, high) = (tmp.path().join("low"), tmp.path().join("high"));
    for path in [low.join("Listed.bsa"), low.join("Paired.bsa"), low.join("Idle.bsa"), high.join("Paired.bsa")] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"not an archive").unwrap();
    }
    let text = |path: std::path::PathBuf| path.to_string_lossy().into_owned();
    let report = PluginActivationReport {
        profile: Vec::new(),
        order: Vec::new(),
        lines: Vec::new(),
        paired: vec![PairedArchives { plugin: "Mod.esp".into(), archives: vec![text(high.join("Paired.bsa")), text(low.join("Listed.bsa"))] }],
        listed: vec![text(low.join("Listed.bsa")), text(low.join("../low/Listed.bsa"))],
        roots: Vec::new(),
    };
    let opened = opened_archives(&report);
    assert_eq!(opened, vec![archive_identity(&text(low.join("Listed.bsa"))), archive_identity(&text(high.join("Paired.bsa")))]);

    let position: HashMap<&str, usize> = opened.iter().enumerate().map(|(i, name)| (name.as_str(), i)).collect();
    let mut root_low = root("low", false);
    root_low.path = low.clone();
    let mut scan = RootScan::default();
    scan_root(&root_low, 1, "fnv", ModCatalog::embedded(), &position, None, None, &mut scan, &mut BTreeMap::new());
    let notes = scan.notes.join("\n");
    assert!(!notes.contains("Listed.bsa: no enabled plugin pairs"), "{notes}");
    assert!(scan.incomplete.examples.iter().any(|note| note.contains("Listed.bsa: cannot be read")));
    assert!(notes.contains("Paired.bsa: a higher root's archive of the same name replaces it"), "{notes}");
    assert!(notes.contains("Idle.bsa: no enabled plugin pairs with it"), "{notes}");
}

/// #7606 — the report says why a mechanism is not D1, in the catalog's own words: once per mechanism, in the text and
/// in the JSON, for roots' files, calls and game-directory files alike, and never for a D1 mechanism.
#[test]
fn the_report_says_why_a_mechanism_is_not_d1() {
    let catalog = ModCatalog::embedded();
    let mut scan = RootScan { label: "mod".into(), ..RootScan::default() };
    scan.mechanisms.entry("A4".into()).or_default().add("ArchiveInvalidationInvalidated!.bsa".into());
    scan.mechanisms.entry("R1".into()).or_default().add("Mod.esp".into());
    let game_dir = GameDirScan { items: vec![("xlive.dll".to_owned(), "A4".to_owned())], ..GameDirScan::default() };
    let lines = report_lines("fnv", catalog, std::slice::from_ref(&scan), &game_dir, &[]);
    let a4 = catalog.get("A4").unwrap();
    assert!(!a4.reason.is_empty());
    let heading = lines.iter().position(|line| line == "why these are not D1 (LMC-CLS-004):").expect("a heading");
    assert_eq!(lines[heading + 1], format!("  A4 D2 {}: {}", a4.name, a4.reason));
    assert!(lines[heading + 1..].iter().take_while(|line| line.starts_with("  ")).count() == 1, "A4 once, R1 not at all");
    let json = report_json("fnv", catalog, std::slice::from_ref(&scan), &game_dir, &[]);
    assert_eq!(json["explained"]["A4"]["reason"], a4.reason.as_str());
    assert_eq!(json["explained"]["A4"]["disposition"], "D2");
    assert!(json["explained"].get("R1").is_none());

    let quiet = RootScan { label: "mod".into(), ..RootScan::default() };
    let lines = report_lines("fnv", catalog, std::slice::from_ref(&quiet), &GameDirScan::default(), &[]);
    assert!(!lines.iter().any(|line| line.starts_with("why these are not D1")), "nothing to explain, no heading");
}

/// #7632 — a D1 the catalog does not record as measured says so, in the text and in the JSON; no other disposition does.
#[test]
fn the_report_marks_an_unmeasured_d1() {
    let catalog = ModCatalog::embedded();
    let r1 = catalog.get("R1").unwrap();
    assert!(r1.unmeasured_for("fnv"), "FNV has no measured R1; pick another row once it does");
    let mut scan = RootScan { label: "mod".into(), ..RootScan::default() };
    scan.mechanisms.entry("R1".into()).or_default().add("Mod.esp".into());
    scan.mechanisms.entry("A4".into()).or_default().add("ArchiveInvalidationInvalidated!.bsa".into());
    let lines = report_lines("fnv", catalog, std::slice::from_ref(&scan), &GameDirScan::default(), &[]);
    assert!(lines.iter().any(|line| line.starts_with(&format!("  R1 D1 (unmeasured) {}:", r1.name))), "{lines:#?}");
    assert!(lines.iter().any(|line| line.starts_with("  A4 D2 ")), "{lines:#?}");
    assert!(lines.iter().any(|line| line.starts_with("coverage: D1 (unmeasured) 1, D2 1;")), "{lines:#?}");
    let json = report_json("fnv", catalog, std::slice::from_ref(&scan), &GameDirScan::default(), &[]);
    let mechanisms = &json["roots"][0]["mechanisms"];
    assert_eq!(mechanisms["R1"]["disposition"], "D1", "the disposition itself is unchanged");
    assert_eq!(mechanisms["R1"]["unmeasured"], true);
    assert_eq!(mechanisms["A4"]["unmeasured"], false);
}

/// #7882 — a menu replacement the engine never reads (a menu drawn on a native page, or one not opened at all) is counted
/// as not loaded and named, not as working; one the engine renders, or the HUD reads outside the menu table, stays loaded.
#[test]
fn menu_replacements_the_engine_never_reads_count_as_not_loaded() {
    let scan = |kind: GameKind, game: &str, files: &[&str]| {
        let tmp = tempfile::tempdir().unwrap();
        for path in files {
            let path = tmp.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"<menu/>").unwrap();
        }
        let mut ui = root("ui", false);
        ui.path = tmp.path().to_path_buf();
        let menus = MenuFiles::new(kind, true);
        let mut scan = RootScan::default();
        scan_root(&ui, 0, game, ModCatalog::embedded(), &HashMap::new(), None, Some(&menus), &mut scan, &mut BTreeMap::new());
        scan
    };

    let fnv = scan(
        GameKind::Fallout3NV,
        "fnv",
        &["menus/tutorial_menu.xml", "menus/chargen/race_sex_menu.xml", "menus/main/inventory_menu.xml", "menus/prefabs/meter.xml"],
    );
    // The inventory document is rendered; a prefab joins no menu and is not judged.
    assert_eq!(fnv.mechanisms["U3"].count, 2);
    assert_eq!(fnv.not_loaded["U3"].count, 2);
    assert!(
        fnv.notes.contains(&"menus/tutorial_menu.xml: the engine does not open this menu yet, so the replacement is never read".to_owned()),
        "{:?}",
        fnv.notes
    );
    assert!(
        fnv.notes.contains(&"menus/chargen/race_sex_menu.xml: the engine draws this menu on its own page, so the replacement is never read".to_owned()),
        "{:?}",
        fnv.notes
    );

    // Oblivion's sneak reticle has no menu surface, but the HUD grafts it in.
    let oblivion = scan(GameKind::Oblivion, "oblivion", &["menus/main/hud_reticle.xml", "menus/main/magic_menu.xml"]);
    assert_eq!(oblivion.mechanisms["U3"].count, 1);
    assert_eq!(oblivion.mechanisms["U3"].examples, vec!["menus/main/hud_reticle.xml"]);
    assert_eq!(oblivion.not_loaded["U3"].count, 1);

    // A Skyrim movie the engine opens and feeds is read; one it draws natively is not.
    let skyrim = scan(GameKind::Skyrim, "skyrim", &["interface/inventorymenu.swf", "interface/bookmenu.swf"]);
    assert_eq!(skyrim.mechanisms["U1"].count, 1);
    assert_eq!(skyrim.not_loaded["U1"].count, 1);
}
