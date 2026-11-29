//! The three `.spt` games as the corpus tools read them: each base master and
//! the archives holding its definitions and textures, under the Steam
//! `common` folder.

/// One game's files, relative to [`steam_root`].
pub struct Game {
    pub label: &'static str,
    pub master: &'static str,
    pub meshes: &'static [&'static str],
    pub textures: &'static [&'static str],
}

pub const GAMES: [Game; 3] = [
    Game {
        label: "Oblivion",
        master: "Oblivion/Data/Oblivion.esm",
        meshes: &[
            "Oblivion/Data/Oblivion - Meshes.bsa",
            "Oblivion/Data/DLCShiveringIsles - Meshes.bsa",
        ],
        textures: &[
            "Oblivion/Data/Oblivion - Textures - Compressed.bsa",
            "Oblivion/Data/DLCShiveringIsles - Textures.bsa",
        ],
    },
    Game {
        label: "Fallout 3",
        master: "Fallout 3 goty/Data/Fallout3.esm",
        meshes: &["Fallout 3 goty/Data/Fallout - Meshes.bsa"],
        textures: &["Fallout 3 goty/Data/Fallout - Textures.bsa"],
    },
    Game {
        label: "Fallout: New Vegas",
        master: "Fallout New Vegas/Data/FalloutNV.esm",
        meshes: &["Fallout New Vegas/Data/Fallout - Meshes.bsa"],
        textures: &[
            "Fallout New Vegas/Data/Fallout - Textures.bsa",
            "Fallout New Vegas/Data/Fallout - Textures2.bsa",
        ],
    },
];

/// The Steam `common` folder: `BYROREDUX_STEAM_COMMON`, or the usual one.
pub fn steam_root() -> String {
    std::env::var("BYROREDUX_STEAM_COMMON")
        .unwrap_or_else(|_| "/mnt/data/SteamLibrary/steamapps/common".to_owned())
}
