//! Starfield `.mat` resolution arm (#1289 / SF-D3-NEW-01).
//!
//! Extracted from the 2051-LOC `asset_provider/tests.rs` (#2411 / TD1-010)
//! at the topic-divider comments that file already carried. Contents
//! unchanged.

use super::super::*;
use super::imported_mesh_with_material_path;

// ── #1289 / SF-D3-NEW-01 — Starfield `.mat` arm in
//   `merge_external_material`. Verifies the audit-fail closure: a
//   Starfield-shaped mesh (`.mat` material path) flips `is_pbr`
//   when (and only when) the Component Database is loaded.

/// #3889 — register a CDB payload through the *production* path.
///
/// These tests used to call `MaterialProvider::register_starfield_cdb`, an
/// unreachable duplicate of the registration logic; `discover_starfield_cdbs`
/// never called it. This mirrors exactly what production does — probe, then
/// count on success — so a regression in `probe_starfield_cdb` now fails
/// these tests instead of passing them.
fn register_probed(provider: &mut MaterialProvider, bytes: &[u8]) {
    register_probed_from(provider, bytes, "test-archive");
}

fn register_probed_from(provider: &mut MaterialProvider, bytes: &[u8], source: &str) {
    if crate::asset_provider::material::probe_starfield_cdb(bytes, "test").is_some() {
        provider.register_starfield_cdb_probe(source.into(), CDB_INNER_PATH.into());
    }
}

const CDB_INNER_PATH: &str = "materials\\materialsbeta.cdb";

/// #3398 Phase 2 — register a synthetic CDB whose material index is
/// ALREADY BUILT and cached, so `merge_external_material` exercises the
/// production `lookup_cdb_material` path without an on-disk archive.
/// The fixture CDB is `crates/sfmaterial`'s structurally faithful
/// miniature (key join + alignment + layer walk); its one material,
/// `materials\test\widget.mat`, carries color/normal/rough slots.
fn register_indexed(provider: &mut MaterialProvider) {
    register_indexed_with(
        byroredux_sfmaterial::test_support::synthetic_material_cdb(),
        "test-archive-widget",
        provider,
    )
}

/// #5197 — the `register_indexed` shape over the iron-colour CDB variant.
fn register_indexed_iron_color(provider: &mut MaterialProvider) {
    register_indexed_with(
        byroredux_sfmaterial::test_support::synthetic_material_cdb_with_iron_color(),
        "test-archive-iron-color",
        provider,
    )
}

/// Each fixture gets its own archive `source`, so its entry in the
/// process-global `sf_cdb_index_cache` is its own key: two fixtures
/// injected under one shared key race under the parallel test runner, and
/// the widget test read the iron-colour index (`iris_iron_color.dds`).
fn register_indexed_with(bytes: Vec<u8>, source: &str, provider: &mut MaterialProvider) {
    let index =
        byroredux_sfmaterial::MaterialIndex::build(&bytes).expect("synthetic CDB must index");
    let key = format!("{source}|{CDB_INNER_PATH}");
    sf_cdb_index_cache_insert_for_test(&key, std::sync::Arc::new(index));
    register_probed_from(provider, &bytes, source);
}

