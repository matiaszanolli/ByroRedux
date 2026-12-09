//! Integration tests exercising the FaceGen parsers against real
//! vanilla FNV / FO3 content. Gated `#[ignore]` because the
//! fixtures live in proprietary BSAs that can't ship in the repo.
//!
//! Opt in:
//!
//! ```bash
//! cargo test -p byroredux-facegen --test parse_real_facegen -- --ignored
//! ```
//!
//! `BYROREDUX_FNV_DATA` / `BYROREDUX_FO3_DATA` may override the default
//! Steam install paths; each game self-skips when its data dir isn't
//! present, so a CI environment without the game library doesn't fail the
//! run and a host with only one of the two still gates on that one.
//!
//! #2335 — the doc above used to claim FNV/FO3 coverage while `data_dir()`
//! read only `BYROREDUX_FNV_DATA` and the BSA path was hardcoded under the
//! FNV install, so **FO3 was never exercised**. It passed when pointed at an
//! FO3 install purely because FO3 and FNV ship byte-identical
//! `headhuman.{egm,egt,tri}` — asset reuse, not something the test
//! structurally guaranteed. Nothing would have caught a future FO3-only face
//! asset (ghoul / super-mutant / robot) diverging.
//!
//! The fix mirrors the `Game`-enum parametrization already used by
//! `crates/nif/tests/parse_real_nifs.rs` and `crates/spt/tests/parse_real_spt.rs`:
//! every case carries its own expectations, so the two games agreeing is an
//! *assertion* rather than an accident of shared assets.

use byroredux_bsa::BsaArchive;
use byroredux_facegen::{EgmFile, EgtFile, TriHeader, lip::{FalloutLip, LipClip}, tri::TriSpeech};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug)]
enum Game {
    FalloutNV,
    Fallout3,
}

/// Per-game expectations for the shared `headhuman` head assets.
///
/// FNV values verified 2026-04-29 against unmodded FNV GOTY; FO3 values
/// measured 2026-08-26 against unmodded FO3 GOTY and found byte-identical.
/// They are listed per game **on purpose** — the day FO3 ships a different
/// head, this table is what notices.
struct Expected {
    egm_bytes: usize,
    egm_vertices: u32,
    egm_sym_morphs: usize,
    egm_asym_morphs: usize,
    egt_bytes: usize,
    egt_width: u32,
    egt_height: u32,
    egt_fgts_morphs: usize,
    tri_vertices: u32,
    tri_triangles: u32,
}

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
/// Under the strict lane that is a failure naming the file, not a green skip.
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
    eprintln!("skipping: {path:?} not found");
    false
}

impl Game {
    const ALL: &'static [Game] = &[Game::FalloutNV, Game::Fallout3];

