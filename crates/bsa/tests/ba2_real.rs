//! Real-data BA2 reader regression tests (FO4-DIM2-05 / #587).
//!
//! Pre-#587 the `byroredux-bsa` crate shipped 11 synthetic unit tests
//! with **zero** byte-equality coverage against vanilla archives.
//! Real-data exercise piggy-backed on `byroredux-nif` / `byroredux-bgsm`
//! tests, which assert downstream parse success but never extracted-byte
//! correctness. The session-7 458,617-file brute-force sweep that
//! validated the reader end-to-end was external; nothing in CI guarded
//! against a future regression flipping a single byte in the GNRL or
//! DX10 path.
//!
//! These tests close that gap. The synthetic uncompressed-GNRL test
//! (`uncompressed_gnrl_packed_size_zero_round_trips`) runs unconditionally
//! — the audit's #587 specifically called out the
//! `packed_size == 0` branch as having zero coverage anywhere in the
//! crate, and a fully-in-memory archive needs no game data.
//!
//! The remaining tests are `#[ignore]`-gated on `BYROREDUX_FO4_DATA`
//! and run on demand via:
//! ```sh
//! cargo test -p byroredux-bsa --test ba2_real -- --ignored
//! ```

use byroredux_bsa::{Ba2Archive, Ba2Variant};
use std::io::Write;
use std::path::PathBuf;

/// #3850 — the strict lane for real-data tests.
///
/// `BYROREDUX_REQUIRE_GAME_DATA=1` turns an absent corpus into a hard
/// failure instead of a silent libtest `ok`. Without it the `--ignored`
/// lane — the only lane these `#[ignore]`d tests ever execute in —
/// records a pass for a test that never touched a byte of game data, so
/// a green run is not evidence of anything. This is the Rust-side
/// counterpart of the shell gates' "explicit SKIP with exit code 77,
/// never a pass" rule (`docs/smoke-tests/README.md`, #3003).
#[track_caller]
fn require_game_data(env_var: &str, tried: &std::path::Path) {
    if std::env::var("BYROREDUX_REQUIRE_GAME_DATA").is_ok_and(|v| v != "0") {
        panic!(
            "BYROREDUX_REQUIRE_GAME_DATA is set, but no game data was found: \
             {env_var} is unset (or names a non-directory) and the default \
             {tried:?} is not a directory"
        );
    }
}

/// #4660 — the data directory resolved but lacks an archive the test needs.
/// Under the strict lane that is a failure naming the file: a green skip here
/// is exactly the hole #3850 closed for the data directory itself.
/// #7847 — the helper tests the path itself and says whether the caller may go on, so a caller cannot reach
/// the strict panic with an archive that is there.
#[track_caller]
fn archive_present(path: &std::path::Path) -> bool {
    if path.is_file() {
        return true;
    }
    if std::env::var("BYROREDUX_REQUIRE_GAME_DATA").is_ok_and(|v| v != "0") {
        panic!("BYROREDUX_REQUIRE_GAME_DATA is set, but {path:?} is not a file");
    }
    eprintln!("Skipping: {path:?} not found");
    false
}

/// Resolve a `Data/` directory from an env var, falling back to the
/// canonical Steam install path on the dev machine. Mirrors the
/// `crates/nif/tests/common/mod.rs::game_data_dir` pattern so all
/// real-data tests gate the same way. Returns `None` — after
/// [`require_game_data`]'s strict-lane verdict — when neither resolves,
/// so the caller can skip cleanly.
fn data_dir(env_var: &str, fallback: &str) -> Option<PathBuf> {
    if let Some(v) = std::env::var(env_var).ok().filter(|s| !s.is_empty()) {
        let p = PathBuf::from(&v);
        if p.is_dir() {
            return Some(p);
        }
        // #3850: an explicitly-set override is BINDING. Silently reading the
        // hardcoded dev-machine path instead would report results from a
        // different install than the operator named.
        panic!("{env_var} points to {v:?}, which is not a directory");
    }
    let p = PathBuf::from(fallback);
    if p.is_dir() {
        return Some(p);
    }
    require_game_data(env_var, &p);
    None
}

fn fo4_data_dir() -> Option<PathBuf> {
    data_dir(
        "BYROREDUX_FO4_DATA",
        "/mnt/data/SteamLibrary/steamapps/common/Fallout 4/Data",
    )
}

fn fo76_data_dir() -> Option<PathBuf> {
    data_dir(
        "BYROREDUX_FO76_DATA",
        "/mnt/data/SteamLibrary/steamapps/common/Fallout76/Data",
    )
}

fn fo3_data_dir() -> Option<PathBuf> {
    data_dir(
        "BYROREDUX_FO3_DATA",
        "/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data",
    )
}

/// Pick an arbitrary entry from the archive's listing. Used by the
/// real-data tests so a BA2 patch revision that renames Power Armor
/// meshes doesn't silently fail to find a hardcoded path. We don't
/// care WHICH file we extract — just that *some* extraction succeeds
/// and produces bytes that pass the magic check.
fn pick_entry(archive: &Ba2Archive, suffix: &str) -> Option<String> {
    archive
        .list_files()
        .into_iter()
        .find(|p| p.ends_with(suffix))
        .map(|s| s.to_string())
}

