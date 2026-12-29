//! The canonical world-interaction pipeline.
//!
//! Chooses one camera-forward interaction target and emits the same
//! `ActivateEvent` that script/package-driven activation already uses. The
//! gameplay actions it reads come from [`crate::input_actions`].

use byroredux_core::ecs::components::{FormIdComponent, PhysicsSourceForm};
use byroredux_core::ecs::{
    ActiveCamera, EntityId, GlobalTransform, Resource, Transform, World, WorldBound,
};
use byroredux_core::math::Vec3;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::components::DoorTeleport;
// The input half lived here until #7489; callers still name it through this module.
pub(crate) use crate::input_actions::{
    apply_control_setting, clear_debug_input, injected_hold_frames_remaining, papyrus_keycode,
    papyrus_mouse_keycode, queue_debug_action_hold, queue_debug_action_press, refresh_action_state,
    register_input_settings, sync_registered_settings, ActionBindings, ActionState, InjectedKeyHold,
    InjectedKeyPulse, InputAction,
};
use byroredux_core::ecs::components::Locked;


/// The camera-forward activation reach, in Bethesda units, of the games with no established setting for it.
///
/// 192 BU matches the familiar Creation-era default interaction reach and
/// keeps the reticle from selecting objects through an entire room.
const INTERACTION_REACH_BU: f32 = 192.0;
/// `iActivatePickLength`'s stock value on Oblivion, Fallout 3 and New Vegas.
const CLASSIC_PICK_LENGTH_BU: f32 = 150.0;

/// How far along the camera ray the player can activate. Oblivion, Fallout 3 and New Vegas read the load order's
/// `iActivatePickLength` ("The distance the player can activate, pick up and grab objects from", default 150: GECK
/// wiki *IActivatePickLength*), so a mod's value applies (#7623). The Creation Kit wiki calls the setting unused in
/// Skyrim; no setting is established for it or the later games.
fn activation_reach(world: &World) -> f32 {
    use byroredux_plugin::esm::reader::GameKind;
    let classic = world
        .try_resource::<byroredux_scripting::ScriptGame>()
        .is_some_and(|game| matches!(game.0, GameKind::Oblivion | GameKind::Fallout3NV));
    if !classic {
        return INTERACTION_REACH_BU;
    }
    byroredux_scripting::obscript_state::game_setting(world, "iActivatePickLength")
        .filter(|length| length.is_finite() && *length > 0.0)
        .unwrap_or(CLASSIC_PICK_LENGTH_BU)
}
const FALLBACK_INTERACTION_RADIUS_BU: f32 = 24.0;
const OCCLUSION_EPSILON_BU: f32 = 1.0;

/// Presentation/behavior category for the currently selected reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InteractionKind {
    Activate,
    Door,
    /// M66 — an in-cell door that is shut: activation opens it.
    OpenDoor,
    /// M66 — an in-cell door that is open: activation closes it.
    CloseDoor,
    Container,
    Corpse,
    /// #4697 — a loose world item ([`crate::inventory::is_pickup_target`]);
    /// activation routes through `container_loot_system` to `pickup_loot`.
    Pickup,
    /// P4 blocker 1 — a living quest-alias-bound actor: activation routes
    /// through the dialogue topic-selection system. Only alias-bound NPCs
    /// are candidates (a patron owned by no running quest has no authored
    /// dialogue route yet).
    Npc,
    /// A crafting bench (a furniture carrying a keyword some recipe is crafted at): activation opens
    /// the crafting page ([`crate::crafting`]).
    Craft,
    /// A bed the player can rest in to serve a jail sentence
    /// ([`crate::crime::jail_bed_system`]); offered only while serving one.
    Sleep,
    /// Furniture with a sitting position: activation seats the player
    /// ([`crate::player_seat`]).
    Sit,
}

impl InteractionKind {
    pub(crate) const fn verb(self) -> &'static str {
        match self {
            Self::Activate => "Activate",
            Self::Door | Self::OpenDoor => "Open",
            Self::CloseDoor => "Close",
            Self::Container | Self::Corpse => "Take all",
            Self::Pickup => "Take",
            Self::Npc => "Talk",
            Self::Sleep => "Sleep",
            Self::Sit => "Sit",
            Self::Craft => "Craft",
        }
    }
}

/// The single reference selected by the camera-forward interaction query.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct InteractionTarget {
    pub(crate) entity: EntityId,
    pub(crate) kind: InteractionKind,
    pub(crate) distance: f32,
}

/// Derived interaction state read by the HUD and action consumer.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct InteractionState {
    pub(crate) target: Option<InteractionTarget>,
}

impl Resource for InteractionState {}

/// #3059 (PERF-D1-02) — reusable buffer for [`collect_candidates`],
/// mirroring `FootstepScratch`'s per-frame Vec reuse (`components.rs`):
/// `collect_candidates` clears and refills this map instead of
/// allocating a fresh `std::collections::HashMap` (SipHash) every frame
/// the crosshair path runs. `select_interaction_target` moves the map
/// out via `std::mem::take` for the duration of its own use and hands it
/// back afterward so the allocated capacity survives to next frame. The
/// selection rows and sorted targets use the same ownership pattern (#3475).
#[derive(Default)]
pub(crate) struct InteractionCandidateScratch {
    pub(crate) candidates: FxHashMap<EntityId, InteractionKind>,
    targets: Vec<InteractionTarget>,
    rows: Vec<InteractionCandidate>,
}

impl Resource for InteractionCandidateScratch {}

/// Per-selection snapshot. Each storage is read once in a separate scope,
/// avoiding both per-candidate guards and nested component/resource locks.
struct InteractionCandidate {
    entity: EntityId,
    kind: InteractionKind,
    bound: Option<WorldBound>,
    blocked: bool,
    required_key: Option<u32>,
}

/// Last canonical activation retained past transient-event cleanup.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct InteractionTraceEntry {
    pub(crate) target: InteractionTarget,
    pub(crate) activator: Option<EntityId>,
    pub(crate) event_emitted: bool,
    pub(crate) outcome: String,
}

/// Lightweight runtime evidence for smoke tests and operator diagnostics.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct InteractionTrace {
    pub(crate) activation_count: u64,
    pub(crate) last: Option<InteractionTraceEntry>,
}

impl Resource for InteractionTrace {}

/// First gameplay-facing interaction slice.
///
/// Runs first in `Stage::Update`, before every `OnActivate` consumer. A fresh
/// E press therefore emits an event and lets scripts observe it in the same
/// frame; end-of-frame event cleanup remains unchanged.
pub(crate) fn interaction_system(world: &World, _dt: f32) {
    // PERK-HOOK-012 — an answered activate-choice box releases its held activation here, in Update before
    // every OnActivate consumer, as a fresh key press would.
    crate::perk_activate::resolve_answered_activation(world);
    let activate_pressed = world
        .try_resource::<ActionState>()
        .is_some_and(|state| state.was_pressed(InputAction::Activate));
    let target = select_interaction_target(world);

    if let Some(mut state) = world.try_resource_mut::<InteractionState>() {
        state.target = target;
    }

    if activate_pressed
        && let Some(target) = target {
            activate_target(world, target, true);
        }
}

fn select_interaction_target(world: &World) -> Option<InteractionTarget> {
    let (origin, direction) = camera_ray(world)?;
    let candidates = collect_candidates(world);
    let physical_corpses = corpse_collider_actors(world, &candidates);
    let (mut rows, mut targets) = world.try_resource_mut::<InteractionCandidateScratch>()
        .map(|mut scratch| (std::mem::take(&mut scratch.rows), std::mem::take(&mut scratch.targets)))
        .unwrap_or_default();
    rows.clear();
    targets.clear();
    rows.extend(candidates.iter().map(|(&entity, &kind)| InteractionCandidate {
        entity, kind, bound: None, blocked: false, required_key: None,
    }));
    snapshot_interaction_candidates(world, &mut rows);

    let reach = activation_reach(world);
    targets.extend(rows.iter()
        .filter(|row| !row.blocked)
        // Collider-backed corpses must be targeted at the body, not also at
        // the stale placement-root bound after the ragdoll has moved away.
        .filter(|row| !physical_corpses.contains(&row.entity))
        .filter_map(|row| {
            let bound = row.bound?;
            let distance = ray_sphere_distance(origin, direction, bound)?;
            (distance <= reach).then_some(InteractionTarget {
                entity: row.entity,
                kind: row.kind,
                distance,
            })
        }));
    // A ragdoll may fall away from the placement root's bound. Its nearest
    // physical hit identifies the same canonical actor inventory; never cast
    // through the first obstruction to find a body behind a wall.
    // M65 (#6912) — a living actor too: the placement root's fallback sphere sits at the feet, so a ray aimed
    // at a robot's chest misses it while hitting the robot's own body.
    let by_body = |kind: InteractionKind| matches!(kind, InteractionKind::Corpse | InteractionKind::Npc);
    if candidates.values().any(|kind| by_body(*kind))
        && let Some((entity, distance)) = ray_hit_actor(world, origin, direction, &candidates)
            && let Some(kind) = candidates.get(&entity).copied().filter(|kind| by_body(*kind))
                && rows.iter().any(|row| row.entity == entity && !row.blocked) {
                    targets.retain(|target| target.entity != entity);
                    targets.push(InteractionTarget { entity, kind, distance });
                }
    targets.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    let selected = targets.iter().copied()
        .find(|target| target_has_line_of_sight(world, *target, origin, direction));
    // #3059 / #3475 — retain the map and vector capacities. Release every
    // query/physics guard before returning the buffers to the resource.
    if let Some(mut scratch) = world.try_resource_mut::<InteractionCandidateScratch>() {
        scratch.candidates = candidates;
        scratch.rows = rows;
        scratch.targets = targets;
    }
    selected
}

fn snapshot_interaction_candidates(world: &World, rows: &mut [InteractionCandidate]) {
    if let Some(locks) = world.query::<Locked>() {
        for row in rows.iter_mut() {
            if let Some(lock) = locks.get(row.entity) {
                row.blocked = true;
                row.required_key = lock.key_form_id.filter(|key| *key != 0);
            }
        }
    }
    if rows.iter().any(|row| row.required_key.is_some()) {
        let player = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world);
        if let Some(inventory) = player
            .and_then(|entity| world.get::<byroredux_core::ecs::components::Inventory>(entity))
        {
            for row in rows.iter_mut() {
                if let Some(key) = row.required_key {
                    row.blocked = inventory.first_row_of(key).is_none();
                }
            }
        }
    }
    // M43 — a lock the player can pick is a target, key or no key.
    for row in rows.iter_mut().filter(|row| row.blocked) {
        if crate::lockpick::can_pick(world, row.entity) {
            row.blocked = false;
        }
    }
    if let Some(doors) = world.query::<byroredux_scripting::papyrus_demo::mg07_door::MG07LabyrinthianDoor>() {
        for row in rows.iter_mut() {
            row.blocked |= doors.get(row.entity)
                .is_some_and(|door| door.disabled || door.activation_blocked);
        }
    }
    if let Some(bounds) = world.query::<WorldBound>() {
        for row in rows.iter_mut().filter(|row| !row.blocked) {
            row.bound = bounds.get(row.entity).copied().filter(|bound| bound.radius > 0.0);
        }
    }
    if let Some(transforms) = world.query::<GlobalTransform>() {
        for row in rows.iter_mut().filter(|row| !row.blocked && row.bound.is_none()) {
            row.bound = transforms.get(row.entity)
                .map(|transform| WorldBound::new(transform.translation, FALLBACK_INTERACTION_RADIUS_BU));
        }
    }
    if let Some(transforms) = world.query::<Transform>() {
        for row in rows.iter_mut().filter(|row| !row.blocked && row.bound.is_none()) {
            row.bound = transforms.get(row.entity)
                .map(|transform| WorldBound::new(transform.translation, FALLBACK_INTERACTION_RADIUS_BU));
        }
    }
}

