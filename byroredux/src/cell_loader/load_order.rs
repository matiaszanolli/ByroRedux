//! Multi-plugin load-order helpers.
//!
//! Plugin FormIDs use the top byte as an index into the *plugin's own*
//! `MASTERS` list. To resolve cross-plugin REFRs (a Dawnguard interior
//! placing a Skyrim.esm STAT) we need a global load order — the
//! `FormIdRemap` produced by [`build_remap_for_plugin`] rewrites every
//! local top-byte into its global load-order index before the
//! per-plugin record tables merge into a single [`esm::records::EsmIndex`].
//!
//! See M46.0 / #561 / #445 for the multi-plugin landing.

use crate::asset_provider::{extract_first, loose_dirs, loose_matches, Archive, LayeredSources};
use byroredux_core::ecs::Resource;
use byroredux_core::form_id::{FormIdPair, PluginId, ENGINE_PLUGIN_ID};
use byroredux_plugin::esm;
use byroredux_scripting::load_order::global_slot_of;
use byroredux_scripting::LoadOrderIdentity;
use byroredux_sdk::content::{ContentCatalog, PluginInfo, PluginKind};
use byroredux_sdk::identity::FormRef;
use byroredux_sdk::relationships::{
    FactionRelationship, FactionRelationshipCatalog, MAX_FACTION_RELATIONSHIPS,
};
use byroredux_sdk::virtual_legacy_index::VirtualLegacyIndex;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The global load-order key of a plugin path: [`byroredux_core::form_id::plugin_key`], its case-folded basename with
/// `\` and `/` equivalent (LMC-ID-001, -009), the same key a `MAST` entry and a `PluginId` are matched by.
pub(crate) fn plugin_basename_lc(path: &str) -> String {
    byroredux_core::form_id::plugin_key(path)
}

/// Load-order plugin basenames paired with the global slot each was assigned.
///
/// The two are *not* interchangeable (#3366). `allocate_global_slot` draws from
/// two independent counters: regular plugins take `0x00..=0xFB` from
/// `next_regular`, light masters take a 12-bit sub-index in the `0xFE` space
/// from `next_light`. So a plugin's load-order **position** equals its slot byte
/// only while no ESL precedes a regular plugin. Both vectors are indexed by
/// load-order position and stay parallel; `slots[pos]` is that plugin's slot.
/// The fold gives every plugin one or refuses the load order (#8133); `None`
/// is the shape LMC-ID-004 and the virtual legacy index are written against.
///
/// Derefs to the name slice so the many pass-through call sites that only need
/// `&[String]` are unaffected.
pub(crate) struct LoadOrder {
    names: Vec<String>,
    slots: Vec<Option<esm::reader::GlobalSlot>>,
    dependencies: Vec<Vec<u32>>,
    /// Who wrote each record of the fold (LMC-REC-005, -007): every carrier of an overridden form in fold order, and
    /// the plugin that injected a form into a master's ID space. An override keeps the master's FormID, so the
    /// FormID's slot byte names the original *definer*, never the plugin whose body won the merge (#5428); this is the
    /// winner. Empty for hand-built test orders (consumers then fall back to the slot owner).
    provenance: esm::records::FoldProvenance,
    /// Each plugin's sub-records no parser decodes, by form (LMC-REC-010).
    opaque: esm::opaque::OpaqueStore,
    /// How each record with lists (levelled list, form list, outfit, container, actor, race, item) more than one
    /// plugin carried was merged (LMC-REC-003). Empty under the `legacy` policy and for hand-built test orders.
    list_merge: esm::records::list_merge::ListMerge,
    /// Slot allocated after real plugins for Oblivion's engine-owned records.
    engine_slot: Option<esm::reader::GlobalSlot>,
    /// Each plugin's content hash (xxHash64 of its file), parallel to `names`, for the profile fingerprint a save
    /// stores (LMC-ID-007, LMC-SAV-001). Empty for hand-built test orders.
    content_hashes: Vec<u64>,
}

// Trait for test-only constructors to accept both Vec<GlobalSlot> and Vec<Option<GlobalSlot>>.
#[cfg(test)]
pub(crate) trait IntoLoadOrderSlots {
    fn into_slots(self) -> Vec<Option<esm::reader::GlobalSlot>>;
}

#[cfg(test)]
impl IntoLoadOrderSlots for Vec<esm::reader::GlobalSlot> {
    fn into_slots(self) -> Vec<Option<esm::reader::GlobalSlot>> {
        self.into_iter().map(Some).collect()
    }
}

#[cfg(test)]
impl IntoLoadOrderSlots for Vec<Option<esm::reader::GlobalSlot>> {
    fn into_slots(self) -> Vec<Option<esm::reader::GlobalSlot>> {
        self
    }
}

impl LoadOrder {
    #[cfg(test)]
    pub(crate) fn new<S: IntoLoadOrderSlots>(names: Vec<String>, slots: S) -> Self {
        let dependencies = vec![Vec::new(); names.len()];
        Self::with_dependencies(names, slots.into_slots(), dependencies)
    }

    pub(crate) fn with_dependencies(
        names: Vec<String>,
        slots: Vec<Option<esm::reader::GlobalSlot>>,
        dependencies: Vec<Vec<u32>>,
    ) -> Self {
        debug_assert_eq!(
            names.len(),
            slots.len(),
            "load-order names and slots must stay parallel"
        );
        debug_assert_eq!(
            names.len(),
            dependencies.len(),
            "load-order names and dependencies must stay parallel"
        );
        Self {
            names,
            slots,
            dependencies,
            provenance: esm::records::FoldProvenance::default(),
            opaque: esm::opaque::OpaqueStore::default(),
            list_merge: esm::records::list_merge::ListMerge::default(),
            engine_slot: None,
            content_hashes: Vec::new(),
        }
    }

    /// The content hash (xxHash64) of the plugin at `position`, when the fold read it.
    pub(crate) fn content_hash(&self, position: usize) -> Option<u64> {
        self.content_hashes.get(position).copied()
    }

    /// Record that the plugin at `position` wrote the record `form_id`; called in load order, so the last call per
    /// FormID is the winner. (Production builds the provenance while folding the plugins; this is the fixture-side
    /// entry point.)
    #[cfg(test)]
    pub(crate) fn note_record_writer(&mut self, form_id: u32, position: usize) {
        self.provenance.note_writer(form_id, position);
    }

    /// Install the undecoded sub-records, for fixtures that fold records without plugin files.
    #[cfg(test)]
    pub(crate) fn set_opaque(&mut self, opaque: esm::opaque::OpaqueStore) {
        self.opaque = opaque;
    }

    /// Install a fold's provenance and merge, for fixtures that fold records without plugin files.
    #[cfg(test)]
    pub(crate) fn set_fold(&mut self, provenance: esm::records::FoldProvenance, list_merge: esm::records::list_merge::ListMerge) {
        self.provenance = provenance;
        self.list_merge = list_merge;
    }

    /// Basename of the plugin whose record for `form_id` won the merge when that is not simply the slot owner (#5428:
    /// an override; LMC-REC-005: an injected record), or `None` when the slot owner carried it alone or no plugin of
    /// this order is known to have written it.
    pub(crate) fn record_winner(&self, form_id: u32) -> Option<&str> {
        let position = self.provenance.winner(form_id)?;
        self.names.get(position).map(String::as_str)
    }

    /// The fold's provenance (LMC-REC-007).
    pub(crate) fn provenance(&self) -> &esm::records::FoldProvenance {
        &self.provenance
    }

    /// The sub-records no parser decodes, by the plugin that carried them (LMC-REC-010). The load order's first plugin,
    /// the game's own master, is not held: its records are on disk, and it is where the decode table was measured.
    pub(crate) fn opaque(&self) -> &esm::opaque::OpaqueStore {
        &self.opaque
    }

    /// The fold's list merge (LMC-REC-003).
    pub(crate) fn list_merge(&self) -> &esm::records::list_merge::ListMerge {
        &self.list_merge
    }

    /// The slots in load order, parallel to the names. The fold leaves none `None` (#8133).
    pub(crate) fn slots(&self) -> &[Option<esm::reader::GlobalSlot>] {
        &self.slots
    }

    /// Slot → plugin for every plugin in load order, then the engine's Oblivion records when they have a slot: the
    /// identity [`install_form_resolver`] installs, which saved FormIDs translate through (LMC-SAV-002..004).
    /// A plugin with no slot is not included.
    pub(crate) fn identity(&self) -> LoadOrderIdentity {
        let mut owners: Vec<_> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| slot.map(|s| (s, PluginId::from_filename(&self.names[i]))))
            .collect();
        if let Some(slot) = self.engine_slot {
            owners.push((slot, ENGINE_PLUGIN_ID));
        }
        LoadOrderIdentity::new(owners)
    }

    /// Whether the slot table is populated (production orders always
    /// carry one; hand-built test fixtures may not — #6088's callers
    /// then keep the legacy byte read, where position == slot by
    /// construction).
    pub(super) fn has_slot_table(&self) -> bool {
        !self.slots.is_empty()
    }

    /// Build an order in which every plugin is a regular master taking a
    /// sequential slot — the case where load-order position and slot byte
    /// coincide. Test convenience; the real order comes from
    /// [`parse_record_indexes_in_load_order`].
    #[cfg(test)]
    pub(crate) fn all_regular(names: Vec<String>) -> Self {
        let slots: Vec<Option<esm::reader::GlobalSlot>> = (0..names.len())
            .map(|i| Some(esm::reader::GlobalSlot::Regular(i as u8)))
            .collect();
        Self::new(names, slots)
    }
}

impl Default for LoadOrder {
    /// Empty order — used by test fixtures and by the synthetic
    /// `ExteriorWorldContext`s that never resolve a FormID to a plugin.
    fn default() -> Self {
        Self {
            names: Vec::new(),
            slots: Vec::new(),
            dependencies: Vec::new(),
            provenance: esm::records::FoldProvenance::default(),
            opaque: esm::opaque::OpaqueStore::default(),
            list_merge: esm::records::list_merge::ListMerge::default(),
            engine_slot: None,
            content_hashes: Vec::new(),
        }
    }
}

impl std::ops::Deref for LoadOrder {
    type Target = [String];
    fn deref(&self) -> &Self::Target {
        &self.names
    }
}

/// Active load-order mapping from remapped global FormIDs to portable source
/// identity. This is the bridge used by SDK events whose payload names an
/// authored record that has no ECS entity, such as an inventory stack item.
#[derive(Clone, Debug, Default)]
pub(crate) struct GlobalFormIdResolver {
    /// #4414 — the slot → plugin table lives in the scripting crate so its
    /// systems can persist FormIDs portably; this resolver delegates to it.
    identity: LoadOrderIdentity,
    content_catalog: Arc<ContentCatalog>,
    /// Virtual legacy index for script compatibility (LMC-ID-005).
    /// Maps plugins to game-compatible indices with overflow sentinels.
    virtual_legacy_index: Arc<VirtualLegacyIndex>,
    faction_relationships: Arc<FactionRelationshipCatalog>,
    disposition: Option<Arc<crate::systems::faction_hostility::DispositionData>>,
}

impl GlobalFormIdResolver {
    #[cfg(test)]
    pub(crate) fn from_load_order(load_order: &LoadOrder) -> Self {
        Self::from_load_order_with_records(load_order, &HashMap::new())
    }

    #[cfg(test)]
    pub(crate) fn from_load_order_with_records(
        load_order: &LoadOrder,
        record_types: &HashMap<u32, [u8; 4]>,
    ) -> Self {
        Self::from_load_order_with_records_and_factions(load_order, record_types, &HashMap::new())
    }

    pub(crate) fn from_load_order_with_records_and_factions(
        load_order: &LoadOrder,
        record_types: &HashMap<u32, [u8; 4]>,
        factions: &HashMap<u32, esm::records::FactionRecord>,
    ) -> Self {
        let identity = load_order.identity();
        let mut records = vec![Vec::new(); load_order.names.len()];
        for (form_id, record_type) in record_types {
            let slot = global_slot_of(*form_id);
            let Some(position) = load_order.slots.iter().position(|owner| *owner == Some(slot)) else {
                continue;
            };
            let local = match slot {
                esm::reader::GlobalSlot::Regular(_) => form_id & 0x00ff_ffff,
                esm::reader::GlobalSlot::Light(_) => form_id & 0x0000_0fff,
                // #4639 — Starfield medium masters keep a 16-bit object id.
                esm::reader::GlobalSlot::Medium(_) => form_id & 0x0000_ffff,
            };
            records[position].push((local, *record_type));
        }
        let plugins = load_order
            .names
            .iter()
            .zip(identity.owners())
            .map(|(name, (slot, plugin))| {
                let kind = match slot {
                    esm::reader::GlobalSlot::Regular(_) => PluginKind::Regular,
                    esm::reader::GlobalSlot::Light(_) => PluginKind::Light,
                    // #4639 — Starfield medium masters.
                    esm::reader::GlobalSlot::Medium(_) => PluginKind::Medium,
                };
                PluginInfo::new(name, plugin.0.to_be_bytes(), kind)
            })
            .collect::<Result<Vec<_>, _>>()
            .and_then(|plugins| {
                ContentCatalog::new_with_metadata(plugins, load_order.dependencies.clone(), records)
            });
        let content_catalog = match plugins {
            Ok(catalog) => Arc::new(catalog),
            Err(error) => {
                log::error!("SDK content catalog rejected the active load order: {error}");
                Arc::new(ContentCatalog::default())
            }
        };
        // Build virtual legacy index for script compatibility (LMC-ID-005).
        // Uses the load order's slots to assign game-compatible indices; its
        // overflow sentinels wait on a fold that admits a slotless plugin (LMC-ID-004).
        // Convert plugin's GlobalSlot to SDK's GlobalSlot.
        let sdk_slots: Vec<Option<byroredux_sdk::virtual_legacy_index::GlobalSlot>> = load_order
            .slots()
            .iter()
            .map(|slot| slot.map(|s| match s {
                esm::reader::GlobalSlot::Regular(b) => byroredux_sdk::virtual_legacy_index::GlobalSlot::Regular(b),
                esm::reader::GlobalSlot::Light(sub) => byroredux_sdk::virtual_legacy_index::GlobalSlot::Light(sub),
                esm::reader::GlobalSlot::Medium(sub) => byroredux_sdk::virtual_legacy_index::GlobalSlot::Medium(sub),
            }))
            .collect();
        let virtual_legacy_index = Arc::new(VirtualLegacyIndex::new(
            &content_catalog,
            &sdk_slots,
        ));
        let mut resolver = Self {
            identity,
            content_catalog,
            virtual_legacy_index,
            faction_relationships: Arc::new(FactionRelationshipCatalog::default()),
            disposition: None,
        };
        resolver.faction_relationships = resolver.build_faction_relationships(factions);
        resolver
    }

    pub(crate) fn content_catalog(&self) -> Arc<ContentCatalog> {
        Arc::clone(&self.content_catalog)
    }

    /// Get the virtual legacy index for script compatibility (LMC-ID-005).
    pub(crate) fn virtual_legacy_index(&self) -> Arc<VirtualLegacyIndex> {
        Arc::clone(&self.virtual_legacy_index)
    }

    pub(crate) fn faction_relationships(&self) -> Arc<FactionRelationshipCatalog> {
        Arc::clone(&self.faction_relationships)
    }

    pub(crate) fn with_disposition(mut self, index: &esm::records::EsmIndex) -> Self {
        self.disposition = crate::systems::faction_hostility::DispositionData::from_index(index).map(Arc::new);
        self
    }

    pub(crate) fn disposition_data(&self) -> Option<Arc<crate::systems::faction_hostility::DispositionData>> {
        self.disposition.clone()
    }

    fn build_faction_relationships(
        &self,
        factions: &HashMap<u32, esm::records::FactionRecord>,
    ) -> Arc<FactionRelationshipCatalog> {
        let mut relationships = Vec::new();
        let mut seen = BTreeSet::new();
        let mut truncated = false;
        let mut faction_ids = factions.keys().copied().collect::<Vec<_>>();
        faction_ids.sort_unstable();
        for faction_id in faction_ids {
            let faction = &factions[&faction_id];
            let Some(source) = self.identity.form_ref(faction.form_id) else {
                truncated = true;
                continue;
            };
            for relation in &faction.relations {
                if relationships.len() == MAX_FACTION_RELATIONSHIPS {
                    truncated = true;
                    break;
                }
                if !factions.contains_key(&relation.other_faction) {
                    truncated = true;
                    continue;
                }
                let Some(target) = self.identity.form_ref(relation.other_faction) else {
                    truncated = true;
                    continue;
                };
                if !seen.insert((source, target)) {
                    truncated = true;
                    continue;
                }
                match FactionRelationship::new(
                    source,
                    target,
                    relation.modifier,
                    relation.combat_reaction,
                ) {
                    Ok(relationship) => relationships.push(relationship),
                    Err(error) => {
                        truncated = true;
                        log::warn!(
                            "SDK faction relationship {:08X}->{:08X} rejected: {error}",
                            faction.form_id,
                            relation.other_faction
                        );
                    }
                }
            }
        }
        Arc::new(
            FactionRelationshipCatalog::new(relationships, truncated)
                .expect("live relationship projection enforces bounds and uniqueness"),
        )
    }

