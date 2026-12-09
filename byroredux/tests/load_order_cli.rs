use std::path::Path;
use std::process::Command;

use byroredux_boot_request::BootRequest;

fn write_fnv_plugin(path: &Path, masters: &[&str]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut body = b"HEDR\x0c\0".to_vec();
    body.extend_from_slice(&1.34f32.to_le_bytes());
    body.extend_from_slice(&[0; 8]);
    for master in masters {
        body.extend_from_slice(b"MAST");
        body.extend_from_slice(&(master.len() as u16 + 1).to_le_bytes());
        body.extend_from_slice(master.as_bytes());
        body.push(0);
    }
    let mut bytes = b"TES4".to_vec();
    bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&[0; 16]);
    bytes.extend_from_slice(&body);
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn relative_mo2_sources_import_and_persist_the_same_absolute_roots() {
    let temp = tempfile::tempdir().unwrap();
    let profiles = temp.path().join("mo2/profiles");
    let profile = profiles.join("Default");
    let sibling = profiles.join("Other");
    std::fs::create_dir_all(&profile).unwrap();
    std::fs::create_dir(&sibling).unwrap();
    std::fs::write(profile.join("modlist.txt"), "+Weapons\n").unwrap();
    std::fs::write(profile.join("plugins.txt"), "Patch.esp\n").unwrap();
    let root = temp.path().join("mo2/mods/Weapons");
    let base = temp.path().join("Data/FalloutNV.esm");
    write_fnv_plugin(&base, &[]);
    write_fnv_plugin(&root.join("Patch.esp"), &["FalloutNV.esm"]);
    let request = temp.path().join("boot.toml");
    // A request for this Data directory: with no --game, #7881 keeps an existing profile request only when the
    // profile resolves to the import's own Data, which no installed or absent game does for a temp directory.
    let mut existing = BootRequest::for_profile("fnv");
    existing.game.data_dir = base.parent().unwrap().to_str().unwrap().to_owned();
    existing.save(&request).unwrap();

    for (cwd, source) in [
        (&profiles, Path::new("Default")),
        (&profile, Path::new(".")),
        (&profile, Path::new("modlist.txt")),
        (&sibling, Path::new("../Default/modlist.txt")),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_byroredux"))
            .current_dir(cwd)
            .arg("--esm")
            .arg(&base)
            .arg("--import-load-order")
            .arg(source)
            .arg("--write")
            .arg(&request)
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let saved = BootRequest::load(&request).unwrap();
        assert_eq!(saved.mods.roots, [root.to_str().unwrap()], "{cwd:?} {source:?}");
        assert_eq!(saved.mods.load_order, ["FalloutNV.esm", "Patch.esp"]);
    }
}

#[test]
fn hoisted_base_master_supplies_the_unmanaged_loose_root() {
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().join("Data");
    let mod_root = temp.path().join("Weapons");
    let base = data.join("FalloutNV.esm");
    let patch = mod_root.join("Patch.esp");
    let session = data.join("Session.esp");
    let standalone = temp.path().join("Standalone/Independent.esp");
    write_fnv_plugin(&base, &[]);
    write_fnv_plugin(&patch, &["FalloutNV.esm"]);
    write_fnv_plugin(&session, &["FalloutNV.esm", "Patch.esp"]);
    write_fnv_plugin(&standalone, &[]);
    for dir in [&data, &mod_root] {
        std::fs::create_dir(dir.join("textures")).unwrap();
        std::fs::write(dir.join("textures/shared.dds"), b"fixture").unwrap();
    }

    for session in [session.as_path(), Path::new("Session.esp")] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_byroredux"));
        command
            .current_dir(temp.path())
            .arg("--mod-root")
            .arg(&mod_root)
            .arg("--master")
            .arg(&patch);
        if session.is_absolute() {
            // This independent plugin is a plausible initial directory hint,
            // but the patch hoists its master ahead of it.
            command.arg("--master").arg(&standalone);
        }
        let output = command
            .arg("--master")
            .arg(&base)
            .arg("--esm")
            .arg(session)
            .arg("--plugin-report")
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let report = String::from_utf8(output.stdout).unwrap();
        assert!(report.contains("mod roots (2), lowest priority first"), "{report}");
        assert!(report.contains(&format!("0  unmanaged ({})", data.display())), "{report}");
        assert!(report.contains("1  weapons: 1 plugin (1 in the profile)"), "{report}");
        assert!(report.contains("1 over unmanaged's"), "{report}");
    }
}

/// #7838 — a boot request names its plugins by file name and `--game` appends Data's base master as a later `--esm`.
/// A mod root that ships its own copy of the base master wins bare-name resolution, but Data stays the unmanaged
/// root, with its loose files, and the mod root keeps its priority over it.
#[test]
fn a_mod_root_copy_of_the_base_master_leaves_data_unmanaged() {
    let temp = tempfile::tempdir().unwrap();
    let data = temp.path().join("Data");
    let replacer = temp.path().join("Replacer");
    let weapons = temp.path().join("Weapons");
    write_fnv_plugin(&data.join("FalloutNV.esm"), &[]);
    write_fnv_plugin(&replacer.join("FalloutNV.esm"), &[]);
    write_fnv_plugin(&weapons.join("Patch.esp"), &["FalloutNV.esm"]);
    for dir in [&data, &replacer] {
        std::fs::create_dir(dir.join("textures")).unwrap();
        std::fs::write(dir.join("textures/shared.dds"), b"fixture").unwrap();
    }

    let output = Command::new(env!("CARGO_BIN_EXE_byroredux"))
        .current_dir(temp.path())
        .arg("--mod-root")
        .arg(&replacer)
        .arg("--mod-root")
        .arg(&weapons)
        .args(["--master", "FalloutNV.esm", "--esm", "Patch.esp", "--esm"])
        .arg(data.join("FalloutNV.esm"))
        .arg("--plugin-report")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let report = String::from_utf8(output.stdout).unwrap();
    assert!(report.contains("mod roots (3), lowest priority first"), "{report}");
    assert!(report.contains(&format!("0  unmanaged ({})", data.display())), "{report}");
    assert!(report.contains("1  replacer: 1 plugin (1 in the profile)"), "{report}");
    assert!(report.contains("2  weapons: 1 plugin (1 in the profile)"), "{report}");
    assert!(report.contains("1 over unmanaged's"), "{report}");
    assert!(!report.contains("left out (it is one root)"), "{report}");
}
