//! Heap bytes the parsed record index holds, for the engine's memory report
//! (Memory Residency PRD MRS-TEL-001; `docs/engine/memory-budget.md`
//! § Memory report).
//!
//! Sized by capacity, not length, because capacity is what the allocator
//! handed out. An estimate: hash-map tables and allocator chunk headers are not
//! counted, and a type's inline bytes are counted where its container holds
//! them.

use std::mem::size_of;

use super::cell::{CellData, LandscapeData, PlacedRef, PlacedRefExtra, StoredLandscape};
use super::records::EsmIndex;
use super::records::script_instance::{PropertyValue, ScriptInstanceData};

fn vec<T>(v: &Vec<T>) -> usize {
    v.capacity() * size_of::<T>()
}

impl PropertyValue {
    /// Bytes this value owns out of line.
    pub fn heap_bytes(&self) -> usize {
        match self {
            Self::String(s) => s.capacity(),
            Self::Array(values) => vec(values) + values.iter().map(Self::heap_bytes).sum::<usize>(),
            Self::Struct(members) => {
                vec(members)
                    + members
                        .iter()
                        .map(|m| m.name.capacity() + m.value.heap_bytes())
                        .sum::<usize>()
            }
            Self::Object { .. } | Self::Int32(_) | Self::Float(_) | Self::Bool(_) | Self::Unknown(_) => 0,
        }
    }
}

impl ScriptInstanceData {
    /// Bytes this attachment owns out of line.
    pub fn heap_bytes(&self) -> usize {
        vec(&self.scripts)
            + self
                .scripts
                .iter()
                .map(|s| {
                    s.name.capacity()
                        + vec(&s.properties)
                        + s.properties
                            .iter()
                            .map(|p| p.name.capacity() + p.value.heap_bytes())
                            .sum::<usize>()
                })
                .sum::<usize>()
    }
}

impl PlacedRef {
    /// Bytes this reference owns out of line, beside its inline
    /// `size_of::<PlacedRef>()` in the cell's vector: the optional-data box
    /// (MRS-IDX-002) and what it owns.
    pub fn heap_bytes(&self) -> usize {
        let Some(extra) = self.extra.as_deref() else {
            return 0;
        };
        size_of::<PlacedRefExtra>()
            + vec(&extra.linked_refs)
            + vec(&extra.activate_parents)
            + vec(&extra.location_ref_types)
            + vec(&extra.rooms)
            + vec(&extra.portals)
            + vec(&extra.layered_material_swap_refs)
            + vec(&extra.ragdoll_pose)
            + extra
                .script_instance
                .as_ref()
                .map_or(0, ScriptInstanceData::heap_bytes)
    }
}

impl StoredLandscape {
    /// Bytes this holds: the stored record's bytes, or the decoded terrain it was built from.
    pub fn heap_bytes(&self) -> usize {
        self.stored_len().unwrap_or_else(|| self.get().heap_bytes() + size_of::<LandscapeData>())
    }
}

impl LandscapeData {
    /// Bytes the decoded terrain owns out of line.
    pub fn heap_bytes(&self) -> usize {
        vec(&self.heights)
            + self.normals.as_ref().map_or(0, vec)
            + self.vertex_colors.as_ref().map_or(0, vec)
            + self
                .quadrants
                .iter()
                .map(|q| {
                    vec(&q.layers)
                        + q.layers
                            .iter()
                            .map(|l| l.alpha.as_ref().map_or(0, vec))
                            .sum::<usize>()
                })
                .sum::<usize>()
    }
}

/// The record index's bytes in the owners the memory report names. Placed references are split by what keeps each one
/// in memory (MRS-G-007). None are held for a loaded cell: a load reads its references into the job that spawns them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndexHeapBytes {
    /// Undecoded navmesh bodies (PRD §3.1 row 2).
    pub navmesh_bodies: usize,
    /// Persistent references, and everything a worldspace's persistent cell holds.
    pub placed_refs_persistent: usize,
    /// The other references of pack-in template cells, which are never released.
    pub placed_refs_prefab: usize,
    /// Held references that are neither. MRS-IDX-006 wants none; [`Self::other_refs`] counts them.
    pub placed_refs_other: usize,
    /// How many references [`Self::placed_refs_other`] holds.
    pub other_refs: usize,
    /// The entry each released reference leaves behind.
    pub placed_refs_released: usize,
    /// Decoded terrain (row 4).
    pub terrain: usize,
}