fn corpse_collider_actors(
    world: &World,
    candidates: &FxHashMap<EntityId, InteractionKind>,
) -> rustc_hash::FxHashSet<EntityId> {
    if !candidates
        .values()
        .any(|kind| *kind == InteractionKind::Corpse)
        || world
            .try_resource::<byroredux_physics::PhysicsWorld>()
            .is_none()
    {
        return Default::default();
    }
    let owners: Vec<_> = world
        .query::<byroredux_physics::ActorColliderOwner>()
        .map(|owners| {
            owners
                .iter()
                .filter(|(_, owner)| candidates.get(&owner.0) == Some(&InteractionKind::Corpse))
                .map(|(body, owner)| (body, owner.0))
                .collect()
        })
        .unwrap_or_default();
    let mut collider_entities: rustc_hash::FxHashSet<_> = world
        .query::<byroredux_physics::RapierHandles>()
        .map(|handles| {
            // Query just the candidate owners instead of copying every
            // collider in the scene on each interaction frame.
            let mut entities: rustc_hash::FxHashSet<_> = owners
                .iter()
                .filter(|(body, _)| handles.get(*body).is_some())
                .map(|(body, _)| *body)
                .collect();
            entities.extend(
                candidates
                    .keys()
                    .filter(|entity| handles.get(**entity).is_some())
                    .copied(),
            );
            entities
        })
        .unwrap_or_default();
    // Active ragdolls replace their kinematic RapierHandles rows. Their
    // dynamic bodies are owned by the articulation, not physics_sync.
    if let Some(ragdolls) = world.query::<byroredux_physics::Ragdoll>() {
        for (_, ragdoll) in ragdolls.iter() {
            collider_entities.extend(ragdoll.bodies.iter().map(|(bone, _, _)| *bone));
        }
    }
    let mut actors: rustc_hash::FxHashSet<_> = owners
        .into_iter()
        .filter(|(body, _)| collider_entities.contains(body))
        .map(|(_, actor)| actor)
        .collect();
    actors.extend(
        candidates
            .iter()
            .filter(|(entity, kind)| {
                **kind == InteractionKind::Corpse && collider_entities.contains(*entity)
            })
            .map(|(entity, _)| *entity),
    );
    actors
}

fn ray_hit_actor(
    world: &World,
    origin: Vec3,
    direction: Vec3,
    candidates: &FxHashMap<EntityId, InteractionKind>,
) -> Option<(EntityId, f32)> {
    let player = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world);
    let excluded = player.and_then(|player| {
        world
            .get::<byroredux_physics::RapierHandles>(player)
            .map(|handles| handles.body)
    });
    let reach = activation_reach(world);
    let hit = world
        .try_resource::<byroredux_physics::PhysicsWorld>()?
        .cast_ray(origin, direction, reach, excluded)?;
    let collider = ray_hit_entity(world, &hit)?;
    let actor = world.get::<byroredux_physics::ActorColliderOwner>(collider).map(|owner| owner.0).or_else(|| {
        // M65 (#6912) — a body-part model's bone collider is owner-unmarked: its parent chain leads to the actor.
        let mut cursor = collider;
        for _ in 0..32 {
            if candidates.contains_key(&cursor) {
                return Some(cursor);
            }
            cursor = world.get::<byroredux_core::ecs::components::Parent>(cursor)?.0;
        }
        None
    });
    Some((actor.unwrap_or(collider), hit.distance))
}

pub(crate) fn ray_hit_entity(
    world: &World,
    hit: &byroredux_physics::PhysicsRayHit,
) -> Option<EntityId> {
    let body = hit.body?;
    let ordinary = world
        .query::<byroredux_physics::RapierHandles>()
        .and_then(|handles| {
            handles
                .iter()
                .find_map(|(entity, handles)| (handles.body == body).then_some(entity))
        });
    ordinary.or_else(|| {
        world
            .query::<byroredux_physics::Ragdoll>()
            .and_then(|ragdolls| {
                ragdolls.iter().find_map(|(_, ragdoll)| {
                    ragdoll
                        .bodies
                        .iter()
                        .find_map(|(bone, handle, _)| (*handle == body).then_some(*bone))
                })
            })
    })
}

fn target_has_line_of_sight(
    world: &World,
    target: InteractionTarget,
    origin: Vec3,
    direction: Vec3,
) -> bool {
    let Some(_) = world.try_resource::<byroredux_physics::PhysicsWorld>() else {
        return true;
    };

    // #3058 — resolve only the player's own excluded body before
    // acquiring PhysicsWorld (a single targeted `get`, not a full
    // entity->body `Vec` collected up front for every rigid body in the
    // world). Keeps the resource/component lock order non-overlapping,
    // same as before. The reverse lookup (hit body -> owning entity)
    // below re-acquires the same query AFTER the raycast completes and
    // scans it directly — no intermediate `Vec` is ever materialised.
    let player = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world);
    let excluded_body = player.and_then(|entity| {
        world
            .query::<byroredux_physics::RapierHandles>()
            .and_then(|handles| handles.get(entity).map(|h| h.body))
    });

    let hit = {
        let physics = world.resource::<byroredux_physics::PhysicsWorld>();
        physics.cast_ray(
            origin,
            direction,
            target.distance + OCCLUSION_EPSILON_BU,
            excluded_body,
        )
    };
    let Some(hit) = hit else {
        return true;
    };
    let Some(hit_owner) = ray_hit_entity(world, &hit) else {
        return false;
    };

    collider_belongs_to_target(world, hit_owner, target.entity)
}

fn collider_belongs_to_target(world: &World, collider_entity: EntityId, target: EntityId) -> bool {
    if collider_entity == target {
        return true;
    }
    if world
        .get::<byroredux_physics::ActorColliderOwner>(collider_entity)
        .is_some_and(|owner| owner.0 == target)
    {
        return true;
    }
    // M65 (#6912) — a collider nested under the target is the target's own body. A creature's body-part
    // models bring their own bone colliders (a securitron's `bip01 rarm03`), which skeleton registration never
    // owner-marks, so without this walk the robot's arm occluded the robot and it could not be activated.
    let mut cursor = collider_entity;
    for _ in 0..32 {
        let Some(parent) = world.get::<byroredux_core::ecs::components::Parent>(cursor).map(|parent| parent.0) else {
            break;
        };
        if parent == target {
            return true;
        }
        cursor = parent;
    }
    let target_form = world.get::<FormIdComponent>(target).map(|form| form.0);
    let collider_form = world
        .get::<FormIdComponent>(collider_entity)
        .map(|form| form.0)
        .or_else(|| {
            world
                .get::<PhysicsSourceForm>(collider_entity)
                .map(|form| form.0)
        });
    target_form.is_some() && target_form == collider_form
}

/// The player's gameplay ray: along the active camera's forward, starting at
/// the eye. In third person the camera sits `player_camera_boom` behind the
/// eye on that same line (#5124), so the origin is advanced by the boom: the
/// ray still passes through the screen centre, but reach is measured from the
/// eye and a wall behind the player can no longer occlude everything in front.
pub(crate) fn camera_ray(world: &World) -> Option<(Vec3, Vec3)> {
    let camera = world.try_resource::<ActiveCamera>()?.0;
    let pose = world
        .get::<Transform>(camera)
        .map(|transform| (transform.translation, transform.rotation))
        .or_else(|| {
            world
                .get::<GlobalTransform>(camera)
                .map(|transform| (transform.translation, transform.rotation))
        })?;
    let direction = (pose.1 * Vec3::NEG_Z).normalize_or_zero();
    if direction.length_squared() == 0.0 {
        return None;
    }
    let origin = pose.0 + direction * crate::systems::player_camera_boom(world);
    Some((origin, direction))
}

/// #3059 (PERF-D1-02) — reuses [`InteractionCandidateScratch`] when
/// registered (the live engine, via `boot/schedule/`), falling back to a fresh
/// map otherwise (bare test worlds) so correctness never depends on the
/// scratch resource being present. Either way the map is `FxHashMap`
/// (SipHash → FxHash over an `EntityId` keyspace, per the project's
/// hot-path hashing rule, #2923/#1368/#2174) and there is no trailing
/// `Vec` conversion — callers iterate the map directly.
///
/// #3698 (ECS-P2-02) — the scratch map is taken OUT of
/// `InteractionCandidateScratch` (via `mem::take`, dropping the write
/// guard immediately) before `populate_candidates` runs, not populated
/// in place while the guard is held. `populate_candidates` acquires
/// component read guards (`DoorTeleport`, `RumbleOnActivate`,
/// `QuestAdvanceOnActivate`, `TwoStateActivator`,
/// `MG07LabyrinthianDoor`, and since #4697/#4698 `SceneAliasCandidate`
/// and `FormIdComponent`; since #5109 also the Talk arm's `Dead`,
/// `AiCombatState`, `ActorControlState` and `ActorValues`, each as one
/// bulk set build) — doing that while
/// `InteractionCandidateScratch`'s write guard was still open recorded
/// one scratch→component edge per guard per frame in the global
/// lock-order graph. Same capacity-reuse contract as before: whatever the caller
/// (`select_interaction_target`) hands back into the resource after
/// using this frame's map (`scratch.candidates = candidates;`, further
/// down this file) is what's taken out here next frame.
pub(crate) fn collect_candidates(world: &World) -> FxHashMap<EntityId, InteractionKind> {
    let mut candidates = match world.try_resource_mut::<InteractionCandidateScratch>() {
        Some(mut scratch) => std::mem::take(&mut scratch.candidates),
        None => FxHashMap::default(),
    };
    candidates.clear();
    populate_candidates(world, &mut candidates);
    add_perk_choice_actors(world, &mut candidates);
    candidates
}

/// M65 (SNK-PERK-001) / PERK-HOOK-007 — a living actor within reach that one of the player's perks offers an
/// *Activate* choice on is a target, although no quest binds it: Robotics Expert's robots ("deactivate a hostile
/// robot by sneaking up on it"). Its activation then composes the perk choices (`activate_target`). Only actors
/// near the player are asked, and the composition returns at once when the player holds no activate perk.
pub(crate) fn add_perk_choice_actors(world: &World, candidates: &mut FxHashMap<EntityId, InteractionKind>) {
    let Some(player) = crate::systems::PlayerEntity::get(world) else {
        return;
    };
    let Some(player_at) = world.get::<GlobalTransform>(player).map(|t| t.translation) else {
        return;
    };
    let reach = activation_reach(world);
    let near: Vec<EntityId> = crate::systems::faction_hostility::living_actors(world)
        .into_iter()
        .filter(|&actor| actor != player && !candidates.contains_key(&actor))
        .filter(|&actor| {
            world
                .get::<GlobalTransform>(actor)
                .is_some_and(|t| t.translation.distance(player_at) <= reach * 2.0)
        })
        .collect();
    for actor in near {
        if !byroredux_scripting::perk_entry_points::compose_activate_choices(world, player, actor).is_empty() {
            candidates.insert(actor, InteractionKind::Npc);
        }
    }
}

