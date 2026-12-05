use super::*;

fn id(classified: Classified<'_>) -> &str {
    match classified {
        Classified::Mechanism(m) => m.id.as_str(),
        Classified::NotGameData => "not game data",
        Classified::Unclassified => "unclassified",
    }
}

const SMALL: &str = r#"
catalog_version = 9
games = ["fnv", "skyrim"]

[[mechanism]]
id = "A6"
name = "meshes"
disposition = "D1"
games = ["fnv", "skyrim"]
measured = ["skyrim"]
paths = ["meshes/**/*.nif"]

[[mechanism]]
id = "A9"
name = "facegen"
disposition = "D1"
games = ["skyrim"]
paths = ["meshes/**/facegendata/**"]

[[mechanism]]
id = "S8"
name = "papyrus ini"
disposition = "D2"
per_game = { skyrim = "D3" }
games = ["fnv", "skyrim"]
ini_keys = ["papyrus/*"]

[not_game_data]
paths = ["*.txt", "fomod/**"]
"#;

#[test]
fn the_most_specific_pattern_wins_and_a_mechanism_applies_only_to_its_games() {
    let catalog = ModCatalog::parse(SMALL).unwrap();
    assert_eq!(catalog.version, 9);
    assert_eq!(id(catalog.classify_path("skyrim", "Meshes\\Armor\\Iron.nif")), "A6");
    // `meshes/**/facegendata/**` has more literal characters than `meshes/**/*.nif`.
    let head = "meshes/actors/character/facegendata/facegeom/skyrim.esm/00013BA3.NIF";
    assert_eq!(id(catalog.classify_path("skyrim", head)), "A9");
    // A9 is not a New Vegas mechanism, so the mesh pattern is the one that applies there.
    assert_eq!(id(catalog.classify_path("fnv", head)), "A6");
    // `**` matches zero segments.
    assert_eq!(id(catalog.classify_path("fnv", "meshes/x.nif")), "A6");
    assert_eq!(id(catalog.classify_path("fnv", "meshes/x.dds")), "unclassified");
}

#[test]
fn documentation_is_not_game_data_and_a_star_stays_within_one_segment() {
    let catalog = ModCatalog::parse(SMALL).unwrap();
    assert_eq!(id(catalog.classify_path("fnv", "Readme.txt")), "not game data");
    assert_eq!(id(catalog.classify_path("fnv", "fomod/ModuleConfig.xml")), "not game data");
    assert_eq!(id(catalog.classify_path("fnv", "docs/readme.txt")), "unclassified", "`*.txt` is the root level only");
}

#[test]
fn ini_keys_classify_by_section_and_dispositions_follow_per_game() {
    let catalog = ModCatalog::parse(SMALL).unwrap();
    let ini = "[Papyrus]\n; comment\nfPostLoadUpdateTimeMS=500.0\n\n[Display]\n iSize W = 1920\n";
    let keys = ini_keys(ini);
    assert_eq!(keys, vec!["papyrus/fpostloadupdatetimems", "display/isize w"]);
    assert_eq!(ini_keys(&format!("\u{feff}{ini}")), keys);
    let Classified::Mechanism(s8) = catalog.classify_ini_key("skyrim", &keys[0]) else { panic!("S8") };
    assert_eq!((s8.id.as_str(), s8.disposition_for("skyrim"), s8.disposition_for("fnv")), ("S8", "D3", "D2"));
    assert_eq!(id(catalog.classify_ini_key("skyrim", &keys[1])), "unclassified");
}

#[test]
fn starfield_wwise_assets_are_catalogued_as_unsupported() {
    let catalog = ModCatalog::embedded();
    assert_eq!(catalog.get("A7").unwrap().disposition_for("starfield"), "D5");
    assert_eq!(catalog.get("A7").unwrap().disposition_for("skyrim"), "D1");
    for path in ["sound/voice/Mod.esm/Speaker/Line.WEM", "SoundBanks/Effects.bnk"] {
        let Classified::Mechanism(mechanism) = catalog.classify_path("starfield", path) else { panic!("{path}") };
        assert_eq!((mechanism.id.as_str(), mechanism.disposition_for("starfield")), ("A7.wwise", "D5"));
    }
}