impl IndexHeapBytes {
    /// Total placed references across all categories.
    pub fn total_placed_refs(&self) -> usize {
        self.placed_refs_persistent + self.placed_refs_prefab + self.placed_refs_other + self.placed_refs_released
    }

    /// Add what one interior or exterior cell holds; `prefab` for a pack-in's template.
    fn add_cell_references(&mut self, cell: &CellData, prefab: bool) {
        // Spare capacity goes with what the cell is.
        let spare = (cell.references.capacity() - cell.references.len()) * size_of::<PlacedRef>();
        if prefab {
            self.placed_refs_prefab += spare;
        } else {
            self.placed_refs_persistent += spare;
        }
        for reference in &cell.references {
            let bytes = size_of::<PlacedRef>() + reference.heap_bytes();
            if reference.is_persistent() {
                self.placed_refs_persistent += bytes;
            } else if prefab {
                self.placed_refs_prefab += bytes;
            } else {
                self.placed_refs_other += bytes;
                self.other_refs += 1;
            }
        }
        self.placed_refs_released += std::mem::size_of_val(&*cell.released);
    }
}

impl EsmIndex {
    /// Every cell the index holds: interior, exterior and worldspace
    /// persistent.
    pub fn all_cells(&self) -> impl Iterator<Item = &CellData> {
        let cells = &self.cells;
        cells
            .cells
            .values()
            .chain(cells.exterior_cells.values().flat_map(|m| m.values()))
            .chain(cells.worldspace_persistent_cells.values())
    }

    /// Size the owners of [`IndexHeapBytes`]. Walks every cell and reference,
    /// so it is for a report, not a frame.
    pub fn heap_bytes_by_owner(&self) -> IndexHeapBytes {
        let mut bytes = IndexHeapBytes {
            navmesh_bodies: self
                .navmeshes
                .values()
                .map(|n| n.packed_geometry.as_ref().map_or(0, vec))
                .sum(),
            ..Default::default()
        };
        // Interior and exterior cells
        let templates = self.cells.pack_in_template_forms();
        let interiors = self.cells.cells.values().map(|cell| (cell, templates.contains(&cell.form_id)));
        let exteriors = self.cells.exterior_cells.values().flat_map(|grids| grids.values()).map(|cell| (cell, false));
        for (cell, prefab) in interiors.chain(exteriors) {
            bytes.add_cell_references(cell, prefab);
            bytes.terrain += cell.landscape.as_ref().map_or(0, StoredLandscape::heap_bytes);
        }
        // Worldspace persistent cells (never released)
        for cell in self.cells.worldspace_persistent_cells.values() {
            let cell_bytes = vec(&cell.references) + cell.references.iter().map(PlacedRef::heap_bytes).sum::<usize>();
            bytes.placed_refs_persistent += cell_bytes;
            bytes.terrain += cell.landscape.as_ref().map_or(0, StoredLandscape::heap_bytes);
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::esm::records::script_instance::{ScriptInstance, ScriptProperty};

    #[test]
    fn a_reference_counts_its_vectors_by_capacity_and_its_script_properties() {
        let mut r = PlacedRef::at(1, 2, [0.0; 3], [0.0; 3]);
        assert_eq!(
            r.heap_bytes(),
            0,
            "a bare reference owns nothing out of line"
        );
        r.extra_mut().rooms = Vec::with_capacity(4);
        r.extra_mut().rooms.push(7);
        r.extra_mut().script_instance = Some(ScriptInstanceData {
            version: 5,
            object_format: 2,
            scripts: vec![ScriptInstance {
                name: String::from("abc"),
                status: 0,
                properties: vec![ScriptProperty {
                    name: String::from("p"),
                    status: 1,
                    value: PropertyValue::Array(vec![PropertyValue::String(String::from("xy"))]),
                }],
            }],
        });
        let script = size_of::<ScriptInstance>()
            + 3
            + size_of::<ScriptProperty>()
            + 1
            + size_of::<PropertyValue>()
            + 2;
        assert_eq!(
            r.heap_bytes(),
            size_of::<PlacedRefExtra>() + 4 * size_of::<u32>() + script
        );
    }
}
