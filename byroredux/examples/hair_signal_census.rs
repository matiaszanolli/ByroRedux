//! Which hair signals each game's meshes author: the census behind PRD `hair-shading` (§3.1,
//! §9 Phase 0, acceptance A2, #7774).
//!
//! One row per shape that carries a signal, belongs to a model a hair record names, or has
//! hair in its model path or shape name. **The name population is only the census
//! denominator.** It is never a signal (HAIR-CLS-006); it exists so that hair authored with no
//! signal can be counted.
//!
//! | Column | Meaning |
//! |---|---|
//! | `signals` | PRD §3.1 rows read from the shape's own blocks: S1, S3, S4, S5, S6, S9, S11, S12 |
//! | `record` | `HDPT:<PNAM>` (3 hair, 4 facial hair, 6 eyebrows) or `HAIR`, when a record names the model |
//! | `sss` | The shape also carries a skin or eye signal of PRD `subsurface-scattering` §3.2 (HAIR-CLS-010) |
//! | `hair_name` / `facegen` | The denominator match; whether the model is a pre-baked head |
//! | `material` / `material_read` | The material file the shader names, and whether it parsed |
//! | `part_by_name` | `PNAM` of the head part whose editor id equals the shape name (`0of3` = a `HNAM` extra of a hair part), to test whether that link exists |
//! | `own_part` | FaceGen heads only (HAIR-CLS-013): `own` = the shape name is an editor id in the NPC's own part list (`PNAM` parts and their `HNAM` extras), `other` = it names a part but not one of this NPC's, `none` = it names no part, `no_npc` / `no_list` = the head's NPC or its part list was not found |
//! | `texture` | Base-colour path of the imported shape, for reading rows by hand. Never a signal |
//! | `class` | What the engine's own classification makes of the imported shape (`ImportedMaterial::hair_class`) |
//! | `test` / `blend` / `ref` | `NiAlphaProperty` bits as authored, before the importer's own rules, and the test's reference value (`-` with no test; a `.bgsm` alpha is not read) |
//! | `zwrite` / `vcol` | From the imported shape of the same name: depth write, and vertex colour (`white`, `rgb`, `alpha`) |
//!
//! ```text
//! cargo run --release -p byroredux --example hair_signal_census -- \
//!     [--esm <Master.esm>]... [--materials <archive>]... <meshes.bsa|.ba2>...
//! ```
//!
//! Rows go to stdout as TSV; counts go to stderr.
//!
//! The `engine:` counts are acceptance A2: every imported mesh of every archive is classified,
//! so a mesh classed with no S1 or S6 of its own, or an S1 or S6 shape left unclassed, is
//! listed whether or not it made a row.

mod hair_census;

use byroredux_core::ecs::components::hair::HairClass;
use byroredux_core::string::StringPool;
use byroredux_nif::corpus::is_nif_entry;
use byroredux_nif::import::{ImportedMesh, import_nif};
use hair_census::{Archive, Materials, Records, read_records, rooted, shapes};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The census denominator. "chair" contains "hair", so it is removed first.
fn names_hair(text: &str) -> bool {
    let text = text.to_ascii_lowercase().replace("chair", "");
    ["hair", "beard", "eyebrow", "brows"]
        .iter()
        .any(|word| text.contains(word))
}

fn vertex_colour(mesh: &ImportedMesh) -> &'static str {
    let near_one = |v: f32| v > 0.995;
    if mesh.colors.iter().any(|c| !near_one(c[3])) {
        "alpha"
    } else if mesh
        .colors
        .iter()
        .any(|c| !c[..3].iter().all(|v| near_one(*v)))
    {
        "rgb"
    } else {
        "white"
    }
}

