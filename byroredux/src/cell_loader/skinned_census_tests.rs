//! The census of cell-placed skinned content (`docs/prd/cell-skinned-statics.md`, CSS-CEN-001…005):
//! every model with a skin instance that a game's masters place through a cell, with the eight
//! columns of that PRD's §9 Phase 0. Results are checked in as `docs/engine/cell-skinned-census.md`.
//! Ignored: needs each game's install.
//!
//! `cargo test --release -p byroredux --bin byroredux cell_loader::skinned_census_tests -- --ignored --nocapture`

use super::graph_nodes;
use super::nif_import_registry::scene_satellites;
use super::skinned_placement::{clip_drives, driven_node_names, node_named, CellSkin};
use super::references::{placement_replaces_model_root, prepare_placed_model_scene};
use super::refr::{expand_pkin_placements, expand_scol_placements_if, scol_cm_path};
use crate::asset_provider::TextureProvider;
use byroredux_core::animation::{AnimationClipRegistry, CycleType, NamedSequences};
use byroredux_core::ecs::components::skinned_mesh::MAX_BONES_PER_MESH;
use byroredux_core::ecs::{GlobalTransform, SkinnedMesh, Transform, World};
use byroredux_core::math::{Mat4, Quat, Vec3};
use byroredux_core::string::StringPool;
use byroredux_nif::blocks::collision::{BhkCollisionObject, BhkNPCollisionObject};
use byroredux_nif::import::{ImportedCollision, ImportedMesh, ImportedNode};
use byroredux_nif::scene::NifScene;
use byroredux_plugin::esm::{cell::CellData, reader::GameKind, test_paths};
use byroredux_plugin::record::RecordType;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

const SKIN_BLOCKS: [&[u8]; 3] = [b"NiSkinInstance", b"BSDismemberSkinInstance", b"BSSkin::Instance"];

/// One placed model, before it is known to be skinned.
#[derive(Default)]
struct Placed {
    base_types: BTreeSet<String>,
    placements: usize,
    /// The first cell that places it, for the reference-cell pick (CSS-CEN-005).
    cell: String,
}

/// One census row: a skinned model.
struct Row {
    model: String,
    placed: Placed,
    /// Every §9 rule the model matches, in rule order. Empty = undriven.
    drivers: Vec<&'static str>,
    /// What the physics rule matched: `cloth` (`BSClothExtraData`), `body` (a Havok body on a bone node).
    physics: Vec<&'static str>,
    bones: usize,
    node_tree: &'static str,
    spawn_play: &'static str,
    /// `None` when a bone has no node, so the rest pose cannot be computed.
    rest_vs_bind: Option<f32>,
    /// What the cell spawn does with the model; `None` for a class it does not bind.
    sweep: Option<Sweep>,
}

/// One in-scope model through the spawn's own decision, nodes and binding (CSS-G-002).
enum Sweep {
    /// Bound, with the largest distance between a vertex skinned off the spawned node entities and
    /// the same vertex placed rigidly (CSS-REST-001), and the model's channels whose target has no
    /// entity. None of those is a bone or a bone's ancestor (CSS-ANIM-001).
    Bound(f32, usize),
    Fallback(String),
}

/// The mesh's vertices placed rigidly, as the flat spawn draws them.
fn rigid_positions(mesh: &ImportedMesh) -> impl Iterator<Item = Vec3> + '_ {
    let rigid = Mat4::from_scale_rotation_translation(
        Vec3::splat(mesh.scale),
        Quat::from_array(mesh.rotation),
        Vec3::from_array(mesh.translation),
    );
    mesh.positions.iter().map(move |position| rigid.transform_point3(Vec3::from_array(*position)))
}

/// Each vertex skinned through `palette`, in vertex order; `None` for an unweighted one. The outer
/// `None` means a weighted bone has no matrix.
fn skinned_positions(mesh: &ImportedMesh, palette: &[Option<Mat4>]) -> Option<Vec<Option<Vec3>>> {
    let skin = mesh.skin.as_ref()?;
    mesh.positions
        .iter()
        .zip(&skin.vertex_bone_indices)
        .zip(&skin.vertex_bone_weights)
        .map(|((position, indices), weights)| {
            let position = Vec3::from_array(*position);
            let (mut skinned, mut total) = (Vec3::ZERO, 0.0_f32);
            for (&bone, &weight) in indices.iter().zip(weights).filter(|(_, weight)| **weight > 0.0) {
                let matrix = (*palette.get(bone as usize)?)?;
                skinned += matrix.transform_point3(position) * weight;
                total += weight;
            }
            Some((total > 0.0).then(|| skinned / total))
        })
        .collect()
}