/// Synthetic minimal CDB: BETH magic + header + STRT (empty) + TYPE
/// chunk declaring zero types. Sufficient for `probe_starfield_cdb`
/// to mark `has_starfield_cdb() == true` without needing 105 MB of
/// real Starfield data.
///
/// `chunkCount` field is "chunks INCLUDING the BETH header" per
/// `crates/sfmaterial/src/reader.rs::index_chunks` (its
/// `chunk_count_incl_beth` read + `- 1` derivation) — BETH + STRT + TYPE
/// = 3, so the post-header chunk loop reads 2.
///
/// #4276 (SF-D3-2026-09-11-05) — this used to cite a hardcoded line range
/// (143-147) that had drifted to land inside `probe_header`'s body
/// instead, after unrelated edits moved `index_chunks` further down the
/// file. Named by function only now, not by line number, so a future
/// edit can't silently point this at the wrong function again.
pub(super) fn minimal_cdb_bytes() -> Vec<u8> {
    let mut buf = Vec::with_capacity(40);
    // 16-byte header: magic + headerSize + fileVersion + chunkCount=3.
    buf.extend_from_slice(&0x48544542u32.to_le_bytes()); // BETH
    buf.extend_from_slice(&8u32.to_le_bytes()); // headerSize
    buf.extend_from_slice(&4u32.to_le_bytes()); // fileVersion
    buf.extend_from_slice(&3u32.to_le_bytes()); // chunkCount (incl BETH)
                                                // STRT chunk: type + size + empty payload.
    buf.extend_from_slice(b"STRT");
    buf.extend_from_slice(&0u32.to_le_bytes()); // size = 0
                                                // TYPE chunk: type + size=4 + u32 type_count=0.
    buf.extend_from_slice(b"TYPE");
    buf.extend_from_slice(&4u32.to_le_bytes()); // size = 4
    buf.extend_from_slice(&0u32.to_le_bytes()); // type_count = 0
    buf
}

/// #1571 / SF-D3-03 — the discovery predicate must match the base
/// CDB AND every DLC/Creation-namespaced one, and reject everything
/// else. `Ba2Archive::list_files` hands back lowercase/backslash
/// paths, but the predicate normalises so it's robust to either.
#[test]
fn is_materialsbeta_cdb_path_matches_base_and_dlc() {
    // Base game.
    assert!(is_materialsbeta_cdb_path("materials\\materialsbeta.cdb"));
    // DLC / Creations — the paths the hardcoded extract missed.
    assert!(is_materialsbeta_cdb_path(
        "materials\\creations\\shatteredspace\\materialsbeta.cdb"
    ));
    assert!(is_materialsbeta_cdb_path(
        "materials\\creations\\sfbgs003\\materialsbeta.cdb"
    ));
    assert!(is_materialsbeta_cdb_path(
        "materials\\creations\\sfbgs00d\\materialsbeta.cdb"
    ));
    // Forward-slash + mixed-case input still matches (normalised).
    assert!(is_materialsbeta_cdb_path(
        "Materials/Creations/ShatteredSpace/MaterialsBeta.cdb"
    ));
    // Non-CDB / wrong-root paths are rejected.
    assert!(!is_materialsbeta_cdb_path("materials\\foo\\bar.bgsm"));
    assert!(!is_materialsbeta_cdb_path(
        "meshes\\materialsbeta.cdb" // right filename, wrong root
    ));
    assert!(!is_materialsbeta_cdb_path("materialsbeta.cdb")); // no materials\ root
}

/// #1571 — every discovered CDB is held in load order (base first,
/// then DLC) so SF-D3-01 Phase 2 can build one last-wins index. The
/// pre-fix single `Option<Arc<…>>` could only hold one, silently
/// dropping DLC materials once Phase 2 lands.
#[test]
fn discovered_cdbs_accumulate_in_load_order() {
    let mut provider = MaterialProvider::new();
    assert!(!provider.has_starfield_cdb(), "empty provider has no CDB");

    // Base CDB, then a DLC CDB — both pass the header-only probe
    // (#2100), both counted.
    register_probed(&mut provider, &minimal_cdb_bytes());
    register_probed(&mut provider, &minimal_cdb_bytes());
    assert!(provider.has_starfield_cdb());
    assert_eq!(
        provider.sf_cdb_count, 2,
        "a second CDB must increment the count, not replace the first (was \
         the single-Option bug that dropped DLC CDBs)"
    );

    // A malformed CDB is rejected (peek_magic, #2102) + warned, leaving
    // the count intact.
    register_probed(&mut provider, b"not a cdb");
    assert_eq!(
        provider.sf_cdb_count, 2,
        "a rejected CDB must not change the already-counted CDBs"
    );
}

