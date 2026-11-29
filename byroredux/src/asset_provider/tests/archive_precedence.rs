//! #3637 — last-listed archive wins on a mesh/texture path collision.
//!
//! `ArchiveSet::count_shadowed` (the shadow-count diagnostic) is exercised
//! directly against two synthetic in-memory-sized archives; the actual
//! extract-precedence fix needs real overlapping BA2 content to prove
//! end-to-end (a synthetic single-entry archive can't reproduce "the same
//! path, different bytes, in two real archives" without reimplementing the
//! BA2 writer), so that half is `#[ignore]`-gated against the installed FO4
//! `Data/` — same convention as `facegen_texture_fallback.rs`. Run with:
//!
//!   cargo test -p byroredux --bin byroredux archive_precedence -- --ignored

use super::super::*;

fn fo4_data_dir() -> std::path::PathBuf {
    // #3850: an explicitly-set override is BINDING. Returning it unchecked
    // meant a typo'd or DLC-stripped path surfaced much later as a failure
    // against a directory the operator never named.
    if let Some(v) = std::env::var_os("BYROREDUX_FO4_DATA").filter(|s| !s.is_empty()) {
        let p = std::path::PathBuf::from(v);
        assert!(
            p.is_dir(),
            "BYROREDUX_FO4_DATA points to {p:?}, which is not a directory"
        );
        return p;
    }
    std::path::PathBuf::from("/mnt/data/SteamLibrary/steamapps/common/Fallout 4/Data")
}

/// #7532 — a real-data test that finds its input missing must say so through `require_or_skip`,
/// and one whose input is there must not turn a failure to load it into a skip. This pins the
/// five files that held those forms. Other files in the workspace still return silently.
///
/// It reads source because no run can show the difference: on a machine without the game
/// data a silent skip and a reported one both read `ok`, and with the data neither skips.
#[test]
fn the_real_data_tests_fixed_for_7532_do_not_skip_silently() {
    let sources = [
        ("archive_precedence.rs", include_str!("archive_precedence.rs")),
        ("loose_override.rs", include_str!("loose_override.rs")),
        ("hud.rs", include_str!("../../hud.rs")),
        ("oblivion_ability_real_data.rs", include_str!("../../../../crates/scripting/tests/oblivion_ability_real_data.rs")),
        ("player_cast_real_data.rs", include_str!("../../../../crates/scripting/tests/player_cast_real_data.rs")),
    ];
    // Split so this file does not contain what it looks for.
    let silent = [
        concat!("is_file(){", "return;}"),
        concat!("is_dir(){", "return;}"),
        concat!("eprintln!(\"", "skip:"),
        concat!("parse_esm(&bytes)", ".ok()"),
    ];
    for (name, source) in sources {
        let code: String = source.chars().filter(|c| !c.is_whitespace()).collect();
        for form in silent {
            assert!(!code.contains(form), "{name} holds `{form}` again: report the missing input, or fail on the load");
        }
    }
}

/// Whether every file in `names` is in `data`. The first one missing is reported through
/// `require_or_skip`, so the strict real-data lane fails instead of reporting `ok` (#7532).
fn installed(data: &std::path::Path, names: &[&str]) -> bool {
    let Some(missing) = names.iter().find(|name| !data.join(name).is_file()) else {
        return true;
    };
    byroredux_plugin::esm::test_paths::require_or_skip(&data.join(missing).display().to_string());
    false
}

/// The base game's `MeshesExtra` and Far Harbor's `- Main`: the archive pair #3637 measured.
const FO4_COLLIDING_ARCHIVES: [&str; 2] = ["Fallout4 - MeshesExtra.ba2", "DLCCoast - Main.ba2"];

/// A precombine mesh both archives carry with different bytes. The 2026-08-30 install had
/// 1,681. Finding none fails: the tests that ask would otherwise pass having asserted nothing.
fn differing_precombine<'a>(base: &byroredux_bsa::Ba2Archive, dlc: &'a byroredux_bsa::Ba2Archive) -> &'a str {
    dlc.list_files()
        .into_iter()
        .find(|f| f.ends_with("_oc.nif") && base.contains(f) && base.extract(f).ok() != dlc.extract(f).ok())
        .expect("DLCCoast - Main.ba2 re-bakes at least one of MeshesExtra's precombines")
}

