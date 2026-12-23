//! `FURN` marker parameters — where a Fallout 4 / Starfield furniture's actors sit, lie and lean (AIP-SEAT-007).
//!
//! Skyrim authors a furniture's entry positions in its mesh (`BSFurnitureMarker`). Fallout 4 and Starfield
//! author them on the record instead: one `SNAM` array of marker parameters (xEdit `wbSNAMMarkerParams`,
//! `wbDefinitionsFO4.pas:5314-5332`, used by `FURN` at 6915; `wbDefinitionsSF1.pas:6881-6892`, used by `FURN` at
//! 12208). Each entry is `float X, Y, Z`, `float Rotation Z` (radians) and a `KYWD` FormID, then, by the
//! record's *form version*, the entry-types flag byte and three padding bytes (version 125 and later) and the
//! exit-types flag byte and three more (Starfield, version 555 and later).
//!
//! **The kind is not authored per marker.** Neither game's `SNAM` says whether a position is a seat, a bed or a
//! lean; the engine selects an animation set from the furniture's *keywords* (`AnimFurnChairSitAnims` picks the
//! `Furniture\Chair` subgraph directory in `HumanRaceSubGraphData`, and so on). So the kind is resolved here,
//! once, by [`furniture_marker_kind`]:
//!
//! - **Sleep** — the `MNAM` flag `Is Sleep Furniture` (`0x8000_0000`, xEdit's name for it). Beds and sleeping
//!   bags carry it; `FNPR`'s Sit type does not separate seats from bar counters and work objects, so it is not
//!   read.
//! - **Sit / Lean** — a keyword whose RACE `Furniture`-role subgraph names a chair, couch, stool, booth,
//!   picnic-table or wall-lean animation directory ([`SIT_KEYWORDS`], [`LEAN_KEYWORDS`]): the engine's own
//!   keyword → animation mapping, read from `Fallout4.esm` / `Starfield.esm` `HumanRace`.
//! - **Anything else** is [`FurnitureMarkerKind::Other`], and no `Furniture` component is attached for it.

use crate::esm::reader::{FormIdRemap, GameKind, SubRecord};
use crate::esm::records::common::remap_fid;
use crate::esm::sub_reader::SubReader;
use byroredux_core::ecs::components::{Furniture, FurnitureMarker, FurnitureMarkerKind, SleepSurface};
use byroredux_core::math::coord::zup_to_yup_pos;

/// `MNAM` flag `Is Sleep Furniture` (xEdit `wbMNAMFurnitureMarker`, bit 31): the furniture is a bed.
pub const MNAM_IS_SLEEP_FURNITURE: u32 = 0x8000_0000;

/// The form version that added the entry-types byte (and its three padding bytes) to a marker entry
/// (`wbFromVersion(125, …)`).
const ENTRY_TYPES_FORM_VERSION: u16 = 125;
/// The form version that added the exit-types byte (Starfield, `wbFromVersion(555, …)`).
const EXIT_TYPES_FORM_VERSION: u16 = 555;

/// The keywords whose animation set is a seat: the `HumanRaceSubGraphData` `Furniture` subgraphs they select
/// are `Chair`, `Couch`, `BarStool`, `EatingBar`, `EatingTable` and `VaultTable02` (Fallout 4), and `chair`,
/// `bench`, `sittable` and `barstool` (Starfield). Compared case-insensitively against the keyword's editor id.
/// 126 of Fallout 4's 598 `FURN` records carry one, and every one is a chair, bench, stool, couch or booth.
pub const SIT_KEYWORDS: &[&str] = &[
    "AnimFurnChairSitAnims",
    "AnimFurnChairWithTable",
    "AnimFurnChairWithRadio",
    "AnimFurnCouch",
    "AnimFurnBarStool",
    "AnimFurnStoolWithBar",
    "AnimFurnPicnicTable",
    "AnimFurnChair",
    "AnimFurnBench",
    "AnimFurnSitTable",
];

/// The keywords whose animation set is a wall lean (`WallLean`, `WallLeanSpouse`, `WallLeanInstant`).
pub const LEAN_KEYWORDS: &[&str] = &["AnimFurnWallLean", "AnimFurnWallLeanSpouse", "AnimFurnWallLeanInstant"];