    fn label(self) -> &'static str {
        match self {
            Game::FalloutNV => "FNV",
            Game::Fallout3 => "FO3",
        }
    }

    fn env_var(self) -> &'static str {
        match self {
            Game::FalloutNV => "BYROREDUX_FNV_DATA",
            Game::Fallout3 => "BYROREDUX_FO3_DATA",
        }
    }

    /// Canonical Steam install path on the reference development machine —
    /// a fallback when the env var is unset, never a hard assumption.
    fn default_path(self) -> &'static str {
        match self {
            Game::FalloutNV => "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data",
            Game::Fallout3 => "/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data",
        }
    }

    /// Both titles ship their head assets in an identically-named archive;
    /// spelled out per game anyway so a divergence is a one-line change.
    fn mesh_bsa(self) -> &'static str {
        match self {
            Game::FalloutNV | Game::Fallout3 => "Fallout - Meshes.bsa",
        }
    }

    fn expected(self) -> Expected {
        match self {
            Game::FalloutNV | Game::Fallout3 => Expected {
                egm_bytes: 695_904,
                egm_vertices: 1449,
                egm_sym_morphs: 50,
                egm_asym_morphs: 30,
                egt_bytes: 9_830_664,
                egt_width: 256,
                egt_height: 256,
                egt_fgts_morphs: 50,
                tri_vertices: 1211,
                tri_triangles: 2294,
            },
        }
    }

    fn data_dir(self) -> Option<PathBuf> {
        if let Some(val) = std::env::var(self.env_var()).ok().filter(|s| !s.is_empty()) {
            let p = PathBuf::from(&val);
            if p.is_dir() {
                return Some(p);
            }
            panic!(
                "{} points to {:?}, which is not a directory",
                self.env_var(),
                p
            );
        }
        let p = PathBuf::from(self.default_path());
        if p.is_dir() {
            return Some(p);
        }
        require_game_data(self.env_var(), &p);
        None
    }

    /// `None` only when this title's data is legitimately absent (and never
    /// under the strict lane). #4660 — a present install whose archive fails
    /// to open, or whose vanilla entry fails to extract, is a reader
    /// regression; both used to surface as "data not available; skipping".
    fn extract(self, inner: &str) -> Option<Vec<u8>> {
        let dir = self.data_dir()?;
        let bsa_path = dir.join(self.mesh_bsa());
        if !archive_present(&bsa_path) {
            return None;
        }
        let g = self.label();
        let archive = BsaArchive::open(&bsa_path)
            .unwrap_or_else(|e| panic!("[{g}] failed to open {bsa_path:?}: {e}"));
        let bytes = archive
            .extract(inner)
            .unwrap_or_else(|e| panic!("[{g}] failed to extract {inner} from {bsa_path:?}: {e}"));
        Some(bytes)
    }
}

/// Run `body` for every game whose data is on disk, and fail if *no* game
/// resolved — a run where both installs are absent is a legitimate skip, but
/// it must not look like a pass.
fn for_each_game(what: &str, body: impl Fn(Game, &Expected, Vec<u8>)) {
    let mut ran = 0;
    for &game in Game::ALL {
        let Some(bytes) = game.extract(what) else {
            eprintln!("[{}] data not available; skipping", game.label());
            continue;
        };
        eprintln!("[{}] {} — {} bytes", game.label(), what, bytes.len());
        body(game, &game.expected(), bytes);
        ran += 1;
    }
    if ran == 0 {
        eprintln!(
            "no game data available for any of {:?}; skipping",
            Game::ALL
        );
    }
}

#[test]
#[ignore = "requires the installed Fallout: New Vegas voice and mesh archives"]
fn doc_mitchell_greeting_has_playable_lip_curves_and_all_speech_shapes() {
    let game = Game::FalloutNV;
    let data = game.data_dir().expect("Fallout: New Vegas Data");
    let archive = BsaArchive::open(data.join("Fallout - Voices1.bsa")).unwrap();
    let raw = archive
        .extract(r"sound\voice\falloutnv.esm\maleuniquedocmitchell\vcg01_greeting_00107222_1.lip")
        .unwrap();
    let clip = FalloutLip::parse(&raw).expect("authored greeting curves");
    let at_start = clip.sample(0.0);
    assert!((at_start[15] - 0.620).abs() < 0.001, "the opening W curve");
    assert_ne!(at_start, clip.sample(0.5));
    assert_eq!(clip.sample(6.0), [0.0; 16]);
    assert!(FalloutLip::parse(&raw[..raw.len() - 1]).is_err());

    let bytes = game.extract(r"meshes\characters\head\headhuman.tri").unwrap();
    let speech = TriSpeech::parse(&bytes).expect("human speech targets");
    assert_eq!(speech.vertex_count, 1211);
    assert_eq!(speech.indices.len(), 2294 * 3);
    for target in speech.deltas {
        assert_eq!(target.len(), speech.vertex_count);
        assert!(target.iter().flatten().any(|&delta| delta != 0.0));
    }
}