/// The exact real-world shape #3637 measured: `Fallout4 - MeshesExtra.ba2`
/// (base game) and a DLC's `- Main.ba2` both carry the same precombine
/// `_oc.nif` path with different bytes — DLC precombine re-bakes silently
/// shadowed by their base-game namesake because the natural invocation
/// lists `--bsa` in `--master` order (base, then DLC).
///
/// Finds any such colliding path at run time (rather than hardcoding a
/// specific hash) — the assertion is about precedence, not about which
/// particular object collides, and this way the test survives if the
/// installed game files ever change.
#[test]
#[ignore = "needs Fallout 4 game data on disk"]
fn later_listed_bsa_wins_a_mesh_path_collision() {
    let data = fo4_data_dir();
    if !installed(&data, &FO4_COLLIDING_ARCHIVES) {
        return;
    }
    let [base_path, dlc_path] = FO4_COLLIDING_ARCHIVES.map(|name| data.join(name));
    let base = byroredux_bsa::Ba2Archive::open(&base_path).expect("open base MeshesExtra.ba2");
    let dlc = byroredux_bsa::Ba2Archive::open(&dlc_path).expect("open DLCCoast - Main.ba2");
    let collision = differing_precombine(&base, &dlc);

    // Natural invocation order: base game first, DLC after — matching
    // every documented FO4 command line in this repo (`--master` order).
    let provider = build_texture_provider(&[
        "--bsa".to_owned(),
        base_path.to_string_lossy().into_owned(),
        "--bsa".to_owned(),
        dlc_path.to_string_lossy().into_owned(),
    ]);

    let resolved = provider
        .extract_mesh(collision)
        .expect("collision path must resolve from the combined archive chain");
    assert_eq!(
        resolved,
        dlc.extract(collision).unwrap(),
        "the later-listed archive (the DLC) must win — the base game's byte-\
         identical-in-name precombine must not silently shadow the DLC re-bake"
    );
}

/// The shadow-count diagnostic itself, isolated from the extract-precedence
/// behaviour above: opening a second archive that re-lists paths the first
/// already carries must report a nonzero shadow count.
#[test]
#[ignore = "needs Fallout 4 game data on disk"]
fn count_shadowed_entries_reports_the_collision() {
    let data = fo4_data_dir();
    if !installed(&data, &FO4_COLLIDING_ARCHIVES) {
        return;
    }
    let [base_path, dlc_path] = FO4_COLLIDING_ARCHIVES.map(|name| data.join(name));
    let base = Archive::open(&base_path.to_string_lossy()).expect("open base MeshesExtra.ba2");
    let dlc = Archive::open(&dlc_path.to_string_lossy()).expect("open DLCCoast - Main.ba2");

    let shadowed = ArchiveSet::from(vec![base]).count_shadowed(&dlc);
    assert!(
        shadowed > 0,
        "DLCCoast - Main.ba2 shares hundreds of precombine paths with the \
         base MeshesExtra.ba2 (#3637's own measurement: 633 for this pair) \
         — the diagnostic must see them"
    );
}

