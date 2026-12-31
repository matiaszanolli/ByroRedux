//! Integration + synthetic-fixture tests for the BSA archive reader.
//!
//! Lifted verbatim from the pre-#1118 monolithic `archive.rs::tests` module.
//! The original `use super::*;` line is replaced with explicit imports below
//! so the hash functions (which live in the sibling `hash` submodule) are
//! reachable without re-qualifying every call site.

use super::hash::{genhash_file, genhash_folder};
use super::*;
use std::collections::HashMap;
use std::fs::File;
use std::io;

/// Real-data path helpers — env-var override falling back to the
/// canonical Steam install on the reference dev machine (#1058).
/// Each test still guards via `skip_if_*_missing` so absent data
/// produces a clean skip rather than a panic.
fn fnv_data_dir() -> std::path::PathBuf {
    // #3850: an explicitly-set override is BINDING. Returning it unchecked
    // meant a typo'd or DLC-stripped path surfaced much later as a failure
    // against a directory the operator never named.
    if let Some(v) = std::env::var("BYROREDUX_FNV_DATA")
        .ok()
        .filter(|s| !s.is_empty())
    {
        let p = std::path::PathBuf::from(v);
        assert!(
            p.is_dir(),
            "BYROREDUX_FNV_DATA points to {p:?}, which is not a directory"
        );
        return p;
    }
    std::path::PathBuf::from("/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data")
}

fn skyrim_se_data_dir() -> std::path::PathBuf {
    // #3850: an explicitly-set override is BINDING. Returning it unchecked
    // meant a typo'd or DLC-stripped path surfaced much later as a failure
    // against a directory the operator never named.
    if let Some(v) = std::env::var("BYROREDUX_SKYRIMSE_DATA")
        .ok()
        .filter(|s| !s.is_empty())
    {
        let p = std::path::PathBuf::from(v);
        assert!(
            p.is_dir(),
            "BYROREDUX_SKYRIMSE_DATA points to {p:?}, which is not a directory"
        );
        return p;
    }
    std::path::PathBuf::from("/mnt/data/SteamLibrary/steamapps/common/Skyrim Special Edition/Data")
}

fn fnv_meshes_bsa() -> std::path::PathBuf {
    fnv_data_dir().join("Fallout - Meshes.bsa")
}

fn fnv_textures_bsa() -> std::path::PathBuf {
    fnv_data_dir().join("Fallout - Textures.bsa")
}

// Skyrim SE BSA v105 (LZ4) — the only Bethesda format that uses the
// LZ4 frame compression path. Pre-#569 the test surface had no
// gated regression against real v105 archives; any change to the
// frame-decoder dispatch, 24-byte folder record sizing, or u64
// file-record offset read would slip through. See SK-D2-01.
fn skyrim_meshes0_bsa() -> std::path::PathBuf {
    skyrim_se_data_dir().join("Skyrim - Meshes0.bsa")
}

fn skyrim_meshes1_bsa() -> std::path::PathBuf {
    skyrim_se_data_dir().join("Skyrim - Meshes1.bsa")
}

fn skyrim_textures0_bsa() -> std::path::PathBuf {
    skyrim_se_data_dir().join("Skyrim - Textures0.bsa")
}

fn skip_if_missing() -> bool {
    archive_missing(&fnv_meshes_bsa())
}

/// Per-archive availability gate so a test that needs Skyrim data
/// stays green when only FNV is installed (and vice versa). Mirrors
/// the FNV `skip_if_missing` pattern.
fn skip_if_skyrim_missing(path: &std::path::Path) -> bool {
    archive_missing(path)
}

/// Whether `path` is absent, so the calling `#[ignore]`d test should skip.
///
/// #4660 — these gates never consulted `BYROREDUX_REQUIRE_GAME_DATA` (#3850),
/// so the strict lane recorded every one of the Steam-disk tests below as a
/// pass without reading a byte. Under that lane an absent archive is now a
/// failure naming the path.
#[track_caller]
fn archive_missing(path: &std::path::Path) -> bool {
    if path.is_file() {
        return false;
    }
    if std::env::var("BYROREDUX_REQUIRE_GAME_DATA").is_ok_and(|v| v != "0") {
        panic!("BYROREDUX_REQUIRE_GAME_DATA is set, but {path:?} is not a file");
    }
    eprintln!("skipping: {path:?} not found");
    true
}

// ── Hash function unit tests (#361) ────────────────────────────────

#[test]
fn genhash_folder_empty_string_is_zero() {
    // Edge case: empty folder name. Algorithm returns 0 because no
    // bytes contribute to either word.
    assert_eq!(genhash_folder(b""), 0);
}

/// #622 / SK-D2-02: `genhash_folder` accepts a pre-lowercased
/// `&[u8]` per its caller-contract; case sensitivity is the
/// caller's responsibility. Pin the contract — feeding upper-case
/// bytes produces a *different* hash, which is exactly what we
/// want any future call site that forgets to lowercase to see.
#[test]
fn genhash_folder_treats_input_as_already_lowercased() {
    assert_ne!(
        genhash_folder(b"meshes\\clutter"),
        genhash_folder(b"MESHES\\CLUTTER"),
    );
}

#[test]
fn genhash_folder_depends_on_content() {
    // Different folder names should produce different hashes.
    // (Not cryptographically guaranteed, but true for any two
    // distinct non-trivial Bethesda folder names.)
    assert_ne!(
        genhash_folder(b"meshes\\clutter"),
        genhash_folder(b"meshes\\architecture"),
    );
}

#[test]
fn genhash_file_splits_on_last_dot() {
    // Extension should affect the hash; two files with the same
    // stem but different extensions must hash differently.
    assert_ne!(
        genhash_file(b"beerbottle01.nif"),
        genhash_file(b"beerbottle01.dds"),
    );
}

#[test]
fn genhash_file_handles_no_extension() {
    // A name without `.` has an empty extension: no XOR constant, a zero
    // extension rolling hash — so the file hash is the bare stem hash. A
    // trailing dot is a (one-byte) extension and must therefore differ.
    assert_eq!(genhash_file(b"noextension"), genhash_folder(b"noextension"));
    assert_ne!(genhash_file(b"noextension"), genhash_file(b"noextension."));
}

/// Regression: #449 — `genhash_file` must produce the same hash the
/// authoring tools wrote into real archives. Pinned against a known
/// stored hash from vanilla FNV `Fallout - Meshes.bsa`:
///
/// - path: `meshes\armor\raiderarmor01\f\glover.nif`
/// - stored hash: `0xc86aec30_6706e572` (verified via hex dump)
///
/// Pre-#449 the high word was computed by folding the extension
/// rolling hash on top of `stem_high` sequentially (`stem_high *
/// 0x1003f + c`), giving `0xd91bd930` — incorrect. The spec-
/// compliant formula computes the extension hash from zero and
/// adds it to `stem_high`: `0x359da633 + 0x92cd45fd = 0xc86aec30`.
///
/// The low word (`0x6706e572`) is unaffected by the bug — it was
/// correct before too, which is why HashMap path lookups worked
/// even while 119k validation warnings fired per FO3 archive open.
#[test]
fn genhash_file_matches_stored_fnv_meshes_bsa_entry() {
    // `glover.nif` is the filename component; the folder is hashed
    // separately by genhash_folder. genhash_file takes only the
    // filename.
    let computed = genhash_file(b"glover.nif");
    assert_eq!(
        computed,
        0xc86aec30_6706e572,
        "glover.nif must match FNV Meshes.bsa stored hash (low=0x{:08x} high=0x{:08x})",
        computed as u32,
        (computed >> 32) as u32,
    );
}

#[test]
#[ignore = "needs FNV game data on disk"]
fn open_fnv_meshes_bsa() {
    if skip_if_missing() {
        return;
    }
    let archive = BsaArchive::open(fnv_meshes_bsa()).unwrap();
    assert_eq!(archive.file_count(), 19587);
}

#[test]
#[ignore = "needs FNV game data on disk"]
fn list_files_contains_nif() {
    if skip_if_missing() {
        return;
    }
    let archive = BsaArchive::open(fnv_meshes_bsa()).unwrap();
    let files = archive.list_files();
    let nif_count = files.iter().filter(|f| f.ends_with(".nif")).count();
    assert!(
        nif_count > 10000,
        "expected >10k nif files, got {}",
        nif_count
    );
}

#[test]
#[ignore = "needs FNV game data on disk"]
fn contains_beer_bottle() {
    if skip_if_missing() {
        return;
    }
    let archive = BsaArchive::open(fnv_meshes_bsa()).unwrap();
    assert!(archive.contains("meshes\\clutter\\food\\beerbottle01.nif"));
    // Case insensitive
    assert!(archive.contains("Meshes\\Clutter\\Food\\BeerBottle01.nif"));
    // Forward slashes
    assert!(archive.contains("meshes/clutter/food/beerbottle01.nif"));
    // Nonexistent
    assert!(!archive.contains("meshes\\nonexistent.nif"));
}

