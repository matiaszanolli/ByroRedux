//! What the two hair censuses of PRD `hair-shading` share: archive loading, the §3.1 signals,
//! the material files and the hair records.

// Each census includes this module and reads its own part of it.
#![allow(dead_code)]

use byroredux_bsa::{Ba2Archive, BsaArchive};
use byroredux_nif::blocks::NiObject;
use byroredux_nif::blocks::properties::{NiAlphaProperty, NiMaterialProperty};
use byroredux_nif::blocks::shader::{
    BSLightingShaderProperty, BSShaderPPLightingProperty, ShaderTypeData,
};
use byroredux_nif::scene::NifScene;
use byroredux_nif::shader_flags::{fo3nv_f1, fo4_slsf1, fo4_slsf2, skyrim_slsf2};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use byroredux_plugin::esm::reader::{EsmReader, FormIdRemap, GlobalSlot};
use std::path::Path;

/// `SkyrimShaderPropertyFlags1` bit 18, `Hair_Soft_Lighting` (nif.xml). The engine defines no
/// constant for it (PRD §3.1 S3).
const SKYRIM_HAIR_SOFT_LIGHTING: u32 = 1 << 18;
/// nif.xml `BSShaderType` `SHADER_SKIN`.
const FO3NV_SHADER_SKIN: u32 = 14;
const FIRST_FO4_BSVER: u32 = 130;
const FIRST_FO76_BSVER: u32 = 152;

pub enum Archive {
    Bsa(BsaArchive),
    Ba2(Ba2Archive),
}

impl Archive {
    pub fn open(path: &str) -> anyhow::Result<Self> {
        let ba2 = Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("ba2"));
        Ok(if ba2 {
            Self::Ba2(Ba2Archive::open(path)?)
        } else {
            Self::Bsa(BsaArchive::open(path)?)
        })
    }

    pub fn list_files(&self) -> Vec<&str> {
        match self {
            Self::Bsa(a) => a.list_files(),
            Self::Ba2(a) => a.list_files(),
        }
    }

    pub fn extract(&self, path: &str) -> Option<Vec<u8>> {
        match self {
            Self::Bsa(a) => a.extract(path).ok(),
            Self::Ba2(a) => a.extract(path).ok(),
        }
    }
}

/// Lower-case, backslash-separated, starting at `root\`.
pub fn rooted(path: &str, root: &str) -> String {
    let path = path.to_ascii_lowercase().replace('/', "\\");
    let prefix = format!("{root}\\");
    match path.find(&prefix) {
        Some(at) => path[at..].to_string(),
        None => format!("{prefix}{path}"),
    }
}

#[derive(Default)]
pub struct Shape {
    pub signals: BTreeSet<&'static str>,
    pub sss: bool,
    pub test: bool,
    pub blend: bool,
    /// The alpha-test reference (0-255) of the `NiAlphaProperty` that enables the test.
    pub threshold: Option<u8>,
    /// The `.bgsm` / `.bgem` the shader names, and whether the census could read it.
    pub material: Option<(String, bool)>,
}

pub struct Materials {
    /// Searched in order.
    pub archives: Vec<Archive>,
    /// Per material path; `None` when it is absent or unreadable.
    cache: HashMap<String, Option<MaterialFacts>>,
    pub missing: usize,
}

/// What the censuses read from one `.bgsm`.
#[derive(Clone)]
pub struct MaterialFacts {
    /// Versions of 2 and below have no `flow_texture` field.
    pub version: u32,
    pub hair: bool,
    /// `skin_tint` or `facegen` (HAIR-CLS-010).
    pub skin: bool,
    pub diffuse: String,
    pub flow: String,
    pub smoothness: f32,
    pub specular_mult: f32,
}

impl Materials {
    pub fn new(archives: Vec<Archive>) -> Self {
        Self {
            archives,
            cache: HashMap::new(),
            missing: 0,
        }
    }

    pub fn facts(&mut self, name: &str) -> Option<MaterialFacts> {
        if self.archives.is_empty() {
            return None;
        }
        let archives = &self.archives;
        let path = rooted(name, "materials");
        let missing = &mut self.missing;
        let cached = self.cache.entry(path.clone()).or_insert_with(|| {
            let parsed = archives
                .iter()
                .find_map(|archive| archive.extract(&path))
                .and_then(|bytes| byroredux_bgsm::parse_bgsm(&bytes).ok());
            if parsed.is_none() {
                *missing += 1;
            }
            parsed.map(|m| MaterialFacts {
                version: m.base.version,
                hair: m.hair,
                skin: m.skin_tint || m.facegen,
                diffuse: m.diffuse_texture,
                flow: m.flow_texture,
                smoothness: m.smoothness,
                specular_mult: m.specular_mult,
            })
        });
        cached.clone()
    }
}