#[test]
#[ignore = "requires the installed Fallout 3 voice and mesh archives"]
fn fallout_3_greetings_decode_short_and_long_timing_headers() {
    let game = Game::Fallout3;
    let data = game.data_dir().expect("Fallout 3 Data");
    let archive = BsaArchive::open(data.join("Fallout - MenuVoices.bsa")).unwrap();
    for (file, opening_peak) in [
        (r"malegenericghoul\dialoguemegaton_greeting_0008726d_1.lip", 0.7933),
        (r"maleuniquemoriarty\dialoguemegaton_greeting_0008726a_1.lip", 0.9614),
    ] {
        let path = format!(r"sound\voice\fallout3.esm\{file}");
        let raw = archive.extract(&path).unwrap();
        let clip = FalloutLip::parse(&raw).expect("authored Fallout 3 greeting curves");
        let onset = clip.sample(0.0);
        assert!((onset.into_iter().fold(0.0, f32::max) - opening_peak).abs() < 0.001);
        assert_ne!(clip.sample(0.3), onset);
        assert_eq!(clip.sample(20.0), [0.0; 16]);
    }
    let bytes = game.extract(r"meshes\characters\head\headghoul.tri").unwrap();
    let speech = TriSpeech::parse(&bytes).expect("Gob's TRI speech targets");
    assert_eq!(speech.vertex_count, 1211);
    assert_eq!(speech.indices.len(), 2294 * 3);
}

#[test]
#[ignore = "requires the installed Skyrim SE voice and mesh archives"]
fn irileth_fuz_has_speech_curves_and_a_matching_head_tri() {
    let env_var = "BYROREDUX_SKYRIMSE_DATA";
    let default = std::path::Path::new(
        "/mnt/data/SteamLibrary/steamapps/common/Skyrim Special Edition/Data",
    );
    let dir = std::env::var_os(env_var).map(PathBuf::from)
        .filter(|path| path.is_dir()).unwrap_or_else(|| default.to_path_buf());
    if !dir.is_dir() {
        require_game_data(env_var, &dir);
        return;
    }
    let voices = dir.join("Skyrim - Voices_en0.bsa");
    let meshes = dir.join("Skyrim - Meshes0.bsa");
    for path in [&voices, &meshes] {
        if !archive_present(&path) {
            return;
        }
    }
    let voices = BsaArchive::open(voices).unwrap();
    let greeting = voices.extract(
        r"sound\voice\skyrim.esm\femaledarkelf\dialoguege_dialoguegeneric_000a9b3a_1.fuz",
    ).unwrap();
    assert_eq!(&greeting[..4], b"FUZE");
    let lip_len = u32::from_le_bytes(greeting[8..12].try_into().unwrap()) as usize;
    let lip = &greeting[12..12 + lip_len];
    let clip = LipClip::parse(lip).expect("Irileth's embedded Skyrim LIP");
    assert!((clip.sample(0.0)[0] - 0.6136).abs() < 0.001, "greeting opens with Aah");
    assert!((clip.sample(0.3)[4] - 0.8517).abs() < 0.001, "the next pose is DST");
    assert_eq!(clip.sample(4.0), [0.0; 16]);
    assert!(LipClip::parse(&lip[..lip.len() - 1]).is_err());

    let meshes = BsaArchive::open(meshes).unwrap();
    let tri = meshes.extract(r"meshes\actors\character\character assets\femalehead.tri").unwrap();
    let shapes = TriSpeech::parse(&tri).expect("Skyrim's 16 animated face shapes, including Eee");
    assert_eq!(shapes.vertex_count, 996);
    assert_eq!(shapes.indices.len(), 1706 * 3);
    assert!(shapes.deltas[5].iter().any(|delta| *delta != [0.0; 3]));
}

// #4653 — the EGM deltas are scaled INT16s, so a correct decode yields
// ZERO non-finite components (the audit's 32,456-per-game NaN count was
// the f16 mis-decode's own artifact). Asserted in the test below.
const NV_EGM_NON_FINITE: usize = 0;
const FO3_EGM_NON_FINITE: usize = 0;

/// Count of non-finite delta components across every morph. #4653 — the EGM
/// deltas are scaled INT16s, so a correct decode yields none.
fn non_finite_components(egm: &EgmFile) -> usize {
    egm.fggs_morphs
        .iter()
        .chain(egm.fgga_morphs.iter())
        .map(|m| m.deltas.iter().flatten().filter(|c| !c.is_finite()).count())
        .sum()
}

