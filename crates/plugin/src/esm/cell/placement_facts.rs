//! What the walks across every cell read from placed references.
//!
//! The index lets go of most references of the cells that are not loaded
//! (MRS-IDX-006), so a walk over every cell can no longer read them from the
//! cells. It reads this table instead (MRS-IDX-009): one entry per fact, built
//! once, in cell order, from every reference the load order places.

use super::{ActivateParent, EnableParent, EsmCellIndex, LinkedRef, PlacedRef};
use crate::esm::records::script_instance::ScriptInstanceData;
use std::collections::{HashMap, HashSet};

/// A reference's part in activation: its Parent Activate Only flag and the references that activate it.
#[derive(Debug, Clone)]
pub struct ActivationFact {
    pub reference: u32,
    pub parent_activate_only: bool,
    pub parents: Box<[ActivateParent]>,
}

/// A reference's authored enable state (the Initially Disabled flag and `XESP`).
#[derive(Debug, Clone, Copy)]
pub struct EnableFact {
    pub reference: u32,
    pub initially_disabled: bool,
    pub parent: Option<EnableParent>,
}

/// A reference's `XLKR` links.
#[derive(Debug, Clone)]
pub struct LinkFact {
    pub reference: u32,
    pub base: u32,
    pub links: Box<[LinkedRef]>,
}

/// A scripted primitive: a trigger volume.
#[derive(Debug, Clone)]
pub struct TriggerFact {
    pub reference: u32,
    pub position: [f32; 3],
    pub scripts: ScriptInstanceData,
}

/// Where a reference stands (Z-up position, Euler radians).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub position: [f32; 3],
    pub rotation: [f32; 3],
}

/// The facts of every placed reference. A form ID two cells place counts once.
#[derive(Debug, Default)]
pub struct PlacementFacts {
    pub activation: Vec<ActivationFact>,
    pub enable: Vec<EnableFact>,
    pub links: Vec<LinkFact>,
    /// `(reference, its XLRT Location Ref Types)`.
    pub location_ref_types: Vec<(u32, Box<[u32]>)>,
    /// `(reference, base)` for every placed NPC and creature.
    pub actors: Vec<(u32, u32)>,
    /// `(reference, the XMRC merchant container it names)`.
    pub merchant_containers: Vec<(u32, u32)>,
    pub triggers: Vec<TriggerFact>,
    /// `(reference, base)` for every placed container with no authored contents.
    pub empty_containers: Vec<(u32, u32)>,
    /// The pose of every reference at either end of a link.
    pub link_poses: HashMap<u32, Pose>,
}

impl PlacementFacts {
    /// Read every reference of `cells`, released ones included. `is_actor` and
    /// `is_empty_container` answer for a base form, which only the record index knows.
    pub(crate) fn collect(
        cells: &EsmCellIndex,
        is_actor: impl Fn(u32) -> bool,
        is_empty_container: impl Fn(u32) -> bool,
    ) -> Self {
        let mut facts = Self::default();
        let mut seen = HashSet::new();
        let mut link_ends = HashSet::new();
        cells.for_each_reference(|placed| {
            if !seen.insert(placed.form_id) {
                return;
            }
            let reference = placed.form_id;
            if placed.parent_activate_only || !placed.activate_parents.is_empty() {
                facts.activation.push(ActivationFact {
                    reference,
                    parent_activate_only: placed.parent_activate_only,
                    parents: placed.activate_parents.clone().into_boxed_slice(),
                });
            }
            let parent = placed.enable_parent.filter(|parent| parent.form_id != 0);
            if placed.initially_disabled || parent.is_some() {
                facts.enable.push(EnableFact { reference, initially_disabled: placed.initially_disabled, parent });
            }
            if !placed.linked_refs.is_empty() {
                link_ends.insert(reference);
                link_ends.extend(placed.linked_refs.iter().map(|link| link.target));
                facts.links.push(LinkFact {
                    reference,
                    base: placed.base_form_id,
                    links: placed.linked_refs.clone().into_boxed_slice(),
                });
            }
            if !placed.location_ref_types.is_empty() {
                facts.location_ref_types.push((reference, placed.location_ref_types.clone().into_boxed_slice()));
            }
            if is_actor(placed.base_form_id) {
                facts.actors.push((reference, placed.base_form_id));
            }
            if let Some(container) = placed.merchant_container {
                facts.merchant_containers.push((reference, container));
            }
            if placed.primitive.is_some()
                && let Some(scripts) = &placed.script_instance
            {
                facts.triggers.push(TriggerFact { reference, position: placed.position, scripts: scripts.clone() });
            }
            if is_empty_container(placed.base_form_id) {
                facts.empty_containers.push((reference, placed.base_form_id));
            }
        });
        // A link's target can stand in any cell, so the poses take a second pass.
        if !link_ends.is_empty() {
            cells.for_each_reference(|placed: &PlacedRef| {
                if link_ends.contains(&placed.form_id) {
                    facts
                        .link_poses
                        .entry(placed.form_id)
                        .or_insert(Pose { position: placed.position, rotation: placed.rotation });
                }
            });
        }
        facts
    }
}
