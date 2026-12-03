//! Count the gloss bindings of specular-enabled near-mirror BGSM files,
//! including inherited template slots. This measures the BGSM authoring and
//! archive availability, before any texture roles from an individual NIF.
//!
//! cargo run --release -p byroredux-bgsm --example near_mirror_gloss_census -- \
//!     <material BA2>... --textures <texture BA2>...

use std::collections::{BTreeSet, HashMap};

use byroredux_bgsm::template::{TemplateCache, TemplateResolver};
use byroredux_bsa::Ba2Archive;

fn asset_key(path: &str, root: &str) -> String {
    let path = path.replace('/', "\\").to_ascii_lowercase();
    let path = path.trim_start_matches('\\');
    let prefix = format!("{root}\\");
    if path.starts_with(&prefix) {
        path.to_owned()
    } else {
        let path = path
            .strip_prefix("data\\")
            .or_else(|| path.rsplit_once("\\data\\").map(|(_, relative)| relative))
            .unwrap_or(path);
        if path.starts_with(&prefix) {
            path.to_owned()
        } else {
            format!("{prefix}{path}")
        }
    }
}

struct Materials(Vec<Ba2Archive>);

impl TemplateResolver for Materials {
    fn canonicalize(&self, path: &str) -> String {
        asset_key(path, "materials")
    }

    fn read(&mut self, path: &str) -> Option<Vec<u8>> {
        self.0
            .iter()
            .rev()
            .find(|archive| archive.contains(path))?
            .extract(path)
            .ok()
    }
}

fn open_archives(paths: &[String]) -> Vec<Ba2Archive> {
    paths
        .iter()
        .map(|path| Ba2Archive::open(path).unwrap_or_else(|err| panic!("{path}: {err}")))
        .collect()
}

fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let split = args
        .iter()
        .position(|arg| arg == "--textures")
        .expect("usage: near_mirror_gloss_census <material BA2>... --textures <texture BA2>...");
    assert!(split > 0 && split + 1 < args.len());
    let mut materials = Materials(open_archives(&args[..split]));
    let textures = open_archives(&args[split + 1..]);
    let paths: BTreeSet<_> = materials
        .0
        .iter()
        .flat_map(Ba2Archive::list_files)
        .filter(|path| path.ends_with(".bgsm"))
        .map(ToOwned::to_owned)
        .collect();

    let (mut failed, mut near_mirrors, mut no_gloss, mut inherited) = (0, 0, 0, 0);
    let (mut resolved, mut missing, mut extraction_failed) = (0, 0, 0);
    let mut cache = TemplateCache::new(paths.len().max(1));
    let mut gloss_availability = HashMap::new();
    for path in &paths {
        let Ok(chain) = cache.resolve(&mut materials, path) else {
            failed += 1;
            continue;
        };
        if !(chain.file.specular_enabled && chain.file.smoothness >= 1.0) {
            continue;
        }
        near_mirrors += 1;
        let Some(gloss) = chain
            .walk()
            .map(|mat| mat.file.smooth_spec_texture.as_str())
            .find(|path| !path.is_empty())
        else {
            no_gloss += 1;
            continue;
        };
        inherited += usize::from(chain.file.smooth_spec_texture.is_empty());
        let availability = gloss_availability
            .entry(asset_key(gloss, "textures"))
            .or_insert_with_key(|key| {
                textures
                    .iter()
                    .rev()
                    .find(|archive| archive.contains(key))
                    .map(|archive| archive.extract(key).is_ok())
            });
        match availability {
            Some(true) => resolved += 1,
            Some(false) => extraction_failed += 1,
            None => missing += 1,
        }
    }
    println!(
        "BGSM paths={} failed={failed} near_mirrors={near_mirrors}",
        paths.len()
    );
    println!(
        "no_gloss={no_gloss} inherited_gloss={inherited} resolved_gloss={resolved} missing_gloss={missing} extraction_failed={extraction_failed} distinct_gloss_paths={}",
        gloss_availability.len()
    );
}
