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
//! | `texture` | Base-colour path of the imported shape, for reading rows by hand. Never a signal |
//! | `test` / `blend` | `NiAlphaProperty` bits as authored, before the importer's own rules |
//! | `zwrite` / `vcol` | From the imported shape of the same name: depth write, and vertex colour (`white`, `rgb`, `alpha`) |
//!
//! ```text
//! cargo run --release -p byroredux --example hair_signal_census -- \
//!     [--esm <Master.esm>]... [--materials <archive>]... <meshes.bsa|.ba2>...
//! ```
//!
//! Rows go to stdout as TSV; counts go to stderr.

use byroredux_bsa::{Ba2Archive, BsaArchive};
use byroredux_core::string::StringPool;
use byroredux_nif::blocks::NiObject;
use byroredux_nif::blocks::properties::{NiAlphaProperty, NiMaterialProperty};
use byroredux_nif::blocks::shader::{
    BSLightingShaderProperty, BSShaderPPLightingProperty, ShaderTypeData,
};
use byroredux_nif::corpus::is_nif_entry;
use byroredux_nif::import::{ImportedMesh, import_nif};
use byroredux_nif::scene::NifScene;
use byroredux_nif::shader_flags::{fo3nv_f1, fo4_slsf1, fo4_slsf2, skyrim_slsf2};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;

/// `SkyrimShaderPropertyFlags1` bit 18, `Hair_Soft_Lighting` (nif.xml). The engine defines no
/// constant for it (PRD §3.1 S3).
const SKYRIM_HAIR_SOFT_LIGHTING: u32 = 1 << 18;
/// nif.xml `BSShaderType` `SHADER_SKIN`.
const FO3NV_SHADER_SKIN: u32 = 14;
const FIRST_FO4_BSVER: u32 = 130;
const FIRST_FO76_BSVER: u32 = 152;

enum Archive {
    Bsa(BsaArchive),
    Ba2(Ba2Archive),
}

impl Archive {
    fn open(path: &str) -> anyhow::Result<Self> {
        let ba2 = Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ba2"));
        Ok(if ba2 {
            Self::Ba2(Ba2Archive::open(path)?)
        } else {
            Self::Bsa(BsaArchive::open(path)?)
        })
    }

    fn list_files(&self) -> Vec<&str> {
        match self {
            Self::Bsa(a) => a.list_files(),
            Self::Ba2(a) => a.list_files(),
        }
    }

    fn extract(&self, path: &str) -> Option<Vec<u8>> {
        match self {
            Self::Bsa(a) => a.extract(path).ok(),
            Self::Ba2(a) => a.extract(path).ok(),
        }
    }
}

/// Lower-case, backslash-separated, starting at `root\`.
fn rooted(path: &str, root: &str) -> String {
    let path = path.to_ascii_lowercase().replace('/', "\\");
    let prefix = format!("{root}\\");
    match path.find(&prefix) {
        Some(at) => path[at..].to_string(),
        None => format!("{prefix}{path}"),
    }
}

/// The census denominator. "chair" contains "hair", so it is removed first.
fn names_hair(text: &str) -> bool {
    let text = text.to_ascii_lowercase().replace("chair", "");
    ["hair", "beard", "eyebrow", "brows"]
        .iter()
        .any(|word| text.contains(word))
}

#[derive(Default)]
struct Shape {
    signals: BTreeSet<&'static str>,
    sss: bool,
    test: bool,
    blend: bool,
    /// The `.bgsm` / `.bgem` the shader names, and whether the census could read it.
    material: Option<(String, bool)>,
}

struct Materials {
    /// Searched in order.
    archives: Vec<Archive>,
    /// `(hair, skin or face)` per material path; `None` when it is absent or unreadable.
    cache: HashMap<String, Option<(bool, bool)>>,
    missing: usize,
}

impl Materials {
    fn flags(&mut self, name: &str) -> Option<(bool, bool)> {
        if self.archives.is_empty() {
            return None;
        }
        let archives = &self.archives;
        let path = rooted(name, "materials");
        let missing = &mut self.missing;
        *self.cache.entry(path.clone()).or_insert_with(|| {
            let parsed = archives
                .iter()
                .find_map(|archive| archive.extract(&path))
                .and_then(|bytes| byroredux_bgsm::parse_bgsm(&bytes).ok());
            if parsed.is_none() {
                *missing += 1;
            }
            parsed.map(|m| (m.hair, m.skin_tint || m.facegen))
        })
    }
}