/// The keyword whose animation set is a raised bed: `HumanRaceSubGraphData` maps `AnimFurnBedAnims` to the
/// `Furniture\SleepBed\Neutral` directory. 43 of Fallout 4's `FURN` records carry it, every one with the
/// `Is Sleep Furniture` flag. Compared case-insensitively against the keyword's editor id.
pub const BED_KEYWORDS: &[&str] = &["AnimFurnBedAnims"];

/// The keyword whose animation set is a floor mattress: `AnimFurnFloorBedAnims` maps to
/// `Furniture\FloorBed\Neutral`. 10 of Fallout 4's `FURN` records carry it, all flagged `Is Sleep Furniture`,
/// and none also carries [`BED_KEYWORDS`].
pub const FLOOR_BED_KEYWORDS: &[&str] = &["AnimFurnFloorBedAnims"];

/// One `SNAM` marker entry, as authored. The offset and the angle are in Gamebryo's Z-up space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FurnitureMarkerParams {
    pub offset: [f32; 3],
    /// Rotation about +Z, radians (`wbFloatAngle`).
    pub rotation_z: f32,
    /// The marker's `KYWD`, load-order remapped; `0` for none. In Fallout 4 it names who may use the position
    /// (`AnimFurnBatteryInsert`, `ActorTypeDog`, `PlayerKeyword`), not what the position is.
    pub keyword: u32,
    /// The Front, Rear, Right, Left and Other entry flags (bits 0-4; the higher bits are unused and stored set).
    /// `None` below form version 125.
    pub entry_types: Option<u8>,
    /// The same flags for leaving the furniture. Starfield only (form version 555 and later).
    pub exit_types: Option<u8>,
}

/// A `FURN` base record's authored marker data (AIP-SEAT-007).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FurnitureMarkers {
    /// `MNAM` bit 31, `Is Sleep Furniture`.
    pub sleep_furniture: bool,
    pub markers: Vec<FurnitureMarkerParams>,
}

/// The byte width of one `SNAM` entry at `form_version`.
fn marker_stride(form_version: u16) -> usize {
    let mut stride = 20;
    if form_version >= ENTRY_TYPES_FORM_VERSION {
        stride += 4;
    }
    if form_version >= EXIT_TYPES_FORM_VERSION {
        stride += 4;
    }
    stride
}

/// A Fallout 4 / Starfield `FURN`'s marker data: the `SNAM` entries (their layout follows the record's
/// `form_version`) and the `MNAM` sleep flag. A `SNAM` that is not a whole number of entries is a malformed
/// array and yields no markers, like every other array this crate reads. Every base gets a value, empty when
/// it authors no marker, so an override that drops them replaces them in the load-order fold.
pub fn parse_furniture_markers(subs: &[SubRecord], form_version: u16, remap: &Option<FormIdRemap>) -> FurnitureMarkers {
    let sleep_furniture = subs
        .iter()
        .find(|sub| &sub.sub_type == b"MNAM")
        .is_some_and(|sub| SubReader::new(&sub.data).u32_or_default() & MNAM_IS_SLEEP_FURNITURE != 0);
    let stride = marker_stride(form_version);
    let markers = subs
        .iter()
        .find(|sub| &sub.sub_type == b"SNAM")
        .filter(|sub| sub.data.len() % stride == 0)
        .map(|sub| {
            sub.data
                .chunks_exact(stride)
                .map(|entry| {
                    let mut reader = SubReader::new(entry);
                    let offset = [reader.f32_or_default(), reader.f32_or_default(), reader.f32_or_default()];
                    let rotation_z = reader.f32_or_default();
                    let keyword = remap_fid(reader.u32_or_default(), remap);
                    // The flag byte, then its three padding bytes.
                    let mut flags_and_padding = |from_version: u16| {
                        (form_version >= from_version).then(|| {
                            let flags = reader.u8_or_default();
                            reader.skip_or_eof(3);
                            flags
                        })
                    };
                    let entry_types = flags_and_padding(ENTRY_TYPES_FORM_VERSION);
                    let exit_types = flags_and_padding(EXIT_TYPES_FORM_VERSION);
                    FurnitureMarkerParams { offset, rotation_z, keyword, entry_types, exit_types }
                })
                .collect()
        })
        .unwrap_or_default();
    FurnitureMarkers { sleep_furniture, markers }
}

