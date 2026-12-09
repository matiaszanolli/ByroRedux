//! REFR model import — parse & cache NIF / SpeedTree scenes for a placed
//! reference, plus the flame-attach-offset probe. Split out of the original
//! `cell_loader/references.rs` (#1877).

//! Per-cell reference loading: walk PlacedRefs, expand PKIN/SCOL
//! containers, parse NIFs/SPTs through the registry cache, and dispatch
//! to `spawn_placed_instances` for actual entity creation.
//!
//! The bulk of cell load time lives here — parsing NIFs (cache miss
//! path), expanding container placements, resolving base records,
//! and committing the per-cell NifImportRegistry deltas.

use byroredux_core::ecs::BillboardMode;
use std::sync::Arc;

use crate::asset_provider::MaterialProvider;

use crate::cell_loader::nif_import_registry::CachedNifImport;
use byroredux_plugin::esm::reader::GameKind;

use super::attach::{
    attach_points_component, child_attach_connections_component,
};

/// Whether `game` places a REFR by *replacing* its model's root-node local
/// transform with the placement, rather than composing the two.
///
/// Established empirically on FNV `GSProspectorSaloonInterior`: the
/// Goodsprings kit pieces `NVGSRmCorInExSmR02`, `NVGSRmEnd2Way`,
/// `NVGSRmEnd3Way` and `NVGSRmWallExSm` carry a 90° root rotation, and only
/// with it discarded do their walls line up with the rest of the room (the
/// `LLSignBathrooms` doorway, the bathroom exits, a closed hallway end).
/// Composed, they put walls across the hallway and open its end onto the
/// void. FO3 shares the engine and the NIF format (`GameKind::Fallout3NV`);
/// verified on `MuseumTech01NEW` (`NeoRmWallWindow01` fits the kit grid,
/// signs/flags/extinguisher mounts stand upright).
///
/// Fallout 4: on `ArcjetSystems01` every `HitDoorSm01` (28) and every judged
/// `HitDoorSmBroken01` (4) — 90° roots, the latter with an inverse-rotated
/// child — stands across its identity-root doorway wall when composed and in
/// it when the root is replaced. FO4's `_oc.nif` precombines carry no root
/// transform, so they are unaffected.
///
/// Skyrim: on `WhiterunBanneredMare` the kitchen's `WRIntFloorDirt*` pieces
/// carry rotated roots. Composed, they leave parts of the sunken floor with no
/// surface (a camera-coverage prediction reproduces 93.8% of the engine's
/// surface-less pixels); with the root replaced, none are left in that view.
///
/// Other games stay composing until each is verified the same way.
pub(crate) fn placement_replaces_model_root(game: GameKind) -> bool {
    matches!(
        game,
        GameKind::Fallout3NV | GameKind::Fallout4 | GameKind::Skyrim
    )
}

/// Apply [`placement_replaces_model_root`] to a freshly parsed REFR model,
/// before any importer walks it. Both cache-fill paths (this module and the
/// streaming worker) call it, so every placement of a model sees one scene.
pub(crate) fn prepare_placed_model_scene(
    scene: &mut byroredux_nif::scene::NifScene,
    replace_model_root: bool,
    label: &str,
) {
    if !replace_model_root {
        return;
    }
    if let Some(discarded) = scene.clear_root_transform() {
        let t = discarded.translation;
        log::debug!(
            "NIF '{}': root transform replaced by the placement \
             (discarded T=({:.1}, {:.1}, {:.1}) s={:.3} R={:?})",
            label,
            t.x,
            t.y,
            t.z,
            discarded.scale,
            discarded.rotation.rows,
        );
    }
}