// ── Synthetic uncompressed-GNRL coverage (always runs) ──────────────

/// Hand-build a 1-file BA2 v1 GNRL with `packed_size = 0` (the
/// "no compression" sentinel that vanilla archives essentially never
/// emit). Verifies the archive reader byte-equality round-trips the
/// raw payload through `extract`. Pre-#587 this branch had zero
/// coverage anywhere in the crate.
#[test]
fn uncompressed_gnrl_packed_size_zero_round_trips() {
    // Synthetic payload — 64 bytes of structured data so a corrupt
    // extract is obvious from the assertion message.
    let payload: Vec<u8> = (0u8..64).collect();
    let path_in_archive = "test\\synth.bin";

    // ── Header (24 bytes): BTDX + version + GNRL + file_count + name_table_offset
    let mut buf = Vec::new();
    buf.extend_from_slice(b"BTDX"); // magic
    buf.extend_from_slice(&1u32.to_le_bytes()); // version 1 (FO4 baseline)
    buf.extend_from_slice(b"GNRL"); // type tag
    buf.extend_from_slice(&1u32.to_le_bytes()); // file count = 1
                                                // name_table_offset placeholder — patched after we know the layout.
    let name_table_offset_pos = buf.len();
    buf.extend_from_slice(&0u64.to_le_bytes());

    // ── Single 36-byte GNRL record ──
    // The BA2 reader hashes paths via `normalize_path` so name_hash /
    // ext / dir_hash don't have to be authentic — they're never used
    // for lookup. Padding must be `0xBAADF00D` to match the real
    // format (the reader logs a debug-level warn on mismatch but still
    // parses the record, so a placeholder works either way; we use the
    // canonical value so the format reads cleanly).
    let record_pos = buf.len();
    buf.extend_from_slice(&[0u8; 4]); // name_hash
    buf.extend_from_slice(b"bin\0"); // ext
    buf.extend_from_slice(&[0u8; 4]); // dir_hash
    buf.extend_from_slice(&0u32.to_le_bytes()); // flags
    let offset_field_pos = buf.len();
    buf.extend_from_slice(&0u64.to_le_bytes()); // offset (patched)
    buf.extend_from_slice(&0u32.to_le_bytes()); // packed_size = 0 (uncompressed)
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes()); // unpacked_size
    buf.extend_from_slice(&0xBAADF00Du32.to_le_bytes()); // padding sentinel
    debug_assert_eq!(buf.len() - record_pos, 36);

    // ── Payload data ──
    let payload_offset = buf.len() as u64;
    buf.extend_from_slice(&payload);

    // ── Name table: u16 length + path bytes ──
    let name_table_offset = buf.len() as u64;
    buf.extend_from_slice(&(path_in_archive.len() as u16).to_le_bytes());
    buf.extend_from_slice(path_in_archive.as_bytes());

    // Patch the placeholders.
    buf[offset_field_pos..offset_field_pos + 8].copy_from_slice(&payload_offset.to_le_bytes());
    buf[name_table_offset_pos..name_table_offset_pos + 8]
        .copy_from_slice(&name_table_offset.to_le_bytes());

    // Write to a temporary file so the reader can `mmap`/`File::open`
    // it through the standard path (the reader doesn't expose an
    // in-memory entry point).
    let tmp = std::env::temp_dir().join(format!(
        "byroredux-test-{}-uncompressed-gnrl.ba2",
        std::process::id(),
    ));
    {
        let mut f = std::fs::File::create(&tmp).expect("create tmp BA2");
        f.write_all(&buf).expect("write tmp BA2");
    }

    let result = (|| -> Result<(), String> {
        let archive = Ba2Archive::open(&tmp).map_err(|e| format!("open: {e}"))?;
        assert_eq!(archive.version(), 1);
        assert_eq!(archive.variant(), Ba2Variant::General);
        assert_eq!(archive.file_count(), 1);

        // Path lookup is case + slash insensitive.
        assert!(archive.contains(path_in_archive));
        assert!(archive.contains("TEST/SYNTH.BIN"));

        let extracted = archive
            .extract(path_in_archive)
            .map_err(|e| format!("extract: {e}"))?;
        if extracted != payload {
            return Err(format!(
                "extracted bytes diverge from synth payload — len {} vs {}, \
                 first 16: {:?} vs {:?}",
                extracted.len(),
                payload.len(),
                &extracted[..extracted.len().min(16)],
                &payload[..payload.len().min(16)]
            ));
        }
        Ok(())
    })();

    // Always clean up the tmp file before re-raising any assertion.
    let _ = std::fs::remove_file(&tmp);
    result.expect("uncompressed-GNRL synth round-trip");
}

// ── Real-FO4 BA2 coverage (gated, opt-in via `--ignored`) ───────────

