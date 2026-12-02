//! The install's shipped default INI: the file each game reads its settings' defaults from before
//! the user's own INI, and the keys the engine takes from it (the start sequence,
//! `docs/engine/video-playback.md` §5; the music level and crossfade, `docs/engine/music.md` §7).
//! A key the INI does not set falls back to the executable's compiled-in default, which each caller
//! states beside its key.

use byroredux_core::ini::ini_entries;
use byroredux_plugin::esm::reader::GameKind;

/// The default INI each game ships beside its executable. Fallout 3 and New Vegas share a name.
pub(crate) fn default_ini_name(game: GameKind) -> Option<&'static str> {
    Some(match game {
        GameKind::Oblivion => "Oblivion_default.ini",
        GameKind::Fallout3NV => "Fallout_default.ini",
        GameKind::Skyrim => "Skyrim_Default.ini",
        GameKind::Fallout4 => "Fallout4_Default.ini",
        GameKind::Starfield => "Starfield.ini",
        // Fallout 76 is out of every PRD that reads one.
        _ => return None,
    })
}

/// The text of `game`'s default INI beside the install's Data directory, matched case-insensitively.
/// The unmanaged Data root is first in the activated profile's loose directories.
pub(crate) fn read_default_ini(args: &[String], game: GameKind) -> Option<String> {
    let data = crate::asset_provider::game_data_dir(args)?;
    let data = std::path::absolute(data).ok()?;
    let path = byroredux_core::paths::find_entry_ci(data.parent()?, default_ini_name(game)?, std::path::Path::is_file)?;
    std::fs::read(path).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// The form ID the install's default INI gives `sCharGenQuest:General`: the quest a Fallout 3 /
/// New Vegas new game starts (hex digits, eight in the shipped files). `None` when the INI does not
/// set it or the value is not hex.
pub(crate) fn chargen_quest(ini_text: &str) -> Option<u32> {
    let value = ini_value(ini_text, "General", "sCharGenQuest")?;
    u32::from_str_radix(value.trim(), 16).ok()
}

/// `[section] key` of an INI file's text, both matched case-insensitively: `Some("")` for a key set
/// to nothing, `None` for one the section does not set.
pub(crate) fn ini_value(text: &str, section: &str, key: &str) -> Option<String> {
    ini_entries(text)
        .find(|(name, entry, _)| {
            name.is_some_and(|name| name.trim().eq_ignore_ascii_case(section))
                && entry.eq_ignore_ascii_case(key)
        })
        .map(|(_, _, value)| value.to_owned())
}

/// [`ini_value`] read as a number; `None` when unset or not a finite number.
///
/// `f32::from_str` also accepts `inf`, `infinity` and `NaN`, and an overflow such as `1e39` parses
/// as infinite. None of those is a setting: an infinite `iMusicTransitionInMS` made an infinite fade
/// that `Duration::from_secs_f32` panics on, and a `NaN` volume passes `clamp` unchanged (#6929).
pub(crate) fn ini_f32(text: &str, section: &str, key: &str) -> Option<f32> {
    ini_value(text, section, key)?.parse::<f32>().ok().filter(|value| value.is_finite())
}

/// The game a plugin belongs to, from its `TES4` header alone (the first megabyte is far more than
/// the header needs), without reading the whole file. `None` when it cannot be read.
pub(crate) fn plugin_game(path: &std::path::Path) -> Option<GameKind> {
    use std::io::Read;
    let mut prefix = Vec::new();
    std::fs::File::open(path).ok()?.take(1 << 20).read_to_end(&mut prefix).ok()?;
    let mut reader = byroredux_plugin::esm::reader::EsmReader::new(&prefix);
    let header = reader.read_file_header().ok()?;
    Some(GameKind::from_header(reader.variant(), header.hedr_version, header.record_version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_ini_comes_from_the_install_with_a_mod_session_plugin() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("Game/Data");
        let mod_root = tmp.path().join("Mods/QuestMod");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&mod_root).unwrap();
        let ini = "[Audio]\nfDefaultMusicVolume=0.6\n";
        std::fs::write(data.parent().unwrap().join("skyrim_default.INI"), ini).unwrap();
        std::fs::write(mod_root.parent().unwrap().join("Skyrim_Default.ini"), "wrong install").unwrap();
        let args = vec![
            "--master".to_owned(), data.join("Skyrim.esm").display().to_string(),
            "--esm".to_owned(), mod_root.join("QuestMod.esp").display().to_string(),
        ];
        assert_eq!(read_default_ini(&args, GameKind::Skyrim).as_deref(), Some(ini));
        let mut activated = args;
        for root in [&data, &mod_root] {
            activated.extend(["--loose-root".to_owned(), root.display().to_string()]);
        }
        assert_eq!(read_default_ini(&activated, GameKind::Skyrim).as_deref(), Some(ini));
    }

    #[test]
    fn a_value_is_read_from_its_section_only_and_comments_are_skipped() {
        let ini = "\u{feff}[General]\n; sIntroSequence=x\nsIntroSequence=a.bik\n[Audio]\nfDefaultMusicVolume=0.6000\nsEmpty=\n";
        assert_eq!(ini_value(ini, "general", "SINTROSEQUENCE").as_deref(), Some("a.bik"));
        assert_eq!(ini_value(ini, "General", "fDefaultMusicVolume"), None, "another section's key");
        assert_eq!(ini_f32(ini, "Audio", "fDefaultMusicVolume"), Some(0.6));
        assert_eq!(ini_value(ini, "Audio", "sEmpty").as_deref(), Some(""), "set to nothing");
        assert_eq!(ini_f32(ini, "Audio", "sEmpty"), None);
    }

    /// #6929 — a non-finite number is no setting: it reads as unset, so the default stands.
    #[test]
    fn a_non_finite_number_reads_as_unset() {
        for value in ["inf", "-inf", "infinity", "NaN", "1e39"] {
            let ini = format!("[Audio]\niMusicTransitionInMS={value}\n");
            assert_eq!(ini_f32(&ini, "Audio", "iMusicTransitionInMS"), None, "{value}");
        }
        assert_eq!(ini_f32("[Audio]\niMusicTransitionInMS=1000\n", "Audio", "iMusicTransitionInMS"), Some(1000.0));
    }

    /// The new-game quest comes from `SCharGenQuest`: Fallout 3's CG00, New Vegas's VCG00.
    #[test]
    fn the_chargen_quest_is_read_from_the_default_ini() {
        assert_eq!(chargen_quest("[General]\nSStartingCell=\nSCharGenQuest=0001f388\n"), Some(0x0001_F388));
        assert_eq!(chargen_quest("[General]\nSCharGenQuest=00102037\n"), Some(0x0010_2037));
        assert_eq!(chargen_quest("[General]\nSStartingCell=\n"), None, "unset");
        assert_eq!(chargen_quest("[General]\nSCharGenQuest=\n"), None, "empty");
        assert_eq!(chargen_quest("[General]\nSCharGenQuest=Tutorial\n"), None, "not hex");
        assert_eq!(chargen_quest("[Audio]\nSCharGenQuest=0001f388\n"), None, "another section");
    }
}