/// Parse + import a NIF scene once. Returns `None` on parse failure
/// or when the scene has zero useful geometry. All per-block parse
/// warnings and the truncation message (if any) are emitted exactly
/// once per unique NIF at this step — subsequent placements read
/// from the cache without re-parsing. See runtime-spam incident from
/// the `AnvilHeinrichOakenHallsHouse` trace.
/// Public re-export of `parse_and_import_nif` for the precombined-mesh
/// loader (#1188). `pub(super)` so only sibling modules in
/// `cell_loader` can reach it.
pub(crate) fn parse_and_import_nif_pub(
    nif_data: &[u8],
    label: &str,
    mat_provider: Option<&mut MaterialProvider>,
    pool: &mut byroredux_core::string::StringPool,
    mesh_resolver: Option<&dyn byroredux_nif::import::MeshResolver>,
    // #4636 — texture-existence probe for the merge's dead-path repair.
    texture_exists: &dyn Fn(&str) -> bool,
    replace_model_root: bool,
) -> Option<Arc<CachedNifImport>> {
    parse_and_import_nif(
        nif_data,
        label,
        mat_provider,
        pool,
        mesh_resolver,
        texture_exists,
        replace_model_root,
    )
}

pub(super) fn parse_and_import_nif(
    nif_data: &[u8],
    label: &str,
    mat_provider: Option<&mut MaterialProvider>,
    pool: &mut byroredux_core::string::StringPool,
    mesh_resolver: Option<&dyn byroredux_nif::import::MeshResolver>,
    // #4636 — texture-existence probe for the merge's dead-path repair.
    texture_exists: &dyn Fn(&str) -> bool,
    // [`placement_replaces_model_root`] for the placing game.
    replace_model_root: bool,
) -> Option<Arc<CachedNifImport>> {
    let mut scene = match byroredux_nif::parse_nif(nif_data) {
        Ok(s) => {
            log::debug!("Parsed NIF '{}': {} blocks", label, s.len());
            crate::parsed_nif_cache::note_scene_health(label, &s);
            s
        }
        Err(e) => {
            log::warn!("Failed to parse NIF '{}': {}", label, e);
            return None;
        }
    };
    prepare_placed_model_scene(&mut scene, replace_model_root, label);

    // #3036 — BSXFlags bit 5 is file-level metadata saying editor-marker
    // children are present; it does not classify the whole NIF as a marker.
    // FNV stool01.nif is the canonical counterexample: bit 5 coexists with
    // real geometry and collision. Marker children are culled individually
    // by the NIF walker, leaving a pure marker import empty naturally.
    // Skyrim+ also reuses this bit for MultiBound metadata, reinforcing that
    // no game era may use it as a whole-file rejection gate.
    let bsx = byroredux_nif::import::extract_bsx_flags(&scene);
    // Root-node NiAVObject.flags — surfaced for the placement-root
    // SceneFlags row. See #1235 / LC-D1-NEW-01.
    let root_flags = byroredux_nif::import::extract_root_flags(&scene);

    let (mut meshes, collisions) =
        byroredux_nif::import::import_nif_with_collision_and_resolver(&scene, pool, mesh_resolver);
    // FO4+ external material resolution (#493). Walk once at cache-fill
    // time so every REFR sharing this NIF sees the merged texture paths.
    // NIF fields take precedence; only empty slots are filled from the
    // resolved BGSM/BGEM chain. #4290 keeps the pre-merge snapshot so a
    // REFR material swap can merge its target onto the NIF-authored state.
    let pre_merge_materials = match mat_provider {
        Some(provider) => {
            super::super::nif_import_registry::merge_external_materials(
                &mut meshes,
                provider,
                pool,
                texture_exists,
            )
        }
        None => Vec::new(),
    };
    let lights = byroredux_nif::import::import_nif_lights(&scene);
    let particle_emitters = byroredux_nif::import::import_nif_particle_emitters(&scene);
    // The standalone controllers only. The NIF's `NiControllerSequence`s
    // (#3602) ride `SceneSatellites::object_sequences`, and spawn plays the
    // first on a player of its own (#6253).
    let embedded_clip = byroredux_nif::anim::import_embedded_animations(&scene);
    // The clip is registered once per unique NIF in `partial.rs` /
    // `load_references` and bound to each placement by `spawn.rs`'s #544
    // `AnimationPlayer` insert, whose `root_entity` is the placement root.
    // (The note that used to sit here — "cell-load path doesn't yet attach a
    // per-placement subtree root, captured for a follow-up wiring pass" —
    // predates #544 / #2221 / #3345, which built exactly that.)
    if let Some(ref clip) = embedded_clip {
        log::debug!(
            "NIF '{}' has {} embedded controllers ({} float + {} color + {} bool) \
             — captured on cache; cell-loader spawn wiring is a follow-up",
            label,
            clip.float_channels.len() + clip.color_channels.len() + clip.bool_channels.len(),
            clip.float_channels.len(),
            clip.color_channels.len(),
            clip.bool_channels.len(),
        );
    }
    // #1215 / D2 FIND-1 — surface zero-contribution imports loudly. A
    // NIF that parses cleanly but yields no meshes / collisions / lights /
    // emitters / clips is almost always either a CSG-deferred precombined
    // `_oc.nif` (Shared variant, geometry in companion `.csg` blob —
    // #1188) or a malformed scene. Pre-#1215 these were silently
    // returned as empty `CachedNifImport` entries and the operator
    // hit a "props in a void" symptom downstream with no log clue.
    // The fix is observability-only — cache invariants unchanged.
    let satellites =
        super::super::nif_import_registry::scene_satellites(&scene, &meshes, &collisions);
    if meshes.is_empty()
        && collisions.is_empty()
        && lights.is_empty()
        && particle_emitters.is_empty()
        && embedded_clip.is_none()
        && satellites.object_sequences.is_empty()
    {
        log::warn!(
            "NIF '{}' imported with zero meshes / collisions / lights / \
             emitters / clips — likely CSG-deferred (`_oc.nif` Shared \
             variant, #1188) or pure marker scene",
            label,
        );
    }
    let mut cached = CachedNifImport::from_scene(
        meshes,
        collisions,
        lights,
        particle_emitters,
        embedded_clip,
        bsx,
        root_flags,
        satellites,
        pre_merge_materials,
    );
    // #985 / #1594 — materialize the FO4+ weapon-mod attach graph. The flat
    // import drops the node array, so pull the `BSConnectPoint` blocks
    // straight off the parsed scene (the transforms are already Y-up — the
    // extractor converts) and intern them into the ECS components here,
    // where the StringPool lives. The spawn site stamps them onto the
    // placement root. `None` for the dominant non-modular case. (The
    // streaming partial deliberately keeps these `None` — see
    // `CachedNifImport::from_scene`.)
    cached.attach_points = byroredux_nif::import::extract_attach_points(&scene)
        .map(|pts| attach_points_component(&pts, pool));
    cached.child_attach_connections = byroredux_nif::import::extract_child_attach_connections(&scene)
        .map(|c| child_attach_connections_component(&c, pool));
    Some(Arc::new(cached))
}

