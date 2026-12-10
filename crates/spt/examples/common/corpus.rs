//! What the report commands read alike: the games' archives, their base
//! masters' `.spt` `TREE` records and the textures. Any input that cannot be
//! read ends the run, so a partial corpus is never published as a whole one.

// Each command uses part of this module.
#![allow(dead_code)]

use byroredux_bsa::BsaArchive;
use byroredux_menuxml::tex::Rgba8;
use byroredux_plugin::esm::records::TreeRecord;
use byroredux_spt::generate::LeafShape;
use byroredux_spt::recon::games::Game;
use byroredux_spt::recon::silhouette::Silhouette;
use byroredux_spt::recon::variants::Record;

pub fn die(message: String) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

pub fn open(path: &str) -> BsaArchive {
    BsaArchive::open(path).unwrap_or_else(|e| die(format!("cannot open {path}: {e}")))
}

/// The archives named relative to the install root.
pub fn open_all(root: &str, paths: &[&str]) -> Vec<BsaArchive> {
    paths.iter().map(|a| open(&format!("{root}/{a}"))).collect()
}

pub fn extract(archive: &BsaArchive, name: &str) -> Vec<u8> {
    archive
        .extract(name)
        .unwrap_or_else(|e| die(format!("cannot extract {name}: {e}")))
}

/// `name` from the first archive that holds it.
pub fn extract_from(archives: &[BsaArchive], name: &str) -> Vec<u8> {
    let holder = archives
        .iter()
        .find(|a| a.contains(name))
        .unwrap_or_else(|| die(format!("{name}: not in the archives")));
    extract(holder, name)
}

/// The lower-cased file name of a texture or model path, without extension.
pub fn file_stem(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let file = file.to_ascii_lowercase();
    file.rsplit_once('.')
        .map_or(file.clone(), |(stem, _)| stem.to_owned())
}

/// The `TREE` records of a game's base master that name a `.spt`, in form ID
/// order.
pub fn speedtree_records(root: &str, game: &Game) -> Vec<TreeRecord> {
    let path = format!("{root}/{}", game.master);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| die(format!("cannot read {path}: {e}")));
    let parsed =
        byroredux_plugin::esm::parse_esm(&bytes).unwrap_or_else(|e| die(format!("{path}: {e}")));
    let mut records: Vec<_> = parsed
        .trees
        .into_values()
        .filter(|t| t.has_speedtree_binary())
        .collect();
    records.sort_by_key(|t| t.form_id);
    records
}

/// What variant growing needs of one record.
pub fn tree_record(tree: &TreeRecord) -> Record {
    Record {
        editor_id: tree.editor_id.clone(),
        model: file_stem(&tree.model_path),
        icon: tree.leaf_texture.trim_start_matches(['\\', '/']).to_owned(),
        seeds: tree.seeds.clone(),
        leaf: tree.tree_data.map(|data| LeafShape {
            curvature: data.leaf_curvature,
            min_angle: data.min_leaf_angle,
            max_angle: data.max_leaf_angle,
        }),
        bounds_height: tree.bounds.map(|b| b.extent(2)),
        billboard_height: tree.billboard_size.map(|(_, height)| height),
    }
}

pub fn decode(path: &str, bytes: &[u8]) -> Rgba8 {
    Rgba8::decode_dds(bytes).unwrap_or_else(|| die(format!("{path}: unsupported DDS")))
}

/// Where a game keeps a model's reference billboard.
pub fn billboard_path(stem: &str) -> String {
    format!("textures\\trees\\billboards\\{stem}.dds")
}

/// The opaque pixels of a decoded image.
pub fn silhouette_of(path: &str, image: &Rgba8) -> Silhouette {
    let alpha: Vec<u8> = image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| p[3])
        .collect();
    Silhouette::from_alpha(image.width as usize, image.height as usize, &alpha)
        .unwrap_or_else(|| die(format!("{path}: nothing opaque")))
}

/// Whether any archive holds `path`, given relative to `textures\`.
pub fn texture_exists(archives: &[BsaArchive], path: &str) -> bool {
    let path = format!("textures\\{}", path.to_ascii_lowercase());
    archives.iter().any(|a| a.contains(&path))
}

/// A model's `.spt` definition.
pub fn definition(archives: &[BsaArchive], model: &str) -> Vec<u8> {
    extract_from(archives, &format!("trees\\{model}.spt"))
}