#[test]
#[ignore = "needs FNV game data on disk"]
fn extract_beer_bottle() {
    if skip_if_missing() {
        return;
    }
    let archive = BsaArchive::open(fnv_meshes_bsa()).unwrap();
    let data = archive
        .extract("meshes\\clutter\\food\\beerbottle01.nif")
        .unwrap();
    // Should start with Gamebryo header
    assert!(
        data.starts_with(b"Gamebryo File Format"),
        "extracted data should start with NIF header, got {:?}",
        &data[..20.min(data.len())]
    );
    assert!(data.len() > 1000, "bottle nif should be >1KB");
}

#[test]
#[ignore = "needs FNV game data on disk"]
fn extract_nonexistent_fails() {
    if skip_if_missing() {
        return;
    }
    let archive = BsaArchive::open(fnv_meshes_bsa()).unwrap();
    let result = archive.extract("meshes\\nonexistent.nif");
    assert!(result.is_err());
}

#[test]
#[ignore = "needs FNV game data on disk"]
fn texture_bsa_extract_dds() {
    let tex_bsa = fnv_textures_bsa();
    if archive_missing(&tex_bsa) {
        return;
    }
    let archive = BsaArchive::open(&tex_bsa).unwrap();
    eprintln!("Textures BSA: {} files", archive.file_count());

    assert!(
        archive.contains(r"textures\clutter\food\beerbottle.dds"),
        "should contain beerbottle texture"
    );

    let data = archive
        .extract(r"textures\clutter\food\beerbottle.dds")
        .unwrap();
    eprintln!("Extracted {} bytes, first 4: {:?}", data.len(), &data[..4]);
    assert_eq!(&data[..4], b"DDS ", "should start with DDS magic");
}

#[test]
fn reject_non_bsa_file() {
    let result = BsaArchive::open("/dev/null");
    assert!(result.is_err());
}

#[test]
fn normalize_path_works() {
    assert_eq!(
        normalize_path("Meshes/Clutter/Food/Bottle.nif"),
        "meshes\\clutter\\food\\bottle.nif"
    );
    assert_eq!(
        normalize_path("MESHES\\ARMOR\\test.NIF"),
        "meshes\\armor\\test.nif"
    );
}

/// Build a `BsaArchive` directly from in-memory state for tests that
/// need to exercise `extract` with a hand-crafted `FileEntry`. The
/// constructed archive points at a small temp file containing
/// `payload`; the test controls every field of the `FileEntry` it
/// inserts so it can drive specific malformed-record paths without
/// having to forge a complete BSA on-disk header.
fn archive_with_payload(
    payload: &[u8],
    embed_file_names: bool,
    compressed_by_default: bool,
    version: u32,
    entry_path: &str,
    entry: FileEntry,
) -> BsaArchive {
    // Write the payload to a unique temp file. Using a process-id +
    // entry-path key avoids collisions when the test runner runs
    // multiple tests concurrently.
    let path = std::env::temp_dir().join(format!(
        "byroredux-bsa-#352-{}-{}.bsa",
        std::process::id(),
        entry_path.replace(['\\', '/', ':'], "_"),
    ));
    std::fs::write(&path, payload).expect("write temp BSA payload");
    let file = File::open(&path).expect("open temp BSA");
    // #4666 (PAR-D4-2026-09-21-04) — unlink immediately: the open handle
    // keeps the bytes readable for the archive's whole lifetime on Unix,
    // so no `byroredux-bsa-#352-*` litter accumulates in the temp dir
    // across runs (the audit counted 30 files from 5 runs). The ignored
    // result is the Windows story — an open file cannot be unlinked
    // there, which degrades to exactly the pre-fix behaviour instead of
    // failing the test.
    let _ = std::fs::remove_file(&path);
    let mut files = HashMap::new();
    files.insert(normalize_path(entry_path), entry);
    BsaArchive {
        file,
        version,
        compressed_by_default,
        embed_file_names,
        files,
        folder_count: 0,
        folder_hash_mismatches: 0,
    }
}

/// Regression: #352 — extracting an entry whose record `size` is
/// smaller than the embedded-name prefix (impossible in vanilla
/// Bethesda BSAs but achievable in a hostile or corrupt third-party
/// archive) used to underflow `entry.size - name_prefix_len` in the
/// release build (wrapping to ~4 GB → giant `vec![0u8; ...]` abort)
/// and panic in the debug build. The fix uses `checked_sub` and
/// returns `InvalidData`.
#[test]
fn extract_rejects_size_smaller_than_embedded_name_prefix() {
    // Payload: 1 byte name length (5) + 5 name bytes. The total
    // recorded `size` (3) is intentionally less than 1 + 5 = 6.
    let payload = [5u8, b'h', b'e', b'l', b'l', b'o', 0, 0, 0, 0];
    let archive = archive_with_payload(
        &payload,
        true, // embed_file_names ON
        false,
        104,
        "x.dds",
        FileEntry {
            offset: 0,
            size: 3,
            compression_toggle: false,
            unknown_size_flag: false,
        },
    );
    let err = archive
        .extract("x.dds")
        .expect_err("malformed entry must be rejected");
    assert_eq!(err.kind(), io::ErrorKind::InvalidData, "got: {err}");
    let msg = err.to_string();
    assert!(
        msg.contains("smaller than embedded name prefix"),
        "expected name-prefix error, got: {msg}"
    );
}

/// Regression: #352 — extracting a compressed entry whose payload
/// size after the embedded-name strip is smaller than 4 (too short
/// to even hold the original-size header) used to underflow
/// `data_size - 4`. Same wrap-then-OOM/abort vector.
#[test]
fn extract_rejects_compressed_payload_too_short() {
    // 4 bytes are needed for the original-size header alone. We
    // make `entry.size = 3` with no embedded-name prefix; the
    // `data_size.checked_sub(4)` must reject before we read past
    // the (1-byte-too-short) buffer.
    let payload = [0u8, 0, 0, 0, 0, 0, 0, 0]; // 8 bytes is plenty for the test
    let archive = archive_with_payload(
        &payload,
        false, // no embedded names
        true,  // compressed-by-default ON
        104,
        "y.dds",
        FileEntry {
            offset: 0,
            size: 3, // < 4 bytes — too short to hold the size header
            compression_toggle: false,
            unknown_size_flag: false,
        },
    );
    let err = archive
        .extract("y.dds")
        .expect_err("compressed-but-too-short entry must be rejected");
    assert_eq!(err.kind(), io::ErrorKind::InvalidData, "got: {err}");
    let msg = err.to_string();
    assert!(
        msg.contains("compressed payload too short"),
        "expected payload-too-short error, got: {msg}"
    );
}

/// #5073 / #5660 — the vanilla zero-byte placeholder shape: a compressed
/// record of exactly 4 bytes (an original-size header of 0, no stream).
/// It must extract as an empty file, agreeing with `declared_size`, on
/// both the zlib (v103/v104) and LZ4-frame (v105) arms — never via the
/// decoder, whose empty-input behaviour changed between flate2 1.1.9
/// (`Ok(0)`) and 1.1.10 (`UnexpectedEof`).
#[test]
fn extract_returns_empty_for_a_zero_size_compressed_placeholder() {
    for version in [103u32, 104, 105] {
        let entry_path = format!("placeholder_{version}.txt");
        let archive = archive_with_payload(
            &[0u8, 0, 0, 0],
            false,
            true, // compressed-by-default ON
            version,
            &entry_path,
            FileEntry {
                offset: 0,
                size: 4, // the size header alone
                compression_toggle: false,
                unknown_size_flag: false,
            },
        );
        assert_eq!(
            archive.declared_size(&entry_path).expect("declared size"),
            0,
            "v{version}"
        );
        let bytes = archive
            .extract(&entry_path)
            .unwrap_or_else(|e| panic!("v{version}: empty placeholder must extract: {e}"));
        assert!(bytes.is_empty(), "v{version}: got {} bytes", bytes.len());
    }
}

