//! `MUSC` — a music type. Two unrelated layouts share the FourCC:
//!
//! * **Fallout 3 / New Vegas** (xEdit `wbDefinitionsFNV.pas`): `EDID`, `FNAM` (the file name, relative to
//!   the `music\` folder) and `ANAM` ("dB (positive = Loop)").
//! * **Skyrim** (xEdit `wbDefinitionsTES5.pas`): `EDID`, `FNAM` playback flags (u32), `PNAM` priority +
//!   ducking, `WNAM` fade duration and `TNAM`, an array of [`MustRecord`] FormIDs. The music type holds no
//!   audio path of its own; REGN `RDMO` names one of these (#3816).
//!
//! Other games' layouts are not decoded. [`MustRecord`] is Skyrim's `MUST` music track, the record that
//! carries the file name and loop points.

use super::super::common::{read_zstring, remap_fid, CommonNamedFields};
use crate::esm::reader::{FormIdRemap, GameKind, SubRecord};
use crate::esm::sub_reader::SubReader;
use std::collections::HashMap;

/// Skyrim `MUSC.FNAM` playback flags (xEdit `wbDefinitionsTES5.pas`).
pub const MUSC_PLAYS_ONE_SELECTION: u32 = 0x01;
pub const MUSC_ABRUPT_TRANSITION: u32 = 0x02;
pub const MUSC_CYCLE_TRACKS: u32 = 0x04;
pub const MUSC_MAINTAIN_TRACK_ORDER: u32 = 0x08;
pub const MUSC_DUCKS_CURRENT_TRACK: u32 = 0x20;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MuscRecord {
    pub form_id: u32,
    pub editor_id: String,
    /// `FNAM` — the track, relative to the `music\` folder; empty on a game whose `MUSC` is not decoded.
    pub file: String,
    /// `ANAM` — the level in dB; a positive value marks a looping track.
    pub decibels: f32,
    /// Skyrim `FNAM` — playback flags (`MUSC_*`); `0` on a game whose layout is not Skyrim's.
    pub flags: u32,
    /// Skyrim `PNAM` priority.
    pub priority: u16,
    /// Skyrim `PNAM` ducking in dB (xEdit stores it ×100).
    pub ducking_db: f32,
    /// Skyrim `WNAM` — fade duration in seconds.
    pub fade_secs: f32,
    /// Skyrim `TNAM` — the [`MustRecord`] tracks, in authored order.
    pub tracks: Vec<u32>,
}

impl MuscRecord {
    pub fn looping(&self) -> bool {
        self.decibels > 0.0
    }
}