    pub(crate) fn resolve(&self, form_id: u32) -> Option<FormIdPair> {
        self.identity.pair(form_id)
    }

    /// The load-order identity this resolver was built from, installed as
    /// its own resource beside it (see [`install_form_resolver`]).
    pub(crate) fn identity(&self) -> &LoadOrderIdentity {
        &self.identity
    }

    pub(crate) fn global_form_id(&self, form: FormRef) -> Option<u32> {
        self.identity.global_form_id(form)
    }
}

impl Resource for GlobalFormIdResolver {}

/// Install the active load order's resolver and, beside it, the
/// [`LoadOrderIdentity`] it delegates to — the scripting crate's systems read
/// the latter to persist FormIDs portably (#4414) — and the session's profile
/// record, which a save stores (LMC-ID-007). Every load path that replaces the
/// resolver goes through here so they cannot diverge.
pub(crate) fn install_form_resolver(
    world: &mut byroredux_core::ecs::World,
    resolver: GlobalFormIdResolver,
    load_order: std::sync::Arc<LoadOrder>,
) {
    world.insert_resource(resolver.identity().clone());
    world.insert_resource(byroredux_scripting::FactionCatalog(resolver.faction_relationships()));
    // #7621 — published here as well as by the per-frame sync, so scripts that run while the first cell loads
    // already see the load order.
    byroredux_scripting::set_legacy_obscript_content_catalog(world, resolver.content_catalog());
    // LMC-ID-005: Virtual legacy index for script compatibility (overflow-safe load-order queries).
    byroredux_scripting::set_legacy_obscript_virtual_legacy_index(world, resolver.virtual_legacy_index());
    world.insert_resource(resolver);
    world.insert_resource(crate::profile_fingerprint::session_profile(&load_order));
    world.insert_resource(ActiveLoadOrder(load_order));
}

/// The load order the once-built, load-order-resolved resources below were built against (SAVE-2).
#[derive(Debug, Clone, PartialEq, Eq)]
struct LoadOrderBasis {
    names: Vec<String>,
    slots: Vec<Option<esm::reader::GlobalSlot>>,
    engine_slot: Option<esm::reader::GlobalSlot>,
}

impl Resource for LoadOrderBasis {}

/// SAVE-2 (audit 2026-11-17) — `CharacterRuleset`, `PoolRegenConfig`, `VatsModel`, `LimbEffects`,
/// `MeleeDamageConfig` and `ScriptKilledCorpseForms` are built once behind `is_none()` guards, from actor-value
/// ids and FormIDs resolved against the load order that was live when they were built. A live load re-parses the
/// *save's* masters, so when its plugin set differs from the running process the engine slot (and any plugin
/// slot) moves while the process-lifetime player survives: the player's derived pools were then written to the
/// old slot's keys every frame, and the next save stored them as pairs for whichever plugin owns that slot.
///
/// Returns `true` when the load order changed since they were built and they were dropped, so the build
/// blocks that follow resolve them against the load order now in force. An unchanged load order (the usual live
/// load) keeps them.
pub(super) fn discard_stale_load_order_caches(
    world: &mut byroredux_core::ecs::World,
    load_order: &LoadOrder,
) -> bool {
    let basis = LoadOrderBasis {
        names: load_order.names.clone(),
        slots: load_order.slots.clone(),
        engine_slot: load_order.engine_slot,
    };
    let (known, stale) = match world.try_resource::<LoadOrderBasis>() {
        Some(previous) => (true, *previous != basis),
        None => (false, false),
    };
    if stale {
        log::info!("load order changed since the actor-value resources were built; rebuilding them");
        world.remove_resource::<byroredux_core::character::CharacterRuleset>();
        world.remove_resource::<byroredux_core::character::regen::PoolRegenConfig>();
        world.remove_resource::<byroredux_core::character::VatsModel>();
        world.remove_resource::<crate::limbs::LimbEffects>();
        world.remove_resource::<byroredux_core::character::MeleeDamageConfig>();
        world.remove_resource::<super::reference_state::ScriptKilledCorpseForms>();
    }
    if stale || !known {
        world.insert_resource(basis);
    }
    stale
}

/// Previous load-order resources, retained while a resumable cell load is
/// in progress so cancelling it restores the complete bridge atomically.
pub(crate) struct PreviousFormResolver {
    identity: Option<LoadOrderIdentity>,
    factions: Option<byroredux_scripting::FactionCatalog>,
    resolver: Option<GlobalFormIdResolver>,
    order: Option<ActiveLoadOrder>,
}

impl PreviousFormResolver {
    pub(crate) fn install(
        world: &mut byroredux_core::ecs::World,
        resolver: GlobalFormIdResolver,
        order: std::sync::Arc<LoadOrder>,
    ) -> Self {
        let previous = Self {
            identity: world.remove_resource::<LoadOrderIdentity>(),
            factions: world.remove_resource::<byroredux_scripting::FactionCatalog>(),
            resolver: world.remove_resource::<GlobalFormIdResolver>(),
            order: world.remove_resource::<ActiveLoadOrder>(),
        };
        install_form_resolver(world, resolver, order);
        previous
    }

    pub(crate) fn restore(self, world: &mut byroredux_core::ecs::World) {
        fn restore_one<R: Resource>(world: &mut byroredux_core::ecs::World, value: Option<R>) {
            world.remove_resource::<R>();
            if let Some(value) = value { world.insert_resource(value); }
        }
        restore_one(world, self.identity);
        restore_one(world, self.factions);
        restore_one(world, self.resolver);
        restore_one(world, self.order);
    }
}

/// The load order of the cell-load entry point that ran last, published with
/// its [`GlobalFormIdResolver`] so a reference spawned outside a cell load —
/// a quest's created reference (M47.2) — resolves its plugins (identity,
/// FaceGen sidecars) exactly as the loader does.
pub(crate) struct ActiveLoadOrder(pub std::sync::Arc<LoadOrder>);

impl byroredux_core::ecs::Resource for ActiveLoadOrder {}

/// The load-order POSITION owning `form_id` — the slot-aware decode
/// `plugin_for_form_id` uses, exposed for callers that hold parallel
/// position-indexed path lists (#6088: the raw top byte is a slot, not
/// a position, the moment an ESL precedes a regular plugin).
pub(super) fn load_order_position_of(form_id: u32, load_order: &LoadOrder) -> Option<usize> {
    let slot = global_slot_of(form_id);
    load_order.slots.iter().position(|s| *s == Some(slot))
}

/// Resolve a global FormID to the owning plugin's basename.
/// Used by the loud-fail diagnostic when a REFR's `base_form_id` is
/// unresolved — the audit's #561 completeness item: "name the missing
/// master" instead of silently rendering empty.
///
/// #3366 — this used to index `load_order` by the FormID's top byte, treating
/// it as a load-order *position*. Those coincide only when no ESL precedes a
/// regular plugin: an ESL anywhere but last shifts every later regular plugin's
/// position past its slot byte, so the diagnostic named the wrong plugin, and
/// an ESL-owned form (top byte `0xFE` = 254) fell off the end of the list and
/// reported `None` — rendered by callers as `"???"` / `"Engine.esm"`. Measured
/// on a legal 5-plugin order with `_ResourcePack.esl` third, every
/// Dragonborn-owned `DLC2*` static was attributed to the ESL.
///
/// Decode the FormID into a [`GlobalSlot`] first — the exact inverse of
/// [`GlobalSlot::compose`] — then find the plugin holding that slot. The
/// remap that actually places geometry was never affected: it looks masters up
/// by position and reads `slots[pos]`, keeping the two in step.
pub(super) fn plugin_for_form_id(form_id: u32, load_order: &LoadOrder) -> Option<&str> {
    let slot = global_slot_of(form_id);
    let position = load_order.slots.iter().position(|s| *s == Some(slot))?;
    load_order.names.get(position).map(|s| s.as_str())
}

/// Build the [`FormIdRemap`] that turns this plugin's local FormIDs
/// (top byte = mod-index in its own MASTERS list) into globally
/// load-order-resolved FormIDs.
///
/// `plugin_slot` is this plugin's already-assigned global slot;
/// `slots` holds every plugin's slot indexed by load-order position, so
/// each master resolves to its own [`GlobalSlot`] — regular or ESL
/// (#1554). Masters always precede their dependents, so their slots are
/// assigned before this call.
///
/// Returns `Err` when the plugin declares a master that isn't in the
/// global load order (or loads after it) — a load-order misconfiguration
/// the caller must fix (every declared master must be present and earlier).
/// Returns `Ok(None)` for a plugin with no global slot, which the fold never
/// produces (#8133).
pub(crate) fn build_remap_for_plugin(
    plugin_path: &str,
    header: &esm::reader::FileHeader,
    game: esm::reader::GameKind,
    plugin_slot: Option<esm::reader::GlobalSlot>,
    load_order: &[String],
    slots: &[Option<esm::reader::GlobalSlot>],
) -> anyhow::Result<Option<esm::reader::FormIdRemap>> {
    if let Some(slot) = plugin_slot {
        Ok(Some(build_remap_with_positions(
            plugin_path,
            header,
            game,
            slot,
            &load_positions(load_order),
            slots,
        )?))
    } else {
        Ok(None)
    }
}

/// Each plugin name's load-order position, the first holding a name winning: the lookup every master reference makes.
/// Built once for a fold instead of scanning the load order per master per plugin, which was quadratic in the plugin
/// count (LMC-PERF-002).
fn load_positions(load_order: &[String]) -> HashMap<&str, usize> {
    let mut positions = HashMap::with_capacity(load_order.len());
    for (position, name) in load_order.iter().enumerate() {
        positions.entry(name.as_str()).or_insert(position);
    }
    positions
}

/// [`build_remap_for_plugin`] over a prebuilt [`load_positions`] map.
fn build_remap_with_positions(
    plugin_path: &str,
    header: &esm::reader::FileHeader,
    game: esm::reader::GameKind,
    plugin_slot: esm::reader::GlobalSlot,
    positions: &HashMap<&str, usize>,
    slots: &[Option<esm::reader::GlobalSlot>],
) -> anyhow::Result<esm::reader::FormIdRemap> {
    let master_slots: Vec<esm::reader::GlobalSlot> = header
        .master_files
        .iter()
        .map(|m| {
            let m_lc = plugin_basename_lc(m);
            let pos = positions
                .get(m_lc.as_str())
                .copied()
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "Plugin '{}' declares master '{}' which is not in the load order — \
                         pass `--master {}` before `--esm`",
                        plugin_path,
                        m,
                        m,
                    )
                })?;
            // Masters load before their dependents, so the slot is already
            // assigned. A master listed AFTER this plugin is a misordered
            // load order — fail loudly rather than index unassigned slots.
            // Masters must have slots (they're not overflow plugins since they load first).
            slots
                .get(pos)
                .and_then(|s| *s)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "Plugin '{}' declares master '{}' which loads after it or has no slot — \
                         masters must come first in the load order",
                        plugin_path,
                        m,
                    )
                })
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    Ok(esm::reader::FormIdRemap {
        plugin_slot,
        master_slots,
        // #6118 — Starfield addresses small / medium masters in their own
        // `0xFE` / `0xFD` spaces, not by `MAST` position.
        scheme: if game == esm::reader::GameKind::Starfield {
            esm::reader::FormIdScheme::Starfield
        } else {
            esm::reader::FormIdScheme::Positional
        },
    })
}

/// #4073 — true when a plugin resolved none of the three companion string
/// tables. Extracted as a pure predicate so the "should we warn" decision
/// is unit-testable without a live logger.
fn all_string_tables_missing(tables: &esm::StringTableSet) -> bool {
    tables.strings.is_none() && tables.dlstrings.is_none() && tables.ilstrings.is_none()
}

/// #1553 / SK-D4-02 — load a Localized plugin's companion `.STRINGS` /
/// `.DLSTRINGS` / `.ILSTRINGS` tables.
///
/// `localized` is the caller's already-read TES4 `0x80` flag. Returns
/// `None` (identity behaviour — placeholders survive) for a non-localized
/// plugin. This is the wiring that turns `<lstring 0xNNNNNNNN>`
/// placeholders into authored names; all three table kinds are covered by
/// `StringTableSet::load_with_archive`. The tables only take effect through
/// an `esm::StringsTableGuard`, whose thread-local must be installed on the
/// thread that runs this plugin's record walk and dropped before that thread
/// walks another plugin — since #3813 that is a pool thread, not the one
/// loading the tables here.
fn load_string_tables<F>(
    localized: bool,
    plugin_path: &str,
    language: &str,
    loose: &HashMap<String, PathBuf>,
    read_archive: &mut F,
) -> Option<esm::StringTableSet>
where
    F: FnMut(&Path, &str) -> Option<Vec<u8>>,
{
    if !localized {
        return None;
    }
    let plugin_path_ref = Path::new(plugin_path);
    let tables = esm::StringTableSet::load_with_sources(
        plugin_path_ref,
        language,
        |name| loose.get(&byroredux_bsa::normalize_path(name)).cloned(),
        |relative_path| read_archive(plugin_path_ref, relative_path),
    );
    // #4073 (ESM-2026-09-09-D6-02) — a plugin that resolves ZERO string
    // tables (loose miss, then archive miss, on all three extensions) is
    // otherwise silent: `load_file`'s absent-file arm doesn't log (only a
    // parse failure does), and the empty `StringTableSet` is still
    // installed for the walk. Every subsequent `read_lstring_or_zstring`
    // call then quietly hands back a placeholder, indistinguishable from
    // normal operation in the logs — precisely what makes a whole-game
    // localization failure invisible (this is also why a #4072-class "id 0
    // means no string" bug can hide for a whole audit cycle). One line per
    // plugin, not per-form: the per-field miss path stays silent by design.
    if all_string_tables_missing(&tables) {
        log::warn!(
            "{plugin_path}: localized plugin resolved NO string tables for language \
             `{language}` (looked for .STRINGS/.DLSTRINGS/.ILSTRINGS as loose files under \
             Strings/ in the mod roots and beside the plugin, then in the session's and nearby \
             archives) — every lstring field will read as a \
             `<lstring 0x…>` placeholder"
        );
    }
    Some(tables)
}

/// The loose string tables of the profile's loose directories, by case-folded file name: each `Strings/` file once,
/// from the highest-priority directory that has it, whatever plugin it is for (#7618). `loose_roots` is lowest
/// priority first, as [`loose_dirs`] gives it, so a translation root's table replaces the one another root ships with
/// its plugin. Listed once per parse: `strings` is not a loose asset root, and a lookup per table and per plugin
/// would list every root again (LMC-PERF-001).
fn loose_string_tables(loose_roots: &[PathBuf]) -> HashMap<String, PathBuf> {
    let mut tables = HashMap::new();
    for folder in loose_roots.iter().flat_map(|root| loose_matches(root, "strings")) {
        let mut files: Vec<PathBuf> =
            std::fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
        files.sort();
        for file in files.into_iter().filter(|file| file.is_file()) {
            if let Some(name) = file.file_name() {
                tables.insert(byroredux_bsa::normalize_path(&name.to_string_lossy()), file);
            }
        }
    }
    tables
}

/// The archives localized companion strings are read from when no loose file serves a table. The plugin crate remains
/// archive-agnostic; this engine boundary owns BSA/BA2 precedence, discovery and extraction. The session's `--bsa`
/// archives come first, the last listed winning (a profile's paired and Creation Club archives follow the listed ones,
/// #7618), then what [`discover`](Self::discover) finds near the plugin.
#[derive(Default)]
struct ArchiveStringSource {
    /// The session's args: its archive flags and, for `Data`, its loose directories.
    args: Vec<String>,
    /// The `--bsa` archives, opened at the first table no loose file serves.
    session: Option<LayeredSources>,
    by_plugin: HashMap<PathBuf, Vec<Archive>>,
}