/// #5660 — the same 4-byte shape whose header claims a non-zero size has
/// nothing to inflate: that is a corrupt record, reported with the entry
/// name, not an empty or short success.
#[test]
fn extract_rejects_a_nonzero_size_with_no_compressed_stream() {
    for version in [104u32, 105] {
        let entry_path = format!("liar_{version}.txt");
        let archive = archive_with_payload(
            &5u32.to_le_bytes(),
            false,
            true,
            version,
            &entry_path,
            FileEntry {
                offset: 0,
                size: 4,
                compression_toggle: false,
                unknown_size_flag: false,
            },
        );
        let err = archive
            .extract(&entry_path)
            .expect_err("a declared size with no stream must be rejected");
        assert_eq!(err.kind(), io::ErrorKind::InvalidData, "v{version}: {err}");
        let msg = err.to_string();
        assert!(
            msg.contains("carries no compressed stream") && msg.contains(&entry_path),
            "v{version}: expected the empty-stream error naming the entry, got: {msg}"
        );
    }
}

/// Embedded name prefix + compressed body: `extract` reads positionally, so
/// the bstring skip and the 4-byte original-size header are pure offset
/// arithmetic. A one-byte slip here returns a garbage inflate, not a short
/// read, so pin the whole layout end to end.
#[test]
fn extract_skips_embedded_name_before_compressed_body() {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    let body = b"embedded-name + zlib body, read at explicit offsets".repeat(4);
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&body).unwrap();
    let compressed = encoder.finish().unwrap();

    let name = b"meshes\\a.nif";
    let mut payload = vec![0xAA; 7]; // bytes before the record's offset
    payload.push(name.len() as u8);
    payload.extend_from_slice(name);
    payload.extend_from_slice(&(body.len() as u32).to_le_bytes());
    payload.extend_from_slice(&compressed);
    let size = (payload.len() - 7) as u32;

    let archive = archive_with_payload(
        &payload,
        true, // embed_file_names
        true, // compressed by default
        104,
        "meshes\\a.nif",
        FileEntry {
            offset: 7,
            size,
            compression_toggle: false,
            unknown_size_flag: false,
        },
    );
    assert_eq!(archive.extract("meshes/a.nif").expect("extract"), body);
}

/// #3367 — bit 31 of the size word is NOT acted on: the embedded-name skip
/// follows the archive-level `embed_file_names` flag alone, regardless of the
/// per-file bit.
///
/// This replaces `per_file_embed_name_toggle_xors_archive_flag_for_mixed_mode_bsa`
/// (#616 / SK-D2-03), which pinned the opposite. That XOR reading was
/// unsourced: no spec or reference implementation assigns bit 31 that meaning,
/// and openmw — the only full third-party BSA reader available — declares
/// `FileSizeFlag_Compression = 0x40000000` as its *only* size flag and drives
/// the name skip purely off `ArchiveFlag_EmbeddedNames`. The bit is set on zero
/// files across every installed vanilla archive (Skyrim SE 172,918 files, FNV
/// 182,177, FO3 159,155, Oblivion 147,629), so acting on it could only ever
/// affect third-party archives — where a wrong guess consumes a bstring prefix
/// that isn't there and returns a body shifted by that many bytes.
///
/// Archive flag OFF + bit 31 set: the payload must come back whole, prefix
/// bytes included, because nothing is skipped.
#[test]
fn unknown_size_flag_does_not_flip_embedded_name_policy_on() {
    // Bytes that would read as a bstring ("hello") if the flag were honoured.
    let payload = [5u8, b'h', b'e', b'l', b'l', b'o', 0xDE, 0xAD, 0xBE, 0xEF];
    let archive = archive_with_payload(
        &payload,
        false, // archive-level embed_file_names = OFF
        false, // not compressed
        104,
        "mixed.dds",
        FileEntry {
            offset: 0,
            size: 10,
            compression_toggle: false,
            unknown_size_flag: true,
        },
    );
    let data = archive
        .extract("mixed.dds")
        .expect("extraction must succeed regardless of the unknown flag");
    assert_eq!(
        data,
        payload.to_vec(),
        "with the archive flag OFF nothing may be skipped — bit 31 must not \
         turn the leading bytes into a consumed bstring prefix"
    );
}

/// Companion: archive flag ON + bit 31 set must still skip the prefix. Pre-#3367
/// the XOR flipped the policy OFF here and returned the bstring bytes as payload.
#[test]
fn unknown_size_flag_does_not_flip_embedded_name_policy_off() {
    let payload = [5u8, b'h', b'e', b'l', b'l', b'o', 0xDE, 0xAD, 0xBE, 0xEF];
    let archive = archive_with_payload(
        &payload,
        true, // archive-level embed_file_names = ON
        false,
        104,
        "flipped_off.dds",
        FileEntry {
            offset: 0,
            size: 10,
            compression_toggle: false,
            unknown_size_flag: true,
        },
    );
    let data = archive
        .extract("flipped_off.dds")
        .expect("extraction must succeed regardless of the unknown flag");
    assert_eq!(
        data,
        vec![0xDE, 0xAD, 0xBE, 0xEF],
        "with the archive flag ON the bstring prefix is always skipped — bit 31 \
         must not invert that"
    );
}

/// The compression toggle (bit 30) keeps its XOR. Unlike bit 31 it is declared
/// by openmw and exercised by real content — 5,221 Oblivion files set it — so
/// #3367 must not disturb it.
#[test]
fn compression_toggle_still_xors_the_archive_default() {
    let raw = [0xDEu8, 0xAD, 0xBE, 0xEF];
    let archive = archive_with_payload(
        &raw,
        false, // no embedded names
        true,  // archive-level compressed_by_default = ON
        104,
        "raw.dds",
        FileEntry {
            offset: 0,
            size: 4,
            compression_toggle: true, // flips this entry back to UNcompressed
            unknown_size_flag: false,
        },
    );
    let data = archive
        .extract("raw.dds")
        .expect("compression toggle must flip the archive default off");
    assert_eq!(data, raw.to_vec());
}

/// Sibling check — a record whose `size` exactly equals
/// `1 + name_len` (so `data_size = 0`) is technically valid (an
/// empty file with an embedded name), and must NOT be rejected by
/// the new `checked_sub` guard. This pins the boundary so the
/// guard doesn't overshoot.
#[test]
fn extract_zero_data_size_with_embedded_name_is_ok() {
    let payload = [5u8, b'h', b'e', b'l', b'l', b'o'];
    let archive = archive_with_payload(
        &payload,
        true,  // embed_file_names ON
        false, // not compressed
        104,
        "z.dds",
        FileEntry {
            offset: 0,
            size: 6, // exactly 1 + 5
            compression_toggle: false,
            unknown_size_flag: false,
        },
    );
    let data = archive
        .extract("z.dds")
        .expect("zero-data-size entry must extract as empty Vec");
    assert!(data.is_empty());
}

/// #4661 — a 36-byte BSA declaring 10 M files (under the absolute cap) and
/// zero folders is structurally empty: the folder records, not the header's
/// `file_count`, decide what is read. It opened `Ok` with 0 files while
/// reserving a ~10 M-entry `HashMap`; the reservation now follows the records
/// actually read.
#[test]
fn declared_file_count_without_folder_records_reserves_nothing() {
    use std::io::Write;
    let mut hdr = Vec::with_capacity(36);
    hdr.extend_from_slice(b"BSA\0");
    hdr.extend_from_slice(&104u32.to_le_bytes());
    hdr.extend_from_slice(&36u32.to_le_bytes());
    hdr.extend_from_slice(&0b111u32.to_le_bytes());
    hdr.extend_from_slice(&0u32.to_le_bytes()); // folder_count
    hdr.extend_from_slice(&10_000_000u32.to_le_bytes()); // file_count
    hdr.extend_from_slice(&0u32.to_le_bytes());
    hdr.extend_from_slice(&0u32.to_le_bytes());
    hdr.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(hdr.len(), 36);

    let path = std::env::temp_dir().join(format!("byroredux_bsa_4661_{}.bsa", std::process::id()));
    File::create(&path)
        .and_then(|mut f| f.write_all(&hdr))
        .expect("write temp BSA");
    let result = BsaArchive::open(&path);
    let _ = std::fs::remove_file(&path);
    let archive = result.expect("an empty folder table is still a readable archive");
    assert_eq!(archive.file_count(), 0);
    assert!(
        archive.files.capacity() < 1024,
        "reserved {} entries for a file with no records",
        archive.files.capacity()
    );
}