/// The largest distance between a vertex skinned through `palette` and the same vertex placed rigidly.
fn worst_from_rigid(mesh: &ImportedMesh, palette: &[Option<Mat4>]) -> Option<f32> {
    let skinned = skinned_positions(mesh, palette)?;
    Some(
        skinned
            .into_iter()
            .zip(rigid_positions(mesh))
            .filter_map(|(skinned, rigid)| Some(skinned?.distance(rigid)))
            .fold(0.0, f32::max),
    )
}

/// The mesh's bone palette off the nodes' own pose.
fn node_palette(mesh: &ImportedMesh, nodes: &[ImportedNode]) -> Vec<Option<Mat4>> {
    mesh.skin
        .iter()
        .flat_map(|skin| &skin.bones)
        .map(|bone| {
            node_named(nodes, &bone.name)
                .map(|node| node_world(nodes, node) * Mat4::from_cols_array_2d(&bone.bind_inverse))
        })
        .collect()
}

/// Spawn the node tree the cache entry would carry into a scratch world and bind every skin, as
/// `spawn_placed_instances` does, minus the GPU.
fn sweep(scene: &NifScene, flat: &[ImportedMesh], collisions: &[ImportedCollision]) -> Option<Sweep> {
    let satellites = scene_satellites(scene, flat, collisions);
    match satellites.cell_skin? {
        CellSkin::Fallback(fallback) => Some(Sweep::Fallback(fallback.reason())),
        CellSkin::Bound => {
            let graph = satellites.graph_nodes.expect("a bound model keeps its tree");
            let mut world = World::new();
            world.insert_resource(StringPool::new());
            let root = world.spawn();
            let spawned = graph_nodes::spawn_nodes(&mut world, &graph, root, Vec3::ZERO, Quat::IDENTITY, 1.0);
            world.insert(root, GlobalTransform::IDENTITY);
            let map = spawned.by_name(&graph, root);
            // CSS-ANIM-001 — every channel aimed at something a skin depends on finds its entity.
            let nodes = byroredux_nif::import::import_nif_scene(scene, &mut StringPool::new()).nodes;
            let driven = driven_node_names(flat, &nodes);
            let spawned_names: HashSet<String> = map.keys().map(|name| name.to_ascii_lowercase()).collect();
            let mut unspawned_targets = BTreeSet::new();
            let clips = byroredux_nif::anim::import_kf(scene);
            for clip in clips.iter().chain(byroredux_nif::anim::import_embedded_animations(scene).iter()) {
                for target in clip.channels.keys().map(|name| name.to_ascii_lowercase()) {
                    if !spawned_names.contains(&target) {
                        assert!(!driven.contains(&target), "bone channel '{target}' has no entity");
                        unspawned_targets.insert(target);
                    }
                }
            }
            let mut worst = 0.0_f32;
            for mesh in flat {
                if mesh.skin.is_none() {
                    continue;
                }
                let entity = world.spawn();
                assert!(crate::scene::attach_nif_skin_binding(&mut world, entity, mesh, None, &map));
                // Cloned: released before `GlobalTransform` is taken (lock order).
                let binding = (*world.get::<SkinnedMesh>(entity).expect("attached")).clone();
                assert!(binding.bones.iter().all(Option::is_some), "a bound model leaves no bone unresolved");
                let mut palette = Vec::new();
                binding.compute_palette_into(&mut palette, |e| world.get::<GlobalTransform>(e).map(|g| g.to_matrix()));
                let palette: Vec<Option<Mat4>> = palette.into_iter().map(Some).collect();
                worst = worst.max(worst_from_rigid(mesh, &palette).expect("every bone has a matrix"));
            }
            Some(Sweep::Bound(worst, unspawned_targets.len()))
        }
    }
}

impl Row {
    fn class(&self) -> &'static str {
        self.drivers.first().copied().unwrap_or("undriven")
    }
}

