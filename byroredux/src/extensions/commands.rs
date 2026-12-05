//! Guest entry and command write-back.
//!
//! `enter_guest` is the one prologue that loads a guest's snapshots;
//! `apply_delivery_result` is the one epilogue that resolves a returned
//! command batch against engine state. The `Resolved*` types between them
//! exist so resolution happens while ECS guards are held and application
//! happens after they are dropped.

use super::*;

impl ExtensionHost {
    /// Drain the world-command queues, grouped by callback in delivery order.
    fn take_world_deliveries(&mut self) -> Vec<WorldDelivery> {
        let mut deliveries = BTreeMap::new();
        for entry in std::mem::take(&mut self.pending_actor_value_writes) {
            world_delivery(&mut deliveries, entry.origin)
                .actor_values
                .push(entry.command);
        }
        for entry in std::mem::take(&mut self.pending_package_evaluations) {
            world_delivery(&mut deliveries, entry.origin)
                .packages
                .push(entry.command);
        }
        for entry in std::mem::take(&mut self.pending_animation_commands) {
            world_delivery(&mut deliveries, entry.origin)
                .animations
                .push(entry.command);
        }
        for entry in std::mem::take(&mut self.pending_reputation_writes) {
            world_delivery(&mut deliveries, entry.origin)
                .reputation
                .push(entry.command);
        }
        deliveries.into_values().collect()
    }

    fn resolve_actor_value_writes(
        &self,
        commands: &[ActorValueCommand],
    ) -> Result<Vec<ResolvedActorValueWrite>, String> {
        commands
            .iter()
            .map(|command| {
                let entity = self.handles.resolve(command.entity()).ok_or_else(|| {
                    format!(
                        "actor-value command targeted stale entity {:?}",
                        command.entity()
                    )
                })?;
                Ok(ResolvedActorValueWrite {
                    entity,
                    actor_value: command.actor_value(),
                    operation: command.operation(),
                    value: command.value(),
                })
            })
            .collect()
    }

    fn resolve_package_evaluations(
        &self,
        commands: &[EvaluatePackageCommand],
    ) -> Result<Vec<EntityId>, String> {
        commands
            .iter()
            .map(|command| {
                self.handles.resolve(command.entity()).ok_or_else(|| {
                    format!(
                        "package reevaluation targeted stale entity {:?}",
                        command.entity()
                    )
                })
            })
            .collect()
    }

    fn resolve_animation_commands(
        &self,
        commands: &[PlayIdleCommand],
    ) -> Result<Vec<ResolvedPlayIdle>, String> {
        commands
            .iter()
            .map(|command| {
                let entity = self.handles.resolve(command.entity()).ok_or_else(|| {
                    format!(
                        "animation command targeted stale entity {:?}",
                        command.entity()
                    )
                })?;
                Ok(ResolvedPlayIdle {
                    entity,
                    idle: command.idle(),
                })
            })
            .collect()
    }

    fn resolve_reputation_writes(
        &self,
        commands: &[ReputationCommand],
    ) -> Result<Vec<ResolvedReputationWrite>, String> {
        commands
            .iter()
            .map(|command| {
                let entity = self.handles.resolve(command.entity()).ok_or_else(|| {
                    format!(
                        "reputation command targeted stale entity {:?}",
                        command.entity()
                    )
                })?;
                Ok(ResolvedReputationWrite {
                    entity,
                    reputation: command.reputation(),
                    operation: command.operation(),
                    points: command.points(),
                })
            })
            .collect()
    }
}

/// One callback's deferred world commands: the unit that applies or fails.
struct WorldDelivery {
    origin: Arc<DeliveryOrigin>,
    actor_values: Vec<ActorValueCommand>,
    packages: Vec<EvaluatePackageCommand>,
    animations: Vec<PlayIdleCommand>,
    reputation: Vec<ReputationCommand>,
}

