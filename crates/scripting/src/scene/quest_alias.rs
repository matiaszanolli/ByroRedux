//! Quest-alias resolution, injection, and diagnostics.
//!
//! Split out of `scene.rs` (#2408 / TD1-005), which had accumulated four
//! separately-arrived responsibilities. This half owns the alias types, the
//! SCEN-declared alias registry, candidate matching / fill resolution, and
//! the per-frame injection of alias-derived overlays (factions, inventory
//! grants) onto resolved actors. Contents moved verbatim.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use byroredux_core::ecs::components::{Dead, FactionRanks, GlobalTransform, Inventory, ItemStack};
use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::{Component, EntityId};
use byroredux_core::ecs::world::World;
use rustc_hash::{FxHashMap, FxHashSet};
use byroredux_plugin::esm::records::condition::event_data_slot;
use byroredux_plugin::esm::records::{
    AliasFillType, QuestAlias, QustRecord, ALIAS_FLAG_ALLOW_CLEARED, ALIAS_FLAG_ALLOW_DEAD,
    ALIAS_FLAG_ALLOW_RESERVED, ALIAS_FLAG_ALLOW_REUSE, ALIAS_FLAG_CLOSEST, ALIAS_FLAG_QUEST_OBJECT,
    ALIAS_FLAG_RESERVES,
};

use super::{register, SceneActorBindings};
use crate::condition::{
    evaluate, subject_requirement, ConditionContext, ConditionFunction, IdentityTest,
    SubjectRequirement,
};
use crate::quest_stages::{QuestFormId, QuestRevision, QuestStageState};

/// Operator-facing explanation of one quest alias's current fill state.
///
/// The categories deliberately stop at the runtime's observable boundary:
/// `NoEligibleLoadedCandidate` can include fill mismatch, CTDA rejection,
/// reservation/reuse flags, or a dead actor. It never claims which predicate
/// rejected a candidate without retaining a second copy of resolver state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuestAliasResolutionState {
    Bound(EntityId),
    /// A location alias holding an `LCTN` (M47.2).
    BoundLocation(u32),
    QuestNotRunning,
    /// A location alias no fill mechanism could assign: the source alias or
    /// event carries no location, or no location matches its conditions.
    LocationUnfilled,
    ReferenceCollectionRuntimeUnavailable,
    CreatedObjectRuntimeUnavailable,
    /// A Created Object "At" alias whose reference (this FormID) is recorded
    /// but not spawned — its cell is not loaded, or not yet placed.
    CreatedReferenceNotSpawned(u32),
    StoryManagerEventUnavailable,
    ExternalSourceUnbound {
        quest: QuestFormId,
        alias_id: i32,
    },
    DependencyAliasUnbound(i32),
    ForceIntoSourcesUnbound(Vec<i32>),
    NoEligibleLoadedCandidate,
    NoFillMechanism,
}

#[derive(Debug, Clone, PartialEq)]
pub struct QuestAliasDiagnostic {
    pub alias: QuestAlias,
    pub state: QuestAliasResolutionState,
}

/// Raw, source-attributed alias overlays attached to a filled reference.
///
/// Consumers that understand package/spell/keyword/display-name semantics can
/// read this component without reparsing QUST. Factions and inventory are also
/// materialised into their canonical ECS components by the alias refresher.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QuestAliasInjectedOverlays(
    pub HashMap<(QuestFormId, i32), byroredux_plugin::esm::records::AliasInjectedData>,
);

impl Component for QuestAliasInjectedOverlays {
    type Storage = SparseSetStorage<Self>;
}

/// Full authored alias overlays for consumers of flags/fill metadata that do
/// not yet have dedicated ECS components (essential/protected/quest-object,
/// package overrides, voice/name data, and FO4 extensions).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct QuestAliasRuntimeOverlays(pub HashMap<(QuestFormId, i32), QuestAlias>);

impl Component for QuestAliasRuntimeOverlays {
    type Storage = SparseSetStorage<Self>;
}

/// Bookkeeping for QUST alias injections.
///
/// Faction overlays are reconstructed from the immutable alias definitions on
/// load. Permanent CNTO grants are retained by stable reference FormID so the
/// first post-load alias refresh cannot grant the same authored inventory
/// entry a second time even when the live entity has a new [`EntityId`].
#[derive(Debug, Clone, Default)]
#[cfg_attr(feature = "save", derive(serde::Serialize, serde::Deserialize))]
pub struct QuestAliasInjectionState {
    /// Memberships owned by alias injection. `original_rank` preserves a
    /// base membership when the last alias source releases its overlay.
    #[cfg_attr(feature = "save", serde(skip, default))]
    factions: HashMap<(EntityId, u32), InjectedFactionMembership>,
    /// `(quest, alias, reference, item, count)` entries are deliberately free
    /// of session-local entity IDs. Refilling the alias onto another authored
    /// reference still grants there because its reference FormID differs.
    #[cfg_attr(feature = "save", serde(with = "stable_grants"))]
    inventory_grants: HashSet<(QuestFormId, i32, u32, u32, u32)>,
    /// `(quest, alias, item)` the player took off a reference a Quest Object
    /// alias held. An inventory keeps only the base form, so this is what tells
    /// the quest's copy from an ordinary one ([`quest_object_items`]).
    #[cfg_attr(feature = "save", serde(with = "stable_taken"))]
    taken_quest_objects: HashSet<(QuestFormId, i32, u32)>,
}

impl Resource for QuestAliasInjectionState {}

/// The base FormIDs of every inventory item record (`ALCH` / `AMMO` / `ARMO` /
/// `BOOK` / `INGR` / `KEYM` / `MISC` / `NOTE` / `SLGM` / `WEAP`) in the load
/// order — what a Created Object alias may create *in* another alias's
/// inventory (M47.2). Installed at load-order install; `NOT_SAVED_BY_DESIGN`.
/// Absent, no created object is granted.
#[derive(Debug, Clone, Default)]
pub struct InventoryItemForms(pub HashSet<u32>);

impl Resource for InventoryItemForms {}

/// `ALCA`'s create mode (xEdit: `0x0000` At, `0x8000` In).
const CREATE_IN: u16 = 0x8000;

#[derive(Debug, Clone, Default)]
struct InjectedFactionMembership {
    original_rank: Option<i8>,
}

/// Identity carried by a spawned reference that may fill a quest alias.
/// `reference_form_id` is the ACHR/REFR identity, `base_form_id` is its NPC_
/// (or other base record), `linked_refs` are its XLKR keyword/target pairs,
/// and `location_ref_types` are the placement's XLRT LCRT tags.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SceneAliasCandidate {
    pub reference_form_id: u32,
    pub base_form_id: u32,
    pub linked_refs: Vec<(u32, u32)>,
    pub location_ref_types: Vec<u32>,
}

/// Bootstrap-only identity for a forced scene actor whose owning cell is not
/// resident. Alias resolution prefers an ordinary loaded candidate with the
/// same authored identity once streaming materializes it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RemoteSceneActorStub;

impl Component for RemoteSceneActorStub {
    type Storage = SparseSetStorage<Self>;
}

impl Component for SceneAliasCandidate {
    type Storage = SparseSetStorage<Self>;
}

impl SceneAliasCandidate {
    /// Whether this placement's reference is enabled, enable parents followed
    /// ([`crate::reference_enabled`]). A candidate with no reference form
    /// (a synthetic placement) counts as enabled. A disabled reference still
    /// gets a placement root with its content withheld, so a scan that finds
    /// placements by base form must ask this before treating one as present
    /// (#6539).
    pub fn reference_is_enabled(&self, world: &World) -> bool {
        Self::placement_enabled(world, self.reference_form_id)
    }

    /// [`Self::reference_is_enabled`] for a caller that copied the form id out
    /// of the query first, so the enable ledgers are not read under its guard.
    pub fn placement_enabled(world: &World, reference_form_id: u32) -> bool {
        reference_form_id == 0 || crate::reference_enabled(world, reference_form_id)
    }
}

#[derive(Debug, Clone, Default)]
/// Installed parsed QUST alias definitions keyed by quest. Read-mostly at
/// runtime — `install_scene_quest_aliases` fills it, and the alias refresh
/// rebuilds the live binding table beside it. Public so scheduler access
/// rows can name it; mutate only through the installer.
pub struct SceneQuestAliasRegistry {
    pub(crate) aliases: HashMap<QuestFormId, Vec<QuestAlias>>,
}

impl Resource for SceneQuestAliasRegistry {}

impl SceneQuestAliasRegistry {
    /// The authored aliases of `quest`, if it has any.
    pub fn aliases_of(&self, quest: QuestFormId) -> Option<&[QuestAlias]> {
        self.aliases.get(&quest).map(Vec::as_slice)
    }
}