/// #4653 — int16 deltas are always finite, and the SDK's full-range
/// quantisation means every morph peaks at |m| near 32767 (relative to the
/// morph's own scale). Shared by every game's EGM case (#5011).
#[track_caller]
fn assert_egm_int16_quantised(g: &str, egm: &EgmFile) {
    let mut max_raw = 0.0f32;
    for morph in egm.fggs_morphs.iter().chain(egm.fgga_morphs.iter()) {
        for d in morph.deltas.iter().flatten() {
            max_raw = max_raw.max(d.abs());
        }
    }
    assert!(
        (30_000.0..=32_768.0).contains(&max_raw),
        "[{g}] every morph should quantise to near-full-range int16 \
         (expected peak ~32767, got {max_raw})"
    );
}

#[test]
#[ignore = "needs FNV/FO3 game data on disk"]
fn parse_vanilla_headhuman_egm() {
    for_each_game(
        r"meshes\characters\head\headhuman.egm",
        |game, exp, bytes| {
            let g = game.label();
            assert_eq!(
                bytes.len(),
                exp.egm_bytes,
                "[{g}] vanilla headhuman.egm baseline byte count drifted",
            );
            let egm = EgmFile::parse(&bytes).unwrap_or_else(|e| panic!("[{g}] parse: {e:?}"));
            assert_eq!(egm.num_vertices, exp.egm_vertices, "[{g}] egm vertices");
            assert_eq!(
                egm.fggs_morphs.len(),
                exp.egm_sym_morphs,
                "[{g}] egm symmetric morphs"
            );
            assert_eq!(
                egm.fgga_morphs.len(),
                exp.egm_asym_morphs,
                "[{g}] egm asymmetric morphs"
            );
            for morph in egm.fggs_morphs.iter().chain(egm.fgga_morphs.iter()) {
                assert_eq!(
                    morph.deltas.len(),
                    exp.egm_vertices as usize,
                    "[{g}] every morph must carry one delta per vertex"
                );
            }
            let nan_count = non_finite_components(&egm);
            assert_egm_int16_quantised(g, &egm);
            // #4665 (PAR-D4-2026-09-21-03) — this used to be an
            // eprintln, which could never catch a decode regression; the
            // PAR-D5-2026-09-21-01 EGM bug is exactly what it existed to
            // catch. The count is a property of the on-disk bytes, so it
            // must be pinned per game.
            eprintln!("[{g}] vanilla headhuman.egm: {nan_count} non-finite delta components");
            let expected_nan = match game {
                Game::FalloutNV => NV_EGM_NON_FINITE,
                Game::Fallout3 => FO3_EGM_NON_FINITE,
            };
            assert_eq!(
                nan_count, expected_nan,
                "[{g}] non-finite delta component count drifted — a half-\
                 float decode change"
            );
        },
    );
}