/// Decode a `MUSC`, applying the plugin's FormID remap to Skyrim's `TNAM` track references. There is no
/// remap-free entry point: the record carries FormIDs, so every caller supplies the remap (#6788).
pub fn parse_musc(
    form_id: u32,
    subs: &[SubRecord],
    game: GameKind,
    remap: &Option<FormIdRemap>,
) -> MuscRecord {
    let common = CommonNamedFields::from_subs_with_remap(subs, remap);
    let mut out = MuscRecord { form_id, editor_id: common.editor_id, ..Default::default() };
    match game {
        GameKind::Fallout3NV => {
            for sub in subs {
                match &sub.sub_type {
                    b"FNAM" => out.file = read_zstring(&sub.data),
                    b"ANAM" => {
                        if let Ok(decibels) = SubReader::new(&sub.data).f32() {
                            out.decibels = decibels;
                        }
                    }
                    _ => {}
                }
            }
        }
        // Skyrim's layout, identical on FO4 and FO76 (`wbDefinitionsFO4.pas:12499`, `wbDefinitionsFO76.pas:13597`):
        // 111 / 246 vanilla `MUSC` carry `FNAM` + `PNAM` + `WNAM` + `TNAM` there (#6790). Starfield differs.
        GameKind::Skyrim | GameKind::Fallout4 | GameKind::Fallout76 => {
            for sub in subs {
                let mut reader = SubReader::new(&sub.data);
                match &sub.sub_type {
                    b"FNAM" => out.flags = reader.u32().unwrap_or(0),
                    b"PNAM" => {
                        if let (Ok(priority), Ok(ducking)) = (reader.u16(), reader.u16()) {
                            out.priority = priority;
                            out.ducking_db = f32::from(ducking) / 100.0;
                        }
                    }
                    b"WNAM" => out.fade_secs = reader.f32().unwrap_or(0.0),
                    b"TNAM" => {
                        // A body that is not whole words declines (no tracks), never a shorter list.
                        out.tracks = crate::esm::sub_reader::SubReader::new(&sub.data)
                            .u32_array()
                            .unwrap_or_default()
                            .into_iter()
                            .map(|id| remap_fid(id, remap))
                            .filter(|track| *track != 0)
                            .collect();
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
    out
}

/// `MUST.CNAM` — a Skyrim music track's kind (xEdit's hashed enum).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MustKind {
    /// `0x23F678C3` — a container: [`MustRecord::sub_tracks`] holds the playable tracks.
    Palette,
    /// `0x6ED7E048` — one audio file, [`MustRecord::file`].
    SingleTrack,
    /// `0xA1A9C4D5` — deliberate silence between pieces; nothing to play.
    SilentTrack,
    #[default]
    Unknown,
    /// A value outside xEdit's enum, kept rather than folded into `Unknown`.
    Other(u32),
}

impl MustKind {
    fn from_wire(v: u32) -> Self {
        match v {
            0x23F6_78C3 => Self::Palette,
            0x6ED7_E048 => Self::SingleTrack,
            0xA1A9_C4D5 => Self::SilentTrack,
            other => Self::Other(other),
        }
    }
}

/// `MUST.LNAM` — loop begin / end (seconds) and repeat count.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MustLoop {
    pub begin: f32,
    pub end: f32,
    pub count: u32,
}

/// Skyrim `MUST` — a music track: the file `MUSC.TNAM` ends up pointing at.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MustRecord {
    pub form_id: u32,
    pub editor_id: String,
    pub kind: MustKind,
    /// `FLTV` — duration in seconds.
    pub duration: f32,
    /// `DNAM` — fade-out in seconds.
    pub fade_out: f32,
    /// `ANAM` — the track file; empty on a palette or silent track.
    pub file: String,
    /// `BNAM` — the finale file played when the music type ends.
    pub finale_file: String,
    /// `FNAM` — cue points in seconds in the main track.
    pub cue_points: Vec<f32>,
    /// `LNAM`.
    pub loop_data: Option<MustLoop>,
    /// `SNAM` — a palette's member tracks, with null FormIDs separating layers.
    pub sub_tracks: Vec<u32>,
}

pub fn parse_must(form_id: u32, subs: &[SubRecord], remap: &Option<FormIdRemap>) -> MustRecord {
    let common = CommonNamedFields::from_subs_with_remap(subs, remap);
    let mut out = MustRecord { form_id, editor_id: common.editor_id, ..Default::default() };
    for sub in subs {
        let mut reader = SubReader::new(&sub.data);
        match &sub.sub_type {
            b"CNAM" => out.kind = reader.u32().map_or(MustKind::Unknown, MustKind::from_wire),
            b"FLTV" => out.duration = reader.f32().unwrap_or(0.0),
            b"DNAM" => out.fade_out = reader.f32().unwrap_or(0.0),
            b"ANAM" => out.file = read_zstring(&sub.data),
            b"BNAM" => out.finale_file = read_zstring(&sub.data),
            b"FNAM" => {
                out.cue_points = reader.u32_array().unwrap_or_default()
                    .into_iter().map(f32::from_bits).collect();
            }
            b"LNAM" => {
                if let (Ok(begin), Ok(end), Ok(count)) = (reader.f32(), reader.f32(), reader.u32()) {
                    out.loop_data = Some(MustLoop { begin, end, count });
                }
            }
            b"SNAM" => {
                out.sub_tracks = crate::esm::sub_reader::SubReader::new(&sub.data)
                    .u32_array()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|id| if id == 0 { 0 } else { remap_fid(id, remap) })
                    .collect();
            }
            _ => {}
        }
    }
    out
}

/// How deep a palette may nest before the walk gives up (vanilla nests one level).
const MUST_PALETTE_DEPTH_CAP: u32 = 4;

/// The first file reachable in a `MUSC`, used by record inspection independently of runtime selection.
pub fn first_playable_track<'a>(
    musc: &MuscRecord,
    tracks: &'a HashMap<u32, MustRecord>,
) -> Option<&'a MustRecord> {
    fn walk(form_id: u32, tracks: &HashMap<u32, MustRecord>, depth: u32) -> Option<&MustRecord> {
        let track = tracks.get(&form_id)?;
        match track.kind {
            MustKind::SingleTrack if !track.file.is_empty() => Some(track),
            MustKind::Palette if depth < MUST_PALETTE_DEPTH_CAP => {
                track.sub_tracks.iter().filter(|&&member| member != 0)
                    .find_map(|&member| walk(member, tracks, depth + 1))
            }
            _ => None,
        }
    }
    musc.tracks.iter().find_map(|&form_id| walk(form_id, tracks, 0))
}