/// Install the parsed QUST alias definitions used by scene actor slots.
/// Definitions replace prior copies by quest FormID and mark the live binding
/// table for a refresh after the cell loader attaches alias candidates.
pub fn install_scene_quest_aliases(
    world: &mut World,
    records: impl IntoIterator<Item = QustRecord>,
) -> usize {
    if world.try_resource::<SceneQuestAliasRegistry>().is_none() {
        register(world);
    }
    let records: Vec<QustRecord> = records.into_iter().collect();
    let count = records.len();
    // The collection aliases and whether the quest leaves each to its scripts
    // (the Papyrus VM's `RefCollectionAlias` natives refuse the others).
    {
        let mut kinds = world
            .try_resource::<crate::alias_collections::CollectionAliasKinds>()
            .map(|kinds| (*kinds.0).clone())
            .unwrap_or_default();
        for record in &records {
            kinds.retain(|(quest, _), _| *quest != record.form_id);
            for alias in record.aliases.iter().filter(|alias| alias.is_collection) {
                if let Ok(id) = i16::try_from(alias.alias_id) {
                    let script_filled = alias.fill_type.is_none() && alias.match_conditions.is_empty();
                    kinds.insert((record.form_id, id), script_filled);
                }
            }
        }
        world.insert_resource(crate::alias_collections::CollectionAliasKinds(std::sync::Arc::new(kinds)));
    }
    {
        let mut registry = world.resource_mut::<SceneQuestAliasRegistry>();
        for record in records {
            registry
                .aliases
                .insert(QuestFormId(record.form_id), record.aliases);
        }
    }
    world.resource_mut::<SceneActorBindings>().dirty = true;
    count
}

/// Snapshot authored aliases and explain their current live binding state.
/// Returns `None` when the quest has no installed QUST alias definition;
/// `Some([])` is a known quest with zero aliases.
pub fn quest_alias_diagnostics(
    world: &World,
    quest: QuestFormId,
) -> Option<Vec<QuestAliasDiagnostic>> {
    let aliases = world
        .try_resource::<SceneQuestAliasRegistry>()?
        .aliases
        .get(&quest)?
        .clone();
    let running = world
        .try_resource::<QuestStageState>()
        .is_none_or(|stages| stages.is_running(quest));
    let bindings = world.try_resource::<SceneActorBindings>();
    let location_bindings = world.try_resource::<crate::location::LocationAliasBindings>();
    let created = world.try_resource::<crate::created_references::CreatedReferences>();

    let mut force_sources: HashMap<i32, Vec<i32>> = HashMap::new();
    for alias in &aliases {
        if let Some(target) = alias.force_into_alias {
            force_sources
                .entry(target)
                .or_default()
                .push(alias.alias_id);
        }
    }

    Some(
        aliases
            .iter()
            .cloned()
            .map(|alias| {
                let bound = bindings
                    .as_ref()
                    .and_then(|bindings| bindings.resolve(quest, alias.alias_id));
                let bound_location = location_bindings
                    .as_ref()
                    .and_then(|bindings| bindings.resolve(quest, alias.alias_id));
                let state = if !running {
                    QuestAliasResolutionState::QuestNotRunning
                } else if let Some(entity) = bound {
                    QuestAliasResolutionState::Bound(entity)
                } else if let Some(location) = bound_location.filter(|_| alias.is_location) {
                    QuestAliasResolutionState::BoundLocation(location)
                } else if alias.is_collection {
                    QuestAliasResolutionState::ReferenceCollectionRuntimeUnavailable
                } else if alias.is_location
                    || matches!(alias.fill_type, Some(AliasFillType::ForcedLocation(_)))
                {
                    QuestAliasResolutionState::LocationUnfilled
                } else if let Some(AliasFillType::CreatedObject {
                    target_alias,
                    create_mode,
                    ..
                }) = alias.fill_type
                {
                    if create_mode & CREATE_IN != 0 {
                        // An item grant: no entity to bind.
                        QuestAliasResolutionState::CreatedObjectRuntimeUnavailable
                    } else if let Some(record) = created
                        .as_ref()
                        .and_then(|created| created.get(quest, alias.alias_id))
                    {
                        QuestAliasResolutionState::CreatedReferenceNotSpawned(record.form_id)
                    } else {
                        QuestAliasResolutionState::DependencyAliasUnbound(i32::from(target_alias))
                    }
                } else if matches!(alias.fill_type, Some(AliasFillType::FromEvent { .. })) {
                    QuestAliasResolutionState::StoryManagerEventUnavailable
                } else if let Some(AliasFillType::ExternalAlias {
                    quest: source_quest,
                    alias_id,
                }) = alias.fill_type
                {
                    QuestAliasResolutionState::ExternalSourceUnbound {
                        quest: QuestFormId(source_quest),
                        alias_id,
                    }
                } else if let Some(anchor) = alias.closest_to_alias {
                    if bindings
                        .as_ref()
                        .and_then(|bindings| bindings.resolve(quest, anchor))
                        .is_none()
                    {
                        QuestAliasResolutionState::DependencyAliasUnbound(anchor)
                    } else {
                        QuestAliasResolutionState::NoEligibleLoadedCandidate
                    }
                } else if let Some(AliasFillType::NearAlias { alias_id, .. }) = alias.fill_type {
                    if bindings
                        .as_ref()
                        .and_then(|bindings| bindings.resolve(quest, alias_id))
                        .is_none()
                    {
                        QuestAliasResolutionState::DependencyAliasUnbound(alias_id)
                    } else {
                        QuestAliasResolutionState::NoEligibleLoadedCandidate
                    }
                } else if alias.fill_type.is_some() || !alias.match_conditions.is_empty() {
                    QuestAliasResolutionState::NoEligibleLoadedCandidate
                } else if let Some(sources) = force_sources.get(&alias.alias_id) {
                    QuestAliasResolutionState::ForceIntoSourcesUnbound(sources.clone())
                } else {
                    QuestAliasResolutionState::NoFillMechanism
                };
                QuestAliasDiagnostic { alias, state }
            })
            .collect(),
    )
}

fn candidate_matches_fill(fill: &AliasFillType, candidate: &SceneAliasCandidate) -> bool {
    match fill {
        AliasFillType::ForcedReference(reference) => candidate.reference_form_id == *reference,
        AliasFillType::UniqueActor(base) => candidate.base_form_id == *base,
        AliasFillType::LocationAliasReference {
            ref_type: Some(ref_type),
            ..
        } => candidate.location_ref_types.contains(ref_type),
        AliasFillType::LocationAliasReference { ref_type: None, .. }
        | AliasFillType::NearAlias { .. } => false,
        AliasFillType::ForcedLocation(_)
        | AliasFillType::CreatedObject { .. }
        | AliasFillType::ExternalAlias { .. }
        | AliasFillType::FromEvent { .. } => false,
    }
}

/// #6004 — whether `candidate` belongs to the location a *Location Alias
/// Reference* fill names. CK *Quest Alias Tab*: "pick a Location Alias from this
/// quest ... and a Location Ref Type. When the quest starts, the Story Manager
/// will attempt to find a matching loc ref type from that location."
///
/// `alias` is the location alias (of the same quest) in the fill; its binding is
/// read from the pass's pending table, and an unbound alias matches nothing —
/// the fill declines rather than binding any candidate of the ref type
/// anywhere. With `keyword`, the nearest of the bound location and its parents
/// carrying it is used (as for a location alias filled from a reference). A
/// candidate belongs to the location when the location lists it under the ref
/// type ([`crate::location::LocationTable::refs_of_type`]), or when its own current location is
/// within it.
fn candidate_in_alias_location(
    world: &World,
    pending_locations: &HashMap<(QuestFormId, i32), u32>,
    alias: (QuestFormId, i32),
    keyword: Option<u32>,
    ref_type: u32,
    (entity, candidate): (EntityId, &SceneAliasCandidate),
) -> bool {
    use crate::location::{current_location, LocationTable};
    let Some(&bound) = pending_locations.get(&alias) else {
        return false;
    };
    // Resolved before the table guard is taken — `current_location` takes it.
    let candidate_location = current_location(world, entity);
    let Some(table) = world.try_resource::<LocationTable>() else {
        return false;
    };
    let location = match keyword {
        Some(keyword) => table.with_keyword(bound, keyword),
        None => Some(bound),
    };
    let Some(location) = location else {
        return false;
    };
    table
        .refs_of_type(location, ref_type)
        .any(|reference| reference == candidate.reference_form_id)
        || candidate_location.is_some_and(|current| table.is_within(current, location))
}

/// Candidate positions (indices into one refresh's ordered candidate list)
/// keyed by every field an alias fill matches on. Each alias then visits only
/// the candidates its fill can accept: the full scan was aliases × candidates
/// — 1 455 × ~8 500 ≈ 11 M checks and ~840 ms per refresh on FO4
/// Commonwealth — although every fill but a condition-only one matches a
/// single field exactly. Buckets hold ascending positions, so visiting one
/// preserves the candidate order that first-eligible and closest selection
/// depend on.
#[derive(Default)]
struct CandidateIndex {
    by_entity: HashMap<EntityId, usize>,
    by_reference: HashMap<u32, Vec<usize>>,
    by_base: HashMap<u32, Vec<usize>>,
    by_location_ref_type: HashMap<u32, Vec<usize>>,
    /// Candidates with a linked ref targeting this form id.
    by_linked_target: HashMap<u32, Vec<usize>>,
}

impl CandidateIndex {
    fn new(candidates: &[(EntityId, SceneAliasCandidate)]) -> Self {
        // Positions arrive in ascending order, so a candidate listing one key
        // twice only ever repeats the bucket's last entry.
        fn push(bucket: &mut Vec<usize>, position: usize) {
            if bucket.last() != Some(&position) {
                bucket.push(position);
            }
        }
        let mut index = Self::default();
        for (position, (entity, candidate)) in candidates.iter().enumerate() {
            index.by_entity.insert(*entity, position);
            push(
                index
                    .by_reference
                    .entry(candidate.reference_form_id)
                    .or_default(),
                position,
            );
            push(
                index.by_base.entry(candidate.base_form_id).or_default(),
                position,
            );
            for &ref_type in &candidate.location_ref_types {
                push(
                    index.by_location_ref_type.entry(ref_type).or_default(),
                    position,
                );
            }
            for &(_, target) in &candidate.linked_refs {
                push(index.by_linked_target.entry(target).or_default(), position);
            }
        }
        index
    }