/// Regression for #586 (FO4-DIM2-01, sibling) — a BSA with
/// `folder_count = u32::MAX` must return `InvalidData` from
/// `open()` before the reader allocates a `Vec::with_capacity`
/// backing 4 billion folder records. Pre-fix this would abort on
/// 64-bit targets.
#[test]
fn malicious_bsa_folder_count_u32_max_rejected() {
    use std::io::Write;
    // Build a minimal 36-byte BSA v104 header: magic + version +
    // offset + flags + folder_count = u32::MAX + rest zero. We
    // set `archive_flags` bits 1 + 2 so the early "missing names"
    // guard is cleared; the reader then hits the folder-count cap.
    let mut hdr = Vec::with_capacity(36);
    hdr.extend_from_slice(b"BSA\0"); // magic
    hdr.extend_from_slice(&104u32.to_le_bytes()); // version
    hdr.extend_from_slice(&36u32.to_le_bytes()); // offset (header size)
    hdr.extend_from_slice(&0b111u32.to_le_bytes()); // flags: dir + file names
    hdr.extend_from_slice(&u32::MAX.to_le_bytes()); // malicious folder_count
    hdr.extend_from_slice(&0u32.to_le_bytes()); // file_count
    hdr.extend_from_slice(&0u32.to_le_bytes()); // total_folder_name_length
    hdr.extend_from_slice(&0u32.to_le_bytes()); // total_file_name_length
    hdr.extend_from_slice(&0u32.to_le_bytes()); // trailing file_flags (BSA header is 36 bytes)
    assert_eq!(hdr.len(), 36);

    let path = std::env::temp_dir().join(format!(
        "byroredux_bsa_malicious_{}.bsa",
        std::process::id()
    ));
    {
        let mut f = File::create(&path).expect("create temp BSA");
        f.write_all(&hdr).expect("write malicious header");
    }
    let result = BsaArchive::open(&path);
    let _ = std::fs::remove_file(&path);
    let err = match result {
        Ok(_) => panic!("u32::MAX folder_count must not be accepted"),
        Err(e) => e,
    };
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    let msg = format!("{err}");
    assert!(msg.contains("folder_count"), "got: {msg}");
}

// ── #569 SK-D2-01: Skyrim SE BSA v105 (LZ4) on-disk regression tests ──
//
// These tests exercise the v105 + LZ4 frame format end-to-end against
// real Skyrim SE archives. They mirror the FNV pattern above —
// `#[ignore]`'d so CI without Steam stays green; the user runs them
// explicitly with `cargo test -- --ignored` against a real install.
//
// Pre-#569 the v104 + zlib path had on-disk coverage but the v105 +
// LZ4 path did not, so a regression in the frame-decoder dispatch,
// 24-byte folder record sizing, u64 file-record offset, or the
// archive-level vs per-file compression toggle would slip through.

/// Skyrim - Meshes0.bsa: largest vanilla SSE mesh archive (19,443
/// files; ~18,862 NIFs, the rest are BGSM/BGEM/HKX/etc.). Pinned
/// against the audit's Dim 2 corpus survey (`AUDIT_SKYRIM_2026-04-22`
/// / `2026-04-24`). A drift in either count is the signal that a
/// regression has landed in the v105 directory parse.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_meshes0_opens_and_counts_match_baseline() {
    if skip_if_skyrim_missing(&skyrim_meshes0_bsa()) {
        return;
    }
    let archive = BsaArchive::open(skyrim_meshes0_bsa()).unwrap();
    assert_eq!(
        archive.file_count(),
        19_443,
        "Skyrim - Meshes0.bsa file count drifted from the 2026-04 baseline"
    );
    let files = archive.list_files();
    let nif_count = files.iter().filter(|f| f.ends_with(".nif")).count();
    assert!(
        nif_count > 18_000,
        "expected >18k NIFs in Meshes0, got {nif_count}"
    );
}

/// Sweetroll round-trip: extract a known-size NIF and assert the
/// LZ4 frame decoder produces exactly the expected byte count + a
/// valid Gamebryo header. The 10,245-byte size is pinned by the
/// audit's Dim 5 capture (`/tmp/audit/skyrim/sweetroll01.nif`).
/// A drift here is the dominant signal for v105 frame-decoder
/// regressions — Sweetroll is small enough to be a single LZ4
/// frame yet large enough to exercise the full decode path.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_meshes0_extracts_sweetroll_with_exact_size() {
    if skip_if_skyrim_missing(&skyrim_meshes0_bsa()) {
        return;
    }
    let archive = BsaArchive::open(skyrim_meshes0_bsa()).unwrap();
    let path = "meshes\\clutter\\ingredients\\sweetroll01.nif";
    assert!(
        archive.contains(path),
        "Sweetroll path missing from Meshes0 archive — directory parse may be broken"
    );
    let data = archive.extract(path).unwrap();
    assert_eq!(
        data.len(),
        10_245,
        "Sweetroll decompressed size drifted — LZ4 frame decoder regression?"
    );
    assert!(
        data.starts_with(b"Gamebryo File Format"),
        "extracted Sweetroll missing NIF header magic: {:?}",
        &data[..20.min(data.len())]
    );
}

/// Path normalization: BSA paths are stored lowercased with
/// backslashes. Verify that mixed-case / forward-slash inputs to
/// `contains()` still hit on a known path. Mirrors the FNV
/// equivalent at `contains_beer_bottle` so the SSE path doesn't
/// silently regress on case-folding.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_meshes0_path_normalization_matches_sweetroll() {
    if skip_if_skyrim_missing(&skyrim_meshes0_bsa()) {
        return;
    }
    let archive = BsaArchive::open(skyrim_meshes0_bsa()).unwrap();
    let path = "meshes\\clutter\\ingredients\\sweetroll01.nif";
    assert!(archive.contains(path));
    assert!(archive.contains("MESHES\\CLUTTER\\INGREDIENTS\\SWEETROLL01.NIF"));
    assert!(archive.contains("meshes/clutter/ingredients/sweetroll01.nif"));
    assert!(!archive.contains("meshes\\clutter\\ingredients\\nonexistent01.nif"));
}

/// Skyrim - Meshes1.bsa is the DLC overflow archive (Dawnguard,
/// Dragonborn, HearthFires content + post-launch additions). Pinned
/// at 14,242 files — drift indicates the v105 multi-file-table
/// indexing has changed.
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_meshes1_dlc_overflow_opens_and_counts_match_baseline() {
    if skip_if_skyrim_missing(&skyrim_meshes1_bsa()) {
        return;
    }
    let archive = BsaArchive::open(skyrim_meshes1_bsa()).unwrap();
    assert_eq!(
        archive.file_count(),
        14_242,
        "Skyrim - Meshes1.bsa file count drifted from the 2026-04 baseline"
    );
}

/// Skyrim - Textures0.bsa: vanilla diffuse textures. Pinned at
/// 5,891 files. Verifies the v105 path also handles texture-only
/// archives (different file-extension distribution + no embedded
/// names on this layout per the audit's Dim 2 sample).
#[test]
#[ignore = "needs Skyrim SE game data on disk"]
fn skyrim_textures0_opens_and_first_dds_decodes() {
    if skip_if_skyrim_missing(&skyrim_textures0_bsa()) {
        return;
    }
    let archive = BsaArchive::open(skyrim_textures0_bsa()).unwrap();
    assert_eq!(
        archive.file_count(),
        5_891,
        "Skyrim - Textures0.bsa file count drifted from the 2026-04 baseline"
    );
    // Pick the first DDS in the listing and assert its header magic
    // round-trips. We don't pin a specific file path here — the
    // archive is large and any DDS exercises the same v105 + LZ4
    // path. The first-listed DDS keeps the test fast.
    let files = archive.list_files();
    let first_dds = files
        .iter()
        .find(|f| f.ends_with(".dds"))
        .expect("Textures0 must contain at least one .dds file");
    let path = first_dds.to_string();
    let data = archive.extract(&path).unwrap();
    // DDS magic: "DDS " (0x20534444 little-endian) at offset 0.
    assert!(
        data.len() >= 4 && &data[..4] == b"DDS ",
        "first DDS missing magic — decompression regression? path={path}, head={:?}",
        &data[..16.min(data.len())]
    );
}

// ── #617 SK-D2-06: Synthetic v105 (LZ4) coverage ──────────────────────
//
// Tests below build a complete v105 BSA byte stream in memory, write
// it to a temp file, and exercise `BsaArchive::open` + `extract`
// end-to-end. They cover the v105-specific code paths that the
// FNV (v104 / zlib) on-disk fixtures don't reach:
//   - 24-byte folder records (v104 = 16 bytes)
//   - u64 file offsets (v104 = u32)
//   - LZ4 frame compression (v104 = zlib)
//   - Embed-name prefix in compressed bodies
//   - Per-file compression toggle XOR'd against archive flag
//
// Unlike the `#[ignore]`'d Steam-disk tests added in #569 (SK-D2-01),
// these run unconditionally — no external data required.