/// Resolve a `TREE.ICON` value to a path that actually exists in the loaded
/// archives (#3528).
///
/// `probe` answers "does this texture exist", normally
/// `TextureProvider::has_texture` — a `contains` check against the archive
/// file tables, no extraction or decompression. Pure over that closure so the
/// ordering is unit-testable without a BSA on disk.
///
/// The paths and their order are
/// [`byroredux_spt::textures::icon_candidates`]. The ICON is tried **verbatim
/// first**: an authored path (mod content, or any future vanilla record that
/// carries one) is authoritative and must not be second-guessed by a directory
/// this function invented. Only a bare name that does not already resolve
/// falls through to [`byroredux_spt::textures::ICON_DIRS`].
///
/// ## Why those folders, in that order
///
/// #3528 — **every vanilla `TREE.ICON` is a bare filename with no directory
/// component**, so the engine's only path normalisation
/// (`normalize_texture_path`, which prepends `textures\`) produced
/// `textures\<Name>.dds` — a path that exists in no shipped archive. The
/// placeholder billboard's one visible surface therefore always fell through
/// to the magenta checker, on 100 % of vanilla SpeedTree content across all
/// three `.spt` games.
///
/// The order is measured, not assumed. A census over `FalloutNV.esm`,
/// `Fallout3.esm` and `Oblivion.esm` (3 + 9 + 81 = 93 unique ICON values, 0
/// containing a path separator) resolved each filename against every texture
/// archive of its game:
///
/// | Directory | ICONs found there |
/// |---|---:|
/// | `textures\trees\leaves\` | **93 / 93** |
/// | `textures\trees\billboards\` | 10 / 93 |
///
/// `leaves\` covers the corpus completely and `billboards\` is a strict
/// subset that is never the sole location — which is what settles the
/// ordering question the finding deliberately left open. `billboards\` stays
/// in the chain as a second probe rather than being dropped, since it costs
/// one `contains` call on the miss path and covers mod content that ships
/// only the billboard variant.
///
/// Deliberately scoped to the SpeedTree route. `normalize_texture_path` is
/// shared by every texture consumer in the engine, and `trees\` prefixing is
/// a `TREE.ICON` rule, not a general one — pushing it down there would apply
/// it to every bare-filename texture field in the tree.
pub(super) fn resolve_tree_icon_path<'a>(
    icon: &'a str,
    probe: impl Fn(&str) -> bool,
) -> std::borrow::Cow<'a, str> {
    use std::borrow::Cow;
    let mut candidates = byroredux_spt::textures::icon_candidates(icon);
    match candidates.iter().position(|path| probe(path)) {
        Some(0) => return Cow::Borrowed(icon),
        Some(found) => return Cow::Owned(candidates.swap_remove(found)),
        None => {}
    }
    // An ICON that already names a directory was tried only as authored: the
    // miss is reported against what the record actually said.
    if icon.contains('\\') || icon.contains('/') {
        log::warn!(
            "TREE.ICON '{icon}' names a directory but does not resolve in any \
             loaded texture archive — the SpeedTree placeholder will render \
             with the missing-texture checker (#3528)"
        );
    } else {
        log::warn!(
            "TREE.ICON '{icon}' resolves in no loaded texture archive, verbatim or \
             under {:?} — the SpeedTree placeholder will render with the \
             missing-texture checker (#3528)",
            byroredux_spt::textures::ICON_DIRS,
        );
    }
    Cow::Borrowed(icon)
}