    fn bucket(map: &HashMap<u32, Vec<usize>>, key: u32) -> Cow<'_, [usize]> {
        Cow::Borrowed(map.get(&key).map_or(&[][..], Vec::as_slice))
    }

    /// Every position whose candidate can pass `alias`'s fill test (the
    /// `fill_matches` half of the refresh's `eligible`), in candidate order;
    /// `None` when that is every candidate — a condition-only fill. A
    /// superset is harmless (`eligible` re-checks the fill); omitting a
    /// match would change the binding, so each arm mirrors
    /// [`candidate_matches_fill`] or the `NearAlias` link test exactly.
    fn fill_positions(
        &self,
        alias: &QuestAlias,
        quest: QuestFormId,
        resolved: &HashMap<(QuestFormId, i32), EntityId>,
        candidates: &[(EntityId, SceneAliasCandidate)],
    ) -> Option<Cow<'_, [usize]>> {
        let none = Cow::Borrowed(&[][..]);
        Some(match alias.fill_type.as_ref() {
            Some(AliasFillType::ForcedReference(reference)) => {
                Self::bucket(&self.by_reference, *reference)
            }
            Some(AliasFillType::UniqueActor(base)) => Self::bucket(&self.by_base, *base),
            Some(AliasFillType::LocationAliasReference {
                ref_type: Some(ref_type),
                ..
            }) => Self::bucket(&self.by_location_ref_type, *ref_type),
            Some(AliasFillType::NearAlias {
                alias_id,
                relation: 0 | 1,
            }) => {
                let Some(source) = resolved
                    .get(&(quest, *alias_id))
                    .and_then(|entity| self.by_entity.get(entity))
                    .map(|&position| &candidates[position].1)
                else {
                    return Some(none);
                };
                // Candidates the source links to, plus candidates linking to
                // the source — the two halves of the `NearAlias` test.
                let mut positions: Vec<usize> = source
                    .linked_refs
                    .iter()
                    .flat_map(|(_, target)| Self::bucket(&self.by_reference, *target).into_owned())
                    .chain(
                        Self::bucket(&self.by_linked_target, source.reference_form_id).into_owned(),
                    )
                    .collect();
                positions.sort_unstable();
                positions.dedup();
                Cow::Owned(positions)
            }
            // Every other fill is rejected by `candidate_matches_fill`.
            Some(_) => none,
            None if alias.match_conditions.is_empty() => none,
            None => return None,
        })
    }
}

/// Candidate positions keyed by the id each identity-test function reads off
/// the candidate — [`ConditionFunction::run_on_identity`], the value the
/// evaluator itself compares with `param_1` — built per function on first use
/// in a refresh.
///
/// It serves condition-only fills, which [`CandidateIndex`] cannot narrow:
/// on FO4 Commonwealth such a fill evaluated its conditions against all
/// ~8 500 candidates each refresh, ~1–2 ms apiece, even when an identity test
/// such as `GetIsRace` admits only a handful of them.
#[derive(Default)]
struct IdentityIndex {
    by_function: HashMap<ConditionFunction, HashMap<u32, Vec<usize>>>,
}

impl IdentityIndex {
    /// Positions that can pass every one of `blocks`, in candidate order —
    /// those passing an identity test of whichever block admits the fewest —
    /// or `None` when there is no block to narrow by.
    fn narrowest(
        &mut self,
        blocks: &[Vec<IdentityTest>],
        world: &World,
        candidates: &[(EntityId, SceneAliasCandidate)],
    ) -> Option<Cow<'_, [usize]>> {
        for test in blocks.iter().flatten() {
            self.by_function.entry(test.function).or_insert_with(|| {
                let mut buckets: HashMap<u32, Vec<usize>> = HashMap::new();
                for (position, (entity, _)) in candidates.iter().enumerate() {
                    if let Some(id) = test.function.run_on_identity(*entity, world) {
                        buckets.entry(id).or_default().push(position);
                    }
                }
                buckets
            });
        }
        let bucket = |test: &IdentityTest| {
            self.by_function[&test.function]
                .get(&test.id)
                .map_or(&[][..], Vec::as_slice)
        };
        let block = blocks
            .iter()
            .min_by_key(|block| block.iter().map(|test| bucket(test).len()).sum::<usize>())?;
        Some(match block.as_slice() {
            [test] => Cow::Borrowed(bucket(test)),
            tests => {
                let mut positions: Vec<usize> = tests
                    .iter()
                    .flat_map(|test| bucket(test).iter().copied())
                    .collect();
                positions.sort_unstable();
                positions.dedup();
                Cow::Owned(positions)
            }
        })
    }
}

/// `packages_only` (#7694): stamp only the alias overlays (the injected packages the ambient selection reads)
/// and leave the faction memberships, inventory grants and their ledger alone. A load seats the overlays
/// before the delta overlay lands; the memberships and grants it would otherwise apply belong after it.
fn apply_alias_injections(
    world: &World,
    quests: &[(QuestFormId, Vec<QuestAlias>)],
    resolved: &HashMap<(QuestFormId, i32), EntityId>,
    candidates: &[(EntityId, SceneAliasCandidate)],
    packages_only: bool,
) {
    let mut desired_factions: HashMap<(EntityId, u32), HashSet<(QuestFormId, i32)>> =
        HashMap::new();
    let mut desired_overlays: HashMap<
        EntityId,
        HashMap<(QuestFormId, i32), byroredux_plugin::esm::records::AliasInjectedData>,
    > = HashMap::new();
    let mut desired_runtime_overlays: HashMap<EntityId, HashMap<(QuestFormId, i32), QuestAlias>> =
        HashMap::new();
    let mut desired_inventory = Vec::new();
    let reference_form_ids: HashMap<EntityId, u32> = candidates
        .iter()
        .map(|(entity, candidate)| (*entity, candidate.reference_form_id))
        .collect();

    // M47.2 — Created Object aliases created *In* another alias: one of the
    // base item lands in the target alias's inventory once per quest run,
    // through the same reference-keyed grant ledger the CNTO injections use
    // (keyed by the created alias, so it never collides with the target's
    // own CNTO). The created alias itself stays unbound — an item inside an
    // inventory is no entity here. A leveled-list base, and every "At"
    // creation (a spawn at the target's location), is not modeled yet.
    let item_forms = world
        .try_resource::<InventoryItemForms>()
        .map(|forms| forms.0.clone())
        .unwrap_or_default();
    for (quest, aliases) in quests {
        for alias in aliases {
            let Some(byroredux_plugin::esm::records::AliasFillType::CreatedObject {
                base,
                target_alias,
                create_mode,
                ..
            }) = alias.fill_type
            else {
                continue;
            };
            if create_mode & CREATE_IN == 0 || !item_forms.contains(&base) {
                continue;
            }
            let Some(&target) = resolved.get(&(*quest, i32::from(target_alias))) else {
                continue;
            };
            match reference_form_ids.get(&target) {
                Some(&reference_form_id) => desired_inventory.push((
                    *quest,
                    alias.alias_id,
                    target,
                    reference_form_id,
                    base,
                    1,
                )),
                None => log::debug!(
                    "created object {base:08X} for quest {:08X} alias {} skipped: its \
                     target carries no reference identity to key the grant by",
                    quest.0,
                    alias.alias_id
                ),
            }
        }
    }

    for (quest, aliases) in quests {
        for alias in aliases {
            let source = (*quest, alias.alias_id);
            let Some(&entity) = resolved.get(&source) else {
                continue;
            };
            desired_runtime_overlays
                .entry(entity)
                .or_default()
                .insert(source, alias.clone());
            if alias.injected != Default::default() {
                desired_overlays
                    .entry(entity)
                    .or_default()
                    .insert(source, alias.injected.clone());
            }
            for &faction in &alias.injected.factions {
                desired_factions
                    .entry((entity, faction))
                    .or_default()
                    .insert(source);
            }
            for &(item, count) in &alias.injected.inventory {
                if count > 0 {
                    // #2670 — the SAVE-D6-01 rekey made `reference_form_id`
                    // (a stable authored ESM FormID that survives an
                    // in-session cell reload, unlike a raw `EntityId`) the
                    // grant key. Unreachable today: every alias-bindable
                    // entity is stamped with a `SceneAliasCandidate` at REFR
                    // spawn, so the lookup always hits.
                    //
                    // It becomes reachable with the Phase 4+ **Created
                    // Object** alias fill, which by definition produces
                    // entities with no authored REFR and therefore no
                    // `reference_form_id`. Dropping the grant silently there
                    // would be indistinguishable from "already granted", so
                    // say so — and note that the fix at that point is a
                    // synthetic stable key for created objects, not an
                    // authored FormID this entity will never have.
                    match reference_form_ids.get(&entity) {
                        Some(&reference_form_id) => desired_inventory.push((
                            source.0,
                            source.1,
                            entity,
                            reference_form_id,
                            item,
                            count,
                        )),
                        None => log::warn!(
                            "quest alias inventory grant skipped: quest {:08X} alias {} \
                             resolved to entity {entity} which carries no \
                             SceneAliasCandidate, so it has no stable reference_form_id \
                             to key the grant by (item {item:08X} x{count}). Created-Object \
                             alias fill will need a synthetic stable key here (#2670).",
                            source.0 .0,
                            source.1,
                        ),
                    }
                }
            }
        }
    }

    let previous_factions = world
        .resource::<QuestAliasInjectionState>()
        .factions
        .clone();
    let mut next_factions = HashMap::new();
    if !packages_only {
        let mut ranks = world
            .query_mut::<FactionRanks>()
            .expect("FactionRanks storage registered");

        for (&key @ (entity, faction), prior) in &previous_factions {
            if desired_factions.contains_key(&key) {
                continue;
            }
            if prior.original_rank.is_none()
                && let Some(current) = ranks.get_mut(entity) {
                    current.0.retain(|(form_id, _)| *form_id != faction);
                }
        }

        for (key @ (entity, faction), _sources) in desired_factions {
            let original_rank = if let Some(prior) = previous_factions.get(&key) {
                prior.original_rank
            } else if let Some(current) = ranks.get_mut(entity) {
                let original = current.rank(faction);
                if original.is_none() {
                    current.0.push((faction, 0));
                }
                original
            } else {
                ranks.insert(entity, FactionRanks::from_pairs([(faction, 0)]));
                None
            };
            next_factions.insert(key, InjectedFactionMembership { original_rank });
        }
    }

    {
        let mut overlays = world
            .query_mut::<QuestAliasRuntimeOverlays>()
            .expect("QuestAliasRuntimeOverlays storage registered");
        let old_entities: Vec<EntityId> = overlays.iter().map(|(entity, _)| entity).collect();
        for entity in old_entities {
            if !desired_runtime_overlays.contains_key(&entity) {
                overlays.remove(entity);
            }
        }
        for (entity, aliases) in desired_runtime_overlays {
            overlays.insert(entity, QuestAliasRuntimeOverlays(aliases));
        }
    }

    let previous_grants = world
        .resource::<QuestAliasInjectionState>()
        .inventory_grants
        .clone();
    let mut next_grants = previous_grants;
    if !packages_only {
        let mut inventories = world
            .query_mut::<Inventory>()
            .expect("Inventory storage registered");
        for (quest, alias, entity, reference_form_id, item, count) in desired_inventory {
            if !next_grants.insert((quest, alias, reference_form_id, item, count)) {
                continue;
            }
            // #6286 — `add`, not `push`: a form the actor already holds folds
            // into its plain row (#5871) instead of growing a second one.
            if let Some(inventory) = inventories.get_mut(entity) {
                inventory.add(ItemStack::new(item, count));
            } else {
                let mut inventory = Inventory::new();
                inventory.add(ItemStack::new(item, count));
                inventories.insert(entity, inventory);
            }
        }
    }

    {
        let mut overlays = world
            .query_mut::<QuestAliasInjectedOverlays>()
            .expect("QuestAliasInjectedOverlays storage registered");
        let mut package_changes = Vec::new();
        let old_entities: Vec<EntityId> = overlays.iter().map(|(entity, _)| entity).collect();
        for entity in old_entities {
            if !desired_overlays.contains_key(&entity) {
                if overlays
                    .get(entity)
                    .is_some_and(|old| old.0.values().any(|data| !data.packages.is_empty()))
                {
                    package_changes.push(entity);
                }
                overlays.remove(entity);
            }
        }
        for (entity, injected) in desired_overlays {
            let old_packages: HashSet<u32> = overlays
                .get(entity)
                .into_iter()
                .flat_map(|old| old.0.values())
                .flat_map(|data| data.packages.iter().copied())
                .collect();
            let new_packages: HashSet<u32> = injected
                .values()
                .flat_map(|data| data.packages.iter().copied())
                .collect();
            if old_packages != new_packages {
                package_changes.push(entity);
            }
            overlays.insert(entity, QuestAliasInjectedOverlays(injected));
        }
        drop(overlays);
        if let Some(mut requests) = world.query_mut::<crate::EvaluatePackageRequest>() {
            for entity in package_changes {
                requests.insert(entity, crate::EvaluatePackageRequest);
            }
        }
    }

    if !packages_only {
        let mut state = world.resource_mut::<QuestAliasInjectionState>();
        state.factions = next_factions;
        state.inventory_grants = next_grants;
    }
}