/// Build a v105 BSA in memory containing a single folder + single
/// file. Returns the byte stream the caller writes to a temp file.
///
/// `compress` selects whether the file body is LZ4-frame-encoded
/// (with the 4-byte original-size prefix the parser expects); the
/// archive-level `compressed_by_default` flag is set to match.
/// `embed_name` toggles the `0x100` archive flag and the per-file
/// `<u8 length><name>` prefix.
fn build_v105_archive(
    folder: &str,
    file_name: &str,
    contents: &[u8],
    compress: bool,
    embed_name: bool,
) -> Vec<u8> {
    // Layout:
    //   header (36)
    //   folder record (24 — hash u64 + count u32 + pad u32 + offset u64)
    //   folder name block (1 + len(folder) + 1 NUL) + file record (16)
    //   file name table (len(file_name) + 1 NUL)
    //   file data
    let folder_lc = folder.to_ascii_lowercase();
    let file_lc = file_name.to_ascii_lowercase();
    // Folder name block: u8 length-prefix + name + NUL terminator.
    // The length byte counts the NUL.
    let _folder_name_block_len = 1 + folder_lc.len() + 1;
    // File name table: each name is NUL-terminated (no length prefix).
    let file_name_table_len = file_lc.len() + 1;
    let total_file_name_length = file_name_table_len as u32;

    let mut data: Vec<u8> = Vec::new();

    // ── Header (36 bytes) ────────────────────────────────────────
    data.extend_from_slice(b"BSA\0");
    data.extend_from_slice(&105u32.to_le_bytes()); // version
    data.extend_from_slice(&36u32.to_le_bytes()); // offset (header size)
    let mut archive_flags: u32 = 0b011; // dir names + file names
    if compress {
        archive_flags |= 0x004; // compressed_by_default
    }
    if embed_name {
        archive_flags |= 0x100; // embed_file_names
    }
    data.extend_from_slice(&archive_flags.to_le_bytes());
    data.extend_from_slice(&1u32.to_le_bytes()); // folder_count
    data.extend_from_slice(&1u32.to_le_bytes()); // file_count
    data.extend_from_slice(&((folder_lc.len() + 1) as u32).to_le_bytes()); // total_folder_name_length (incl NUL)
    data.extend_from_slice(&total_file_name_length.to_le_bytes());
    data.extend_from_slice(&3u32.to_le_bytes()); // file_flags (placeholder)

    // ── Folder records (24 bytes × 1) ────────────────────────────
    let header_size = 36u64;
    let folder_records_size = 24u64; // 1 folder × 24 B
    let folder_block_offset = header_size + folder_records_size; // = 60
                                                                 // The on-disk folder offset is biased by `total_file_name_length`
                                                                 // per the parser's `expected_offset` validation comment.
    let stored_folder_offset = folder_block_offset + total_file_name_length as u64;

    let folder_hash = genhash_folder(folder_lc.as_bytes());
    data.extend_from_slice(&folder_hash.to_le_bytes());
    data.extend_from_slice(&1u32.to_le_bytes()); // count
    data.extend_from_slice(&0u32.to_le_bytes()); // padding
    data.extend_from_slice(&stored_folder_offset.to_le_bytes()); // u64 offset (v105)

    // ── Folder name block (length-prefixed NUL-terminated) ──────
    data.push((folder_lc.len() + 1) as u8);
    data.extend_from_slice(folder_lc.as_bytes());
    data.push(0);

    // ── File record (16 bytes) ──────────────────────────────────
    // We stage the file_data offset and size below, then patch the
    // record once we know them.
    let file_record_pos = data.len();
    data.extend_from_slice(&[0u8; 16]); // placeholder

    // ── File name table ─────────────────────────────────────────
    data.extend_from_slice(file_lc.as_bytes());
    data.push(0);

    // ── File data ───────────────────────────────────────────────
    let file_data_offset = data.len() as u64;
    let mut file_body: Vec<u8> = Vec::new();
    if embed_name {
        // Embed-name prefix: u8 length + lowercase backslash-joined
        // path. The length byte does NOT count itself but DOES
        // include all path bytes (no NUL — matches the parser's
        // `1 + name_len` skip math).
        let full_path = format!("{}\\{}", folder_lc, file_lc);
        file_body.push(full_path.len() as u8);
        file_body.extend_from_slice(full_path.as_bytes());
    }
    if compress {
        // 4-byte original-size header + LZ4 frame stream.
        file_body.extend_from_slice(&(contents.len() as u32).to_le_bytes());
        let mut encoder = lz4_flex::frame::FrameEncoder::new(Vec::new());
        std::io::Write::write_all(&mut encoder, contents).expect("LZ4 frame write");
        let frame_bytes = encoder.finish().expect("LZ4 frame finish");
        file_body.extend_from_slice(&frame_bytes);
    } else {
        file_body.extend_from_slice(contents);
    }
    let file_size = file_body.len() as u32;
    data.extend_from_slice(&file_body);

    // ── Patch the file record ───────────────────────────────────
    let file_hash = genhash_file(file_lc.as_bytes());
    let mut frec = [0u8; 16];
    frec[0..8].copy_from_slice(&file_hash.to_le_bytes());
    frec[8..12].copy_from_slice(&file_size.to_le_bytes());
    frec[12..16].copy_from_slice(&(file_data_offset as u32).to_le_bytes());
    data[file_record_pos..file_record_pos + 16].copy_from_slice(&frec);

    data
}

/// Write a synthetic v105 BSA to a unique temp file and return
/// its path. PID + tag in the filename so the harness can run
/// tests in parallel without collisions.
fn write_temp_v105(tag: &str, bytes: &[u8]) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!(
        "byroredux-bsa-v105-#617-{}-{}.bsa",
        std::process::id(),
        tag
    ));
    std::fs::write(&path, bytes).expect("write temp v105 BSA");
    path
}

/// Round-trip an LZ4-compressed file with embed-name on. Covers
/// the headline v105 path the audit calls out: 24-byte folder
/// records, u64 offsets, LZ4 frame decode, embed-name prefix
/// strip, and the parser's `total_file_name_length` offset bias.
#[test]
fn synthetic_v105_lz4_compressed_round_trips_with_embed_name() {
    let payload = b"Gamebryo File Format\nThis is a test mesh body \
                    with enough bytes (76 total) to exercise the LZ4 \
                    frame decoder paths.";
    let bytes = build_v105_archive(
        "meshes\\synthetic",
        "tinytestmesh.nif",
        payload,
        true, // compress
        true, // embed_name
    );
    let path = write_temp_v105("compressed_embed", &bytes);
    let archive = BsaArchive::open(&path).expect("v105 archive must open");
    assert_eq!(archive.file_count(), 1);
    assert_eq!(archive.version, 105);
    assert!(archive.compressed_by_default);
    assert!(archive.embed_file_names);

    let extracted = archive
        .extract("meshes\\synthetic\\tinytestmesh.nif")
        .expect("extract must succeed");
    assert_eq!(
        extracted, payload,
        "LZ4 frame round-trip must reproduce the original byte-exact"
    );

    // Path normalisation parity with FNV — case + slash folding.
    let extracted_alt = archive
        .extract("MESHES/SYNTHETIC/TinyTestMesh.NIF")
        .expect("case + slash folding must hit");
    assert_eq!(extracted_alt, payload);

    let _ = std::fs::remove_file(&path);
}

/// #5000 — concurrent extracts from one BSA handle must each get their own
/// bytes. `1b8b21f3f` replaced the `Mutex<File>` with positional reads, and
/// the parse jobs, texture prefetch and main-thread resolves all extract
/// from one `BsaArchive`. An embed-name extract does two positioned reads
/// (the 1-byte name length, then the body) and `declared_size` a third at a
/// different offset, so a shared-cursor regression — `(&file).seek` +
/// `read_exact` compiles without `&mut` or a lock — hands threads each
/// other's bytes and fails the LZ4 decode or the equality below.
#[test]
fn synthetic_v105_concurrent_extracts_read_their_own_bytes() {
    let payload: Vec<u8> = (0..48_000u32).map(|i| (i * 13 % 251) as u8).collect();
    let bytes = build_v105_archive(
        "meshes\\synthetic",
        "concurrent.nif",
        &payload,
        true, // compress
        true, // embed_name
    );
    let path = write_temp_v105("concurrent", &bytes);
    let archive = BsaArchive::open(&path).expect("v105 archive must open");
    let _ = std::fs::remove_file(&path);

    std::thread::scope(|scope| {
        for t in 0..8u32 {
            let (archive, payload) = (&archive, &payload);
            scope.spawn(move || {
                for round in 0..150u32 {
                    if (t + round) % 3 == 0 {
                        let size = archive
                            .declared_size("meshes\\synthetic\\concurrent.nif")
                            .expect("declared_size");
                        assert_eq!(size, payload.len(), "thread {t} round {round}");
                    } else {
                        let got = archive
                            .extract("meshes\\synthetic\\concurrent.nif")
                            .expect("extract");
                        assert_eq!(&got, payload, "thread {t} round {round}");
                    }
                }
            });
        }
    });
}