/// Default music objects from `DOBJ`. Fallout 3 / New Vegas use positional `DATA` slots.
/// Skyrim / Fallout 4 name their defaults with `DNAM` keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DefaultMusic {
    pub default: Option<u32>,
    pub battle: Option<u32>,
    pub death: Option<u32>,
    pub success: Option<u32>,
    pub level_up: Option<u32>,
}

/// The `DATA` index of the first music slot.
const DOBJ_FIRST_MUSIC_SLOT: usize = 9;
/// Default, Battle, Death, Success and Level Up Music (`wbDefinitionsFNV.pas:6262-6266`).
const DOBJ_MUSIC_SLOTS: usize = 5;

/// Read the five music slots of a Fallout 3 / New Vegas `DOBJ` (its `DATA`, a flat array of
/// FormIDs), load-order remapped. `None` when `DATA` is too short to reach them.
pub fn parse_default_music(subs: &[SubRecord], remap: &Option<FormIdRemap>) -> Option<DefaultMusic> {
    let data = &subs.iter().find(|sub| &sub.sub_type == b"DATA")?.data;
    if data.len() < (DOBJ_FIRST_MUSIC_SLOT + DOBJ_MUSIC_SLOTS) * 4 {
        return None;
    }
    let mut r = SubReader::new(data);
    r.skip_to_or_eof(DOBJ_FIRST_MUSIC_SLOT * 4);
    let mut slot = || Some(remap_fid(r.u32_or_default(), remap)).filter(|&form| form != 0);
    Some(DefaultMusic { default: slot(), battle: slot(), death: slot(), success: slot(), level_up: slot() })
}

/// The Fallout 3 / New Vegas `DOBJ` slot for the Meltdown explosion (default object 24; `FalloutNV.esm`
/// names `MinePlasmaExplosion`). `DATA` is a flat array of FormIDs, one per default object.
const DOBJ_MELTDOWN_EXPLOSION_SLOT: usize = 24;

/// Read the Meltdown explosion FormID from a Fallout 3 / New Vegas `DOBJ` (`DATA` slot 24), load-order
/// remapped. `None` when the payload is too short or the slot is null.
pub fn parse_default_meltdown_explosion(subs: &[SubRecord], remap: &Option<FormIdRemap>) -> Option<u32> {
    let data = &subs.iter().find(|sub| &sub.sub_type == b"DATA")?.data;
    let offset = DOBJ_MELTDOWN_EXPLOSION_SLOT * 4;
    let bytes = data.get(offset..offset + 4)?;
    let form = remap_fid(u32::from_le_bytes(bytes.try_into().ok()?), remap);
    (form != 0).then_some(form)
}