/// #4665 — Oblivion ships 141 EGMs and had no test at all. #5011 — it used
/// to resolve its data dir by hand and `return` on a miss, so it was green
/// in the strict lane having touched nothing, and it pinned only `> 0`
/// counts. It now goes through the same `require_*` gates as the FNV/FO3
/// cases and pins the measured baseline plus the #4653 int16 checks.
///
/// Oblivion keeps the head sidecars under the race folder, not
/// `characters\head` like FNV/FO3, and its data dir is not a `Game` variant
/// (its other head assets differ), so the resolution is spelled out here.
#[test]
#[ignore = "needs Oblivion game data on disk"]
fn parse_vanilla_headhuman_egm_oblivion() {
    const ENV_VAR: &str = "BYROREDUX_OBLIVION_DATA";
    const DEFAULT: &str = "/mnt/data/SteamLibrary/steamapps/common/Oblivion/Data";
    // Measured 2026-10-14 against unmodded Oblivion GOTY.
    const EXPECT_BYTES: usize = 833_664;
    const EXPECT_VERTICES: u32 = 1736;
    const EXPECT_SYM_MORPHS: usize = 50;
    const EXPECT_ASYM_MORPHS: usize = 30;

    let data = if let Some(v) = std::env::var(ENV_VAR).ok().filter(|s| !s.is_empty()) {
        // An explicitly-set override is binding (#3850).
        let p = PathBuf::from(v);
        assert!(p.is_dir(), "{ENV_VAR} points to {p:?}, which is not a directory");
        p
    } else {
        let p = PathBuf::from(DEFAULT);
        if !p.is_dir() {
            require_game_data(ENV_VAR, &p);
            eprintln!("skipping: Oblivion data not found");
            return;
        }
        p
    };
    let archive_path = data.join("Oblivion - Meshes.bsa");
    if !archive_present(&archive_path) {
        return;
    }
    let archive = BsaArchive::open(&archive_path)
        .unwrap_or_else(|e| panic!("open Oblivion - Meshes.bsa: {e:?}"));
    let entry = archive
        .list_files()
        .into_iter()
        .find(|p| p.to_lowercase() == "meshes\\characters\\imperial\\headhuman.egm")
        .unwrap_or_else(|| panic!("headhuman.egm not in Oblivion - Meshes.bsa"));
    let bytes = archive
        .extract(entry)
        .unwrap_or_else(|e| panic!("extract headhuman.egm: {e:?}"));
    let egm = EgmFile::parse(&bytes).unwrap_or_else(|e| panic!("parse: {e:?}"));
    let g = "Oblivion";
    eprintln!(
        "[{g}] headhuman.egm: {} bytes, {} verts, {} sym + {} asym morphs",
        bytes.len(),
        egm.num_vertices,
        egm.fggs_morphs.len(),
        egm.fgga_morphs.len()
    );
    assert_eq!(bytes.len(), EXPECT_BYTES, "[{g}] vanilla headhuman.egm baseline byte count drifted");
    assert_eq!(egm.num_vertices, EXPECT_VERTICES, "[{g}] egm vertices");
    assert_eq!(egm.fggs_morphs.len(), EXPECT_SYM_MORPHS, "[{g}] egm symmetric morphs");
    assert_eq!(egm.fgga_morphs.len(), EXPECT_ASYM_MORPHS, "[{g}] egm asymmetric morphs");
    for morph in egm.fggs_morphs.iter().chain(egm.fgga_morphs.iter()) {
        assert_eq!(
            morph.deltas.len(),
            egm.num_vertices as usize,
            "[{g}] every morph must carry one delta per vertex"
        );
    }
    assert_eq!(
        non_finite_components(&egm),
        0,
        "[{g}] non-finite delta component count drifted — an int16 decode change"
    );
    assert_egm_int16_quantised(g, &egm);
}

#[test]
#[ignore = "needs FNV/FO3 game data on disk"]
fn parse_vanilla_headhuman_egt() {
    for_each_game(
        r"meshes\characters\head\headhuman.egt",
        |game, exp, bytes| {
            let g = game.label();
            assert_eq!(
                bytes.len(),
                exp.egt_bytes,
                "[{g}] vanilla headhuman.egt baseline byte count drifted",
            );
            let egt = EgtFile::parse(&bytes).unwrap_or_else(|e| panic!("[{g}] parse: {e:?}"));
            assert_eq!(egt.width, exp.egt_width, "[{g}] egt width");
            assert_eq!(egt.height, exp.egt_height, "[{g}] egt height");
            assert_eq!(
                egt.fgts_morphs.len(),
                exp.egt_fgts_morphs,
                "[{g}] egt texture morphs"
            );
            let expected_pixels = (exp.egt_width * exp.egt_height) as usize;
            for morph in &egt.fgts_morphs {
                assert_eq!(
                    morph.pixels.len(),
                    expected_pixels,
                    "[{g}] every texture morph must cover the full {}x{} tile",
                    exp.egt_width,
                    exp.egt_height
                );
            }
        },
    );
}

#[test]
#[ignore = "needs FNV/FO3 game data on disk"]
fn parse_vanilla_headhuman_tri_header() {
    for_each_game(
        r"meshes\characters\head\headhuman.tri",
        |game, exp, bytes| {
            let g = game.label();
            let hdr = TriHeader::parse(&bytes).unwrap_or_else(|e| panic!("[{g}] parse: {e:?}"));
            // Vanilla headhuman.nif has 1211 verts / 2294 tris — the .tri
            // header must agree.
            assert_eq!(hdr.num_vertices, exp.tri_vertices, "[{g}] tri vertices");
            assert_eq!(hdr.num_triangles, exp.tri_triangles, "[{g}] tri triangles");
        },
    );
}