/// Read the §3.1 signals off one property block of a shape.
fn read_property(block: &dyn NiObject, bsver: u32, materials: &mut Materials, shape: &mut Shape) {
    if let Some(alpha) = block.as_any().downcast_ref::<NiAlphaProperty>() {
        shape.blend |= alpha.flags & 0x0001 != 0;
        shape.test |= alpha.flags & 0x0200 != 0;
        if alpha.flags & 0x0200 != 0 {
            shape.threshold = Some(alpha.threshold);
        }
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
        let facts = materials.facts(name);
        shape.material = Some((lower, facts.is_some()));
        if let Some(facts) = facts {
            if facts.hair {
                shape.signals.insert("S5");
            }
            shape.sss |= facts.skin;
        }
    }
}

/// The shapes of a scene with their name and signals.
pub fn shapes(scene: &NifScene, materials: &mut Materials) -> Vec<(String, Shape)> {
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

/// PRD §5.1 as of revision 7, for one shape of one model.
#[allow(dead_code)] // the signal census tallies signals without classing
pub fn classed(shape: &Shape, bsver: u32, model: &str, records: &Records) -> bool {
    let has = |signal: &str| shape.signals.contains(signal);
    // HAIR-CLS-011: a material file that was read overrules S1 and S11.
    let material_read = shape.material.as_ref().is_some_and(|(_, read)| *read);
    if has("S5") || has("S6") || has("S9") || has("S12") {
        return true;
    }
    if (has("S1") || has("S11")) && !material_read {
        return true;
    }
    // HAIR-CLS-005: Fallout 4 only.
    (FIRST_FO4_BSVER..FIRST_FO76_BSVER).contains(&bsver)
        && (records.extra_models.contains(model)
            || records
                .models
                .get(model)
                .is_some_and(|r| r == "HDPT:3" || r == "HDPT:4"))
}

#[derive(Default)]
pub struct Records {
    /// Model paths a hair record names, rooted at `meshes\`.
    pub models: HashMap<String, String>,
    /// `PNAM` of every head part, by lower-cased editor id. A part that a hair or beard part
    /// lists in `HNAM` reads `<own>of<parent>`.
    pub parts: HashMap<String, String>,
    /// Models of the parts a hair or beard part lists in `HNAM`.
    pub extra_models: BTreeSet<String>,
    /// Each NPC's own head parts, by `(plugin file name, FormID & 0xFFFFFF)`: the editor ids of its
    /// `PNAM` parts and of the parts they list in `HNAM`, lower-cased (HAIR-CLS-013).
    pub npc_parts: HashMap<(String, u32), BTreeSet<String>>,
}

pub fn read_records(masters: &[String]) -> anyhow::Result<Records> {
    let mut models = HashMap::new();
    let mut parts = HashMap::new();
    let mut extra_models = BTreeSet::new();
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
                if !extra.model_path.is_empty() {
                    extra_models.insert(rooted(&extra.model_path, "meshes"));
                }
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
    Ok(Records {
        models,
        parts,
        extra_models,
        npc_parts: read_npc_parts(masters)?,
    })
}

/// Every NPC's own head parts across the whole load order (HAIR-CLS-013). The masters are parsed again
/// with a FormID remap, so a DLC NPC's `PNAM` can name a part of Fallout4.esm.
fn read_npc_parts(masters: &[String]) -> anyhow::Result<HashMap<(String, u32), BTreeSet<String>>> {
    let file = |m: &String| {
        Path::new(m)
            .file_name()
            .map(|n| n.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    };
    let order: Vec<String> = masters.iter().map(file).collect();
    let mut indexes = Vec::new();
    for (at, master) in masters.iter().enumerate() {
        let data = std::fs::read(master)?;
        let header = EsmReader::new(&data).read_file_header()?;
        let slot = |at: usize| GlobalSlot::Regular(at.min(0xFF) as u8);
        let remap = FormIdRemap {
            plugin_slot: slot(at),
            master_slots: header
                .master_files
                .iter()
                .map(|m| slot(order.iter().position(|o| o.eq_ignore_ascii_case(m)).unwrap_or(0xFF)))
                .collect(),
            scheme: Default::default(),
        };
        let index = byroredux_plugin::esm::records::parse_esm_with_load_order(&data, Some(remap))
            .map_err(|e| anyhow::anyhow!(e))?;
        indexes.push((order[at].clone(), index));
    }
    let parts: HashMap<u32, (&str, &[u32])> = indexes
        .iter()
        .flat_map(|(_, i)| i.head_parts.iter())
        .map(|(id, p)| (*id, (p.editor_id.as_str(), p.extra_parts.as_slice())))
        .collect();
    let mut out = HashMap::new();
    for (plugin, index) in &indexes {
        for npc in index.npcs.values() {
            let mut names = BTreeSet::new();
            let mut queue = npc.face_morphs.as_ref().map_or_else(Vec::new, |f| f.head_parts.clone());
            while let Some(id) = queue.pop() {
                if let Some((editor_id, extras)) = parts.get(&id)
                    && names.insert(editor_id.to_ascii_lowercase())
                {
                    queue.extend(*extras);
                }
            }
            out.insert((plugin.clone(), npc.form_id & 0x00FF_FFFF), names);
        }
    }
    Ok(out)
}