/// Audit-fail closure: a `.mat` path on a Starfield mesh with the
/// CDB loaded must flip `is_pbr=true` so `pack_imported_material_flags`
/// packs `MAT_FLAG_PBR_BSDF` and `triangle.frag` routes through
/// Disney BSDF instead of legacy Lambert.
#[test]
fn merge_sets_is_pbr_on_mat_path_when_cdb_loaded() {
    let mut pool = byroredux_core::string::StringPool::new();
    let mut provider = MaterialProvider::new();
    register_probed(&mut provider, &minimal_cdb_bytes());
    assert!(
        provider.has_starfield_cdb(),
        "minimal CDB payload must mark the provider as Starfield-loaded"
    );

    let mut mesh = imported_mesh_with_material_path(&mut pool, "materials/setpieces/cargobay.mat");
    assert!(
        !mesh.material.is_pbr,
        "fresh ImportedMesh defaults to is_pbr=false"
    );

    let outcome = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false);

    // #2709 (SF-D9-03) — this is the exact case the old `bool` return
    // could not name: the sidecar resolved, but the arm forwarded only
    // the `is_pbr` routing flag and no authored field. `PresenceOnly`,
    // never `Merged` — until Phase 2's CDB per-field extraction lands.
    assert_eq!(
        outcome,
        MergeOutcome::PresenceOnly,
        ".mat arm resolves but forwards no authored field"
    );
    assert!(outcome.resolved(), "the .mat sidecar did resolve");
    assert!(
        !outcome.merged(),
        "no authored field was forwarded — must not count as a populated merge"
    );
    assert!(
        mesh.material.is_pbr,
        "Starfield .mat path must flip is_pbr=true → MAT_FLAG_PBR_BSDF in shader"
    );
    // `from_bgsm` deliberately stays false — that flag gates BGSM
    // spec-glossiness translation which is wrong for Starfield .mat
    // (metalness/roughness direct authoring).
    assert!(
        !mesh.material.from_bgsm,
        "Starfield path must NOT set from_bgsm"
    );
}

/// Post-#3398 shape of the #2359 invariant: a `.mat` path whose key is
/// NOT in any built CDB index (here: the zero-class minimal fixture)
/// keeps the Phase-1 behavior — `PresenceOnly`, no authored field. The
/// merge must not claim `Merged` off presence alone; only a real CDB
/// lookup that supplied data does (see
/// `mat_path_merges_cdb_authored_textures_when_indexed`).
#[test]
fn mat_path_lookup_miss_keeps_presence_only_and_no_textures() {
    let mut pool = byroredux_core::string::StringPool::new();
    let mut provider = MaterialProvider::new();
    register_probed(&mut provider, &minimal_cdb_bytes());
    assert!(provider.has_starfield_cdb());

    let mut mesh =
        imported_mesh_with_material_path(&mut pool, "materials/setpieces/reactor_core.mat");
    let outcome = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false);

    assert_eq!(
        outcome,
        MergeOutcome::PresenceOnly,
        "a lookup miss resolves the CDB but must not claim Merged"
    );
    assert_eq!(
        mesh.material.textures,
        byroredux_nif::import::MaterialTextureSet::default(),
        "a lookup miss forwards zero authored texture data"
    );
}

