//! Digest of the record data a master parses to: every placed reference,
//! every terrain record and every decoded navmesh (MRS-IDX-005, A5;
//! `docs/prd/memory-residency.md` Phase 3).
//!
//! Phase 3 changes how these records are held, not what they hold. The digest
//! is what says so: it is taken before a change and after, and the two must be
//! equal on every wave 1 master.
//!
//! It hashes a *view* of each record, not the record's own `Debug` text, so a
//! change of layout (a field moved out of line, terrain stored encoded) keeps
//! the digest while a change of value moves it. [`view!`] destructures a
//! record with no `..`, so a field added to one stops the build until the view
//! names it, and the view lists each field once. A layout change edits the
//! view's reads, never its field names.
//!
//! The undecoded navmesh bodies MRS-IDX-001 removes are left out by taking the
//! index a default parse builds, which never holds them. Hashing is
//! [`structural_digest`], so a `HashMap` iterates in any order.

use std::fmt;

use super::cell::{CellData, LandscapeData, PlacedRef, PlacedRefExtra};
#[cfg(test)]
use super::cell::StoredLandscape;
use super::records::EsmIndex;
use super::structural_digest::structural_digest;

/// The digests of one parsed master, one per record family so a mismatch names
/// the family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordDigest {
    /// Every placed reference of every cell, in file order within its cell.
    pub placed_refs: u64,
    /// Every cell's terrain record.
    pub terrain: u64,
    /// Every decoded navmesh the index holds.
    pub navmeshes: u64,
}

impl fmt::Display for RecordDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "placed_refs={:016x} terrain={:016x} navmeshes={:016x}",
            self.placed_refs, self.terrain, self.navmeshes
        )
    }
}

/// Destructure `$value` with no `..` and print each field under its name.
/// `skip` names the fields the view leaves out: one it reads through another destructure, or a location
/// (`PlacedRef::source`) that is not content.
macro_rules! view {
    ($out:ident, $value:expr, $type:ident { $($field:ident),+ $(,)? } $(, skip $($skip:ident),+)?) => {
        let $type { $($field,)+ $($($skip: _,)+)? } = $value;
        $($out.field(stringify!($field), $field);)+
    };
}

struct RefView<'a>(&'a PlacedRef);

impl fmt::Debug for RefView<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct("PlacedRef");
        view!(out, self.0, PlacedRef {
            form_id,
            base_form_id,
            group_type,
            position,
            rotation,
            scale,
            parent_activate_only,
            open_by_default,
            initially_disabled,
            starts_dead,
            starts_unconscious,
            level_offset,
        }, skip extra, source);
        view!(
            out,
            self.0.extra(),
            PlacedRefExtra {
                merchant_container,
                enable_parent,
                reputation_ref,
                teleport,
                primitive,
                linked_refs,
                activate_parents,
                location_ref_types,
                rooms,
                portals,
                radius_override,
                teleport_message_ref,
                emissive_light_ref,
                material_swap_ref,
                layered_material_swap_refs,
                ownership,
                script_instance,
                lock,
                water_velocity,
                item_count,
                ragdoll_pose,
                map_marker,
                audio_marker,
                encounter_zone_form,
                texture_set_ref,
            }
        );
        out.finish()
    }
}

struct LandView<'a>(&'a LandscapeData);

impl fmt::Debug for LandView<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct("LandscapeData");
        view!(
            out,
            self.0,
            LandscapeData {
                heights,
                normals,
                vertex_colors,
                quadrants,
            }
        );
        out.finish()
    }
}