/// #3917 — the sound pool obeys the same last-wins rule as meshes/textures.
///
/// `[profiles.fnv]` lists `["Fallout - Sound.bsa", "Update.bsa"]` with a
/// comment stating the patch goes last "under last-wins", but
/// `SoundArchiveProvider::extract` iterated forward and served the base
/// archive. Measured on the shipped FNV archives: the two overlap on exactly
/// one key, and the copies differ in size (267 774 B vs 210 534 B), so this
/// is a real difference in delivered audio rather than a tie.
///
/// `#[ignore]`-gated against installed FNV data, same convention as the mesh
/// sibling above. Run with:
///
///   cargo test -p byroredux --bin byroredux archive_precedence -- --ignored
#[test]
#[ignore = "requires installed Fallout New Vegas Data/"]
fn later_listed_sound_bsa_wins_a_collision() {
    let data = fnv_data_dir();
    let base = data.join("Fallout - Sound.bsa");
    let patch = data.join("Update.bsa");
    for path in [&base, &patch] {
        assert!(path.is_file(), "missing {path:?}");
    }

    const KEY: &str = r"sound\fx\wpn\minigun\wpn_minigun_spin_lpm.wav";

    let from_base = byroredux_bsa::BsaArchive::open(base.to_str().unwrap())
        .expect("open base sound archive")
        .extract(KEY)
        .expect("the collision key must exist in Fallout - Sound.bsa");
    let from_patch = byroredux_bsa::BsaArchive::open(patch.to_str().unwrap())
        .expect("open Update.bsa")
        .extract(KEY)
        .expect("the collision key must exist in Update.bsa");
    assert_ne!(
        from_base.len(),
        from_patch.len(),
        "the two copies must differ, or this test cannot tell the orders apart"
    );

    let args: Vec<String> = vec![
        "--sounds-bsa".into(),
        base.to_string_lossy().into_owned(),
        "--sounds-bsa".into(),
        patch.to_string_lossy().into_owned(),
    ];
    let provider = build_sound_archive_provider(&args);
    let served = provider
        .extract(KEY)
        .expect("provider must resolve the key");
    assert_eq!(
        served.len(),
        from_patch.len(),
        "the LAST-listed sound archive must win: got {} bytes (base is {}, patch is {})",
        served.len(),
        from_base.len(),
        from_patch.len()
    );
}

fn fnv_data_dir() -> std::path::PathBuf {
    if let Some(v) = std::env::var_os("BYROREDUX_FNV_DATA").filter(|s| !s.is_empty()) {
        let p = std::path::PathBuf::from(v);
        assert!(
            p.is_dir(),
            "BYROREDUX_FNV_DATA points to {p:?}, which is not a directory"
        );
        return p;
    }
    std::path::PathBuf::from("/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data")
}

// ── Archive precedence across the provider pools (#3917) ────────────────

/// Providers whose archive search order is deliberately NOT last-wins, each
/// with the issue that decided it. Anything else must iterate `.rev()`.
///
/// `script.rs` — `--scripts-bsa` carries a mod principal and override
/// archives are listed FIRST, the inverse of mod-manager load order
/// (#1743 / SCR-D7-03). `ScriptProvider` states this in its own doc, which
/// is the difference between a decision and an oversight.
const FIRST_WINS_BY_DESIGN: &[(&str, &str)] = &[("script.rs", "#1743")];