/// FO4 v8 GNRL — open `Fallout4 - Meshes.ba2`, extract a real NIF,
/// assert the first bytes spell out the Gamebryo magic header (the
/// audit's "first 4 bytes = `Game`" check). The exact entry path is
/// resolved through `list_files` so a future BA2 patch revision that
/// reshuffles Power Armor meshes doesn't silently break the test.
#[test]
#[ignore = "needs FO4 game data on disk"]
fn fo4_meshes_ba2_v8_gnrl_extracts_nif_with_gamebryo_magic() {
    let Some(data) = fo4_data_dir() else {
        eprintln!("Skipping: BYROREDUX_FO4_DATA not set and default path missing");
        return;
    };
    let archive_path = data.join("Fallout4 - Meshes.ba2");
    if !archive_present(&archive_path) {
        return;
    }

    let archive = Ba2Archive::open(&archive_path).expect("open FO4 Meshes.ba2");
    assert_eq!(archive.version(), 8, "FO4 Meshes.ba2 must be v8");
    assert_eq!(archive.variant(), Ba2Variant::General);
    assert!(
        archive.file_count() > 1000,
        "FO4 Meshes.ba2 ships ~42k entries; got {}",
        archive.file_count()
    );

    let entry = pick_entry(&archive, ".nif").expect("at least one .nif in FO4 Meshes.ba2");
    let bytes = archive
        .extract(&entry)
        .unwrap_or_else(|e| panic!("extract '{entry}' failed: {e}"));
    assert!(
        bytes.len() >= 20,
        "NIF '{entry}' decompressed to {} bytes — too small to carry the magic header",
        bytes.len()
    );
    // First 4 bytes spell "Game" (start of "Gamebryo File Format").
    assert_eq!(
        &bytes[..4],
        b"Game",
        "extracted '{entry}' lacks Gamebryo magic; got {:?}",
        &bytes[..4]
    );
}

/// FO4 v7 DX10 — open `Fallout4 - Textures1.ba2`, extract a known
/// cubemap, assert the synthesized DDS carries the magic + the DX10
/// `D3D10_RESOURCE_MISC_TEXTURECUBE` flag in its extended header.
#[test]
#[ignore = "needs FO4 game data on disk"]
fn fo4_textures1_ba2_v7_dx10_synthesizes_cubemap_dds() {
    let Some(data) = fo4_data_dir() else {
        eprintln!("Skipping: BYROREDUX_FO4_DATA not set and default path missing");
        return;
    };
    let archive_path = data.join("Fallout4 - Textures1.ba2");
    if !archive_present(&archive_path) {
        return;
    }

    let archive = Ba2Archive::open(&archive_path).expect("open FO4 Textures1.ba2");
    assert_eq!(archive.version(), 7, "FO4 Textures1.ba2 must be v7");
    assert_eq!(archive.variant(), Ba2Variant::Dx10);

    // Cubemap files in FO4 use the `\cubemaps\` directory and a
    // `_e.dds` / `cube*.dds` name. Pick whichever is present so a
    // single-name rename in a patch doesn't break the test.
    let cubemap = archive
        .list_files()
        .into_iter()
        .find(|p| p.contains("\\cubemaps\\") && p.ends_with(".dds"))
        .map(|s| s.to_string())
        .expect("FO4 Textures1.ba2 must ship at least one cubemap");

    let dds = archive
        .extract(&cubemap)
        .unwrap_or_else(|e| panic!("extract '{cubemap}' failed: {e}"));
    assert!(
        dds.len() > 148,
        "DDS for '{cubemap}' must include header + payload; got {} bytes",
        dds.len()
    );
    // DDS magic.
    assert_eq!(
        &dds[..4],
        b"DDS ",
        "extracted '{cubemap}' lacks DDS magic; got {:?}",
        &dds[..4]
    );

    // DX10 extended header sits at offset 128. Layout (per ba2.rs:638):
    //   128..132 dxgiFormat
    //   132..136 resourceDimension
    //   136..140 miscFlag           ← cubemap bit lives here
    //   140..144 arraySize          (must be 6 for cubemaps per #593)
    //   144..148 miscFlags2
    let misc_flag = u32::from_le_bytes(dds[136..140].try_into().unwrap());
    let array_size = u32::from_le_bytes(dds[140..144].try_into().unwrap());
    const D3D10_MISC_TEXTURECUBE: u32 = 0x0000_0004;
    assert!(
        misc_flag & D3D10_MISC_TEXTURECUBE != 0,
        "cubemap '{cubemap}' must carry D3D10_RESOURCE_MISC_TEXTURECUBE \
         (0x4) in its DX10 extended-header miscFlag; got 0x{misc_flag:08x}"
    );
    assert_eq!(
        array_size, 6,
        "cubemap '{cubemap}' must report arraySize = 6 (DX10 spec / #593); got {array_size}"
    );
}