#[test]
fn legacy_face_textures_distinguish_runtime_morphs_from_served_assets() {
    let catalog = ModCatalog::embedded();
    for game in ["oblivion", "fo3", "fnv"] {
        for (path, expected, disposition) in [
            ("Meshes/Characters/Head.EGT", "A9.texture-morphs", "D5"),
            ("meshes/characters/facegendata/head.egt", "A9.texture-morphs", "D5"),
            ("Textures/Characters/FaceMods/Example.esp/Head.DDS", "A9.texture-morphs", "D5"),
            ("meshes/characters/head.egm", "A9", "D1"),
            ("textures/characters/head.dds", "A5", "D1"),
        ] {
            let Classified::Mechanism(mechanism) = catalog.classify_path(game, path) else { panic!("{game} {path}") };
            assert_eq!((mechanism.id.as_str(), mechanism.disposition_for(game)), (expected, disposition));
        }
    }
}

#[test]
fn tooling_dispositions_reflect_which_paths_the_engine_serves() {
    let catalog = ModCatalog::embedded();
    for game in ["oblivion", "fo3", "fnv", "skyrim", "fo4", "starfield"] {
        for id in ["T7.registered", "T12"] {
            assert_eq!(catalog.get(id).unwrap().disposition_for(game), "D5", "{game} {id}");
        }
    }
    assert_eq!(catalog.get("T4.data").unwrap().disposition_for("fo4"), "D1");
    assert_eq!(catalog.get("T4.necessity").unwrap().disposition_for("fo4"), "D2");
    for (path, expected, disposition) in [
        ("SKSE/Plugins/DynDOLOD_Data/World.txt", "A10.occlusion-dll", "D2"),
        ("meshes/terrain/tamriel/tamriel.4.0.0.bto", "A10.assets", "D1"),
    ] {
        let Classified::Mechanism(mechanism) = catalog.classify_path("skyrim", path) else { panic!("{path}") };
        assert_eq!((mechanism.id.as_str(), mechanism.disposition_for("skyrim")), (expected, disposition));
    }
}

/// #7608 — a behaviour-graph generator's output is told apart from the clips and skeletons a mod ships, and both are
/// unsupported (D5) on Skyrim and Fallout 4 until a corpus scenario shows a modded graph or clip playing.
#[test]
fn behaviour_generator_output_and_shipped_clips_are_not_claimed_as_working() {
    let catalog = ModCatalog::embedded();
    for (path, want) in [
        ("meshes/actors/character/behaviors/0_master.hkx", "N6"),
        ("meshes/animationdatasinglefile.txt", "N6"),
        ("meshes/animationsetdatasinglefile.txt", "N6"),
        ("meshes/actors/character/animations/FNIS_MyMod_List.txt", "N6"),
        ("meshes/actors/character/animations/1hm_walkforward.hkx", "N6.clips"),
        ("meshes/actors/character/character assets/skeleton.hkx", "N6.clips"),
    ] {
        for game in ["skyrim", "fo4"] {
            let Classified::Mechanism(mechanism) = catalog.classify_path(game, path) else { panic!("{game} {path}: not classified") };
            assert_eq!((mechanism.id.as_str(), mechanism.disposition_for(game)), (want, "D5"), "{game} {path}");
        }
    }
}

/// #7609 — conditional animation replacement, head overrides and mod-provided config files are unsupported (D5) until
/// the engine reads them: no code reads the DAR and OAR folders, no override table exists, and a ported extension has
/// no content-read interface.
#[test]
fn routes_with_no_code_are_not_claimed_as_served() {
    let catalog = ModCatalog::embedded();
    for (game, path, want) in [
        ("skyrim", "meshes/actors/character/animations/OpenAnimationReplacer/MyMod/config.json", "N7"),
        ("skyrim", "meshes/actors/character/animations/DynamicAnimationReplacer/_CustomConditions/10_x/_conditions.txt", "N7"),
        ("skyrim", "SKSE/Plugins/MyMod.ini", "T8"),
        ("fnv", "NVSE/Plugins/MyMod.ini", "T8"),
    ] {
        let Classified::Mechanism(mechanism) = catalog.classify_path(game, path) else { panic!("{game} {path}: not classified") };
        assert_eq!((mechanism.id.as_str(), mechanism.disposition_for(game)), (want, "D5"), "{game} {path}");
    }
    assert_eq!(catalog.get("N8").map(|n8| n8.disposition_for("oblivion")), Some("D5"));
}

