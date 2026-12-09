//! Real-data CSG reader regression (M49 — FO4 Shared precombine geometry).
//!
//! Validates the `Fallout4 - Geometry.csg` container parse + PSG
//! addressing against ground truth taken from the
//! `BSPackedCombinedSharedGeomDataExtra` block of
//! `meshes\precombined\0000e2db_02be5e11_oc.nif` (object 0): PSG
//! `data_offset = 152449338`, `num_verts = 770`, on-disk vertex stride
//! 20, `tri_total = 1010`. The triangle block sits at `data_offset +
//! num_verts*20`; its u16 indices are 0-based and dense
//! (`max == num_verts - 1`). A wrong header parse, chunk-size model, or
//! boundary stitch would corrupt those indices. Full spec:
//! `docs/engine/fo4-csg-format.md`.
//!
//! Gated `#[ignore]` on `BYROREDUX_FO4_DATA`; opt-in via:
//! ```sh
//! cargo test -p byroredux-bsa --test csg_real -- --ignored
//! ```

use byroredux_bsa::{CsgArchive, CSG_CHUNK_SIZE};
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

fn fo4_data_dir() -> Option<PathBuf> {
    if let Some(v) = std::env::var("BYROREDUX_FO4_DATA")
        .ok()
        .filter(|s| !s.is_empty())
    {
        let p = PathBuf::from(&v);
        if p.is_dir() {
            return Some(p);
        }
        // #3850: an explicitly-set override is BINDING — never silently
        // substitute the hardcoded dev-machine path.
        panic!("BYROREDUX_FO4_DATA points to {v:?}, which is not a directory");
    }
    let p = PathBuf::from("/mnt/data/SteamLibrary/steamapps/common/Fallout 4/Data");
    if p.is_dir() {
        return Some(p);
    }
    require_game_data("BYROREDUX_FO4_DATA", &p);
    None
}

#[test]
#[ignore = "needs FO4 game data on disk"]
fn fallout4_geometry_csg_header_and_object_decode() {
    let Some(data) = fo4_data_dir() else {
        eprintln!("Skipping: BYROREDUX_FO4_DATA not set and default path missing");
        return;
    };
    let path = data.join("Fallout4 - Geometry.csg");
    if !archive_present(&path) {
        return;
    }

    let csg = CsgArchive::open(&path).expect("open Fallout4 - Geometry.csg");

    // Header constants from the Steam build (240 043 177 bytes).
    assert_eq!(csg.num_objects(), 32_370, "object-table count");
    assert_eq!(csg.num_chunks(), 6_841, "chunk-table count");

    // All chunks but the last inflate to 64 KiB; the last is partial.
    let psg_len = csg.psg_len().expect("psg_len");
    let expected_full = (csg.num_chunks() as u64 - 1) * CSG_CHUNK_SIZE as u64;
    assert!(
        psg_len > expected_full && psg_len < expected_full + CSG_CHUNK_SIZE as u64,
        "psg_len {psg_len} should be (n-1)*64KiB + partial-last"
    );

    // Ground-truth object 0 of 0000e2db_02be5e11_oc.nif.
    const DATA_OFFSET: u64 = 152_449_338;
    const NUM_VERTS: usize = 770;
    const PSG_STRIDE: usize = 20; // runtime 28 with FULLPREC → half pos = 20 on disk
    const TRI_TOTAL: usize = 1010;

    let vert_bytes = NUM_VERTS * PSG_STRIDE;
    let buf = csg
        .read_psg(DATA_OFFSET, vert_bytes + TRI_TOTAL * 6)
        .expect("read_psg object 0");
    assert_eq!(buf.len(), vert_bytes + TRI_TOTAL * 6);

    // Triangle block: u16×3 indices into [0, NUM_VERTS), dense to nv-1.
    let mut max_idx = 0u16;
    for t in 0..TRI_TOTAL {
        let base = vert_bytes + t * 6;
        for k in 0..3 {
            let idx = u16::from_le_bytes(buf[base + k * 2..base + k * 2 + 2].try_into().unwrap());
            assert!(
                (idx as usize) < NUM_VERTS,
                "triangle {t} index {idx} >= num_verts {NUM_VERTS} — wrong stride/offset/chunk model"
            );
            max_idx = max_idx.max(idx);
        }
    }
    assert_eq!(
        max_idx as usize,
        NUM_VERTS - 1,
        "index buffer should reference every vertex up to nv-1"
    );

    // First triangle of LOD0 is (0,1,2) for this object.
    let t0: Vec<u16> = (0..3)
        .map(|k| {
            u16::from_le_bytes(
                buf[vert_bytes + k * 2..vert_bytes + k * 2 + 2]
                    .try_into()
                    .unwrap(),
            )
        })
        .collect();
    assert_eq!(t0, vec![0, 1, 2], "first triangle");
}