/// Brute-force regression sweep — open `Fallout4 - Meshes.ba2` and
/// extract every NIF entry, asserting zero errors. Mirrors the
/// session-7 458,617-file external sweep but committed as a CI guard.
/// `#[ignore]`-gated because the full extract takes several seconds
/// and hits ~10 GB of disk I/O; opt-in via `--ignored`.
#[test]
#[ignore = "needs FO4 game data on disk"]
fn fo4_meshes_ba2_v8_brute_force_extract_zero_errors() {
    let Some(data) = fo4_data_dir() else {
        eprintln!("Skipping: BYROREDUX_FO4_DATA not set and default path missing");
        return;
    };
    let archive_path = data.join("Fallout4 - Meshes.ba2");
    if !archive_present(&archive_path) {
        return;
    }

    let archive = Ba2Archive::open(&archive_path).expect("open FO4 Meshes.ba2");
    let entries: Vec<String> = archive
        .list_files()
        .into_iter()
        .filter(|p| p.ends_with(".nif"))
        .map(|s| s.to_string())
        .collect();
    assert!(
        entries.len() > 30_000,
        "FO4 Meshes.ba2 ships ~35k NIFs; got {}",
        entries.len()
    );

    let mut errors: Vec<(String, String)> = Vec::new();
    let mut total_bytes: u64 = 0;
    for path in &entries {
        match archive.extract(path) {
            Ok(bytes) => total_bytes += bytes.len() as u64,
            Err(e) => {
                errors.push((path.clone(), e.to_string()));
                if errors.len() >= 16 {
                    // Stop accumulating once we have a representative
                    // sample — printing 35k error lines isn't useful.
                    break;
                }
            }
        }
    }

    eprintln!(
        "FO4 brute-force extract: {} NIFs, {:.1} GB total, {} errors",
        entries.len(),
        total_bytes as f64 / 1_073_741_824.0,
        errors.len(),
    );
    if !errors.is_empty() {
        for (path, err) in &errors {
            eprintln!("  ERR  {path}: {err}");
        }
        panic!(
            "FO4 Meshes.ba2 extract sweep produced {} errors (audit: must be 0)",
            errors.len()
        );
    }
}

// ── Real-Starfield BA2 coverage (gated, opt-in via `--ignored`) ─────

fn starfield_data_dir() -> Option<PathBuf> {
    data_dir(
        "BYROREDUX_STARFIELD_DATA",
        "/mnt/data/SteamLibrary/steamapps/common/Starfield/Data",
    )
}

/// Starfield v2 GNRL — open `Starfield - Meshes01.ba2`, extract a real
/// NIF, assert the first four bytes spell the Gamebryo magic `"Game"`.
/// This guards the v2 GNRL extraction path that was only verified by a
/// one-shot external sweep in session 7 (#756).
#[test]
#[ignore = "needs Starfield game data on disk"]
fn starfield_meshes01_ba2_v2_gnrl_extracts_nif_with_starfield_magic() {
    let Some(data) = starfield_data_dir() else {
        eprintln!("Skipping: BYROREDUX_STARFIELD_DATA not set and default path missing");
        return;
    };
    let archive_path = data.join("Starfield - Meshes01.ba2");
    if !archive_present(&archive_path) {
        return;
    }

    let archive = Ba2Archive::open(&archive_path).expect("open Starfield Meshes01.ba2");
    assert_eq!(archive.version(), 2, "Starfield Meshes01.ba2 must be v2");
    assert_eq!(archive.variant(), Ba2Variant::General);
    assert!(
        archive.file_count() > 10_000,
        "Starfield Meshes01.ba2 ships >300k entries; got {}",
        archive.file_count()
    );

    let entry = pick_entry(&archive, ".nif").expect("at least one .nif in Starfield Meshes01.ba2");
    let bytes = archive
        .extract(&entry)
        .unwrap_or_else(|e| panic!("extract '{entry}' failed: {e}"));
    assert!(
        bytes.len() >= 20,
        "NIF '{entry}' decompressed to {} bytes — too small for magic header",
        bytes.len()
    );
    assert_eq!(
        &bytes[..4],
        b"Game",
        "extracted '{entry}' lacks Gamebryo magic; got {:?}",
        &bytes[..4]
    );
}

/// Starfield v3 DX10 — open `Starfield - Textures01.ba2`, extract a
/// DDS, assert DDS magic and that the decompressed buffer is non-trivial.
/// This specifically guards the v3 LZ4-block decompression path
/// (`compression_method = 3` in the 12-byte v3 header extension) that
/// was only exercised externally (#756).
#[test]
#[ignore = "needs Starfield game data on disk"]
fn starfield_textures01_ba2_v3_dx10_extracts_lz4_block_dds() {
    let Some(data) = starfield_data_dir() else {
        eprintln!("Skipping: BYROREDUX_STARFIELD_DATA not set and default path missing");
        return;
    };
    let archive_path = data.join("Starfield - Textures01.ba2");
    if !archive_present(&archive_path) {
        return;
    }

    let archive = Ba2Archive::open(&archive_path).expect("open Starfield Textures01.ba2");
    assert_eq!(archive.version(), 3, "Starfield Textures01.ba2 must be v3");
    assert_eq!(archive.variant(), Ba2Variant::Dx10);

    let entry =
        pick_entry(&archive, ".dds").expect("at least one .dds in Starfield Textures01.ba2");
    let dds = archive
        .extract(&entry)
        .unwrap_or_else(|e| panic!("extract '{entry}' failed: {e}"));
    assert!(
        dds.len() > 128,
        "DDS '{entry}' must include header + payload; got {} bytes",
        dds.len()
    );
    assert_eq!(
        &dds[..4],
        b"DDS ",
        "extracted '{entry}' lacks DDS magic; got {:?}",
        &dds[..4]
    );
    // LZ4 round-trip smoke: at least one byte in the mip data must be non-zero.
    assert!(
        dds[128..].iter().any(|&b| b != 0),
        "DDS '{entry}' payload appears to be all-zero after LZ4 decompress (decompression bug?)"
    );
}