/// #3398 Phase 2 — the inverted contract: with a built material index
/// behind the provider, the `.mat` arm returns `MergeOutcome::Merged`
/// and forwards authored CDB texture data through the canonical
/// `MaterialTextureSet` roles. The four canonical-fit slots land
/// (color/normal/emissive/height as the fixture provides them); the
/// five parked kinds (opacity/rough/metal/ao/transmissive) stay parked —
/// `rough` is in the fixture's CDB and must NOT appear, which is the
/// #4429 XOR guard enforced from the consumer side.
#[test]
fn mat_path_merges_cdb_authored_textures_when_indexed() {
    let mut pool = byroredux_core::string::StringPool::new();
    let mut provider = MaterialProvider::new();
    register_indexed(&mut provider);
    assert!(provider.has_starfield_cdb());

    let mut mesh =
        imported_mesh_with_material_path(&mut pool, "materials/test/widget.mat");
    let outcome = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false);

    assert_eq!(
        outcome,
        MergeOutcome::Merged,
        "a resolved CDB material with authored texture data must count as Merged"
    );
    assert!(mesh.material.is_pbr, "Disney/PBR lobe routing");
    assert!(!mesh.material.from_bgsm, "FO4 convention flag stays clear");

    let base = pool
        .resolve(mesh.material.textures.base_color.expect("color slot"))
        .expect("interned");
    assert!(
        base.to_ascii_lowercase().ends_with("widget_color.dds"),
        "base_color carries the CDB slot-0 path, got {base:?}"
    );
    let normal = pool
        .resolve(mesh.material.textures.normal.expect("normal slot"))
        .expect("interned");
    assert!(
        normal.to_ascii_lowercase().ends_with("widget_normal.dds"),
        "normal carries the CDB slot-1 path, got {normal:?}"
    );
    // The parked kinds: slot 3 (roughness) IS present in the fixture's
    // CDB payload but has no canonical destination yet — nifal.md's
    // parked table owns it (#4429).
    assert!(
        mesh.material.textures.smooth_spec.is_none(),
        "roughness stays parked — no silent sign flip into the gloss slot"
    );
    // The fixture's texture set also carries an enabled slot-0
    // TextureReplacement — but #5190: the replacement authors a colour
    // INSTEAD of the texture in its slot, and base_color IS bound here, so
    // the albedo must NOT be tinted. (Pre-fix this assertion pinned the
    // texture × flat-colour product — exactly the bug.) The no-texture
    // replacement case and the parked non-colour slots are pinned in
    // merge.rs's `cdb_flat_color_tests`.
    assert_eq!(
        mesh.material.diffuse_color,
        [1.0, 1.0, 1.0],
        "a bound colour texture wins — the slot-0 replacement must not tint it"
    );
}

/// #5197 — a CDB hit must stamp dielectric-neutral PBR scalars instead of
/// letting `Material::resolve_pbr`'s NaN backstop re-run the keyword
/// classifier over the CDB colour path. Starfield authors
/// metalness/roughness explicitly (parked metal/rough slots plus
/// `MaterialParamFloat`, both untranslated), so the only scalars the merge
/// can honestly supply are the classifier's own no-signal neutral; the
/// filename guess fabricated conductors out of asset names — the corpus
/// census puts 275 of 12,581 colour maps on a metal arm, including
/// `iris_iron_color.dds` (a 0.9-metal eye) and fruit-bin bins.
#[test]
fn cdb_hit_stamps_neutral_scalars_instead_of_keyword_classifying() {
    use crate::material_translate::{translate_material, ResolvedPaths};

    let mut pool = byroredux_core::string::StringPool::new();
    let mut provider = MaterialProvider::new();
    register_indexed_iron_color(&mut provider);
    assert!(provider.has_starfield_cdb());

    let mut mesh =
        imported_mesh_with_material_path(&mut pool, "materials/test/widget.mat");
    let outcome = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false);
    assert_eq!(outcome, MergeOutcome::Merged);
    assert_eq!(
        mesh.material.metalness_override,
        Some(0.0),
        "dielectric metalness replaces the NaN sentinel — the keyword \
         classifier would have said 0.9 for the iron-named colour path"
    );
    assert_eq!(
        mesh.material.roughness_override,
        Some(0.85),
        "the classifier's no-signal matte replaces the NaN sentinel"
    );

    // End to end: the scalars the renderer sees are the neutral, not the
    // fabricated conductor.
    let material = translate_material(
        &mesh.material,
        None,
        ResolvedPaths {
            textures: byroredux_nif::import::MaterialTextureSet::default(),
            material_path: None,
            source_base_color: None,
            texture_set_flags: 0,
        },
        0,
    );
    assert_eq!(material.metalness, 0.0);
    assert_eq!(material.roughness, 0.85);
}