fn world_delivery(
    deliveries: &mut BTreeMap<u64, WorldDelivery>,
    origin: Arc<DeliveryOrigin>,
) -> &mut WorldDelivery {
    deliveries
        .entry(origin.delivery)
        .or_insert_with(|| WorldDelivery {
            origin,
            actor_values: Vec::new(),
            packages: Vec::new(),
            animations: Vec::new(),
            reputation: Vec::new(),
        })
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ResolvedActorValueWrite {
    entity: EntityId,
    actor_value: FormRef,
    operation: ActorValueOperation,
    value: f32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ResolvedPlayIdle {
    entity: EntityId,
    idle: FormRef,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ResolvedReputationWrite {
    entity: EntityId,
    reputation: FormRef,
    operation: ReputationOperation,
    points: u16,
}

/// The callback that queued a deferred command. Its world commands apply or
/// fail together, and a failure is reported against its component (#7634).
#[derive(Debug)]
pub(super) struct DeliveryOrigin {
    pub(super) delivery: u64,
    pub(super) extension: ExtensionId,
    pub(super) component: ComponentId,
    pub(super) principal: PrincipalId,
}

/// A deferred command and the callback that queued it. Every queue limit is
/// counted per package (#7633): a host-wide count let one package's traffic
/// (or a legacy script's `SendModEvent`) reject another package's batch.
#[derive(Clone, Debug)]
pub(super) struct Queued<C> {
    pub(super) origin: Arc<DeliveryOrigin>,
    pub(super) command: C,
}

/// Whether `principal` may add `adding` more commands to `queue`.
fn check_queue_room<C>(
    queue: &[Queued<C>],
    principal: &PrincipalId,
    adding: usize,
    limit: usize,
    what: &str,
) -> Result<(), String> {
    let queued = queue
        .iter()
        .filter(|entry| &entry.origin.principal == principal)
        .count();
    if queued.saturating_add(adding) > limit {
        return Err(format!(
            "pending {what} limit of {limit} per package exceeded"
        ));
    }
    Ok(())
}

/// Whether `sender` may add `adding` to the pending custom events, by both
/// count and payload bytes.
pub(super) fn check_custom_event_room(
    queue: &[CustomEvent],
    sender: &PrincipalId,
    adding: &[CustomEvent],
) -> Result<(), String> {
    let (count, bytes) = queue
        .iter()
        .filter(|event| &event.sender == sender)
        .chain(adding)
        .fold((0usize, 0usize), |(count, bytes), event| {
            (count + 1, bytes.saturating_add(event.payload.len()))
        });
    if count > MAX_PENDING_CUSTOM_EVENTS {
        return Err(format!(
            "pending custom event limit of {MAX_PENDING_CUSTOM_EVENTS} per package exceeded"
        ));
    }
    if bytes > MAX_PENDING_CUSTOM_EVENT_BYTES {
        return Err(format!(
            "pending custom event payload limit of {MAX_PENDING_CUSTOM_EVENT_BYTES} bytes per package exceeded"
        ));
    }
    Ok(())
}

/// #7745 — a save holds the live rows and the retained rows together, under one cap over every package. A batch that
/// adds a row past it would be accepted and then fail every later save, so it is refused here. A batch that adds no row
/// is never refused.
pub(super) fn check_saved_row_room(live_before: usize, live_after: usize, retained: usize) -> Result<(), String> {
    if live_after > live_before && live_after.saturating_add(retained) > MAX_PERSISTED_EXTENSION_ROWS {
        return Err(format!(
            "saved extension-row limit of {MAX_PERSISTED_EXTENSION_ROWS} over all packages exceeded"
        ));
    }
    Ok(())
}

/// Why a returned command batch did not commit.
enum BatchRejection {
    /// No room: the package's own queue is full, or the saved rows of every
    /// package together are at their cap. The batch is dropped and reported,
    /// and the component stays active: a later delivery can succeed.
    QueueFull(String),
    /// The batch itself is wrong. The component is quarantined.
    Invalid(String),
}

pub(super) struct DeliveryCommitContext<'a> {
    pub(super) state: &'a mut ExtensionComponentStore,
    /// Rows the next save holds beside `state`'s, so both budgets count them (#7745).
    pub(super) retained_rows: &'a [PersistedComponentRow],
    pub(super) principal_storage: &'a mut PrincipalStorageStore,
    pub(super) legacy_containers: &'a mut BTreeMap<PrincipalId, LegacyContainerRegistry>,
    pub(super) pending_custom_events: &'a mut Vec<CustomEvent>,
    pub(super) pending_setting_writes:
        &'a mut Vec<Queued<byroredux_sdk::settings::SettingWriteCommand>>,
    pub(super) pending_actor_value_writes: &'a mut Vec<Queued<ActorValueCommand>>,
    pub(super) pending_package_evaluations: &'a mut Vec<Queued<EvaluatePackageCommand>>,
    pub(super) pending_animation_commands: &'a mut Vec<Queued<PlayIdleCommand>>,
    pub(super) pending_reputation_writes: &'a mut Vec<Queued<ReputationCommand>>,
    pub(super) next_delivery: &'a mut u64,
    pub(super) diagnostics: &'a mut Vec<ExtensionDiagnostic>,
    pub(super) stats: &'a mut ExtensionDispatchStats,
}

/// Load a guest's persisted snapshots into its instance and return its
/// principal — the prologue every sandboxed-guest entry point shares (#3863).
///
/// Ten dispatch paths repeated these five statements verbatim: clone the
/// principal id, read the principal-storage values, push them into the
/// instance, read the legacy-container registry, push that in too. The commit
/// half was already factored (`DeliveryCommitContext` /
/// [`apply_delivery_result`]); the entry half never was.
///
/// A free function taking the two stores by reference, not a `&mut self`
/// method: every call site is already holding a `&mut HostedComponent` out of
/// `self.components`, so a method would present a second whole-`self` borrow
/// and conflict. Narrow parameters keep the borrows disjoint.
pub(super) fn enter_guest(
    hosted: &mut HostedComponent,
    principal_storage: &PrincipalStorageStore,
    legacy_containers: &BTreeMap<PrincipalId, LegacyContainerRegistry>,
) -> PrincipalId {
    let principal = hosted.instance.principal().id().clone();
    hosted.instance.set_principal_storage_snapshot(
        principal_storage
            .values(&principal)
            .cloned()
            .unwrap_or_default(),
    );
    hosted.instance.set_legacy_container_snapshot(
        legacy_containers
            .get(&principal)
            .cloned()
            .unwrap_or_default(),
    );
    principal
}

/// Move a guest's buffered log entries into the host's diagnostics, tagged
/// with the component that wrote them — the block every delivery path ran
/// right after the guest returned (#5592).
pub(super) fn drain_logs(diagnostics: &mut Vec<ExtensionDiagnostic>, hosted: &mut HostedComponent) {
    diagnostics.extend(
        hosted
            .instance
            .take_logs()
            .into_iter()
            .map(|entry| ExtensionDiagnostic::Log {
                extension: hosted.extension.clone(),
                component: hosted.component.clone(),
                entry,
            }),
    );
}

pub(super) fn apply_delivery_result(
    hosted: &mut HostedComponent,
    result: Result<Vec<HostCommand>, SandboxError>,
    phase: LifecyclePhase,
    principal: &PrincipalId,
    context: DeliveryCommitContext<'_>,
) {
    let DeliveryCommitContext {
        state,
        retained_rows,
        principal_storage,
        legacy_containers,
        pending_custom_events,
        pending_setting_writes,
        pending_actor_value_writes,
        pending_package_evaluations,
        pending_animation_commands,
        pending_reputation_writes,
        next_delivery,
        diagnostics,
        stats,
    } = context;
    let commands = match result {
        Ok(commands) => commands,
        Err(error) => {
            diagnostics.push(ExtensionDiagnostic::Fault {
                extension: hosted.extension.clone(),
                component: hosted.component.clone(),
                message: error.to_string(),
            });
            stats.faults += 1;
            return;
        }
    };
    let command_count = commands.len();
    let mut component_commands = Vec::new();
    let mut storage_commands = Vec::new();
    let mut published_events = Vec::new();
    let mut legacy_event_subscriptions = Vec::new();
    let mut setting_writes = Vec::new();
    let mut actor_value_writes = Vec::new();
    let mut package_evaluations = Vec::new();
    let mut animation_commands = Vec::new();
    let mut reputation_writes = Vec::new();
    for command in commands {
        match command {
            HostCommand::ActorValue(command) => actor_value_writes.push(command),
            HostCommand::Component(command) => component_commands.push(command),
            HostCommand::EvaluatePackage(command) => package_evaluations.push(command),
            HostCommand::LegacyModEventSubscription(command) => {
                legacy_event_subscriptions.push(command)
            }
            HostCommand::PlayIdle(command) => animation_commands.push(command),
            HostCommand::Reputation(command) => reputation_writes.push(command),
            HostCommand::PrincipalStorage(command) => storage_commands.push(command),
            HostCommand::PublishEvent(command) => published_events.push(command),
            HostCommand::Setting(command) => setting_writes.push(command),
        }
    }
    let mut staged_state = state.clone();
    let mut staged_storage = principal_storage.clone();
    let staged_legacy_containers = hosted.instance.legacy_container_snapshot().clone();
    let mut staged_custom_subscriptions = hosted.custom_subscriptions.clone();
    let staged_subscriptions = staged_legacy_containers
        .validate()
        .map_err(|error| error.to_string())
        .and_then(|()| {
            legacy_event_subscriptions.iter().try_for_each(|command| {
                if !command.is_valid() {
                    return Err("legacy mod-event subscription command is invalid".to_owned());
                }
                match command {
                    LegacyModEventSubscriptionCommand::Subscribe { event, .. } => {
                        staged_custom_subscriptions.insert(event.clone());
                    }
                    LegacyModEventSubscriptionCommand::Unsubscribe { event } => {
                        staged_custom_subscriptions.remove(event);
                    }
                    LegacyModEventSubscriptionCommand::UnsubscribeAll => {
                        staged_custom_subscriptions
                            .retain(|event| !is_legacy_skse_mod_event_id(event));
                    }
                }
                Ok(())
            })
        });
    let staged_events = published_events
        .into_iter()
        .map(|command| {
            if !custom_event_publishable_by(&command.event, principal) {
                return Err(format!(
                    "principal {principal} may not publish custom event {}",
                    command.event
                ));
            }
            let event = CustomEvent {
                event: command.event,
                sender: principal.clone(),
                payload: command.payload,
            };
            event
                .is_valid()
                .then_some(event)
                .ok_or_else(|| "custom event payload is invalid or exceeds its bound".to_owned())
        })
        .collect::<Result<Vec<_>, _>>();
    let validated = staged_subscriptions
        .and(staged_events)
        .and_then(|staged_events| {
            let owned_setting_prefix = format!("ext.{principal}.");
            if setting_writes
                .iter()
                .any(|command| !command.key.starts_with(&owned_setting_prefix))
            {
                return Err("setting write escaped its principal namespace".to_owned());
            }
            let retained = retained_rows.iter().filter(|row| row.principal == *principal).count();
            staged_state
                .apply_batch_beside(principal, &component_commands, retained)
                .map_err(|error| error.to_string())?;
            if !storage_commands.is_empty() {
                staged_storage
                    .apply_batch(principal, &storage_commands)
                    .map_err(|error| error.to_string())?;
            }
            Ok(staged_events)
        });
    // Validity first, room second: a batch that is wrong is a fault whether
    // or not it would also have fitted.
    let apply_result = validated
        .map_err(BatchRejection::Invalid)
        .and_then(|staged_events| {
            check_saved_row_room(state.row_count(), staged_state.row_count(), retained_rows.len())
            .and_then(|()| {
                check_queue_room(
                    pending_setting_writes,
                    principal,
                    setting_writes.len(),
                    MAX_PENDING_SETTING_WRITES,
                    "setting write",
                )
            })
            .and_then(|()| {
                check_queue_room(
                    pending_actor_value_writes,
                    principal,
                    actor_value_writes.len(),
                    MAX_PENDING_ACTOR_VALUE_WRITES,
                    "actor-value write",
                )
            })
            .and_then(|()| {
                check_queue_room(
                    pending_package_evaluations,
                    principal,
                    package_evaluations.len(),
                    MAX_PENDING_PACKAGE_EVALUATIONS,
                    "package reevaluation",
                )
            })
            .and_then(|()| {
                check_queue_room(
                    pending_animation_commands,
                    principal,
                    animation_commands.len(),
                    MAX_PENDING_ANIMATION_COMMANDS,
                    "animation command",
                )
            })
            .and_then(|()| {
                check_queue_room(
                    pending_reputation_writes,
                    principal,
                    reputation_writes.len(),
                    MAX_PENDING_REPUTATION_WRITES,
                    "reputation write",
                )
            })
            .and_then(|()| {
                check_custom_event_room(pending_custom_events, principal, &staged_events)
            })
            .map_err(BatchRejection::QueueFull)?;
            Ok(staged_events)
        });
    match apply_result {
        Err(rejection) => {
            let message = match rejection {
                BatchRejection::QueueFull(error) => {
                    format!("deferred command batch dropped: {error}")
                }
                BatchRejection::Invalid(error) => {
                    let message = format!("deferred command batch rejected: {error}");
                    hosted
                        .instance
                        .reject_deferred_commands(phase, message.clone());
                    message
                }
            };
            diagnostics.push(ExtensionDiagnostic::Fault {
                extension: hosted.extension.clone(),
                component: hosted.component.clone(),
                message,
            });
            stats.faults += 1;
        }
        Ok(staged_events) => {
            *state = staged_state;
            *principal_storage = staged_storage;
            legacy_containers.insert(principal.clone(), staged_legacy_containers);
            hosted.custom_subscriptions = staged_custom_subscriptions;
            hosted
                .instance
                .apply_legacy_mod_event_subscription_commands(&legacy_event_subscriptions);
            pending_custom_events.extend(staged_events);
            let origin = Arc::new(DeliveryOrigin {
                delivery: *next_delivery,
                extension: hosted.extension.clone(),
                component: hosted.component.clone(),
                principal: principal.clone(),
            });
            *next_delivery += 1;
            enqueue(pending_setting_writes, &origin, setting_writes);
            enqueue(pending_actor_value_writes, &origin, actor_value_writes);
            enqueue(pending_package_evaluations, &origin, package_evaluations);
            enqueue(pending_animation_commands, &origin, animation_commands);
            enqueue(pending_reputation_writes, &origin, reputation_writes);
            stats.commands_applied += command_count;
        }
    }
}

fn enqueue<C>(queue: &mut Vec<Queued<C>>, origin: &Arc<DeliveryOrigin>, commands: Vec<C>) {
    queue.extend(commands.into_iter().map(|command| Queued {
        origin: Arc::clone(origin),
        command,
    }));
}

pub(crate) fn animation_event(
    event: byroredux_scripting::CinematicAnimationEvent,
) -> AnimationEvent {
    match event {
        byroredux_scripting::CinematicAnimationEvent::PlayImod => AnimationEvent::PlayImod,
        byroredux_scripting::CinematicAnimationEvent::IdleFurnitureExit => {
            AnimationEvent::IdleFurnitureExit
        }
        byroredux_scripting::CinematicAnimationEvent::ExitCartEnd => AnimationEvent::ExitCartEnd,
    }
}

fn stage_actor_values(
    world: &World,
    commands: &[ResolvedActorValueWrite],
) -> Result<BTreeMap<EntityId, ActorValues>, String> {
    if commands.is_empty() {
        return Ok(BTreeMap::new());
    }
    // #3819 — `ActorValues` before `GlobalFormIdResolver`, not the
    // reverse. This was the one site acquiring the pair in
    // `GlobalFormIdResolver → ActorValues` order while
    // `capture_entity_projections` (above) acquires
    // `ActorValues → GlobalFormIdResolver`, closing a cross-thread
    // ABBA cycle the `BYRO_LOCK_ORDER_CHECK=1` graph correctly
    // flagged. Both guards drop when this stage returns, so neither
    // overlaps the `query_mut::<ActorValues>()` write in
    // `commit_actor_values`.
    // #5239/#5412 — `SetBase` on the player's `PlayerOnly` pools
    // routes into the set_override layer (GECK SetActorValue: the
    // player's base health is never modified); a plain base write
    // there is reverted by `player_derived_stats_system` one frame
    // later. Read BEFORE the
    // `values` query, keeping the canonical `CharacterRuleset` →
    // `ActorValues` order (#3441) the #3819 note below documents.
    let player = crate::systems::PlayerEntity::get(world);
    let ruleset = world.try_resource::<byroredux_core::character::CharacterRuleset>();
    let values = world
        .query::<ActorValues>()
        .ok_or_else(|| "ActorValues storage is unavailable".to_owned())?;
    let resolver = world
        .try_resource::<crate::cell_loader::load_order::GlobalFormIdResolver>()
        .ok_or_else(|| "active form resolver is unavailable".to_owned())?;
    let mut staged = BTreeMap::<EntityId, ActorValues>::new();
    for command in commands {
        let actor_value = resolver
            .global_form_id(command.actor_value)
            .ok_or_else(|| "portable actor-value identity is not loaded".to_owned())?;
        let actor_values = if let Some(values) = staged.get_mut(&command.entity) {
            values
        } else {
            let values = values
                .get(command.entity)
                .cloned()
                .ok_or_else(|| "actor-value target no longer carries ActorValues".to_owned())?;
            staged.entry(command.entity).or_insert(values)
        };
        match command.operation {
            ActorValueOperation::SetBase => {
                if player == Some(command.entity)
                    && ruleset
                        .as_ref()
                        .is_some_and(|ruleset| ruleset.is_player_derived_pool(actor_value))
                {
                    // #5412 — the override layer, not permanent_mod:
                    // the magic runtime sums constant spells there, and
                    // an overwrite discarded every active ability bonus
                    // on the pool ("modifiers are left intact", FO4 CK
                    // SetValue).
                    actor_values.set_override(actor_value, command.value);
                } else {
                    actor_values.set_base(actor_value, command.value);
                }
            }
            ActorValueOperation::ModifyPermanent => {
                actor_values.mod_permanent(actor_value, command.value)
            }
            ActorValueOperation::ModifyTemporary => {
                actor_values.mod_temporary(actor_value, command.value)
            }
            ActorValueOperation::Damage => actor_values.apply_damage(actor_value, command.value),
            ActorValueOperation::Restore => actor_values.restore(actor_value, command.value),
        }
        let state = actor_values
            .get(actor_value)
            .expect("actor-value mutation creates the target entry");
        if [
            state.base,
            state.permanent_mod,
            state.temporary_mod,
            state.damage,
            state.current(),
        ]
        .into_iter()
        .any(|value| !value.is_finite())
            || actor_values.get_base(actor_value).is_some_and(|value| {
                [
                    value.base,
                    value.set_override,
                    value.stored,
                    value.permanent_mod,
                    value.temporary_mod,
                    value.damage,
                    value.current(),
                ]
                .into_iter()
                .any(|part| !part.is_finite())
            })
        {
            return Err("actor-value command batch produced a non-finite value".to_owned());
        }
    }
    Ok(staged)
}

fn commit_actor_values(
    world: &World,
    staged: BTreeMap<EntityId, ActorValues>,
) -> Result<(), String> {
    if staged.is_empty() {
        return Ok(());
    }
    let committed: Vec<EntityId> = staged.keys().copied().collect();
    let mut live = world
        .query_mut::<ActorValues>()
        .ok_or_else(|| "ActorValues storage disappeared before commit".to_owned())?;
    for (entity, values) in staged {
        let target = live
            .get_mut(entity)
            .ok_or_else(|| "actor-value target disappeared before commit".to_owned())?;
        *target = values;
    }
    drop(live);
    commit_actor_value_deaths(world, &committed);
    Ok(())
}

/// #4702 — the SDK batch is a Health writer outside `combat_damage_system`,
/// so it owes the same alive→dead transition every other Health writer
/// performs (`combat_damage_system`, `water_damage_system`, player
/// drowning): an actor whose Health current value the batch left at or
/// below zero, and which is not already `Dead`, gets the persisted `Dead`
/// fact now and its structural consequences queued for the Late-stage
/// sink. A `SetBase`/`ModifyPermanent` that lowers the ceiling kills
/// exactly as a `Damage` does — the test is on the composed current value.
pub(crate) fn commit_actor_value_deaths(world: &World, committed: &[EntityId]) {
    use byroredux_core::ecs::components::{ActorVitals, Dead};
    let killed: Vec<EntityId> = {
        let (Some(vitals), Some(values)) =
            (world.query::<ActorVitals>(), world.query::<ActorValues>())
        else {
            return;
        };
        let dead = world.query::<Dead>();
        committed
            .iter()
            .copied()
            .filter(|&entity| {
                dead.as_ref().is_none_or(|dead| dead.get(entity).is_none())
                    && vitals.get(entity).is_some_and(|vitals| {
                        values
                            .get(entity)
                            .is_some_and(|values| values.current(vitals.health) <= 0.0)
                    })
            })
            .collect()
    };
    for entity in killed {
        // M47.2 — an essential actor goes into bleedout instead.
        if byroredux_scripting::spare_from_death(world, entity, None) {
            continue;
        }
        if let Some(mut dead) = world.query_mut::<Dead>() {
            dead.insert(entity, Dead);
        }
        crate::combat::queue_dead_actor_reconciliation(world, entity);
        // #5434 — an SDK actor-value kill is a live death; no killer.
        crate::systems::story_events::raise_kill_story_event(world, entity, None);
    }
}

/// Fails when the request storage is missing, before anything commits.
fn stage_package_evaluations(
    world: &World,
    entities: Vec<EntityId>,
) -> Result<Vec<EntityId>, String> {
    if !entities.is_empty()
        && world
            .query::<byroredux_scripting::EvaluatePackageRequest>()
            .is_none()
    {
        return Err("EvaluatePackageRequest storage is unavailable".to_owned());
    }
    Ok(entities)
}

fn commit_package_evaluations(world: &World, entities: Vec<EntityId>) -> Result<(), String> {
    if entities.is_empty() {
        return Ok(());
    }
    let mut requests = world
        .query_mut::<byroredux_scripting::EvaluatePackageRequest>()
        .ok_or_else(|| "EvaluatePackageRequest storage disappeared before commit".to_owned())?;
    for entity in entities {
        requests.insert(entity, byroredux_scripting::EvaluatePackageRequest);
    }
    Ok(())
}

fn stage_animations(
    world: &World,
    commands: &[ResolvedPlayIdle],
) -> Result<Vec<(EntityId, u32)>, String> {
    if commands.is_empty() {
        return Ok(Vec::new());
    }
    if world
        .query::<byroredux_scripting::ActorCinematicState>()
        .is_none()
    {
        return Err("ActorCinematicState storage is unavailable".to_owned());
    }
    let resolver = world
        .try_resource::<crate::cell_loader::load_order::GlobalFormIdResolver>()
        .ok_or_else(|| "active form resolver is unavailable".to_owned())?;
    commands
        .iter()
        .map(|command| {
            let idle = resolver
                .global_form_id(command.idle)
                .ok_or_else(|| "portable animation IDLE identity is not loaded".to_owned())?;
            Ok((command.entity, idle))
        })
        .collect()
}

fn commit_animations(world: &World, resolved: Vec<(EntityId, u32)>) -> Result<(), String> {
    if resolved.is_empty() {
        return Ok(());
    }
    let mut states = world
        .query_mut::<byroredux_scripting::ActorCinematicState>()
        .ok_or_else(|| "ActorCinematicState storage disappeared before commit".to_owned())?;
    for (entity, idle) in resolved {
        if let Some(state) = states.get_mut(entity) {
            state.request_idle(idle);
        } else {
            let mut state = byroredux_scripting::ActorCinematicState::default();
            state.request_idle(idle);
            states.insert(entity, state);
        }
    }
    Ok(())
}

fn stage_reputation(
    world: &World,
    commands: &[ResolvedReputationWrite],
) -> Result<BTreeMap<EntityId, FactionReputation>, String> {
    if commands.is_empty() {
        return Ok(BTreeMap::new());
    }
    // #3819 — `FactionReputation` before `GlobalFormIdResolver`, not
    // the reverse. Same fix as `stage_actor_values`
    // above: this was the one site acquiring the pair in
    // `GlobalFormIdResolver → FactionReputation` order while
    // `capture_entity_projections` acquires
    // `FactionReputation → GlobalFormIdResolver`, closing a
    // cross-thread ABBA cycle.
    let live = world
        .query::<FactionReputation>()
        .ok_or_else(|| "FactionReputation storage is unavailable".to_owned())?;
    let resolver = world
        .try_resource::<crate::cell_loader::load_order::GlobalFormIdResolver>()
        .ok_or_else(|| "active form resolver is unavailable".to_owned())?;
    let mut staged = BTreeMap::<EntityId, FactionReputation>::new();
    for command in commands {
        let reputation = resolver
            .global_form_id(command.reputation)
            .ok_or_else(|| "portable REPU identity is not loaded".to_owned())?;
        let state = if let Some(state) = staged.get_mut(&command.entity) {
            state
        } else {
            let state = live
                .get(command.entity)
                .cloned()
                .ok_or_else(|| "reputation target no longer carries state".to_owned())?;
            staged.entry(command.entity).or_insert(state)
        };
        match command.operation {
            ReputationOperation::AddFame => state.add_fame(reputation, command.points),
            ReputationOperation::AddInfamy => state.add_infamy(reputation, command.points),
            ReputationOperation::Reset => state.reset(reputation),
        }
    }
    Ok(staged)
}

fn commit_reputation(
    world: &World,
    staged: BTreeMap<EntityId, FactionReputation>,
) -> Result<(), String> {
    if staged.is_empty() {
        return Ok(());
    }
    let mut live = world
        .query_mut::<FactionReputation>()
        .ok_or_else(|| "FactionReputation storage disappeared before commit".to_owned())?;
    for (entity, state) in staged {
        let target = live
            .get_mut(entity)
            .ok_or_else(|| "reputation target disappeared before commit".to_owned())?;
        *target = state;
    }
    Ok(())
}

/// Apply the queued world commands one callback at a time (#7634). All of a
/// callback's commands are staged before any is committed, so it applies whole
/// or not at all and cannot fail another's. Its guest state has already
/// committed, so these writes are best-effort (`host.wit`). Returns the ids of
/// the rejected deliveries.
pub(super) fn apply_pending_world_commands(world: &World, host: &mut ExtensionHost) -> Vec<u64> {
    let mut rejected = Vec::new();
    for delivery in host.take_world_deliveries() {
        let applied = (|| -> Result<(), (&'static str, String)> {
            let values = host
                .resolve_actor_value_writes(&delivery.actor_values)
                .and_then(|writes| stage_actor_values(world, &writes))
                .map_err(|error| ("actor-value", error))?;
            let packages = host
                .resolve_package_evaluations(&delivery.packages)
                .and_then(|entities| stage_package_evaluations(world, entities))
                .map_err(|error| ("package reevaluation", error))?;
            let idles = host
                .resolve_animation_commands(&delivery.animations)
                .and_then(|commands| stage_animations(world, &commands))
                .map_err(|error| ("animation", error))?;
            let reputation = host
                .resolve_reputation_writes(&delivery.reputation)
                .and_then(|writes| stage_reputation(world, &writes))
                .map_err(|error| ("reputation", error))?;
            commit_actor_values(world, values).map_err(|error| ("actor-value", error))?;
            commit_package_evaluations(world, packages)
                .map_err(|error| ("package reevaluation", error))?;
            commit_animations(world, idles).map_err(|error| ("animation", error))?;
            commit_reputation(world, reputation).map_err(|error| ("reputation", error))
        })();
        if let Err((group, error)) = applied {
            host.diagnostics.push(ExtensionDiagnostic::Fault {
                extension: delivery.origin.extension.clone(),
                component: delivery.origin.component.clone(),
                message: format!("deferred {group} batch rejected: {error}"),
            });
            rejected.push(delivery.origin.delivery);
        }
    }
    rejected
}