/// Starfield corpus-wide BA2 sweep — discovers every `Starfield - *.ba2`
/// (plus the `Constellation - *` Shattered Space DLC archives) in the
/// data directory at runtime, opens each via `Ba2Archive::open`, and
/// extracts one representative entry per archive. Reports per-archive
/// pass/fail rather than aborting on the first failure so a single
/// corrupted archive doesn't mask the rest of the corpus.
///
/// Mirrors `fo4_meshes_ba2_v8_brute_force_extract_zero_errors` but
/// scoped to the slower whole-corpus walk (~30 archives, dozens of GB
/// when fully read; the per-archive single-entry sample keeps wall-time
/// reasonable). Session 7 validated this externally — this test pins the
/// claim in-tree so post-Shattered-Space content updates that drop or
/// rename archives surface as a test diff rather than silent regression.
/// See #1184.
///
/// Failure modes the sweep catches:
/// - new archive version (unknown major bytes-out at open)
/// - DDS / DX10 header reconstruction divergence on a corpus subset
/// - LZ4 block decompression on the v3 sub-corpus
/// - GNRL extraction on the v2 / v3 mesh sub-corpus
#[test]
#[ignore = "needs Starfield game data on disk"]
fn starfield_full_corpus_ba2_sweep() {
    let Some(data) = starfield_data_dir() else {
        eprintln!("Skipping: BYROREDUX_STARFIELD_DATA not set and default path missing");
        return;
    };

    // Discover every Bethesda BA2 in the Data directory. The
    // `Starfield - *.ba2` glob covers the base game; the
    // `Constellation - *.ba2` set covers Shattered Space; CC / mod
    // archives also drop into the same directory so we accept any
    // `.ba2`. Filter out non-Bethesda producers downstream if needed.
    let mut archives: Vec<PathBuf> = match std::fs::read_dir(&data) {
        Ok(rd) => rd
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.extension()
                    .and_then(|x| x.to_str())
                    .map(|x| x.eq_ignore_ascii_case("ba2"))
                    .unwrap_or(false)
            })
            .collect(),
        // #4660 — the directory resolved (`starfield_data_dir` checked it),
        // so failing to list it is an environment fault, not missing data.
        Err(e) => panic!("unable to read {data:?}: {e}"),
    };
    archives.sort();
    assert!(
        !archives.is_empty(),
        "Starfield Data dir at {data:?} has no .ba2 files — environment misconfigured?",
    );

    #[derive(Debug)]
    struct ArchiveResult {
        path: PathBuf,
        version: Option<u32>,
        variant: Option<Ba2Variant>,
        outcome: Result<(String, usize), String>,
    }

    let mut results: Vec<ArchiveResult> = Vec::with_capacity(archives.len());
    for path in &archives {
        let outcome = match Ba2Archive::open(path) {
            Err(e) => ArchiveResult {
                path: path.clone(),
                version: None,
                variant: None,
                outcome: Err(format!("open failed: {e}")),
            },
            Ok(archive) => {
                let version = archive.version();
                let variant = archive.variant();
                // GNRL archives are loose-file blobs (.nif / .psc / .strings / ...);
                // DX10 archives are textures. Pick a suffix the variant
                // actually carries: ".nif" / ".pex" / ".psc" / ".strings"
                // for GNRL, ".dds" for DX10.
                let suffix: &[&str] = match variant {
                    Ba2Variant::General => &[".nif", ".pex", ".psc", ".strings"],
                    Ba2Variant::Dx10 => &[".dds"],
                };
                let entry = suffix
                    .iter()
                    .find_map(|s| pick_entry(&archive, s))
                    .or_else(|| {
                        archive
                            .list_files()
                            .into_iter()
                            .next()
                            .map(|s| s.to_string())
                    });
                let outcome = match entry {
                    None => Err("archive has zero listable entries".to_string()),
                    Some(e) => match archive.extract(&e) {
                        Ok(bytes) => Ok((e, bytes.len())),
                        Err(err) => Err(format!("extract '{e}' failed: {err}")),
                    },
                };
                ArchiveResult {
                    path: path.clone(),
                    version: Some(version),
                    variant: Some(variant),
                    outcome,
                }
            }
        };
        results.push(outcome);
    }

    let mut failures: Vec<&ArchiveResult> = Vec::new();
    for r in &results {
        let name = r.path.file_name().and_then(|s| s.to_str()).unwrap_or("?");
        match &r.outcome {
            Ok((entry, bytes)) => {
                eprintln!(
                    "  OK   {name}  v{}  {:?}  → '{entry}' ({} bytes)",
                    r.version.unwrap_or(0),
                    r.variant.unwrap(),
                    bytes,
                );
            }
            Err(e) => {
                eprintln!(
                    "  ERR  {name}  v{}  {:?}  : {e}",
                    r.version.map(|v| v as i32).unwrap_or(-1),
                    r.variant,
                );
                failures.push(r);
            }
        }
    }
    eprintln!(
        "Starfield BA2 corpus sweep: {} archives, {} OK, {} failures",
        results.len(),
        results.len() - failures.len(),
        failures.len(),
    );
    if !failures.is_empty() {
        panic!(
            "Starfield corpus sweep produced {} archive failures (audit #1184: must be 0)",
            failures.len()
        );
    }
}