/// The directory a plugin's companion string archives are discovered in:
/// the plugin's own parent, or the cwd for a bare relative name.
///
/// A bare `--esm Skyrim.esm` (the smoke/CLI convention: cwd is the game
/// Data dir) has parent `Some("")`, not `None` — `read_dir("")` fails and
/// discovery silently finds nothing, so every lstring in the session reads
/// as a `<lstring 0x…>` placeholder. Treat an empty parent as the cwd,
/// exactly like `load_with_archive`'s own loose-file lookup one layer down.
/// Extracted from `discover` so the regression test exercises the
/// production expression rather than a copy of it (#5303).
fn strings_archive_directory(plugin_path: &Path) -> &Path {
    plugin_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

impl ArchiveStringSource {
    fn for_args(args: Vec<String>) -> Self {
        Self { args, ..Self::default() }
    }

    fn read(&mut self, plugin_path: &Path, relative_path: &str) -> Option<Vec<u8>> {
        let session = self
            .session
            .get_or_insert_with(|| LayeredSources::over(Vec::new(), &self.args, &[], &["--bsa"]));
        if let Some(table) = session.extract(relative_path) {
            return Some(table);
        }
        let archives = self
            .by_plugin
            .entry(plugin_path.to_path_buf())
            .or_insert_with(|| Self::discover(plugin_path, loose_dirs(&self.args).first().map(PathBuf::as_path)));
        extract_first(archives.iter(), relative_path)
    }

    /// The plugin's own string archives and the shared ones, in the plugin's directory and then in `data_dir`, the
    /// game's `Data`: a master a mod root replaces (a cleaned DLC) keeps its text in `Data`'s shared archive, which
    /// nothing pairs with it.
    fn discover(plugin_path: &Path, data_dir: Option<&Path>) -> Vec<Archive> {
        let own = strings_archive_directory(plugin_path);
        let canonical = |dir: &Path| std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        let data_dir = data_dir.filter(|dir| canonical(dir) != canonical(own));
        let plugin_stem = plugin_path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        let mut candidates: Vec<(u8, usize, PathBuf)> = std::iter::once(own)
            .chain(data_dir)
            .enumerate()
            .flat_map(|(nearness, directory)| {
                std::fs::read_dir(directory)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(move |entry| (nearness, entry.path()))
            })
            .filter_map(|(nearness, path)| {
                let extension = path.extension()?.to_string_lossy();
                if !extension.eq_ignore_ascii_case("bsa") && !extension.eq_ignore_ascii_case("ba2")
                {
                    return None;
                }
                let stem = path.file_stem()?.to_string_lossy().to_ascii_lowercase();
                let plugin_archive = stem == plugin_stem
                    || stem.strip_prefix(&plugin_stem).is_some_and(|suffix| {
                        suffix.starts_with(" - main")
                            || suffix.starts_with(" - interface")
                            || suffix.starts_with(" - localization")
                            || suffix.starts_with(" - strings")
                    });
                let shared_archive = stem.ends_with(" - interface")
                    || stem.ends_with(" - localization")
                    || stem.ends_with(" - strings");
                (plugin_archive || shared_archive)
                    .then_some((if plugin_archive { 0 } else { 1 }, nearness, path))
            })
            .collect();
        candidates.sort();
        candidates
            .into_iter()
            .filter_map(|(_, _, path)| match Archive::open_shared(&path.to_string_lossy()) {
                Ok((archive, _)) => Some(archive),
                Err(error) => {
                    log::warn!("failed to open localized-strings archive: {error}");
                    None
                }
            })
            .collect()
    }
}

/// Parse a sequence of plugins in load order (masters first, main
/// plugin last) and return a single merged [`esm::records::EsmIndex`]
/// plus the lowercased load-order list.
///
/// Uses the full `parse_esm_with_load_order` walker so the broader
/// `EsmIndex` (climates, weathers, items, NPCs, …) is available
/// alongside the cell tables. Exterior loads need this for the
/// `wrld → CLMT` and `CELL → WTHR` resolution paths the renderer's
/// day-night arc consumes.
///
/// The retired cell-only variant (`parse_cell_indexes_in_load_order`)
/// was removed in SK-D6-02 / #566 once interior cell loads switched to
/// the full record walker so the LGTM lighting-template fallback can
/// resolve through `EsmIndex.lighting_templates`.
pub(crate) fn parse_record_indexes_in_load_order(
    plugin_paths: &[&str],
) -> anyhow::Result<(esm::records::EsmIndex, LoadOrder)> {
    parse_record_indexes_in_load_order_with_policy(plugin_paths, crate::plugin_activation::merge_policy())
}

/// [`parse_record_indexes_in_load_order`] under an explicit record policy (LMC-REC-003) rather than the session's.
pub(crate) fn parse_record_indexes_in_load_order_with_policy(
    plugin_paths: &[&str],
    policy: esm::records::list_merge::MergePolicy,
) -> anyhow::Result<(esm::records::EsmIndex, LoadOrder)> {
    let mut archive_source = ArchiveStringSource::for_args(crate::cli_args::effective_args());
    parse_record_indexes_in_load_order_with_archive(
        plugin_paths,
        |plugin_path, relative_path| archive_source.read(plugin_path, relative_path),
        PluginWalk::Parallel,
        policy,
    )
}

/// Whether `game`'s index wants [`apply_exterior_processing`]. Every shared parse runs the step,
/// so one parse serves interior and exterior sessions alike (#6591); before that an index parsed
/// for an interior was not served to an exterior session on these games and the whole load order
/// was parsed again at the first door out (#6407, #6464).
fn needs_exterior_processing(game: esm::reader::GameKind) -> bool {
    matches!(
        game,
        esm::reader::GameKind::Oblivion
            | esm::reader::GameKind::Fallout3NV
            | esm::reader::GameKind::Skyrim
            | esm::reader::GameKind::Fallout4
    )
}

/// The post-parse step an exterior session needs and an interior one is indifferent to: child
/// worldspaces whose WRLD `PNAM` carries "Use Land Data" author LAND
/// for their own footprint only (or not at all), so the LAND-less
/// cells take their parent's landscape (#5505). Measured co-located on
/// Oblivion's city worlds and — #6089 — on FO3's `Oasis` (median |dz|
/// 166 units against the parent's VHGT vs 2,480 for a shifted control)
/// and `ParadiseFalls` (46 vs 4,126): the four FO3 "Use Land Data"
/// children (Oasis, ParadiseFalls, GNRroofWorld, MegatonWorld) stand
/// on the Wasteland's terrain. #6464 — and on FO4's: `NukaWorldMarket`
/// (median |dz| 69 against the parent's VHGT vs 448+ for shifted controls)
/// and `NukaWorldAmphitheater` (168 vs 713+) are decisive; `Goodneighbor`'s
/// dense city makes its median inconclusive but 14 % of its statics sit within
/// 48 units of the Commonwealth terrain vs 0.8-4 % for the controls. 29
/// LAND-less content cells across the three had no ground before. #6594 — and on
/// Skyrim's seven Tamriel children (Whiterun, Windhelm, Riften, Solitude, the
/// Dragonsreach and Windhelm-pit worldspaces, Katariah): 308 LAND-less cells whose
/// parent has LAND at the same grid; the children's own LAND matches Tamriel's at
/// the same coordinate (median |dz| 0-488) and not a shifted one (312-2,376).
/// Idempotent,
/// only fills LAND-less cells of inheriting children and costs a walk over the
/// exterior cells (no re-parse), so it runs on every shared parse, interior
/// first or not (#6591); a no-op on every other game.
fn apply_exterior_processing(index: &mut esm::records::EsmIndex) {
    if needs_exterior_processing(index.game) {
        let filled = index.cells.inherit_parent_landscapes();
        if filled > 0 {
            log::info!("child worldspaces: {filled} LAND-less cells take their parent's landscape");
        }
    }
}

/// One plugin file as the shared parse saw it: a changed length or mtime
/// retires the cached parse.
#[derive(Clone, Debug, PartialEq, Eq)]
struct PluginFingerprint {
    path: String,
    len: u64,
    modified: Option<std::time::SystemTime>,
}

fn fingerprint(plugin_paths: &[&str]) -> Vec<PluginFingerprint> {
    plugin_paths
        .iter()
        .map(|path| {
            let meta = std::fs::metadata(path).ok();
            PluginFingerprint {
                path: (*path).to_owned(),
                len: meta.as_ref().map_or(0, std::fs::Metadata::len),
                modified: meta.and_then(|meta| meta.modified().ok()),
            }
        })
        .collect()
}

struct SharedParse {
    files: Vec<PluginFingerprint>,
    index: Arc<esm::records::EsmIndex>,
    load_order: Arc<LoadOrder>,
    /// The allocator's in-use bytes after the parse less before it: the
    /// index's total for the memory report (MRS-TEL-001). Includes anything
    /// another thread allocated meanwhile. `None` off glibc.
    index_bytes: Option<u64>,
}

/// A one-slot memo of the last full load-order parse (#6123).
///
/// A door transition used to re-parse the whole load order (FNV 1.5 s, FO4 +
/// DLC 3 s, Starfield 8 s, on the main thread) although the index it needs is
/// the one already resident. Both callers of the parse that run per
/// transition - the interior apply job and the exterior world context - take
/// it from here, so the plugin set the session was built from is parsed once.
/// The key is the exact path list plus each file's length and mtime, so a
/// different set, or an edited file, parses afresh. The slot holds the `Arc`s
/// the session itself shares through `LoadedCellIndex`, not a second copy.
pub(crate) struct SharedParseCache {
    slot: std::sync::Mutex<Option<SharedParse>>,
}

impl SharedParseCache {
    pub(crate) const fn new() -> Self {
        Self { slot: std::sync::Mutex::new(None) }
    }

    /// The parse of `plugin_paths`, from the memo when it holds exactly this
    /// set. [`apply_exterior_processing`] runs on every fresh parse, so the one
    /// resident index serves an interior session and an exterior one alike - an
    /// interior-first session's first door outside no longer parses the whole
    /// load order again (#6591; FO4 + DLC was 2.85 s and a ~1.2 GB RSS peak).
    fn get_or_parse(
        &self,
        plugin_paths: &[&str],
        parse: impl FnOnce(&[&str]) -> anyhow::Result<(esm::records::EsmIndex, LoadOrder)>,
    ) -> anyhow::Result<(Arc<esm::records::EsmIndex>, Arc<LoadOrder>)> {
        let files = fingerprint(plugin_paths);
        {
            let slot = self.slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(shared) = slot.as_ref()
                && shared.files == files {
                    log::debug!("load-order parse: reusing the resident index ({} plugins)", files.len());
                    return Ok((Arc::clone(&shared.index), Arc::clone(&shared.load_order)));
                }
        }
        let (parsed, index_bytes) = crate::memory_report::allocator::retained_by(|| {
            let (mut index, load_order) = parse(plugin_paths)?;
            apply_exterior_processing(&mut index);
            // MRS-IDX-006 — the session keeps no unloaded cell's references.
            // Released here, while the index is still owned: each cell's
            // loader reads them back from its plugin.
            let started = std::time::Instant::now();
            let released = index.release_unloaded_references();
            if released > 0 {
                log::info!(
                    "Released {released} placed references until their cells load ({:.0} ms)",
                    started.elapsed().as_secs_f64() * 1000.0
                );
            }
            anyhow::Ok((Arc::new(index), Arc::new(load_order)))
        });
        let (index, load_order) = parsed?;
        let index_bytes = index_bytes.map(|bytes| bytes.max(0) as u64);
        *self.slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(SharedParse {
            files,
            index: Arc::clone(&index),
            load_order: Arc::clone(&load_order),
            index_bytes,
        });
        Ok((index, load_order))
    }

    /// The resident index and its total bytes, if a load order was parsed.
    fn resident(&self) -> Option<(Arc<esm::records::EsmIndex>, Option<u64>)> {
        let slot = self.slot.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        slot.as_ref().map(|shared| (Arc::clone(&shared.index), shared.index_bytes))
    }
}

static SHARED_PARSE: SharedParseCache = SharedParseCache::new();

/// The session's resident record index and its total bytes, for the memory
/// report (MRS-TEL-001). `None` before any load order is parsed.
pub(crate) fn resident_record_index() -> Option<(Arc<esm::records::EsmIndex>, Option<u64>)> {
    SHARED_PARSE.resident()
}

/// [`parse_record_indexes_in_load_order`] through the session's memo: the
/// per-door-transition entry point (#6123). The index is ready for both an
/// interior and an exterior session (#6591).
pub(crate) fn parse_record_indexes_shared(
    plugin_paths: &[&str],
) -> anyhow::Result<(Arc<esm::records::EsmIndex>, Arc<LoadOrder>)> {
    SHARED_PARSE.get_or_parse(plugin_paths, parse_record_indexes_in_load_order)
}

/// Where each plugin's record walk runs (#3813).
#[derive(Clone, Copy, Debug)]
enum PluginWalk {
    /// On the rayon pool, overlapping the other plugins' walks and this
    /// thread's reads of the plugins after it.
    Parallel,
    /// On the calling thread, finished before the next plugin is read: the
    /// pre-#3813 schedule, kept as the reference the equality tests compare
    /// the parallel walk against.
    #[cfg(test)]
    Inline,
}

fn parse_record_indexes_in_load_order_with_archive<F>(
    plugin_paths: &[&str],
    mut read_archive: F,
    walk: PluginWalk,
    policy: esm::records::list_merge::MergePolicy,
) -> anyhow::Result<(esm::records::EsmIndex, LoadOrder)>
where
    F: FnMut(&Path, &str) -> Option<Vec<u8>>,
{
    let load_order: Vec<String> = plugin_paths.iter().map(|p| plugin_basename_lc(p)).collect();
    let positions = load_positions(&load_order);
    if positions.len() != load_order.len() {
        let mut seen = std::collections::HashSet::with_capacity(load_order.len());
        let duplicate = load_order.iter().find(|name| !seen.insert(*name)).expect("a repeated name is why the lengths differ");
        return Err(anyhow::anyhow!(
            "Plugin '{}' appears twice in the load order — \
             a plugin can only be passed once",
            duplicate
        ));
    }
    // #1553 — companion `.STRINGS` language. Read once outside the loop.
    let strings_language = strings_language();
    // #7618 — a mod root's loose string tables serve whichever plugin they are named for.
    let loose_tables = loose_string_tables(&loose_dirs(&crate::cli_args::effective_args()));
    // M48 GUI-FONT-002 / -004 — the same language picks the Scaleform font configuration and the
    // translation table.
    byroredux_ui::set_text_languages(byroredux_plugin::esm::strings_table::language_candidates(&strings_language));
    // Catalog U4 — each plugin's `interface\translations\<stem>_<language>.txt` merges into that table, in load
    // order, as SKSE / F4SE do for every enabled plugin.
    byroredux_ui::set_translation_plugins(load_order.clone());

    // #1554 — global-slot assignment. Regular plugins consume a full
    // top-byte slot (0x00–0xFD); ESL / light-master plugins share the
    // 0xFE byte via a 12-bit sub-index; Starfield medium masters (#4639)
    // share the 0xFD byte via an 8-bit sub-index. Masters precede their
    // dependents, so a single forward pass assigns every slot before it's
    // referenced. A plugin past a space's ceiling stops the fold (LMC-ID-004
    // is not built).
    let mut slots: Vec<Option<esm::reader::GlobalSlot>> = Vec::with_capacity(plugin_paths.len());
    let mut dependencies: Vec<Vec<u32>> = Vec::with_capacity(plugin_paths.len());
    let mut next_regular: u16 = 0;
    let mut next_light: u16 = 0;
    let mut next_medium: u16 = 0;
    // LMC-REC-009 — the profile's game, from the base master: every plugin is read in its dialect.
    let mut profile_game: Option<esm::reader::ProfileGame> = None;

    // #3813 — a plugin's record walk reads nothing but its own bytes, remap
    // and string tables, so it runs on the rayon pool while this thread
    // reads the plugins after it. Everything order-dependent stays on this
    // thread, in load order: slot allocation, remaps (built from the slots
    // allocated so far), `read_archive`, and the `merge_from` fold below,
    // whose rules (#3403's last non-empty `game`, #3384's first non-NONE
    // `character_rules`, later records overriding earlier ones, #3543
    // tombstones) follow the fold order, never the order walks finish in.
    // The cost is memory: the largest plugin's bytes stay resident while
    // the others' indexes finish, so the parse-time peak rises by about that
    // file's size (`docs/engine/memory-budget.md`, "ESM Index").
    let plugin_count = plugin_paths.len();
    // Each walk's result and the plugin's content hash (LMC-ID-007), hashed on the walking thread from the bytes it
    // already holds.
    let mut walked: Vec<Option<(u64, anyhow::Result<esm::records::EsmIndex>)>> =
        plugin_paths.iter().map(|_| None).collect();
    let plugins = plugin_paths.iter().enumerate().zip(walked.iter_mut());
    rayon::in_place_scope(|scope| -> anyhow::Result<()> {
        for ((idx, path), walked) in plugins {
            // MRS-IDX-008 — mapped, and the walk gives the pages it has passed back, so a parse holds about a step of
            // the plugin where reading it whole held all of it.
            let file = esm::PluginFile::open(path)
                .map_err(|e| anyhow::anyhow!("Failed to read ESM '{}': {}", path, e))?;
            log::info!(
                "Parsing plugin {}/{} '{}' ({:.1} MB) at load-order index {}…",
                idx + 1,
                plugin_count,
                path,
                file.len() as f64 / 1_048_576.0,
                idx,
            );

            // Read the TES4 header once: masters (for the remap), the ESL
            // flag (slot assignment, #1554), and the Localized flag (the
            // .STRINGS guard, #1553).
            let (header, game) = {
                let mut reader = esm::reader::EsmReader::new(file.bytes());
                let header = reader.read_file_header().map_err(|e| {
                    anyhow::anyhow!("Failed to read TES4 header for '{}': {}", path, e)
                })?;
                let game = esm::reader::GameKind::from_header(
                    reader.variant(),
                    header.hedr_version,
                    header.record_version,
                );
                (header, game)
            };
            // LMC-REC-009 — the base master names the profile's game; a plugin whose header bands as another game is
            // read as the profile's anyway (the original engines read every plugin as their own game) and reported.
            let profile = *profile_game.get_or_insert(esm::reader::ProfileGame::of_header(game, header.hedr_version));
            if game != profile.kind {
                log::warn!(
                    "plugin '{}': its header reads as {:?}, the profile's game is {:?}; it is read as {:?} (LMC-REC-009)",
                    path,
                    game,
                    profile.kind,
                    profile.kind
                );
            }
            let game = profile.kind;

            // #8133 — no slot, no load: unremapped records keep their plugin-local mod index, which names whatever
            // plugin holds that slot, and would silently replace its records.
            let plugin_slot = allocate_global_slot(
                profile.is_light(header.record_flags),
                profile.is_medium(header.record_flags),
                &mut next_regular,
                &mut next_light,
                &mut next_medium,
            )
            .map_err(|e| anyhow::anyhow!("Plugin '{}': {}", path, e))?;
            slots.push(Some(plugin_slot));

            let remap = Some(build_remap_with_positions(path, &header, game, plugin_slot, &positions, &slots)?);
            let plugin_dependencies = header
                .master_files
                .iter()
                .map(|master| {
                    positions
                        .get(plugin_basename_lc(master).as_str())
                        .and_then(|&position| u32::try_from(position).ok())
                        .expect("validated master is present earlier in bounded load order")
                })
                .collect();
            dependencies.push(plugin_dependencies);
            // #1553 — this plugin's companion string tables, so localized
            // FULL/DESC/etc. lstring indices resolve to authored names
            // instead of `<lstring 0xNNNNNNNN>`. The RAII guard installs them
            // on the walking thread for exactly this plugin's walk, so each
            // plugin sees only its own tables.
            let tables = load_string_tables(
                header.localized,
                path,
                &strings_language,
                &loose_tables,
                &mut read_archive,
            );
            let walk_plugin = move || {
                let started = std::time::Instant::now();
                let _strings_guard = tables.map(esm::StringsTableGuard::new);
                let content_hash = plugin_content_hash(&file);
                // LMC-REC-010 — keep what no parser decodes of every plugin but the first, the game's own master.
                // LMC-ID-008 — a light or medium plugin's own records past its object space are masked into it;
                // say so, since two of them may then share an id.
                if !matches!(plugin_slot, esm::reader::GlobalSlot::Regular(_)) {
                    let outside = own_records_outside_object_space(esm::reader::EsmReader::over_file(&file), remap.as_ref().unwrap());
                    if let Some(first) = outside.first() {
                        log::warn!(
                            "plugin '{}' is a {} plugin, but {} of its own records have object ids its space cannot \
                             hold (first {:08X}); they are masked into it and may collide (LMC-ID-008)",
                            path,
                            if matches!(plugin_slot, esm::reader::GlobalSlot::Light(_)) { "light (0xFFF)" } else { "medium (0xFFFF)" },
                            outside.len(),
                            first
                        );
                    }
                }
                // MRS-IDX-006, -007 — the locator reads this plugin's placements from its file once their cell's copy is
                // released, so the walk stamps each with where it sits and the index keeps a decoder for the plugin.
                let backing = u16::try_from(idx).ok().map(|index| esm::records::PluginBacking {
                    index,
                    source: esm::cell::PluginSource::File(file.path().clone()),
                });
                let options = esm::records::ParseOptions { collect_opaque: idx > 0, game: Some(game), backing, ..Default::default() };
                let plugin_records = esm::records::parse_esm_file(&file, remap, options);
                log::info!(
                    "Walked plugin {}/{} '{}' in {:.2} s",
                    idx + 1,
                    plugin_count,
                    path,
                    started.elapsed().as_secs_f64(),
                );
                (content_hash, plugin_records)
            };
            match walk {
                PluginWalk::Parallel => scope.spawn(move |_| *walked = Some(walk_plugin())),
                #[cfg(test)]
                PluginWalk::Inline => *walked = Some(walk_plugin()),
            }
        }
        Ok(())
    })?;

    let mut merged = esm::records::EsmIndex::default();
    let mut provenance = esm::records::FoldProvenance::default();
    let mut opaque = esm::opaque::OpaqueStore::default();
    // LMC-REC-003 — independent overrides of a record with lists merge; a plugin depends on another when it declares it
    // as a master, directly or through its masters.
    let mut list_merge = esm::records::list_merge::ListMerge::new(policy);
    let requires = transitive_masters(&dependencies);
    let depends_on = |plugin: u32, master: u32| requires.depends_on(plugin, master);
    // #7250 — each slot's load-order position, once, instead of a scan of `slots` per record. The first holder of a
    // slot owns it, as `position` read it.
    let mut slot_owner: HashMap<esm::reader::GlobalSlot, usize> = HashMap::with_capacity(slots.len());
    for (position, slot) in slots.iter().enumerate() {
        if let Some(slot) = slot {
            slot_owner.entry(*slot).or_insert(position);
        }
    }
    let fold_started = std::time::Instant::now();
    let mut provenance_time = std::time::Duration::ZERO;
    let mut content_hashes = Vec::with_capacity(plugin_count);
    for (position, (path, walk)) in plugin_paths.iter().zip(walked).enumerate() {
        let (content_hash, plugin_records) = walk.expect("the scope joins every walk it spawned before returning");
        content_hashes.push(content_hash);
        let mut plugin_records = plugin_records.unwrap_or_else(|e| {
            log::warn!("Record parse failed for '{}': {}", path, e);
            esm::records::EsmIndex::default()
        });
        opaque.note_plugin(position, std::mem::take(&mut plugin_records.opaque_subrecords));
        // LMC-REC-007 — note who carried each record before the fold keeps the later one whole (#5428: the last
        // writer of a SCPT is the one whose body is live).
        let noted = std::time::Instant::now();
        provenance.note_plugin(position, &plugin_records, &merged, |form_id| {
            slot_owner.get(&global_slot_of(form_id)).copied()
        });
        let lists = list_merge.note_plugin(position, &plugin_records, &merged, &provenance, &depends_on);
        provenance_time += noted.elapsed();
        merged.merge_from(plugin_records);
        lists.apply(&mut merged);
    }
    let (overridden, injected) = provenance.counts();
    let (merged_lists, overruled) = list_merge.counts();
    let (opaque_forms, opaque_subs, opaque_bytes) = opaque.counts();
    log::info!(
        "load-order fold: {} plugins, {overridden} forms overridden, {injected} injected, {merged_lists} records \
         merged ({overruled} operations overruled, policy {}), {opaque_subs} undecoded sub-records of {opaque_forms} \
         forms kept ({opaque_bytes} bytes), in {:.2} s ({:.2} s of it provenance and merge)",
        plugin_paths.len(),
        list_merge.policy().name(),
        fold_started.elapsed().as_secs_f64(),
        provenance_time.as_secs_f64()
    );
    // #5627 — a WTHS child in a plugin diffs its template in a master
    // (Akila's weathers → Starfield.esm's roots), so the RFDP-chain
    // synthesis only resolves once every plugin is folded in.
    merged.synthesize_wths_weathers();
    merged.plugin_files = load_order.clone();
    let mut order = LoadOrder::with_dependencies(load_order, slots, dependencies);
    order.provenance = provenance;
    order.opaque = opaque;
    order.list_merge = list_merge;
    order.content_hashes = content_hashes;
    if merged.game == esm::reader::GameKind::Oblivion {
        // `engine_slot` is still `None` here, so this is the plugins' identity alone.
        let mut identity = order.identity();
        let mut present = [false; 252];
        for id in merged.record_types.keys() {
            if let esm::reader::GlobalSlot::Regular(slot @ 0..=0xfb) = global_slot_of(*id) {
                present[usize::from(slot)] = true;
            }
        }
        let occupied: Vec<_> = present.iter().enumerate().filter_map(|(slot, &used)| used.then_some(esm::reader::GlobalSlot::Regular(slot as u8))).collect();
        let slot = identity.allocate_engine_slot_avoiding(&occupied).map_err(anyhow::Error::msg)?;
        merged.install_oblivion_actor_values(slot).map_err(anyhow::Error::msg)?;
        log::info!("Installed 72 engine-supplied Oblivion actor-value records at {slot:?}");
        order.engine_slot = Some(slot);
    }
    Ok((merged, order))
}

/// Each plugin's masters, direct and through their own masters, from each plugin's direct master positions (every
/// master loads ahead of its dependents, so one pass in load order closes the set).
fn transitive_masters(dependencies: &[Vec<u32>]) -> MasterClosure {
    let words = dependencies.len().div_ceil(64);
    let mut rows: Vec<Vec<u64>> = Vec::with_capacity(dependencies.len());
    for masters in dependencies {
        // A plugin masters only plugins before it, so a row never needs bits past its own position.
        let mut row = vec![0u64; words.min(rows.len() / 64 + 1)];
        for &master in masters {
            let master = master as usize;
            if let Some(inherited) = rows.get(master) {
                for (word, inherited) in row.iter_mut().zip(inherited) {
                    *word |= inherited;
                }
                row[master / 64] |= 1 << (master % 64);
            }
        }
        rows.push(row);
    }
    MasterClosure { rows }
}

/// Which plugins each plugin masters, directly or through its masters: a bit per earlier plugin, so the closure of a
/// chain of N plugins costs N²/64 words to build, not N²/2 hash-set inserts (LMC-PERF-002).
struct MasterClosure {
    rows: Vec<Vec<u64>>,
}

impl MasterClosure {
    /// Whether the plugin at `plugin` declares the one at `master` as a master, directly or through its masters.
    fn depends_on(&self, plugin: u32, master: u32) -> bool {
        let master = master as usize;
        self.rows.get(plugin as usize).and_then(|row| row.get(master / 64)).is_some_and(|word| word >> (master % 64) & 1 == 1)
    }
}

/// The xxHash64 of a plugin's bytes (LMC-ID-007), taken a step at a time so the pass releases the pages behind it
/// (MRS-IDX-008): it equals `XxHash64::oneshot(0, bytes)`.
fn plugin_content_hash(file: &esm::PluginFile) -> u64 {
    use std::hash::Hasher;
    let mut hasher = twox_hash::XxHash64::with_seed(0);
    file.read_through(|step| hasher.write(step));
    hasher.finish()
}

/// The FormIDs, as written, of the records `reader` reads that are the plugin's own and lie past the object space of its
/// light or medium slot (LMC-ID-008, [`esm::reader::FormIdRemap::is_outside_own_object_space`]); a walk error ends the
/// count where it stopped, since the record walk reports it.
fn own_records_outside_object_space(mut reader: esm::reader::EsmReader<'_>, remap: &esm::reader::FormIdRemap) -> Vec<u32> {
    let mut outside = Vec::new();
    let _ = reader.for_each_record_header(reader.remaining(), |header| {
        if remap.is_outside_own_object_space(header.form_id) {
            outside.push(header.form_id);
        }
    });
    outside
}

/// Allocate one global load-order slot without ever entering reserved or
/// truncated FormID space. Regular plugins own `0x00..=0xFD` (`0xFE` is the
/// light-master space, `0xFF` is the alias-script owner range #5988); light masters
/// share `0xFE` through a 12-bit `0x000..=0xFFF` sub-index; Starfield
/// medium masters (#4639) share `0xFD` through an 8-bit sub-index.
///
/// A medium master's `0xFD` space can never collide with a regular plugin
/// because regular allocation stops at `0xFC` when medium masters are present
/// (leaving `0xFD` for medium), or at `0xFD` otherwise (leaving `0xFE` for light,
/// `0xFF` for alias owners #5988).
fn allocate_global_slot(
    light_master: bool,
    medium_master: bool,
    next_regular: &mut u16,
    next_light: &mut u16,
    next_medium: &mut u16,
) -> anyhow::Result<esm::reader::GlobalSlot> {
    const MAX_LIGHT_SLOT: u16 = 0x0FFF;
    const MAX_MEDIUM_SLOT: u16 = 0x00FF;
    // #5988 — `0xFF` is the top byte of the Papyrus VM's synthetic alias-script
    // owner ids (`ALIAS_OWNER_BASE`), and `is_alias_owner` classifies a FormID by
    // that byte alone. Regular plugins use `0x00..=0xFD` (254 slots) when no
    // medium masters are present, or `0x00..=0xFC` (253 slots) when medium
    // masters are present (since `0xFD` is the medium-master space).
    const MAX_REGULAR_SLOT_FULL: u16 = 0x00FD;     // 254 regular slots (0x00..=0xFD)
    const MAX_REGULAR_SLOT_WITH_MEDIUM: u16 = 0x00FC; // 253 regular slots (0x00..=0xFC)

    // Medium and light are mutually exclusive on the wire (a plugin is
    // one or the other); medium wins if a malformed file sets both.
    if medium_master {
        if *next_medium > MAX_MEDIUM_SLOT {
            anyhow::bail!("Load order exceeds the 256 medium-master slot limit (LMC-ID-004)");
        }
        if *next_regular > MAX_REGULAR_SLOT_WITH_MEDIUM {
            anyhow::bail!(
                "a regular plugin already holds the 0xFD byte the medium-master space needs — \
                 reorder the medium master earlier in the load order (LMC-ID-004)"
            );
        }
        let slot = esm::reader::GlobalSlot::Medium(*next_medium);
        *next_medium += 1;
        return Ok(slot);
    }
    if light_master {
        if *next_light > MAX_LIGHT_SLOT {
            anyhow::bail!("Load order exceeds the 4096 light-master slot limit (LMC-ID-004)");
        }
        let slot = esm::reader::GlobalSlot::Light(*next_light);
        *next_light += 1;
        return Ok(slot);
    }
    // #4639 — 0xFD belongs to the medium-master space once any medium
    // master has been allocated; shrink the regular ceiling accordingly.
    let max_regular = if *next_medium > 0 {
        MAX_REGULAR_SLOT_WITH_MEDIUM
    } else {
        MAX_REGULAR_SLOT_FULL
    };
    if *next_regular > max_regular {
        anyhow::bail!(
            "Load order exceeds the {} regular-plugin slot limit (LMC-ID-004)",
            max_regular + 1
        );
    }
    let slot = esm::reader::GlobalSlot::Regular(*next_regular as u8);
    *next_regular += 1;
    Ok(slot)
}

/// The game-text language token: `BYRO_STRINGS_LANG`, `"english"` by default (#1553). It picks
/// the `.STRINGS` companions and, since #7036, the Scaleform translation table
/// (`interface\translate_<language>.txt`).
///
/// #4168 — the default is a *token*, not a file-name segment. Only Skyrim spells the language
/// out in full (`Skyrim_english.STRINGS`); Fallout 4, Fallout 76 and Starfield ship the short tag
/// instead (`Fallout4_en.STRINGS` — the shipped `Fallout4 - Interface.ba2` contains no file whose
/// name holds "english" at all). The token is expanded to every shipped spelling by
/// `strings_table::language_candidates`, so `"english"` resolves on all four games and an
/// explicit `BYRO_STRINGS_LANG` (`ptbr`, `zhhans`, `russian`, …) is still honoured verbatim.
pub(crate) fn strings_language() -> String {
    std::env::var("BYRO_STRINGS_LANG").unwrap_or_else(|_| "english".to_string())
}

#[cfg(test)]
pub(crate) use tests::{
    build_record, build_tes4_for_game, build_tes4_with_masters, temporary_cell_plugin, wrap_group,
};

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::form_id::LocalFormId;
    use std::fs;

    /// Regression for #4073 (ESM-2026-09-09-D6-02). `install_strings_guard`
    /// used to have no way to tell "resolved zero tables" apart from normal
    /// operation in the logs. Extracted as a pure predicate so this is
    /// testable without a live logger (the codebase avoids installing a
    /// global `log::Log` inside a shared unit-test binary — see
    /// `crates/nif/tests/oblivion_stream_drift_corpus.rs`'s own comment on
    /// why that's only safe in a single-test integration binary).
    #[test]
    fn all_string_tables_missing_is_true_only_when_all_three_are_none() {
        assert!(
            all_string_tables_missing(&esm::StringTableSet::default()),
            "a fully-empty StringTableSet must be reported as all-missing"
        );

        let one_table = esm::StringsTable::parse(&[0u8; 8], false)
            .expect("an empty (count=0) STRINGS payload must parse");
        assert!(
            !all_string_tables_missing(&esm::StringTableSet {
                strings: Some(one_table),
                dlstrings: None,
                ilstrings: None,
            }),
            "even one resolved table must NOT count as all-missing — a mod \
             that ships only .STRINGS is normal, not a localization failure"
        );
    }

    /// SAVE-2 — resources resolved against one load order must not outlive a live load that re-parses
    /// different masters; an unchanged load order keeps them.
    #[test]
    fn a_changed_load_order_discards_the_load_order_resolved_caches() {
        use byroredux_core::character::{CharacterRuleset, LevelingModel};
        let order = |engine: u8| {
            let mut order = LoadOrder::new(
                vec!["Oblivion.esm".to_string()],
                vec![esm::reader::GlobalSlot::Regular(0)],
            );
            order.engine_slot = Some(esm::reader::GlobalSlot::Regular(engine));
            order
        };
        let mut world = byroredux_core::ecs::World::new();
        world.insert_resource(CharacterRuleset::new(LevelingModel::FO4));
        world.insert_resource(crate::cell_loader::reference_state::ScriptKilledCorpseForms::default());

        // First sight of a load order only records it.
        assert!(!discard_stale_load_order_caches(&mut world, &order(1)));
        assert!(world.try_resource::<CharacterRuleset>().is_some());
        // The same load order (the usual live load) keeps what was built.
        assert!(!discard_stale_load_order_caches(&mut world, &order(1)));
        assert!(world.try_resource::<CharacterRuleset>().is_some());
        // A moved engine slot drops them, so the next build resolves the new keys.
        assert!(discard_stale_load_order_caches(&mut world, &order(2)));
        assert!(world.try_resource::<CharacterRuleset>().is_none());
        assert!(world
            .try_resource::<crate::cell_loader::reference_state::ScriptKilledCorpseForms>()
            .is_none());
        // ...once: rebuilt resources survive the next call under the same load order.
        world.insert_resource(CharacterRuleset::new(LevelingModel::FO4));
        assert!(!discard_stale_load_order_caches(&mut world, &order(2)));
        assert!(world.try_resource::<CharacterRuleset>().is_some());
        // A changed plugin set is a changed load order even with the same engine slot.
        let mut other = order(2);
        other.names.push("Extra.esp".to_string());
        other.slots.push(Some(esm::reader::GlobalSlot::Regular(1)));
        assert!(discard_stale_load_order_caches(&mut world, &other));
    }

    /// SAVE-2 — the discard only helps if it runs before the once-built resources are read: pin the call
    /// ahead of the first build in the reference loader (a live load reaches it on every cell load).
    #[test]
    fn the_reference_loader_discards_stale_caches_before_building_them() {
        let source = include_str!("references/mod.rs");
        let discard = source
            .find("load_order::discard_stale_load_order_caches(world, load_order)")
            .expect("load_references_budgeted must call discard_stale_load_order_caches");
        for build in ["ScriptKilledCorpseForms>()", "build_character_ruleset(record_index)"] {
            let at = source.find(build).unwrap_or_else(|| panic!("`{build}` moved out of references/mod.rs"));
            assert!(discard < at, "the discard must precede `{build}`");
        }
    }

    #[test]
    fn resolver_exposes_engine_slot_without_aliasing_real_plugins() {
        let mut order = LoadOrder::new(
            vec!["oblivion.esm".into(), "example.esp".into()],
            vec![esm::reader::GlobalSlot::Regular(0), esm::reader::GlobalSlot::Regular(1)],
        );
        order.engine_slot = Some(esm::reader::GlobalSlot::Regular(2));
        let resolver = GlobalFormIdResolver::from_load_order(&order);
        for index in 0..72 {
            let key = 0x0200_0000 | (index + 1);
            let pair = resolver.resolve(key).unwrap();
            assert_eq!(pair.plugin, ENGINE_PLUGIN_ID);
            assert_eq!(pair.local.0, index + 1);
            assert_eq!(resolver.global_form_id(FormRef::new(pair.plugin.0.to_be_bytes(), pair.local.0)), Some(key));
        }
        assert_ne!(resolver.resolve(0x0100_0001).unwrap().plugin, ENGINE_PLUGIN_ID);
    }

    #[test]
    fn staged_resolver_is_available_before_consumers_and_rolls_back_on_cancel() {
        let mut world = byroredux_core::ecs::World::new();
        let old = std::sync::Arc::new(LoadOrder::all_regular(vec!["old.esm".into()]));
        install_form_resolver(&mut world, GlobalFormIdResolver::from_load_order(&old), old);
        let mut next = LoadOrder::all_regular(vec!["oblivion.esm".into()]);
        next.engine_slot = Some(esm::reader::GlobalSlot::Regular(1));
        let next = std::sync::Arc::new(next);
        let previous = PreviousFormResolver::install(&mut world, GlobalFormIdResolver::from_load_order(&next), next);
        let pair = world.try_resource::<LoadOrderIdentity>().unwrap().pair(0x0100_0001).unwrap();
        assert_eq!(pair.plugin, ENGINE_PLUGIN_ID);
        assert_eq!(world.try_resource::<GlobalFormIdResolver>().unwrap().resolve(0x0100_0001), Some(pair));
        previous.restore(&mut world);
        assert!(world.try_resource::<LoadOrderIdentity>().unwrap().pair(0x0100_0001).is_none());
        assert_eq!(world.try_resource::<GlobalFormIdResolver>().unwrap().resolve(1).unwrap().plugin, PluginId::from_filename("old.esm"));
        assert_eq!(world.try_resource::<ActiveLoadOrder>().unwrap().0.names[0], "old.esm");
    }

    #[test]
    fn oblivion_load_order_installs_engine_values_before_consumers_build() {
        let dir = tempfile::tempdir().unwrap();
        let mut header = build_tes4(0);
        header.drain(20..24); // Oblivion uses a 20-byte TES4 header.
        let master = dir.path().join("Oblivion.esm");
        let plugin = dir.path().join("Extra.esp");
        let mut weapon = build_weap(0x123, b"Fixture\0");
        weapon.drain(20..24);
        let mut group = wrap_group(b"WEAP", &weapon);
        group.drain(20..24);
        let group_len = group.len() as u32;
        group[4..8].copy_from_slice(&group_len.to_le_bytes());
        let mut master_bytes = header.clone();
        master_bytes.extend_from_slice(&group);
        fs::write(&master, &master_bytes).unwrap();
        fs::write(&plugin, &header).unwrap();
        let (index, order) = parse_record_indexes_in_load_order(&[master.to_str().unwrap(), plugin.to_str().unwrap()]).unwrap();
        let slot = esm::reader::GlobalSlot::Regular(2);
        assert_eq!(order.engine_slot, Some(slot));
        assert_eq!(index.actor_values.len(), 72);
        assert_eq!(index.health_actor_value_key(), Some(slot.compose(9)));
        let resolver = GlobalFormIdResolver::from_load_order(&order);
        assert_eq!(resolver.resolve(slot.compose(9)).unwrap().plugin, ENGINE_PLUGIN_ID);
        let mut world = byroredux_core::ecs::World::new();
        byroredux_scripting::install_actor_value_names(&mut world, &index);
        assert_eq!(world.try_resource::<byroredux_scripting::ActorValueNames>().unwrap().resolve("Health"), Some(slot.compose(9)));
    }

    #[test]
    #[ignore = "needs installed Oblivion.esm"]
    fn real_oblivion_load_order_avoids_unowned_record_slots() {
        let path = esm::test_paths::oblivion_data_dir().join("Oblivion.esm");
        assert!(path.is_file(), "missing {}", path.display());
        let (index, order) = parse_record_indexes_in_load_order(&[path.to_str().unwrap()]).unwrap();
        let slot = order.engine_slot.unwrap();
        let resolver = GlobalFormIdResolver::from_load_order(&order);
        assert_eq!(index.actor_values.len(), 72);
        for local in 1..=72 {
            let key = slot.compose(local);
            assert_eq!(resolver.resolve(key).unwrap().plugin, ENGINE_PLUGIN_ID);
            assert_eq!(index.record_types.get(&key), Some(b"AVIF"));
        }
        eprintln!("Oblivion master: {} AVIF records in {slot:?}", index.actor_values.len());
    }

    #[test]
    fn global_form_resolver_preserves_regular_plugin_identity() {
        let order = LoadOrder::new(
            vec!["Skyrim.esm".into(), "Update.esm".into()],
            vec![
                esm::reader::GlobalSlot::Regular(0),
                esm::reader::GlobalSlot::Regular(1),
            ],
        );

        assert_eq!(
            GlobalFormIdResolver::from_load_order(&order).resolve(0x0112_3456),
            Some(FormIdPair {
                plugin: PluginId::from_filename("Update.esm"),
                local: LocalFormId(0x0012_3456),
            })
        );
        assert_eq!(
            GlobalFormIdResolver::from_load_order(&order).global_form_id(FormRef::new(
                PluginId::from_filename("Update.esm").0.to_be_bytes(),
                0x0012_3456,
            )),
            Some(0x0112_3456)
        );
    }

    #[test]
    fn global_form_resolver_projects_directional_faction_relationships_once() {
        let order = LoadOrder::new(
            vec!["FalloutNV.esm".into()],
            vec![esm::reader::GlobalSlot::Regular(0)],
        );
        let faction = |form_id, relations| esm::records::FactionRecord {
            form_id,
            editor_id: format!("Faction{form_id:08X}"),
            full_name: String::new(),
            flags: 0,
            relations,
            ranks: Vec::new(),
            reputation: None,
            vendor: None,
            crime: None,
        };
        let factions = HashMap::from([
            (
                0x0000_0100,
                faction(
                    0x0000_0100,
                    vec![esm::records::FactionRelation {
                        other_faction: 0x0000_0200,
                        modifier: -40,
                        combat_reaction: 9,
                    }],
                ),
            ),
            (0x0000_0200, faction(0x0000_0200, Vec::new())),
        ]);
        let resolver = GlobalFormIdResolver::from_load_order_with_records_and_factions(
            &order,
            &HashMap::new(),
            &factions,
        );
        let source = FormRef::new(
            PluginId::from_filename("FalloutNV.esm").0.to_be_bytes(),
            0x100,
        );
        let target = FormRef::new(
            PluginId::from_filename("FalloutNV.esm").0.to_be_bytes(),
            0x200,
        );
        let catalog = resolver.faction_relationships();
        let relationship = catalog.relationship(source, target).unwrap();

        assert_eq!(relationship.modifier(), -40);
        assert_eq!(relationship.combat_reaction_raw(), 9);
        assert!(catalog.relationship(target, source).is_none());
        assert!(!catalog.truncated());
    }

    #[test]
    fn global_form_resolver_preserves_light_plugin_identity() {
        let order = LoadOrder::new(
            vec!["Creation.esl".into()],
            vec![esm::reader::GlobalSlot::Light(5)],
        );

        assert_eq!(
            GlobalFormIdResolver::from_load_order(&order).resolve(0xFE00_5ABC),
            Some(FormIdPair {
                plugin: PluginId::from_filename("Creation.esl"),
                local: LocalFormId(0xABC),
            })
        );
    }

    #[test]
    fn global_form_resolver_projects_regular_and_light_plugins_in_load_order() {
        let order = LoadOrder::with_dependencies(
            vec!["Skyrim.esm".into(), "Creation.esl".into()],
            vec![
                Some(esm::reader::GlobalSlot::Regular(0)),
                Some(esm::reader::GlobalSlot::Light(5)),
            ],
            vec![vec![], vec![0]],
        );
        let catalog = GlobalFormIdResolver::from_load_order_with_records(
            &order,
            &HashMap::from([(0xFE00_5ABC, *b"STAT")]),
        )
        .content_catalog();

        assert_eq!(catalog.plugin(0).unwrap().name(), "Skyrim.esm");
        assert_eq!(catalog.plugin(0).unwrap().kind(), PluginKind::Regular);
        assert_eq!(catalog.plugin(1).unwrap().name(), "Creation.esl");
        assert_eq!(catalog.plugin(1).unwrap().kind(), PluginKind::Light);
        assert_eq!(catalog.find("CREATION.ESL").unwrap().0, 1);
        assert_eq!(catalog.plugin(1).unwrap().dependencies(), &[0]);
        assert_eq!(
            catalog
                .record(byroredux_sdk::identity::FormRef::new(
                    PluginId::from_filename("Creation.esl").0.to_be_bytes(),
                    0xabc,
                ))
                .unwrap()
                .record_type(),
            *b"STAT"
        );
        assert_eq!(
            catalog.qualify_form("creation.esl", 0xabc),
            Some(byroredux_sdk::identity::FormRef::new(
                PluginId::from_filename("Creation.esl").0.to_be_bytes(),
                0xabc,
            ))
        );
        assert_eq!(catalog.qualify_form("Creation.esl", 0x1000), None);
    }

    /// FO3+/TES5 24-byte-header record: `type + size + flags + form_id +
    /// 8-byte trailer`, then `[subtype, u16 len, data]` sub-records.
    pub(crate) fn build_record(
        typ: &[u8; 4],
        form_id: u32,
        subs: &[(&[u8; 4], Vec<u8>)],
    ) -> Vec<u8> {
        let mut sub_data = Vec::new();
        for (st, data) in subs {
            sub_data.extend_from_slice(*st);
            sub_data.extend_from_slice(&(data.len() as u16).to_le_bytes());
            sub_data.extend_from_slice(data);
        }
        let mut buf = Vec::new();
        buf.extend_from_slice(typ);
        buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes()); // flags
        buf.extend_from_slice(&form_id.to_le_bytes());
        buf.extend_from_slice(&[0u8; 8]); // trailer
        buf.extend_from_slice(&sub_data);
        buf
    }

    pub(crate) fn wrap_group(label: &[u8; 4], record: &[u8]) -> Vec<u8> {
        let total = 24 + record.len();
        let mut buf = Vec::new();
        buf.extend_from_slice(b"GRUP");
        buf.extend_from_slice(&(total as u32).to_le_bytes());
        buf.extend_from_slice(label);
        buf.extend_from_slice(&0u32.to_le_bytes()); // group_type = top
        buf.extend_from_slice(&[0u8; 8]);
        buf.extend_from_slice(record);
        buf
    }

    /// TES4 with explicit record `flags` (0x80 = Localized, 0x0200 = ESL)
    /// + a Skyrim HEDR version.
    fn build_tes4(flags: u32) -> Vec<u8> {
        let mut hedr = Vec::new();
        hedr.extend_from_slice(b"HEDR");
        hedr.extend_from_slice(&12u16.to_le_bytes());
        hedr.extend_from_slice(&1.7f32.to_le_bytes()); // Skyrim
        hedr.extend_from_slice(&0u32.to_le_bytes());
        hedr.extend_from_slice(&0u32.to_le_bytes());
        let mut buf = Vec::new();
        buf.extend_from_slice(b"TES4");
        buf.extend_from_slice(&(hedr.len() as u32).to_le_bytes());
        buf.extend_from_slice(&flags.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&[0u8; 8]);
        buf.extend_from_slice(&hedr);
        buf
    }

    /// Synthetic `.STRINGS`: `[count][data_size][id,offset…][blob]` with
    /// bare null-terminated strings (no length prefix).
    pub(super) fn build_strings_file(entries: &[(u32, &str)]) -> Vec<u8> {
        let mut blob = Vec::new();
        let mut offsets = Vec::new();
        for (_, s) in entries {
            offsets.push(blob.len() as u32);
            blob.extend_from_slice(s.as_bytes());
            blob.push(0);
        }
        let mut out = Vec::new();
        out.extend_from_slice(&(entries.len() as u32).to_le_bytes());
        out.extend_from_slice(&(blob.len() as u32).to_le_bytes());
        for (i, (id, _)) in entries.iter().enumerate() {
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&offsets[i].to_le_bytes());
        }
        out.extend_from_slice(&blob);
        out
    }

    /// A WEAP record at raw `form_id` whose FULL sub-record carries `full`:
    /// a 4-byte lstring id in a Localized plugin, a zstring otherwise.
    pub(super) fn build_weap(form_id: u32, full: &[u8]) -> Vec<u8> {
        let mut weap_subs = Vec::<(&[u8; 4], Vec<u8>)>::new();
        weap_subs.push((b"EDID", b"TestBlade\0".to_vec()));
        weap_subs.push((b"FULL", full.to_vec()));
        weap_subs.push((b"DATA", {
            let mut d = Vec::new();
            d.extend_from_slice(&100u32.to_le_bytes()); // value
            d.extend_from_slice(&0u32.to_le_bytes()); // health
            d.extend_from_slice(&1.5f32.to_le_bytes()); // weight
            d.extend_from_slice(&15u16.to_le_bytes()); // damage
            d.push(0);
            d.push(0);
            d
        }));
        build_record(b"WEAP", form_id, &weap_subs)
    }

    /// A single-WEAP plugin (FULL = lstring id 0x0001) with TES4 `flags`
    /// and the WEAP at raw `weap_form_id`, written to `dir/<stem>.esm`.
    /// Returns the path.
    fn write_weap_plugin(
        dir: &Path,
        stem: &str,
        flags: u32,
        weap_form_id: u32,
    ) -> std::path::PathBuf {
        let weap = build_weap(weap_form_id, &0x0001u32.to_le_bytes());
        let group = wrap_group(b"WEAP", &weap);
        let mut esm_bytes = build_tes4(flags);
        esm_bytes.extend_from_slice(&group);
        let path = dir.join(format!("{stem}.esm"));
        fs::write(&path, &esm_bytes).unwrap();
        path
    }

    #[test]
    fn regular_slot_allocator_refuses_past_limit() {
        let mut next_regular = 0;
        let mut next_light = 0;
        let mut next_medium = 0;
        // 254 regular slots: 0x00..=0xFD (254 slots)
        for expected in 0u16..254 {
            assert_eq!(
                allocate_global_slot(false, false, &mut next_regular, &mut next_light, &mut next_medium).unwrap(),
                esm::reader::GlobalSlot::Regular(expected as u8),
            );
        }
        // 255th plugin (index 254) is refused
        assert!(allocate_global_slot(false, false, &mut next_regular, &mut next_light, &mut next_medium).is_err());
    }

    #[test]
    fn light_slot_allocator_refuses_past_limit() {
        let mut next_regular = 0;
        let mut next_light = 0;
        let mut next_medium = 0;
        // 4096 light slots: 0x000..=0xFFF
        for expected in 0u16..4096 {
            assert_eq!(
                allocate_global_slot(true, false, &mut next_regular, &mut next_light, &mut next_medium).unwrap(),
                esm::reader::GlobalSlot::Light(expected),
            );
        }
        // 4097th light plugin is refused
        assert!(allocate_global_slot(true, false, &mut next_regular, &mut next_light, &mut next_medium).is_err());
    }

    /// #8133 — a plugin with no global slot left stops the fold. Folded with no remap its records keep their
    /// plugin-local mod index, which names whatever plugin holds that slot, and silently replace its records.
    #[test]
    fn a_plugin_past_the_regular_slot_ceiling_stops_the_fold() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, masters: &[&str]| {
            let path = dir.path().join(name);
            fs::write(&path, build_tes4_with_masters(0, masters)).unwrap();
            path.to_string_lossy().into_owned()
        };
        let mut paths = vec![write("base.esm", &[])];
        paths.extend((1..254).map(|i| write(&format!("mod{i:03}.esp"), &["base.esm"])));
        let fold = |paths: &[String]| {
            let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
            parse_record_indexes_in_load_order(&refs)
        };
        let (_, order) = fold(&paths).expect("254 regular plugins each have a slot");
        assert_eq!(order.slots().last(), Some(&Some(esm::reader::GlobalSlot::Regular(0xFD))));

        paths.push(write("onetoomany.esp", &["base.esm"]));
        let error = fold(&paths).err().expect("the 255th regular plugin has no slot").to_string();
        assert!(error.contains("onetoomany.esp") && error.contains("254"), "{error}");
    }

    /// #1553 / SK-D4-02 — end-to-end wiring: a Localized plugin on disk
    /// with a sibling `Strings/<stem>_english.STRINGS` must resolve its
    /// FULL lstring indices to authored names through
    /// `parse_record_indexes_in_load_order`. Pre-fix the loader + guard
    /// existed but were never wired, so every localized name stayed a
    /// `<lstring 0x…>` placeholder.
    #[test]
    fn localized_plugin_resolves_names_through_load_order() {
        let dir = tempfile::tempdir().unwrap();
        let stem = "TestPlugin";
        let esm_path = write_weap_plugin(dir.path(), stem, 0x80, 0xBEEF);

        let strings_dir = dir.path().join("Strings");
        fs::create_dir(&strings_dir).unwrap();
        fs::write(
            strings_dir.join(format!("{stem}_english.STRINGS")),
            build_strings_file(&[(0x0001, "Iron Sword")]),
        )
        .unwrap();

        let path_str = esm_path.to_str().unwrap();
        let (index, _order) = parse_record_indexes_in_load_order(&[path_str]).unwrap();
        let item = index.items.get(&0xBEEF).expect("WEAP indexed");
        assert_eq!(index.record_types.get(&0xBEEF), Some(b"WEAP"));
        assert_eq!(
            item.common.full_name, "Iron Sword",
            "the load-order wiring must install the .STRINGS guard so the \
             FULL lstring resolves (not the <lstring 0x…> placeholder)"
        );
    }

    /// #2912 — shipping installs keep localized tables in BSA/BA2 archives.
    /// The load-order path must consult that source when no loose override is
    /// present, without teaching the plugin parser about archive formats.
    #[test]
    fn localized_plugin_resolves_names_from_archive_source() {
        let dir = tempfile::tempdir().unwrap();
        let stem = "PackedPlugin";
        let esm_path = write_weap_plugin(dir.path(), stem, 0x80, 0xBEEF);
        let packed = build_strings_file(&[(0x0001, "Packed Sword")]);
        let mut requested = Vec::new();

        let path_str = esm_path.to_str().unwrap();
        let (index, _order) = parse_record_indexes_in_load_order_with_archive(
            &[path_str],
            |_plugin_path, relative_path| {
                requested.push(relative_path.to_owned());
                (relative_path == r"strings\PackedPlugin_english.STRINGS").then(|| packed.clone())
            },
            PluginWalk::Parallel,
            esm::records::list_merge::MergePolicy::default(),
        )
        .unwrap();

        assert_eq!(index.items[&0xBEEF].common.full_name, "Packed Sword");
        assert!(requested.contains(&r"strings\PackedPlugin_english.STRINGS".to_owned()));
    }

    /// Control: the SAME Localized plugin WITHOUT the companion file keeps
    /// the placeholder — proving the resolution above came from the wired
    /// guard reading the on-disk table, not some other path.
    #[test]
    fn localized_plugin_without_strings_keeps_placeholder() {
        let dir = tempfile::tempdir().unwrap();
        let esm_path = write_weap_plugin(dir.path(), "NoStrings", 0x80, 0xBEEF);

        let path_str = esm_path.to_str().unwrap();
        let (index, _order) = parse_record_indexes_in_load_order(&[path_str]).unwrap();
        let item = index.items.get(&0xBEEF).expect("WEAP indexed");
        assert_eq!(item.common.full_name, "<lstring 0x00000001>");
    }

    /// #2907 + #2912 — validate both load-order folding and archive-backed
    /// localization against the shipped Skyrim master.
    #[test]
    #[ignore = "needs Skyrim SE game data on disk"]
    fn real_skyrim_load_order_preserves_categories_and_resolves_archive_strings() {
        let data = byroredux_plugin::esm::test_paths::skyrim_se_data_dir();
        if !data.is_dir() {
            byroredux_plugin::esm::test_paths::require_or_skip(&format!("Skyrim SE game data {data:?}"));
            return;
        }
        let master = data.join("Skyrim.esm");
        let bytes = std::fs::read(&master).expect("read Skyrim.esm");
        let direct = esm::records::parse_esm(&bytes).expect("parse Skyrim.esm directly");
        let master_str = master.to_str().unwrap();
        let (merged, _) = parse_record_indexes_in_load_order(&[master_str]).unwrap();

        assert_eq!(merged.total(), direct.total());
        assert_eq!(merged.idle_animations.len(), direct.idle_animations.len());
        assert!(merged.idle_animations.len() > 3_000);

        let names: Vec<_> = merged
            .items
            .values()
            .map(|item| item.common.full_name.as_str())
            .filter(|name| !name.is_empty())
            .collect();
        assert!(names.len() > 1_000, "too few resolved Skyrim item names");
        assert!(
            names.iter().all(|name| !name.starts_with("<lstring ")),
            "archive-backed tables must resolve every non-empty item name"
        );
    }

    /// #1554 / SK-D4-03 — end-to-end: an ESL-flagged (TES4 0x0200) plugin's
    /// own forms must land in the 0xFE light space through the load-order
    /// path, NOT at a flat top-byte index. The single ESL with no masters
    /// gets light sub-index 0, so a self-ref WEAP at raw 0x0000_0800
    /// resolves to 0xFE00_0800 in the merged index. Pre-fix the 0x0200
    /// flag was never read and the form kept its raw 0x0000_0800 id.
    #[test]
    fn esl_plugin_own_forms_land_in_light_space() {
        let dir = tempfile::tempdir().unwrap();
        // Self-ref object id 0x800 (within the 12-bit ESL object range).
        let esm_path = write_weap_plugin(dir.path(), "EslMod", 0x0200, 0x0000_0800);

        let path_str = esm_path.to_str().unwrap();
        let (index, _order) = parse_record_indexes_in_load_order(&[path_str]).unwrap();
        assert!(
            index.items.contains_key(&0xFE00_0800),
            "ESL self-ref form must remap into the 0xFE light space (sub-index 0), \
             got keys: {:?}",
            index.items.keys().collect::<Vec<_>>()
        );
        assert!(
            !index.items.contains_key(&0x0000_0800),
            "the raw pre-remap id must not survive — that's the #1554 bug"
        );
    }

    /// LMC-ID-008 — a light plugin's own records past its 12-bit object space are found from the record headers
    /// alone; the ones inside it are not.
    #[test]
    fn a_light_plugins_records_past_its_object_space_are_counted() {
        let mut bytes = build_tes4(0x0200);
        let mut weapons = build_weap(0x0000_1800, &1u32.to_le_bytes());
        weapons.extend(build_weap(0x0000_0800, &1u32.to_le_bytes()));
        bytes.extend(wrap_group(b"WEAP", &weapons));
        let remap = esm::reader::FormIdRemap {
            plugin_slot: esm::reader::GlobalSlot::Light(0),
            master_slots: Vec::new(),
            scheme: Default::default(),
        };
        assert_eq!(own_records_outside_object_space(esm::reader::EsmReader::new(&bytes), &remap), [0x0000_1800]);
    }

    /// LMC-ID-007 — a plugin's content hash is the same whether the plugin is hashed whole or a step at a time over the
    /// mapped file (MRS-IDX-008), for a file that spans several steps and one that does not reach a whole step.
    #[test]
    fn a_plugin_hashes_the_same_a_step_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        for len in [0usize, 1, 1000, 64 * 1024, 5 * 64 * 1024 + 17] {
            let bytes: Vec<u8> = (0..len).map(|i| (i.wrapping_mul(2654435761) >> 7) as u8).collect();
            let path = dir.path().join(format!("plugin{len}.esm"));
            std::fs::write(&path, &bytes).unwrap();
            let file = esm::PluginFile::open(&path).unwrap();
            assert_eq!(plugin_content_hash(&file), twox_hash::XxHash64::oneshot(0, &bytes), "{len} bytes");
        }
    }

    /// LMC-REC-009 — the base master names the profile's game, and every plugin is read as it: a plugin whose header
    /// bands as Fallout 3 / New Vegas (HEDR 0.94, record version 0) in a Skyrim SE profile is read as Skyrim, its
    /// `0x200` bit is Skyrim SE's light flag, and its own record lands in the light space.
    #[test]
    fn every_plugin_is_read_as_the_profiles_game() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("Base.esm");
        fs::write(&base, build_tes4_with_masters(0, &[])).unwrap();
        let mut plugin = build_tes4_with_masters(0x0200, &["Base.esm"]);
        plugin[30..34].copy_from_slice(&0.94f32.to_le_bytes()); // the HEDR version, after the 24-byte header and HEDR's 6
        plugin.extend(wrap_group(b"WEAP", &build_weap(0x0100_0800, &1u32.to_le_bytes())));
        let path = dir.path().join("OldHeader.esp");
        fs::write(&path, &plugin).unwrap();
        let own = esm::reader::EsmReader::new(&plugin).read_file_header().unwrap();
        assert!(!own.light_master, "read on its own, the header is Fallout 3 / New Vegas, which has no light plugins");

        let (index, _) = parse_record_indexes_in_load_order(&[base.to_str().unwrap(), path.to_str().unwrap()]).unwrap();
        assert!(index.items.contains_key(&0xFE00_0800), "{:?}", index.items.keys().collect::<Vec<_>>());
        assert_eq!(index.game, esm::reader::GameKind::Skyrim);
    }

    // ── EX-09/17 item 8 (#2370) — load-order conformance fixtures ──────
    //
    // The synthetic fixtures above exercise a single plugin (or two
    // disjoint statics); `crates/plugin/src/esm/cell/tests/merge.rs`
    // exercises `EsmCellIndex::merge_from` directly with hand-built
    // `CellData`/`WorldspaceRecord` values — real coverage of the merge
    // *algorithm*, but never through the actual multi-plugin load-order
    // pipeline (`parse_record_indexes_in_load_order`: on-disk files, real
    // MAST-based FormID remap, per-plugin parse feeding the running merge).
    // These fixtures close that gap with a real base-game→DLC→mod chain,
    // three plugins deep so a load order longer than the merge tests'
    // two-plugin base/child pair is actually exercised.

    /// TES4 with explicit `flags` + a Skyrim HEDR + a MAST sub-record per
    /// declared master. Extends [`build_tes4`] (which has no master-list
    /// capability) — the parser only reads `MAST`'s null-terminated name,
    /// no companion `DATA` size placeholder, so this is the minimum wire
    /// form `read_file_header` needs.
    pub(crate) fn build_tes4_with_masters(flags: u32, masters: &[&str]) -> Vec<u8> {
        build_tes4_for_game(1.7, flags, masters) // Skyrim
    }

    /// [`build_tes4_with_masters`] for the game a `HEDR` version names (1.34 is New Vegas).
    pub(crate) fn build_tes4_for_game(hedr_version: f32, flags: u32, masters: &[&str]) -> Vec<u8> {
        let mut hedr = Vec::new();
        hedr.extend_from_slice(b"HEDR");
        hedr.extend_from_slice(&12u16.to_le_bytes());
        hedr.extend_from_slice(&hedr_version.to_le_bytes());
        hedr.extend_from_slice(&0u32.to_le_bytes());
        hedr.extend_from_slice(&0u32.to_le_bytes());
        let mut sub_data = hedr;
        for master in masters {
            sub_data.extend_from_slice(b"MAST");
            let name = format!("{master}\0");
            sub_data.extend_from_slice(&(name.len() as u16).to_le_bytes());
            sub_data.extend_from_slice(name.as_bytes());
        }
        let mut buf = Vec::new();
        buf.extend_from_slice(b"TES4");
        buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&flags.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&[0u8; 8]);
        buf.extend_from_slice(&sub_data);
        buf
    }

    #[test]
    fn parsed_master_lists_become_sdk_dependency_edges() {
        let dir = tempfile::tempdir().unwrap();
        let skyrim = dir.path().join("Skyrim.esm");
        let update = dir.path().join("Update.esm");
        let example = dir.path().join("Example.esp");
        fs::write(&skyrim, build_tes4_with_masters(0, &[])).unwrap();
        fs::write(&update, build_tes4_with_masters(0, &["Skyrim.esm"])).unwrap();
        fs::write(
            &example,
            build_tes4_with_masters(0, &["Skyrim.esm", "Update.esm"]),
        )
        .unwrap();

        let paths = [
            skyrim.to_str().unwrap(),
            update.to_str().unwrap(),
            example.to_str().unwrap(),
        ];
        let (_, order) = parse_record_indexes_in_load_order(&paths).unwrap();
        let catalog = GlobalFormIdResolver::from_load_order(&order).content_catalog();

        assert!(catalog.plugin(0).unwrap().dependencies().is_empty());
        assert_eq!(catalog.plugin(1).unwrap().dependencies(), &[0]);
        assert_eq!(catalog.plugin(2).unwrap().dependencies(), &[0, 1]);
    }

    /// A REFR with just `NAME` (base object) + zeroed `DATA` (pos/rot) —
    /// the minimum `parse_refr_group` needs to register a placement — at
    /// raw local `form_id`, optionally carrying the Deleted flag (0x20).
    fn build_refr_record(form_id: u32, base_form_id: u32, deleted: bool) -> Vec<u8> {
        let mut sub_data = Vec::new();
        sub_data.extend_from_slice(b"NAME");
        sub_data.extend_from_slice(&4u16.to_le_bytes());
        sub_data.extend_from_slice(&base_form_id.to_le_bytes());
        sub_data.extend_from_slice(b"DATA");
        sub_data.extend_from_slice(&24u16.to_le_bytes());
        sub_data.extend_from_slice(&[0u8; 24]);
        let mut buf = Vec::new();
        buf.extend_from_slice(b"REFR");
        buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(if deleted { 0x0000_0020u32 } else { 0 }).to_le_bytes());
        buf.extend_from_slice(&form_id.to_le_bytes());
        buf.extend_from_slice(&[0u8; 8]);
        buf.extend_from_slice(&sub_data);
        buf
    }

    /// An interior CELL record at raw local `form_id` (empty EDID, so
    /// cross-plugin identity matches purely on FormID — same as
    /// `parse_interior_without_edid_uses_form_id_identity_and_keeps_children`
    /// in `crates/plugin`), followed by a persistent-children GRUP (type 8)
    /// wrapping `refrs`. An empty `refrs` still emits the children GRUP —
    /// real partial-override CELLs commonly carry an empty/tombstone-only
    /// children group.
    fn build_cell_with_children(form_id: u32, refrs: &[Vec<u8>]) -> Vec<u8> {
        build_cell_with_group(form_id, 8, refrs)
    }

    /// [`build_cell_with_children`] with the children GRUP of the given type.
    fn build_cell_with_group(form_id: u32, group_type: u32, refrs: &[Vec<u8>]) -> Vec<u8> {
        let mut cell_subs = Vec::new();
        cell_subs.extend_from_slice(b"DATA");
        cell_subs.extend_from_slice(&1u16.to_le_bytes());
        cell_subs.push(0x01); // is_interior
        let mut cell = Vec::new();
        cell.extend_from_slice(b"CELL");
        cell.extend_from_slice(&(cell_subs.len() as u32).to_le_bytes());
        cell.extend_from_slice(&0u32.to_le_bytes());
        cell.extend_from_slice(&form_id.to_le_bytes());
        cell.extend_from_slice(&[0u8; 8]);
        cell.extend_from_slice(&cell_subs);

        let refr_payload: Vec<u8> = refrs.iter().flatten().copied().collect();
        let mut children = Vec::new();
        children.extend_from_slice(b"GRUP");
        children.extend_from_slice(&((24 + refr_payload.len()) as u32).to_le_bytes());
        children.extend_from_slice(&form_id.to_le_bytes()); // group label = owning CELL's raw form_id
        children.extend_from_slice(&group_type.to_le_bytes()); // 8 = persistent, 9 = temporary
        children.extend_from_slice(&[0u8; 8]);
        children.extend_from_slice(&refr_payload);
        cell.extend_from_slice(&children);
        cell
    }

    /// Write a TES4(masters) + top-level `CELL` GRUP plugin to
    /// `dir/<stem>.esm` and return its path.
    fn write_cell_plugin(
        dir: &Path,
        stem: &str,
        masters: &[&str],
        cell: &[u8],
    ) -> std::path::PathBuf {
        let mut esm_bytes = build_tes4_with_masters(0, masters);
        esm_bytes.extend_from_slice(&wrap_group(b"CELL", cell));
        let path = dir.join(format!("{stem}.esm"));
        fs::write(&path, &esm_bytes).unwrap();
        path
    }

    /// A master on disk with one interior cell `0x1000` placing `ids` as temporary references.
    pub(crate) fn temporary_cell_plugin(dir: &Path, stem: &str, ids: &[u32]) -> std::path::PathBuf {
        let refrs: Vec<Vec<u8>> = ids.iter().map(|&id| build_refr_record(id, 0xAAA1, false)).collect();
        write_cell_plugin(dir, stem, &[], &build_cell_with_group(0x1000, 9, &refrs))
    }

    /// MRS-IDX-006 (#8040) — the engine's index comes through the shared parse, so that is where
    /// unloaded cells' references are let go. The direct parse the tools use keeps them all.
    #[test]
    fn the_shared_parse_releases_cell_references_and_reads_them_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = temporary_cell_plugin(dir.path(), "release", &[0x2001, 0x2002]);
        let paths = [path.to_str().unwrap()];

        let (whole, _) = parse_record_indexes_in_load_order(&paths).unwrap();
        let (shared, _) = parse_record_indexes_shared(&paths).unwrap();

        let held = |index: &esm::records::EsmIndex| -> usize {
            index.cells.cells.values().map(|cell| cell.references.len()).sum()
        };
        assert_eq!((held(&whole), held(&shared)), (2, 0));
        let cell = shared.cells.cells.values().next().expect("the one interior");
        assert_eq!(cell.reference_count(), 2);
        let ids: Vec<u32> = shared.cells.references_of(cell).iter().map(|placed| placed.form_id).collect();
        assert_eq!(ids, [0x2001, 0x2002]);
    }

    /// #8035 — a released cell holds only some of its references, so a loader that read
    /// `references` would spawn part of the cell. Each reads them through `references_of`.
    #[test]
    fn every_cell_loader_reads_through_references_of() {
        for (loader, source) in [
            ("load.rs", include_str!("load.rs")),
            ("exterior/apply_job.rs", include_str!("exterior/apply_job.rs")),
            ("refr.rs", include_str!("refr.rs")),
            ("streaming/pre_parse.rs", include_str!("../streaming/pre_parse.rs")),
        ] {
            let production = byroredux_core::source_scan::strip_test_modules(source);
            assert!(production.contains("references_of("), "{loader} no longer reads through `references_of`");
            assert!(!production.contains("cell.references."), "{loader} reads `references` directly");
        }
    }

    /// #2370 EX-09/17 item 8 — a real 3-plugin chain (base → DLC → mod)
    /// through the actual `parse_record_indexes_in_load_order` pipeline
    /// (on-disk files, MAST-based FormID remap), not just the merge
    /// algorithm exercised in isolation. Covers item 5 (partial-CELL
    /// override keeps untouched base REFRs — already working) and item 7
    /// (cross-plugin REFR delete — this session's fix) composing across
    /// more than two plugins: the DLC's deletion of `refr_a` must survive
    /// into the mod's own override round, and the mod's own re-placement
    /// of a REFR at `refr_a`'s old FormID must still win (a legitimate
    /// later un-delete, not blocked by the earlier deletion).
    #[test]
    fn three_plugin_chain_composes_refr_merge_and_cross_plugin_delete() {
        let dir = tempfile::tempdir().unwrap();

        // base.esm (0 masters): CELL 0x1000 with REFR-A (0x2001) and
        // REFR-B (0x2002), both self-ref (top byte 0 == 0 masters).
        let base_cell = build_cell_with_children(
            0x0000_1000,
            &[
                build_refr_record(0x0000_2001, 0xAAA1, false),
                build_refr_record(0x0000_2002, 0xAAA2, false),
            ],
        );
        let base_path = write_cell_plugin(dir.path(), "base", &[], &base_cell);

        // dlc.esm (master: base.esm): overrides CELL 0x1000 — deletes
        // REFR-A, changes REFR-B's base object. Both REFRs reference
        // base.esm (master index 0), same bottom-24 identity as base.
        let dlc_cell = build_cell_with_children(
            0x0000_1000,
            &[
                build_refr_record(0x0000_2001, 0, true), // deleted; base_form_id irrelevant
                build_refr_record(0x0000_2002, 0xBEEF, false),
            ],
        );
        let dlc_path = write_cell_plugin(dir.path(), "dlc", &["base.esm"], &dlc_cell);

        // mod.esp (master: base.esm — NOT dlc.esm; it references the
        // ORIGINAL base identity, matching how a real third-party override
        // only needs to master whichever plugin first defined the FormID):
        // re-places a REFR at REFR-A's old FormID (a legitimate un-delete)
        // and adds a brand-new REFR-C via a self-ref FormID.
        let mod_cell = build_cell_with_children(
            0x0000_1000,
            &[
                build_refr_record(0x0000_2001, 0xFEED, false), // un-delete
                build_refr_record(0x0100_3000, 0xCCC3, false), // self-ref new REFR (top byte == mod.esp's 1 master)
            ],
        );
        let mod_path = write_cell_plugin(dir.path(), "modone", &["base.esm"], &mod_cell);

        let paths = [
            base_path.to_str().unwrap(),
            dlc_path.to_str().unwrap(),
            mod_path.to_str().unwrap(),
        ];
        let (index, _order) = parse_record_indexes_in_load_order(&paths).unwrap();

        let cell = index
            .cells
            .cells
            .get("cell_00001000")
            .expect("the 3-plugin-overridden CELL must merge to one entry");
        let by_id: std::collections::HashMap<u32, u32> = cell
            .references
            .iter()
            .map(|r| (r.form_id, r.base_form_id))
            .collect();

        // REFR-A (0x2001): deleted by dlc, then re-placed by mod — mod's
        // copy must win.
        assert_eq!(
            by_id.get(&0x0000_2001),
            Some(&0xFEED),
            "mod's un-delete re-placement must win over the DLC's earlier deletion"
        );
        // REFR-B (0x2002): overridden by dlc, untouched by mod since.
        assert_eq!(
            by_id.get(&0x0000_2002),
            Some(&0xBEEF),
            "DLC's override of REFR-B must survive mod's unrelated round"
        );
        // REFR-C: mod's own new self-ref REFR, remapped to mod's plugin
        // slot (2, since mod.esp is the 3rd plugin in load order).
        assert_eq!(
            by_id.get(&0x0200_3000),
            Some(&0xCCC3),
            "mod's own new REFR must remap into its own global slot (index 2)"
        );
        assert_eq!(
            cell.references.len(),
            3,
            "exactly REFR-A, REFR-B, REFR-C — no leftover deleted copy"
        );
    }

    /// EX-09/17 item 6 (#2370) — pins the documented (not fixed) WRLD
    /// merge gap as a real load-order fixture: like an override CELL's record
    /// fields (#6086), an override WRLD wholly replaces the base record. A field
    /// the override omits does NOT fall back to the base's value; it goes
    /// to that field's wire-absent default instead. If this test starts
    /// failing because a future change gives WRLD the same partial-inherit
    /// treatment as CELL, that's the intentional fix promised in
    /// `EsmCellIndex::merge_from`'s doc comment — update this test to match,
    /// don't just relax the assertion.
    #[test]
    fn wrld_override_replaces_whole_record_not_partial_fields() {
        let dir = tempfile::tempdir().unwrap();

        fn build_wrld_record(form_id: u32, edid: &str, dnam_water_height: Option<f32>) -> Vec<u8> {
            let mut sub_data = Vec::new();
            let edid_z = format!("{edid}\0");
            sub_data.extend_from_slice(b"EDID");
            sub_data.extend_from_slice(&(edid_z.len() as u16).to_le_bytes());
            sub_data.extend_from_slice(edid_z.as_bytes());
            if let Some(h) = dnam_water_height {
                sub_data.extend_from_slice(b"DNAM");
                sub_data.extend_from_slice(&8u16.to_le_bytes());
                sub_data.extend_from_slice(&0.0f32.to_le_bytes()); // default_land_height (unused here)
                sub_data.extend_from_slice(&h.to_le_bytes());
            }
            let mut buf = Vec::new();
            buf.extend_from_slice(b"WRLD");
            buf.extend_from_slice(&(sub_data.len() as u32).to_le_bytes());
            buf.extend_from_slice(&0u32.to_le_bytes());
            buf.extend_from_slice(&form_id.to_le_bytes());
            buf.extend_from_slice(&[0u8; 8]);
            buf.extend_from_slice(&sub_data);
            buf
        }

        let base_wrld = build_wrld_record(0x0000_0100, "TestWorld", Some(5.0));
        let mut base_bytes = build_tes4_with_masters(0, &[]);
        base_bytes.extend_from_slice(&wrap_group(b"WRLD", &base_wrld));
        let base_path = dir.path().join("baseworld.esm");
        fs::write(&base_path, &base_bytes).unwrap();

        // DLC override: same WRLD FormID, re-authors EDID but omits DNAM
        // entirely — a field-inheriting override would keep the
        // base's water height; the whole-record WRLD merge does not.
        let over_wrld = build_wrld_record(0x0000_0100, "TestWorld", None);
        let mut over_bytes = build_tes4_with_masters(0, &["baseworld.esm"]);
        over_bytes.extend_from_slice(&wrap_group(b"WRLD", &over_wrld));
        let over_path = dir.path().join("overworld.esm");
        fs::write(&over_path, &over_bytes).unwrap();

        let paths = [base_path.to_str().unwrap(), over_path.to_str().unwrap()];
        let (index, _order) = parse_record_indexes_in_load_order(&paths).unwrap();

        let world = index
            .cells
            .worldspaces
            .get("testworld")
            .expect("worldspace must merge to one entry");
        assert_eq!(
            world.default_water_height, None,
            "the override's omitted DNAM must NOT inherit the base's water height — \
             pins today's whole-record WRLD replace (item 6, flagged not fixed)"
        );
    }
}

