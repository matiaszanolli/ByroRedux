//! Map markers (M47.2): `AddToMap` and the reads of a marker's state.
//!
//! The CK *ObjectReference Script*: `AddToMap(abFastTravel)` "adds this
//! reference (which must be a map marker) to the player's map, optionally
//! making it available for fast-travel"; `IsMapMarkerVisible` / 
//! `CanFastTravelToMarker` read it back. A marker's starting state is its
//! REFR `FNAM` flags (`0x01` Visible, `0x02` Can Travel To — xEdit's *Map
//! Marker* block): [`AuthoredMapMarkers`], rebuilt from the load order every
//! boot. Scripted additions are [`MapMarkers`], keyed by reference FormID and
//! saved. A marker is visible (or a travel target) when either says so.

use std::collections::HashSet;

use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::world::World;
use byroredux_plugin::esm::records::EsmIndex;

/// Markers scripts added to the map. Saved.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "save", derive(serde::Serialize, serde::Deserialize))]
pub struct MapMarkers {
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::vec"))]
    visible: HashSet<u32>,
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::vec"))]
    fast_travel: HashSet<u32>,
    /// Starfield's `SetMarkerVisibleOnStarMap(abVisible)`: markers a script made visible on
    /// the star map (the game's `ObjectReference.pex` declares the native with no body; the
    /// meaning is the name's, and nothing reads it yet - there is no star map).
    #[cfg_attr(feature = "save", serde(with = "byroredux_core::stable_form_id::vec"))]
    star_map_visible: HashSet<u32>,
}

impl Resource for MapMarkers {}

impl MapMarkers {
    /// Whether a script made `marker` visible on the map.
    pub fn is_visible(&self, marker: u32) -> bool {
        self.visible.contains(&marker)
    }

    /// Every marker a script made visible on the map.
    pub fn visible_markers(&self) -> Vec<u32> {
        self.visible.iter().copied().collect()
    }

    /// `SetMarkerVisibleOnStarMap`.
    pub fn set_star_map_visible(&mut self, marker: u32, visible: bool) {
        if visible {
            self.star_map_visible.insert(marker);
        } else {
            self.star_map_visible.remove(&marker);
        }
    }

    pub fn is_star_map_visible(&self, marker: u32) -> bool {
        self.star_map_visible.contains(&marker)
    }

    /// Whether a script made `marker` a fast-travel target.
    pub fn is_fast_travel(&self, marker: u32) -> bool {
        self.fast_travel.contains(&marker)
    }

    /// `AddToMap`: visible, and a travel target when asked. A `false` never
    /// takes travel away.
    pub fn add(&mut self, marker: u32, fast_travel: bool) {
        self.visible.insert(marker);
        if fast_travel {
            self.fast_travel.insert(marker);
        }
    }
}

/// The markers the load order authors visible / travelable.
/// `NOT_SAVED_BY_DESIGN`: rebuilt from the REFR flags every boot.
#[derive(Debug, Default, Clone)]
pub struct AuthoredMapMarkers {
    visible: HashSet<u32>,
    fast_travel: HashSet<u32>,
    /// Every map marker reference, whatever its starting flags.
    all: HashSet<u32>,
    /// The markers flagged "Show All" Hidden (`0x04`): `ShowAllMapMarkers` leaves them alone unless asked.
    show_all_hidden: HashSet<u32>,
}

impl Resource for AuthoredMapMarkers {}

impl AuthoredMapMarkers {
    pub fn from_index(index: &EsmIndex) -> Self {
        let mut markers = Self::default();
        let cells = index
            .cells
            .cells
            .values()
            .chain(index.cells.exterior_cells.values().flat_map(|grid| grid.values()))
            .chain(index.cells.worldspace_persistent_cells.values());
        for placed in cells.flat_map(|cell| cell.references.iter()) {
            let Some(flags) = placed.map_marker else {
                continue;
            };
            markers.all.insert(placed.form_id);
            if flags & 0x04 != 0 {
                markers.show_all_hidden.insert(placed.form_id);
            }
            if flags & 0x01 != 0 {
                markers.visible.insert(placed.form_id);
            }
            if flags & 0x02 != 0 {
                markers.fast_travel.insert(placed.form_id);
            }
        }
        markers
    }
}

/// `ShowAllMapMarkers 1 <travel> <hidden>` (GECK, geckwiki): every map marker the load order places joins the map,
/// travelable when `travel` (a marker that already can be stays so), the ones flagged "Show All" Hidden left out
/// unless `include_hidden`. Returns how many markers it showed. The `0` form, which turns markers off, needs a
/// way to take away what a marker's own flags show, which the state here has none for.
pub fn show_all_map_markers(world: &World, travel: bool, include_hidden: bool) -> usize {
    let markers: Vec<u32> = world
        .try_resource::<AuthoredMapMarkers>()
        .map(|authored| {
            let mut shown: Vec<u32> =
                authored.all.iter().copied().filter(|marker| include_hidden || !authored.show_all_hidden.contains(marker)).collect();
            shown.sort_unstable();
            shown
        })
        .unwrap_or_default();
    if let Some(mut scripted) = world.try_resource_mut::<MapMarkers>() {
        for &marker in &markers {
            scripted.add(marker, travel);
        }
    }
    markers.len()
}