/// Every cell of the load order: interiors, exteriors and the persistent cells, with a label.
fn all_cells(cells: &byroredux_plugin::esm::cell::EsmCellIndex) -> Vec<(String, &CellData)> {
    let mut all: Vec<(String, &CellData)> = cells.cells.iter().map(|(key, cell)| (key.clone(), cell)).collect();
    for (world, grid) in &cells.exterior_cells {
        all.extend(grid.iter().map(|((x, y), cell)| (format!("{world} {x},{y}"), cell)));
    }
    all.extend(cells.worldspace_persistent_cells.iter().map(|(world, cell)| (format!("{world} (persistent)"), cell)));
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

/// Walk every cell of the load order and count each model it places, through the same PKIN / SCOL
/// expansion the cell spawn uses. A reference listed by two cells counts once.
fn placed_models(
    index: &byroredux_plugin::esm::records::EsmIndex,
    load_order: &super::load_order::LoadOrder,
    meshes: &TextureProvider,
) -> BTreeMap<String, Placed> {
    let cells = &index.cells;
    let mut cm_missing: HashMap<u32, bool> = HashMap::new();
    let mut seen_refs: HashSet<u32> = HashSet::new();
    let mut models: BTreeMap<String, Placed> = BTreeMap::new();
    for (cell_name, cell) in all_cells(cells) {
        for placed in &cell.references {
            if placed.form_id != 0 && !seen_refs.insert(placed.form_id) {
                continue;
            }
            let base = placed.base_form_id;
            if cells.scols.contains_key(&base) {
                cm_missing
                    .entry(base)
                    .or_insert_with(|| scol_cm_path(base, cells, load_order, &|path| meshes.has_mesh(path)).is_none());
            }
            let children = expand_pkin_placements(base, Vec3::ZERO, Quat::IDENTITY, 1.0, cells).unwrap_or_else(|| {
                expand_scol_placements_if(base, Vec3::ZERO, Quat::IDENTITY, 1.0, cells, &|scol| {
                    cm_missing.get(&scol).copied().unwrap_or_else(|| {
                        scol_cm_path(scol, cells, load_order, &|path| meshes.has_mesh(path)).is_none()
                    })
                })
            });
            for (child, ..) in children {
                let Some(base) = cells.statics.get(&child) else { continue };
                // Actors spawn through the NPC path, which already binds (§9).
                if base.record_type == RecordType(*b"NPC_") || base.record_type == RecordType(*b"CREA") {
                    continue;
                }
                let path = if cells.scols.contains_key(&child) {
                    scol_cm_path(child, cells, load_order, &|path| meshes.has_mesh(path)).unwrap_or_default()
                } else {
                    base.model_path.clone()
                };
                let key = path.to_ascii_lowercase().replace('/', "\\");
                if !key.ends_with(".nif") {
                    continue;
                }
                let key = key.strip_prefix("meshes\\").map(str::to_owned).unwrap_or(key);
                let entry = models.entry(key).or_default();
                entry.base_types.insert(String::from_utf8_lossy(&base.record_type.0).into_owned());
                if entry.placements == 0 {
                    entry.cell = cell_name.clone();
                }
                entry.placements += 1;
            }
        }
    }
    models
}

fn has_skin_block(data: &[u8]) -> bool {
    SKIN_BLOCKS.iter().any(|name| data.windows(name.len()).any(|window| window == *name))
}

fn node_world(nodes: &[ImportedNode], index: usize) -> Mat4 {
    let node = &nodes[index];
    let local = Mat4::from_scale_rotation_translation(
        Vec3::splat(node.scale),
        Quat::from_array(node.rotation),
        Vec3::from_array(node.translation),
    );
    node.parent_node.map_or(local, |parent| node_world(nodes, parent) * local)
}

/// The largest distance between a vertex skinned through the node rest pose and the same vertex
/// placed rigidly. `None` when a weighted bone has no node.
fn rest_vs_bind(meshes: &[ImportedMesh], nodes: &[ImportedNode]) -> Option<f32> {
    let mut worst = 0.0_f32;
    for mesh in meshes.iter().filter(|mesh| mesh.skin.is_some()) {
        worst = worst.max(worst_from_rigid(mesh, &node_palette(mesh, nodes))?);
    }
    Some(worst)
}

/// Whether a node a skin names as a bone carries a Havok body (PRD §9, the physics class). Read off
/// the parsed blocks, not `ImportedNode::collision`: the import decodes no FO4+
/// `bhkNPCollisionObject`, so that field is `None` on a node that has one.
fn bone_carries_body(scene: &NifScene, meshes: &[ImportedMesh]) -> bool {
    let bones: HashSet<String> = meshes
        .iter()
        .filter_map(|mesh| mesh.skin.as_ref())
        .flat_map(|skin| skin.bones.iter().map(|bone| bone.name.to_ascii_lowercase()))
        .collect();
    scene
        .blocks
        .iter()
        .filter_map(|block| block.as_av_object())
        .filter(|node| node.name().is_some_and(|name| bones.contains(&name.to_ascii_lowercase())))
        .filter_map(|node| scene.blocks.get(node.collision_ref().index()?))
        .any(|object| object.as_any().is::<BhkCollisionObject>() || object.as_any().is::<BhkNPCollisionObject>())
}

/// The census row of one model's bytes, or `None` when nothing in it is skinned.
fn examine(data: &[u8], model: &str, meshes: &TextureProvider, replace_root: bool) -> Result<Option<Row>, String> {
    let mut scene = byroredux_nif::parse_nif(data).map_err(|e| e.to_string())?;
    prepare_placed_model_scene(&mut scene, replace_root, model);
    let mut pool = StringPool::new();
    let (flat, collisions) =
        byroredux_nif::import::import_nif_with_collision_and_resolver(&scene, &mut pool, Some(meshes));
    if flat.iter().all(|mesh| mesh.skin.is_none()) {
        return Ok(None);
    }
    let nodes = byroredux_nif::import::import_nif_scene(&scene, &mut pool).nodes;

    // The spawn's own rule for what drives a skin (`skinned_placement`).
    let driven_nodes = driven_node_names(&flat, &nodes);
    let drives = |clip: &byroredux_nif::anim::AnimationClip| clip_drives(clip, &driven_nodes);

    let sequences = byroredux_nif::anim::import_kf(&scene);
    let embedded = byroredux_nif::anim::import_embedded_animations(&scene);
    let mut drivers = Vec::new();
    if byroredux_nif::import::extract_behavior_graph_file(&scene).is_some() {
        drivers.push("graph");
    }
    let embedded_drives = embedded.as_ref().is_some_and(&drives);
    if embedded_drives || sequences.iter().any(&drives) {
        drivers.push("sequence");
    }
    let mut physics = Vec::new();
    if scene.blocks.iter().any(|block| block.block_type_name() == "BSClothExtraData") {
        physics.push("cloth");
    }
    if bone_carries_body(&scene, &flat) {
        physics.push("body");
    }
    if !physics.is_empty() {
        drivers.push("physics");
    }

    // The cell spawn's own rule: standalone controllers always play; of the sequences, only the idle.
    let names = NamedSequences(sequences.iter().enumerate().map(|(i, c)| (c.name.as_str().into(), i as u32)).collect());
    let spawned = names.spawn_handle(|handle| matches!(sequences[handle as usize].cycle_type, byroredux_nif::anim::CycleType::Loop));
    let spawn_play = if !drivers.contains(&"sequence") {
        "-"
    } else if embedded_drives || spawned.is_some_and(|handle| drives(&sequences[handle as usize])) {
        "spawn"
    } else {
        "play-group"
    };

    let node_tree = match graph_nodes::try_build(&scene, &flat, &collisions, &mut StringPool::new()) {
        Ok(_) => "accepted",
        Err(decline) => decline.reason(),
    };
    Ok(Some(Row {
        model: model.to_owned(),
        placed: Placed::default(),
        drivers,
        physics,
        bones: flat.iter().filter_map(|mesh| mesh.skin.as_ref()).map(|skin| skin.bones.len()).max().unwrap_or(0),
        node_tree,
        spawn_play,
        rest_vs_bind: rest_vs_bind(&flat, &nodes),
        sweep: sweep(&scene, &flat, &collisions),
    }))
}

/// Run one game's census and print its rows and totals. `plugins` is the load order, base master
/// first; a DLC that is not installed is left out and named.
fn census(game: &str, data: PathBuf, plugins: &[&str]) {
    if !data.join(plugins[0]).is_file() {
        test_paths::require_or_skip(game);
        return;
    }
    let (present, missing): (Vec<&str>, Vec<&str>) = plugins.iter().partition(|p| data.join(p).is_file());
    let paths: Vec<String> = present.iter().map(|p| data.join(p).to_string_lossy().into_owned()).collect();
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    let (index, load_order) = super::parse_record_indexes_in_load_order(&refs).expect("parse the load order");

    let mut archives: Vec<String> = std::fs::read_dir(&data)
        .expect("read the data directory")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("bsa") || e.eq_ignore_ascii_case("ba2")))
        .map(|path| path.to_string_lossy().into_owned())
        .filter(|path| {
            let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
            !["texture", "voice", "sound", "wwise", "shader"].iter().any(|skip| name.contains(skip))
        })
        .collect();
    archives.sort();
    let args: Vec<String> = archives.iter().flat_map(|a| ["--bsa".to_owned(), a.clone()]).collect();
    let meshes = crate::asset_provider::build_texture_provider(&args);

    let replace_root = placement_replaces_model_root(index.game);
    let models = placed_models(&index, &load_order, &meshes);
    let total_models = models.len();
    let (mut absent, mut unparsed) = (0usize, Vec::new());
    let mut rows: Vec<Row> = Vec::new();
    for (model, placed) in models {
        let Some(bytes) = meshes.extract_mesh(&model) else {
            absent += 1;
            continue;
        };
        if !has_skin_block(&bytes) {
            continue;
        }
        match examine(&bytes, &model, &meshes, replace_root) {
            Ok(Some(row)) => rows.push(Row { placed, ..row }),
            Ok(None) => {}
            Err(error) => unparsed.push(format!("{model}: {error}")),
        }
    }

    println!("== {game}: plugins {present:?}, not installed {missing:?}");
    println!("== {game}: {total_models} placed models, {absent} in no archive, {} unparsed, {} skinned", unparsed.len(), rows.len());
    for line in &unparsed {
        println!("UNPARSED|{game}|{line}");
    }
    for class in ["graph", "sequence", "physics", "undriven"] {
        let of_class: Vec<&Row> = rows.iter().filter(|row| row.class() == class).collect();
        let placements: usize = of_class.iter().map(|row| row.placed.placements).sum();
        println!("TOTAL|{game}|{class}|{}|{placements}", of_class.len());
    }
    for kind in ["cloth", "body"] {
        let of_kind: Vec<&Row> = rows.iter().filter(|row| row.class() == "physics" && row.physics.contains(&kind)).collect();
        let placements: usize = of_kind.iter().map(|row| row.placed.placements).sum();
        println!("PHYSICS|{game}|{kind}|{}|{placements}", of_kind.len());
    }
    for row in &rows {
        println!(
            "ROW|{game}|{}|{}|{}|{}|{}|{}{}|{}|{}|{}|{}",
            row.model,
            row.placed.base_types.iter().cloned().collect::<Vec<_>>().join(","),
            row.placed.placements,
            if row.drivers.is_empty() { "undriven".to_owned() } else { row.drivers.join("+") },
            row.physics.join("+"),
            row.bones,
            if row.bones > MAX_BONES_PER_MESH { " over" } else { "" },
            row.node_tree,
            row.spawn_play,
            row.rest_vs_bind.map_or("unresolved-bone".to_owned(), |d| format!("{d:.4}")),
            row.placed.cell,
        );
    }
    // CSS-G-002 / PRD §7.2 item 8 — every in-scope model is bound or falls back with a reason, and
    // no other model is touched. §8's bound fraction and fallbacks by reason come from these lines.
    let (mut bound, mut at_rest_checked) = (0usize, 0usize);
    // Bound models with a channel that reaches no entity, and how many such targets they have.
    let (mut with_unspawned, mut unspawned) = (0usize, 0usize);
    let mut fallbacks: BTreeMap<String, usize> = BTreeMap::new();
    for row in &rows {
        let in_scope = matches!(row.class(), "graph" | "sequence");
        assert_eq!(row.sweep.is_some(), in_scope, "{}: class {} against the spawn's decision", row.model, row.class());
        match &row.sweep {
            Some(Sweep::Bound(deviation, targets)) => {
                bound += 1;
                with_unspawned += usize::from(*targets > 0);
                unspawned += targets;
                // CSS-REST-001 — a model whose census rest matches its bind draws where it did.
                if row.rest_vs_bind.is_some_and(|census| census < 1.0e-3) {
                    at_rest_checked += 1;
                    assert!(*deviation < 1.0e-3, "{}: bound rest pose is {deviation} BU from the rigid spawn", row.model);
                }
            }
            Some(Sweep::Fallback(reason)) => {
                println!("FALLBACK|{game}|{}|{reason}", row.model);
                let kind = reason.split(' ').next().unwrap_or(reason).to_owned();
                *fallbacks.entry(kind).or_default() += 1;
            }
            None => {}
        }
    }
    let in_scope = rows.iter().filter(|row| row.sweep.is_some()).count();
    println!("SWEEP|{game}|in-scope {in_scope}|bound {bound}|rest-checked {at_rest_checked}|fallbacks {fallbacks:?}");
    println!("CHANNELS|{game}|bone channels unresolved 0|other targets unresolved {unspawned} on {with_unspawned} models");
    // CSS-CEN-005 — per in-scope class, the most-placed model, preferring one that plays from spawn
    // (CSS-ANIM-001), then one the node tree accepts, then one with no physics body besides.
    for class in ["sequence", "graph"] {
        let reference = rows.iter().filter(|row| row.class() == class).max_by_key(|row| {
            (row.spawn_play == "spawn", row.node_tree == "accepted", row.physics.is_empty(), row.placed.placements)
        });
        match reference {
            Some(row) => println!("REFERENCE|{game}|{class}|{}|{}|{}", row.model, row.placed.cell, row.spawn_play),
            None => println!("REFERENCE|{game}|{class}|none||"),
        }
    }
}