/// Starfield v2 DX10 (zlib) — open `Constellation - Textures.ba2`,
/// extract a DDS, assert DDS magic. This guards the DX10 path for
/// Starfield DLC archives that use v2 (zlib) rather than v3 (LZ4),
/// ensuring we don't gate extraction on archive type_tag alone (#756).
#[test]
#[ignore = "needs Starfield game data on disk"]
fn starfield_constellation_textures_ba2_v2_dx10_extracts_zlib_dds() {
    let Some(data) = starfield_data_dir() else {
        eprintln!("Skipping: BYROREDUX_STARFIELD_DATA not set and default path missing");
        return;
    };
    let archive_path = data.join("Constellation - Textures.ba2");
    if !archive_present(&archive_path) {
        return;
    }

    let archive = Ba2Archive::open(&archive_path).expect("open Constellation Textures.ba2");
    assert_eq!(
        archive.version(),
        2,
        "Constellation Textures.ba2 must be v2"
    );
    assert_eq!(archive.variant(), Ba2Variant::Dx10);

    let entry =
        pick_entry(&archive, ".dds").expect("at least one .dds in Constellation Textures.ba2");
    let dds = archive
        .extract(&entry)
        .unwrap_or_else(|e| panic!("extract '{entry}' failed: {e}"));
    assert!(
        dds.len() > 128,
        "DDS '{entry}' must include header + payload; got {} bytes",
        dds.len()
    );
    assert_eq!(
        &dds[..4],
        b"DDS ",
        "extracted '{entry}' lacks DDS magic; got {:?}",
        &dds[..4]
    );
}

// ── #4665 (PAR-D4-2026-09-21-03) — the missing corpus sweeps ─────────

/// #4665 — every FO76 `.ba2` must open and yield a non-empty listing.
/// FO76's Data held 40 `.ba2` files after the 2026-09-20 archive
/// rewrite (43 after the 2026-10-24 patch; the census is a floor, #6482) (including the `SeventySix - GeneratedTextures0N.ba2` DX10
/// family this crate had never exercised), and none had a test.
#[test]
#[ignore = "needs FO76 game data on disk"]
fn fo76_ba2_corpus_opens_and_lists() {
    let Some(data) = fo76_data_dir() else {
        return;
    };
    let mut opened = 0usize;
    let mut entries = 0u64;
    let mut extracted = 0u64;
    let mut errors = Vec::new();
    for entry in std::fs::read_dir(&data).expect("read FO76 Data") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("ba2") {
            continue;
        }
        let archive = Ba2Archive::open(&path)
            .unwrap_or_else(|e| panic!("FO76 archive {:?} must open: {e}", path));
        let count = archive.file_count();
        assert!(count > 0, "FO76 archive {:?} lists no files", path);
        entries += count as u64;
        let files = archive.list_files();
        assert_eq!(count, files.len(), "FO76 archive {:?} listing count", path);
        for file in files {
            match archive.extract(file) {
                Ok(_) => extracted += 1,
                Err(error) => {
                    errors.push((path.clone(), file.to_string(), error.to_string()));
                    if errors.len() >= 16 {
                        break;
                    }
                }
            }
        }
        if errors.len() >= 16 {
            break;
        }
        opened += 1;
    }
    eprintln!("[FO76] opened {opened} BA2 archives, {entries} entries, {extracted} extracted, {} errors", errors.len());
    // #6482 — the extract-everything check runs BEFORE the census, and the census
    // is a floor. FO76 is a live-service title: the 2026-10-24 patch took the
    // archive count from 40 to 43, and an exact pin run first hid whether the
    // rewritten archives still extracted. A shortfall is a real loss; growth reads
    // as "corpus changed, re-measure".
    assert_eq!(extracted, entries, "not every FO76 BA2 entry extracted: {errors:?}");
    assert!(opened >= FO76_BA2_ARCHIVE_FLOOR, "FO76 BA2 archive census fell below {FO76_BA2_ARCHIVE_FLOOR}: {opened}");
    assert!(entries >= FO76_BA2_ENTRY_FLOOR, "FO76 BA2 file census fell below {FO76_BA2_ENTRY_FLOOR}: {entries}");
    if opened != FO76_BA2_ARCHIVE_MEASURED {
        eprintln!("[FO76] archive count is {opened} (last measured {FO76_BA2_ARCHIVE_MEASURED}) — corpus changed; re-measure");
    }
}