/// Whether `game` authors its furniture positions on `FURN` `SNAM` rather than in the mesh.
pub fn authors_furniture_markers(game: GameKind) -> bool {
    matches!(game, GameKind::Fallout4 | GameKind::Starfield)
}

/// What a furniture's positions are, from its `MNAM` flag and the editor ids of its keywords (the module
/// doc has the rule and its source). A furniture that is a bed and also names a seat keyword is a bed.
pub fn furniture_marker_kind<'a>(
    sleep_furniture: bool,
    keyword_editor_ids: impl IntoIterator<Item = &'a str>,
) -> FurnitureMarkerKind {
    if sleep_furniture {
        return FurnitureMarkerKind::Sleep;
    }
    let (mut sit, mut lean) = (false, false);
    for editor_id in keyword_editor_ids {
        sit |= SIT_KEYWORDS.iter().any(|word| word.eq_ignore_ascii_case(editor_id));
        lean |= LEAN_KEYWORDS.iter().any(|word| word.eq_ignore_ascii_case(editor_id));
    }
    match (sit, lean) {
        (true, _) => FurnitureMarkerKind::Sit,
        (false, true) => FurnitureMarkerKind::Lean,
        (false, false) => FurnitureMarkerKind::Other,
    }
}

/// The mattress a bed's keywords name, when `sleep_furniture` says it is a bed at all (the module doc has the
/// source). `None` for a bed whose keywords name neither set (a cryo pod, a hospital bed, an ambush or
/// creature sleeping place): the seat path then has no lying clip for it. A bed that names both is a raised
/// bed; no vanilla record does.
pub fn sleep_surface<'a>(
    sleep_furniture: bool,
    keyword_editor_ids: impl IntoIterator<Item = &'a str>,
) -> Option<SleepSurface> {
    if !sleep_furniture {
        return None;
    }
    let (mut bed, mut floor) = (false, false);
    for editor_id in keyword_editor_ids {
        bed |= BED_KEYWORDS.iter().any(|word| word.eq_ignore_ascii_case(editor_id));
        floor |= FLOOR_BED_KEYWORDS.iter().any(|word| word.eq_ignore_ascii_case(editor_id));
    }
    match (bed, floor) {
        (true, _) => Some(SleepSurface::Bed),
        (false, true) => Some(SleepSurface::Floor),
        (false, false) => None,
    }
}