/// Rebuild quest-alias → entity bindings from currently loaded candidates.
///
/// Direct references, unique actors, and XLRT location-ref roles are resolved
/// now. Creation/event/location aliases still require their owning systems.
/// Unless an alias opts into `Allow Reuse`, one entity fills only the first
/// matching role in authored alias order; this is what lets two MQ101 soldier
/// aliases sharing one LCRT select two distinct actors deterministically.
///
/// FO4 `ALCS` reference-collection aliases (`alias.is_collection`) are
/// excluded from this fill loop entirely (#2661 / SCR-D6-NEW11-04) — they
/// are a documented Phase 4+ deferral
/// (`docs/engine/m47-3-quest-alias-design.md`, "Reference collections")
/// with no collection-fill runtime yet. Pre-fix, a collection alias
/// carrying match conditions fell through to the ordinary single-entity
/// `eligible` path below: it bound exactly ONE candidate, which then
/// received the whole collection's injected factions/inventory via
/// `apply_alias_injections`, while `quest_alias_diagnostics` reported
/// `Bound` — a documented "not built yet" path silently half-working
/// instead of declining. `quest_alias_diagnostics` already classifies an
/// unbound collection alias as `ReferenceCollectionRuntimeUnavailable`;
/// simply never binding it here is what makes that diagnostic accurate.
pub fn refresh_scene_actor_bindings(world: &World) -> usize {
    refresh_bindings(world, false)
}

/// Seat the alias-injected package overlays of a freshly reloaded session (#7694), before the delta overlay
/// restores each actor's saved procedure state. The reload spawns fresh entities with no overlays, so an
/// alias-driven actor's package would be chosen from its base `PKID` stack, the saved state overlaid on
/// that, and the first Update's refresh would swap the alias package in and clear the state as a package
/// change.
///
/// Only the overlays are stamped: the faction memberships and inventory grants a full refresh applies
/// belong after the overlay (they would be read against the outgoing session's player ranks), and the
/// bindings are marked dirty again so the first Update's refresh redoes the whole of it against the
/// overlaid world.
pub fn seat_alias_package_overlays(world: &World) -> usize {
    if let Some(mut bindings) = world.try_resource_mut::<SceneActorBindings>() {
        bindings.dirty = true;
    } else {
        return 0;
    }
    let seated = refresh_bindings(world, true);
    if let Some(mut bindings) = world.try_resource_mut::<SceneActorBindings>() {
        bindings.dirty = true;
    }
    seated
}