/// #3398 Phase 2 — a `.bgsm`-named Starfield reference that misses the
/// sidecar resolver but HITS the CDB (17 of 57 in the sampled corpus,
/// because the CDB key ignores the reference's own suffix) takes the
/// full CDB merge, not just the PBR flip.
#[test]
fn bgsm_named_starfield_path_merges_from_cdb_on_sidecar_miss() {
    let mut pool = byroredux_core::string::StringPool::new();
    let mut provider = MaterialProvider::new();
    register_indexed(&mut provider);

    let mut mesh =
        imported_mesh_with_material_path(&mut pool, "materials/test/widget.bgsm");
    let outcome =
        merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false);

    assert_eq!(outcome, MergeOutcome::Merged);
    assert!(
        mesh.material.textures.base_color.is_some(),
        "the CDB lookup behind the sidecar miss forwarded authored data"
    );
    assert!(!mesh.material.from_bgsm, "no BGSM resolved — convention flag clear");
}

/// #4429 (SF-2026-09-16-D3-01) — the guard that survives Phase 2.
///
/// Starfield's five single-channel kinds must be EITHER canonical
/// `MaterialTextureSet` roles OR rows in nifal.md's parked table — never
/// both (a landed role still listed as parked rots the spec) and never
/// neither (a kind dropped from the parked table without a struct field is
/// the silent-drop NIFAL forbids). Opacity (#7421), roughness and metalness
/// (#7422) and occlusion (#7423) are roles; transmission is parked. Routing `_rough`
/// into the gloss-consuming `smooth_spec` slot would still be a silent sign
/// flip. A role that lands fails the XOR below until the parked list is
/// updated in the same change.
#[test]
fn starfield_single_channel_kinds_are_parked_by_name_or_canonical() {
    // (canonical role name, Starfield's on-disk suffix)
    const KINDS: [(&str, &str); 5] = [
        ("roughness", "_rough"),
        ("metalness", "_metal"),
        ("occlusion", "_ao"),
        ("opacity", "_opacity"),
        ("transmissive", "_transmissive"),
    ];
    const TYPES_SRC: &str = include_str!("../../../../crates/nif/src/import/types/material.rs");
    let struct_body = TYPES_SRC
        .split_once("pub struct MaterialTextureSet<T> {")
        .expect("MaterialTextureSet must still be declared here")
        .1
        .split_once("\n}")
        .expect("unterminated struct")
        .0;
    const NIFAL_SRC: &str = include_str!("../../../../docs/engine/nifal.md");
    // #5003 — scan only nifal.md's ANCHORED parked list, not the whole
    // file: four of the five suffixes also appear in the TXST slot map and
    // the `smooth_spec` sign-flip rationale in the same paragraph, so a
    // whole-file `contains` stayed green when a kind was dropped from the
    // list itself.
    let span = NIFAL_SRC
        .split_once("<!-- parked-starfield-kinds")
        .expect("nifal.md must open the parked-starfield-kinds anchor")
        .1
        .split_once("/parked-starfield-kinds -->")
        .expect("nifal.md must close the parked-starfield-kinds anchor")
        .0;
    // The span must carry no backticked tokens beyond the parked kinds
    // themselves — stray tokens in it would re-loosen the anchor.
    for token in span.split('`').skip(1).step_by(2) {
        assert!(
            KINDS.iter().any(|&(_, suffix)| suffix == token),
            "unexpected backticked token `{token}` inside the parked-starfield-kinds span"
        );
    }

    for (kind, suffix) in KINDS {
        let in_struct = struct_body.contains(&format!("pub {kind}: T,"));
        let parked = span.contains(&format!("`{suffix}`"));
        assert!(
            in_struct ^ parked,
            "Starfield kind `{suffix}` is {} — when CDB Phase 2 lands a role it \
             must arrive as a named `MaterialTextureSet` field AND move out of \
             nifal.md's parked list in the same change (#4429); the near-miss \
             misroutes (`_rough` → gloss-consuming `smooth_spec`) are forbidden",
            match (in_struct, parked) {
                (true, true) => "both a struct role and still parked in nifal.md",
                _ => "neither a struct role nor parked in nifal.md",
            }
        );
    }

    // Prove the anchor is what carries the pin: drop one kind from the
    // span alone (no struct field to catch it) and the XOR must go false —
    // pre-#5003 the unanchored scan stayed green through exactly this
    // edit because the TXST slot map still mentioned the suffix.
    assert!(span.contains("`_transmissive`"), "the kind this proof drops must be listed");
    let mutilated = span.replace("`_transmissive`", "");
    assert!(
        !(false ^ mutilated.contains("`_transmissive`")),
        "a kind removed from the anchored span must trip the guard"
    );
}