#[cfg(test)]
#[path = "load_order_parallel_tests.rs"]
mod parallel_tests;

#[cfg(test)]
#[path = "load_order_deletion_tests.rs"]
mod deletion_tests;

#[cfg(test)]
#[path = "load_order_scale_tests.rs"]
mod scale_tests;

#[cfg(test)]
#[path = "load_order_hand_catalog_tests.rs"]
mod hand_catalog_tests;

/// #4639 — medium masters (Starfield TES4 `0x400`) allocate from the
/// `0xFD` space with an 8-bit sub-index, and their presence shrinks the
/// regular ceiling so no regular plugin can collide with the `0xFD` byte.
/// Light and regular allocation are unaffected on a medium-free order.
#[test]
fn allocate_global_slot_partitions_medium_light_and_regular() {
    // A medium-free order allocates regular slots from 0.
    let mut r = 0;
    let mut l = 0;
    let mut m = 0;
    assert!(allocate_global_slot(false, false, &mut r, &mut l, &mut m).is_ok());
    assert_eq!(r, 1);

    // Mixed order: regular, medium, light, medium, regular.
    let mut r = 0;
    let mut l = 0;
    let mut m = 0;
    assert_eq!(
        allocate_global_slot(false, false, &mut r, &mut l, &mut m).unwrap(),
        esm::reader::GlobalSlot::Regular(0)
    );
    assert_eq!(
        allocate_global_slot(false, true, &mut r, &mut l, &mut m).unwrap(),
        esm::reader::GlobalSlot::Medium(0)
    );
    assert_eq!(
        allocate_global_slot(true, false, &mut r, &mut l, &mut m).unwrap(),
        esm::reader::GlobalSlot::Light(0)
    );
    assert_eq!(
        allocate_global_slot(false, true, &mut r, &mut l, &mut m).unwrap(),
        esm::reader::GlobalSlot::Medium(1)
    );
    // Regular tops out at 0xFD (254 slots: 0x00..=0xFD) when no medium masters,
    // or at 0xFC (253 slots: 0x00..=0xFC) when medium masters are present.
    // 0xFE is light, 0xFF is alias-owner range (#5988).

    // Test medium-free case: regular goes up to 0xFD (254 slots)
    let mut r = 0;
    let mut l = 0;
    let mut m = 0;
    for _ in 0..254 {
        assert!(allocate_global_slot(false, false, &mut r, &mut l, &mut m).is_ok());
    }
    assert_eq!(r, 0xFE); // next would be 0xFE but that's light
    // 255th regular plugin is refused
    assert!(allocate_global_slot(false, false, &mut r, &mut l, &mut m).is_err());

    // With medium masters present, regular stops at 0xFC (253 slots)
    let mut r = 0;
    let mut l = 0;
    let mut m = 1; // medium master present
    // Allocate up to 0xFC (253 slots: 0x00..=0xFC)
    for _ in 0..253 {
        assert!(allocate_global_slot(false, false, &mut r, &mut l, &mut m).is_ok());
    }
    assert_eq!(r, 0xFD); // next would be 0xFD but medium master needs it
    // Next regular is refused
    assert!(allocate_global_slot(false, false, &mut r, &mut l, &mut m).is_err());

    // A medium master arriving after a regular plugin already took 0xFD
    // is refused.
    let mut r = 0x00FD; // 253 allocated — a regular plugin holds 0xFD
    let mut l = 0;
    let mut m = 0;
    assert!(
        allocate_global_slot(false, true, &mut r, &mut l, &mut m).is_err(),
        "medium allocation is refused when 0xFD is already a regular slot"
    );
}