fn refresh_bindings(world: &World, packages_only: bool) -> usize {
    let should_refresh = world
        .try_resource::<SceneActorBindings>()
        .is_some_and(|bindings| bindings.dirty);
    if !should_refresh {
        return 0;
    }

    let mut candidates: Vec<(EntityId, SceneAliasCandidate)> = world
        .query::<SceneAliasCandidate>()
        .map(|query| {
            query
                .iter()
                .map(|(entity, candidate)| (entity, candidate.clone()))
                .collect()
        })
        .unwrap_or_default();
    crate::loc_ref_types::apply_to_candidates(world, &mut candidates);
    // Loaded candidates ahead of remote stubs, each group in entity order.
    // Stubs are few, so collect them once instead of probing their storage
    // from the comparator — a lock round trip per comparison, ~1 ms of every
    // FO4 Commonwealth refresh.
    let stubs: HashSet<EntityId> = world
        .query::<RemoteSceneActorStub>()
        .map(|query| query.iter().map(|(entity, _)| entity).collect())
        .unwrap_or_default();
    candidates.sort_unstable_by_key(|(entity, _)| (stubs.contains(entity), *entity));
    let index = CandidateIndex::new(&candidates);
    let mut identities = IdentityIndex::default();

    let registered_quests: HashSet<QuestFormId> = world
        .resource::<SceneQuestAliasRegistry>()
        .aliases
        .keys()
        .copied()
        .collect();
    // Alias values exist only for running quest instances. Unit-test/tool
    // worlds that intentionally omit the lifecycle store retain the old
    // data-only behavior; the live engine always installs QuestStageState.
    let running: Vec<QuestFormId> = match world.try_resource::<QuestStageState>() {
        Some(stages) => registered_quests
            .iter()
            .copied()
            .filter(|quest| stages.is_running(*quest))
            .collect(),
        None => registered_quests.iter().copied().collect(),
    };
    // Clone only what this refresh fills: 274 of FO4's 1 336 alias-bearing
    // quests run at startup.
    let mut quests: Vec<(QuestFormId, Vec<QuestAlias>)> = {
        let registry = world.resource::<SceneQuestAliasRegistry>();
        running
            .into_iter()
            .filter_map(|quest| Some((quest, registry.aliases.get(&quest)?.clone())))
            .collect()
    };
    quests.sort_by_key(|(quest, _)| quest.0);
    let mut resolved = world.resource::<SceneActorBindings>().actors.clone();
    resolved.retain(|(quest, _), _| !registered_quests.contains(quest));
    // #5366 Phase 2 — SM-started quests' `FromEvent` fills, recorded by
    // the dispatcher at quest start. One snapshot read; absent resource
    // (no Story Manager installed) leaves the map empty, and pre-Creation
    // titles author no ALFE anyway.
    let story_fills = world
        .try_resource::<crate::story_manager::StoryEventAliasFill>()
        .map(|fills| fills.0.clone())
        .unwrap_or_default();
    // #5394 — the player for PlayerRef-recorded event slots.
    let story_player = crate::papyrus_demo::PapyrusPlayerEntity::get(world);
    let mut external_aliases = Vec::new();
    // #6002 — external *location* aliases whose source had not filled when the
    // alias was visited (a source quest with a higher FormID, filled later in
    // this pass); retried in the fixed point below with the reference externals.
    let mut external_locations: Vec<(QuestFormId, QuestAlias, u32, i32)> = Vec::new();
    let no_locations: HashMap<(QuestFormId, i32), u32> = HashMap::new();
    let mut reserved = HashSet::new();
    // M47.2 — location aliases hold from quest start until the quest stops:
    // the running quests' committed bindings carry over and only unbound
    // aliases fill. `None` without a location runtime (no `LCTN` table).
    let mut locations: Option<HashMap<(QuestFormId, i32), u32>> = world
        .try_resource::<crate::location::LocationAliasBindings>()
        .map(|bindings| {
            let running: HashSet<QuestFormId> = quests.iter().map(|(quest, _)| *quest).collect();
            bindings
                .iter()
                .filter(|((quest, _), _)| running.contains(quest))
                .collect()
        });
    // M47.2 — Created Object "At" aliases: the records so far, and the
    // creations this refresh asks for (applied after the loop).
    let created = world
        .try_resource::<crate::created_references::CreatedReferences>()
        .map(|created| created.clone());
    let mut creations: Vec<(QuestFormId, i32, u32, u32, u32)> = Vec::new();
    // M47.2 — scripted ForceRefTo / Clear overrides, applied in each alias's
    // place in the fill order.
    let overrides = world
        .try_resource::<crate::alias_overrides::AliasOverrides>()
        .map(|overrides| overrides.clone());
    // The location aliases flagged "Reserves Location".
    let location_reservers: HashSet<(QuestFormId, i32)> = quests
        .iter()
        .flat_map(|(quest, aliases)| {
            aliases
                .iter()
                .filter(|alias| alias.is_location && alias.flags.has(ALIAS_FLAG_RESERVES))
                .map(move |alias| (*quest, alias.alias_id))
        })
        .collect();

    for (quest, aliases) in &quests {
        let mut used = HashSet::new();
        for alias in aliases.iter().filter(|alias| !alias.is_collection) {
            use crate::alias_overrides::AliasOverride;
            let scripted = overrides
                .as_ref()
                .and_then(|overrides| overrides.get(*quest, alias.alias_id));
            if scripted == Some(AliasOverride::Cleared) {
                if let Some(locations) = locations.as_mut() {
                    locations.remove(&(*quest, alias.alias_id));
                }
                continue;
            }
            if let (Some(AliasOverride::ForcedLocation(location)), true) = (scripted, alias.is_location) {
                if let Some(locations) = locations.as_mut() {
                    locations.insert((*quest, alias.alias_id), location);
                }
                continue;
            }
            if let (Some(AliasOverride::Forced(reference)), false) = (scripted, alias.is_location) {
                let entity = if reference == crate::story_manager::PLAYER_REF_FORM_ID {
                    story_player
                } else {
                    index
                        .by_reference
                        .get(&reference)
                        .and_then(|positions| positions.first())
                        .map(|&position| candidates[position].0)
                };
                if let Some(entity) = entity {
                    resolved.insert((*quest, alias.alias_id), entity);
                    if let Some(target) = alias.force_into_alias {
                        resolved.insert((*quest, target), entity);
                    }
                }
                continue;
            }
            // M47.2 — location aliases fill in list order with the reference
            // aliases, so either kind can depend on one above it.
            if alias.is_location {
                if let Some(locations) = locations.as_mut() {
                    fill_location_alias(
                        world,
                        *quest,
                        alias,
                        &resolved,
                        locations,
                        &location_reservers,
                        &story_fills,
                    );
                    if let Some(AliasFillType::ExternalAlias {
                        quest: source_quest,
                        alias_id: source_alias,
                    }) = alias.fill_type
                        && !locations.contains_key(&(*quest, alias.alias_id)) {
                            external_locations.push((*quest, alias.clone(), source_quest, source_alias));
                        }
                }
                continue;
            }
            if let Some(AliasFillType::ExternalAlias {
                quest: source_quest,
                alias_id: source_alias,
            }) = alias.fill_type
            {
                external_aliases.push((*quest, alias.clone(), source_quest, source_alias));
                continue;
            }

            // M47.2 — a Created Object alias created *At* its target: bound to
            // the spawned reference once it exists, otherwise recorded for
            // creation as soon as the target alias is bound. ("In" creations
            // are item grants, see `apply_alias_injections`.)
            if let Some(AliasFillType::CreatedObject {
                base,
                target_alias,
                create_mode,
                level,
            }) = alias.fill_type
            {
                let Some(created) = created.as_ref().filter(|_| create_mode & CREATE_IN == 0)
                else {
                    continue;
                };
                match created.get(*quest, alias.alias_id) {
                    Some(record) => {
                        if let Some(&position) = index
                            .by_reference
                            .get(&record.form_id)
                            .and_then(|positions| positions.first())
                        {
                            let entity = candidates[position].0;
                            resolved.insert((*quest, alias.alias_id), entity);
                            if let Some(target) = alias.force_into_alias {
                                resolved.insert((*quest, target), entity);
                            }
                        }
                    }
                    None => {
                        let at = resolved
                            .get(&(*quest, i32::from(target_alias)))
                            .and_then(|&target| {
                                if story_player == Some(target) {
                                    return Some(crate::story_manager::PLAYER_REF_FORM_ID);
                                }
                                index
                                    .by_entity
                                    .get(&target)
                                    .map(|&position| candidates[position].1.reference_form_id)
                            });
                        if let Some(at) = at {
                            creations.push((*quest, alias.alias_id, base, level, at));
                        }
                    }
                }
                continue;
            }

            // #5366 Phase 2 — fill straight from the recorded event data
            // (`ALFE`'s mnemonic matched the raising event when the
            // dispatcher recorded it; the `ALFD` tag names the slot).
            // Event fills bypass the candidate scan by design — the
            // event's references ARE the fill. An L-tag (or an event this
            // quest never started from) leaves the alias unbound; the
            // location-alias runtime and cross-event re-keying are
            // Phase-3+ scope, surfaced by `quest.aliases` as
            // `StoryManagerEventUnavailable`.
            if let Some(AliasFillType::FromEvent { data, .. }) = alias.fill_type {
                if let Some(fill) = story_fills.get(quest) {
                    // #5394 — the session id while it still names the
                    // recorded reference, else that reference resolved
                    // among this refresh's resident candidates (a
                    // fresh-process load or a cell reload re-binds).
                    let identity_of = |entity: EntityId| {
                        if story_player == Some(entity) {
                            return Some(crate::story_manager::PLAYER_REF_FORM_ID);
                        }
                        index
                            .by_entity
                            .get(&entity)
                            .map(|&position| candidates[position].1.reference_form_id)
                    };
                    let resolve = |form: u32| {
                        if form == crate::story_manager::PLAYER_REF_FORM_ID {
                            return story_player;
                        }
                        index
                            .by_reference
                            .get(&form)
                            .and_then(|positions| positions.first())
                            .map(|&position| candidates[position].0)
                    };
                    if let Some(entity) = event_data_slot(data as u32)
                        .and_then(|slot| fill.reference(slot, identity_of, resolve))
                    {
                        // #5419 — the fill's slots hold session EntityIds.
                        // A cell unload despawns the referenced actor, and
                        // a reload gives the same actor a NEW id this path
                        // never sees, so rebinding the stale id reported
                        // the alias as filled while it pointed at nothing.
                        // Candidate fills gate on liveness/Dead; event
                        // fills now do too: a despawned id (no
                        // GlobalTransform row) or a Dead actor (unless the
                        // alias allows dead) leaves the alias unbound —
                        // `StoryManagerEventUnavailable` — until a re-fired
                        // event re-fills it.
                        let alive = world.has::<GlobalTransform>(entity);
                        let dead_ok =
                            alias.flags.has(ALIAS_FLAG_ALLOW_DEAD) || !world.has::<Dead>(entity);
                        if !alive || !dead_ok {
                            log::debug!(
                                "#5419: quest {:08X} alias {} FromEvent slot entity {} \
                                 is no longer {} — leaving the alias unbound until a \
                                 re-fired event re-fills",
                                quest.0,
                                alias.alias_id,
                                entity,
                                if alive { "alive (Dead)" } else { "in the world" },
                            );
                            continue;
                        }
                        // #6006 — a reference held by a "Reserves Reference" alias
                        // is not filled into another alias unless that alias is
                        // Allow Reserved or a From External fill; From Event is
                        // not an exception (CK Quest Alias Tab). The candidate
                        // path enforces it through the same set.
                        if !alias.flags.has(ALIAS_FLAG_ALLOW_RESERVED) && reserved.contains(&entity)
                        {
                            log::debug!(
                                "#6006: quest {:08X} alias {} FromEvent slot entity {} is \
                                 reserved by another alias — leaving the alias unbound",
                                quest.0,
                                alias.alias_id,
                                entity,
                            );
                            continue;
                        }
                        let allow_reuse = alias.flags.has(ALIAS_FLAG_ALLOW_REUSE);
                        if allow_reuse || !used.contains(&entity) {
                            resolved.insert((*quest, alias.alias_id), entity);
                            if !allow_reuse {
                                used.insert(entity);
                            }
                            if alias.flags.has(ALIAS_FLAG_RESERVES) {
                                reserved.insert(entity);
                            }
                            if let Some(target_alias) = alias.force_into_alias {
                                resolved.insert((*quest, target_alias), entity);
                            }
                        }
                    } else {
                        log::debug!(
                            "#5366: quest {:08X} alias {} FromEvent tag {:08X} has no \
                             reference slot in the recorded event (location tag or no event)",
                            quest.0,
                            alias.alias_id,
                            data,
                        );
                    }
                }
                continue;
            }

            let allow_reuse = alias.flags.has(ALIAS_FLAG_ALLOW_REUSE);
            let allow_reserved = alias.flags.has(ALIAS_FLAG_ALLOW_RESERVED);
            // #6002 — location aliases above this one in list order are in
            // `locations` but not yet committed to `LocationAliasBindings`
            // (replaced after the loop); the conditions that read them
            // (`GetInCurrentLocAlias` & co) must see this pass's table, or a
            // reference alias gated on a location alias of its own quest
            // evaluates against last refresh's (on the starting refresh,
            // empty) bindings and never fills until something re-dirties.
            let pending_locations = locations.as_ref().unwrap_or(&no_locations);
            let eligible = |(entity, candidate): &(EntityId, SceneAliasCandidate)| {
                if !alias.flags.has(ALIAS_FLAG_ALLOW_DEAD) && world.has::<Dead>(*entity) {
                    return None;
                }
                if !allow_reuse && used.contains(entity) {
                    return None;
                }
                if !allow_reserved && reserved.contains(entity) {
                    return None;
                }
                let fill_matches = match alias.fill_type.as_ref() {
                    Some(AliasFillType::NearAlias {
                        alias_id,
                        relation: 0 | 1,
                    }) => resolved
                        .get(&(*quest, *alias_id))
                        .and_then(|source| index.by_entity.get(source))
                        .map(|&position| &candidates[position].1)
                        .is_some_and(|source| {
                            source
                                .linked_refs
                                .iter()
                                .any(|(_, target)| *target == candidate.reference_form_id)
                                || candidate
                                    .linked_refs
                                    .iter()
                                    .any(|(_, target)| *target == source.reference_form_id)
                        }),
                    // #6004 — a Location Alias Reference fill names a location,
                    // not just a ref type: the candidate must be that
                    // location's (or be tagged there), and the fill waits
                    // while the location alias is unbound.
                    Some(AliasFillType::LocationAliasReference {
                        alias_id,
                        keyword,
                        ref_type: Some(ref_type),
                    }) => {
                        candidate.location_ref_types.contains(ref_type)
                            && candidate_in_alias_location(
                                world,
                                pending_locations,
                                (*quest, *alias_id),
                                *keyword,
                                *ref_type,
                                (*entity, candidate),
                            )
                    }
                    Some(fill) => candidate_matches_fill(fill, candidate),
                    None => !alias.match_conditions.is_empty(),
                };
                if !fill_matches
                    // #2671 — hand the evaluator the bindings resolved so
                    // far in THIS pass. `resolved` is committed to
                    // `SceneActorBindings` only after the loop, so a
                    // match-CTDA naming a sibling alias via
                    // `RunOn::QuestAlias` otherwise read last refresh's
                    // table (or nothing on the first refresh) and the fill
                    // lagged a refresh behind its own dependency.
                    || !evaluate(
                        &alias.match_conditions,
                        world,
                        &ConditionContext::for_subject(*entity)
                            .with_quest(*quest)
                            .with_pending_alias_bindings(&resolved)
                            .with_pending_location_bindings(pending_locations),
                    )
                {
                    return None;
                }
                Some(*entity)
            };
            let anchor = alias
                .closest_to_alias
                .and_then(|anchor_alias| resolved.get(&(*quest, anchor_alias)).copied())
                .or_else(|| {
                    alias
                        .flags
                        .has(ALIAS_FLAG_CLOSEST)
                        .then(|| {
                            crate::papyrus_demo::PapyrusPlayerEntity::get(world)
                        })
                        .flatten()
                })
                .and_then(|entity| {
                    world
                        .get::<GlobalTransform>(entity)
                        .map(|gt| gt.translation)
                });
            let positions = match index.fill_positions(alias, *quest, &resolved, &candidates) {
                Some(positions) => positions,
                // A condition-only fill would evaluate its conditions against
                // every candidate. Judge once what they demand of any
                // candidate: a block none can pass empties the scan, and one
                // gated on identity tests visits only the candidates carrying
                // those identities.
                None => match subject_requirement(
                    &alias.match_conditions,
                    world,
                    &ConditionContext::for_subject(EntityId::MAX)
                        .with_quest(*quest)
                        .with_pending_alias_bindings(&resolved)
                        .with_pending_location_bindings(pending_locations),
                ) {
                    SubjectRequirement::Unsatisfiable => Cow::Borrowed(&[][..]),
                    SubjectRequirement::IdentityBlocks(blocks) => identities
                        .narrowest(&blocks, world, &candidates)
                        .unwrap_or_else(|| Cow::Owned((0..candidates.len()).collect())),
                },
            };
            let mut in_fill = positions.iter().map(|&position| &candidates[position]);
            let chosen = if let Some(anchor) = anchor {
                in_fill
                    .filter_map(|candidate| {
                        let entity = eligible(candidate)?;
                        let position = world.get::<GlobalTransform>(entity)?.translation;
                        Some((entity, position.distance_squared(anchor)))
                    })
                    .min_by(|left, right| left.1.total_cmp(&right.1))
                    .map(|(entity, _)| entity)
            } else {
                in_fill.find_map(eligible)
            };
            if let Some(entity) = chosen {
                resolved.insert((*quest, alias.alias_id), entity);
                if !allow_reuse {
                    used.insert(entity);
                }
                if alias.flags.has(ALIAS_FLAG_RESERVES) {
                    reserved.insert(entity);
                }
                if let Some(target_alias) = alias.force_into_alias {
                    resolved.insert((*quest, target_alias), entity);
                }
            }
        }
    }

    // External aliases can chain. Iterate to a fixed point bounded by the
    // number of external definitions; a cycle makes no progress and exits.
    for _ in 0..external_aliases.len() + external_locations.len() {
        let mut changed = false;
        if let Some(locations) = locations.as_mut() {
            for (quest, alias, source_quest, source_alias) in &external_locations {
                let Some(location) = locations
                    .get(&(QuestFormId(*source_quest), *source_alias))
                    .copied()
                else {
                    continue;
                };
                changed |=
                    locations.insert((*quest, alias.alias_id), location) != Some(location);
                if let Some(target_alias) = alias.force_into_alias {
                    changed |=
                        locations.insert((*quest, target_alias), location) != Some(location);
                }
            }
        }
        for (quest, alias, source_quest, source_alias) in &external_aliases {
            let Some(entity) = resolved
                .get(&(QuestFormId(*source_quest), *source_alias))
                .copied()
            else {
                continue;
            };
            changed |= resolved.insert((*quest, alias.alias_id), entity) != Some(entity);
            if let Some(target_alias) = alias.force_into_alias {
                changed |= resolved.insert((*quest, target_alias), entity) != Some(entity);
            }
        }
        if !changed {
            break;
        }
    }

    apply_alias_injections(world, &quests, &resolved, &candidates, packages_only);

    if let Some(locations) = locations {
        world
            .resource_mut::<crate::location::LocationAliasBindings>()
            .replace(locations);
    }

    if let Some(mut overrides) =
        world.try_resource_mut::<crate::alias_overrides::AliasOverrides>()
    {
        let running: HashSet<QuestFormId> = quests.iter().map(|(quest, _)| *quest).collect();
        overrides.retain_quests(|quest| running.contains(&quest));
    }
    if let Some(mut created) =
        world.try_resource_mut::<crate::created_references::CreatedReferences>()
    {
        let running: HashSet<QuestFormId> = quests.iter().map(|(quest, _)| *quest).collect();
        created.retain_quests(|quest| running.contains(&quest));
        for (quest, alias_id, base, level, at) in creations {
            created.create(quest, alias_id, base, level, at);
        }
    }

    let count = resolved
        .keys()
        .filter(|(quest, _)| registered_quests.contains(quest))
        .count();
    let mut bindings = world.resource_mut::<SceneActorBindings>();
    bindings.actors = resolved;
    bindings.dirty = false;
    // #5293 — every commit is a potential content change; bump the change
    // key unconditionally (a spurious bump costs one memo rebuild).
    bindings.revision.bump();
    count
}