/// CDB-presence gate: a `.mat` path against a non-Starfield archive
/// set (no CDB loaded) must NOT flip `is_pbr`. Modded `.mat` paths
/// on FO4 / FNV / Skyrim cells shouldn't accidentally route to
/// Disney BSDF.
#[test]
fn merge_skips_mat_path_when_cdb_absent() {
    let mut pool = byroredux_core::string::StringPool::new();
    let mut provider = MaterialProvider::new();
    // No CDB registered.
    assert!(!provider.has_starfield_cdb());

    let mut mesh = imported_mesh_with_material_path(&mut pool, "materials/modded.mat");
    let outcome = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false);

    // Falls through past the .mat arm; bgsm/bgem dispatch fails
    // because the path doesn't match either suffix; `Unresolved`
    // (no archive to resolve from anyway).
    assert_eq!(
        outcome,
        MergeOutcome::Unresolved,
        "no CDB + no archives → no merge work"
    );
    assert!(!outcome.resolved());
    assert!(
        !mesh.material.is_pbr,
        ".mat path without CDB must NOT flip is_pbr"
    );
}

/// SF3-02 / #1831 — a `.mat` path with no CDB loaded gets the
/// CDB-specific diagnostic, naming the actual degradation instead of
/// the generic "unsupported format" message.
#[test]
fn unresolved_material_warning_names_missing_cdb_for_mat_path() {
    let msg = unresolved_material_warning("materials/modded.mat", false);
    assert!(
        msg.contains("no CDB is loaded/parsed"),
        "expected the CDB-specific diagnostic, got: {msg}"
    );
    assert!(msg.contains("--materials-ba2"));
}

/// A `.mat` path is only reachable in this arm when the CDB IS present
/// but nonetheless useless here (defence in depth) — must fall back to
/// the generic message rather than falsely blaming a present CDB.
#[test]
fn unresolved_material_warning_falls_back_when_cdb_present() {
    let msg = unresolved_material_warning("materials/modded.mat", true);
    assert!(
        msg.contains("unsupported format"),
        "expected the generic diagnostic when a CDB is loaded, got: {msg}"
    );
}

/// A non-`.mat` unrecognised extension always gets the generic message,
/// regardless of CDB state — the CDB-specific wording is `.mat`-only.
#[test]
fn unresolved_material_warning_generic_for_non_mat_path() {
    let msg = unresolved_material_warning("materials/weird.xyz", false);
    assert!(msg.contains("unsupported format"));
    assert!(!msg.contains("CDB"));
}

