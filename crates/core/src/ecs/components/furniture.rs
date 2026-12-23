//! `Furniture` — sit / sleep / lean entry markers lifted from a
//! `BSFurnitureMarker` block on a furniture mesh (chairs, benches, beds,
//! wall-lean spots, workbenches).
//!
//! Where the marker data lives depends on the game. Oblivion through Skyrim
//! author it in the furniture *NIF*: the importer parses `BSFurnitureMarker`
//! / `FurniturePosition` and this component surfaces those positions to the
//! runtime — the foundation an actor uses to seat itself (M41.5 Phase C,
//! gated on an AI/linked-ref assignment signal). Fallout 4 and Starfield
//! author it on the `FURN` record's `SNAM` instead (AIP-SEAT-007,
//! `EsmIndex::authored_furniture`), which replaces the mesh's markers at
//! placement (`stamp_authored_furniture`).
//!
//! Attaching this component does NOT change how the furniture renders —
//! it still draws as its static mesh. It only makes the entry positions
//! queryable. `SparseSetStorage` because only furniture entities carry it.

use crate::ecs::sparse_set::SparseSetStorage;
use crate::ecs::storage::Component;

/// Resolved sit/sleep/lean/other discriminant for a [`FurnitureMarker`],
/// computed once at the translate boundary (`furniture_component` in
/// `byroredux::cell_loader::references::attach`) instead of being
/// re-derived by gameplay consumers from `heading_z_radians`'s presence
/// (#2010 / NIFAL-D4-01 no-leak fix).
///
/// Skyrim+ `AnimationType` maps directly. Legacy Oblivion/FO3/FNV markers
/// author no `AnimationType` at all — the position kind is implied by the
/// referenced `furnituremarkerXX.nif`. The importer
/// (`legacy_marker_animation_type`) reads that number: 1..=10 are
/// [`Sleep`](Self::Sleep), 19 is [`Lean`](Self::Lean), 20 and 22 are
/// [`Other`](Self::Other), and the rest take [`Sit`](Self::Sit).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub enum FurnitureMarkerKind {
    Sit,
    Sleep,
    Lean,
    /// A position no seating or sleeping procedure takes: a work station or a child's place at a bar. It stays in
    /// the list so marker indices keep matching the mesh.
    Other,
}

/// One furniture entry position — where an actor sits, sleeps, or leans.
///
/// Lifted from a `BSFurnitureMarker` `FurniturePosition`. The offset is
/// converted to renderer Y-up at import (like `BSBound` / attach points);
/// it is **entity-local** and composes with the furniture entity's world
/// `GlobalTransform` when an actor is seated.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct FurnitureMarker {
    /// Entry position, renderer Y-up, local to the furniture entity.
    pub local_offset: [f32; 3],
    /// Facing yaw about the Gamebryo up-axis (+Z) in radians, when the
    /// source provides one. `Some` on Skyrim+/FO4 — the
    /// `BSFurnitureMarker` `Heading` field, which nif.xml documents as
    /// "rotation around z-axis in radians". `None` on Oblivion/FO3/FNV,
    /// whose ushort `Orientation` field instead indexes a
    /// `furnituremarkerXX.nif` variant with no documented radian mapping.
    ///
    /// Kept in **source (Gamebryo)** space deliberately: the renderer-
    /// facing conversion (and the legacy orientation→facing mapping) is
    /// derived and *visually validated* when Phase C actually seats an
    /// actor — a wrong facing is immediately visible, so it is resolved
    /// against real data then, not guessed here.
    pub heading_z_radians: Option<f32>,
    /// Skyrim+ `AnimationType`: `1` = Sit, `2` = Sleep, `4` = Lean (nif.xml; `3` is undocumented and unused).
    /// The Oblivion/FO3/FNV path carries no AnimationType field (the
    /// position kind is implied by the referenced `furnituremarkerXX.nif`),
    /// so the importer writes one from that number: `2` for a bed (1 - 10),
    /// `4` for a wall lean (19), `u16::MAX` for 20 and 22, which are no seat,
    /// and `0` for everything else. Kept alongside
    /// the resolved [`kind`](Self::kind) field.
    pub animation_type: u16,
    /// Resolved sit/sleep/lean/other discriminant — see [`FurnitureMarkerKind`].
    pub kind: FurnitureMarkerKind,
}

/// Sit / sleep / lean entry markers on a furniture entity.
///
/// Empty `markers` means the NIF authored a `BSFurnitureMarker` with zero
/// positions (unusual). Distinct from "no `Furniture` component", which
/// means the NIF carried no `BSFurnitureMarker` block at all.
#[derive(Debug, Clone, Default)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub struct Furniture {
    pub markers: Vec<FurnitureMarker>,
}

impl Component for Furniture {
    type Storage = SparseSetStorage<Self>;
}

impl Furniture {
    /// Number of entry markers.
    #[inline]
    pub fn len(&self) -> usize {
        self.markers.len()
    }

    /// True when the furniture authored a marker block with no positions.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.markers.is_empty()
    }
}

/// How high a bed's mattress sits, which picks the lying-down animation set its sleepers play (Fallout 4:
/// the human race's Furniture-role subgraph for the `AnimFurnBedAnims` keyword is `SleepBed`, for
/// `AnimFurnFloorBedAnims` it is `FloorBed`). The clips carry the mattress height in the pelvis: the same
/// lying pose sits 52.49 units above the sleeper's root on a bed and 18.96 on a floor mattress, so a sleeper
/// needs the set its bed names. A bed whose keywords name neither carries no `SleepSurface`, and its sleepers
/// fall back to the sit pose (the v0 approximation).
///
/// Stamped on a placed furniture by `stamp_authored_furniture` from the base record's keywords
/// (`EsmIndex::authored_sleep_surface`); read by the seat path to choose the enter clip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "inspect", derive(serde::Serialize, serde::Deserialize))]
pub enum SleepSurface {
    /// A raised bed or cot (`AnimFurnBedAnims`).
    Bed,
    /// A mattress, sleeping bag or bedroll on the floor (`AnimFurnFloorBedAnims`).
    Floor,
}

impl Component for SleepSurface {
    type Storage = SparseSetStorage<Self>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn furniture_default_is_empty() {
        let f = Furniture::default();
        assert!(f.is_empty());
        assert_eq!(f.len(), 0);
    }

    #[test]
    fn furniture_holds_markers() {
        let f = Furniture {
            markers: vec![
                FurnitureMarker {
                    local_offset: [1.0, 0.0, -2.0],
                    heading_z_radians: Some(std::f32::consts::FRAC_PI_2),
                    animation_type: 1,
                    kind: FurnitureMarkerKind::Sit,
                },
                FurnitureMarker {
                    local_offset: [0.0, 0.0, 0.0],
                    heading_z_radians: None,
                    animation_type: 0,
                    kind: FurnitureMarkerKind::Sit,
                },
            ],
        };
        assert_eq!(f.len(), 2);
        assert_eq!(f.markers[0].animation_type, 1);
        assert!(f.markers[1].heading_z_radians.is_none());
    }
}
