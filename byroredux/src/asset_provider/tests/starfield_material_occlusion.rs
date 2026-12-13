//! Starfield material-occlusion sources
//! (docs/prd/starfield-material-maps.md §5.1, §5.4; #7423).
//!
//! The two PRD-named source tests live with the opacity cases
//! (`starfield_material_opacity`); each also runs the half here.

use byroredux_nif::import::{ImportedMaterial, ImportedTextureSource};
use byroredux_sfmaterial::test_support::{layered_index, LayeredCase, SlotEntry};
use byroredux_sfmaterial::{SLOT_AMBIENT_OCCLUSION, SLOT_COLOR};

use super::super::*;
use super::imported_mesh_with_material_path;
use super::starfield_material_opacity::{
    loose_document, loose_materials, material_path, merge, provider_over,
};

const MAP: &str = "textures\\smm\\widget_ao.dds";
const AO: u8 = SLOT_AMBIENT_OCCLUSION;

/// What the role should hold.
#[derive(Debug, Clone, Copy)]
enum Want {
    Map,
    Constant(u8),
    Absent,
}

struct Case {
    name: &'static str,
    root_set: &'static [SlotEntry<'static>],
    layers: &'static [&'static [SlotEntry<'static>]],
    want: Want,
}

const CASES: &[Case] = &[
    Case { name: "aomap", root_set: &[], layers: &[&[(AO, Some(MAP), None)]], want: Want::Map },
    Case {
        name: "aoconstant",
        root_set: &[],
        layers: &[&[(AO, None, Some(0.25))]],
        want: Want::Constant(64),
    },
    // SMM-SRC-005 — the texture wins over the same layer's replacement.
    Case {
        name: "aoboth",
        root_set: &[],
        layers: &[&[(AO, Some(MAP), Some(0.25))]],
        want: Want::Map,
    },
    // SMM-SRC-010 — a later layer's texture is not combined with it.
    Case {
        name: "aohalves",
        root_set: &[],
        layers: &[&[(AO, None, Some(0.5))], &[(AO, Some(MAP), None)]],
        want: Want::Constant(128),
    },
    // The root-named set comes first.
    Case {
        name: "aoroot",
        root_set: &[(AO, None, Some(1.0))],
        layers: &[&[(AO, Some(MAP), None)]],
        want: Want::Constant(255),
    },
    Case {
        name: "aoabsent",
        root_set: &[],
        layers: &[&[(SLOT_COLOR, None, Some(0.5))]],
        want: Want::Absent,
    },
];

fn database_provider(source: &str) -> MaterialProvider {
    let paths: Vec<String> = CASES.iter().map(|c| material_path(c.name)).collect();
    let cases: Vec<LayeredCase> = CASES
        .iter()
        .zip(&paths)
        .map(|(c, path)| LayeredCase {
            path,
            root_set: c.root_set,
            layers: c.layers,
        })
        .collect();
    provider_over(layered_index(&cases), source)
}

fn role(material: &ImportedMaterial, pool: &byroredux_core::string::StringPool) -> Option<String> {
    material
        .textures
        .occlusion
        .and_then(|path| pool.resolve(path))
        .map(str::to_owned)
}

fn expected(case: &Case) -> Option<String> {
    match case.want {
        Want::Map => Some(MAP.to_owned()),
        Want::Constant(value) => Some(constant_texture::constant_texture_path(value)),
        Want::Absent => None,
    }
}

/// SMM-SRC-001 / SRC-003..007 / SRC-010 for occlusion.
pub(super) fn assert_database_sources() {
    let mut provider = database_provider("smm-ao-sources");
    for case in CASES {
        let (material, pool) = merge(&mut provider, case.name, None);
        assert_eq!(role(&material, &pool), expected(case), "{}", case.name);
        if material.textures.occlusion.is_some() {
            assert_eq!(
                material.texture_sources.occlusion,
                ImportedTextureSource::Mat,
                "{}",
                case.name
            );
        }
    }

    // Override (SMM-SRC-006): an authored path beats a database Map and a
    // database Constant, and keeps its own provenance.
    for name in ["aomap", "aoconstant"] {
        let mut pool = byroredux_core::string::StringPool::new();
        let mut mesh = imported_mesh_with_material_path(&mut pool, &material_path(name));
        mesh.material.textures.occlusion = Some(pool.intern("nif\\authored_ao.dds"));
        mesh.material.texture_sources.occlusion = ImportedTextureSource::NifTextureSet;
        let _ = merge_external_material(&mut mesh.material, &mut provider, &mut pool, &|_| true);
        assert_eq!(
            role(&mesh.material, &pool).as_deref(),
            Some("nif\\authored_ao.dds"),
            "{name}"
        );
        assert_eq!(
            mesh.material.texture_sources.occlusion,
            ImportedTextureSource::NifTextureSet,
            "{name}"
        );
    }

    // No later stage fills the role: the merge is its only writer.
    let boundary = crate::material_translate::production_sources();
    let later_stages = [
        ("scene/mesh_entity.rs", include_str!("../../scene/mesh_entity.rs")),
        ("render/static_meshes.rs", include_str!("../../render/static_meshes.rs")),
    ];
    let boundary = boundary
        .iter()
        .map(|(file, source)| (file.as_str(), source.as_str()));
    for (file, source) in boundary.chain(later_stages) {
        let production = byroredux_core::source_scan::production_text_or_whole(source);
        assert!(
            !production.contains("textures.occlusion ="),
            "{file} assigns the occlusion role after the merge"
        );
    }
}

/// SMM-SRC-002 for occlusion: loose files and the database resolve every case
/// the same way.
pub(super) fn assert_loose_parity() {
    let mut database = database_provider("smm-ao-parity");
    let loose_root = loose_materials(CASES.iter().map(|case| {
        let layers: Vec<Vec<SlotEntry>> = case.layers.iter().map(|set| set.to_vec()).collect();
        let root_set = (!case.root_set.is_empty()).then_some(case.root_set);
        (case.name.to_owned(), loose_document(Vec::new(), root_set, &layers, Vec::new()))
    }));
    let mut loose = provider_over(layered_index(&[]), "smm-ao-parity-loose");
    loose
        .archives
        .push(Archive::open_loose(loose_root.path()).expect("loose tier"));

    for case in CASES {
        let (from_database, database_pool) = merge(&mut database, case.name, None);
        let (from_file, file_pool) = merge(&mut loose, case.name, None);
        assert_eq!(role(&from_file, &file_pool), expected(case), "{}: loose", case.name);
        assert_eq!(role(&from_database, &database_pool), expected(case), "{}: database", case.name);
    }
}