/// #2705 / #3054 — `sf_cdb_cache()` is the process-lifetime cache that lets
/// `discover_starfield_cdbs` skip the ~105 MB zlib inflate on the second and
/// later provider rebuild for the same (archive source, CDB path) pair, while
/// retaining only the tiny header probe result. Exercises the cache primitive directly,
/// in the same spirit as this file's other `register_probed` tests
/// tests that bypass `Archive` entirely (the `bsa` crate has no synthetic
/// in-memory BA2 fixture builder to drive `discover_starfield_cdbs`'s own
/// `archive.list_files()` / `archive.extract()` calls end-to-end).
#[test]
fn sf_cdb_cache_returns_the_same_probe_and_stays_bounded() {
    let key = "sf_cdb_cache_test_key_2705_unique_marker".to_string();
    let other_key = "sf_cdb_cache_test_key_2705_never_inserted".to_string();
    assert!(
        crate::asset_provider::material::probe_starfield_cdb(&minimal_cdb_bytes(), "test")
            .is_some(),
        "minimal CDB must probe as valid"
    );

    sf_cdb_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();

    assert!(
        sf_cdb_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
            .is_none(),
        "fresh key must miss before any insert"
    );

    sf_cdb_cache_insert(key.clone(), true);

    let cached = sf_cdb_cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&key)
        .copied();
    assert_eq!(cached, Some(true));

    assert!(
        sf_cdb_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&other_key)
            .is_none(),
        "a different (archive, path) key must still miss"
    );

    for i in 0..(SF_CDB_CACHE_MAX_ENTRIES + 8) {
        sf_cdb_cache_insert(format!("{key}-{i}"), true);
    }
    let cache = sf_cdb_cache().lock().unwrap_or_else(|e| e.into_inner());
    assert!(cache.len() <= SF_CDB_CACHE_MAX_ENTRIES);
}

/// A Starfield `.bgsm` reference has no external payload; with a CDB loaded it
/// must enter the Starfield capability arm and preserve PBR routing.
#[test]
fn mat_arm_does_not_steal_bgsm_dispatch() {
    let mut pool = byroredux_core::string::StringPool::new();
    let mut provider = MaterialProvider::new();
    register_probed(&mut provider, &minimal_cdb_bytes());

    let mut mesh =
        imported_mesh_with_material_path(&mut pool, "materials/setdressing/metallocker01.bgsm");
    let _ = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false);

    // Starfield NIFs use `.bgsm` names without shipping BGSM payloads. The
    // CDB capability gate routes them through Disney PBR instead of silently
    // falling into an unresolved external-file arm.
    assert!(mesh.material.is_pbr);
}

#[test]
fn starfield_bgem_named_reference_gets_pbr_fallback() {
    let mut pool = byroredux_core::string::StringPool::new();
    let mut provider = MaterialProvider::new();
    register_probed(&mut provider, &minimal_cdb_bytes());
    let mut mesh = imported_mesh_with_material_path(&mut pool, "materials/common/glowwhite.bgem");
    let outcome = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false);
    assert_eq!(outcome, MergeOutcome::PresenceOnly);
    assert!(mesh.material.is_pbr);
}

/// #3230 (SF-2026-08-20-D9-01) regression — the core case: a `.bgsm` that
/// **does** resolve, on a session with a Starfield CDB registered.
///
/// Pre-fix the `.mat` arm's early return sat above every resolver in
/// `merge_external_material` and fired on `path.ends_with(".bgsm")` for any
/// provider with a CDB, so this material's authored texture roles, PBR
/// scalars and `from_bgsm` translation were all discarded in favour of the
/// presence-only `is_pbr = true` flip. The gate is a **provider** capability,
/// not a per-path one, so nothing narrowed it by which archive the mesh came
/// from — a mixed session was enough.
///
/// The two assertions that matter are `merged()` (not `PresenceOnly`) and a
/// forwarded texture role: together they prove the resolver actually ran.
#[test]
fn registered_cdb_does_not_shadow_a_resolvable_bgsm() {
    use byroredux_bgsm::{template::ResolvedMaterial, BgsmFile};

    let mut pool = byroredux_core::string::StringPool::new();
    let path = "materials/setdressing/realpayload.bgsm";
    let mut provider = MaterialProvider::new();
    // A Starfield session: CDB registered, capability gate live.
    register_probed(&mut provider, &minimal_cdb_bytes());
    assert!(provider.has_starfield_cdb());
    // ...but this particular path has a genuine sidecar behind it.
    provider.insert_bgsm_for_test(
        path,
        ResolvedMaterial {
            file: BgsmFile {
                diffuse_texture: "textures/real/diffuse.dds".into(),
                normal_texture: "textures/real/normal.dds".into(),
                ..Default::default()
            },
            parent: None,
        },
    );

    let mut mesh = imported_mesh_with_material_path(&mut pool, path);
    let outcome = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false);

    assert!(
        outcome.merged(),
        "#3230: a resolvable BGSM must reach the BGSM arm even with a CDB \
         registered — got {outcome:?}"
    );
    assert!(
        mesh.material.from_bgsm,
        "#3230: the BGSM spec-glossiness translation must run; the CDB flip \
         deliberately leaves from_bgsm false, so this pins which arm executed"
    );
    let diffuse = mesh
        .material
        .textures
        .base_color
        .and_then(|s| pool.resolve(s).map(|t| t.to_string()));
    assert_eq!(
        diffuse.as_deref(),
        Some("textures/real/diffuse.dds"),
        "#3230: authored texture roles must be forwarded, not discarded"
    );
}