#[test]
#[ignore = "needs the Oblivion install"]
fn oblivion_census() {
    census(
        "Oblivion",
        test_paths::oblivion_data_dir(),
        &[
            "Oblivion.esm", "DLCShiveringIsles.esp", "Knights.esp", "DLCBattlehornCastle.esp", "DLCFrostcrag.esp",
            "DLCHorseArmor.esp", "DLCMehrunesRazor.esp", "DLCOrrery.esp", "DLCSpellTomes.esp", "DLCThievesDen.esp",
            "DLCVileLair.esp",
        ],
    );
}

#[test]
#[ignore = "needs the Fallout 3 install"]
fn fallout_3_census() {
    census(
        "Fallout 3",
        test_paths::fo3_data_dir(),
        &["Fallout3.esm", "Anchorage.esm", "ThePitt.esm", "BrokenSteel.esm", "PointLookout.esm", "Zeta.esm"],
    );
}

#[test]
#[ignore = "needs the Fallout: New Vegas install"]
fn fallout_new_vegas_census() {
    census(
        "Fallout New Vegas",
        test_paths::fnv_data_dir(),
        &[
            "FalloutNV.esm", "DeadMoney.esm", "HonestHearts.esm", "OldWorldBlues.esm", "LonesomeRoad.esm",
            "GunRunnersArsenal.esm", "CaravanPack.esm", "ClassicPack.esm", "MercenaryPack.esm", "TribalPack.esm",
        ],
    );
}

