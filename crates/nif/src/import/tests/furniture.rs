//! Furniture marker extraction tests (`BSFurnitureMarker`,
//! `FurniturePosition`) — M41.5 Phase B.

use super::super::*;

use super::{make_tri_shape_data, scene_from_blocks};

// ── M41.5 Phase B — furniture marker extraction ───────────────────────

#[test]
fn imported_furniture_marker_modern_keeps_heading_and_anim_type() {
    use crate::blocks::extra_data::{FurniturePosition, FurniturePositionData};
    let pos = FurniturePosition {
        offset: [1.0, 2.0, 3.0],
        data: FurniturePositionData::Modern {
            heading: std::f32::consts::FRAC_PI_2,
            animation_type: 1, // Sit
            entry_properties: 0,
        },
    };
    let m = imported_furniture_marker(&pos);
    // zup_to_yup_pos([x, y, z]) = [x, z, -y].
    assert_eq!(m.offset, [1.0, 3.0, -2.0]);
    assert_eq!(m.heading_z_radians, Some(std::f32::consts::FRAC_PI_2));
    assert_eq!(m.animation_type, 1);
}

#[test]
fn imported_furniture_marker_legacy_defers_heading() {
    use crate::blocks::extra_data::{FurniturePosition, FurniturePositionData};
    let pos = FurniturePosition {
        offset: [0.0, -4.0, 0.0],
        data: FurniturePositionData::Legacy {
            orientation: 3,
            position_ref_1: 1,
            position_ref_2: 1,
        },
    };
    let m = imported_furniture_marker(&pos);
    assert_eq!(m.offset, [0.0, 0.0, 4.0]);
    // Legacy ushort orientation has no verified radian mapping → deferred.
    assert_eq!(m.heading_z_radians, None);
    // `furnituremarker01` is a bed: 1 - 10 are beds (CS GetFurnitureMarkerID).
    assert_eq!(m.animation_type, 2);
}

/// Oblivion / FO3 / FNV say what a position is by the `furnituremarkerXX` it refers to. 1 - 10 are beds; 19, 20 and
/// 22 select wall-lean, child-at-bar and work-station idles, so none of them is a seat (AIP-SEAT-002); every other
/// number keeps the Sit default (0).
#[test]
fn legacy_marker_numbers_separate_beds_leans_and_work_spots_from_seats() {
    use crate::blocks::extra_data::{FurniturePosition, FurniturePositionData};
    let kind = |position_ref: u8| {
        imported_furniture_marker(&FurniturePosition {
            offset: [0.0; 3],
            data: FurniturePositionData::Legacy { orientation: 0, position_ref_1: position_ref, position_ref_2: position_ref },
        })
        .animation_type
    };
    for bed in [1, 2, 3, 4, 5, 6, 10] {
        assert_eq!(kind(bed), 2, "furnituremarker{bed:02} is a bed");
    }
    for seat in [0, 11, 12, 14, 15, 16, 17, 18, 21, 23, 26] {
        assert_eq!(kind(seat), 0, "furnituremarker{seat:02} takes the Sit default");
    }
    assert_eq!(kind(19), 4, "furnituremarker19 is a wall lean");
    for work in [20, 22] {
        assert_eq!(kind(work), ANIMATION_TYPE_OTHER, "furnituremarker{work:02} is no seat");
    }
}

#[test]
fn extract_furniture_markers_scans_block_and_lifts_all_positions() {
    use crate::blocks::extra_data::{BsFurnitureMarker, FurniturePosition, FurniturePositionData};
    let marker = BsFurnitureMarker {
        type_name: "BSFurnitureMarker",
        name: None,
        positions: vec![
            FurniturePosition {
                offset: [1.0, 0.0, 0.0],
                data: FurniturePositionData::Modern {
                    heading: 0.0,
                    animation_type: 1,
                    entry_properties: 0,
                },
            },
            FurniturePosition {
                offset: [0.0, 1.0, 0.0],
                data: FurniturePositionData::Modern {
                    heading: 1.0,
                    animation_type: 2,
                    entry_properties: 0,
                },
            },
        ],
    };
    let scene = scene_from_blocks(vec![Box::new(marker)]);
    let out = extract_furniture_markers(&scene);
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].animation_type, 1);
    assert_eq!(out[1].animation_type, 2);
    // Second position's Y-up offset: [0,1,0] → [0,0,-1].
    assert_eq!(out[1].offset, [0.0, 0.0, -1.0]);
}

#[test]
fn extract_furniture_markers_empty_for_non_furniture_scene() {
    let scene = scene_from_blocks(vec![Box::new(make_tri_shape_data())]);
    assert!(extract_furniture_markers(&scene).is_empty());
}