fn populate_candidates(world: &World, candidates: &mut FxHashMap<EntityId, InteractionKind>) {
    let browse = crate::inventory::uses_container_browser(world);
    // Release Inventory before checking reference identity/catalog resources.
    let inventories: Vec<_> = world
        .query::<byroredux_core::ecs::components::Inventory>()
        .map(|query| {
            query
                .iter()
                .filter(|(_, inventory)| browse || inventory.items.iter().any(|stack| stack.count > 0))
                .map(|(entity, _)| entity)
                .collect()
        })
        .unwrap_or_default();
    for entity in inventories {
        if crate::inventory::is_loot_source(world, entity) {
            let kind = if world
                .get::<byroredux_core::ecs::components::Dead>(entity)
                .is_some()
            {
                InteractionKind::Corpse
            } else {
                InteractionKind::Container
            };
            candidates.insert(entity, kind);
        }
    }
    // #4697 — loose items. Prefilter on the catalog while only
    // `SceneAliasCandidate` is held (item placements are a small share of
    // all placement roots), then run the full pickup predicate per survivor
    // with every guard released, the same order the loot-source arm keeps.
    let item_placements: Vec<_> = world
        .try_resource::<crate::inventory::InventoryCatalog>()
        .and_then(|catalog| {
            let identities = world.query::<byroredux_scripting::SceneAliasCandidate>()?;
            Some(
                identities
                    .iter()
                    .filter(|(_, identity)| catalog.is_pickup_base(identity.base_form_id))
                    .map(|(entity, _)| entity)
                    .collect(),
            )
        })
        .unwrap_or_default();
    for entity in item_placements {
        if crate::inventory::is_pickup_target(world, entity) {
            candidates.entry(entity).or_insert(InteractionKind::Pickup);
        }
    }
    if let Some(query) = world.query::<DoorTeleport>() {
        candidates.extend(
            query
                .iter()
                .map(|(entity, _)| (entity, InteractionKind::Door)),
        );
    }
    // P4 blocker 1 — living quest-alias-bound actors. The alias machinery's
    // own identity stamps (`SceneAliasCandidate`) prefilter the set; only
    // actors an actual running-quest alias binds survive, so an unbound
    // patron never shows a dead "Talk" prompt. `or_insert` keeps the loot
    // arm's Corpse/Container wins for dead carriers above.
    //
    // #5025 — the bound-entity set comes from one bulk pass whose guards
    // are each held alone (`running_quest_bound_entities`), and the
    // candidate ids are collected under the `SceneAliasCandidate` guard
    // alone with the `Dead`/`ActorValues` filters run after it drops — the
    // old shape nested those acquisitions inside the live query guard,
    // which the lock-order tracker recorded as `SceneAliasCandidate →
    // Dead` and closed an ABBA cycle with the walk_anim read pass.
    {
        let player = crate::systems::PlayerEntity::get(world);
        // #5293 — the bound set is small (tens of entities on a live load)
        // and now memoized on the binding + quest-lifecycle generations;
        // it used to rebuild the whole alias-definition table — one Vec per
        // alias-bearing quest in the load order — plus the actor and
        // candidate sets every frame. With `bound` as the driver, the
        // #5109 bulk builds invert into per-entity probes whose storage
        // guards are each held alone (the #5025 lock-order rule).
        let bound = byroredux_scripting::running_quest_bound_entities_cached(world);
        let refusals = crate::systems::npc_dialogue::collect_dialogue_refusals(world);
        for entity in bound {
            if Some(entity) == player {
                continue;
            }
            // #5043 — the dead, the fighting and the unconscious offer no
            // "Talk"; the dialogue selection refuses the same states.
            if refusals.refuses(entity) {
                continue;
            }
            if !world.has::<byroredux_core::ecs::components::ActorValues>(entity) {
                continue;
            }
            if !world.has::<byroredux_scripting::SceneAliasCandidate>(entity) {
                continue;
            }
            candidates.entry(entity).or_insert(InteractionKind::Npc);
        }
    }
    // M43 — crafting benches: placed furniture whose base carries a recipe keyword.
    let benches: Vec<EntityId> = world
        .try_resource::<crate::crafting::CraftingBook>()
        .and_then(|book| {
            let identities = world.query::<byroredux_scripting::SceneAliasCandidate>()?;
            Some(
                identities
                    .iter()
                    .filter(|(_, identity)| book.is_bench_base(identity.base_form_id))
                    .map(|(entity, _)| entity)
                    .collect(),
            )
        })
        .unwrap_or_default();
    for entity in benches {
        candidates.entry(entity).or_insert(InteractionKind::Craft);
    }
    // Ordinary rest and the jail sentence both start by activating a bed.
    if crate::oblivion_rest::supports_rest(world) || byroredux_scripting::jail::player_in_jail(world) {
        for entity in crate::crime::bed_entities(world) {
            candidates.entry(entity).or_insert(InteractionKind::Sleep);
        }
    }
    // A seat the player can take (New Vegas's opening: Doc Mitchell's couch).
    for entity in crate::player_seat::seat_entities(world) {
        candidates.entry(entity).or_insert(InteractionKind::Sit);
    }
    // A reference whose ObScript has an `OnActivate` block: activating it runs the block (the
    // Vit-o-matic Vigor Tester at Doc Mitchell's). Collected under the instance guard, tested after.
    let scripted: Vec<EntityId> = world
        .query::<byroredux_scripting::obscript_objects::ObScriptInstance>()
        .map(|instances| instances.iter().map(|(entity, _)| entity).collect())
        .unwrap_or_default();
    for entity in scripted {
        if byroredux_scripting::obscript_objects::has_activate_block(world, entity) {
            candidates.entry(entity).or_insert(InteractionKind::Activate);
        }
    }
    if let Some(query) = world.query::<byroredux_scripting::papyrus_demo::RumbleOnActivate>() {
        for (entity, script) in query.iter() {
            if matches!(
                script.state,
                byroredux_scripting::papyrus_demo::RumbleState::Active
            ) {
                candidates
                    .entry(entity)
                    .or_insert(InteractionKind::Activate);
            }
        }
    }
    if let Some(query) =
        world.query::<byroredux_scripting::papyrus_demo::quest_advance::QuestAdvanceOnActivate>()
    {
        for (entity, _) in query.iter() {
            candidates
                .entry(entity)
                .or_insert(InteractionKind::Activate);
        }
    }
    // Snapshot prompt eligibility before reading Door. The motion system acquires the
    // pair in TypeId order, so nesting these reads in a fixed order can close a cycle.
    let activators: Vec<_> = world
        .query::<byroredux_scripting::TwoStateActivator>()
        .map(|query| {
            query.iter()
                .filter(|(_, state)| !(state.is_animating || state.do_once && state.activated_once))
                .map(|(entity, state)| (entity, state.is_open))
                .collect()
        })
        .unwrap_or_default();
    if !activators.is_empty() {
        let doors = world.query::<crate::components::Door>();
        for (entity, is_open) in activators {
            let kind = match doors.as_ref().is_some_and(|doors| doors.contains(entity)) {
                true if is_open => InteractionKind::CloseDoor,
                true => InteractionKind::OpenDoor,
                false => InteractionKind::Activate,
            };
            candidates.entry(entity).or_insert(kind);
        }
    }
    if let Some(query) =
        world.query::<byroredux_scripting::papyrus_demo::mg07_door::MG07LabyrinthianDoor>()
    {
        for (entity, door) in query.iter() {
            if !door.disabled && !door.activation_blocked {
                candidates
                    .entry(entity)
                    .or_insert(InteractionKind::Activate);
            }
        }
    }
    // #4820 — a root spawned disabled (scripted `Disable()` or authored
    // "Initially Disabled", #4813) has no mesh or collider. It stays out
    // until its content exists — a live `Enable()` fills it the next frame
    // (#5065, `cell_loader::enabled`), whatever the ledger says before that
    // or its cell reloads. #5109 — hash-set membership,
    // not the O(n·m) `Vec::contains` this retain used to run per candidate.
    let withheld: FxHashSet<EntityId> = world
        .query::<crate::components::PlacementContentWithheld>()
        .map(|query| query.iter().map(|(entity, _)| entity).collect())
        .unwrap_or_default();
    if !withheld.is_empty() {
        candidates.retain(|entity, _| !withheld.contains(entity));
    }
    // #5865 — a Parent-Activate-Only reference cannot be activated directly,
    // so it is no target and offers no prompt.
    if world
        .try_resource::<byroredux_scripting::ActivateParentTable>()
        .is_some()
    {
        candidates.retain(|entity, _| !activates_only_through_parents(world, *entity));
    }
    // #4698 — a `Disable()`d placement keeps its root (#3278: FormID,
    // `DoorTeleport`, `Locked`, container `Inventory`) but spawns nothing
    // visible or solid, so it must not be a candidate either. Read live,
    // so a `Disable()` on a resident reference stops interaction at once
    // even though its meshes only go on the next load (the live strip is
    // the #5065 tracker's remaining half).
    if world
        .try_resource::<byroredux_scripting::ReferenceEnableState>()
        .is_some()
    {
        candidates.retain(|entity, _| {
            let placement = world.get::<FormIdComponent>(*entity).map(|id| id.0);
            !crate::cell_loader::spawn::placement_is_disabled(world, placement)
        });
    }
}

fn activation_is_blocked(world: &World, entity: EntityId) -> bool {
    if world.get::<Locked>(entity).is_some()
        && carried_unlock_key(world, entity).is_none()
        && !crate::lockpick::can_pick(world, entity)
    {
        return true;
    }
    world
        .get::<byroredux_scripting::papyrus_demo::mg07_door::MG07LabyrinthianDoor>(entity)
        .is_some_and(|door| door.disabled || door.activation_blocked)
}

fn carried_unlock_key(world: &World, target: EntityId) -> Option<u32> {
    let player = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world)?;
    key_held_by(world, target, player)
}

/// The key that opens `target`'s lock, when `holder` carries it (a positive-count stack of the lock's key form): the player's
/// activation reads it through [`carried_unlock_key`], a door's activator (an actor, a script's reference) through this
/// (door-runtime DRT-ACT-003).
pub(crate) fn key_held_by(world: &World, target: EntityId, holder: EntityId) -> Option<u32> {
    let key = world
        .get::<Locked>(target)
        .and_then(|lock| lock.key_form_id)
        .filter(|key| *key != 0)?;
    world
        .get::<byroredux_core::ecs::components::Inventory>(holder)?
        .first_row_of(key)?;
    Some(key)
}

/// Commit a key unlock only on activation, not while displaying the prompt.
/// The key remains in inventory; the existing saved ledger overrides XLOC on
/// future cell loads just as it does for a scripted Lock(false).
///
/// #5865 — `commit == false` only answers whether the key would open it, so an
/// activation that is going to be refused anyway does not spend the lock.
fn unlock_with_carried_key(world: &World, target: EntityId, commit: bool) -> bool {
    let Some(lock) = world.get::<Locked>(target).map(|lock| *lock) else {
        return true;
    };
    // M43 — no key: a pick may open it (engine policy, see `lockpick.rs`).
    let key = carried_unlock_key(world, target);
    let keyless = key.is_none();
    let bypass = if keyless { crate::lockpick::bypass_of(world, target) } else { None };
    if keyless && bypass.is_none() {
        return false;
    }
    let form = world
        .get::<byroredux_scripting::SceneAliasCandidate>(target)
        .map(|identity| identity.reference_form_id)
        .or_else(|| byroredux_scripting::condition::entity_global_form_id(world, target));
    // Do not unlock a placed reference if its persistent outcome cannot be
    // recorded. The live engine registers this resource before scene loading.
    if form.is_some()
        && world
            .try_resource::<byroredux_scripting::ReferenceLockState>()
            .is_none()
    {
        return false;
    }
    if !commit {
        return true;
    }
    // #8144 — on Fallout 3 / New Vegas the instantaneous pick / hack is skill-gated: an attempt
    // under the lock's level breaks the lock / locks the terminal out instead of opening it.
    if let Some(bypass) = bypass
        && !crate::lockpick::attempt_clears_skill_gate(world, bypass, lock.lock_level)
    {
        crate::lockpick::record_failed_attempt(world, target, bypass, lock);
        match bypass {
            crate::lockpick::Bypass::Pick => {
                log::info!("lockpick: lock on {target:?} broke");
                crate::notifications::push(world, "The lock broke");
            }
            crate::lockpick::Bypass::Hack => {
                log::info!("terminal locked out: {target:?}");
                crate::notifications::push(world, "The terminal is locked out");
            }
        }
        return false;
    }
    if let Some(mut locks) = world.query_mut::<Locked>() {
        locks.remove(target);
    }
    if let Some(form) = form {
        world
            .resource_mut::<byroredux_scripting::ReferenceLockState>()
            .set_unlocked(form);
    }
    if let Some(bypass) = bypass {
        match bypass {
            crate::lockpick::Bypass::Pick => {
                crate::notifications::push(world, "Picked the lock");
                crate::lockpick::raise_lockpick_event(world, target);
            }
            crate::lockpick::Bypass::Hack => {
                crate::notifications::push(world, "Hacked the terminal");
                crate::lockpick::raise_hack_event(world, target);
            }
        }
    } else {
        // GUI-PAGE-005 — the game's `sOpenWithKey` ("Unlocked with %s.") names the key.
        let key_name = key
            .and_then(|key| world.try_resource::<crate::inventory::InventoryCatalog>()?.item_name(key).map(str::to_owned))
            .unwrap_or_default();
        let message = world
            .try_resource::<byroredux_core::ui_labels::UiLabels>()
            .map_or_else(|| "Unlocked with key".to_owned(), |labels| labels.format("Unlocked with key", &[&key_name]));
        crate::notifications::push(world, message);
    }
    true
}