#[test]
#[ignore = "needs the Skyrim SE install"]
fn skyrim_se_census() {
    census(
        "Skyrim SE",
        test_paths::skyrim_se_data_dir(),
        &["Skyrim.esm", "Update.esm", "Dawnguard.esm", "HearthFires.esm", "Dragonborn.esm"],
    );
}

#[test]
#[ignore = "needs the Fallout 4 install"]
fn fallout_4_census() {
    census(
        "Fallout 4",
        test_paths::fo4_data_dir(),
        &[
            "Fallout4.esm", "DLCRobot.esm", "DLCworkshop01.esm", "DLCCoast.esm", "DLCworkshop02.esm",
            "DLCworkshop03.esm", "DLCNukaWorld.esm",
        ],
    );
}

#[test]
#[ignore = "needs the Starfield install"]
fn starfield_census() {
    census("Starfield", test_paths::starfield_data_dir(), &["Starfield.esm"]);
}

/// A Fallout 4 body on a bone node counts as physics although the import decodes none of it (#7739).
#[test]
#[ignore = "needs the Fallout 4 install"]
fn fallout_4_hanging_chain_is_physics_driven() {
    const MODEL: &str = "setdressing\\park\\chainhanging01.nif";
    let archive = test_paths::fo4_data_dir().join("Fallout4 - Meshes.ba2");
    if !archive.is_file() {
        test_paths::require_or_skip("Fallout 4");
        return;
    }
    let meshes = crate::asset_provider::build_texture_provider(&["--bsa".to_owned(), archive.to_string_lossy().into_owned()]);
    let bytes = meshes.extract_mesh(MODEL).expect("the chain");
    let replace_root = placement_replaces_model_root(GameKind::Fallout4);
    let row = examine(&bytes, MODEL, &meshes, replace_root).expect("parse").expect("skinned");
    assert_eq!((row.class(), row.physics.as_slice()), ("physics", ["body"].as_slice()));
}

