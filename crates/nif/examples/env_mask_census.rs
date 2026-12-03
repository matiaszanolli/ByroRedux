//! Compare the inline NIF classifier with and without the environment-mask
//! roughness ceiling. Counts are per imported shape in each archive, not per
//! placed reference. Shapes declaring a material sidecar are tallied separately
//! because external material resolution can replace their NIF scalars.
//!
//! cargo run --release -p byroredux-nif --example env_mask_census -- <BSA or BA2>...

use std::{collections::BTreeMap, path::Path};

use byroredux_bsa::{Ba2Archive, BsaArchive};
use byroredux_core::{
    ecs::components::material::{PbrClassifierInputs, classify_pbr_keyword},
    string::StringPool,
};
use byroredux_nif::{corpus::is_nif_entry, import::import_nif, parse_nif};

#[derive(Default)]
struct Counts {
    shapes: usize,
    mask_and_scale: usize,
    reflective_before: usize,
    changed: usize,
    newly_reflective: usize,
}

fn scan(
    entries: Vec<&str>,
    mut extract: impl FnMut(&str) -> Option<Vec<u8>>,
    counts: &mut BTreeMap<(u32, bool), Counts>,
) {
    let (mut parsed, mut skipped) = (0, 0);
    for path in entries.into_iter().filter(|path| is_nif_entry(path)) {
        let Some(scene) = extract(path).and_then(|bytes| parse_nif(&bytes).ok()) else {
            skipped += 1;
            continue;
        };
        parsed += 1;
        let mut pool = StringPool::new();
        for mesh in import_nif(&scene, &mut pool) {
            let mat = mesh.material;
            let row = counts
                .entry((mat.material_kind, mat.material_path.is_some()))
                .or_default();
            row.shapes += 1;
            if mat.env_map_scale <= 0.3 || mat.textures.environment_mask.is_none() {
                continue;
            }
            row.mask_and_scale += 1;
            let inputs = PbrClassifierInputs {
                texture_path: mat.textures.base_color.and_then(|key| pool.resolve(key)),
                glossiness: mat.glossiness,
                env_map_scale: mat.env_map_scale,
                has_normal_map: mat.textures.normal.is_some(),
                specular_color: mat.specular_color,
                specular_authored: mat.specular_authored,
                has_gloss_map: mat.textures.smooth_spec.is_some(),
                has_env_mask: false,
            };
            let before = classify_pbr_keyword(inputs).roughness;
            let after = classify_pbr_keyword(PbrClassifierInputs {
                has_env_mask: true,
                ..inputs
            })
            .roughness;
            row.reflective_before += usize::from(before < 0.6);
            row.changed += usize::from(after < before);
            row.newly_reflective += usize::from(before >= 0.6 && after < 0.6);
        }
    }
    println!("# parsed={parsed} skipped={skipped}");
}

fn main() {
    let paths: Vec<_> = std::env::args().skip(1).collect();
    assert!(!paths.is_empty(), "usage: env_mask_census <BSA or BA2>...");
    let mut counts = BTreeMap::new();
    for path in &paths {
        println!("# {path}");
        let extension = Path::new(path).extension().and_then(|ext| ext.to_str());
        if extension.is_some_and(|ext| ext.eq_ignore_ascii_case("ba2")) {
            let archive = Ba2Archive::open(path).expect("open BA2");
            scan(
                archive.list_files(),
                |name| archive.extract(name).ok(),
                &mut counts,
            );
        } else {
            let archive = BsaArchive::open(path).expect("open BSA");
            scan(
                archive.list_files(),
                |name| archive.extract(name).ok(),
                &mut counts,
            );
        }
    }
    println!(
        "kind\tsidecar_declared\tshapes\tmask_and_scale\treflective_before\troughness_changed\tnewly_reflective"
    );
    for ((kind, sidecar), row) in counts {
        println!(
            "{kind}\t{sidecar}\t{}\t{}\t{}\t{}\t{}",
            row.shapes,
            row.mask_and_scale,
            row.reflective_before,
            row.changed,
            row.newly_reflective
        );
    }
}