/// A bare relative `--esm Skyrim.esm` launch (cwd = the game Data dir, the
/// smoke/CLI convention) must still discover the plugin's companion string
/// archives: `Path::parent()` of `"Skyrim.esm"` is `Some("")`, and
/// `read_dir("")` fails silently, which used to leave every lstring in the
/// session as a `<lstring 0x…>` placeholder. The smoke that caught this
/// live is `p4-quest-route.sh` (MarkarthWarrens, 2026-09-30): the objective
/// banner rendered with placeholder text until this fix.
///
/// #5303 — the first version of this test copied the parent-fallback
/// expression inline and asserted `read_dir` on its own copy, so reverting
/// the fix left it green. Assert on the production helper `discover()`
/// routes through instead.
#[test]
fn string_archive_discovery_treats_a_bare_plugin_name_as_the_cwd() {
    // The exact regression shape: a bare relative plugin name.
    assert_eq!(
        strings_archive_directory(Path::new("Skyrim.esm")),
        Path::new("."),
        "an empty parent (`Some(\"\")`) must resolve to the cwd, not to \
         the unreadable ''"
    );
    // A real parent passes through unchanged — the fallback is only for
    // the bare-name case.
    assert_eq!(
        strings_archive_directory(Path::new("Data/Skyrim.esm")),
        Path::new("Data")
    );
    // And the fallback contract is readable in practice: `read_dir` on it
    // must succeed, which it never did on `""` pre-fix.
    let read = std::fs::read_dir(strings_archive_directory(Path::new("Cargo.toml")))
        .expect("the cwd fallback must be a readable directory");
    assert!(read.count() > 0, "the cwd fallback must list the cwd");
}