/// #6482 — floors from the 2026-09-20 measurement.
const FO76_BA2_ARCHIVE_FLOOR: usize = 40;
/// The archive count at the last re-measure (2026-10-24 patch); informational only.
const FO76_BA2_ARCHIVE_MEASURED: usize = 43;
const FO76_BA2_ENTRY_FLOOR: u64 = 679_240;

// #8173 — the reference FO4 install has 371,595 entries in these 21 base
// archives. Allow small patch changes. DLC and Creation Club are optional
// and must never compensate for missing base archives or entries.
const FO4_BASE_ARCHIVES: &[&str] = &[
    "Fallout4 - Animations.ba2",
    "Fallout4 - Interface.ba2",
    "Fallout4 - Materials.ba2",
    "Fallout4 - Meshes.ba2",
    "Fallout4 - MeshesExtra.ba2",
    "Fallout4 - Misc.ba2",
    "Fallout4 - Nvflex.ba2",
    "Fallout4 - Shaders.ba2",
    "Fallout4 - Sounds.ba2",
    "Fallout4 - Startup.ba2",
    "Fallout4 - Textures1.ba2",
    "Fallout4 - Textures2.ba2",
    "Fallout4 - Textures3.ba2",
    "Fallout4 - Textures4.ba2",
    "Fallout4 - Textures5.ba2",
    "Fallout4 - Textures6.ba2",
    "Fallout4 - Textures7.ba2",
    "Fallout4 - Textures8.ba2",
    "Fallout4 - Textures9.ba2",
    "Fallout4 - TexturesPatch.ba2",
    "Fallout4 - Voices.ba2",
];
const FO4_BASE_ENTRY_FLOOR: usize = 370_000;

fn check_fo4_extraction(
    counts: &[(String, usize)],
    extracted: usize,
    errors: &[(PathBuf, String, String)],
) {
    let entries: usize = counts.iter().map(|(_, count)| count).sum();
    let opened = counts.len();
    eprintln!("[FO4] opened {opened} BA2 archives, {entries} entries, {extracted} extracted, {} errors", errors.len());
    assert!(
        errors.is_empty() && extracted == entries,
        "not every FO4 BA2 entry extracted: {errors:?}"
    );

    // Like FO76 (#6482), report changes from the last measurement separately.
    if (opened, entries) != (121, 548_138) {
        eprintln!("[FO4] corpus changed from 121 archives and 548138 entries");
    }
    let mut base_entries = 0;
    for required in FO4_BASE_ARCHIVES {
        let (_, count) = counts
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(required))
            .unwrap_or_else(|| panic!("missing required FO4 archive {required}"));
        base_entries += count;
    }
    assert!(
        base_entries >= FO4_BASE_ENTRY_FLOOR,
        "FO4 base entry count {base_entries} fell below {FO4_BASE_ENTRY_FLOOR}"
    );
}

fn fo4_base_fixture() -> Vec<(String, usize)> {
    FO4_BASE_ARCHIVES
        .iter()
        .map(|name| (name.to_ascii_lowercase(), 18_000))
        .collect()
}

#[test]
fn fo4_census_allows_variable_optional_content() {
    let mut counts = fo4_base_fixture();
    check_fo4_extraction(&counts, 378_000, &[]);
    counts.push(("DLCexample - Main.ba2".into(), 170_000));
    for i in 0..101 {
        counts.push((format!("cc{i} - Main.ba2"), 10));
    }
    check_fo4_extraction(&counts, 549_010, &[]);
}

#[test]
#[should_panic(expected = "missing required FO4 archive Fallout4 - Meshes.ba2")]
fn fo4_optional_content_cannot_replace_base_archive() {
    let mut counts = fo4_base_fixture();
    counts.retain(|(name, _)| name != "fallout4 - meshes.ba2");
    counts.push(("DLCexample - Main.ba2".into(), 200_000));
    check_fo4_extraction(&counts, 560_000, &[]);
}

#[test]
#[should_panic(expected = "FO4 base entry count")]
fn fo4_optional_content_cannot_hide_base_entry_loss() {
    let mut counts = fo4_base_fixture();
    counts[0].1 = 1;
    counts.push(("ccExample - Main.ba2".into(), 200_000));
    check_fo4_extraction(&counts, 560_001, &[]);
}

#[test]
#[should_panic(expected = "not every FO4 BA2 entry extracted")]
fn fo4_extraction_failure_precedes_census_failure() {
    let counts = vec![("ccExample - Main.ba2".into(), 1)];
    let errors = [(PathBuf::from(&counts[0].0), "file".into(), "error".into())];
    check_fo4_extraction(&counts, 0, &errors);
}