/// #1558 / SK-D5-01 — the v105 reader MUST decode with the LZ4 *frame*
/// codec, not the *block* codec (which Starfield's BA2 uses). The existing
/// round-trip test already gates a frame→block regression in one direction;
/// this pins the inverse: a v105 body that is block-encoded must NOT decode
/// as a valid frame stream. If a refactor swapped the v105 dispatch to
/// `lz4_flex::block::decompress`, this would wrongly succeed. Unconditional
/// — no game data required.
#[test]
fn synthetic_v105_block_codec_payload_is_rejected_by_frame_reader() {
    let payload: &[u8] = b"Gamebryo File Format - block-encoded body that the \
                           v105 frame decoder must NOT accept as a frame stream.";
    let folder = "meshes\\synthetic";
    let file = "blockcodec.nif";
    // embed_name = false → file body is exactly [4-byte orig-size][stream],
    // so the stream offset is deterministic from the name lengths.
    let mut bytes = build_v105_archive(folder, file, payload, true, false);

    let folder_lc_len = folder.to_ascii_lowercase().len();
    let file_lc_len = file.to_ascii_lowercase().len();
    // header(36) + folder record(24) + folder name block(1 + len + NUL)
    let file_record_pos = 36 + 24 + (1 + folder_lc_len + 1);
    // + file record(16) + file name table(len + NUL)
    let file_data_offset = file_record_pos + 16 + (file_lc_len + 1);

    // Replace the frame stream after the 4-byte original-size header with a
    // BLOCK-encoded stream, and fix the file record's size field to match.
    let block = lz4_flex::block::compress(payload);
    bytes.truncate(file_data_offset + 4); // keep [orig-size]
    bytes.extend_from_slice(&block);
    let new_body_len = (4 + block.len()) as u32;
    bytes[file_record_pos + 8..file_record_pos + 12].copy_from_slice(&new_body_len.to_le_bytes());

    let path = write_temp_v105("block_codec_reject", &bytes);
    let archive = BsaArchive::open(&path).expect("archive header must still open");
    match archive.extract("meshes\\synthetic\\blockcodec.nif") {
        Err(_) => {} // frame decoder rejected the block stream — correct.
        Ok(decoded) => assert_ne!(
            decoded.as_slice(),
            payload,
            "v105 reader must NOT decode a block-codec body as a frame stream; a \
             byte-exact round-trip here means the codec dispatch regressed to block"
        ),
    }
    let _ = std::fs::remove_file(&path);
}

/// #3410 (SKY-2026-08-27b-D5-01) — a v105 file whose 4-byte declared
/// `original_size` lies LOW must be rejected, not inflated to whatever the
/// LZ4 frame actually holds. Pre-fix `read_to_end` ignored the declared size
/// entirely (it was only a `Vec::with_capacity` hint) and the mismatch was
/// noticed afterwards as a `warn!`, so a crafted archive could inflate
/// hundreds of GB from a payload the 30-bit size field bounds at 1 GB.
///
/// End-to-end through `BsaArchive::extract`, not just the helper: the point
/// of the finding is that the bound was missing at THIS call site.
#[test]
fn synthetic_v105_lying_original_size_is_rejected() {
    let payload: &[u8] = b"Gamebryo File Format - a body long enough that a \
                           deliberately-small declared original_size is an \
                           unambiguous over-run rather than a padding delta.";
    let folder = "meshes\\synthetic";
    let file = "lyingsize.nif";
    // embed_name = false → body is exactly [4-byte orig-size][frame stream].
    let mut bytes = build_v105_archive(folder, file, payload, true, false);

    let folder_lc_len = folder.to_ascii_lowercase().len();
    let file_lc_len = file.to_ascii_lowercase().len();
    let file_record_pos = 36 + 24 + (1 + folder_lc_len + 1);
    let file_data_offset = file_record_pos + 16 + (file_lc_len + 1);

    // Declare 16 bytes for a payload that inflates to well over 100.
    bytes[file_data_offset..file_data_offset + 4].copy_from_slice(&16u32.to_le_bytes());

    let path = write_temp_v105("lying_original_size", &bytes);
    let archive = BsaArchive::open(&path).expect("archive header must still open");
    let err = archive
        .extract("meshes\\synthetic\\lyingsize.nif")
        .expect_err("a body that inflates past its declared original_size must Err");
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    let msg = format!("{err}");
    assert!(
        msg.contains("inflated past its declared uncompressed size"),
        "the error must name the over-run, got: {msg}"
    );

    let _ = std::fs::remove_file(&path);
}

/// The honest-size sibling of the test above: the same archive shape with the
/// declared size left correct must still round-trip. Pins that the #3410
/// bound did not turn the ordinary path into a rejection.
#[test]
fn synthetic_v105_honest_original_size_still_round_trips() {
    let payload: &[u8] = b"Gamebryo File Format - honest declared size, must \
                           still decode byte-exact after the #3410 bound.";
    let bytes = build_v105_archive("meshes\\synthetic", "honestsize.nif", payload, true, false);
    let path = write_temp_v105("honest_original_size", &bytes);
    let archive = BsaArchive::open(&path).expect("archive must open");
    let extracted = archive
        .extract("meshes\\synthetic\\honestsize.nif")
        .expect("honest size must extract");
    assert_eq!(extracted, payload);
    let _ = std::fs::remove_file(&path);
}

/// Uncompressed file with embed-name OFF — exercises the no-LZ4
/// extract path on a v105 archive (less common but valid;
/// archive-level `compressed_by_default = 0` and per-file
/// `compression_toggle = 0` produce this shape).
#[test]
fn synthetic_v105_uncompressed_no_embed_name_round_trips() {
    let payload = b"raw bytes - no LZ4 here";
    let bytes = build_v105_archive(
        "textures\\test",
        "raw01.dds",
        payload,
        false, // not compressed
        false, // no embed name
    );
    let path = write_temp_v105("uncompressed", &bytes);
    let archive = BsaArchive::open(&path).unwrap();
    assert_eq!(archive.version, 105);
    assert!(!archive.compressed_by_default);
    assert!(!archive.embed_file_names);

    let extracted = archive
        .extract("textures\\test\\raw01.dds")
        .expect("extract must succeed");
    assert_eq!(extracted, payload);

    let _ = std::fs::remove_file(&path);
}

/// Per-file `compression_toggle` flag XOR'd against the archive
/// `compressed_by_default` bit. Set archive-level "compressed by
/// default" but mark this file as NOT compressed via the toggle —
/// the extract path must read the body raw (no LZ4 / no
/// original-size header). Pre-#569 there was no test surface
/// covering the toggle's XOR semantics.
#[test]
fn synthetic_v105_per_file_compression_toggle_xors_archive_flag() {
    // Build the archive's bytes, then patch the file record's
    // `size` field to set the 0x40000000 toggle bit.
    let payload = b"opt-out file - should extract raw";
    let mut bytes = build_v105_archive(
        "data\\toggle",
        "opt_out.bin",
        payload,
        true,  // archive-level compressed-by-default ON
        false, // no embed name
    );
    // Walk the bytes to find the file record. Header (36) +
    // folder record (24) + folder name block (1 length byte + 11
    // chars + 1 NUL = 13). The folder name block layout is
    // mirrored from `build_v105_archive` so a single source of
    // truth dictates the offset math.
    let file_record_pos = 36 + 24 + 1 + "data\\toggle".len() + 1;

    // Re-build the file body uncompressed and update size + body.
    // Simpler than patching in place — we know the record + body
    // positions and there's only one file.
    let payload_raw = payload.to_vec();
    let new_body_len = payload_raw.len() as u32;
    // Old `size` field (LE u32) sits at file_record_pos + 8.
    let mut size_field = [0u8; 4];
    size_field.copy_from_slice(&bytes[file_record_pos + 8..file_record_pos + 12]);
    let _old_size = u32::from_le_bytes(size_field);
    // Patch the record: new size = raw body length, with toggle
    // bit (0x40000000) set so the parser reads it as "opt out of
    // archive compression".
    let toggled_size = new_body_len | 0x40000000;
    bytes[file_record_pos + 8..file_record_pos + 12].copy_from_slice(&toggled_size.to_le_bytes());

    // Truncate everything from the file_data_offset onward and
    // append the raw payload (no LZ4 framing).
    let file_data_offset = u32::from_le_bytes(
        bytes[file_record_pos + 12..file_record_pos + 16]
            .try_into()
            .unwrap(),
    ) as usize;
    bytes.truncate(file_data_offset);
    bytes.extend_from_slice(&payload_raw);

    let path = write_temp_v105("toggle_xor", &bytes);
    let archive = BsaArchive::open(&path).unwrap();
    assert!(
        archive.compressed_by_default,
        "archive-level compressed-by-default flag must be set"
    );

    let extracted = archive
        .extract("data\\toggle\\opt_out.bin")
        .expect("toggle-XOR extract must succeed");
    assert_eq!(
        extracted, payload_raw,
        "per-file toggle must opt out of archive-level compression"
    );

    let _ = std::fs::remove_file(&path);
}