/// Every content provider resolves a collision the same way: last-listed
/// archive wins, matching Bethesda load order (#3637, `3562401b`).
///
/// This is a directory walk, not a hand-listed set of files, because a
/// hardcoded list cannot see the provider nobody wrote down — which is
/// exactly how the audio provider sat first-wins through #3637's sweep and
/// two follow-ups. #3917: by the time it was caught, `[profiles.fnv]`
/// already listed two sound archives with a comment asserting last-wins,
/// and the one key they overlap on really was served from the unpatched
/// archive.
#[test]
fn every_content_provider_resolves_collisions_last_wins() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/asset_provider");

    // Needle split so this file's own text cannot satisfy the scan — the
    // first attempt composed it as `"for archive in " + ""`, which still
    // left the whole literal in the source and made the test find itself.
    // #4658 moved most walks into `extract_first(<archives>, path)`, whose
    // first argument carries the iteration order, so its call sites are
    // scanned the same way. LMC-PERF-003 then moved the providers' pools into
    // `ArchiveSet`, whose `<pool>.extract_first(path)` method serves the last-listed
    // archive that holds the path by construction (`archive_set.rs` pins it), so a
    // method call is the safe form and only the free function's forward walk is scanned.
    let needles = [
        format!("{}{}", "for archive ", "in "),
        format!("{}{}", "extract_", "first("),
    ];

    let mut files: Vec<std::path::PathBuf> = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("asset_provider/ must be readable") {
            let path = entry.expect("readable entry").path();
            // `tests/` holds no providers; scanning it would only find this
            // file's own prose.
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n == "tests") {
                    continue;
                }
                stack.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
    }
    files.sort();

    let mut checked = 0usize;
    let walked = files.len();
    for path in &files {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .expect("utf-8 file name")
            .to_string();
        let source = std::fs::read_to_string(path).expect("readable source");

        let hits = needles
            .iter()
            .flat_map(|needle| source.match_indices(needle.as_str()));
        for (offset, _) in hits {
            let line_end = source[offset..]
                .find('\n')
                .map_or(source.len(), |i| offset + i);
            let line = &source[offset..line_end];
            if line.starts_with(needles[1].as_str()) && source[..offset].ends_with("fn ") {
                // `ArchiveSet::extract_first`'s own definition; its order is pinned by `tests/archive_set.rs`.
                continue;
            }
            if line.starts_with(needles[1].as_str()) && source[..offset].ends_with('.') {
                checked += 1;
                continue;
            }
            if let Some((_, issue)) = FIRST_WINS_BY_DESIGN.iter().find(|(f, _)| *f == name) {
                assert!(
                    source.contains(issue),
                    "{name} is exempt from last-wins but no longer cites {issue}. An \
                     exemption without its rationale written down is indistinguishable \
                     from an oversight — which is the whole of #3917."
                );
                continue;
            }
            assert!(
                line.contains(".rev()"),
                "{name}: `{}` iterates archives forward. Content providers resolve \
                 collisions last-wins (#3637); a forward walk serves the FIRST \
                 archive, i.e. the unpatched one. If this provider genuinely wants \
                 first-wins, add it to FIRST_WINS_BY_DESIGN with the issue that \
                 decided it, the way script.rs does.",
                line.trim()
            );
            checked += 1;
        }
    }

    assert!(
        walked >= 6,
        "expected to walk at least the six provider modules, saw {walked}"
    );
    assert!(
        checked >= 7,
        "expected at least seven last-wins archive walks (texture x4, material x2, \
         audio x1), found {checked} — the scan stopped matching, so it is no \
         longer guarding anything"
    );
}

/// Write `files` (archive-style relative paths) under a fresh loose directory
/// and open it as an archive tier.
fn loose_pool_member(files: &[&str]) -> (tempfile::TempDir, Archive) {
    let dir = tempfile::tempdir().unwrap();
    for f in files {
        let path = dir.path().join(f);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"x").unwrap();
    }
    let archive = Archive::open_loose(dir.path()).expect("loose assets present");
    (dir, archive)
}

/// #5664 — a reused handle must still report the override count for the pool it
/// joins. The registry is keyed by path, not pool: the same archive opened for
/// the mesh pool and then the texture pool is one handle, but its shadow count
/// differs between the two chains.
#[test]
fn a_reused_handle_reports_its_shadow_count_for_the_pool_it_joins() {
    let (_a, mesh_base) = loose_pool_member(&["meshes/a.nif", "meshes/b.nif"]);
    let (_b, tex_base) = loose_pool_member(&["textures/t.dds"]);
    let (_c, shared) = loose_pool_member(&["meshes/b.nif", "textures/t.dds", "textures/u.dds"]);

    let mut mesh_pool = ArchiveSet::from(vec![mesh_base]);
    let mut tex_pool = ArchiveSet::from(vec![tex_base]);
    assert_eq!(shadow_count_for_open(&shared, &mut mesh_pool, false), 1, "b.nif");
    // The same handle, reused, joining a different chain: its own count, not the
    // mesh pool's.
    assert_eq!(
        shadow_count_for_open(&shared, &mut tex_pool, true),
        1,
        "t.dds — computed for the texture pool, not suppressed or borrowed from the mesh pool"
    );
    let (_d, unrelated) = loose_pool_member(&["materials/m.bgsm"]);
    assert_eq!(
        shadow_count_for_open(&shared, &mut ArchiveSet::from(vec![unrelated]), true),
        0,
        "a pool sharing nothing reports 0, whatever another pool cached for this archive"
    );
}