/// The activation path's own unlock, for the console: open the lock on `target` with a carried key, a held pick
/// or a hack, exactly as activating it does. True when it opened.
pub(crate) fn open_lock_for_console(world: &World, target: EntityId) -> bool {
    world.get::<Locked>(target).is_some() && unlock_with_carried_key(world, target, true)
}

/// Return the first forward intersection of a normalized camera ray with an
/// interaction bound. Kept crate-visible so the console can report the exact
/// selection inputs used by [`select_interaction_target`].
pub(crate) fn ray_sphere_distance(origin: Vec3, direction: Vec3, bound: WorldBound) -> Option<f32> {
    let from_center = origin - bound.center;
    let projection = from_center.dot(direction);
    let discriminant =
        projection * projection - (from_center.length_squared() - bound.radius * bound.radius);
    if discriminant < 0.0 {
        return None;
    }

    let root = discriminant.sqrt();
    let near = -projection - root;
    let far = -projection + root;
    if far < 0.0 {
        None
    } else {
        Some(near.max(0.0))
    }
}

/// The player activates `target`. With `compose_perks`, the activate entries of the player's perks are
/// composed first ([`crate::perk_activate`]); the default button of their choice box comes back here
/// without them, the entries already resolved.
pub(crate) fn activate_target(world: &World, target: InteractionTarget, compose_perks: bool) {
    // #4701 — a dead player opens no doors and fires no `ActivateEvent`; #7337 —
    // nor does one whose activation a script disabled.
    if !crate::systems::player_may_activate(world) {
        return;
    }
    // #5865 — the refusals come BEFORE the key is spent: a script-blocked
    // reference (default processing off) or a Parent-Activate-Only one opens
    // nothing, so it must stay locked. A Parent-Activate-Only reference is not
    // even a target (`populate_candidates`); this guards the direct call.
    if activates_only_through_parents(world, target.entity) {
        log::debug!("interaction: entity {} activates only through its parents", target.entity);
        return;
    }
    // PERK-HOOK-007 — before the lock gate: an activate entry may be what opens a lock the player cannot
    // (Skyrim's `doomTowerPerk` conditions its choice on the target's lock and lock level).
    if compose_perks
        && let Some(player) = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world) {
            match crate::perk_activate::compose_player_activation(world, player, target) {
                crate::perk_activate::PerkActivation::Default => {}
                crate::perk_activate::PerkActivation::Replaced => {
                    record_perk_activation(world, target, "Run Immediately");
                    return;
                }
                crate::perk_activate::PerkActivation::Offered => {
                    record_activation(world, target, None, false, "activate choice offered".to_string());
                    return;
                }
            }
        }
    if activation_is_blocked(world, target.entity) {
        return;
    }
    let blocked = byroredux_scripting::default_activation_blocked(world, target.entity);
    if !unlock_with_carried_key(world, target.entity, !blocked) {
        return;
    }
    let event = emit_activate_event(world, target.entity);
    let (activator, event_emitted, event_outcome) = match event {
        Ok(activator) => (Some(activator), true, "ActivateEvent emitted".to_string()),
        Err(error) => {
            log::error!("interaction: {error}");
            (None, false, format!("ActivateEvent failed: {error}"))
        }
    };

    // M47.2 — a script-blocked reference still sent `OnActivate` above; its
    // default processing (the door's transition) does not run.
    let outcome = if blocked {
        format!("{event_outcome}; default activation blocked by script")
    } else if target.kind == InteractionKind::Door {
        match crate::cell_loader::queue_door_transition(world, target.entity) {
            Ok(queued) => {
                log::info!(
                    "interaction: entity {} activated; queued {}",
                    target.entity,
                    queued.destination_label
                );
                format!("{event_outcome}; queued {}", queued.destination_label)
            }
            Err(error) => {
                log::warn!(
                    "interaction: entity {} activated, but its door transition was not queued: {}",
                    target.entity,
                    error
                );
                format!("{event_outcome}; door queue failed: {error}")
            }
        }
    } else if target.kind == InteractionKind::Craft {
        crate::crafting::request_crafting(world, target.entity);
        format!("{event_outcome}; crafting page requested")
    } else {
        event_outcome
    };
    record_activation(world, target, activator, event_emitted, outcome);
}

/// A perk's activate entry `label` ran in place of the player's activation of `target` (PERK-HOOK-007): the
/// activation the trace counts, with no `ActivateEvent`.
pub(crate) fn record_perk_activation(world: &World, target: InteractionTarget, label: &str) {
    let player = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world);
    let outcome = format!("perk activate entry {label:?} ran in place of the default activation");
    record_activation(world, target, player, false, outcome);
}

fn record_activation(
    world: &World,
    target: InteractionTarget,
    activator: Option<EntityId>,
    event_emitted: bool,
    outcome: String,
) {
    if let Some(mut trace) = world.try_resource_mut::<InteractionTrace>() {
        trace.activation_count = trace.activation_count.saturating_add(1);
        trace.last = Some(InteractionTraceEntry {
            target,
            activator,
            event_emitted,
            outcome,
        });
    }
}

/// The load doors an `ActivateEvent` from the player asks to open this frame.
///
/// #5868 — the E-press path queued the transition itself; nothing else read
/// `ActivateEvent` for a `DoorTeleport`, so a script `Door.Activate()`, a
/// lever wired through an activate parent, or a parent relay was a silent
/// no-op. A script-blocked door (default processing off) and a locked one do
/// not open; only the player's activation carries through a load door.
fn door_activation_targets(world: &World) -> Vec<EntityId> {
    let Some(player) = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world) else {
        return Vec::new();
    };
    let candidates: Vec<EntityId> = {
        let (Some(events), Some(doors)) = (
            world.query::<byroredux_scripting::ActivateEvent>(),
            world.query::<DoorTeleport>(),
        ) else {
            return Vec::new();
        };
        events
            .iter()
            .filter(|(entity, event)| event.activator == player && doors.get(*entity).is_some())
            .map(|(entity, _)| entity)
            .collect()
    };
    candidates
        .into_iter()
        .filter(|&door| world.get::<Locked>(door).is_none())
        .filter(|&door| !byroredux_scripting::default_activation_blocked(world, door))
        .collect()
}

/// Queue the transition for every load door [`door_activation_targets`] names.
/// A transition the E-press path already queued this frame (the slot holds one)
/// stands; the slot takes a single pending transition.
pub(crate) fn door_activation_system(world: &World, _dt: f32) {
    for door in door_activation_targets(world) {
        let already_queued = world
            .try_resource::<crate::cell_loader::PendingCellTransitionSlot>()
            .is_some_and(|slot| slot.0.is_some());
        if already_queued {
            return;
        }
        match crate::cell_loader::queue_door_transition(world, door) {
            Ok(queued) => log::info!(
                "interaction: scripted activation of door {door}; queued {}",
                queued.destination_label
            ),
            Err(error) => log::warn!("interaction: door {door} activated, transition not queued: {error}"),
        }
    }
}

/// CK *Reference*, Parent Activate Only: the reference "can ONLY be activated by
/// an Activate Parent - direct activation (e.g. by the player) will not be
/// possible" (scripts and the parent's relay still can).
fn activates_only_through_parents(world: &World, target: EntityId) -> bool {
    let Some(table) = world.try_resource::<byroredux_scripting::ActivateParentTable>() else {
        return false;
    };
    byroredux_scripting::condition::entity_global_form_id(world, target)
        .is_some_and(|form| table.takes_parent_activation_only(form))
}