/// HAIR-CLS-013: whether a FaceGen head's shape names one of its own NPC's head parts.
fn own_part(records: &Records, model: &str, stem: &str, part: &str) -> &'static str {
    if !model.contains("facegen") {
        return "-";
    }
    // `...\facegeom\<plugin>\<8 hex digits>.nif`
    let mut tail = model.rsplit('\\');
    let id = tail
        .next()
        .and_then(|f| u32::from_str_radix(f.trim_end_matches(".nif"), 16).ok());
    let plugin = tail.next().unwrap_or_default();
    let Some(id) = id else { return "no_npc" };
    match records.npc_parts.get(&(plugin.to_string(), id & 0x00FF_FFFF)) {
        None => "no_npc",
        Some(names) if names.is_empty() => "no_list",
        Some(names) if names.contains(stem) => "own",
        Some(_) if part != "-" => "other",
        Some(_) => "none",
    }
}

/// The engine's classification of one imported mesh. The census reads the material file
/// itself, so it supplies the `bHair` the engine's merge would have recorded.
fn engine_class(mesh: &ImportedMesh, raw: Option<&hair_census::Shape>, pool: &StringPool) -> HairClass {
    let mut material = mesh.material.clone();
    if let Some(shape) = raw
        && shape.material.as_ref().is_some_and(|(path, read)| *read && path.ends_with(".bgsm"))
    {
        material.material_file_hair = Some(shape.signals.contains("S5"));
    }
    let base_color = material.textures.base_color.and_then(|key| pool.resolve(key));
    material.hair_class(base_color)
}

fn class_label(class: HairClass) -> String {
    match class {
        HairClass::Surface => "surface".into(),
        HairClass::Fibre(signal) => format!("fibre ({})", signal.label()),
        HairClass::Withheld(signal, why) => {
            format!("withheld ({}: {})", signal.label(), why.label())
        }
    }
}