/// Fill one location alias (`ALLS`) of `quest` into `locations` unless it
/// already holds a location. The CK *Quest Alias Tab*'s four fills:
///
/// - **Specific Location** (`ALFL`) — that location.
/// - **Reference Alias Location** (`ALFA` + optional `KNAM`) — the bound
///   reference alias's current location, or its nearest parent carrying the
///   keyword.
/// - **External Alias Location** (`ALEQ` + `ALEA`) — the other quest's
///   location alias; unbound while that one is.
/// - **Find Matching Location** — with "From Event" (`ALFE` + `ALFD`) the
///   event's location slot, if it passes the alias conditions; otherwise a
///   random location among those passing them. Conditions run on the
///   candidate location ([`ConditionContext::with_location_subject`]).
///
/// The two picking fills skip a location already in another alias of this
/// quest (unless "Allow Reuse in Quest") or in a "Reserves Location" alias of
/// another quest (unless "Allow Reserved"). The runtime keeps no cleared
/// state, so every location counts as uncleared and "Allow Cleared" changes
/// nothing.
fn fill_location_alias(
    world: &World,
    quest: QuestFormId,
    alias: &QuestAlias,
    resolved: &HashMap<(QuestFormId, i32), EntityId>,
    locations: &mut HashMap<(QuestFormId, i32), u32>,
    reservers: &HashSet<(QuestFormId, i32)>,
    story_fills: &HashMap<QuestFormId, crate::story_manager::StoryEventFill>,
) {
    use crate::location::{current_location, LocationTable};
    use byroredux_plugin::esm::records::condition::EventDataSlot;
    let key = (quest, alias.alias_id);
    if locations.contains_key(&key) {
        return;
    }
    let allow_reuse = alias.flags.has(ALIAS_FLAG_ALLOW_REUSE);
    let allow_reserved = alias.flags.has(ALIAS_FLAG_ALLOW_RESERVED);
    let taken: HashSet<u32> = locations
        .iter()
        .filter(|&(&(owner, alias_id), _)| {
            if owner == quest {
                !allow_reuse
            } else {
                !allow_reserved && reservers.contains(&(owner, alias_id))
            }
        })
        .map(|(_, &location)| location)
        .collect();
    let passes = |location: u32, locations: &HashMap<(QuestFormId, i32), u32>| {
        !taken.contains(&location)
            && evaluate(
                &alias.match_conditions,
                world,
                &ConditionContext::for_subject(EntityId::MAX)
                    .with_quest(quest)
                    .with_pending_alias_bindings(resolved)
                    .with_pending_location_bindings(locations)
                    .with_location_subject(location),
            )
    };
    let location = match &alias.fill_type {
        Some(AliasFillType::ForcedLocation(location)) => Some(*location),
        Some(AliasFillType::ExternalAlias {
            quest: source,
            alias_id,
        }) => locations.get(&(QuestFormId(*source), *alias_id)).copied(),
        Some(AliasFillType::LocationAliasReference {
            alias_id, keyword, ..
        }) => resolved
            .get(&(quest, *alias_id))
            .and_then(|&entity| current_location(world, entity))
            .and_then(|location| match keyword {
                Some(keyword) => world
                    .try_resource::<LocationTable>()?
                    .with_keyword(location, *keyword),
                None => Some(location),
            }),
        Some(AliasFillType::FromEvent { data, .. }) => story_fills
            .get(&quest)
            .and_then(|fill| match event_data_slot(*data as u32)? {
                EventDataSlot::Location1 => fill.slots.location_1,
                EventDataSlot::Location2 => fill.slots.location_2,
                EventDataSlot::Reference1 | EventDataSlot::Reference2 => None,
            })
            .filter(|&location| passes(location, locations)),
        None if !alias.match_conditions.is_empty() => {
            // Snapshot the pool so no table guard is held while conditions
            // (which read the table themselves) run.
            let pool = world
                .try_resource::<LocationTable>()
                .map(|table| table.locations().to_vec())
                .unwrap_or_default();
            let mut matching: Vec<u32> = pool
                .into_iter()
                .filter(|&location| passes(location, locations))
                .collect();
            // CK *Quest Alias Tab*, Allow Cleared: "If unchecked, 'Cleared'
            // Locations will never be selected for this alias. If checked,
            // 'Cleared' Locations can be checked, but uncleared locations
            // will be preferred if available."
            let (cleared, uncleared): (Vec<u32>, Vec<u32>) = matching
                .iter()
                .partition(|&&location| crate::location::location_cleared(world, location));
            if !uncleared.is_empty() || !alias.flags.has(ALIAS_FLAG_ALLOW_CLEARED) {
                matching = uncleared;
            } else {
                matching = cleared;
            }
            let pick = world
                .try_resource_mut::<crate::story_manager::StoryManagerRng>()
                .map_or(0, |mut rng| rng.pick(matching.len()));
            matching.get(pick).copied()
        }
        _ => None,
    };
    if let Some(location) = location {
        locations.insert(key, location);
        if let Some(target) = alias.force_into_alias {
            locations.insert((quest, target), location);
        }
    }
}