impl FurnitureMarkers {
    /// The `Furniture` component these markers resolve to, or `None` when the furniture is no seat, bed or
    /// lean (a work station, a power armor frame: [`FurnitureMarkerKind::Other`]) or authors no marker.
    ///
    /// Offsets convert to renderer Y-up like a mesh marker's; the heading stays in Gamebryo source space
    /// (`FurnitureMarker::heading_z_radians`). `animation_type` is the Skyrim+ value the kind implies (1 Sit,
    /// 2 Sleep, 4 Lean), so a consumer reading either field sees one answer.
    pub fn furniture<'a>(&self, keyword_editor_ids: impl IntoIterator<Item = &'a str>) -> Option<Furniture> {
        if self.markers.is_empty() {
            return None;
        }
        let (kind, animation_type) = match furniture_marker_kind(self.sleep_furniture, keyword_editor_ids) {
            FurnitureMarkerKind::Sit => (FurnitureMarkerKind::Sit, 1),
            FurnitureMarkerKind::Sleep => (FurnitureMarkerKind::Sleep, 2),
            FurnitureMarkerKind::Lean => (FurnitureMarkerKind::Lean, 4),
            FurnitureMarkerKind::Other => return None,
        };
        Some(Furniture {
            markers: self
                .markers
                .iter()
                .map(|marker| FurnitureMarker {
                    local_offset: zup_to_yup_pos(marker.offset),
                    heading_z_radians: Some(marker.rotation_z),
                    animation_type,
                    kind,
                })
                .collect(),
        })
    }

    /// The [`SleepSurface`] of these markers' furniture: [`sleep_surface`] over the record's `MNAM` flag, `None`
    /// when the record authors no marker (then [`Self::furniture`] attaches nothing for a lying actor either).
    pub fn sleep_surface<'a>(&self, keyword_editor_ids: impl IntoIterator<Item = &'a str>) -> Option<SleepSurface> {
        if self.markers.is_empty() {
            return None;
        }
        sleep_surface(self.sleep_furniture, keyword_editor_ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::records::test_support::sub;

    /// `[x, y, z, rotation, keyword]` as the 20 bytes every version starts an entry with.
    fn entry(x: f32, y: f32, z: f32, rotation: f32, keyword: u32) -> Vec<u8> {
        [x, y, z, rotation].iter().flat_map(|f| f.to_le_bytes()).chain(keyword.to_le_bytes()).collect()
    }

    /// `NpcBenchHighTechMetalBenchSit01` (`Fallout4.esm` 0x00051C9B, form version 131): one marker two units
    /// behind the origin, turned a quarter circle, with the entry types `0xFD` and no keyword.
    fn bench_subs() -> Vec<SubRecord> {
        let mut snam = entry(-2.0, 0.0, 0.0, std::f32::consts::FRAC_PI_2, 0);
        snam.extend_from_slice(&[0xFD, 0xFF, 0xFF, 0xFF]);
        vec![sub(b"MNAM", 0x4000_0001u32.to_le_bytes()), sub(b"SNAM", snam)]
    }

    #[test]
    fn a_fallout_4_furn_decodes_its_marker_offset_rotation_keyword_and_entry_types() {
        let decoded = parse_furniture_markers(&bench_subs(), 131, &None);
        assert!(!decoded.sleep_furniture);
        assert_eq!(
            decoded.markers,
            vec![FurnitureMarkerParams {
                offset: [-2.0, 0.0, 0.0],
                rotation_z: std::f32::consts::FRAC_PI_2,
                keyword: 0,
                entry_types: Some(0xFD),
                exit_types: None,
            }]
        );
    }

    /// `WorkshopNpcBedVaultLay01DblNoEdit` (`Fallout4.esm` 0x00249040): a double bed, two markers 45 units
    /// apart, with the `MNAM` sleep flag set.
    #[test]
    fn a_bed_decodes_every_marker_and_the_sleep_flag() {
        let mut snam = entry(15.0, 0.0, 0.0, std::f32::consts::FRAC_PI_2, 0);
        snam.extend_from_slice(&[228, 255, 255, 255]);
        snam.extend(entry(-30.0, 0.0, 0.0, std::f32::consts::FRAC_PI_2, 0));
        snam.extend_from_slice(&[232, 255, 255, 255]);
        let subs = [sub(b"MNAM", 0x8800_0003u32.to_le_bytes()), sub(b"SNAM", snam)];
        let decoded = parse_furniture_markers(&subs, 131, &None);
        assert!(decoded.sleep_furniture);
        let offsets: Vec<f32> = decoded.markers.iter().map(|marker| marker.offset[0]).collect();
        assert_eq!(offsets, [15.0, -30.0]);
        assert_eq!(decoded.markers[1].entry_types, Some(232));
    }

    /// `TrailerParentsAtCrib` (`Fallout4.esm` 0x001CFC52, form version 124): entries are 20 bytes before
    /// version 125 and carry no entry types; the second marker names a keyword.
    #[test]
    fn a_record_before_form_version_125_reads_twenty_byte_entries() {
        let mut snam = entry(0.0, 0.0, 0.0, 0.0, 0);
        snam.extend(entry(40.769, 67.302, 0.0, -std::f32::consts::FRAC_PI_2, 1_699_289));
        let decoded = parse_furniture_markers(&[sub(b"SNAM", snam)], 124, &None);
        assert_eq!(decoded.markers.len(), 2);
        assert_eq!(decoded.markers[1].keyword, 1_699_289);
        assert_eq!(decoded.markers[1].rotation_z, -std::f32::consts::FRAC_PI_2);
        assert!(decoded.markers.iter().all(|marker| marker.entry_types.is_none()));
    }

    /// `NPCInvCrowdCouchSit_Free` (`Starfield.esm` 0x00016AE4, form version 581): 28-byte entries, entry and
    /// exit types both `0xED`.
    #[test]
    fn a_starfield_furn_reads_twenty_eight_byte_entries_with_exit_types() {
        let mut snam = entry(0.0, 0.05, 0.0, 0.0, 0);
        snam.extend_from_slice(&[0xED, 0xFF, 0xFF, 0xFF, 0xED, 0xFF, 0xFF, 0xFF]);
        let decoded = parse_furniture_markers(&[sub(b"SNAM", snam)], 581, &None);
        assert_eq!(decoded.markers.len(), 1);
        assert_eq!(decoded.markers[0].offset, [0.0, 0.05, 0.0]);
        assert_eq!(decoded.markers[0].entry_types, Some(0xED));
        assert_eq!(decoded.markers[0].exit_types, Some(0xED));
    }

    #[test]
    fn a_ragged_snam_yields_no_markers_and_a_furn_without_one_yields_none() {
        let mut ragged = entry(1.0, 2.0, 3.0, 0.0, 0);
        ragged.extend_from_slice(&[0xFF; 6]);
        assert!(parse_furniture_markers(&[sub(b"SNAM", &ragged)], 131, &None).markers.is_empty());
        assert_eq!(parse_furniture_markers(&[], 131, &None), FurnitureMarkers::default());
    }

    #[test]
    fn the_marker_keyword_goes_through_the_load_order_remap() {
        let remap = Some(FormIdRemap::regular(2, vec![5]));
        let mut snam = entry(0.0, 0.0, 0.0, 0.0, 0x0000_1234);
        snam.extend_from_slice(&[0xFF; 4]);
        let decoded = parse_furniture_markers(&[sub(b"SNAM", snam)], 131, &remap);
        assert_eq!(decoded.markers[0].keyword, 0x0500_1234);
    }

    #[test]
    fn the_sleep_flag_makes_a_bed_and_a_seat_keyword_makes_a_seat() {
        assert_eq!(furniture_marker_kind(true, ["AnimFurnChairSitAnims"]), FurnitureMarkerKind::Sleep);
        assert_eq!(
            furniture_marker_kind(false, ["FurnitureClassRelaxation", "animfurnchairsitanims"]),
            FurnitureMarkerKind::Sit
        );
        assert_eq!(furniture_marker_kind(false, ["AnimFurnWallLean"]), FurnitureMarkerKind::Lean);
        assert_eq!(furniture_marker_kind(false, ["AnimFurnChair"]), FurnitureMarkerKind::Sit);
        // A work station, a power armor frame and a furniture with no keyword are no seat.
        assert_eq!(furniture_marker_kind(false, ["AnimFurnWorkbenchArmorA"]), FurnitureMarkerKind::Other);
        assert_eq!(furniture_marker_kind(false, ["FurnitureTypePowerArmor"]), FurnitureMarkerKind::Other);
        assert_eq!(furniture_marker_kind(false, []), FurnitureMarkerKind::Other);
    }

    #[test]
    fn a_bench_resolves_to_a_sit_marker_in_renderer_space() {
        let decoded = parse_furniture_markers(&bench_subs(), 131, &None);
        let furniture = decoded.furniture(["AnimFurnChairSitAnims", "FurnitureClassRelaxation"]).expect("a seat");
        assert_eq!(furniture.markers.len(), 1);
        let marker = &furniture.markers[0];
        assert_eq!(marker.kind, FurnitureMarkerKind::Sit);
        assert_eq!(marker.animation_type, 1);
        // Z-up (-2, 0, 0) is Y-up (-2, 0, -0): the up axis is untouched and +Y flips to -Z.
        assert_eq!(marker.local_offset[0], -2.0);
        assert_eq!(marker.local_offset[1], 0.0);
        assert_eq!(marker.heading_z_radians, Some(std::f32::consts::FRAC_PI_2));
    }

    #[test]
    fn a_bed_resolves_every_marker_to_sleep() {
        let mut snam = entry(15.0, 0.0, 0.0, 0.0, 0);
        snam.extend_from_slice(&[228, 255, 255, 255]);
        snam.extend(entry(-30.0, 0.0, 0.0, 0.0, 0));
        snam.extend_from_slice(&[232, 255, 255, 255]);
        let subs = [sub(b"MNAM", 0x8800_0003u32.to_le_bytes()), sub(b"SNAM", snam)];
        let furniture = parse_furniture_markers(&subs, 131, &None).furniture(["IsSleepFurniture"]).expect("a bed");
        assert_eq!(furniture.markers.len(), 2);
        assert!(furniture.markers.iter().all(|marker| marker.kind == FurnitureMarkerKind::Sleep && marker.animation_type == 2));
    }

    /// `BoSPowerArmorFurniturePaladinDanseX01` (`Fallout4.esm` 0x0022B5E5): two markers, the second keyed to
    /// the battery insert; a power armor frame is no seat, so it attaches nothing.
    #[test]
    fn a_work_station_attaches_no_furniture() {
        let mut snam = entry(0.0, 0.0, 0.0, 0.0, 0);
        snam.extend_from_slice(&[0xFF; 4]);
        snam.extend(entry(0.0, -75.813, 0.0, 0.0, 376_232));
        snam.extend_from_slice(&[0xFF; 4]);
        let subs = [sub(b"MNAM", 0x4000_0003u32.to_le_bytes()), sub(b"SNAM", snam)];
        let decoded = parse_furniture_markers(&subs, 131, &None);
        assert_eq!(decoded.markers.len(), 2);
        assert!(decoded.furniture(["FurnitureTypePowerArmor", "FurnitureCantWait"]).is_none());
    }

    /// The two mattress keywords pick the surface of a bed (`WorkshopNpcBedVaultLay01DblNoEdit` names
    /// `AnimFurnBedAnims`, `WorkshopNpcBedGroundSleep01NoEdit` `AnimFurnFloorBedAnims`); case does not matter.
    #[test]
    fn a_beds_mattress_keyword_picks_its_surface() {
        assert_eq!(sleep_surface(true, ["IsSleepFurniture", "AnimFurnBedAnims"]), Some(SleepSurface::Bed));
        assert_eq!(sleep_surface(true, ["animfurnfloorbedanims"]), Some(SleepSurface::Floor));
        assert_eq!(sleep_surface(true, ["AnimFurnFloorBedAnims", "AnimFurnBedAnims"]), Some(SleepSurface::Bed));
    }

    /// A cryo pod or an ambush bed is flagged a bed but names neither mattress; a chair that happens to carry
    /// the keyword (no vanilla one does) is no bed, so the flag gates the answer.
    #[test]
    fn a_bed_without_a_mattress_keyword_and_a_non_bed_have_no_surface() {
        assert_eq!(sleep_surface(true, ["AnimFurnCryoPodFurniture"]), None);
        assert_eq!(sleep_surface(true, []), None);
        assert_eq!(sleep_surface(false, ["AnimFurnBedAnims"]), None);
    }

    /// A record that authors no marker has no bed to lie on, whatever its flag and keywords say.
    #[test]
    fn a_furn_with_no_marker_has_no_surface() {
        let subs = [sub(b"MNAM", 0x8000_0000u32.to_le_bytes())];
        assert_eq!(parse_furniture_markers(&subs, 131, &None).sleep_surface(["AnimFurnBedAnims"]), None);
        let mut snam = entry(0.0, 0.0, 0.0, 0.0, 0);
        snam.extend_from_slice(&[228, 255, 255, 255]);
        let subs = [sub(b"MNAM", 0x8800_0003u32.to_le_bytes()), sub(b"SNAM", snam)];
        assert_eq!(parse_furniture_markers(&subs, 131, &None).sleep_surface(["AnimFurnBedAnims"]), Some(SleepSurface::Bed));
    }
}
