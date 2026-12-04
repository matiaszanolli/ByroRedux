//! Every vanilla FNV VATS camera mesh gives a camera path (VATS-PLAY-003).
//!
//! `#[ignore]` because it needs vanilla game data; run with
//! `cargo test -p byroredux-nif --test vats_camera_meshes -- --ignored --nocapture`.

mod common;

use byroredux_nif::anim::import_camera_path;
use byroredux_nif::parse_nif;
use common::{open_mesh_archive, Game};

#[test]
#[ignore = "needs Fallout New Vegas data"]
fn every_vanilla_camera_mesh_imports() {
    let Some(archive) = open_mesh_archive(Game::FalloutNV) else {
        return;
    };
    let files: Vec<String> = archive
        .list_files()
        .into_iter()
        .filter(|file| file.to_ascii_lowercase().contains("vatscameras\\"))
        .collect();
    assert!(files.len() > 50, "{} camera meshes", files.len());
    let mut animated = 0;
    for file in &files {
        let scene = parse_nif(&archive.extract(file).expect("extract")).expect("parse");
        let path = import_camera_path(&scene).unwrap_or_else(|| panic!("{file}"));
        animated += usize::from(path.offset.translation_keys.len() > 1);
    }
    println!("{} camera meshes, {animated} animated", files.len());
    assert!(animated > 50);
}