/// #7618 — a profile's string tables reach a localized plugin from wherever the profile serves them: loose files of
/// any mod root (the highest winning, whatever the plugin's own directory ships), then the session's `--bsa` archives
/// (the last listed winning), then the archives found near the plugin, `Data`'s shared ones included.
#[test]
fn a_localized_plugins_tables_come_from_the_whole_profile() {
    use crate::asset_provider::tests::write_ba2;
    /// A `.STRINGS` file holding the one entry `1 -> text`.
    fn table(text: &str) -> Vec<u8> {
        let mut out = Vec::new();
        for word in [1u32, text.len() as u32 + 1, 1, 0] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.extend_from_slice(text.as_bytes());
        out.push(0);
        out
    }
    let tmp = tempfile::tempdir().unwrap();
    let dir = |name: &str| {
        let dir = tmp.path().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    };
    let loose_file = |root: &Path, relative: &str, text: &str| {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, table(text)).unwrap();
    };
    let archive = |path: PathBuf, entries: &[(&str, &str)]| {
        let tables: Vec<(&str, Vec<u8>)> = entries.iter().map(|&(name, text)| (name, table(text))).collect();
        let entries: Vec<(&str, &[u8], bool)> = tables.iter().map(|(name, bytes)| (*name, &bytes[..], false)).collect();
        write_ba2(&path, &entries);
        path.to_string_lossy().into_owned()
    };
    let (data, original, translation, cleaned) = (dir("Data"), dir("original"), dir("translation"), dir("cleaned"));
    loose_file(&original, "Strings/Mod_english.STRINGS", "Original");
    loose_file(&translation, "strings/mod_english.strings", "Translated");
    loose_file(&translation, "STRINGS/Other_english.STRINGS", "Translated other");
    loose_file(&data, "Strings/Loose_english.STRINGS", "Loose");
    let first = archive(
        tmp.path().join("first.ba2"),
        &[(r"strings\packed_english.strings", "First"), (r"strings\loose_english.strings", "Packed")],
    );
    let last = archive(
        tmp.path().join("last.ba2"),
        &[(r"strings\packed_english.strings", "Last"), (r"strings\dawn_english.strings", "Session")],
    );
    archive(
        data.join("Game - Interface.ba2"),
        &[(r"strings\dawn_english.strings", "Shared"), (r"strings\dusk_english.strings", "Shared dusk")],
    );

    let resolve = |roots: &[&PathBuf], plugin: PathBuf| {
        let mut args: Vec<String> = Vec::new();
        for root in roots {
            args.extend(["--loose-root".to_owned(), root.to_string_lossy().into_owned()]);
        }
        for path in [&first, &last] {
            args.extend(["--bsa".to_owned(), path.clone()]);
        }
        let loose = loose_string_tables(&loose_dirs(&args));
        let mut source = ArchiveStringSource::for_args(args);
        let tables = load_string_tables(true, plugin.to_str().unwrap(), "english", &loose, &mut |plugin, path| {
            source.read(plugin, path)
        });
        tables.and_then(|tables| tables.resolve(1).map(str::to_owned))
    };
    let all = [&data, &original, &translation];
    let some = |text: &str| Some(text.to_owned());

    // A translation root replaces the table beside the plugin, and serves a plugin it does not ship.
    assert_eq!(resolve(&all, original.join("Mod.esp")), some("Translated"));
    assert_eq!(resolve(&all, original.join("Other.esp")), some("Translated other"));
    // A root that replaces only the plugin keeps the lower root's loose table.
    assert_eq!(resolve(&[&data, &original], cleaned.join("Mod.esp")), some("Original"));
    // `Data`'s loose table serves a plugin in another root, ahead of any archive.
    assert_eq!(resolve(&all, cleaned.join("Loose.esp")), some("Loose"));
    // A table only the session's archives hold, the last listed winning.
    assert_eq!(resolve(&all, original.join("Packed.esp")), some("Last"));
    // A session archive outranks the shared one in `Data`, which still serves a plugin outside `Data` otherwise.
    assert_eq!(resolve(&all, cleaned.join("Dawn.esp")), some("Session"));
    assert_eq!(resolve(&all, cleaned.join("Dusk.esp")), some("Shared dusk"));
    assert_eq!(resolve(&all, cleaned.join("Absent.esp")), None);
}