/// Read the §3.1 signals off one property block of a shape.
fn read_property(block: &dyn NiObject, bsver: u32, materials: &mut Materials, shape: &mut Shape) {
    if let Some(alpha) = block.as_any().downcast_ref::<NiAlphaProperty>() {
        shape.blend |= alpha.flags & 0x0001 != 0;
        shape.test |= alpha.flags & 0x0200 != 0;
        return;
    }
    if block.block_type_name() == "HairShaderProperty" {
        shape.signals.insert("S9");
        return;
    }
    if let Some(material) = block.as_any().downcast_ref::<NiMaterialProperty>() {
        let name = material.net.name.as_deref().unwrap_or("");
        // The material name selects a special shader (CS wiki, *Working With Nifs 301*,
        // § MaterialProperty: "Hair - Hair shader").
        if name.eq_ignore_ascii_case("hair") {
            shape.signals.insert("S12");
        }
        shape.sss |= name.eq_ignore_ascii_case("skin") || name.eq_ignore_ascii_case("right eye");
        return;
    }
    if let Some(pp) = block.as_any().downcast_ref::<BSShaderPPLightingProperty>() {
        if pp.shader.shader_flags_1 & fo3nv_f1::HAIR != 0 {
            shape.signals.insert("S6");
        }
        // Bit 10 is `FaceGen`, bit 17 `Eye_Environment_Mapping` (nif.xml `BSShaderFlags`).
        shape.sss |= pp.shader.shader_type == FO3NV_SHADER_SKIN
            || pp.shader.shader_flags_1 & ((1 << 10) | (1 << 17)) != 0;
        return;
    }
    let Some(lit) = block.as_any().downcast_ref::<BSLightingShaderProperty>() else {
        return;
    };
    if matches!(lit.shader_type_data, ShaderTypeData::HairTint { .. }) {
        shape.signals.insert("S1");
    }
    if matches!(
        lit.shader_type_data,
        ShaderTypeData::SkinTint { .. }
            | ShaderTypeData::Fo76SkinTint { .. }
            | ShaderTypeData::EyeEnvmap { .. }
    ) {
        shape.sss = true;
    }
    // FO76 and Starfield replaced the flag words with CRC lists.
    if bsver >= FIRST_FO76_BSVER {
        return;
    }
    if bsver >= FIRST_FO4_BSVER {
        if lit.shader_flags_1 & fo4_slsf1::HAIR != 0 {
            shape.signals.insert("S11");
        }
        if lit.shader_flags_2 & fo4_slsf2::ANISOTROPIC_LIGHTING != 0 {
            shape.signals.insert("S4");
        }
        shape.sss |= lit.shader_flags_1 & (fo4_slsf1::FACE | fo4_slsf1::SKIN_TINT) != 0;
    } else {
        // Face Tint carries no payload variant of its own.
        shape.sss |= lit.shader_type == 4;
        if lit.shader_flags_1 & SKYRIM_HAIR_SOFT_LIGHTING != 0 {
            shape.signals.insert("S3");
        }
        if lit.shader_flags_2 & skyrim_slsf2::ANISOTROPIC_LIGHTING != 0 {
            shape.signals.insert("S4");
        }
    }
    let Some(name) = lit.net.name.as_deref() else {
        return;
    };
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".bgem") {
        shape.material = Some((lower, false));
    } else if lower.ends_with(".bgsm") {
        let flags = materials.flags(name);
        shape.material = Some((lower, flags.is_some()));
        if let Some((hair, skin)) = flags {
            if hair {
                shape.signals.insert("S5");
            }
            shape.sss |= skin;
        }
    }
}