/// #7740 — what the source engine draws at rest where the node pose differs from the bind pose, on
/// the Skyrim reference banner. The game waves it by moving its bone nodes, so it draws through the
/// node pose, and `Banner1_Root`'s turn is in it because no channel keys that node. That pose hangs;
/// the bind pose sticks out with no wind, and the placements carry no tilt that would undo it.
#[test]
#[ignore = "needs the Skyrim SE install"]
fn skyrim_se_red_banner_hangs_only_through_its_node_pose() {
    const MODEL: &str = "clutter\\banners\\genericbannerred01.nif";
    let data = test_paths::skyrim_se_data_dir();
    let plugin = data.join("Skyrim.esm");
    if !plugin.is_file() {
        test_paths::require_or_skip("Skyrim SE");
        return;
    }
    let args: Vec<String> = ["Skyrim - Meshes0.bsa", "Skyrim - Meshes1.bsa"]
        .iter()
        .flat_map(|name| ["--bsa".to_owned(), data.join(name).to_string_lossy().into_owned()])
        .collect();
    let meshes = crate::asset_provider::build_texture_provider(&args);
    let mut scene = byroredux_nif::parse_nif(&meshes.extract_mesh(MODEL).expect("the banner")).expect("parse");
    prepare_placed_model_scene(&mut scene, true, MODEL);
    let mut pool = StringPool::new();
    let (flat, _) = byroredux_nif::import::import_nif_with_collision_and_resolver(&scene, &mut pool, Some(&meshes));
    let clip = byroredux_nif::anim::import_kf(&scene).pop().expect("the idle sequence");
    assert_eq!(&*clip.name, "SpecialIdle");
    assert!(!clip.channels.contains_key("Banner1_Root"), "the turned root is never keyed");
    let mesh = flat.iter().find(|mesh| mesh.skin.is_some()).expect("a skinned cloth");

    // Degrees off straight down of the line from the placement origin to the cloth's lowest sixth.
    let off_vertical = |points: &[Vec3]| {
        let (low, high) = points.iter().fold((f32::MAX, f32::MIN), |(low, high), p| (low.min(p.y), high.max(p.y)));
        let tail: Vec<Vec3> = points.iter().copied().filter(|p| p.y <= low + (high - low) / 6.0).collect();
        let centre = tail.iter().copied().sum::<Vec3>() / tail.len() as f32;
        centre.x.hypot(centre.z).atan2(-centre.y).to_degrees()
    };
    let rigid: Vec<Vec3> = rigid_positions(mesh).collect();
    assert!(off_vertical(&rigid) > 20.0, "bind pose: {}", off_vertical(&rigid));

    // The rest pose, then the sequence at 30 Hz, each channel at its nearest key.
    let frames = (clip.duration * 30.0) as usize;
    for frame in std::iter::once(None).chain((0..=frames).map(|frame| Some(frame as f32 / 30.0))) {
        let mut nodes = byroredux_nif::import::import_nif_scene(&scene, &mut pool).nodes;
        if let Some(time) = frame {
            for node in &mut nodes {
                let Some(channel) = node.name.as_ref().and_then(|name| clip.channels.get(name)) else { continue };
                let near = |a: f32, b: f32| (a - time).abs().total_cmp(&(b - time).abs());
                if let Some(key) = channel.translation_keys.iter().min_by(|a, b| near(a.time, b.time)) {
                    node.translation = key.value.to_array();
                }
                if let Some(key) = channel.rotation_keys.iter().min_by(|a, b| near(a.time, b.time)) {
                    node.rotation = key.value.to_array();
                }
            }
        }
        let skinned = skinned_positions(mesh, &node_palette(mesh, &nodes)).expect("every bone has a node");
        let skinned: Vec<Vec3> = skinned.into_iter().flatten().collect();
        assert!(off_vertical(&skinned) < 10.0, "frame {frame:?}: {}", off_vertical(&skinned));
    }

    // A level designer would have had to tilt the placements by that turn to hang the bind pose.
    // `Skyrim.esm` alone: it holds most of the census's placements.
    let (index, _) = super::parse_record_indexes_in_load_order(&[plugin.to_str().expect("utf-8")]).expect("parse");
    let (mut placed, mut upright) = (0usize, 0usize);
    let mut seen = HashSet::new();
    for (_, cell) in all_cells(&index.cells) {
        for reference in &cell.references {
            let Some(base) = index.cells.statics.get(&reference.base_form_id) else { continue };
            if !base.model_path.to_ascii_lowercase().ends_with("genericbannerred01.nif") || !seen.insert(reference.form_id) {
                continue;
            }
            placed += 1;
            let level = |radians: f32| (radians.sin().abs() < 0.01) && radians.cos() > 0.0;
            upright += usize::from(level(reference.rotation[0]) && level(reference.rotation[1]));
        }
    }
    println!("{upright} of {placed} placements carry no pitch or roll");
    assert!(placed > 300 && upright * 10 > placed * 9, "{upright} of {placed}");
}