/// Archive directories a `.spt` SpeedTree binary resolves against, in
/// probe order.
///
/// #3735 — SpeedTree binaries live **outside** the `meshes\` root. Measured
/// by folder/file-record walk: `Oblivion - Meshes.bsa` (v103) holds 113
/// `.spt` under `trees\`, and `Fallout - Meshes.bsa` (v104, shared by FO3
/// and FNV) holds 10, also under `trees\`. Not `meshes\trees\` — `trees\`
/// is itself a top-level folder in all three games.
///
/// The engine's one generic normaliser (`normalize_mesh_path`) models the
/// `meshes\` root, which is right for every other consumer and wrong for
/// this one, so the probe list lives here rather than being pushed down
/// into the shared path.
const SPT_CANDIDATE_DIRS: [&str; 1] = ["trees\\"];

/// Resolve a TREE record's `.spt` `MODL` value to a key the mesh archives
/// actually hold (#3735).
///
/// `probe` answers "does this mesh exist" — normally
/// `TextureProvider::has_mesh`, a `contains` check against the archive file
/// tables with no extraction or decompression. Pure over that closure so
/// the probe order is unit-testable without a BSA on disk.
///
/// Every vanilla `.spt` MODL is a leading-separator bare filename —
/// `\Dbush16.spt`, `\WhiteOak01.spt`, `\Pine01.spt` — 154 of 154 across
/// Oblivion (142), FO3 (9) and FNV (3), with zero exceptions. The generic
/// composition (`"meshes\" + "\WhiteOak01.spt"`) produced
/// `meshes\\whiteoak01.spt`, which no archive holds, so `extract_mesh`
/// returned `None`, the `is_spt` dispatch was never entered, and the REFR
/// was dropped with a debug-level "SPT not found in BSA". **0 of 154
/// vanilla TREE records resolved**, which is why no SpeedTree billboard has
/// ever rendered from a cell load.
///
/// Order: the authored value verbatim first (mod content that names a real
/// archive path is authoritative and must not be second-guessed), then the
/// `meshes\`-rooted form the generic composer builds, then the bare name
/// under each of [`SPT_CANDIDATE_DIRS`]. On a total miss the
/// `meshes\`-rooted form is returned so the existing not-found diagnostic
/// still reports a meaningful key.
///
/// Deliberately `.spt`-scoped, mirroring what #3528 did for `TREE.ICON`:
/// `normalize_mesh_path` is shared by every mesh consumer in the engine and
/// `trees\` prefixing is a SpeedTree rule, not a general one.
pub(super) fn resolve_spt_model_path(model_path: &str, probe: impl Fn(&str) -> bool) -> String {
    let meshes_rooted = |path: &str| crate::asset_provider::normalize_mesh_path(path).into_owned();

    if probe(model_path) {
        return model_path.to_owned();
    }
    let rooted = meshes_rooted(model_path);
    if probe(&rooted) {
        return rooted;
    }
    // Vanilla shape: a leading separator and no directory component.
    let bare = model_path.trim_start_matches(['\\', '/']);
    if !bare.contains('\\') && !bare.contains('/') {
        for dir in SPT_CANDIDATE_DIRS {
            let candidate = format!("{dir}{bare}");
            if probe(&candidate) {
                return candidate;
            }
        }
    }
    log::warn!(
        "TREE MODL '{model_path}' resolves in no loaded mesh source, verbatim, \
         under `meshes\\`, or under {SPT_CANDIDATE_DIRS:?} — the SpeedTree \
         placeholder will not spawn (#3735)"
    );
    rooted
}