/// #5288's saving survives: rebuilding the same pool in the same order is served
/// from the memo and does not walk the file tables again.
#[test]
fn rebuilding_the_same_pool_does_not_rewalk_the_file_tables() {
    use std::sync::atomic::Ordering;
    let (_a, base) = loose_pool_member(&["meshes/only_here_5664.nif"]);
    let (_b, shared) = loose_pool_member(&["meshes/only_here_5664.nif"]);
    let mut pool = ArchiveSet::from(vec![base]);

    assert_eq!(shadow_count_for_open(&shared, &mut pool, false), 1);
    let walks = SHADOW_COUNT_WALKS.load(Ordering::Relaxed);
    assert_eq!(shadow_count_for_open(&shared, &mut pool, true), 1);
    assert_eq!(
        SHADOW_COUNT_WALKS.load(Ordering::Relaxed),
        walks,
        "a reused handle in an already-counted pool must come from the memo (#5288)"
    );
}

// ── Plugin-paired archives (LMC-AST-002, #6670) ─────────────────────────

/// The args boot activation produces for `masters` then `esm`, all in `data`, after the listed `archives` (`--bsa`).
fn activated_args(data: &std::path::Path, archives: &[&str], masters: &[&str], esm: &str) -> Vec<String> {
    let mut args = vec!["byroredux".to_owned()];
    for archive in archives {
        args.extend(["--bsa".to_owned(), data.join(archive).to_string_lossy().into_owned()]);
    }
    for master in masters {
        args.extend(["--master".to_owned(), data.join(master).to_string_lossy().into_owned()]);
    }
    args.extend(["--esm".to_owned(), data.join(esm).to_string_lossy().into_owned()]);
    crate::plugin_activation::activate_plugin_args(args).expect("the profile activates")
}

/// LMC-AST-002 — a New Vegas DLC `.esm` brings its `- Main` and `- Sounds` archives with no archive flag naming them,
/// and its meshes, textures and sounds (all three ship in `DeadMoney - Main.bsa`) resolve through every provider.
#[test]
#[ignore = "requires installed Fallout New Vegas Data/"]
fn an_esm_brings_its_paired_archives_to_every_provider() {
    let data = fnv_data_dir();
    if !installed(&data, &["DeadMoney.esm"]) {
        return;
    }
    let args = activated_args(&data, &["Fallout - Meshes.bsa"], &["FalloutNV.esm"], "DeadMoney.esm");
    let textures = build_texture_provider(&args);
    assert!(textures.has_mesh(r"meshes\nvdlc01\dungeons\casino\lobby\nvdlc01caslobbyrmwallonly.nif"));
    assert!(textures.extract(r"textures\nvdlc01\clutter\constructiontape\constructiontape_n.dds").is_some());
    let sounds = build_sound_archive_provider(&args);
    assert!(sounds.extract(r"sound\fx\drs\~dlc01\drs_dlc01_gate_close.wav").is_some());
}

/// LMC-AST-002 — archive-versus-archive precedence: the listed (official) archives first, then the paired ones, so a
/// Fallout 4 DLC's `- Main.ba2` precombine re-bake wins over the base game's `MeshesExtra` copy of the same path, with
/// only the base archive named on the command line (the #3637 collision, now reached through pairing).
#[test]
#[ignore = "needs Fallout 4 game data on disk"]
fn a_paired_archive_outranks_the_listed_archives() {
    let data = fo4_data_dir();
    if !installed(&data, &FO4_COLLIDING_ARCHIVES) {
        return;
    }
    let [base_path, dlc_path] = FO4_COLLIDING_ARCHIVES.map(|name| data.join(name));
    let base = byroredux_bsa::Ba2Archive::open(&base_path).expect("open base MeshesExtra.ba2");
    let dlc = byroredux_bsa::Ba2Archive::open(&dlc_path).expect("open DLCCoast - Main.ba2");
    let collision = differing_precombine(&base, &dlc);
    let args = activated_args(&data, &["Fallout4 - MeshesExtra.ba2"], &["Fallout4.esm"], "DLCCoast.esm");
    let resolved = build_texture_provider(&args).extract_mesh(collision).expect("the collision path resolves");
    assert_eq!(resolved, dlc.extract(collision).unwrap(), "the DLC's paired archive must win over the listed base archive");
}