/// Emit the engine-canonical activation marker and return the resolved
/// activator entity. Normal input and diagnostic commands both use this path.
pub(crate) fn emit_activate_event(
    world: &World,
    target: EntityId,
) -> Result<EntityId, &'static str> {
    let activator = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world)
        .unwrap_or(0);

    if activates_only_through_parents(world, target) {
        return Err("activates only through its activate parents");
    }
    let mut events = world
        .query_mut::<byroredux_scripting::ActivateEvent>()
        .ok_or("ActivateEvent storage is not registered")?;
    events.insert(target, byroredux_scripting::ActivateEvent { activator });
    Ok(activator)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::InputState;
    use byroredux_core::ecs::components::{CollisionShape, RigidBodyData};
    use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
    use byroredux_core::math::Quat;
    use winit::keyboard::KeyCode;

    /// [`input_world`](crate::input_actions::tests::input_world) plus what interaction writes.
    fn input_fixture() -> World {
        let mut world = crate::input_actions::tests::input_world();
        world.insert_resource(crate::notifications::PlayerNotifications::default());
        world.insert_resource(InteractionState::default());
        world.insert_resource(InteractionTrace::default());
        world
    }

    /// #7623 — Oblivion, FO3 and New Vegas reach as far as the load order's `iActivatePickLength`, 150 when it
    /// authors none; the other games keep the engine's reach.
    #[test]
    fn the_activation_reach_is_the_load_orders_pick_length() {
        use byroredux_plugin::esm::reader::GameKind;
        use byroredux_plugin::esm::records::{EsmIndex, GameSetting, SettingValue};
        use byroredux_scripting::obscript_state::GameSettings;
        let reach = |game: GameKind, authored: Option<i32>| {
            let mut index = EsmIndex::default();
            if let Some(value) = authored {
                let setting = GameSetting { form_id: 0x100, editor_id: "iActivatePickLength".to_owned(), value: SettingValue::Int(value) };
                index.game_settings.insert(0x100, setting);
            }
            let mut world = World::new();
            world.insert_resource(byroredux_scripting::ScriptGame(game));
            world.insert_resource(GameSettings::from_index(&index));
            activation_reach(&world)
        };
        for classic in [GameKind::Oblivion, GameKind::Fallout3NV] {
            assert_eq!(reach(classic, None), CLASSIC_PICK_LENGTH_BU);
            assert_eq!(reach(classic, Some(300)), 300.0, "a mod's value applies");
            assert_eq!(reach(classic, Some(0)), CLASSIC_PICK_LENGTH_BU);
        }
        assert_eq!(reach(GameKind::Skyrim, Some(300)), INTERACTION_REACH_BU);
        assert_eq!(activation_reach(&World::new()), INTERACTION_REACH_BU);
    }

    /// Bed prompts cover ordinary beds and jail beds. A chair is a seat.
    #[test]
    fn ordinary_and_jail_beds_are_sleep_candidates() {
        use byroredux_core::ecs::components::{Furniture, FurnitureMarker, FurnitureMarkerKind};
        use byroredux_scripting::obscript_ledger::{JailSentence, ObScriptLedger};
        let marker = |kind| FurnitureMarker { local_offset: [0.0; 3], heading_z_radians: None, animation_type: 0, kind };
        let mut world = input_fixture();
        world.register::<Furniture>();
        world.insert_resource(ObScriptLedger::default());
        let bed = world.spawn();
        world.insert(bed, Furniture { markers: vec![marker(FurnitureMarkerKind::Sleep)] });
        let chair = world.spawn();
        world.insert(chair, Furniture { markers: vec![marker(FurnitureMarkerKind::Sit)] });

        let mut candidates = FxHashMap::default();
        populate_candidates(&world, &mut candidates);
        assert!(!candidates.contains_key(&bed), "a scene without character rules has no rest action");

        world.resource_mut::<ObScriptLedger>().jail = Some(JailSentence { exit_marker: 1, days: 1.0 });
        populate_candidates(&world, &mut candidates);
        assert_eq!(candidates.get(&bed), Some(&InteractionKind::Sleep));
        assert_eq!(candidates.get(&chair), Some(&InteractionKind::Sit), "a chair is a seat, sentence or not");
        assert_eq!(InteractionKind::Sleep.verb(), "Sleep");

        world.resource_mut::<ObScriptLedger>().jail = None;
        use byroredux_core::character::{CharacterRuleset, LevelingModel};
        for model in [LevelingModel::FNV, LevelingModel::OBLIVION] {
            world.insert_resource(CharacterRuleset::new(model));
            candidates.clear();
            populate_candidates(&world, &mut candidates);
            assert_eq!(candidates.get(&bed), Some(&InteractionKind::Sleep));
            assert_eq!(candidates.get(&chair), Some(&InteractionKind::Sit));
        }
    }

    #[test]
    fn ray_sphere_rejects_behind_and_returns_near_surface_distance() {
        let forward = WorldBound::new(Vec3::new(0.0, 0.0, -100.0), 10.0);
        assert_eq!(
            ray_sphere_distance(Vec3::ZERO, Vec3::NEG_Z, forward),
            Some(90.0)
        );
        let behind = WorldBound::new(Vec3::new(0.0, 0.0, 100.0), 10.0);
        assert_eq!(ray_sphere_distance(Vec3::ZERO, Vec3::NEG_Z, behind), None);
    }

    #[test]
    fn interaction_selects_nearest_door_and_emits_activate_event() {
        let mut world = input_fixture();
        world.register::<byroredux_scripting::ActivateEvent>();

        let camera = world.spawn();
        world.insert(camera, Transform::IDENTITY);
        world.insert_resource(ActiveCamera(camera));
        world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(
            camera,
        ));

        let far = spawn_test_door(&mut world, Vec3::new(0.0, 0.0, -150.0));
        let near = spawn_test_door(&mut world, Vec3::new(0.0, 0.0, -80.0));
        world
            .resource_mut::<InputState>()
            .keys_held
            .insert(KeyCode::KeyE);

        refresh_action_state(&world);
        interaction_system(&world, 0.0);

        let selected = world.resource::<InteractionState>().target.unwrap();
        assert_eq!(selected.entity, near);
        assert_eq!(selected.kind, InteractionKind::Door);
        let events = world.query::<byroredux_scripting::ActivateEvent>().unwrap();
        assert!(events.get(near).is_some());
        assert!(events.get(far).is_none());
        let trace = world.resource::<InteractionTrace>();
        assert_eq!(trace.activation_count, 1);
        assert!(trace.last.as_ref().unwrap().event_emitted);
    }

    /// M47.2 — a script-blocked door still sends its `OnActivate` (the
    /// `ActivateEvent`) but does not run its default transition.
    #[test]
    fn a_script_blocked_door_emits_activate_but_does_not_transition() {
        use byroredux_core::ecs::components::FormIdComponent;
        use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
        let mut world = input_fixture();
        world.register::<byroredux_scripting::ActivateEvent>();
        let camera = world.spawn();
        world.insert(camera, Transform::IDENTITY);
        world.insert_resource(ActiveCamera(camera));
        world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(
            camera,
        ));
        let door = spawn_test_door(&mut world, Vec3::new(0.0, 0.0, -80.0));
        let mut pool = FormIdPool::new();
        let form = pool.intern(FormIdPair {
            plugin: PluginId::from_filename("Skyrim.esm"),
            local: LocalFormId(0x0001_2345),
        });
        world.insert_resource(pool);
        world.insert(door, FormIdComponent(form));
        let mut blocks = byroredux_scripting::ReferenceActivationBlocks::default();
        blocks.set_blocked(0x0001_2345, true);
        world.insert_resource(blocks);
        world
            .resource_mut::<InputState>()
            .keys_held
            .insert(KeyCode::KeyE);

        refresh_action_state(&world);
        interaction_system(&world, 0.0);

        let events = world.query::<byroredux_scripting::ActivateEvent>().unwrap();
        assert!(events.get(door).is_some(), "OnActivate still fires");
        drop(events);
        let trace = world.resource::<InteractionTrace>();
        let outcome = &trace.last.as_ref().unwrap().outcome;
        assert!(outcome.contains("default activation blocked"), "{outcome}");
    }

    #[test]
    fn lethal_combat_then_physical_activation_loots_corpse_through_its_collider() {
        use byroredux_core::ecs::components::{
            ActorValues, ActorVitals, Dead, Inventory, ItemStack,
        };
        let mut world = physics_fixture();
        byroredux_scripting::register(&mut world);
        world.register::<Dead>();
        world.insert_resource(crate::combat::CombatState::default());
        let player = spawn_camera(&mut world);
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        world.insert(player, Inventory::new());
        let actor = world.spawn();
        world.insert(actor, WorldBound::new(Vec3::new(1000.0, 0.0, -100.0), 10.0));
        world.insert(
            actor,
            Inventory {
                items: vec![ItemStack::new(0x5678, 5)],
            },
        );
        world.insert(actor, ActorValues::from_pairs([(0x2D4, 10.0)]));
        world.insert(actor, ActorVitals { health: 0x2D4 });
        // A separate ragdoll body can move completely off the actor-root bound.
        let body = spawn_static_collider(&mut world, Vec3::new(0.0, 0.0, -80.0), None);
        world.insert(body, byroredux_physics::ActorColliderOwner(actor));
        prepare_test_ragdoll(&mut world, actor, body);
        byroredux_physics::physics_sync_system(&world, 0.0);
        assert!(
            select_interaction_target(&world).is_none(),
            "living actor is not lootable"
        );
        world.insert(
            actor,
            byroredux_scripting::HitEvent {
                aggressor: player,
                source: player,
                projectile: 0,
                damage: 20.0,
                power_attack: false,
                sneak_attack: false,
                bash_attack: false,
                blocked: false,
                arrow: false,
                physical: None,
                ignores_resistance: false,
            },
        );
        crate::combat::combat_damage_system(&world, 0.0);
        assert!(world.get::<Dead>(actor).is_some());
        assert!(world.get::<byroredux_physics::Ragdoll>(body).is_some());
        assert!(world
            .get::<byroredux_physics::RapierHandles>(body)
            .is_none());
        world
            .resource_mut::<byroredux_physics::PhysicsWorld>()
            .update_query_pipeline();
        world
            .resource_mut::<InputState>()
            .keys_held
            .insert(KeyCode::KeyE);
        refresh_action_state(&world);
        interaction_system(&world, 0.0);
        let target = world.resource::<InteractionState>().target.unwrap();
        assert_eq!(target.entity, actor);
        assert_eq!(target.kind, InteractionKind::Corpse);
        crate::inventory::container_loot_system(&world, 0.0);
        assert!(world.get::<Inventory>(actor).unwrap().is_empty());
        assert_eq!(
            world.get::<Inventory>(player).unwrap().items,
            vec![ItemStack::new(0x5678, 5)]
        );
        assert!(select_interaction_target(&world).is_none());
    }

    #[test]
    fn wall_blocks_corpse_collider_targeting() {
        use byroredux_core::ecs::components::{Dead, Inventory, ItemStack};
        let mut world = physics_fixture();
        spawn_camera(&mut world);
        let actor = world.spawn();
        // The old placement bound is in front of the wall; it must not act
        // as a second loot target after the body has fallen behind it.
        world.insert(actor, WorldBound::new(Vec3::new(0.0, 0.0, -20.0), 5.0));
        world.insert(actor, Dead);
        world.insert(
            actor,
            Inventory {
                items: vec![ItemStack::new(0x1234, 1)],
            },
        );
        let body = spawn_static_collider(&mut world, Vec3::new(0.0, 0.0, -80.0), None);
        world.insert(body, byroredux_physics::ActorColliderOwner(actor));
        spawn_static_collider(&mut world, Vec3::new(0.0, 0.0, -40.0), None);
        byroredux_physics::physics_sync_system(&world, 0.0);
        prepare_test_ragdoll(&mut world, actor, body);
        crate::ragdoll::activate_ragdoll(&world, body).unwrap();
        world
            .resource_mut::<byroredux_physics::PhysicsWorld>()
            .update_query_pipeline();
        assert!(select_interaction_target(&world).is_none());
    }

    #[test]
    fn matching_key_unlocks_on_physical_activation_and_records_persistent_override() {
        use byroredux_core::ecs::components::{Inventory, ItemStack};
        let mut world = input_fixture();
        world.register::<byroredux_scripting::ActivateEvent>();
        world.insert_resource(byroredux_scripting::ReferenceLockState::default());
        let player = spawn_camera(&mut world);
        world.insert(
            player,
            Inventory {
                items: vec![ItemStack::new(0xCAFE, 1)],
            },
        );
        let door = spawn_test_door(&mut world, Vec3::new(0.0, 0.0, -80.0));
        world.insert(
            door,
            Locked {
                lock_level: 100,
                key_form_id: Some(0xCAFE),
            },
        );
        world.insert(
            door,
            byroredux_scripting::SceneAliasCandidate {
                reference_form_id: 0x1234,
                base_form_id: 0x5678,
                ..Default::default()
            },
        );
        assert_eq!(select_interaction_target(&world).unwrap().entity, door);
        assert!(
            world.has::<Locked>(door),
            "looking at a lock must not unlock it"
        );
        world
            .resource_mut::<InputState>()
            .keys_held
            .insert(KeyCode::KeyE);
        refresh_action_state(&world);
        interaction_system(&world, 0.0);
        assert!(!world.has::<Locked>(door));
        assert!(world.has::<byroredux_scripting::ActivateEvent>(door));
        assert_eq!(
            world.get::<Inventory>(player).unwrap().items,
            vec![ItemStack::new(0xCAFE, 1)]
        );
        assert_eq!(
            world
                .resource::<byroredux_scripting::ReferenceLockState>()
                .override_for(0x1234),
            Some(byroredux_scripting::LockOverride::Unlocked)
        );
    }

    #[test]
    fn key_gate_rejects_missing_zero_count_wrong_and_keyless_locks() {
        use byroredux_core::ecs::components::{Inventory, ItemStack};
        let mut world = input_fixture();
        let player = spawn_camera(&mut world);
        let door = spawn_test_door(&mut world, Vec3::new(0.0, 0.0, -80.0));
        for (key, items) in [
            (Some(0xCAFE), vec![]),
            (Some(0xCAFE), vec![ItemStack::new(0xCAFE, 0)]),
            (Some(0xCAFE), vec![ItemStack::new(0xBEEF, 1)]),
            (None, vec![ItemStack::new(0xCAFE, 1)]),
            (Some(0), vec![ItemStack::new(0, 1)]),
        ] {
            world.insert(player, Inventory { items });
            world.insert(
                door,
                Locked {
                    lock_level: 50,
                    key_form_id: key,
                },
            );
            assert!(activation_is_blocked(&world, door));
            assert!(select_interaction_target(&world).is_none());
            assert!(!unlock_with_carried_key(&world, door, true));
            assert!(world.has::<Locked>(door));
        }
    }

    #[test]
    fn talk_arm_bulk_filters_admit_only_living_bound_actors() {
        // #5109 — the Talk arm's refusal / actor / binding filters run as
        // bulk set builds (one storage guard each) instead of per-root
        // `World::get` chains. This pins their combined semantics at
        // scale: of many alias-candidate roots, exactly the living,
        // non-refusing actors bound by a running quest offer "Talk".
        use byroredux_core::ecs::components::{ActorValues, Dead};
        use byroredux_plugin::esm::records::{AliasFillType, QuestAlias, QustRecord};
        use byroredux_scripting::quest_stages::QuestStageState;
        use byroredux_scripting::{ActorControlState, AiCombatState, QuestFormId};

        const QUEST: u32 = 0x10;
        let mut world = input_fixture();
        byroredux_scripting::register(&mut world);
        let player = world.spawn();
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        world.insert_resource(QuestStageState::default());
        // Quests QUEST..QUEST+3 run; QUEST+4 stays installed but stopped.
        for quest in 0..4 {
            world
                .resource_mut::<QuestStageState>()
                .start_quest(QuestFormId(QUEST + quest), None);
        }

        let stamp = |reference: u32| byroredux_scripting::SceneAliasCandidate {
            reference_form_id: reference,
            base_form_id: 0xB00 + reference,
            ..Default::default()
        };
        let actor_values = || ActorValues::from_pairs([(0x2D4, 10.0)]);
        // Living actor a running quest binds — the one "Talk" candidate.
        let bound = world.spawn();
        world.insert(bound, stamp(0xA1));
        world.insert(bound, actor_values());
        // Bound living actors that each refuse dialogue for one reason.
        let dead = world.spawn();
        world.insert(dead, stamp(0xA2));
        world.insert(dead, actor_values());
        world.insert(dead, Dead);
        let fighting = world.spawn();
        world.insert(fighting, stamp(0xA3));
        world.insert(fighting, actor_values());
        world.insert(
            fighting,
            AiCombatState {
                target: player,
                attack_cooldown_remaining: 0.0,
            },
        );
        let unconscious = world.spawn();
        world.insert(unconscious, stamp(0xA4));
        world.insert(unconscious, actor_values());
        world.insert(
            unconscious,
            ActorControlState {
                unconscious: true,
                ..Default::default()
            },
        );
        // Living actor whose quest is installed but never started.
        let stopped = world.spawn();
        world.insert(stopped, stamp(0xA5));
        world.insert(stopped, actor_values());
        // Inert placement roots: stamped, not actors.
        let inert: Vec<_> = (0..64)
            .map(|n| {
                let entity = world.spawn();
                world.insert(entity, stamp(0xB0 + n));
                entity
            })
            .collect();

        byroredux_scripting::install_scene_quest_aliases(
            &mut world,
            (0..=4).map(|n| QustRecord {
                form_id: QUEST + n,
                aliases: vec![QuestAlias {
                    alias_id: 1,
                    fill_type: Some(AliasFillType::ForcedReference(0xA1 + n)),
                    ..Default::default()
                }],
                ..Default::default()
            }),
        );
        byroredux_scripting::refresh_scene_actor_bindings(&world);

        let mut candidates = FxHashMap::default();
        populate_candidates(&world, &mut candidates);
        assert_eq!(
            candidates.get(&bound),
            Some(&InteractionKind::Npc),
            "the living running-quest-bound actor is talkable"
        );
        for (refused, reason) in [
            (dead, "dead"),
            (fighting, "fighting"),
            (unconscious, "unconscious"),
            (stopped, "bound only by a stopped quest"),
        ] {
            assert!(
                !candidates.contains_key(&refused),
            "a {reason} bound actor must not be talkable"
            );
        }
        for entity in inert {
            assert!(
                !candidates.contains_key(&entity),
                "a stamped non-actor root must not be talkable"
            );
        }
    }

    #[test]
    fn physical_activate_takes_container_inventory_once() {
        use byroredux_core::ecs::components::{Inventory, ItemStack};
        use byroredux_plugin::esm::records::{ContainerRecord, EsmIndex};

        for locked in [false, true] {
            let mut world = input_fixture();
            world.register::<byroredux_scripting::ActivateEvent>();
            let player = spawn_camera(&mut world);
            world.insert_resource(crate::systems::PlayerEntity(Some(player)));
            world.insert(player, Inventory::new());
            let mut index = EsmIndex::default();
            world.insert_resource(byroredux_scripting::ReferenceLockState::default());
            if locked {
                world
                    .get_mut::<Inventory>(player)
                    .unwrap()
                    .push(ItemStack::new(0xBEEF, 1));
            }
            let mut expected = world.get::<Inventory>(player).unwrap().items.clone();
            expected.push(ItemStack::new(0x1234, 9));
            index.containers.insert(
                0xCAFE,
                ContainerRecord {
                    form_id: 0xCAFE,
                    editor_id: "TestChest".into(),
                    full_name: "Chest".into(),
                    model_path: String::new(),
                    weight: 0.0,
                    flags: 0,
                    open_sound: 0,
                    close_sound: 0,
                    script_form_id: 0,
                    script_instance: None,
                    contents: Vec::new(),
                },
            );
            crate::inventory::install_catalog(&mut world, &index);
            let chest = world.spawn();
            if locked {
                world.insert(
                    chest,
                    Locked {
                        lock_level: 50,
                        key_form_id: Some(0xBEEF),
                    },
                );
            }
            let center = Vec3::new(0.0, 0.0, -80.0);
            world.insert(chest, WorldBound::new(center, 10.0));
            world.insert(
                chest,
                byroredux_scripting::SceneAliasCandidate {
                    reference_form_id: 0xABCD,
                    base_form_id: 0xCAFE,
                    ..Default::default()
                },
            );
            world.insert(
                chest,
                Inventory {
                    items: vec![ItemStack::new(0x1234, 9)],
                },
            );
            world
                .resource_mut::<InputState>()
                .keys_held
                .insert(KeyCode::KeyE);
            refresh_action_state(&world);
            interaction_system(&world, 0.0);
            let selected = world.resource::<InteractionState>().target.unwrap();
            assert_eq!(selected.entity, chest);
            assert_eq!(selected.kind, InteractionKind::Container);
            assert_eq!(selected.kind.verb(), "Take all");
            assert!(!world.has::<Locked>(chest));
            crate::inventory::container_loot_system(&world, 0.0);
            assert!(world.get::<Inventory>(chest).unwrap().is_empty());
            let expected_messages = if locked {
                vec!["Unlocked with key".to_owned(), "Took 9 items".to_owned()]
            } else {
                vec!["Took 9 items".to_owned()]
            };
            assert_eq!(crate::notifications::drain(&world), expected_messages);
            assert_eq!(world.get::<Inventory>(player).unwrap().items, expected);
            assert_eq!(
                world
                    .get::<byroredux_scripting::ActivateEvent>(chest)
                    .unwrap()
                    .activator,
                player
            );

            refresh_action_state(&world);
            interaction_system(&world, 0.0);
            crate::inventory::container_loot_system(&world, 0.0);
            assert!(world.resource::<InteractionState>().target.is_none());
            assert_eq!(world.resource::<InteractionTrace>().activation_count, 1);
            assert!(
                crate::notifications::drain(&world).is_empty(),
                "holding E must not repeat feedback"
            );
            assert_eq!(world.get::<Inventory>(player).unwrap().items, expected);
        }
    }

    /// Register a single MISC item base in a fresh catalog, the shape
    /// `install_catalog` builds from a real plugin index.
    fn install_misc_catalog(world: &mut World, base: u32, name: &str) {
        use byroredux_plugin::esm::records::{
            common::CommonItemFields, EsmIndex, ItemKind, ItemRecord,
        };
        let mut index = EsmIndex::default();
        index.items.insert(
            base,
            ItemRecord {
                form_id: base,
                common: CommonItemFields {
                    full_name: name.into(),
                    ..Default::default()
                },
                kind: ItemKind::Misc,
            },
        );
        crate::inventory::install_catalog(world, &index);
    }

    /// A placed REFR of `base` with its own interned placement identity —
    /// the `stamp_quest_reference` shape every cell-loaded root carries.
    fn spawn_placed_reference(
        world: &mut World,
        center: Vec3,
        reference: u32,
        base: u32,
    ) -> EntityId {
        let entity = world.spawn();
        world.insert(entity, Transform::new(center, Quat::IDENTITY, 1.0));
        world.insert(entity, WorldBound::new(center, 10.0));
        let form = world.resource_mut::<FormIdPool>().intern(FormIdPair {
            plugin: PluginId::from_filename("Test.esm"),
            local: LocalFormId(reference),
        });
        world.insert(entity, FormIdComponent(form));
        world.insert(
            entity,
            byroredux_scripting::SceneAliasCandidate {
                reference_form_id: reference,
                base_form_id: base,
                ..Default::default()
            },
        );
        entity
    }

    /// #4697 / #4706 — the whole input path for a loose item: aim + E
    /// selects a "Take" candidate, the activation reaches `pickup_loot`,
    /// the player gains the authored `XCNT` stack, the placement is marked
    /// and its tombstone parked (a respawn of the same REFR comes back
    /// already taken), and the taken item stops being a candidate.
    #[test]
    fn physical_activate_picks_up_a_loose_item_stack() {
        use byroredux_core::ecs::components::{Inventory, ItemStack};
        let mut world = input_fixture();
        world.register::<byroredux_scripting::ActivateEvent>();
        world.register::<crate::inventory::PickedUp>();
        world.insert_resource(FormIdPool::new());
        world.insert_resource(
            crate::cell_loader::reference_state::PersistentReferenceStates::default(),
        );
        let player = spawn_camera(&mut world);
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        world.insert(player, Inventory::new());
        install_misc_catalog(&mut world, 0xA110, "Rounds");
        let item = spawn_placed_reference(&mut world, Vec3::new(0.0, 0.0, -80.0), 0x0B0B, 0xA110);
        world.insert(item, crate::inventory::PlacedItemCount(12));

        world
            .resource_mut::<InputState>()
            .keys_held
            .insert(KeyCode::KeyE);
        refresh_action_state(&world);
        interaction_system(&world, 0.0);
        let selected = world.resource::<InteractionState>().target.unwrap();
        assert_eq!(selected.entity, item);
        assert_eq!(selected.kind, InteractionKind::Pickup);
        assert_eq!(selected.kind.verb(), "Take");
        crate::inventory::container_loot_system(&world, 0.0);

        assert_eq!(
            world.get::<Inventory>(player).unwrap().items,
            vec![ItemStack::new(0xA110, 12)],
            "the whole authored stack, not one item"
        );
        assert!(world.has::<crate::inventory::PickedUp>(item));
        assert_eq!(
            crate::notifications::drain(&world),
            vec!["Added Rounds (12)".to_owned()]
        );

        // The tombstone is parked: the same REFR respawned comes back taken.
        let respawn = world.spawn();
        let form = world.get::<FormIdComponent>(item).unwrap().0;
        world.insert(respawn, FormIdComponent(form));
        assert!(crate::cell_loader::reference_state::restore(
            &mut world, respawn
        ));
        assert!(world.has::<crate::inventory::PickedUp>(respawn));

        // A taken item is no longer offered.
        world.resource_mut::<InputState>().keys_held.clear();
        refresh_action_state(&world);
        interaction_system(&world, 0.0);
        assert!(world.resource::<InteractionState>().target.is_none());
    }

    /// #4698 — a `Disable()`d door or container keeps its root payloads
    /// (#3278) but is neither selected nor activated; re-enabling it
    /// restores both.
    #[test]
    fn disabled_door_and_container_are_not_interaction_candidates() {
        use byroredux_core::ecs::components::{Inventory, ItemStack};
        use byroredux_plugin::esm::records::{ContainerRecord, EsmIndex};
        let mut world = input_fixture();
        world.register::<byroredux_scripting::ActivateEvent>();
        world.insert_resource(FormIdPool::new());
        world.insert_resource(byroredux_scripting::ReferenceEnableState::default());
        let player = spawn_camera(&mut world);
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        world.insert(player, Inventory::new());
        let mut index = EsmIndex::default();
        index.containers.insert(
            0xCAFE,
            ContainerRecord {
                form_id: 0xCAFE,
                editor_id: "TestChest".into(),
                full_name: "Chest".into(),
                model_path: String::new(),
                weight: 0.0,
                flags: 0,
                open_sound: 0,
                close_sound: 0,
                script_form_id: 0,
                script_instance: None,
                contents: Vec::new(),
            },
        );
        crate::inventory::install_catalog(&mut world, &index);

        let door = spawn_placed_reference(&mut world, Vec3::new(0.0, 0.0, -80.0), 0xD00, 0x5678);
        world.insert(
            door,
            DoorTeleport {
                destination_form_id: 0x1234,
                position_zup: [0.0; 3],
                rotation_zup: [0.0; 3],
            },
        );
        let chest = spawn_placed_reference(&mut world, Vec3::new(0.0, 0.0, -60.0), 0xC0, 0xCAFE);
        world.insert(
            chest,
            Inventory {
                items: vec![ItemStack::new(0x1234, 3)],
            },
        );
        for reference in [0xD00, 0xC0] {
            world
                .resource_mut::<byroredux_scripting::ReferenceEnableState>()
                .set_enabled(reference, false);
        }

        let candidates = collect_candidates(&world);
        assert!(!candidates.contains_key(&door), "disabled door");
        assert!(!candidates.contains_key(&chest), "disabled container");
        world
            .resource_mut::<InputState>()
            .keys_held
            .insert(KeyCode::KeyE);
        refresh_action_state(&world);
        interaction_system(&world, 0.0);
        assert!(world.resource::<InteractionState>().target.is_none());
        assert!(!world.has::<byroredux_scripting::ActivateEvent>(door));
        assert!(!world.has::<byroredux_scripting::ActivateEvent>(chest));

        world
            .resource_mut::<byroredux_scripting::ReferenceEnableState>()
            .set_enabled(0xD00, true);
        let candidates = collect_candidates(&world);
        assert_eq!(candidates.get(&door), Some(&InteractionKind::Door));
        assert!(!candidates.contains_key(&chest));
    }

    /// #4820 — a door spawned disabled (scripted `Disable()` or authored
    /// "Initially Disabled", #4813) has no mesh or collider, and a live
    /// `Enable()` re-spawns neither. It must stay out of interaction until
    /// its cell reloads, not become an invisible door that still teleports.
    #[test]
    fn a_root_spawned_disabled_stays_uninteractive_after_a_live_enable() {
        let mut world = input_fixture();
        world.insert_resource(FormIdPool::new());
        world.insert_resource(byroredux_scripting::ReferenceEnableState::default());
        let door = spawn_placed_reference(&mut world, Vec3::new(0.0, 0.0, -80.0), 0xD00, 0x5678);
        world.insert(
            door,
            DoorTeleport {
                destination_form_id: 0x1234,
                position_zup: [0.0; 3],
                rotation_zup: [0.0; 3],
            },
        );
        world.insert(door, crate::components::PlacementContentWithheld);
        assert!(!collect_candidates(&world).contains_key(&door));

        world
            .resource_mut::<byroredux_scripting::ReferenceEnableState>()
            .set_enabled(0xD00, true);
        assert!(
            !collect_candidates(&world).contains_key(&door),
            "Enable() on a content-less root must not make it interactive"
        );
    }

    /// #4701 — a `Dead` player's E press selects (the prompt is harmless)
    /// but fires no activation, and a player activation that still reaches
    /// the loot consumer (a script's or console's `Activate`) moves nothing.
    #[test]
    fn dead_player_neither_activates_nor_loots() {
        use byroredux_core::ecs::components::{Dead, Inventory, ItemStack};
        let mut world = input_fixture();
        world.register::<byroredux_scripting::ActivateEvent>();
        world.register::<Dead>();
        world.insert_resource(FormIdPool::new());
        let player = spawn_camera(&mut world);
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        world.insert(player, Inventory::new());
        world.insert(player, Dead);
        install_misc_catalog(&mut world, 0xA110, "Rounds");
        let door = spawn_test_door(&mut world, Vec3::new(0.0, 0.0, -80.0));
        let item = spawn_placed_reference(&mut world, Vec3::new(0.0, 0.0, -150.0), 0x0B0B, 0xA110);

        world
            .resource_mut::<InputState>()
            .keys_held
            .insert(KeyCode::KeyE);
        refresh_action_state(&world);
        interaction_system(&world, 0.0);
        assert!(!world.has::<byroredux_scripting::ActivateEvent>(door));
        assert_eq!(world.resource::<InteractionTrace>().activation_count, 0);

        world.insert(
            item,
            byroredux_scripting::ActivateEvent { activator: player },
        );
        crate::inventory::container_loot_system(&world, 0.0);
        assert!(world.get::<Inventory>(player).unwrap().items.is_empty());
        assert!(crate::notifications::drain(&world).is_empty());

        world.remove::<Dead>(player);
        crate::inventory::container_loot_system(&world, 0.0);
        assert_eq!(
            world.get::<Inventory>(player).unwrap().items,
            vec![ItemStack::new(0xA110, 1)],
            "the same activation lands once the player is alive"
        );
    }

    /// #7337 — a script's `DisablePlayerControls` that selects activation (CK `abActivate`; the GECK's Movement
    /// flag and Oblivion's bare call take it too) fires no activation; the same press activates once the script
    /// gives the control back.
    #[test]
    fn a_script_lock_on_activation_fires_no_activation() {
        let mut world = input_fixture();
        world.register::<byroredux_scripting::ActivateEvent>();
        world.insert_resource(FormIdPool::new());
        world.insert_resource(byroredux_scripting::PlayerControlState { activation_enabled: false, ..Default::default() });
        let player = spawn_camera(&mut world);
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        let door = spawn_test_door(&mut world, Vec3::new(0.0, 0.0, -80.0));

        world.resource_mut::<InputState>().keys_held.insert(KeyCode::KeyE);
        refresh_action_state(&world);
        interaction_system(&world, 0.0);
        assert!(!world.has::<byroredux_scripting::ActivateEvent>(door));
        assert_eq!(world.resource::<InteractionTrace>().activation_count, 0);

        world.resource_mut::<byroredux_scripting::PlayerControlState>().activation_enabled = true;
        world.resource_mut::<InputState>().keys_held.clear();
        refresh_action_state(&world);
        world.resource_mut::<InputState>().keys_held.insert(KeyCode::KeyE);
        refresh_action_state(&world);
        interaction_system(&world, 0.0);
        assert_eq!(world.resource::<InteractionTrace>().activation_count, 1, "the control is back");
    }

    #[test]
    fn solid_collider_between_camera_and_door_blocks_selection() {
        let mut world = physics_fixture();
        spawn_camera(&mut world);
        spawn_test_door(&mut world, Vec3::new(0.0, 0.0, -100.0));
        spawn_static_collider(&mut world, Vec3::new(0.0, 0.0, -50.0), None);
        byroredux_physics::physics_sync_system(&world, 0.0);

        assert_eq!(select_interaction_target(&world), None);
    }

    #[test]
    fn physics_source_form_identifies_the_doors_own_collider() {
        let mut world = physics_fixture();
        spawn_camera(&mut world);
        let door = spawn_test_door(&mut world, Vec3::new(0.0, 0.0, -100.0));
        let form_id = world.resource_mut::<FormIdPool>().intern(FormIdPair {
            plugin: PluginId::from_filename("Skyrim.esm"),
            local: LocalFormId(0x1234),
        });
        world.insert(door, FormIdComponent(form_id));
        spawn_static_collider(&mut world, Vec3::new(0.0, 0.0, -80.0), Some(form_id));
        byroredux_physics::physics_sync_system(&world, 0.0);

        assert_eq!(select_interaction_target(&world).unwrap().entity, door);
    }

    /// #3059 — `select_interaction_target` must still find the same target
    /// when `InteractionCandidateScratch` is registered (the live-engine
    /// path via `boot/schedule/`) as when it isn't (every other test in this
    /// module, via `input_fixture`/`physics_fixture`) — the scratch is a
    /// reuse optimisation, not a behaviour change.
    #[test]
    fn selection_is_unaffected_by_the_candidate_scratch_resource() {
        let mut world = physics_fixture();
        world.insert_resource(InteractionCandidateScratch::default());
        spawn_camera(&mut world);
        let door = spawn_test_door(&mut world, Vec3::new(0.0, 0.0, -100.0));
        byroredux_physics::physics_sync_system(&world, 0.0);

        assert_eq!(select_interaction_target(&world).unwrap().entity, door);
    }

    /// #3059 — the whole point of moving the map in and out of
    /// `InteractionCandidateScratch` via `mem::take`/restore is that its
    /// allocated capacity survives across frames instead of being
    /// reallocated from empty every call. Two candidates in, drop one,
    /// call again: capacity must not have reset to whatever a fresh
    /// `FxHashMap::default()` would start at.
    #[test]
    fn candidate_scratch_capacity_survives_across_calls() {
        let mut world = physics_fixture();
        world.insert_resource(InteractionCandidateScratch::default());
        spawn_camera(&mut world);
        let door_a = spawn_test_door(&mut world, Vec3::new(0.0, 0.0, -100.0));
        let door_b = spawn_test_door(&mut world, Vec3::new(50.0, 0.0, -100.0));
        byroredux_physics::physics_sync_system(&world, 0.0);

        select_interaction_target(&world);
        let capacity_after_first = world
            .resource::<InteractionCandidateScratch>()
            .candidates
            .capacity();
        let (rows_ptr, targets_ptr) = {
            let scratch = world.resource::<InteractionCandidateScratch>();
            assert!(!scratch.rows.is_empty());
            assert!(!scratch.targets.is_empty());
            (scratch.rows.as_ptr(), scratch.targets.as_ptr())
        };
        assert!(
            capacity_after_first >= 2,
            "scratch must hold at least the two candidates just collected, \
             got capacity {capacity_after_first}"
        );

        // Despawn one candidate and call again — capacity must not shrink
        // back to a fresh-allocation baseline; `clear()` (used by
        // `collect_candidates`) never releases capacity, unlike
        // rebuilding a new map from scratch every call would.
        world.despawn(door_b);
        select_interaction_target(&world);
        let capacity_after_second = world
            .resource::<InteractionCandidateScratch>()
            .candidates
            .capacity();
        {
            let scratch = world.resource::<InteractionCandidateScratch>();
            assert_eq!(scratch.rows.as_ptr(), rows_ptr);
            assert_eq!(scratch.targets.as_ptr(), targets_ptr);
        }
        assert!(
            capacity_after_second >= capacity_after_first,
            "reused scratch capacity must not shrink between calls: \
             {capacity_after_first} -> {capacity_after_second}"
        );
        let _ = door_a;
    }

    #[test]
    fn selection_snapshot_preserves_bound_and_transform_fallback_priority() {
        let mut world = World::new();
        let entity = world.spawn();
        let mut rows = vec![InteractionCandidate {
            entity, kind: InteractionKind::Door, bound: None,
            blocked: false, required_key: None,
        }];
        snapshot_interaction_candidates(&world, &mut rows);
        assert!(rows[0].bound.is_none());
        world.insert(entity, Transform::from_translation(Vec3::new(10.0, 0.0, 0.0)));
        snapshot_interaction_candidates(&world, &mut rows);
        assert_eq!(rows[0].bound.unwrap().center.x, 10.0);
        world.insert(entity, GlobalTransform::new(Vec3::new(20.0, 0.0, 0.0), Quat::IDENTITY, 1.0));
        rows[0].bound = None;
        snapshot_interaction_candidates(&world, &mut rows);
        assert_eq!(rows[0].bound.unwrap().center.x, 20.0);
        world.insert(entity, WorldBound::new(Vec3::new(30.0, 0.0, 0.0), 10.0));
        rows[0].bound = None;
        snapshot_interaction_candidates(&world, &mut rows);
        assert_eq!(rows[0].bound.unwrap().center.x, 30.0);
        world.insert(entity, WorldBound::new(Vec3::ZERO, 0.0));
        rows[0].bound = None;
        snapshot_interaction_candidates(&world, &mut rows);
        assert_eq!(rows[0].bound.unwrap().center.x, 20.0);
    }

    /// #3698 (ECS-P2-02) — `collect_candidates` must take the scratch map
    /// OUT of `InteractionCandidateScratch` before `populate_candidates`
    /// acquires any component read guards, not populate it in place while
    /// the write guard is still open. Establishes the canonical reverse
    /// edge (`DoorTeleport` read, then `InteractionCandidateScratch`
    /// write) before driving `select_interaction_target` — pre-fix, the
    /// nested read inside the write guard would close this cycle and
    /// panic under the live detector.
    #[test]
    fn collect_candidates_does_not_close_scratch_component_lock_cycle() {
        if std::env::var_os("BYRO_LOCK_ORDER_CHECK").as_deref() != Some(std::ffi::OsStr::new("1")) {
            return;
        }

        let mut world = physics_fixture();
        world.insert_resource(InteractionCandidateScratch::default());
        spawn_camera(&mut world);
        spawn_test_door(&mut world, Vec3::new(0.0, 0.0, -100.0));
        byroredux_physics::physics_sync_system(&world, 0.0);

        // DoorTeleport(read) -> InteractionCandidateScratch(write): the
        // canonical order.
        {
            let _door = world.query::<DoorTeleport>().unwrap();
            let _scratch = world.resource_mut::<InteractionCandidateScratch>();
        }

        select_interaction_target(&world);
    }

    #[test]
    fn door_prompts_and_motion_share_the_lock_order() {
        use crate::components::{Door, DoorMotion};
        use byroredux_scripting::TwoStateActivator;

        let mut world = input_fixture();
        let door = world.spawn();
        world.insert(door, TwoStateActivator { is_open: true, ..Default::default() });
        world.insert(door, Door {
            base_form_id: 0x100,
            motion: DoorMotion::Sequence { open: 0, close: 1 },
            data: Default::default(),
            flags: Default::default(),
            default_open: true,
            remaining: 0.0,
            posed: Some(true),
        });
        let lever = world.spawn();
        world.insert(lever, TwoStateActivator::default());

        // The prompt and the motion tick used to acquire the same storages in opposite orders.
        let mut candidates = FxHashMap::default();
        populate_candidates(&world, &mut candidates);
        crate::systems::door::door_motion_system(&world, 0.0);
        assert_eq!(candidates.get(&door), Some(&InteractionKind::CloseDoor));
        assert_eq!(candidates.get(&lever), Some(&InteractionKind::Activate));
    }

    fn physics_fixture() -> World {
        let mut world = input_fixture();
        world.insert_resource(FormIdPool::new());
        world.insert_resource(byroredux_physics::PhysicsWorld::new());
        world.register::<byroredux_physics::RapierHandles>();
        world
    }

    fn spawn_camera(world: &mut World) -> EntityId {
        let camera = world.spawn();
        world.insert(camera, Transform::IDENTITY);
        world.insert_resource(ActiveCamera(camera));
        world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(
            camera,
        ));
        camera
    }

    fn prepare_test_ragdoll(world: &mut World, actor: EntityId, bone: EntityId) {
        use crate::ragdoll::{RagdollActive, RagdollTemplate, RagdollTemplateBody};
        world.register::<crate::components::AnimationTarget>();
        world.register::<RagdollTemplate>();
        world.register::<RagdollActive>();
        world.register::<byroredux_physics::Ragdoll>();
        world.insert(
            actor,
            crate::components::AnimationTarget {
                skeleton_root: bone,
                consumed_idle_serial: 0,
            },
        );
        world.insert(
            bone,
            RagdollTemplate {
                bodies: vec![RagdollTemplateBody {
                    inertia: None,
                    bone,
                    local_translation: Vec3::ZERO,
                    local_rotation: Quat::IDENTITY,
                    shape: CollisionShape::Ball { radius: 5.0 },
                    mass: 1.0,
                    linear_damping: 0.0,
                    angular_damping: 0.0,
                    friction: 0.5,
                    restitution: 0.0,
                    pose_bone_id: None,
                }],
                constraints: vec![],
            },
        );
    }

    fn spawn_static_collider(
        world: &mut World,
        center: Vec3,
        source_form: Option<byroredux_core::form_id::FormId>,
    ) -> EntityId {
        let entity = world.spawn();
        world.insert(entity, Transform::new(center, Quat::IDENTITY, 1.0));
        world.insert(entity, GlobalTransform::new(center, Quat::IDENTITY, 1.0));
        world.insert(
            entity,
            CollisionShape::Cuboid {
                half_extents: Vec3::splat(5.0),
            },
        );
        world.insert(entity, RigidBodyData::static_body());
        if let Some(form_id) = source_form {
            world.insert(entity, PhysicsSourceForm(form_id));
        }
        entity
    }

    fn spawn_test_door(world: &mut World, center: Vec3) -> EntityId {
        let entity = world.spawn();
        world.insert(entity, Transform::new(center, Quat::IDENTITY, 1.0));
        world.insert(entity, WorldBound::new(center, 10.0));
        world.insert(
            entity,
            DoorTeleport {
                destination_form_id: 0x1234,
                position_zup: [0.0; 3],
                rotation_zup: [0.0; 3],
            },
        );
        entity
    }

    /// #5868 — a player-sourced `ActivateEvent` on an unlocked, unblocked load
    /// door asks for its transition; an NPC's, or a locked door's, does not.
    #[test]
    fn scripted_player_activation_targets_unlocked_load_doors_only() {
        let mut world = World::new();
        world.register::<byroredux_scripting::ActivateEvent>();
        world.register::<DoorTeleport>();
        world.register::<Locked>();
        let player = world.spawn();
        world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(player));
        let npc = world.spawn();
        let door = |world: &mut World, activator| {
            let door = world.spawn();
            world.insert(
                door,
                DoorTeleport { destination_form_id: 0x1234, position_zup: [0.0; 3], rotation_zup: [0.0; 3] },
            );
            world.insert(door, byroredux_scripting::ActivateEvent { activator });
            door
        };
        let open = door(&mut world, player);
        let by_npc = door(&mut world, npc);
        let locked = door(&mut world, player);
        world.insert(locked, Locked { lock_level: 1, key_form_id: None });
        assert_eq!(door_activation_targets(&world), vec![open]);
        let _ = by_npc;
    }

    /// #5865 — an activation that will be refused must not spend the key:
    /// `commit == false` answers "would the carried key open it" and leaves the
    /// lock (and its saved ledger) alone.
    #[test]
    fn a_refused_activation_leaves_the_lock_alone() {
        use byroredux_core::ecs::components::{Inventory, ItemStack};
        const KEY: u32 = 0x77;
        let mut world = World::new();
        world.register::<Locked>();
        world.register::<Inventory>();
        world.insert_resource(crate::notifications::PlayerNotifications::default());
        let player = world.spawn();
        world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(player));
        world.insert(player, Inventory { items: vec![ItemStack::new(KEY, 1)] });
        let door = world.spawn();
        world.insert(door, Locked { lock_level: 1, key_form_id: Some(KEY) });

        assert!(unlock_with_carried_key(&world, door, false), "the key would open it");
        assert!(world.get::<Locked>(door).is_some(), "…but nothing was spent");
        assert!(crate::notifications::drain(&world).is_empty());

        assert!(unlock_with_carried_key(&world, door, true));
        assert!(world.get::<Locked>(door).is_none());
        assert_eq!(crate::notifications::drain(&world), vec!["Unlocked with key".to_owned()]);
    }

    /// M43 — with a `LOCK` root and a pick in the inventory, a keyless lock at a pickable level opens (and
    /// raises `LOCK`); a refused check spends nothing, and a lock above Master stays shut.
    #[test]
    fn a_held_pick_opens_a_pickable_lock_and_raises_the_lockpick_event() {
        use byroredux_core::ecs::components::{Inventory, ItemStack};
        use byroredux_plugin::esm::records::{SmNodeKind, SmNodeRecord};
        const PIN: u32 = 0xA;
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<Locked>();
        world.register::<Inventory>();
        world.insert_resource(crate::notifications::PlayerNotifications::default());
        let player = world.spawn();
        world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(player));
        world.insert(player, Inventory { items: vec![ItemStack::new(PIN, 3)] });
        world.insert_resource(crate::lockpick::LockpickItem(Some(PIN)));
        let records = std::collections::HashMap::from([(
            0x10,
            SmNodeRecord { form_id: 0x10, kind: SmNodeKind::Event, event_mnemonic: Some(crate::lockpick::LOCK), ..Default::default() },
        )]);
        byroredux_scripting::story_manager::install_story_manager(&mut world, &records);
        let door = world.spawn();
        world.insert(door, Locked { lock_level: 75, key_form_id: None });
        let barred = world.spawn();
        world.insert(barred, Locked { lock_level: 251, key_form_id: None });

        assert!(!activation_is_blocked(&world, door), "a pickable lock is a target");
        assert!(activation_is_blocked(&world, barred), "Barred cannot be picked");
        assert!(unlock_with_carried_key(&world, door, false));
        assert!(world.get::<Locked>(door).is_some(), "a check spends nothing");
        assert!(!unlock_with_carried_key(&world, barred, true));

        assert!(unlock_with_carried_key(&world, door, true));
        assert!(world.get::<Locked>(door).is_none());
        assert_eq!(crate::notifications::drain(&world), vec!["Picked the lock".to_owned()]);
        let event = world.get::<byroredux_scripting::story_manager::StoryEvent>(player).map(|e| *e).expect("LOCK raised");
        assert_eq!(event.mnemonic, crate::lockpick::LOCK);
        assert_eq!(event.reference_2, Some(door), "the lock rides in R2");
        assert_eq!(world.get::<Inventory>(player).unwrap().count_of(PIN), 3, "the pick is not used up");
    }

    /// M43 — a locked terminal in a game with the `HACK` event is hacked without any item: it unlocks, the
    /// player is told, and `HACK` carries the terminal in `R1` with success in `V1`. A barred terminal stays
    /// shut, and a door (not a terminal) still needs a pick.
    #[test]
    fn a_locked_terminal_is_hacked_and_raises_the_hack_event() {
        use byroredux_core::ecs::components::Inventory;
        use byroredux_plugin::esm::records::{SmNodeKind, SmNodeRecord};
        const TERMINAL_BASE: u32 = 0x4D2;
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<Locked>();
        world.register::<Inventory>();
        world.insert_resource(crate::notifications::PlayerNotifications::default());
        let player = world.spawn();
        world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(player));
        world.insert(player, Inventory { items: Vec::new() });
        world.insert_resource(crate::lockpick::LockpickItem(None));
        world.insert_resource(crate::lockpick::TerminalBases::default());
        let mut index = byroredux_plugin::esm::records::EsmIndex::default();
        index.terminals.insert(TERMINAL_BASE, Default::default());
        crate::lockpick::install_terminal_bases(&mut world, &index);
        let records = std::collections::HashMap::from([(
            0x10,
            SmNodeRecord { form_id: 0x10, kind: SmNodeKind::Event, event_mnemonic: Some(crate::lockpick::HACK), ..Default::default() },
        )]);
        byroredux_scripting::story_manager::install_story_manager(&mut world, &records);
        let terminal = world.spawn();
        world.insert(terminal, Locked { lock_level: 50, key_form_id: None });
        world.insert(terminal, byroredux_scripting::SceneAliasCandidate { base_form_id: TERMINAL_BASE, ..Default::default() });
        let barred = world.spawn();
        world.insert(barred, Locked { lock_level: 253, key_form_id: None });
        world.insert(barred, byroredux_scripting::SceneAliasCandidate { base_form_id: TERMINAL_BASE, ..Default::default() });
        let door = world.spawn();
        world.insert(door, Locked { lock_level: 50, key_form_id: None });

        assert!(!activation_is_blocked(&world, terminal), "a hackable terminal is a target");
        assert!(activation_is_blocked(&world, barred), "level 253 cannot be hacked");
        assert!(activation_is_blocked(&world, door), "a door with no pick stays shut");
        assert!(unlock_with_carried_key(&world, terminal, true));
        assert!(world.get::<Locked>(terminal).is_none());
        assert_eq!(crate::notifications::drain(&world), vec!["Hacked the terminal".to_owned()]);
        let event = world.get::<byroredux_scripting::story_manager::StoryEvent>(player).map(|e| *e).expect("HACK raised");
        assert_eq!((event.mnemonic, event.reference_1), (crate::lockpick::HACK, terminal));
        assert_eq!(event.scripted.map(|s| s.values[0]), Some(1), "abSucceeded");
    }
}