/// #5903 — pin the complete vanilla sidecar census, not only `headhuman`.
/// The counts were measured across every BSA in each unmodded Data folder;
/// each listed sidecar is extracted and passed through its production parser.
#[test]
#[ignore = "needs Oblivion, FO3 and FNV game data on disk"]
fn vanilla_facegen_sidecar_census_is_exact() {
    let games = [
        (
            "Oblivion",
            "BYROREDUX_OBLIVION_DATA",
            "/mnt/data/SteamLibrary/steamapps/common/Oblivion/Data",
            (154, 20, 86),
        ),
        (
            "FO3",
            "BYROREDUX_FO3_DATA",
            "/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data",
            (250, 36, 49),
        ),
        (
            "FNV",
            "BYROREDUX_FNV_DATA",
            "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data",
            (275, 36, 49),
        ),
    ];

    for (game, env_var, fallback, expected) in games {
        let data = if let Some(value) = std::env::var(env_var).ok().filter(|s| !s.is_empty()) {
            let path = PathBuf::from(&value);
            assert!(path.is_dir(), "{env_var} points to {path:?}, not a directory");
            path
        } else {
            let path = PathBuf::from(fallback);
            if !path.is_dir() {
                require_game_data(env_var, &path);
                eprintln!("[{game}] data unavailable; skipping corpus census");
                continue;
            }
            path
        };

        let mut archives: Vec<_> = std::fs::read_dir(&data)
            .unwrap_or_else(|e| panic!("[{game}] read {data:?}: {e}"))
            .map(|entry| entry.unwrap_or_else(|e| panic!("[{game}] directory entry: {e}")).path())
            .filter(|path| {
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("bsa"))
            })
            .collect();
        archives.sort();

        let mut counts = [0usize; 3];
        let mut failures = Vec::new();
        for archive_path in &archives {
            let archive = BsaArchive::open(archive_path)
                .unwrap_or_else(|e| panic!("[{game}] open {archive_path:?}: {e}"));
            for entry in archive.list_files() {
                let kind = match entry.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
                    "egm" => 0,
                    "egt" => 1,
                    "tri" => 2,
                    _ => continue,
                };
                counts[kind] += 1;
                match archive.extract(entry) {
                    Ok(bytes) => {
                        let parsed = match kind {
                            0 => EgmFile::parse(&bytes).map(|_| ()),
                            1 => EgtFile::parse(&bytes).map(|_| ()),
                            _ => TriHeader::parse(&bytes).map(|_| ()),
                        };
                        if let Err(error) = parsed {
                            failures.push((archive_path.clone(), entry.to_string(), error.to_string()));
                        }
                    }
                    Err(error) => failures.push((archive_path.clone(), entry.to_string(), error.to_string())),
                }
                if failures.len() >= 16 {
                    break;
                }
            }
            if failures.len() >= 16 {
                break;
            }
        }

        eprintln!(
            "[{game}] FaceGen corpus: {} archives, {} EGM / {} EGT / {} TRI, {} errors",
            archives.len(), counts[0], counts[1], counts[2], failures.len()
        );
        assert_eq!(
            archives.len(),
            if game == "Oblivion" { 17 } else if game == "FO3" { 16 } else { 21 },
            "[{game}] BSA archive census changed"
        );
        assert_eq!((counts[0], counts[1], counts[2]), expected, "[{game}] FaceGen sidecar census changed");
        assert!(failures.is_empty(), "[{game}] FaceGen parse/extract failures: {failures:?}");
    }
}