/// #7610 — the script libraries the engine serves are told apart from those it does not, and an MCM is served only
/// where a front end exists: Skyrim and Fallout 4.
#[test]
fn script_libraries_and_mcm_are_served_only_where_the_engine_has_a_service() {
    let catalog = ModCatalog::embedded();
    for (path, want, disposition) in [
        ("SKSE/Plugins/PapyrusUtil.dll", "S5", "D4"),
        ("SKSE/Plugins/JContainers64.dll", "S5", "D4"),
        ("SKSE/Plugins/po3_PapyrusExtender.dll", "S5.unserved", "D5"),
    ] {
        let Classified::Mechanism(mechanism) = catalog.classify_path("skyrim", path) else { panic!("{path}: not classified") };
        assert_eq!((mechanism.id.as_str(), mechanism.disposition_for("skyrim")), (want, disposition), "{path}");
    }
    for (game, disposition) in [("skyrim", "D4"), ("fo4", "D4"), ("oblivion", "D5"), ("fo3", "D5"), ("fnv", "D5"), ("starfield", "D5")] {
        let Classified::Mechanism(mechanism) = catalog.classify_path(game, "MCM/Config/MyMod/config.json") else { panic!("{game}: not classified") };
        assert_eq!((mechanism.id.as_str(), mechanism.disposition_for(game)), ("U2", disposition), "{game}");
    }
}

/// #7611 — fix plugins, unofficial patches and the extenders' facilities are unsupported (D5) until what the catalog
/// promises is built: the built-in fix catalog is proposed, no patch is skipped, and a facility is served per function.
#[test]
fn promises_the_engine_has_not_built_are_not_catalogued_as_redundant() {
    let catalog = ModCatalog::embedded();
    for game in ["oblivion", "fo3", "fnv", "skyrim", "fo4", "starfield"] {
        for id in ["N2", "T1", "N1.facilities", "T3.necessity"] {
            let mechanism = catalog.get(id).unwrap_or_else(|| panic!("{id}: not in the catalog"));
            assert_eq!(mechanism.disposition_for(game), "D5", "{id} on {game}");
        }
    }
    // #7607 — no INI archive list is read, so a mod's list key is a promise not built, not a working D1.
    for game in ["oblivion", "fo3", "fnv", "skyrim", "fo4", "starfield"] {
        let Classified::Mechanism(list) = catalog.classify_ini_key(game, "archive/sresourcearchivelist2") else {
            panic!("{game}: the archive list key is unclassified")
        };
        assert_eq!((list.id.as_str(), list.disposition_for(game)), ("A3", "D5"), "{game}");
    }
    let Classified::Mechanism(nvac) = catalog.classify_path("fnv", "NVSE/Plugins/nvac.dll") else { panic!("nvac.dll") };
    assert_eq!((nvac.id.as_str(), nvac.disposition_for("fnv")), ("N2", "D5"));
    // The binary itself is still never loaded.
    assert_eq!(catalog.get("N1.binary").map(|binary| binary.disposition_for("skyrim")), Some("D3"));
}

/// #7613 — Starfield's Scaleform HUD host contract is not built, so a replaced movie or font there is not a working D1;
/// the games whose menus the engine opens keep D1.
#[test]
fn starfield_scaleform_replacements_are_not_catalogued_as_working() {
    let catalog = ModCatalog::embedded();
    for id in ["U1", "U5"] {
        let mechanism = catalog.get(id).unwrap_or_else(|| panic!("{id}: not in the catalog"));
        assert_eq!(mechanism.disposition_for("starfield"), "D5", "{id} on starfield");
        for game in ["skyrim", "fo4"] {
            assert_eq!(mechanism.disposition_for(game), "D1", "{id} on {game}");
        }
    }
    let Classified::Mechanism(movie) = catalog.classify_path("starfield", "Interface/HUDMenu.swf") else { panic!("hudmenu.swf") };
    assert_eq!((movie.id.as_str(), movie.disposition_for("starfield")), ("U1", "D5"));
}