/// Verify the v105 24-byte folder record reaches the right
/// stream position. The parser computes `expected` by subtracting
/// `total_file_name_length` from `stored_offset` and warns in debug builds when the
/// reader's actual position differs. A round-trip extraction
/// proves the offset math is correct (a wrong offset would make
/// the folder name block read as garbage, the file record hash
/// would mismatch, and the file would still appear in the
/// HashMap but extract garbage). The compressed round-trip in
/// the headline test already covers this implicitly; this test
/// pins the file_count contract specifically — the v104 path
/// uses 16-byte records and a wrong size cascade would either
/// over-read or under-read the records table.
#[test]
fn synthetic_v105_folder_record_layout_yields_one_file() {
    let payload = b"x";
    let bytes = build_v105_archive(
        "shorty", "x.bin", payload, false, // uncompressed for simplest path
        false, // no embed name
    );
    let path = write_temp_v105("folder_layout", &bytes);
    let archive = BsaArchive::open(&path).unwrap();
    assert_eq!(
        archive.file_count(),
        1,
        "wrong folder-record stride would over- or under-read the table"
    );
    let listed: Vec<&str> = archive.list_files();
    assert_eq!(listed, vec!["shorty\\x.bin"]);
    let _ = std::fs::remove_file(&path);
}

/// #3368 — take a well-formed archive and push its folder table down by
/// `pad` bytes of header padding, updating every offset that moves: the
/// header's `folders_offset` word (bytes 8..12), the folder record's own
/// stored offset (v105: u64 at 16..24 of the record), and the file record's
/// absolute data offset. The result is a *valid* archive whose folder table
/// simply does not begin at 36 — the shape the parser used to be unable to
/// express, since it read the folder table from wherever the header read
/// happened to leave the cursor.
fn pad_v105_header(bytes: &[u8], pad: u32) -> Vec<u8> {
    const HEADER: usize = 36;
    const FOLDER_REC: usize = 24;
    let mut out = Vec::with_capacity(bytes.len() + pad as usize);
    out.extend_from_slice(&bytes[..HEADER]);
    out.extend(std::iter::repeat_n(0u8, pad as usize));
    out.extend_from_slice(&bytes[HEADER..]);

    // Header: folders_offset moves from 36 to 36 + pad.
    out[8..12].copy_from_slice(&(HEADER as u32 + pad).to_le_bytes());

    // Folder record (v105): u64 offset at record bytes 16..24.
    let rec = HEADER + pad as usize;
    let stored = u64::from_le_bytes(out[rec + 16..rec + 24].try_into().unwrap());
    out[rec + 16..rec + 24].copy_from_slice(&(stored + pad as u64).to_le_bytes());

    // File record: u32 absolute data offset at bytes 12..16 of the record,
    // which sits right after the folder-name block.
    let folder_block = rec + FOLDER_REC;
    let name_len = out[folder_block] as usize;
    let file_rec = folder_block + 1 + name_len;
    let data_off = u32::from_le_bytes(out[file_rec + 12..file_rec + 16].try_into().unwrap());
    out[file_rec + 12..file_rec + 16].copy_from_slice(&(data_off + pad).to_le_bytes());
    out
}

/// #3368 — the header's folder-records offset (bytes 8..12) must be read and
/// honoured. Pre-fix `BsaArchive::open` read a fixed 36-byte header and then
/// pulled folder records straight out of the `BufReader` at whatever position
/// that left, so an archive with a padded or extended header read the
/// folder-name length byte out of the padding and failed with a garbage
/// `read_exact` / `checked_entry_count` error naming neither the field nor the
/// cause. openmw seeks to this field before touching the folder table.
///
/// Every shipped Bethesda archive stores exactly 36 here (verified across all
/// 23 Skyrim SE archives), so this is a robustness gap, not a corruption
/// vector — which is exactly why it needs a synthetic fixture to pin.
#[test]
fn padded_header_folder_offset_is_honoured() {
    let payload = b"padded";
    let base = build_v105_archive("meshes", "pad.bin", payload, false, false);
    // Sanity: the unpadded archive is the control.
    let control = write_temp_v105("offset_control", &base);
    assert_eq!(BsaArchive::open(&control).unwrap().file_count(), 1);
    let _ = std::fs::remove_file(&control);

    for pad in [4u32, 16, 64] {
        let bytes = pad_v105_header(&base, pad);
        let path = write_temp_v105(&format!("offset_pad{pad}"), &bytes);
        let archive = BsaArchive::open(&path)
            .unwrap_or_else(|e| panic!("pad {pad}: open must honour folders_offset, got {e}"));
        assert_eq!(archive.list_files(), vec!["meshes\\pad.bin"], "pad {pad}");
        assert_eq!(
            archive.extract("meshes\\pad.bin").unwrap(),
            payload,
            "pad {pad}: data offset must survive the shift"
        );
        let _ = std::fs::remove_file(&path);
    }
}

/// The complementary direction: a `folders_offset` that overlaps the header
/// or runs past EOF must fail with a message naming the field, rather than
/// seeking wild and surfacing a downstream `UnexpectedEof`.
#[test]
fn out_of_range_folder_offset_is_rejected_by_name() {
    let base = build_v105_archive("meshes", "pad.bin", b"x", false, false);

    for (label, offset) in [("overlapping", 12u32), ("past-eof", 1_000_000)] {
        let mut bytes = base.clone();
        bytes[8..12].copy_from_slice(&offset.to_le_bytes());
        let path = write_temp_v105(&format!("offset_bad_{label}"), &bytes);
        let Err(err) = BsaArchive::open(&path) else {
            panic!("{label} folders_offset must be rejected");
        };
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData, "{label}");
        assert!(
            err.to_string().contains("folders_offset"),
            "{label}: error must name the field, got: {err}"
        );
        let _ = std::fs::remove_file(&path);
    }
}

/// #7159 — a record whose body runs past the archive's end names the entry, which read failed,
/// its length and its offset, on the stored and the compressed path, and keeps `UnexpectedEof`;
/// it used to be the bare `failed to fill whole buffer`.
#[test]
fn a_record_past_the_archive_end_names_its_entry_and_read() {
    let payload = [0u8; 8];
    let entry = || FileEntry { offset: 0, size: 100, compression_toggle: false, unknown_size_flag: false };
    for (compressed, read, len, offset) in [(false, "payload", 100, 0), (true, "compressed payload", 96, 4)] {
        let archive = archive_with_payload(&payload, false, compressed, 104, "past_end.dds", entry());
        let err = archive.extract("past_end.dds").expect_err("a body past the end must be rejected");
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof, "got: {err}");
        let want = format!("BSA entry 'past_end.dds' {read}: reading {len} bytes at offset {offset}: ");
        assert!(err.to_string().starts_with(&want), "compressed {compressed}: got {err}");
    }
}

/// #7176 — an archive cut anywhere in its header or tables fails to open naming the table and
/// record that ran short, never with the bare `failed to fill whole buffer`; the kind stays
/// `UnexpectedEof` where the cut is a short read.
#[test]
fn a_cut_archive_names_the_table_it_ran_out_in() {
    let whole = build_v105_archive("meshes", "cut.nif", b"0123456789", false, true);
    let mut labels = std::collections::BTreeSet::new();
    for cut in 1..whole.len() {
        let path = write_temp_v105(&format!("cut-{cut}"), &whole[..cut]);
        let result = BsaArchive::open(&path);
        let _ = std::fs::remove_file(&path);
        let Err(err) = result else { continue };
        if err.kind() != io::ErrorKind::UnexpectedEof {
            continue;
        }
        let message = err.to_string();
        assert!(message.starts_with("BSA ") && message.contains(": reading "), "cut at {cut}: {message}");
        labels.insert(message.split(':').next().unwrap().to_owned());
    }
    assert!(labels.contains("BSA header"), "{labels:?}");
    assert!(labels.contains("BSA folder record 0"), "{labels:?}");
}