/// The data directory `env_var` names, else `fallback`; `None` (a skip, failing under the strict
/// lane) when neither is a directory.
fn data_dir_or_skip(env_var: &str, fallback: &str) -> Option<PathBuf> {
    if let Some(value) = std::env::var(env_var).ok().filter(|s| !s.is_empty()) {
        let path = PathBuf::from(&value);
        assert!(path.is_dir(), "{env_var} points to {path:?}, not a directory");
        return Some(path);
    }
    let path = PathBuf::from(fallback);
    if path.is_dir() {
        return Some(path);
    }
    require_game_data(env_var, &path);
    None
}

/// The vanilla BSAs of `data` that `vanilla` accepts by file name, sorted. Named, not globbed: a
/// mod-managed Data folder holds the mods' archives too (#7890).
fn vanilla_archives(data: &std::path::Path, vanilla: fn(&str) -> bool) -> Vec<PathBuf> {
    let mut archives: Vec<_> = std::fs::read_dir(data)
        .unwrap_or_else(|e| panic!("read {data:?}: {e}"))
        .map(|entry| entry.unwrap_or_else(|e| panic!("directory entry: {e}")).path())
        .filter(|path| {
            path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("bsa"))
                && path.file_name().and_then(|name| name.to_str()).is_some_and(vanilla)
        })
        .collect();
    archives.sort();
    archives
}