/// Where a cell sits in the index; the key of its entry in a digest.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum CellKey<'a> {
    Interior(&'a str),
    Exterior(&'a str, i32, i32),
    Persistent(&'a str),
}

fn cells(index: &EsmIndex) -> Vec<(CellKey<'_>, &CellData)> {
    let all = &index.cells;
    let mut out: Vec<_> = all
        .cells
        .iter()
        .map(|(id, cell)| (CellKey::Interior(id), cell))
        .chain(all.exterior_cells.iter().flat_map(|(world, grid)| {
            grid.iter()
                .map(move |(&(x, y), cell)| (CellKey::Exterior(world, x, y), cell))
        }))
        .chain(
            all.worldspace_persistent_cells
                .iter()
                .map(|(world, cell)| (CellKey::Persistent(world), cell)),
        )
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// Digest the records `index` holds. Take it from a default parse.
pub fn record_digest(index: &EsmIndex) -> RecordDigest {
    let cells = cells(index);
    let placed_refs: Vec<_> = cells
        .iter()
        .map(|(key, cell)| (key, index.cells.references_of(cell)))
        .collect();
    let placed_refs: Vec<_> = placed_refs
        .iter()
        .map(|(key, references)| (key, references.iter().map(RefView).collect::<Vec<_>>()))
        .collect();
    // Decoded for the digest: this holds a master's terrain decoded, as the index did.
    let terrain_values: Vec<_> = cells.iter().map(|(_, cell)| cell.terrain()).collect();
    let terrain: Vec<_> = cells
        .iter()
        .zip(&terrain_values)
        .map(|((key, _), land)| (key, land.as_deref().map(LandView)))
        .collect();
    RecordDigest {
        placed_refs: structural_digest(&placed_refs),
        terrain: structural_digest(&terrain),
        navmeshes: structural_digest(&index.navmeshes),
    }
}

/// What decoding every held placement again found (MRS-IDX-007, A12).
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LocatorParity {
    /// Placements the check decoded again.
    pub checked: usize,
    /// Placements with no source, which the locator cannot decode (a runtime object, a plugin parsed unbacked).
    pub unbacked: usize,
    /// Placements whose decoded copy differs from the one the walk read: their form IDs, the first ones.
    pub mismatched: Vec<u32>,
    /// How many differ, `mismatched` being capped.
    pub mismatch_count: usize,
    /// Placements whose record could not be decoded at all.
    pub failed: usize,
}

/// Decode every placement `index` holds again through the locator's decoders and compare it with the held one, by
/// the same view the record digest hashes. Take it from a parse that had a backing.
pub fn locator_parity(index: &EsmIndex) -> LocatorParity {
    let mut parity = LocatorParity::default();
    for (_, cell) in cells(index) {
        for held in &cell.references {
            let decoder = held
                .source
                .is_backed()
                .then(|| index.cells.plugin_sources.get(held.source.plugin as usize))
                .flatten()
                .and_then(Option::as_ref);
            let Some(decoder) = decoder else {
                parity.unbacked += 1;
                continue;
            };
            parity.checked += 1;
            match decoder.decode(held.source, held.group_type) {
                Ok(Some(again)) if structural_digest(&RefView(held)) == structural_digest(&RefView(&again)) => {}
                Ok(_) => {
                    parity.mismatch_count += 1;
                    if parity.mismatched.len() < 16 {
                        parity.mismatched.push(held.form_id);
                    }
                }
                Err(_) => parity.failed += 1,
            }
        }
    }
    parity
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::cell::TerrainQuadrant;

    fn index_with(refs: Vec<PlacedRef>, landscape: Option<LandscapeData>) -> EsmIndex {
        let mut index = EsmIndex::default();
        let cell = CellData {
            references: refs,
            landscape: landscape.map(StoredLandscape::decoded),
            ..CellData::default()
        };
        index.cells.cells.insert("cell".into(), cell);
        index
    }

    fn land() -> LandscapeData {
        LandscapeData {
            heights: vec![1.0; 33 * 33],
            normals: Some(vec![7; 33 * 33 * 3]),
            vertex_colors: None,
            quadrants: std::array::from_fn(|_| TerrainQuadrant::default()),
        }
    }

    #[test]
    fn a_digest_is_stable_and_names_the_family_that_changed() {
        let base = || index_with(vec![PlacedRef::at(1, 2, [3.0; 3], [0.0; 3])], Some(land()));
        let control = record_digest(&base());
        assert_eq!(control, record_digest(&base()));

        let mut moved = base();
        moved.cells.cells.get_mut("cell").unwrap().references[0].position[1] = 4.0;
        let moved = record_digest(&moved);
        assert_ne!(moved.placed_refs, control.placed_refs);
        assert_eq!(
            (moved.terrain, moved.navmeshes),
            (control.terrain, control.navmeshes)
        );

        let mut tilted = base();
        let mut tilted_land = land();
        tilted_land.heights[5] = 2.0;
        tilted.cells.cells.get_mut("cell").unwrap().landscape = Some(StoredLandscape::decoded(tilted_land));
        let tilted = record_digest(&tilted);
        assert_ne!(tilted.terrain, control.terrain);
        assert_eq!(tilted.placed_refs, control.placed_refs);
    }

    #[test]
    fn an_optional_field_and_an_absent_one_digest_apart() {
        let bare = PlacedRef::at(1, 2, [0.0; 3], [0.0; 3]);
        let mut linked = bare.clone();
        linked.extra_mut().rooms = vec![9];
        let bare = record_digest(&index_with(vec![bare], None));
        let linked = record_digest(&index_with(vec![linked], None));
        assert_ne!(bare.placed_refs, linked.placed_refs);
    }

    #[test]
    fn references_digest_in_file_order_but_cells_in_any_order() {
        let a = PlacedRef::at(1, 2, [0.0; 3], [0.0; 3]);
        let b = PlacedRef::at(3, 4, [0.0; 3], [0.0; 3]);
        let forward = record_digest(&index_with(vec![a.clone(), b.clone()], None));
        let backward = record_digest(&index_with(vec![b, a], None));
        assert_ne!(forward.placed_refs, backward.placed_refs);
    }
}