/// #6123 — the memo that keeps a door transition from re-parsing the load
/// order. Each case counts real calls of an injected parse, on its own cache
/// instance, so no other test's use of the process-wide one can interfere.
#[cfg(test)]
mod shared_parse_tests {
    use super::*;
    use std::cell::Cell;

    fn plugin_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("byro-shared-parse-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, name: &str, bytes: &[u8]) -> String {
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn fake_parse(
        calls: &Cell<usize>,
        game: esm::reader::GameKind,
    ) -> impl Fn(&[&str]) -> anyhow::Result<(esm::records::EsmIndex, LoadOrder)> + '_ {
        move |paths| {
            calls.set(calls.get() + 1);
            let index = esm::records::EsmIndex { game, ..Default::default() };
            let names = paths.iter().map(|path| plugin_basename_lc(path)).collect();
            Ok((index, LoadOrder::all_regular(names)))
        }
    }

    /// The second and later transitions of a session, interior or exterior,
    /// share the first parse and perform zero.
    #[test]
    fn a_second_transition_over_the_same_plugins_does_not_parse() {
        let dir = plugin_dir("same");
        let master = write(&dir, "Master.esm", b"master");
        let active = write(&dir, "Active.esm", b"active");
        let paths = [master.as_str(), active.as_str()];
        let cache = SharedParseCache::new();
        let calls = Cell::new(0);
        let parse = fake_parse(&calls, esm::reader::GameKind::Skyrim);

        let (first, order) = cache.get_or_parse(&paths, &parse).unwrap();
        assert_eq!(calls.get(), 1);
        for _ in 0..4 {
            let (again, again_order) = cache.get_or_parse(&paths, &parse).unwrap();
            assert!(Arc::ptr_eq(&again, &first), "the resident index, not a copy");
            assert!(Arc::ptr_eq(&again_order, &order));
        }
        assert_eq!(calls.get(), 1, "four more transitions parsed nothing");
    }