fn main() -> anyhow::Result<()> {
    let mut masters = Vec::new();
    let mut material_archives = Vec::new();
    let mut meshes = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--esm" => masters.push(args.next().expect("--esm needs a path")),
            "--materials" => material_archives.push(Archive::open(
                &args.next().expect("--materials needs a path"),
            )?),
            _ => meshes.push(arg),
        }
    }
    assert!(
        !meshes.is_empty(),
        "usage: hair_signal_census [--esm <Master.esm>]... [--materials <ba2>] <meshes archive>..."
    );

    let records = read_records(&masters)?;
    let mut materials = Materials::new(material_archives);
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut found_models = BTreeSet::new();
    let (mut parsed, mut unreadable, mut hair_blocks) = (0usize, 0usize, 0usize);

    println!(
        "archive\tmodel\tshape\tsignals\trecord\tsss\thair_name\tfacegen\ttest\tblend\tref\tzwrite\tvcol\tmaterial\tmaterial_read\tpart_by_name\town_part\ttexture\tclass"
    );
    for path in &meshes {
        let archive = Archive::open(path)?;
        let archive_name = Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        for entry in archive.list_files() {
            if !is_nif_entry(entry) {
                continue;
            }
            let Some(scene) = archive
                .extract(entry)
                .and_then(|bytes| byroredux_nif::parse_nif(&bytes).ok())
            else {
                unreadable += 1;
                continue;
            };
            parsed += 1;
            let model = rooted(entry, "meshes");
            let record = records.models.get(&model);
            if record.is_some() {
                found_models.insert(model.clone());
            }
            hair_blocks += scene
                .blocks
                .iter()
                .filter(|b| b.block_type_name() == "HairShaderProperty")
                .count();
            let facegen = model.contains("facegen");
            let model_names_hair = names_hair(&model);
            let found = shapes(&scene, &mut materials);
            let mut pool = StringPool::new();
            let imported = import_nif(&scene, &mut pool);
            // A2: classify everything the engine would import, candidate or not.
            for mesh in &imported {
                let name = mesh.name.as_deref().unwrap_or("");
                let raw = found.iter().find(|(n, _)| n == name).map(|(_, s)| s);
                let signalled =
                    raw.is_some_and(|s| s.signals.contains("S1") || s.signals.contains("S6"));
                let class = engine_class(mesh, raw, &pool);
                if class != HairClass::Surface || signalled {
                    *counts
                        .entry(format!(
                            "engine: {}, own S1/S6 {}",
                            class_label(class),
                            u8::from(signalled)
                        ))
                        .or_default() += 1;
                    if class == HairClass::Surface || !signalled {
                        eprintln!("# engine mismatch: {model} :: {name} -> {}", class_label(class));
                    }
                }
            }
            if record.is_none()
                && found
                    .iter()
                    .all(|(name, s)| s.signals.is_empty() && !names_hair(name) && !model_names_hair)
            {
                continue;
            }
            for (name, shape) in found {
                // S3 and S4 alone also appear on surfaces that are not hair, so they are
                // reported but do not make a shape a signal carrier.
                let classed = ["S1", "S5", "S6", "S9", "S11", "S12"]
                    .iter()
                    .any(|s| shape.signals.contains(s));
                let hair_name = model_names_hair || names_hair(&name);
                if !classed && record.is_none() && !hair_name {
                    continue;
                }
                let mesh = imported
                    .iter()
                    .find(|m| m.name.as_deref() == Some(name.as_str()));
                let zwrite = mesh.map_or("?", |m| if m.material.z_write { "1" } else { "0" });
                let vcol = mesh.map_or("?", vertex_colour);
                let signals = if shape.signals.is_empty() {
                    "-".to_string()
                } else {
                    shape.signals.iter().copied().collect::<Vec<_>>().join("+")
                };
                let record = record.map_or("-", String::as_str);
                let (material, material_read) = shape
                    .material
                    .as_ref()
                    .map_or(("-", false), |(path, read)| (path.as_str(), *read));
                // Imported names carry a `:n` suffix on some games.
                let stem = name.split(':').next().unwrap_or("").to_ascii_lowercase();
                let part = records.parts.get(&stem).map_or("-", String::as_str);
                let own_part = own_part(&records, &model, &stem, part);
                let texture = mesh
                    .and_then(|m| m.material.textures.base_color)
                    .and_then(|key| pool.resolve(key))
                    .unwrap_or("-");
                let class = mesh.map_or_else(
                    || "?".to_string(),
                    |m| class_label(engine_class(m, Some(&shape), &pool)),
                );
                println!(
                    "{archive_name}\t{model}\t{name}\t{signals}\t{record}\t{}\t{}\t{}\t{}\t{}\t{}\t{zwrite}\t{vcol}\t{material}\t{}\t{part}\t{own_part}\t{texture}\t{class}",
                    u8::from(shape.sss),
                    u8::from(hair_name),
                    u8::from(facegen),
                    u8::from(shape.test),
                    u8::from(shape.blend),
                    shape.threshold.map_or("-".into(), |t| t.to_string()),
                    u8::from(material_read),
                );
                *counts
                    .entry(format!(
                        "signals {signals}, record {record}, hair_name {}",
                        u8::from(hair_name)
                    ))
                    .or_default() += 1;
                if classed {
                    *counts
                        .entry(format!(
                            "classed: test {} blend {} zwrite {zwrite} vcol {vcol}",
                            u8::from(shape.test),
                            u8::from(shape.blend)
                        ))
                        .or_default() += 1;
                    if shape.sss {
                        *counts.entry("classed and subsurface".into()).or_default() += 1;
                    }
                }
            }
        }
    }

    eprintln!(
        "# parsed {parsed}, unreadable {unreadable}, materials missing {}, HairShaderProperty blocks {hair_blocks}",
        materials.missing
    );
    eprintln!(
        "# record models: {} named, {} found in the archives given",
        records.models.len(),
        found_models.len()
    );
    for (key, count) in counts {
        eprintln!("{count}\t{key}");
    }
    Ok(())
}