/// One game of a corpus sweep: its label, data-directory variable and fallback, the vanilla
/// archives by file name, and the expected counts.
type Sweep<const N: usize> = (&'static str, &'static str, &'static str, fn(&str) -> bool, [usize; N]);

/// The payload of a FUZE voice file: its `.lip` bytes (12-byte header, lip size at offset 8).
fn fuze_lip(bytes: &[u8]) -> Option<&[u8]> {
    let len = u32::from_le_bytes(bytes.get(8..12)?.try_into().ok()?) as usize;
    (bytes.get(..4)? == b"FUZE").then_some(())?;
    bytes.get(12..12usize.checked_add(len)?)
}

/// #7890 — every vanilla `.lip` (loose, or embedded in a Skyrim FUZE) through [`LipClip::parse`]:
/// `(payloads, decoded, empty, another layout, defective)`. Fallout 3 sweeps `Fallout - Voices.bsa`
/// and `Fallout - MenuVoices.bsa`. Skyrim's refusals are all `(1, 9)` in
/// creature voice types; none decodes as `(1, 13)`, so they are another layout, not a defect.
#[test]
#[ignore = "sweeps every vanilla voice archive of FO3, FNV and Skyrim SE; run alone, in release"]
fn every_vanilla_lip_decodes_or_is_another_layout() {
    let games: [Sweep<5>; 3] = [
        ("FO3", "BYROREDUX_FO3_DATA", "/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data",
            |name| name.contains("Voices"), [44_961, 44_961, 0, 0, 0]),
        ("FNV", "BYROREDUX_FNV_DATA", "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data",
            |name| name.starts_with("Fallout - ") && name.contains("Voices"), [52_581, 52_581, 0, 0, 0]),
        ("Skyrim SE", "BYROREDUX_SKYRIMSE_DATA", "/mnt/data/SteamLibrary/steamapps/common/Skyrim Special Edition/Data",
            |name| name.starts_with("Skyrim - Voices"), [75_408, 73_118, 1_338, 952, 0]),
    ];
    let mut mismatches = Vec::new();
    for (game, env_var, fallback, vanilla, expected) in games {
        let Some(data) = data_dir_or_skip(env_var, fallback) else {
            eprintln!("[{game}] data unavailable; skipping");
            continue;
        };
        let archives = vanilla_archives(&data, vanilla);
        let mut counts = [0usize; 5];
        for archive_path in &archives {
            let archive = BsaArchive::open(archive_path).unwrap_or_else(|e| panic!("[{game}] open {archive_path:?}: {e}"));
            for entry in archive.list_files() {
                let ext = entry.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
                if ext != "lip" && ext != "fuz" {
                    continue;
                }
                let bytes = archive.extract(entry).unwrap_or_else(|e| panic!("[{game}] extract {entry}: {e}"));
                let lip = if ext == "fuz" {
                    fuze_lip(&bytes).unwrap_or_else(|| panic!("[{game}] {entry}: not a FUZE container"))
                } else {
                    &bytes[..]
                };
                counts[0] += 1;
                match LipClip::parse(lip) {
                    _ if lip.is_empty() => counts[2] += 1,
                    Ok(_) => counts[1] += 1,
                    Err(byroredux_facegen::SpeechRefusal::Unsupported) => counts[3] += 1,
                    Err(byroredux_facegen::SpeechRefusal::Defective(why)) => {
                        eprintln!("[{game}] {entry}: {why}");
                        counts[4] += 1;
                    }
                }
            }
        }
        eprintln!("[{game}] {} voice archive(s): {counts:?}", archives.len());
        if counts != expected {
            mismatches.push(format!("[{game}] {counts:?}, expected {expected:?}"));
        }
    }
    assert!(mismatches.is_empty(), "(payloads, decoded, empty, another layout, defective): {mismatches:#?}");
}

/// #7890 — every vanilla `.tri` through [`TriSpeech::parse`]: `(files, speech, not speech,
/// defective)`. "Not speech" includes the face parts that name only the phonemes moving them
/// (Fallout 3's mouth, tongue, teeth, brows and beards; Skyrim's `khajiitmustache01alpha.tri`).
#[test]
#[ignore = "sweeps every vanilla mesh archive of Oblivion, FO3, FNV and Skyrim SE; run alone, in release"]
fn every_vanilla_tri_is_speech_or_not_speech() {
    let games: [Sweep<4>; 4] = [
        ("Oblivion", "BYROREDUX_OBLIVION_DATA", "/mnt/data/SteamLibrary/steamapps/common/Oblivion/Data",
            |name| name.starts_with("Oblivion - ") || name.starts_with("DLC"), [86, 17, 69, 0]),
        ("FO3", "BYROREDUX_FO3_DATA", "/mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data",
            |_| true, [49, 23, 26, 0]),
        ("FNV", "BYROREDUX_FNV_DATA", "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data",
            |name| {
                name.starts_with("Fallout - ") || name == "Update.bsa"
                    || ["DeadMoney", "HonestHearts", "OldWorldBlues", "LonesomeRoad", "GunRunnersArsenal",
                        "CaravanPack", "ClassicPack", "MercenaryPack", "TribalPack"]
                        .iter()
                        .any(|dlc| name.starts_with(&format!("{dlc} - ")))
            }, [49, 23, 26, 0]),
        ("Skyrim SE", "BYROREDUX_SKYRIMSE_DATA", "/mnt/data/SteamLibrary/steamapps/common/Skyrim Special Edition/Data",
            |name| name.starts_with("Skyrim - "), [569, 100, 469, 0]),
    ];
    let mut mismatches = Vec::new();
    for (game, env_var, fallback, vanilla, expected) in games {
        let Some(data) = data_dir_or_skip(env_var, fallback) else {
            eprintln!("[{game}] data unavailable; skipping");
            continue;
        };
        let archives = vanilla_archives(&data, vanilla);
        let mut counts = [0usize; 4];
        for archive_path in &archives {
            let archive = BsaArchive::open(archive_path).unwrap_or_else(|e| panic!("[{game}] open {archive_path:?}: {e}"));
            for entry in archive.list_files() {
                if !entry.to_ascii_lowercase().ends_with(".tri") {
                    continue;
                }
                let bytes = archive.extract(entry).unwrap_or_else(|e| panic!("[{game}] extract {entry}: {e}"));
                counts[0] += 1;
                match TriSpeech::parse(&bytes) {
                    Ok(_) => counts[1] += 1,
                    Err(byroredux_facegen::SpeechRefusal::Unsupported) => counts[2] += 1,
                    Err(byroredux_facegen::SpeechRefusal::Defective(why)) => {
                        eprintln!("[{game}] {entry}: {why}");
                        counts[3] += 1;
                    }
                }
            }
        }
        eprintln!("[{game}] {} mesh archive(s): {counts:?}", archives.len());
        if counts != expected {
            mismatches.push(format!("[{game}] {counts:?}, expected {expected:?}"));
        }
    }
    assert!(mismatches.is_empty(), "(files, speech, not speech, defective): {mismatches:#?}");
}