/// Scheduler-shaped quest alias refresh independent of SCEN playback.
pub fn quest_alias_refresh_system(world: &World, _dt: f32) {
    refresh_scene_actor_bindings(world);
}

/// Quests whose live alias bindings name `entity` and that are currently
/// running, ascending by quest FormID. P4's activation-driven topic
/// selection walks this list to find the DIALs an activated NPC owns
/// (`DialRecord::quest_refs` is the authored NPC→topic edge the engine has
/// been missing); there is no authored direct NPC→DIAL map.
///
/// A quest with no installed alias definition never appears (it can bind
/// nothing). A missing `QuestStageState` resource — tool and test worlds;
/// the live engine always installs it — does *not* filter: every
/// alias-bound quest counts as running in that case.
///
/// #5025 — each resource guard is taken and released alone. The previous
/// nest held `SceneQuestAliasRegistry` + `SceneActorBindings` +
/// `QuestStageState` together, which the lock-order tracker records as
/// `Registry → Bindings` and closes an ABBA cycle with test-hygiene
/// `Bindings → Registry` acquisitions.
pub fn running_quests_binding_entity(world: &World, entity: EntityId) -> Vec<QuestFormId> {
    // Registry guard alone: copy the installed alias ids out, release.
    let defs = installed_alias_ids_by_quest(world);
    // Bindings guard alone: keep quests with at least one alias resolving
    // to `entity` (resolve is a hash lookup on the live binding table).
    let bound: Vec<QuestFormId> = match world.try_resource::<SceneActorBindings>() {
        Some(bindings) => defs
            .into_iter()
            .filter(|(quest, aliases)| {
                aliases
                    .iter()
                    .any(|alias_id| bindings.resolve(*quest, *alias_id) == Some(entity))
            })
            .map(|(quest, _)| quest)
            .collect(),
        None => Vec::new(),
    };
    // Stages guard alone: drop quests that are not running. No
    // `QuestStageState` resource keeps the pre-#5025 semantics where the
    // running filter passes everything through.
    let mut quests: Vec<QuestFormId> = match world.try_resource::<QuestStageState>() {
        Some(stages) => bound
            .into_iter()
            .filter(|quest| stages.is_running(*quest))
            .collect(),
        None => bound,
    };
    quests.sort_unstable_by_key(|quest| quest.0);
    quests
}

/// The union of the `flags_mask` bits on every running quest's alias that
/// binds `entity` (M47.2: the CK *Quest Alias Tab* Essential / Protected
/// flags hold "while in the alias"). Guards are each taken and released
/// alone, like [`running_quests_binding_entity`].
pub fn running_alias_flags_of_entity(world: &World, entity: EntityId, flags_mask: u32) -> u32 {
    running_alias_flags_of_entity_in(world, entity, flags_mask, None)
}

/// [`running_alias_flags_of_entity`] reading quest status from `stages` when the caller holds `QuestStageState`
/// (#7802 — a fragment guard evaluated under the quest write guards), instead of taking its guard again.
pub fn running_alias_flags_of_entity_in(
    world: &World,
    entity: EntityId,
    flags_mask: u32,
    stages: Option<&QuestStageState>,
) -> u32 {
    let bound = flagged_aliases_bound_to(world, entity, flags_mask);
    if bound.is_empty() {
        return 0;
    }
    let guard;
    let stages = match stages {
        Some(stages) => Some(stages),
        None => {
            guard = world.try_resource::<QuestStageState>();
            guard.as_deref()
        }
    };
    bound
        .into_iter()
        .filter(|(quest, ..)| stages.is_none_or(|stages| stages.is_running(*quest)))
        .fold(0, |union, (.., flags)| union | flags)
}

/// `(quest, alias, flags)` for every alias carrying a `flags_mask` bit that
/// binds `entity`, running or not. Guards are each taken and released alone.
fn flagged_aliases_bound_to(world: &World, entity: EntityId, flags_mask: u32) -> Vec<(QuestFormId, i32, u32)> {
    let flagged: Vec<(QuestFormId, i32, u32)> = match world.try_resource::<SceneQuestAliasRegistry>()
    {
        Some(registry) => registry
            .aliases
            .iter()
            .flat_map(|(quest, aliases)| {
                aliases
                    .iter()
                    .filter(|alias| alias.flags.0 & flags_mask != 0)
                    .map(|alias| (*quest, alias.alias_id, alias.flags.0 & flags_mask))
            })
            .collect(),
        None => return Vec::new(),
    };
    if flagged.is_empty() {
        return Vec::new();
    }
    match world.try_resource::<SceneActorBindings>() {
        Some(bindings) => flagged
            .into_iter()
            .filter(|(quest, alias_id, _)| bindings.resolve(*quest, *alias_id) == Some(entity))
            .collect(),
        None => Vec::new(),
    }
}

/// Record that the player took `item` off `entity`, for every Quest Object alias
/// binding it. Whether the quest is running is read later, by
/// [`quest_object_items`].
pub fn note_quest_object_taken(world: &World, entity: EntityId, item: u32) {
    let bound = flagged_aliases_bound_to(world, entity, ALIAS_FLAG_QUEST_OBJECT);
    if bound.is_empty() {
        return;
    }
    if let Some(mut state) = world.try_resource_mut::<QuestAliasInjectionState>() {
        state.taken_quest_objects.extend(bound.into_iter().map(|(quest, alias, _)| (quest, alias, item)));
    }
}