/// The shapes of a scene with their name and signals.
fn shapes(scene: &NifScene, materials: &mut Materials) -> Vec<(String, Shape)> {
    let mut out = Vec::new();
    for block in &scene.blocks {
        // Every renderable shape type exposes these refs; geometry data blocks do not.
        let Some(refs) = block.as_shader_refs() else {
            continue;
        };
        let legacy = block.as_av_object().map(|a| a.properties()).unwrap_or(&[]);
        let mut shape = Shape::default();
        let direct = [refs.shader_property_ref(), refs.alpha_property_ref()];
        for index in direct
            .into_iter()
            .chain(legacy.iter().copied())
            .filter_map(|r| r.index())
        {
            if let Some(property) = scene.blocks.get(index) {
                read_property(property.as_ref(), scene.bsver, materials, &mut shape);
            }
        }
        let name = block
            .as_object_net()
            .and_then(|n| n.name())
            .unwrap_or("")
            .to_string();
        out.push((name, shape));
    }
    out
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

#[derive(Default)]
struct Records {
    /// Model paths a hair record names, rooted at `meshes\`.
    models: HashMap<String, String>,
    /// `PNAM` of every head part, by lower-cased editor id. A part that a hair or beard part
    /// lists in `HNAM` reads `<own>of<parent>`.
    parts: HashMap<String, String>,
}

fn read_records(masters: &[String]) -> anyhow::Result<Records> {
    let mut models = HashMap::new();
    let mut parts = HashMap::new();
    for master in masters {
        let index = byroredux_plugin::esm::parse_esm(&std::fs::read(master)?)
            .map_err(|e| anyhow::anyhow!(e))?;
        let mut types: BTreeMap<String, usize> = BTreeMap::new();
        for part in index.head_parts.values() {
            let Some(kind) = part.part_type else { continue };
            *types.entry(format!("HDPT:{kind}")).or_default() += 1;
            parts
                .entry(part.editor_id.to_ascii_lowercase())
                .or_insert_with(|| kind.to_string());
            if matches!(kind, 3 | 4 | 6) && !part.model_path.is_empty() {
                models.insert(rooted(&part.model_path, "meshes"), format!("HDPT:{kind}"));
            }
        }
        for parent in index.head_parts.values() {
            let Some(kind @ (3 | 4)) = parent.part_type else {
                continue;
            };
            for extra in parent
                .extra_parts
                .iter()
                .filter_map(|id| index.head_parts.get(id))
            {
                let own = extra.part_type.map_or("?".to_string(), |t| t.to_string());
                parts.insert(
                    extra.editor_id.to_ascii_lowercase(),
                    format!("{own}of{kind}"),
                );
            }
        }
        for hair in index.hair.values() {
            *types.entry("HAIR".into()).or_default() += 1;
            if !hair.model_path.is_empty() {
                let model = rooted(&hair.model_path, "meshes");
                eprintln!(
                    "# HAIR flags 0x{:02x} {} {model}",
                    hair.flags, hair.editor_id
                );
                models.insert(model, "HAIR".into());
            }
        }
        eprintln!("# {master}: {:?} records {types:?}", index.game);
    }
    Ok(Records { models, parts })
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
    let mut materials = Materials {
        archives: material_archives,
        cache: HashMap::new(),
        missing: 0,
    };
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut found_models = BTreeSet::new();
    let (mut parsed, mut unreadable, mut hair_blocks) = (0usize, 0usize, 0usize);

    println!(
        "archive\tmodel\tshape\tsignals\trecord\tsss\thair_name\tfacegen\ttest\tblend\tzwrite\tvcol\tmaterial\tmaterial_read\tpart_by_name\ttexture"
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
            if record.is_none()
                && found
                    .iter()
                    .all(|(name, s)| s.signals.is_empty() && !names_hair(name) && !model_names_hair)
            {
                continue;
            }
            let mut pool = StringPool::new();
            let imported = import_nif(&scene, &mut pool);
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
                let texture = mesh
                    .and_then(|m| m.material.textures.base_color)
                    .and_then(|key| pool.resolve(key))
                    .unwrap_or("-");
                println!(
                    "{archive_name}\t{model}\t{name}\t{signals}\t{record}\t{}\t{}\t{}\t{}\t{}\t{zwrite}\t{vcol}\t{material}\t{}\t{part}\t{texture}",
                    u8::from(shape.sss),
                    u8::from(hair_name),
                    u8::from(facegen),
                    u8::from(shape.test),
                    u8::from(shape.blend),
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