/// Read the Skyrim / Fallout 4 music entries of the named default-object table.
/// xEdit's TES5 and FO4 DOBJ definitions give the four-character keys.
pub(crate) fn parse_named_default_music(subs: &[SubRecord], remap: &Option<FormIdRemap>) -> Option<DefaultMusic> {
    let data = &subs.iter().find(|sub| &sub.sub_type == b"DNAM")?.data;
    let mut out = DefaultMusic::default();
    let mut present = false;
    for entry in data.as_chunks::<8>().0 {
        let slot = match &entry[..4] {
            b"DFMS" => &mut out.default,
            b"BTMS" => &mut out.battle,
            b"DTMS" => &mut out.death,
            _ => continue,
        };
        present = true;
        let form = remap_fid(u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]), remap);
        *slot = (form != 0).then_some(form);
    }
    present.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::records::test_support::sub;

    #[test]
    fn a_new_vegas_music_type_decodes_its_file_and_loop_flag() {
        let subs = vec![
            sub(b"EDID", b"musDocMitchellHouse\0"),
            sub(b"FNAM", b"loc\\corporateruins\\mus_loc_corpruins_day_3high.mp3\0"),
            sub(b"ANAM", 6.0f32.to_le_bytes()),
        ];
        let musc = parse_musc(0x171b4a, &subs, GameKind::Fallout3NV, &None);
        assert_eq!(musc.editor_id, "musDocMitchellHouse");
        assert_eq!(musc.file, "loc\\corporateruins\\mus_loc_corpruins_day_3high.mp3");
        assert!(musc.looping());
        let stinger = parse_musc(1, &[sub(b"ANAM", (-0.0001f32).to_le_bytes()), sub(b"FNAM", b"a.mp3\0")], GameKind::Fallout3NV, &None);
        assert!(!stinger.looping());
        assert_eq!(parse_musc(2, &subs, GameKind::Skyrim, &None).file, "", "another game's layout is not read");
    }

    #[test]
    fn a_truncated_decibel_field_is_skipped_not_indexed() {
        let truncated = parse_musc(3, &[sub(b"ANAM", [0u8, 0, 0x80])], GameKind::Fallout3NV, &None);
        assert_eq!(truncated.decibels, 0.0);
    }

    fn musc_with(tracks: Vec<u32>) -> MuscRecord {
        MuscRecord { tracks, ..Default::default() }
    }

    fn must(form_id: u32, kind: MustKind, file: &str, sub_tracks: Vec<u32>) -> (u32, MustRecord) {
        (form_id, MustRecord { form_id, kind, file: file.into(), sub_tracks, ..Default::default() })
    }

    #[test]
    fn a_skyrim_music_type_decodes_flags_ducking_fade_and_track_list() {
        let mut tnam = Vec::new();
        tnam.extend_from_slice(&0x0010_0001u32.to_le_bytes());
        tnam.extend_from_slice(&0x0010_0002u32.to_le_bytes());
        let mut pnam = Vec::new();
        pnam.extend_from_slice(&40u16.to_le_bytes());
        pnam.extend_from_slice(&1200u16.to_le_bytes());
        let subs = vec![
            sub(b"EDID", b"MUSExploreTundra\0"),
            sub(b"FNAM", (MUSC_CYCLE_TRACKS | MUSC_MAINTAIN_TRACK_ORDER).to_le_bytes()),
            sub(b"PNAM", pnam),
            sub(b"WNAM", 4.5f32.to_le_bytes()),
            sub(b"TNAM", tnam),
        ];
        let musc = parse_musc(0x1234, &subs, GameKind::Skyrim, &None);
        assert_eq!(musc.editor_id, "MUSExploreTundra");
        assert_eq!(musc.flags, 0x0C);
        assert_eq!((musc.priority, musc.ducking_db, musc.fade_secs), (40, 12.0, 4.5));
        assert_eq!(musc.tracks, vec![0x0010_0001, 0x0010_0002]);
        assert_eq!(musc.file, "", "Skyrim FNAM is flags, never a path");
    }

    /// #6790 -- FO4 and FO76 author `MUSC` with Skyrim's layout; Starfield does not.
    #[test]
    fn fo4_and_fo76_musc_decode_like_skyrim_and_starfield_does_not() {
        let mut pnam = 40u16.to_le_bytes().to_vec();
        pnam.extend_from_slice(&1200u16.to_le_bytes());
        let subs = vec![
            sub(b"FNAM", 0x04u32.to_le_bytes()),
            sub(b"PNAM", pnam),
            sub(b"TNAM", 0x0010_0001u32.to_le_bytes()),
        ];
        for game in [GameKind::Fallout4, GameKind::Fallout76] {
            let musc = parse_musc(1, &subs, game, &None);
            assert_eq!((musc.flags, musc.priority, musc.tracks.clone()), (0x04, 40, vec![0x0010_0001]), "{game:?}");
        }
        assert!(parse_musc(1, &subs, GameKind::Starfield, &None).tracks.is_empty());
    }

    #[test]
    fn a_skyrim_music_track_decodes_kind_file_and_loop_points() {
        let mut lnam = Vec::new();
        lnam.extend_from_slice(&1.5f32.to_le_bytes());
        lnam.extend_from_slice(&90.0f32.to_le_bytes());
        lnam.extend_from_slice(&2u32.to_le_bytes());
        let subs = vec![
            sub(b"EDID", b"MUSTundraA\0"),
            sub(b"CNAM", 0x6ED7_E048u32.to_le_bytes()),
            sub(b"FLTV", 120.0f32.to_le_bytes()),
            sub(b"ANAM", b"music\\explore\\tundra_a.xwm\0"),
            sub(b"BNAM", b"music\\explore\\ending.xwm\0"),
            sub(b"FNAM", [3.5f32, 15.25].into_iter().flat_map(f32::to_le_bytes).collect::<Vec<_>>()),
            sub(b"LNAM", lnam),
        ];
        let track = parse_must(0x2000, &subs, &None);
        assert_eq!(track.kind, MustKind::SingleTrack);
        assert_eq!(track.file, "music\\explore\\tundra_a.xwm");
        assert_eq!(track.finale_file, "music\\explore\\ending.xwm");
        assert_eq!(track.cue_points, [3.5, 15.25]);
        assert_eq!(track.loop_data, Some(MustLoop { begin: 1.5, end: 90.0, count: 2 }));
        let palette = parse_must(1, &[sub(b"CNAM", 0x23F6_78C3u32.to_le_bytes())], &None);
        assert_eq!(palette.kind, MustKind::Palette);
        assert_eq!(parse_must(2, &[sub(b"CNAM", 7u32.to_le_bytes())], &None).kind, MustKind::Other(7));
    }

    #[test]
    fn a_palette_remaps_files_and_preserves_null_layer_separators() {
        let snam: Vec<_> = [0x0100_0123u32, 0, 0x0000_0456].into_iter().flat_map(u32::to_le_bytes).collect();
        let remap = Some(FormIdRemap::regular(2, vec![1]));
        let track = parse_must(1, &[sub(b"SNAM", snam)], &remap);
        assert_eq!(track.sub_tracks, [0x0200_0123, 0, 0x0100_0456]);
    }

    #[test]
    fn a_truncated_skyrim_field_is_skipped_not_indexed() {
        let musc = parse_musc(1, &[sub(b"PNAM", [1u8, 0]), sub(b"WNAM", [0u8, 0])], GameKind::Skyrim, &None);
        assert_eq!((musc.priority, musc.fade_secs), (0, 0.0));
        assert_eq!(parse_must(2, &[sub(b"LNAM", [0u8; 8])], &None).loop_data, None);
    }

    #[test]
    fn the_first_playable_track_descends_a_palette_and_skips_silence() {
        let tracks: HashMap<u32, MustRecord> = [
            must(1, MustKind::SilentTrack, "", vec![]),
            must(2, MustKind::Palette, "", vec![4, 3]),
            must(3, MustKind::SingleTrack, "music\\b.xwm", vec![]),
            must(4, MustKind::SingleTrack, "", vec![]), // single track with no file: not playable
        ]
        .into_iter()
        .collect();
        let picked = first_playable_track(&musc_with(vec![1, 2]), &tracks).expect("palette member");
        assert_eq!(picked.form_id, 3, "silence skipped, empty-file member skipped, next member taken");
        assert!(first_playable_track(&musc_with(vec![1, 99]), &tracks).is_none());
        assert!(first_playable_track(&musc_with(vec![]), &tracks).is_none());
    }

    #[test]
    fn a_palette_cycle_terminates() {
        let tracks: HashMap<u32, MustRecord> = [must(1, MustKind::Palette, "", vec![2]), must(2, MustKind::Palette, "", vec![1])]
            .into_iter()
            .collect();
        assert!(first_playable_track(&musc_with(vec![1]), &tracks).is_none());
    }

    #[test]
    fn the_default_music_objects_are_data_entries_9_to_13() {
        let mut data = vec![0u8; 4 * 9];
        for form in [0x10u32, 0x11, 0, 0x13, 0x14] {
            data.extend_from_slice(&form.to_le_bytes());
        }
        let subs = [SubRecord { sub_type: *b"DATA", data: data.clone() }];
        let music = parse_default_music(&subs, &None).unwrap();
        assert_eq!(music.default, Some(0x10));
        assert_eq!(music.battle, Some(0x11));
        assert_eq!(music.death, None, "a null slot is no music type");
        assert_eq!((music.success, music.level_up), (Some(0x13), Some(0x14)));
        let short = [SubRecord { sub_type: *b"DATA", data: data[..4 * 12].to_vec() }];
        assert_eq!(parse_default_music(&short, &None), None);
    }

    #[test]
    fn the_meltdown_explosion_is_dobj_data_slot_24() {
        let mut data = vec![0u8; 4 * 24];
        data.extend_from_slice(&0x0100_0123u32.to_le_bytes());
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        assert_eq!(parse_default_meltdown_explosion(&[sub(b"DATA", &data)], &remap), Some(0x0200_0123));
        data[4 * 24..4 * 25].copy_from_slice(&0u32.to_le_bytes());
        assert_eq!(parse_default_meltdown_explosion(&[sub(b"DATA", &data)], &None), None, "null slot");
        assert_eq!(parse_default_meltdown_explosion(&[sub(b"DATA", &data[..4 * 24])], &None), None, "short payload");
    }

    #[test]
    fn named_default_music_reads_only_music_keys_and_remaps_their_forms() {
        let mut data = Vec::new();
        for (key, form) in [(b"BTMS", 0x0100_0123u32), (b"CMPX", 0x100), (b"DTMS", 0)] {
            data.extend_from_slice(key);
            data.extend_from_slice(&form.to_le_bytes());
        }
        let remap = Some(FormIdRemap::regular(2, vec![0]));
        let music = parse_named_default_music(&[sub(b"DNAM", data)], &remap).unwrap();
        assert_eq!(music.battle, Some(0x0200_0123));
        assert_eq!((music.default, music.death), (None, None));
        assert_eq!(parse_named_default_music(&[sub(b"DNAM", b"CMPX\x01\0\0\0")], &None), None);
    }
}