/// The checked-in catalog classifies the files the Wave 1 games' mods ship.
#[test]
fn the_embedded_catalog_classifies_common_mod_files() {
    let catalog = ModCatalog::embedded();
    for (game, path, want) in [
        ("fnv", "YUP - Base Game + All DLC.esm", "R1"),
        ("fnv", "NVSE/Plugins/nvac.dll", "N2"),
        ("fnv", "NVSE/Plugins/nvse_config.ini", "T8"),
        ("fnv", "Textures/Clutter/Food/Apple.dds", "A5"),
        ("fnv", "Menus/Prefabs/duinv.xml", "U3"),
        ("skyrim", "Scripts/SKI_ConfigBase.pex", "S1"),
        ("skyrim", "SKSE/Plugins/PapyrusUtil.dll", "S5"),
        ("skyrim", "meshes/actors/character/behaviors/0_master.hkx", "N6"),
        ("skyrim", "Interface/Translations/SkyUI_ENGLISH.txt", "U4"),
        ("skyrim", "SKSE/Plugins/SomethingUnknown.dll", "unclassified"),
        ("skyrim", "fomod/info.xml", "not game data"),
        // #7605 — a namespaced script, Oblivion's and Fallout's font files, and the LOD generators' own file kinds.
        ("fo4", "Scripts/WorkshopFramework/Main.pex", "S1"),
        ("starfield", "scripts/source/user/a.psc", "S1"),
        ("oblivion", "Fonts/Kingthings_Regular.fnt", "U5"),
        ("oblivion", "fonts/kingthings_regular.tex", "U5"),
        ("fnv", "Textures/Fonts/fo3_font_1.tex", "U5"),
        ("fnv", "Textures/Fonts/fo3_font_1.dds", "U5"),
        ("skyrim", "Meshes/LOD/Tamriel/Objects/rock.nif", "A10.assets"),
        ("skyrim", "Textures/LOD/Tamriel/Objects/rock.dds", "A10.assets"),
        ("fo4", "Meshes/Terrain/Commonwealth/Commonwealth.4.0.0.btr", "A10.assets"),
        ("fnv", "Meshes/LOD/rock.nif", "A6"),
    ] {
        assert_eq!(id(catalog.classify_path(game, path)), want, "{game} {path}");
    }
    assert_eq!(id(catalog.classify_game_dir("skyrim", "skse64_loader.exe")), "N1.binary");
    assert_eq!(id(catalog.classify_game_dir("skyrim", "d3d11.dll")), "N5");
    assert_eq!(id(catalog.classify_game_dir("skyrim", "SkyrimSE.exe")), "unclassified");
    assert_eq!(id(catalog.classify_ini_key("skyrim", "general/ugridstoload")), "T5");
}

#[test]
fn skyrim_book_illustrations_have_a_supported_disposition() {
    let catalog = ModCatalog::embedded();
    let Classified::Mechanism(book) =
        catalog.classify_path("skyrim", "Textures/interface/books/aldi.png")
    else {
        panic!("book illustration should be classified");
    };
    assert_eq!((book.id.as_str(), book.disposition_for("skyrim")), ("U6", "D1"));
    assert_eq!(id(catalog.classify_path("skyrim", "Textures/Clutter/other.png")), "unclassified");
}

/// #7632 — only a D1 the catalog records as measured for the game is reported plainly.
#[test]
fn an_unmeasured_d1_says_so() {
    let catalog = ModCatalog::parse(SMALL).unwrap();
    let meshes = catalog.get("A6").unwrap();
    assert_eq!(meshes.disposition_label("skyrim"), "D1");
    assert_eq!(meshes.disposition_label("fnv"), "D1 (unmeasured)");
    assert!(meshes.unmeasured_for("fnv") && !meshes.unmeasured_for("skyrim"));
    let ini = catalog.get("S8").unwrap();
    assert_eq!(ini.disposition_label("fnv"), "D2");
    assert!(!ini.unmeasured_for("fnv"));
}