/// The other half of #3230: with a CDB registered, a `.bgsm` that resolves to
/// **nothing** must still land on the CDB-gated PBR fallback rather than
/// returning `Unresolved`.
///
/// This is what keeps #3053's benefit intact, and it is the dominant vanilla
/// case — a census of all 129 vanilla + Creation Starfield archives found 0
/// loose `.bgsm` and 0 loose `.bgem`, so essentially every shipped `.bgsm`
/// name misses. Measured separately, the fallback is also the *right*
/// destination and not merely a safe one: the CDB key's extension column is
/// the constant `"mat"`, so `.bgsm`/`.bgem`-named paths do resolve to real
/// CDB materials (17 of 57 sampled) — see
/// `docs/audits/SF_CDB_PHASE2_SPIKE_2026-08-29.md` §1.
#[test]
fn unresolvable_bgsm_still_falls_back_to_cdb_pbr() {
    let mut pool = byroredux_core::string::StringPool::new();
    let mut provider = MaterialProvider::new();
    register_probed(&mut provider, &minimal_cdb_bytes());

    let mut mesh =
        imported_mesh_with_material_path(&mut pool, "materials/setdressing/nopayload.bgsm");
    let outcome = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| false);

    assert_eq!(
        outcome,
        MergeOutcome::PresenceOnly,
        "#3053's benefit must survive #3230's fix: a missing sidecar still \
         routes through the CDB gate"
    );
    assert!(mesh.material.is_pbr);
    assert!(
        !mesh.material.from_bgsm,
        "the fallback must not claim BGSM provenance it never parsed"
    );
}

/// #5284 — the CDB resolve tail lives in ONE place. Four sites used to
/// hand-copy `lookup_cdb_material` → `apply_cdb_material` →
/// outcome-from-`touched` → miss-`apply_cdb_pbr_fallback`, and the BGSM and
/// BGEM copies skipped `trace_merge_outcome` — the exact drift shape the
/// audit flagged (a future CDB-arm change would land four times, or three).
/// Pin: exactly one production call each of `lookup_cdb_material` and
/// `apply_cdb_pbr_fallback` in merge.rs — the ones inside
/// `resolve_through_cdb`. merge.rs interleaves test modules, so the scan
/// strips them (#5650's lesson).
#[test]
fn the_cdb_resolve_tail_has_one_home() {
    let merge_src = byroredux_core::source_scan::strip_test_modules(include_str!(
        "../material/merge.rs"
    ));
    for needle in ["lookup_cdb_material(", "apply_cdb_pbr_fallback(material"] {
        let needle = format!("{}{}", needle.split('(').next().unwrap_or(needle), {
            // rebuild the full needle verbatim without a self-match literal
            if needle.ends_with('(') { "(" } else { "(material" }
        });
        let count = merge_src.matches(&needle).count();
        assert_eq!(
            count, 1,
            "merge.rs production carries {count} copies of `{needle}` — the CDB \
             resolve tail must live only in resolve_through_cdb (#5284)"
        );
    }
}