/// A legacy-header DDS of `width x height`, `mips` levels, FourCC `fourcc`
/// (block-compressed, `block_bytes` per 4x4 block), and the byte length of
/// each level. Payload bytes count up so a slice is recognisable.
fn synthetic_dds(width: u32, height: u32, mips: u32, fourcc: &[u8; 4], block_bytes: usize) -> (Vec<u8>, Vec<usize>) {
    let mut dds = vec![0u8; 128];
    dds[..4].copy_from_slice(b"DDS ");
    dds[4..8].copy_from_slice(&124u32.to_le_bytes());
    dds[12..16].copy_from_slice(&height.to_le_bytes());
    dds[16..20].copy_from_slice(&width.to_le_bytes());
    dds[28..32].copy_from_slice(&mips.to_le_bytes());
    dds[80..84].copy_from_slice(&4u32.to_le_bytes());
    dds[84..88].copy_from_slice(fourcc);
    let levels: Vec<usize> = (0..mips)
        .map(|k| {
            let blocks = |edge: u32| (edge >> k).max(1).div_ceil(4) as usize;
            blocks(width) * blocks(height) * block_bytes
        })
        .collect();
    let payload_len: usize = levels.iter().sum();
    dds.extend((0..payload_len).map(|i| (i % 251) as u8));
    (dds, levels)
}

/// The DDS `dds` with only its payload from level `first` down.
fn expected_floor(dds: &[u8], levels: &[usize], first: usize) -> Vec<u8> {
    let start: usize = 128 + levels[..first].iter().sum::<usize>();
    let mut out = dds[..128].to_vec();
    out.extend_from_slice(&dds[start..]);
    out
}

fn floor_of(tag: &str, dds: &[u8], compress: bool, embed_name: bool) -> Vec<u8> {
    let bytes = build_v105_archive("textures\\synthetic", "floor.dds", dds, compress, embed_name);
    let path = write_temp_v105(tag, &bytes);
    let archive = BsaArchive::open(&path).expect("open synthetic archive");
    let _ = std::fs::remove_file(&path);
    archive
        .extract_texture_floor("textures\\synthetic\\floor.dds")
        .expect("floor read")
}

/// TXS-SRC-002 — a 1024x512 DXT5 chain's floor starts at level 2 (256x128),
/// whether the body is raw or LZ4-compressed behind an embedded name.
#[test]
fn texture_floor_slices_raw_and_compressed_bodies_alike() {
    let (dds, levels) = synthetic_dds(1024, 512, 11, b"DXT5", 16);
    let expected = expected_floor(&dds, &levels, 2);
    assert_eq!(floor_of("floor_raw", &dds, false, false), expected);
    assert_eq!(floor_of("floor_raw_name", &dds, false, true), expected);
    assert_eq!(floor_of("floor_lz4_name", &dds, true, true), expected);
}

/// BC1 blocks are 8 bytes: the floor offset must use them, not 16.
#[test]
fn texture_floor_sizes_bc1_levels_by_their_block() {
    let (dds, levels) = synthetic_dds(512, 512, 10, b"DXT1", 8);
    assert_eq!(floor_of("floor_bc1", &dds, false, false), expected_floor(&dds, &levels, 1));
}

/// What the floor read cannot slice comes back whole: a chain already
/// inside the floor, a cubemap, a file that is not a DDS.
#[test]
fn texture_floor_returns_unsliceable_files_whole() {
    let (small, _) = synthetic_dds(256, 256, 9, b"DXT5", 16);
    assert_eq!(floor_of("floor_small", &small, false, false), small);
    let (mut cube, _) = synthetic_dds(1024, 1024, 11, b"DXT5", 16);
    cube[112..116].copy_from_slice(&0xFE00u32.to_le_bytes());
    assert_eq!(floor_of("floor_cube", &cube, true, false), cube);
    let text = b"not a texture at all".to_vec();
    assert_eq!(floor_of("floor_text", &text, false, false), text);
}

/// #7955 — a header whose sizes overflow `usize` is a file the floor cannot slice,
/// so it comes back whole instead of panicking (debug) or wrapping to a bogus
/// range (release). An uncompressed header at `u32::MAX` edges and 32 bits per
/// texel gives `blocks * blocks * 4 > usize::MAX`, and a huge bits-per-texel value
/// overflows the same product through `block_bytes`.
#[test]
fn texture_floor_returns_overflowing_headers_whole() {
    for (tag, width, height, bits) in [
        ("floor_ovf_mul", u32::MAX, u32::MAX, 32u32),
        ("floor_ovf_bits", 1 << 20, 1 << 20, u32::MAX - 7),
    ] {
        let mut dds = vec![0u8; 128 + 64];
        dds[..4].copy_from_slice(b"DDS ");
        dds[4..8].copy_from_slice(&124u32.to_le_bytes());
        dds[12..16].copy_from_slice(&height.to_le_bytes());
        dds[16..20].copy_from_slice(&width.to_le_bytes());
        dds[28..32].copy_from_slice(&32u32.to_le_bytes());
        dds[80..84].copy_from_slice(&0x40u32.to_le_bytes()); // DDPF_RGB
        dds[88..92].copy_from_slice(&bits.to_le_bytes());
        assert_eq!(floor_of(tag, &dds, false, false), dds, "{tag} raw");
        assert_eq!(floor_of(&format!("{tag}_lz4"), &dds, true, true), dds, "{tag} compressed");
    }
}

// #8175: spread the budget across the sorted archive so large early folders
// cannot crowd out later ones. Archive paths are unique and normalized.
const FLOOR_SAMPLE_SIZE: usize = 2_000;

fn texture_floor_sample(mut paths: Vec<&str>) -> Vec<&str> {
    paths.retain(|path| path.ends_with(".dds"));
    paths.sort_unstable();
    if paths.len() <= FLOOR_SAMPLE_SIZE {
        return paths;
    }
    (0..FLOOR_SAMPLE_SIZE)
        .map(|i| paths[i * (paths.len() - 1) / (FLOOR_SAMPLE_SIZE - 1)])
        .collect()
}

#[test]
fn texture_floor_sample_is_independent_of_listing_order() {
    let names: Vec<_> = (0..4_000).map(|i| format!("{i:04}.dds")).collect();
    let mut paths: Vec<_> = names.iter().map(String::as_str).collect();
    paths.push("0000.nif");
    let sample = texture_floor_sample(paths.clone());
    paths.reverse();
    assert_eq!(sample, texture_floor_sample(paths));
    assert_eq!(sample.len(), FLOOR_SAMPLE_SIZE);
    assert_eq!(sample[0], "0000.dds");
    assert_eq!(sample.last(), Some(&"3999.dds"));
    assert!(sample.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(texture_floor_sample(vec!["b.dds", "a.nif"]), ["b.dds"]);
}

/// TXS-SRC-002 on shipped archives: every texture's floor is its whole
/// file's header followed by the tail of its payload. Pin sliced counts by
/// format so a regression returning whole files cannot silently lose coverage.
#[test]
#[ignore = "requires installed New Vegas and Skyrim SE texture archives"]
fn shipped_texture_floors_are_the_tail_of_the_whole_file() {
    // DXT1 (8-byte blocks), DXT3 and DXT5 (16-byte blocks), other.
    for (archive_path, expected) in [
        (fnv_textures_bsa(), [260, 48, 242, 0]),
        (skyrim_textures0_bsa(), [44, 0, 1138, 6]),
    ] {
        if archive_missing(&archive_path) {
            continue;
        }
        let archive = BsaArchive::open(&archive_path).expect("open archive");
        let sample = texture_floor_sample(archive.list_files());
        assert_eq!(sample.len(), FLOOR_SAMPLE_SIZE, "{}", archive_path.display());
        let mut sliced = [0usize; 4];
        for &path in &sample {
            let whole = archive.extract(path).expect("whole read");
            let floor = archive.extract_texture_floor(path).expect("floor read");
            if floor.len() == whole.len() {
                assert_eq!(floor, whole, "{path}");
                continue;
            }
            let header_len = if &whole[84..88] == b"DX10" { 148 } else { 128 };
            assert_eq!(floor[..header_len], whole[..header_len], "{path}");
            assert_eq!(floor[header_len..], whole[whole.len() - (floor.len() - header_len)..], "{path}");
            let format = match &whole[84..88] {
                b"DXT1" => 0,
                b"DXT3" => 1,
                b"DXT5" => 2,
                _ => 3,
            };
            // Both shipped samples use compressed bodies. Replay the first
            // slice in each group with the opposite storage mode (#8175).
            if sliced[format] == 0 {
                let compressed = archive.compressed_by_default ^ archive.files[path].compression_toggle;
                assert_eq!(floor_of("floor_replay", &whole, !compressed, false), floor, "{path}");
            }
            sliced[format] += 1;
        }
        eprintln!(
            "{}: {} selected, {} sliced (DXT1/DXT3/DXT5/other: {sliced:?})",
            archive_path.display(),
            sample.len(),
            sliced.iter().sum::<usize>()
        );
        assert_eq!(sliced, expected, "{}", archive_path.display());
    }
}
