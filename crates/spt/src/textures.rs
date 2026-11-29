//! Where a tree's textures are. The one home for these rules: the engine's
//! placeholder, the generator's report and the corpus tools use it. Paths are
//! relative to the `textures\` root.

/// Folders a bare `TREE.ICON` file name is looked for in, in order. The census
/// behind the order is in the engine's `resolve_tree_icon_path` (#3528).
pub const ICON_DIRS: [&str; 2] = [LEAVES_DIR, "trees\\billboards\\"];
const LEAVES_DIR: &str = "trees\\leaves\\";
const BARK_DIR: &str = "trees\\branches\\";

/// What [`resolve`] looked for and what it found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resolution {
    /// Every path asked for, in order.
    pub tried: Vec<String>,
    /// The first of them that exists.
    pub found: Option<String>,
}

/// The first of `candidates` that `exists`.
pub fn resolve(candidates: Vec<String>, exists: &dyn Fn(&str) -> bool) -> Resolution {
    let found = candidates.iter().find(|path| exists(path)).cloned();
    Resolution {
        tried: candidates,
        found,
    }
}

/// The paths an authored name stands for: the name itself, then, for a bare
/// file name only, the name in each of `dirs`. A name that already has a
/// folder is never moved into another.
fn in_dirs(name: &str, dirs: &[&str]) -> Vec<String> {
    let mut paths = vec![name.to_owned()];
    if !name.contains(['\\', '/']) {
        paths.extend(dirs.iter().map(|dir| format!("{dir}{name}")));
    }
    paths
}

/// Candidates for a `TREE.ICON` as the placeholder uses it.
pub fn icon_candidates(icon: &str) -> Vec<String> {
    in_dirs(icon, &ICON_DIRS)
}

/// Candidates for a `TREE.ICON` as the sheet leaf cards sample
/// (TREE-GEN-006). Not the billboard folder: those files picture whole plants.
pub fn leaf_sheet_candidates(icon: &str) -> Vec<String> {
    in_dirs(icon, &[LEAVES_DIR])
}

/// The lower-cased file name of an authored path, without its extension.
fn file_stem(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let file = file.to_ascii_lowercase();
    match file.rsplit_once('.') {
        Some((stem, _)) => stem.to_owned(),
        None => file,
    }
}

/// Candidates for the bark texture. Tag 2000 stores a path on the author's
/// machine; the game ships the file's name as a `.dds` in the branches folder
/// (all 49 distinct vanilla names, `docs/foliage-census.md`).
pub fn bark_candidates(authored: &str) -> Vec<String> {
    match file_stem(authored) {
        stem if stem.is_empty() => Vec::new(),
        stem => vec![format!("{BARK_DIR}{stem}.dds")],
    }
}

/// Candidates for a frond map (14002). No source says which folder holds
/// them, so both tree folders are tried (**choice**).
pub fn frond_map_candidates(authored: &str) -> Vec<String> {
    match file_stem(authored) {
        stem if stem.is_empty() => Vec::new(),
        stem => vec![
            format!("{LEAVES_DIR}{stem}.dds"),
            format!("{BARK_DIR}{stem}.dds"),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bare_icon_is_looked_for_as_authored_then_in_the_tree_folders() {
        assert_eq!(
            icon_candidates("Oak.dds"),
            [
                "Oak.dds",
                "trees\\leaves\\Oak.dds",
                "trees\\billboards\\Oak.dds"
            ]
        );
        assert_eq!(
            leaf_sheet_candidates("Oak.dds"),
            ["Oak.dds", "trees\\leaves\\Oak.dds"]
        );
        assert_eq!(icon_candidates("mod\\Oak.dds"), ["mod\\Oak.dds"]);
    }

    #[test]
    fn bark_is_the_authored_file_name_in_the_branches_folder() {
        assert_eq!(
            bark_candidates("C:\\Hope\\Trees\\WhiteOak\\\\WhiteOakBark01.tga"),
            ["trees\\branches\\whiteoakbark01.dds"]
        );
        assert!(bark_candidates("").is_empty());
        assert!(bark_candidates("C:\\folder\\").is_empty());
    }

    #[test]
    fn the_first_path_that_exists_wins_and_every_one_asked_is_kept() {
        let found = resolve(icon_candidates("Oak.dds"), &|p| p.contains("billboards"));
        assert_eq!(found.found.as_deref(), Some("trees\\billboards\\Oak.dds"));
        assert_eq!(found.tried.len(), 3);
        assert_eq!(resolve(Vec::new(), &|_| true), Resolution::default());
    }
}