/// #5903 — extract every selected base, DLC and Creation Club entry.
#[test]
#[ignore = "needs FO4 game data on disk"]
fn fo4_ba2_vanilla_corpus_full_extract_zero_errors() {
    let Some(data) = fo4_data_dir() else {
        return;
    };
    let mut archives: Vec<_> = std::fs::read_dir(&data)
        .unwrap_or_else(|e| panic!("read FO4 Data {data:?}: {e}"))
        .map(|entry| entry.unwrap_or_else(|e| panic!("FO4 directory entry: {e}")).path())
        .filter(|path| {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            name.ends_with(".ba2")
                && (name.starts_with("fallout4 ") || name.starts_with("dlc") || name.starts_with("cc"))
        })
        .collect();
    archives.sort();
    let mut counts = Vec::new();
    let mut extracted = 0usize;
    let mut errors = Vec::new();
    for path in &archives {
        let archive = Ba2Archive::open(path)
            .unwrap_or_else(|e| panic!("FO4 archive {path:?} must open: {e}"));
        assert!(archive.file_count() > 0, "FO4 archive {path:?} lists no files");
        let files = archive.list_files();
        assert_eq!(archive.file_count(), files.len());
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        counts.push((name, files.len()));
        for file in files {
            match archive.extract(file) {
                Ok(_) => extracted += 1,
                Err(error) => {
                    errors.push((path.clone(), file.to_string(), error.to_string()));
                    if errors.len() >= 16 {
                        break;
                    }
                }
            }
        }
        if errors.len() >= 16 {
            break;
        }
    }
    check_fo4_extraction(&counts, extracted, &errors);
}

/// #4665 — the FO76 DX10 path specifically: extract one DDS texture out
/// of the GeneratedTextures family and require the DDS magic, so the
/// DX10 header reconstruction runs against FO76-era format revisions.
#[test]
#[ignore = "needs FO76 game data on disk"]
fn fo76_dx10_texture_extract_round_trips() {
    let Some(data) = fo76_data_dir() else {
        return;
    };
    let texture_archive = data.join("SeventySix - GeneratedTextures01.ba2");
    if !archive_present(&texture_archive) {
        return;
    }
    let archive = Ba2Archive::open(&texture_archive).expect("open FO76 textures");
    let dds = pick_entry(&archive, ".dds").expect("at least one .dds entry");
    let bytes = archive
        .extract(&dds)
        .unwrap_or_else(|e| panic!("extract {dds}: {e}"));
    assert!(
        bytes.len() > 4 && &bytes[0..4] == b"DDS ",
        "the extracted FO76 texture must carry the DDS magic"
    );
}

/// #4665 — the FO3 v104 BSA family gets its first test: every `.bsa`
/// in FO3's Data must open and list entries (the v104 folder/file
/// tables, string tables and the zlib extraction path are shared with
/// FNV/Skyrim but had no FO3-content pin).
#[test]
#[ignore = "needs FO3 game data on disk"]
fn fo3_bsa_corpus_opens_and_lists() {
    let Some(data) = fo3_data_dir() else {
        return;
    };
    use byroredux_bsa::BsaArchive;
    let mut opened = 0usize;
    for entry in std::fs::read_dir(&data).expect("read FO3 Data") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("bsa") {
            continue;
        }
        let archive = BsaArchive::open(&path)
            .unwrap_or_else(|e| panic!("FO3 archive {:?} must open: {e}", path));
        assert!(
            archive.file_count() > 0,
            "FO3 archive {:?} lists no files",
            path
        );
        opened += 1;
    }
    assert!(
        opened >= 3,
        "FO3 Data ships at least the Meshes/Textures/Sound triple; found {opened}"
    );
    eprintln!("[FO3] opened {opened} BSA archives");
}

/// `declared_size` is what the streaming worker budgets decoded input
/// with before it extracts, so it must equal what `extract` then returns —
/// GNRL records (FO4 meshes, zlib) and DX10 records (synthesized DDS
/// header + chunks).
#[test]
#[ignore = "needs FO4 game data on disk"]
fn fo4_declared_size_matches_extract_for_gnrl_and_dx10() {
    let Some(data) = fo4_data_dir() else {
        eprintln!("Skipping: BYROREDUX_FO4_DATA not set and default path missing");
        return;
    };
    for name in ["Fallout4 - Meshes.ba2", "Fallout4 - Textures1.ba2"] {
        let path = data.join(name);
        if !archive_present(&path) {
            continue;
        }
        let archive = Ba2Archive::open(&path).unwrap_or_else(|e| panic!("open {name}: {e}"));
        let mut mismatches = Vec::new();
        let files = archive.list_files();
        for file in &files {
            let declared = archive
                .declared_size(file)
                .unwrap_or_else(|e| panic!("{name}: declared_size({file}): {e}"));
            let extracted = archive
                .extract(file)
                .unwrap_or_else(|e| panic!("{name}: extract({file}): {e}"))
                .len();
            if declared != extracted {
                mismatches.push((file.to_string(), declared, extracted));
            }
        }
        eprintln!(
            "{name}: {} files, {} mismatches",
            files.len(),
            mismatches.len()
        );
        assert!(
            mismatches.is_empty(),
            "{name}: declared != extracted for {} files, first: {:?}",
            mismatches.len(),
            &mismatches[..mismatches.len().min(5)]
        );
    }
}