#[test]
fn loose_tree_and_placement_lod_reach_the_mesh_lookup() {
    use crate::asset_provider::{build_texture_provider, is_loose_asset_path, tests::write_ba2};
    use crate::cell_loader::placement_lod::placement_lod_cell_path;

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("mod");
    let tree_path = r"trees\oak.spt";
    let lod_path = r"distantlod\tamriel_-34_-10.lod";
    let archive = tmp.path().join("base.ba2");
    write_ba2(&archive, &[(tree_path, b"archived oak", false), (lod_path, b"archived LOD", false)]);
    for (relative, bytes) in [("Trees/Oak.SPT", b"loose oak"), ("DistantLOD/Tamriel_-34_-10.LOD", b"loose LOD")] {
        assert!(is_loose_asset_path(relative));
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }
    let provider = build_texture_provider(&[
        "--bsa".into(), archive.display().to_string(),
        "--loose-root".into(), root.display().to_string(),
    ]);
    let tree = resolve_spt_model_path(r"\oak.spt", |path| provider.has_mesh_exact(path));
    let lod = placement_lod_cell_path("Tamriel", "Tamriel", -34, -10, |path| provider.has_mesh_exact(path)).unwrap();
    assert_eq!(tree, tree_path);
    assert_eq!(lod, lod_path);
    assert_eq!(provider.extract_mesh_exact(&tree).as_deref(), Some(b"loose oak".as_slice()));
    assert_eq!(provider.extract_mesh_exact(&lod).as_deref(), Some(b"loose LOD".as_slice()));
}

/// Read a `.spt`, for both load routes (cells and the loose `--tree` path).
///
/// Never fails. A walk that stops short is warned about by tag and offset and
/// keeps what it read (TREE-DEC-010); a file without the magic header is
/// warned about and reads as empty. The placeholder is built from the TREE
/// record either way, so a bad definition never removes its placement
/// (#3078).
pub(crate) fn read_spt(spt_data: &[u8], label: &str) -> byroredux_spt::SptScene {
    match byroredux_spt::parse_spt(spt_data) {
        Ok(scene) => {
            // #1820 / SPT-NEW-01 — logged sanity check, not a dispatch
            // input: the placeholder importer is variant-agnostic. The log
            // leaves a corpus trail for per-game work that needs to tell
            // Oblivion bodies from FO3/FNV ones.
            log::debug!(
                "Parsed SPT '{label}': {} entries, variant={}",
                scene.entries.len(),
                byroredux_spt::detect_variant(spt_data).tag(),
            );
            if let Some(stop) = scene.stop {
                log::warn!(
                    "SPT '{label}' could not be read through: {stop}. The {} entries before it \
                     were read; the tree draws its placeholder",
                    scene.entries.len(),
                );
            }
            scene
        }
        Err(e) => {
            log::warn!("Failed to parse SPT '{label}': {e}");
            byroredux_spt::SptScene::default()
        }
    }
}