/// CSS-ANIM-001 / -002 on a game's sequence reference (census §3): the spawn's nodes, binding, clip
/// choice and players on the real file, run by the engine's animation system from time zero. A live
/// frame pair cannot replace it, because a one-shot sequence is over before a held frame is queried.
fn sequence_reference_moves(game: GameKind, data: PathBuf, archives: &[&str], model: &str) {
    if !data.join(archives[0]).is_file() {
        test_paths::require_or_skip(model);
        return;
    }
    let args: Vec<String> = archives.iter().flat_map(|a| ["--bsa".to_owned(), data.join(a).to_string_lossy().into_owned()]).collect();
    let meshes = crate::asset_provider::build_texture_provider(&args);
    let mut scene = byroredux_nif::parse_nif(&meshes.extract_mesh(model).expect(model)).expect("parse");
    prepare_placed_model_scene(&mut scene, placement_replaces_model_root(game), model);

    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.insert_resource(StringPool::new());
    world.insert_resource(crate::components::NameIndex::new());
    world.insert_resource(crate::components::SubtreeCache::new());
    world.insert_resource(AnimationClipRegistry::new());
    let (flat, collisions) = byroredux_nif::import::import_nif_with_collision_and_resolver(
        &scene,
        &mut world.resource_mut::<StringPool>(),
        Some(&meshes),
    );
    let satellites = scene_satellites(&scene, &flat, &collisions);
    assert!(matches!(satellites.cell_skin, Some(CellSkin::Bound)), "the reference binds");
    let graph = satellites.graph_nodes.expect("a bound model keeps its tree");
    let root = world.spawn();
    world.insert(root, Transform::IDENTITY);
    world.insert(root, GlobalTransform::IDENTITY);
    let spawned = graph_nodes::spawn_nodes(&mut world, &graph, root, Vec3::ZERO, Quat::IDENTITY, 1.0);
    super::skinned_placement::note_placement(&mut world, root, Some(model), Some(&CellSkin::Bound));
    let map = spawned.by_name(&graph, root);
    let mut bindings = Vec::new();
    for mesh in flat.iter().filter(|mesh| mesh.skin.is_some()) {
        let entity = world.spawn();
        assert!(crate::scene::attach_nif_skin_binding(&mut world, entity, mesh, None, &map));
        // Cloned: released before `GlobalTransform` is taken (lock order).
        bindings.push((mesh, (*world.get::<SkinnedMesh>(entity).expect("attached")).clone()));
    }

    // The spawn's choice: the standalone controllers, and the idle sequence.
    let embedded = byroredux_nif::anim::import_embedded_animations(&scene).map(|clip| {
        let clip = crate::anim_convert::convert_nif_clip(&clip, &mut world.resource_mut::<StringPool>());
        world.resource_mut::<AnimationClipRegistry>().add(clip)
    });
    let idle = super::object_sequences::named_sequences_for(&mut world, model, &satellites.object_sequences)
        .and_then(|sequences| {
            let registry = world.resource::<AnimationClipRegistry>();
            sequences.spawn_handle(|handle| registry.get(handle).is_some_and(|clip| clip.cycle_type == CycleType::Loop))
        });
    let playing: Vec<u32> = embedded.into_iter().chain(idle).collect();
    assert!(!playing.is_empty(), "plays from spawn");
    for &handle in &playing {
        let (cycle, duration) = {
            let registry = world.resource::<AnimationClipRegistry>();
            let clip = registry.get(handle).expect("registered");
            (clip.cycle_type, clip.duration)
        };
        println!("CLIP|{model}|{cycle:?}|{duration:.3} s");
        super::spawn::spawn_placement_player(&mut world, root, handle);
    }

    let mut propagate = byroredux_core::ecs::systems::make_transform_propagation_system();
    let mut pose = |world: &World, dt: f32| -> Vec<Vec3> {
        crate::systems::animation_system(world, dt);
        propagate(world, dt);
        let mut points = Vec::new();
        for (mesh, binding) in &bindings {
            let mut palette = Vec::new();
            binding.compute_palette_into(&mut palette, |e| world.get::<GlobalTransform>(e).map(|g| g.to_matrix()));
            let palette: Vec<Option<Mat4>> = palette.into_iter().map(Some).collect();
            points.extend(skinned_positions(mesh, &palette).expect("every bone has a matrix").into_iter().flatten());
        }
        points
    };
    let first = pose(&world, 0.0);
    let moved = (0..120).fold(0.0_f32, |moved, _| {
        pose(&world, 1.0 / 30.0).iter().zip(&first).map(|(now, then)| now.distance(*then)).fold(moved, f32::max)
    });
    let line = super::skinned_placement::placement_line(&world, map.values().next().copied().expect("a node"));
    println!("MOVE|{model}|largest vertex displacement {moved:.2}|{}", line.unwrap_or_default().trim());
    assert!(moved > 0.1, "{model}: no skinned vertex moved ({moved})");
}

