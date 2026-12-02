//! CAMS and CPTH as defined in xEdit's FO3, FNV and FO4 record layouts.

use super::common::{read_string_sub, remap_fid};
use super::condition::{ConditionList, push_ctda};
use crate::esm::reader::{FormIdRemap, SubRecord};
use byroredux_core::bytes::{le_f32_at, le_u32_at};

#[derive(Debug, Clone)]
pub struct CameraShotRecord {
    pub form_id: u32,
    pub editor_id: String,
    pub model_path: Option<String>,
    pub data: Option<CameraShotData>,
    pub imagespace_modifier: Option<u32>,
    /// Fallout 4 also permits conditions on an individual shot.
    pub conditions: ConditionList,
    pub malformed_conditions: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct CameraShotData {
    pub action: u32,
    pub location: u32,
    pub target: u32,
    pub flags: u32,
    pub player_time_mult: f32,
    pub target_time_mult: f32,
    pub global_time_mult: f32,
    pub max_time: f32,
    pub min_time: f32,
    pub target_percent_between_actors: Option<f32>,
    pub near_target_distance: Option<f32>,
    pub location_spring: Option<f32>,
    pub target_spring: Option<f32>,
    pub rotation_offset: Option<[f32; 3]>,
}

#[derive(Debug, Clone)]
pub struct CameraPathRecord {
    pub form_id: u32,
    pub editor_id: String,
    pub parent: Option<u32>,
    pub previous: Option<u32>,
    /// FO3/FNV camera zoom enum or FO4 camera flags.
    pub zoom_or_flags: Option<u8>,
    pub shots: Vec<u32>,
    pub conditions: ConditionList,
    pub malformed_conditions: bool,
}

pub(crate) fn parse_cams(
    form_id: u32,
    subs: &[SubRecord],
    remap: &Option<FormIdRemap>,
) -> CameraShotRecord {
    let mut shot = CameraShotRecord {
        form_id,
        editor_id: read_string_sub(subs, b"EDID").unwrap_or_default(),
        model_path: read_string_sub(subs, b"MODL").filter(|path| !path.is_empty()),
        data: None,
        imagespace_modifier: None,
        conditions: Vec::new(),
        malformed_conditions: false,
    };
    for sub in subs {
        match &sub.sub_type {
            b"DATA" => shot.data = parse_camera_shot_data(&sub.data),
            b"MNAM" => shot.imagespace_modifier = form(le_u32_at(&sub.data, 0), remap),
            _ => {
                shot.malformed_conditions |=
                    push_camera_condition(sub, remap, &mut shot.conditions);
            }
        }
    }
    shot
}

fn parse_camera_shot_data(data: &[u8]) -> Option<CameraShotData> {
    let finite = |offset| le_f32_at(data, offset).filter(|value| value.is_finite());
    let rotation_offset = || Some([finite(52)?, finite(56)?, finite(60)?]);
    Some(CameraShotData {
        action: le_u32_at(data, 0)?,
        location: le_u32_at(data, 4)?,
        target: le_u32_at(data, 8)?,
        flags: le_u32_at(data, 12)?,
        player_time_mult: finite(16)?,
        target_time_mult: finite(20)?,
        global_time_mult: finite(24)?,
        max_time: finite(28)?,
        min_time: finite(32)?,
        target_percent_between_actors: finite(36),
        near_target_distance: finite(40),
        location_spring: finite(44),
        target_spring: finite(48),
        rotation_offset: rotation_offset(),
    })
}

pub(crate) fn parse_cpth(
    form_id: u32,
    subs: &[SubRecord],
    remap: &Option<FormIdRemap>,
) -> CameraPathRecord {
    let mut path = CameraPathRecord {
        form_id,
        editor_id: read_string_sub(subs, b"EDID").unwrap_or_default(),
        parent: None,
        previous: None,
        zoom_or_flags: None,
        shots: Vec::new(),
        conditions: Vec::new(),
        malformed_conditions: false,
    };
    for sub in subs {
        match &sub.sub_type {
            b"ANAM" => {
                path.parent = form(le_u32_at(&sub.data, 0), remap);
                path.previous = form(le_u32_at(&sub.data, 4), remap);
            }
            b"DATA" => path.zoom_or_flags = sub.data.first().copied(),
            b"SNAM" => path.shots.extend(form(le_u32_at(&sub.data, 0), remap)),
            _ => {
                path.malformed_conditions |=
                    push_camera_condition(sub, remap, &mut path.conditions);
            }
        }
    }
    path
}

fn form(raw: Option<u32>, remap: &Option<FormIdRemap>) -> Option<u32> {
    raw.map(|id| remap_fid(id, remap)).filter(|&id| id != 0)
}

/// Remember truncated restrictions so a future selector can decline the record.
fn push_camera_condition(
    sub: &SubRecord,
    remap: &Option<FormIdRemap>,
    conditions: &mut ConditionList,
) -> bool {
    let before = conditions.len();
    push_ctda(sub, remap, conditions);
    matches!(&sub.sub_type, b"CTDA" | b"CTDT") && conditions.len() == before
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::reader::{FormIdScheme, GlobalSlot};
    use crate::esm::records::test_support::{edid, modl, sub};

    #[test]
    fn vats_camera_shot_decodes_legacy_prefix_and_fo4_tail() {
        let mut data: Vec<u8> = [1u32, 2, 0, 0x09]
            .into_iter()
            .flat_map(u32::to_le_bytes)
            .collect();
        data.extend(
            [
                0.2f32, 0.4, 0.08, 2.5, 1.25, 40.0, 65.0, 2.0, 3.0, 10.0, 20.0, 30.0,
            ]
            .into_iter()
            .flat_map(f32::to_le_bytes),
        );
        let legacy = parse_cams(
            1,
            &[
                edid("CloseFollow"),
                modl("camera.nif"),
                sub(b"DATA", &data[..40]),
            ],
            &None,
        );
        assert_eq!(legacy.editor_id, "CloseFollow");
        assert_eq!(legacy.model_path.as_deref(), Some("camera.nif"));
        let shot = legacy.data.unwrap();
        assert_eq!(
            (shot.action, shot.location, shot.target, shot.flags),
            (1, 2, 0, 9)
        );
        assert_eq!(
            (
                shot.player_time_mult,
                shot.target_time_mult,
                shot.global_time_mult
            ),
            (0.2, 0.4, 0.08)
        );
        assert_eq!(
            (
                shot.max_time,
                shot.min_time,
                shot.target_percent_between_actors
            ),
            (2.5, 1.25, Some(40.0))
        );
        assert!(shot.rotation_offset.is_none());

        let fo4 = parse_cams(
            2,
            &[sub(b"DATA", &data), sub(b"MNAM", 7u32.to_le_bytes())],
            &None,
        );
        let shot = fo4.data.unwrap();
        assert_eq!(shot.near_target_distance, Some(65.0));
        assert_eq!(
            (shot.location_spring, shot.target_spring),
            (Some(2.0), Some(3.0))
        );
        assert_eq!(shot.rotation_offset, Some([10.0, 20.0, 30.0]));
        assert_eq!(fo4.imagespace_modifier, Some(7));
        assert!(parse_camera_shot_data(&data[..31]).is_none());
    }

    #[test]
    fn vats_camera_path_preserves_shot_order_and_remaps_links() {
        let remap = Some(FormIdRemap {
            plugin_slot: GlobalSlot::Regular(5),
            master_slots: vec![GlobalSlot::Regular(3)],
            scheme: FormIdScheme::Positional,
        });
        let mut condition = [0; 28];
        condition[8..12].copy_from_slice(&408u32.to_le_bytes());
        let path = parse_cpth(
            0x0500_0010,
            &[
                edid("Path"),
                sub(b"ANAM", [2, 0, 0, 0, 3, 0, 0, 1]),
                sub(b"DATA", [2]),
                sub(b"SNAM", 0x0100_000Au32.to_le_bytes()),
                sub(b"SNAM", 9u32.to_le_bytes()),
                sub(b"CTDA", condition),
                sub(b"CTDA", [0]),
            ],
            &remap,
        );
        assert_eq!(path.parent, Some(0x0300_0002));
        assert_eq!(path.previous, Some(0x0500_0003));
        assert_eq!(path.zoom_or_flags, Some(2));
        assert_eq!(path.shots, [0x0500_000A, 0x0300_0009]);
        assert_eq!(path.conditions[0].function_index, 408);
        assert!(path.malformed_conditions);
    }
}