/// Parse a SpeedTree `.spt` byte slice and convert it to the same
/// [`CachedNifImport`] shape every other model goes through. Lets the
/// cache + spawn paths consume `.spt` REFRs without a parallel
/// dispatch tree.
///
/// Today (Phase 1.4 + 1.5) the SPT importer ships the **placeholder
/// fallback** — a single yaw-billboard quad textured with the tree's
/// whole-plant billboard image, else the leaf sheet (`TreeRecord` ICON,
/// then `.spt` tag 4003). `.spt` carries no baked geometry to decode
/// (#3808, `crates/spt/docs/format-notes.md` 2026-09-07): it is a
/// procedural tree definition. Real branch / leaf meshes would come from one
/// of `docs/engine/exal-trees.md` §3's re-scoped directions (generate them
/// from the parameters, or source tree geometry outside `.spt`), and
/// `byroredux_spt::import_spt_scene` can start producing them without any
/// signature change here.
///
/// Parse failures degrade to the placeholder (with a warning) so a malformed
/// `.spt` never removes its REFR from the world; the cache still prevents
/// subsequent placements from re-attempting the doomed parse.
pub(super) fn parse_and_import_spt(
    spt_data: &[u8],
    label: &str,
    tree_record: Option<&byroredux_plugin::esm::records::TreeRecord>,
    pool: &mut byroredux_core::string::StringPool,
    tex_provider: Option<&crate::asset_provider::TextureProvider>,
) -> Option<Arc<CachedNifImport>> {
    let scene = read_spt(spt_data, label);

    // Build SptImportParams from the matching TREE record. Every
    // field defaults gracefully when the record is absent — a `.spt`
    // referenced from a stub TREE (or from non-TREE content) still
    // gets a generic-sized placeholder.
    // #3528 — the ICON is a bare filename on 100 % of vanilla TREE records,
    // so it has to be resolved against the archives before it can be the
    // billboard's texture. Without a provider (the loose-`.spt` route and the
    // unit tests) there is nothing to probe against, so the value passes
    // through as authored.
    let resolved_leaf_texture = tree_record
        .map(|t| t.leaf_texture.as_str())
        .filter(|s| !s.is_empty())
        .map(|icon| match tex_provider {
            Some(provider) => resolve_tree_icon_path(icon, |p| provider.has_texture(p)),
            None => std::borrow::Cow::Borrowed(icon),
        });
    let leaf_texture_override = resolved_leaf_texture.as_deref();

    // The tree's own distant billboard,
    // `textures\trees\billboards\<stem>.dds`, pictures the whole plant;
    // `ICON` is a sheet of detached leaves or twigs, which on the quad drew
    // trees with no trunk. Use the image whenever the archives hold it (every
    // vanilla `.spt` TREE has one); `ICON` covers the rest.
    let billboard_texture = tex_provider.and_then(|provider| {
        crate::cell_loader::tree_lod_legacy::billboard_texture_path(label)
            .filter(|path| provider.has_texture(path))
    });

    let bounds = tree_record.and_then(|t| t.bounds).map(|b| {
        let min = [b.min[0] as f32, b.min[1] as f32, b.min[2] as f32];
        let max = [b.max[0] as f32, b.max[1] as f32, b.max[2] as f32];
        (min, max)
    });

    // `TreeData` names CNAM's fields (TREE-DEC-009), and none is a sway
    // response or stiffness: its two speeds turn leaf cards. The placeholder
    // has no leaf cards, so its response stays a neutral constant. Do not
    // derive one from CNAM (#3190); tree wind is TREE PRD Phase 5.
    let wind = Some((1.0, 0.0));

    let form_id = tree_record.map(|t| t.form_id);

    // #1001 / #1002 / #3740 — every TREE size source is surfaced. For a
    // leaf-sheet quad `compute_billboard_size` picks OBND, then BNAM, then
    // MODB; with the whole-plant image BNAM also sets the shape. Measured
    // corpus: FO3/FNV ship OBND on 100 % of TREE records, so OBND sizes
    // them. Oblivion ships no OBND but carries BNAM *and* MODB on 100 % of
    // `.spt`-bearing records, so BNAM, which outranks MODB, sizes every
    // vanilla Cyrodiil tree. MODB (vanilla range 157–3621 game units) is
    // reached by no vanilla record in any game and stays for mod content.
    let bound_radius = tree_record.map(|t| t.bound_radius).filter(|r| *r > 0.0);

    // #1002 — BNAM (billboard width × height, present on all three games)
    // ranks BELOW OBND: corpus inspection (2026-05-13) showed it clamps
    // tall trees against their physical OBND extent (e.g. `WhiteOak01`
    // BNAM 768×768 vs OBND 802×1567), so OBND wins wherever it exists.
    let billboard_size = tree_record.and_then(|t| t.billboard_size);

    let params = byroredux_spt::SptImportParams {
        leaf_texture_override,
        billboard_texture: billboard_texture.as_deref(),
        bounds,
        wind,
        form_id,
        bound_radius,
        billboard_size,
    };

    let imported = byroredux_spt::import_spt_scene(&scene, &params, pool);
    Some(spt_cached_import(
        imported,
        wind,
        // The placeholder's alpha test keeps it from getting a stand-in
        // collider (`render_geometry_can_collide`).
        Default::default(),
        false,
    ))
}