#[test]
#[ignore = "needs the Oblivion install"]
fn oblivion_sequence_reference_moves() {
    sequence_reference_moves(
        GameKind::Oblivion,
        test_paths::oblivion_data_dir(),
        &["Oblivion - Meshes.bsa"],
        "architecture\\arena\\arenaspectatorm01.nif",
    );
}

#[test]
#[ignore = "needs the Fallout 3 install"]
fn fallout_3_sequence_reference_moves() {
    sequence_reference_moves(
        GameKind::Fallout3NV,
        test_paths::fo3_data_dir(),
        &["Zeta - Main.bsa"],
        "dlc05\\dungeons\\mz\\misc\\dlc05mztelepad01.nif",
    );
}

#[test]
#[ignore = "needs the Fallout: New Vegas install"]
fn fallout_new_vegas_sequence_reference_moves() {
    sequence_reference_moves(
        GameKind::Fallout3NV,
        test_paths::fnv_data_dir(),
        &["Fallout - Meshes.bsa"],
        "clutter\\flags\\nv_ncr_flag_s.nif",
    );
}

#[test]
#[ignore = "needs the Skyrim SE install"]
fn skyrim_se_sequence_reference_moves() {
    sequence_reference_moves(
        GameKind::Skyrim,
        test_paths::skyrim_se_data_dir(),
        &["Skyrim - Meshes0.bsa", "Skyrim - Meshes1.bsa"],
        "clutter\\banners\\genericbannerred01.nif",
    );
}

#[test]
#[ignore = "needs the Fallout 4 install"]
fn fallout_4_sequence_reference_moves() {
    sequence_reference_moves(
        GameKind::Fallout4,
        test_paths::fo4_data_dir(),
        &["Fallout4 - Meshes.ba2"],
        "setdressing\\dufflebag\\dufflebag.nif",
    );
}