/// How many copies of each base form running quests hold as quest objects: the
/// ones the player took off a Quest Object alias's reference, and the ones such
/// an alias created straight into an inventory. Retail never breaks a quest
/// object down for its components (#7664, crafting corpus §5).
///
/// Counts follow the base form, not the holder: while the quest runs, an
/// ordinary copy the player holds is kept too if the quest's own is elsewhere.
pub fn quest_object_items(world: &World) -> HashMap<u32, u32> {
    let (taken, granted) = match world.try_resource::<QuestAliasInjectionState>() {
        Some(state) => (
            state.taken_quest_objects.clone(),
            state.inventory_grants.iter().map(|&(quest, alias, _, item, _)| (quest, alias, item)).collect::<Vec<_>>(),
        ),
        None => return HashMap::new(),
    };
    let mut held: HashSet<(QuestFormId, i32, u32)> = HashSet::new();
    if let Some(registry) = world.try_resource::<SceneQuestAliasRegistry>() {
        let quest_object = |quest: QuestFormId, alias_id: i32| {
            registry
                .aliases_of(quest)
                .and_then(|aliases| aliases.iter().find(|alias| alias.alias_id == alias_id))
                .filter(|alias| alias.flags.has(ALIAS_FLAG_QUEST_OBJECT))
        };
        held.extend(taken.into_iter().filter(|&(quest, alias, _)| quest_object(quest, alias).is_some()));
        // The grant ledger also holds an alias's CNTO items, which are no quest
        // objects: only what the alias itself created counts.
        held.extend(granted.into_iter().filter(|&(quest, alias, item)| {
            quest_object(quest, alias).is_some_and(|alias| {
                matches!(alias.fill_type, Some(AliasFillType::CreatedObject { base, create_mode, .. }) if base == item && create_mode & CREATE_IN != 0)
            })
        }));
    }
    let stages = world.try_resource::<QuestStageState>();
    let mut counts = HashMap::new();
    for (quest, _, item) in held {
        if stages.as_ref().is_none_or(|stages| stages.is_running(quest)) {
            *counts.entry(item).or_insert(0) += 1;
        }
    }
    counts
}

/// Alias definitions copied out under the `SceneQuestAliasRegistry` guard
/// alone — quest FormID → its installed alias ids. Shared by both query
/// helpers so neither holds the registry across any other acquisition.
/// FxHashed (#5109): the bulk helper rebuilds this every frame on FO4-scale
/// load orders (1,336 alias-bearing quests), where SipHash dominated the
/// pass.
fn installed_alias_ids_by_quest(world: &World) -> FxHashMap<QuestFormId, Vec<i32>> {
    match world.try_resource::<SceneQuestAliasRegistry>() {
        Some(registry) => registry
            .aliases
            .iter()
            .map(|(quest, aliases)| {
                (
                    *quest,
                    aliases.iter().map(|alias| alias.alias_id).collect(),
                )
            })
            .collect(),
        None => FxHashMap::default(),
    }
}

/// Every entity bound by at least one running quest's alias — the inverse
/// bulk form of [`running_quests_binding_entity`]. `populate_candidates`
/// scans all `SceneAliasCandidate` placements every frame; one pass over
/// the binding table replaces the per-candidate registry walk (the perf
/// concern is ECS-2026-09-29-D6-01, tracked under #3475, and the same
/// per-candidate walk also nested the #5025 lock-order cycle).
///
/// Guards are each taken and released alone, mirroring
/// [`running_quests_binding_entity`]. No `QuestStageState` resource keeps
/// the per-entity helper's "nothing filters" semantics.
pub fn running_quest_bound_entities(world: &World) -> FxHashSet<EntityId> {
    let defs = installed_alias_ids_by_quest(world);
    let running: FxHashSet<QuestFormId> = match world.try_resource::<QuestStageState>() {
        Some(stages) => defs
            .keys()
            .copied()
            .filter(|quest| stages.is_running(*quest))
            .collect(),
        None => defs.keys().copied().collect(),
    };
    match world.try_resource::<SceneActorBindings>() {
        Some(bindings) => bindings
            .actors
            .iter()
            .filter(|((quest, alias_id), _)| {
                running.contains(quest)
                    && defs
                        .get(quest)
                        .is_some_and(|aliases| aliases.contains(alias_id))
            })
            .map(|(_, entity)| *entity)
            .collect(),
        None => FxHashSet::default(),
    }
}

/// #5293 — memoized [`running_quest_bound_entities`] for the per-frame
/// caller (`populate_candidates`, the Update exclusive head). The rebuild
/// materializes the whole alias-definition table — one `Vec<i32>` per
/// alias-bearing quest in the load order (FO4: 1,336 of them) — plus a
/// running set over the same keys, every frame, ungated.
///
/// The key is the pair of change generations that fully determine the
/// answer: [`SceneActorBindings::revision`] (bumped by `bind` and every
/// refresh commit) and `QuestStageState::revision()` (stamped by every
/// quest-state mutator — a superset of the running-set changes, so an
/// occasional rebuild is wasted but never skipped). Both tokens are
/// process-wide monotone and fresh on construction, so a wholesale
/// save-load replacement cannot collide with a cached key (#4612's
/// contract; the post-load alias refresh bumps the bindings half anyway).
///
/// Guards are each taken and released alone, like the rebuild: the two
/// generation reads, the cache read, and the cache write.
#[derive(Debug, Default)]
pub struct RunningQuestBoundCache {
    /// `(bindings, lifecycle)` generation pair; `None` on a half means the
    /// resource is absent, which the default `(None, None)` key matches —
    /// correctly serving the empty set, since absent resources bind
    /// nothing.
    key: (Option<QuestRevision>, Option<QuestRevision>),
    bound: FxHashSet<EntityId>,
    /// Diagnostics: how many times the set was actually rebuilt versus
    /// served from cache. Surfaces in tests as the perf guard the site
    /// never had.
    pub rebuilds: u64,
}

impl Resource for RunningQuestBoundCache {}

/// [`running_quest_bound_entities`], served from
/// [`RunningQuestBoundCache`] when neither generation moved. Worlds
/// without the cache resource (ad-hoc test worlds) always rebuild — the
/// pre-#5293 behavior.
pub fn running_quest_bound_entities_cached(world: &World) -> FxHashSet<EntityId> {
    let key = {
        let bindings = world.try_resource::<SceneActorBindings>().map(|b| b.revision());
        let stages = world
            .try_resource::<QuestStageState>()
            .map(|s| s.revision());
        (bindings, stages)
    };
    // Cache read alone: the hit path clones the small bound set (tens of
    // entities on a live load) and never holds the guard across a probe.
    if let Some(cache) = world.try_resource::<RunningQuestBoundCache>()
        && cache.key == key {
            return cache.bound.clone();
        }
    let bound = running_quest_bound_entities(world);
    if let Some(mut cache) = world.try_resource_mut::<RunningQuestBoundCache>() {
        cache.key = key;
        cache.bound = bound.clone();
        cache.rebuilds += 1;
    }
    bound
}

/// #6705 — this subsystem's saved column(s). Called by the binary's `build_save_registry` in its
/// row order (the schema fingerprint is order-sensitive).
#[cfg(feature = "save")]
pub(super) fn register_saved(registry: &mut byroredux_save::SaveRegistry) {
    // QUST alias CNTO injections are permanent. Preserve their grant
    // ledger so the derived alias refresh after load cannot duplicate
    // already-saved inventory stacks. Faction bookkeeping inside this
    // resource is serde-skipped and re-derived from static QUST data.
    registry.register_resource::<QuestAliasInjectionState>("QuestAliasInjectionState");
}

/// The taken quest objects saved with their quest and item as stable identities (LMC-SAV-002..004); an entry
/// naming an absent plugin's form is dropped.
#[cfg(feature = "save")]
mod stable_taken {
    use std::collections::HashSet;

    use byroredux_core::stable_form_id::{SavedForm, StableForms};
    use serde::{Deserialize, Serialize};

    use crate::quest_stages::QuestFormId;

    type Taken = (QuestFormId, i32, u32);

    pub fn serialize<S: serde::Serializer>(taken: &HashSet<Taken>, ser: S) -> Result<S::Ok, S::Error> {
        taken
            .iter()
            .map(|&(quest, alias, item)| (quest.to_wire(), alias, SavedForm::save(item)))
            .collect::<Vec<_>>()
            .serialize(ser)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(de: D) -> Result<HashSet<Taken>, D::Error> {
        Ok(Vec::<(SavedForm, i32, SavedForm)>::deserialize(de)?
            .into_iter()
            .filter_map(|(quest, alias, item)| {
                let (quest, item) = (QuestFormId::from_wire(quest), item.load());
                Some((quest?, alias, item?))
            })
            .collect())
    }
}

/// The alias inventory grants saved with their quest, reference and item as stable identities (LMC-SAV-002..004); a
/// grant naming an absent plugin's form is dropped.
#[cfg(feature = "save")]
mod stable_grants {
    use std::collections::HashSet;

    use byroredux_core::stable_form_id::{SavedForm, StableForms};
    use serde::{Deserialize, Serialize};

    use crate::quest_stages::QuestFormId;

    type Grant = (QuestFormId, i32, u32, u32, u32);

    pub fn serialize<S: serde::Serializer>(grants: &HashSet<Grant>, ser: S) -> Result<S::Ok, S::Error> {
        grants
            .iter()
            .map(|&(quest, alias, reference, item, count)| {
                (quest.to_wire(), alias, SavedForm::save(reference), SavedForm::save(item), count)
            })
            .collect::<Vec<_>>()
            .serialize(ser)
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(de: D) -> Result<HashSet<Grant>, D::Error> {
        Ok(Vec::<(SavedForm, i32, SavedForm, SavedForm, u32)>::deserialize(de)?
            .into_iter()
            .filter_map(|(quest, alias, reference, item, count)| {
                let (quest, reference, item) = (QuestFormId::from_wire(quest), reference.load(), item.load());
                Some((quest?, alias, reference?, item?, count))
            })
            .collect())
    }
}