/// The [`CachedNifImport`] of an imported `.spt` scene, the placeholder or a
/// generated variant: no collisions, lights, particles or animation clips.
/// `.spt` has no `NiAVObject` root, no BSXFlags and no sibling material
/// sidecar, so those stay empty.
///
/// A tree-trunk collider comes with generated branch geometry's own phase
/// (TREE-COL-003, `exal-trees.md` §3's re-scoping note), never from here.
pub(super) fn spt_cached_import(
    imported: byroredux_nif::import::ImportedScene,
    wind: Option<(f32, f32)>,
    collision_authoring: byroredux_nif::import::collision::CollisionAuthoringSummary,
    generated_tree: bool,
) -> Arc<CachedNifImport> {
    // The placeholder mesh carries the billboard mode on the renderable
    // entity; the placement root remains a plain transform anchor (#3076).
    let placement_root_billboard = imported
        .nodes
        .first()
        .and_then(|n| n.billboard_mode)
        .map(BillboardMode::from_nif);

    Arc::new(CachedNifImport {
        meshes: imported.meshes,
        beam_volumes: Default::default(),
        synthesized_collision: Default::default(),
        geometry_dedup: Vec::new(),
        collisions: Vec::new(),
        collision_authoring,
        lights: Vec::new(),
        particle_emitters: Vec::new(),
        embedded_clip: None,
        graph_sequences: Vec::new(),
        object_sequences: Vec::new(),
        placement_root_billboard,
        speedtree_wind: wind,
        // SpeedTree `.spt` files carry no BSXFlags — they're a
        // separate format outside the NIF block hierarchy. #1214.
        bsx_flags: 0,
        generated_tree,
        behavior_graph_file: None,
        graph_nodes: None,
        cell_skin: None,
        phantom_bounds: None,
        // SpeedTree `.spt` has no NiAVObject root, so no NiAVObject.flags to
        // propagate. #1235 / LC-D1-NEW-01.
        root_flags: 0,
        // No `AttachLight` node, no BSConnectPoint blocks (#1594), no
        // furniture markers (M41.5 Phase B).
        attach_light_offset: None,
        projectile_offset: None,
        attach_points: None,
        child_attach_connections: None,
        furniture: None,
        // No external material sidecar is merged into a `.spt` import.
        pre_merge_materials: Vec::new(),
    })
}