    /// A different plugin set, or an edited plugin file, is a different parse.
    #[test]
    fn a_different_set_or_an_edited_file_parses_again() {
        let dir = plugin_dir("diff");
        let a = write(&dir, "A.esm", b"aaaa");
        let b = write(&dir, "B.esm", b"bbbb");
        let cache = SharedParseCache::new();
        let calls = Cell::new(0);
        let parse = fake_parse(&calls, esm::reader::GameKind::Fallout3NV);

        cache.get_or_parse(&[a.as_str()], &parse).unwrap();
        cache.get_or_parse(&[a.as_str(), b.as_str()], &parse).unwrap();
        assert_eq!(calls.get(), 2, "another set");
        cache.get_or_parse(&[a.as_str(), b.as_str()], &parse).unwrap();
        assert_eq!(calls.get(), 2);
        // The same path with different content (length) is not the same parse.
        write(&dir, "B.esm", b"bbbbbbbb");
        cache.get_or_parse(&[a.as_str(), b.as_str()], &parse).unwrap();
        assert_eq!(calls.get(), 3, "an edited plugin");
        // And the order of the set matters: it is the load order.
        cache.get_or_parse(&[b.as_str(), a.as_str()], &parse).unwrap();
        assert_eq!(calls.get(), 4);
    }

    /// A "Use Land Data" child worldspace with one LAND-less cell whose parent has LAND at the
    /// same grid: the shape `apply_exterior_processing` fills.
    fn index_with_a_land_less_child(game: esm::reader::GameKind) -> esm::records::EsmIndex {
        use esm::cell::{CellData, LandscapeData, StoredLandscape, TerrainQuadrant, WorldspaceRecord};
        let tile = |land: Option<f32>| CellData {
            is_interior: false,
            grid: Some((4, 34)),
            landscape: land.map(|height| StoredLandscape::decoded(LandscapeData {
                heights: vec![height],
                normals: None,
                vertex_colors: None,
                quadrants: std::array::from_fn(|_| TerrainQuadrant::default()),
            })),
            ..Default::default()
        };
        let mut index = esm::records::EsmIndex { game, ..Default::default() };
        index.cells.worldspaces.insert(
            "parent".into(),
            WorldspaceRecord { form_id: 0x3C, ..Default::default() },
        );
        index.cells.worldspaces.insert(
            "child".into(),
            WorldspaceRecord {
                form_id: 0x100,
                parent_worldspace: Some(0x3C),
                parent_flags: 0x01 | 0x02,
                ..Default::default()
            },
        );
        index.cells.exterior_cells.insert("parent".into(), [((4, 34), tile(Some(7.0)))].into());
        index.cells.exterior_cells.insert("child".into(), [((4, 34), tile(None))].into());
        index
    }

    fn child_height(index: &esm::records::EsmIndex) -> Option<f32> {
        index.cells.exterior_cells["child"][&(4, 34)].terrain().map(|l| l.heights[0])
    }

    /// #6591 - the landscape inheritance runs on every shared parse, so an index parsed for an
    /// interior (the session's first load) is the one an exterior session reuses: ONE parse
    /// serves both kinds, with the "Use Land Data" child already standing on its parent's
    /// terrain (#5505, #6089, #6464, #6407). Before, FO3/FNV/Oblivion/FO4 parsed again at the
    /// first door out of an interior.
    #[test]
    fn one_parse_serves_an_interior_session_and_then_an_exterior_one() {
        use esm::reader::GameKind;
        for game in [GameKind::Oblivion, GameKind::Fallout3NV, GameKind::Skyrim, GameKind::Fallout4] {
            let dir = plugin_dir("one-parse");
            let path = write(&dir, "Game.esm", b"game");
            let cache = SharedParseCache::new();
            let calls = Cell::new(0);
            let parse = |_: &[&str]| -> anyhow::Result<(esm::records::EsmIndex, LoadOrder)> {
                calls.set(calls.get() + 1);
                Ok((index_with_a_land_less_child(game), LoadOrder::all_regular(Vec::new())))
            };
            let (interior_index, _) = cache.get_or_parse(&[path.as_str()], parse).unwrap();
            assert_eq!(
                child_height(&interior_index),
                Some(7.0),
                "{game:?}: the interior-first parse is already processed"
            );
            let (exterior_index, _) = cache.get_or_parse(&[path.as_str()], parse).unwrap();
            assert_eq!(calls.get(), 1, "{game:?}: the first door outside re-parsed the load order");
            assert!(Arc::ptr_eq(&interior_index, &exterior_index), "{game:?}: the resident index");
        }
    }

    /// #6089 / #6464 / #6594 - the "Use Land Data" landscape inheritance runs for the games whose
    /// children were measured co-located on their parent's grid: Oblivion, FO3/FNV, FO4
    /// (NukaWorldMarket / NukaWorldAmphitheater decisive, Goodneighbor consistent) and Skyrim
    /// (308 LAND-less cells over seven Tamriel children). Fallout 76 and Starfield have not
    /// been measured.
    #[test]
    fn use_land_data_children_inherit_on_the_measured_games_only() {
        use esm::reader::GameKind;
        for game in [
            GameKind::Oblivion,
            GameKind::Fallout3NV,
            GameKind::Skyrim,
            GameKind::Fallout4,
        ] {
            assert!(needs_exterior_processing(game), "{game:?}");
        }
        // Not measured (nothing here claims they do not need it).
        for game in [GameKind::Fallout76, GameKind::Starfield] {
            assert!(!needs_exterior_processing(game), "{game:?}");
        }
    }

    /// A game the step does not cover (unmeasured Starfield) keeps its LAND-less child LAND-less,
    /// whichever session asked.
    #[test]
    fn an_unmeasured_game_is_left_unprocessed() {
        let dir = plugin_dir("starfield-unprocessed");
        let path = write(&dir, "Starfield.esm", b"starfield");
        let cache = SharedParseCache::new();
        let parse = |_: &[&str]| -> anyhow::Result<(esm::records::EsmIndex, LoadOrder)> {
            Ok((
                index_with_a_land_less_child(esm::reader::GameKind::Starfield),
                LoadOrder::all_regular(Vec::new()),
            ))
        };
        let (index, _) = cache.get_or_parse(&[path.as_str()], parse).unwrap();
        assert_eq!(child_height(&index), None);
    }

    /// A parse failure is returned and leaves the previous memo usable.
    #[test]
    fn a_failed_parse_keeps_the_resident_index() {
        let dir = plugin_dir("fail");
        let a = write(&dir, "A.esm", b"aaaa");
        let b = write(&dir, "B.esm", b"bbbb");
        let cache = SharedParseCache::new();
        let calls = Cell::new(0);
        let parse = fake_parse(&calls, esm::reader::GameKind::Fallout3NV);
        let (resident, _) = cache.get_or_parse(&[a.as_str()], &parse).unwrap();
        let failing = |_: &[&str]| -> anyhow::Result<(esm::records::EsmIndex, LoadOrder)> {
            anyhow::bail!("unreadable")
        };
        assert!(cache.get_or_parse(&[b.as_str()], failing).is_err());
        let (again, _) = cache.get_or_parse(&[a.as_str()], &parse).unwrap();
        assert!(Arc::ptr_eq(&again, &resident));
        assert_eq!(calls.get(), 1);
    }
}

#[cfg(test)]
#[path = "fold_conformance_tests.rs"]
mod fold_conformance_tests;