/// Whether `marker` is on the map. Each guard is released before the next.
pub fn map_marker_visible(world: &World, marker: u32) -> bool {
    let scripted = world
        .try_resource::<MapMarkers>()
        .is_some_and(|markers| markers.visible.contains(&marker));
    scripted
        || world
            .try_resource::<AuthoredMapMarkers>()
            .is_some_and(|markers| markers.visible.contains(&marker))
}

/// Whether the player can fast-travel to `marker`.
pub fn map_marker_fast_travel(world: &World, marker: u32) -> bool {
    let scripted = world
        .try_resource::<MapMarkers>()
        .is_some_and(|markers| markers.fast_travel.contains(&marker));
    scripted
        || world
            .try_resource::<AuthoredMapMarkers>()
            .is_some_and(|markers| markers.fast_travel.contains(&marker))
}

/// Install the load order's [`AuthoredMapMarkers`]; returns how many start
/// visible.
pub fn install_map_markers(world: &mut World, index: &EsmIndex) -> usize {
    let markers = AuthoredMapMarkers::from_index(index);
    let count = markers.visible.len();
    world.insert_resource(markers);
    world.init_resource::<MapMarkers>();
    count
}

/// #6705 — this subsystem's saved column(s). Called by the binary's `build_save_registry` in its
/// row order (the schema fingerprint is order-sensitive).
#[cfg(feature = "save")]
pub fn register_saved(registry: &mut byroredux_save::SaveRegistry) {
    // M47.2 — script AddToMap (discovered / fast-travel markers).
    registry.register_resource::<MapMarkers>("MapMarkers");
}

/// #6706 — this subsystem's world setup, owned here instead of the crate's `register` hub.
pub fn install(world: &mut byroredux_core::ecs::World) {
    // M47.2 — scripted AddToMap (saved).
    world.init_resource::<MapMarkers>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authored_flags_and_scripted_adds_combine() {
        use byroredux_plugin::esm::cell::{CellData, PlacedRef, PlacedRefExtra};
        let mut index = EsmIndex::default();
        let marker = |form_id, flags| {
            PlacedRef::at(form_id, 0x10, [0.0; 3], [0.0; 3]).with_extra(PlacedRefExtra {
                map_marker: Some(flags),
                ..Default::default()
            })
        };
        index.cells.worldspace_persistent_cells.insert(
            "tamriel".into(),
            CellData {
                references: vec![marker(0xA, 0x03), marker(0xB, 0x00), marker(0xC, 0x01)],
                ..Default::default()
            },
        );
        let mut world = World::new();
        install_map_markers(&mut world, &index);
        assert!(map_marker_visible(&world, 0xA) && map_marker_fast_travel(&world, 0xA));
        assert!(!map_marker_visible(&world, 0xB));
        assert!(map_marker_visible(&world, 0xC) && !map_marker_fast_travel(&world, 0xC));

        world.resource_mut::<MapMarkers>().add(0xB, false);
        assert!(map_marker_visible(&world, 0xB) && !map_marker_fast_travel(&world, 0xB));
        world.resource_mut::<MapMarkers>().add(0xC, true);
        assert!(map_marker_fast_travel(&world, 0xC));
    }

    /// #7831 — `ShowAllMapMarkers 1 0 0` (the Explorer perk) shows every marker but the "Show All" Hidden ones, and
    /// takes no travel; `1 1 1` shows those too and makes them all travelable. A marker that already travels keeps it.
    #[test]
    fn show_all_map_markers_skips_the_hidden_flag_and_travel_follows_its_argument() {
        use byroredux_plugin::esm::cell::{CellData, PlacedRef, PlacedRefExtra};
        let mut index = EsmIndex::default();
        let marker = |form_id, flags| {
            PlacedRef::at(form_id, 0x10, [0.0; 3], [0.0; 3]).with_extra(PlacedRefExtra {
                map_marker: Some(flags),
                ..Default::default()
            })
        };
        // 0xA ordinary, 0xB flagged Show All Hidden, 0xC already travelable, 0xD no marker at all.
        index.cells.worldspace_persistent_cells.insert(
            "mojave".into(),
            CellData { references: vec![marker(0xA, 0x00), marker(0xB, 0x04), marker(0xC, 0x03), PlacedRef::at(0xD, 0x10, [0.0; 3], [0.0; 3])], ..Default::default() },
        );
        let mut world = World::new();
        install_map_markers(&mut world, &index);
        assert_eq!(show_all_map_markers(&world, false, false), 2, "0xA and 0xC; the hidden one is left");
        assert!(map_marker_visible(&world, 0xA) && !map_marker_fast_travel(&world, 0xA));
        assert!(!map_marker_visible(&world, 0xB));
        assert!(map_marker_fast_travel(&world, 0xC), "travel already on stays on");
        assert!(!map_marker_visible(&world, 0xD), "not a marker");
        assert_eq!(show_all_map_markers(&world, true, true), 3);
        assert!(map_marker_visible(&world, 0xB) && map_marker_fast_travel(&world, 0xA) && map_marker_fast_travel(&world, 0xB));
    }
}
