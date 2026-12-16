//! The scheduler-registered ECS systems, the resources they read, and
//! console-command registration.
//!
//! This is the only region that the engine schedule names directly;
//! everything else is reached through it or through `ExtensionHostSlot`.

use super::*;

/// Cloneable ECS resource containing the non-ECS extension owner.
#[derive(Clone, Default)]
pub(crate) struct ExtensionHostSlot {
    host: Option<Arc<Mutex<ExtensionHost>>>,
    init_error: Option<Arc<str>>,
}

impl Resource for ExtensionHostSlot {}

impl ExtensionHostSlot {
    pub fn initialize_default() -> Self {
        match ExtensionHost::new(SandboxConfig::default(), ComponentStoreLimits::default()) {
            Ok(host) => Self {
                host: Some(Arc::new(Mutex::new(host))),
                init_error: None,
            },
            Err(error) => Self {
                host: None,
                init_error: Some(Arc::from(error.to_string())),
            },
        }
    }

    #[cfg(test)]
    pub fn from_host(host: ExtensionHost) -> Self {
        Self {
            host: Some(Arc::new(Mutex::new(host))),
            init_error: None,
        }
    }

    pub(super) fn replace_host(&mut self, host: ExtensionHost) {
        self.host = Some(Arc::new(Mutex::new(host)));
        self.init_error = None;
    }

    pub fn host(&self) -> Option<Arc<Mutex<ExtensionHost>>> {
        self.host.clone()
    }

    pub fn init_error(&self) -> Option<&str> {
        self.init_error.as_deref()
    }
}

pub(crate) fn sync_extension_script_function_invoker(world: &World) {
    let host = world
        .try_resource::<ExtensionHostSlot>()
        .and_then(|slot| slot.host());
    let catalog = host
        .as_ref()
        .and_then(|host| host.lock().ok().map(|host| host.papyrus_provider_catalog()))
        .unwrap_or_default();
    let callback = host.as_ref().map(|host| {
        let host = Arc::clone(host);
        Arc::new(move |name: &str, arguments: &[ScriptValue]| {
            host.lock()
                .map_err(|_| "extension host mutex was poisoned".to_owned())?
                .invoke_papyrus_provider(name, arguments)
                .map_err(|error| error.to_string())
        }) as Arc<byroredux_scripting::ExtensionScriptFunctionCallback>
    });
    let provider_callback = host.as_ref().map(|host| {
        let host = Arc::clone(host);
        Arc::new(
            move |principal: Option<&PrincipalId>, name: &str, arguments: &[ScriptValue]| {
                host.lock()
                    .map_err(|_| "extension host mutex was poisoned".to_owned())?
                    .invoke_owned_papyrus_provider(principal, name, arguments)
                    .map_err(|error| error.to_string())
            },
        ) as Arc<byroredux_scripting::PapyrusProviderCallback>
    });
    let mod_event_publisher = host.as_ref().map(|host| {
        let host = Arc::clone(host);
        Arc::new(
            move |principal: &PrincipalId, command: PublishEventCommand| {
                host.lock()
                    .map_err(|_| "extension host mutex was poisoned".to_owned())?
                    .enqueue_published_event(principal, command, "SendModEvent")
                    .map_err(|error| error.to_string())
            },
        ) as Arc<byroredux_scripting::PapyrusProviderModEventPublisher>
    });
    let entity_resolver = host.map(|host| {
        Arc::new(move |entity: EntityId| {
            host.lock()
                .map_err(|_| "extension host mutex was poisoned".to_owned())?
                .handles
                .handle_for(entity)
                .map_err(|error| error.to_string())
        }) as Arc<byroredux_scripting::PapyrusProviderEntityResolver>
    });
    byroredux_scripting::set_extension_script_function_invoker(world, callback);
    byroredux_scripting::set_papyrus_provider_runtime(world, Arc::new(catalog), provider_callback);
    byroredux_scripting::set_papyrus_provider_entity_resolver(world, entity_resolver);
    byroredux_scripting::set_papyrus_provider_mod_event_publisher(world, mod_event_publisher);
}

/// Register archive-backed legacy script packages as active engine principals.
/// This must run before save restoration so their private storage records are
/// rebound instead of retained as belonging to an unavailable package.
pub(crate) fn register_legacy_script_principals(
    world: &World,
    principals: impl IntoIterator<Item = PrincipalId>,
) -> anyhow::Result<()> {
    let host = world
        .try_resource::<ExtensionHostSlot>()
        .and_then(|slot| slot.host())
        .ok_or_else(|| anyhow::anyhow!("extension host is unavailable"))?;
    let mut host = host
        .lock()
        .map_err(|_| anyhow::anyhow!("extension host mutex was poisoned"))?;
    for principal in principals {
        host.register_legacy_script_principal(principal)?;
    }
    Ok(())
}

struct ExtensionConsoleCommand {
    route: HostedConsoleCommand,
    host: std::sync::Weak<Mutex<ExtensionHost>>,
}

impl ConsoleCommand for ExtensionConsoleCommand {
    fn name(&self) -> &str {
        &self.route.name
    }

    fn description(&self) -> &str {
        &self.route.description
    }

    fn execute(&self, world: &World, args: &str) -> CommandOutput {
        let Some(host) = self.host.upgrade() else {
            return CommandOutput::error("extension host is unavailable");
        };
        let (result, diagnostics) = {
            let mut host = host
                .lock()
                .expect("ExtensionHost mutex poisoned by a host panic");
            let own_delivery = host.next_delivery;
            let mut result = host.invoke_console_command(&self.route, args);
            // #7634 — world writes apply after the command returned, so its
            // success is only known here.
            if apply_pending_world_commands(world, &mut host)
                .iter()
                .any(|delivery| *delivery >= own_delivery)
            {
                result = ConsoleCommandResult {
                    success: false,
                    lines: vec!["deferred command batch was rejected".to_owned()],
                };
            }
            let diagnostics = host.take_diagnostics();
            (result, diagnostics)
        };
        emit_diagnostics(diagnostics);
        let mut lines = result.lines;
        if result.success {
            if lines.is_empty() {
                lines.push("OK".to_owned());
            }
        } else if let Some(first) = lines.first_mut() {
            *first = format!("Error: {first}");
        } else {
            lines.push("Error: extension command failed".to_owned());
        }
        CommandOutput::lines(lines)
    }
}

/// Publish granted manifest commands into the engine-owned console registry.
///
/// The bridge captures only a weak host reference and never reacquires the
/// registry while dispatch holds its read guard.
pub(crate) fn register_console_commands(world: &World, registry: &mut CommandRegistry) {
    let host = {
        let Some(slot) = world.try_resource::<ExtensionHostSlot>() else {
            return;
        };
        slot.host()
    };
    let Some(host) = host else {
        return;
    };
    let routes = host
        .lock()
        .expect("ExtensionHost mutex poisoned by a host panic")
        .console_commands()
        .to_vec();
    let existing = registry
        .list()
        .into_iter()
        .map(|(name, _)| name.to_owned())
        .collect::<BTreeSet<_>>();
    for route in routes {
        if existing.contains(&route.name) {
            log::error!(
                "extension console command {} collides with an engine command",
                route.name
            );
            continue;
        }
        registry.register(ExtensionConsoleCommand {
            route,
            host: Arc::downgrade(&host),
        });
    }
}

/// Bounded process-local queue of committed game-session transitions.
///
/// Save/load producers run after the scheduler has joined. They enqueue here
/// so guest code executes on the following Late stage, outside save registry,
/// renderer, and ECS resource guards.
#[derive(Default)]
pub(crate) struct SessionEventQueue {
    pub(crate) events: Vec<SessionEvent>,
}

impl Resource for SessionEventQueue {}

pub(crate) fn queue_session_event(world: &World, event: SessionEvent) -> Result<(), &'static str> {
    if !event.is_valid() {
        return Err("invalid session event payload");
    }
    let Some(mut queue) = world.try_resource_mut::<SessionEventQueue>() else {
        return Err("session event queue not installed");
    };
    if queue.events.len() >= MAX_PENDING_SESSION_EVENTS {
        return Err("session event queue is full");
    }
    queue.events.push(event);
    Ok(())
}

#[cfg(test)]
pub(crate) fn pending_session_events(world: &World) -> Vec<SessionEvent> {
    world
        .try_resource::<SessionEventQueue>()
        .map(|queue| queue.events.clone())
        .unwrap_or_default()
}

/// #5810 — the shared dispatch tail every extension adapter runs: acquire
/// the host slot, take the mutex, run the one `dispatch_*` call, apply
/// pending world commands, take diagnostics, drop the lock (#5535:
/// nothing ECS-shaped may be held across the mutex), then emit and
/// fault-warn. Each system keeps only its event capture and its one
/// dispatch call; the drop-before-emit ordering is stated once.
fn with_extension_host(
    world: &World,
    label: &str,
    dispatch: impl FnOnce(&mut ExtensionHost) -> ExtensionDispatchStats,
) {
    let host = {
        let Some(slot) = world.try_resource::<ExtensionHostSlot>() else {
            return;
        };
        slot.host()
    };
    let Some(host) = host else {
        return;
    };
    let mut host = host
        .lock()
        .expect("ExtensionHost mutex poisoned by a host panic");
    let stats = dispatch(&mut host);
    apply_pending_world_commands(world, &mut host);
    let diagnostics = host.take_diagnostics();
    drop(host);
    emit_diagnostics(diagnostics);
    if stats.faults > 0 {
        log::warn!(
            "extension {label} dispatch: events={} deliveries={} commands={} faults={}",
            stats.events,
            stats.deliveries,
            stats.commands_applied,
            stats.faults
        );
    }
}

/// Drain the custom-event queue at the start of the extension dispatch pass.
///
/// Boot registers this before every producer-facing extension adapter. Any
/// event published later in the frame therefore waits for the next Late pass.
pub(crate) fn extension_custom_event_dispatch_system(world: &World, _dt: f32) {
    let spatial_snapshot = Arc::new(capture_spatial_snapshot(world));
    // #5810 — the shared tail, with this system's extra step kept outside
    // the host mutex: the legacy SKSE mod events are collected under the
    // lock (they read the pre-dispatch queue) but queued to the Papyrus
    // world only after it drops (#5535's nothing-ECS-under-the-mutex rule).
    let mut papyrus_mod_events = Vec::new();
    with_extension_host(world, "custom-event", |host| {
        host.set_spatial_snapshot(spatial_snapshot);
        papyrus_mod_events.extend(
            host.pending_custom_events
                .iter()
                .filter(|event| is_legacy_skse_mod_event_id(&event.event))
                .cloned(),
        );
        host.dispatch_pending_custom_events()
    });
    for event in papyrus_mod_events {
        // LMC-SCR-004 — the Papyrus VM's mod-event registrations hear the same bus.
        byroredux_scripting::queue_vm_mod_event(world, event.clone());
        byroredux_scripting::queue_papyrus_mod_event(world, event);
    }
}

/// Publish the active load-order snapshot before any guest callback runs.
///
/// The resolver owns the immutable catalog, so the common path is one Arc
/// clone plus a pointer comparison and never rebuilds plugin metadata.
pub(crate) fn extension_content_catalog_sync_system(world: &World, _dt: f32) {
    let Some(resolver) =
        world.try_resource::<crate::cell_loader::load_order::GlobalFormIdResolver>()
    else {
        byroredux_scripting::set_papyrus_provider_form_resolver(world, None);
        return;
    };
    let catalog = resolver.content_catalog();
    let faction_relationships = resolver.faction_relationships();
    let virtual_legacy_index = resolver.virtual_legacy_index();
    // Clone the identity for the form resolver closure (to avoid RwLockReadGuard send/lifetime issues).
    let identity = resolver.identity().clone();
    let form_resolver = Arc::new(move |form_id: u32| {
        identity
            .form_ref(form_id)
            .ok_or_else(|| format!("global FormID {form_id:#010x} is not in the active load order"))
    }) as Arc<byroredux_scripting::PapyrusProviderFormResolver>;
    byroredux_scripting::set_papyrus_provider_form_resolver(world, Some(form_resolver));
    // Built-in legacy scripts consume the same immutable snapshot as sandbox
    // guests. Publish it even when no ExtensionHost is configured so OBSE/
    // xNVSE-compatible engine behavior never depends on an external runtime.
    byroredux_scripting::set_legacy_obscript_content_catalog(world, Arc::clone(&catalog));
    // LMC-ID-005: Virtual legacy index for script compatibility (overflow-safe load-order queries).
    byroredux_scripting::set_legacy_obscript_virtual_legacy_index(world, virtual_legacy_index);
    let host = {
        let Some(slot) = world.try_resource::<ExtensionHostSlot>() else {
            return;
        };
        slot.host()
    };
    let Some(host) = host else {
        return;
    };
    let mut host = host
        .lock()
        .expect("ExtensionHost mutex poisoned by a host panic");
    host.set_content_catalog(catalog);
    host.set_faction_relationships(faction_relationships);
}

/// Publish the current normalized keyboard bindings to the Papyrus Input
/// compatibility adapter before any provider callback executes.
pub(crate) fn extension_input_bindings_sync_system(world: &World, _dt: f32) {
    let bindings = world
        .try_resource::<crate::interaction::ActionBindings>()
        .map_or_else(Vec::new, |bindings| bindings.papyrus_bindings());
    let Some(slot) = world.try_resource::<ExtensionHostSlot>() else {
        return;
    };
    let Some(host) = slot.host() else {
        return;
    };
    let mut host = host
        .lock()
        .expect("ExtensionHost mutex poisoned by a host panic");
    host.set_input_bindings(bindings);
}

/// Publish the process-lifetime engine player body to the provider host.
///
/// `Game.GetPlayer()` returns the same generational opaque handle as other
/// entity projections. Keeping this synchronization in the late stage means
/// fly-camera/test worlds correctly expose `None`, while a recreated player
/// body is never captured by a long-lived callback closure.
pub(crate) fn extension_player_entity_sync_system(world: &World, _dt: f32) {
    let player = crate::systems::PlayerEntity::get(world);
    let Some(slot) = world.try_resource::<ExtensionHostSlot>() else {
        return;
    };
    let Some(host) = slot.host() else {
        return;
    };
    let mut host = host
        .lock()
        .expect("ExtensionHost mutex poisoned by a host panic");
    host.set_player_entity(player);
}

/// The open menus `UI.IsMenuOpen` answers from: every menu in the registry, bottom to top.
pub(crate) fn ui_menu_snapshot(world: &World) -> PapyrusUiMenuSnapshot {
    PapyrusUiMenuSnapshot {
        open_menus: world
            .try_resource::<byroredux_core::ecs::resources::MenuRegistry>()
            .map(|registry| registry.entries().iter().map(|open| open.name.clone()).collect())
            .unwrap_or_default(),
    }
}

/// Publish the open menus `UI.IsMenuOpen` answers from before provider callbacks run: the menu
/// registry's names, a native page, a MenuXml document and a movie alike (M48 GUI-REG-002).
pub(crate) fn extension_ui_menu_sync(world: &World) {
    let snapshot = ui_menu_snapshot(world);
    let Some(slot) = world.try_resource::<ExtensionHostSlot>() else {
        return;
    };
    let Some(host) = slot.host() else {
        return;
    };
    let mut host = host
        .lock()
        .expect("ExtensionHost mutex poisoned by a host panic");
    host.set_ui_menu_snapshot(snapshot);
}

/// Publish public engine configuration before sandbox callbacks run.
pub(crate) fn extension_engine_settings_sync_system(world: &World, _dt: f32) {
    let Some(settings) = engine_settings_snapshot(world) else {
        return;
    };
    let host = world
        .try_resource::<ExtensionHostSlot>()
        .and_then(|slot| slot.host());
    let Some(host) = host else {
        return;
    };
    host.lock()
        .expect("ExtensionHost mutex poisoned by a host panic")
        .set_engine_settings(settings);
}

/// Commit sandbox setting writes after every callback for this frame has run.
/// Apply the queued setting writes one callback at a time (#7635): a write the
/// registry refuses drops its own callback's writes, reported against that
/// component, and nobody else's.
pub(crate) fn extension_setting_write_apply_system(world: &World, _dt: f32) {
    let host = world
        .try_resource::<ExtensionHostSlot>()
        .and_then(|slot| slot.host());
    let Some(host) = host else {
        return;
    };
    let writes = {
        let mut host = host
            .lock()
            .expect("ExtensionHost mutex poisoned by a host panic");
        std::mem::take(&mut host.pending_setting_writes)
    };
    if writes.is_empty() {
        return;
    }
    let mut deliveries = BTreeMap::new();
    for Queued { origin, command } in writes {
        deliveries
            .entry(origin.delivery)
            .or_insert_with(|| (origin, Vec::new()))
            .1
            .push(command);
    }

    let mut staged = world
        .resource::<byroredux_core::settings::SettingsRegistry>()
        .clone();
    let mut snapshot = None;
    let mut faults = Vec::new();
    for (origin, writes) in deliveries.into_values() {
        match apply_setting_writes(&staged, &writes) {
            Ok((candidate, candidate_snapshot)) => {
                staged = candidate;
                snapshot = Some(candidate_snapshot);
            }
            Err(error) => faults.push(ExtensionDiagnostic::Fault {
                extension: origin.extension.clone(),
                component: origin.component.clone(),
                message: format!("deferred setting batch rejected: {error}"),
            }),
        }
    }
    if snapshot.is_some() {
        *world.resource_mut::<byroredux_core::settings::SettingsRegistry>() = staged;
        if let Some(persistence) = world.try_resource::<crate::settings_io::SettingsPersistence>() {
            let settings = world.resource::<byroredux_core::settings::SettingsRegistry>();
            crate::settings_io::save(&settings, &persistence);
        }
    }
    let diagnostics = {
        let mut host = host
            .lock()
            .expect("ExtensionHost mutex poisoned by a host panic");
        if let Some(snapshot) = snapshot {
            host.set_engine_settings(snapshot);
        }
        host.diagnostics.extend(faults);
        host.take_diagnostics()
    };
    emit_diagnostics(diagnostics);
}

/// The registry and snapshot that result from one callback's writes.
fn apply_setting_writes(
    registry: &byroredux_core::settings::SettingsRegistry,
    writes: &[byroredux_sdk::settings::SettingWriteCommand],
) -> Result<
    (
        byroredux_core::settings::SettingsRegistry,
        Arc<SettingsSnapshot>,
    ),
    String,
> {
    let mut staged = registry.clone();
    for write in writes {
        let value = match &write.value {
            SdkSettingValue::Boolean(value) => byroredux_core::settings::SettingValue::Bool(*value),
            SdkSettingValue::Number(value) => {
                byroredux_core::settings::SettingValue::Number(*value)
            }
            SdkSettingValue::Choice(value) => {
                byroredux_core::settings::SettingValue::Choice(value.clone())
            }
        };
        staged
            .set(&write.key, value)
            .map_err(|error| error.to_string())?;
    }
    let snapshot = settings_snapshot_from_registry(&staged).map_err(|error| error.to_string())?;
    Ok((staged, snapshot))
}

fn engine_settings_snapshot(world: &World) -> Option<Arc<SettingsSnapshot>> {
    let registry = world.try_resource::<byroredux_core::settings::SettingsRegistry>()?;
    settings_snapshot_from_registry(&registry).ok()
}

pub(super) fn settings_snapshot_from_registry(
    registry: &byroredux_core::settings::SettingsRegistry,
) -> Result<Arc<SettingsSnapshot>, byroredux_sdk::settings::SettingsSnapshotError> {
    let entries = registry.entries().map(|entry| {
        let value = match &entry.value {
            byroredux_core::settings::SettingValue::Bool(value) => SdkSettingValue::Boolean(*value),
            byroredux_core::settings::SettingValue::Number(value) => {
                SdkSettingValue::Number(*value)
            }
            byroredux_core::settings::SettingValue::Choice(value) => {
                SdkSettingValue::Choice(value.clone())
            }
        };
        (entry.id.clone(), value)
    });
    SettingsSnapshot::new(entries).map(Arc::new)
}

pub(super) fn register_extension_setting(
    registry: &mut byroredux_core::settings::SettingsRegistry,
    extension: &ExtensionId,
    declaration: &SettingDeclaration,
) -> Result<(), byroredux_core::settings::SettingsError> {
    use byroredux_core::settings::{SettingChoice, SettingEntry};

    let id = declaration.qualified_name(extension);
    let mut entry = match (&declaration.default, &declaration.control) {
        (SdkSettingValue::Boolean(value), SettingControlDeclaration::Toggle) => {
            SettingEntry::toggle(
                id,
                extension.as_str(),
                &declaration.label,
                &declaration.description,
                *value,
            )
        }
        (
            SdkSettingValue::Number(value),
            SettingControlDeclaration::Slider {
                min,
                max,
                step,
                unit,
            },
        ) => SettingEntry::slider(
            id,
            extension.as_str(),
            &declaration.label,
            &declaration.description,
            *value,
            *min,
            *max,
            *step,
            unit,
        ),
        (SdkSettingValue::Choice(value), SettingControlDeclaration::Choice { options }) => {
            SettingEntry::choice(
                id,
                extension.as_str(),
                &declaration.label,
                &declaration.description,
                value,
                options
                    .iter()
                    .map(|option| SettingChoice::new(&option.value, &option.label))
                    .collect(),
            )
        }
        _ => unreachable!("validated setting declarations have matching types"),
    };
    entry.restart_required = declaration.restart_required;
    registry.register(entry)
}

/// Late-stage adapter from transient ECS markers to sandbox callbacks.
///
/// Every ECS guard is dropped before the host mutex is acquired and before any
/// guest code runs. The function is scheduled immediately before transient
/// event cleanup, after built-in activation consumers have observed the same
/// marker.
pub(crate) fn extension_activation_dispatch_system(world: &World, _dt: f32) {
    let missing_player = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world).is_none();
    // #5994 — a native-only activation (`Activate(ref, true)`) sends no
    // OnActivate to any script, extension handlers included.
    let raw_activations: Vec<(EntityId, Option<EntityId>)> = byroredux_scripting::papyrus_activations(world)
        .into_iter()
        .map(|(subject, activator)| (subject, (!(missing_player && activator == 0)).then_some(activator)))
        .collect();
    if raw_activations.is_empty() {
        return;
    }
    let form_bindings = forms_by_entity(world);
    let disclosed_entities = raw_activations
        .iter()
        .flat_map(|(subject, activator)| std::iter::once(*subject).chain(*activator))
        .collect::<BTreeSet<_>>();
    let projections = capture_entity_projections(world, &disclosed_entities);
    let activations = raw_activations
        .into_iter()
        .map(|(subject, activator)| RawActivation {
            subject,
            subject_form: form_bindings.get(&subject).copied(),
            activator,
            activator_form: activator.and_then(|entity| form_bindings.get(&entity).copied()),
        });

    with_extension_host(world, "activation", |host| {
        // #7593 — rows of references that left the world are retained under their forms first, so a returning
        // form's new entity rebinds them here.
        host.retain_departed_rows(|entity| form_bindings.get(&entity).copied());
        host.dispatch_activations_with_projections(activations, &projections)
    });
}

/// Late-stage adapter from cell-load markers to sandbox callbacks.
///
/// Like activation delivery, all ECS guards are dropped before guest code
/// runs. The marker remains available to built-in systems until the shared
/// transient-event cleanup pass.
pub(crate) fn extension_cell_load_dispatch_system(world: &World, _dt: f32) {
    let raw_subjects = {
        let Some(events) = world.query::<byroredux_scripting::OnCellLoadEvent>() else {
            return;
        };
        events
            .iter()
            .map(|(subject, _)| subject)
            .collect::<Vec<_>>()
    };
    if raw_subjects.is_empty() {
        return;
    }
    let form_bindings = forms_by_entity(world);
    let disclosed_entities = raw_subjects.iter().copied().collect::<BTreeSet<_>>();
    let projections = capture_entity_projections(world, &disclosed_entities);
    let cell_loads = raw_subjects.into_iter().map(|subject| RawCellLoad {
        subject,
        subject_form: form_bindings.get(&subject).copied(),
    });

    with_extension_host(world, "cell-load", |host| {
        // #7593 — rows of references that left the world are retained under their forms first, so a returning
        // form's new entity rebinds them here.
        host.retain_departed_rows(|entity| form_bindings.get(&entity).copied());
        host.dispatch_cell_loads_with_projections(cell_loads, &projections)
    });
}

/// Late-stage adapter from ordered equipment mutation batches to sandbox callbacks.
pub(crate) fn extension_equipment_dispatch_system(world: &World, _dt: f32) {
    let raw_changes = {
        let Some(events) = world.query::<byroredux_scripting::EquipmentEventBatch>() else {
            return;
        };
        events
            .iter()
            .flat_map(|(wearer, batch)| batch.0.iter().copied().map(move |change| (wearer, change)))
            .collect::<Vec<_>>()
    };
    if raw_changes.is_empty() {
        return;
    }

    let form_bindings = forms_by_entity(world);
    let disclosed_entities = raw_changes
        .iter()
        .map(|(wearer, _)| *wearer)
        .collect::<BTreeSet<_>>();
    let projections = capture_entity_projections(world, &disclosed_entities);
    let changes = {
        let Some(resolver) =
            world.try_resource::<crate::cell_loader::load_order::GlobalFormIdResolver>()
        else {
            log::warn!("extension equipment dispatch skipped: load-order resolver is unavailable");
            return;
        };
        raw_changes
            .into_iter()
            .filter_map(|(wearer, change)| {
                let Some(item) = resolver.resolve(change.item_form_id).map(form_ref) else {
                    log::warn!(
                        "extension equipment dispatch skipped unresolved item form {:#010X}",
                        change.item_form_id
                    );
                    return None;
                };
                Some(RawEquipmentChange {
                    wearer,
                    wearer_form: form_bindings.get(&wearer).copied(),
                    item,
                    equipped: change.equipped,
                })
            })
            .collect::<Vec<_>>()
    };
    if changes.is_empty() {
        return;
    }

    with_extension_host(world, "equipment", |host| {
        // #7593 — rows of references that left the world are retained under their forms first, so a returning
        // form's new entity rebinds them here.
        host.retain_departed_rows(|entity| form_bindings.get(&entity).copied());
        host.dispatch_equipment_changes_with_projections(changes, &projections)
    });
}

/// Late-stage adapter from rebinding-independent gameplay action edges.
pub(crate) fn extension_input_dispatch_system(world: &World, _dt: f32) {
    let events = {
        let Some(state) = world.try_resource::<crate::interaction::ActionState>() else {
            return;
        };
        crate::interaction::InputAction::OBSERVABLE
            .into_iter()
            .filter_map(|action| {
                let phase = if state.was_pressed(action) {
                    InputPhase::Pressed
                } else if state.was_released(action) {
                    InputPhase::Released
                } else {
                    return None;
                };
                Some(InputActionEvent {
                    action: sdk_input_action(action)?,
                    phase,
                })
            })
            .collect::<Vec<_>>()
    };
    if events.is_empty() {
        return;
    }
    with_extension_host(world, "input", |host| {
        host.dispatch_input_actions_inner(events)
    });
}

/// Late-stage delivery of committed save/load/new-game transitions.
pub(crate) fn extension_session_dispatch_system(world: &World, _dt: f32) {
    let events = {
        let Some(mut queue) = world.try_resource_mut::<SessionEventQueue>() else {
            return;
        };
        std::mem::take(&mut queue.events)
    };
    if events.is_empty() {
        return;
    }
    with_extension_host(world, "session", |host| {
        host.dispatch_session_events_inner(events)
    });
}

/// Late-stage adapter from combat hit markers to sandbox callbacks.
pub(crate) fn extension_hit_dispatch_system(world: &World, _dt: f32) {
    let raw_hits = {
        let Some(events) = world.query::<byroredux_scripting::HitEvent>() else {
            return;
        };
        events
            .iter()
            .map(|(subject, event)| {
                (
                    subject,
                    event.aggressor,
                    event.source,
                    event.projectile,
                    event.damage,
                    event.power_attack,
                    event.sneak_attack,
                    event.bash_attack,
                    event.blocked,
                )
            })
            .collect::<Vec<_>>()
    };
    if raw_hits.is_empty() {
        return;
    }
    let form_bindings = forms_by_entity(world);
    let disclosed_entities = raw_hits
        .iter()
        .flat_map(|hit| {
            [
                Some(hit.0),
                Some(hit.1),
                Some(hit.2),
                (hit.3 != 0).then_some(hit.3),
            ]
            .into_iter()
            .flatten()
        })
        .collect::<BTreeSet<_>>();
    let projections = capture_entity_projections(world, &disclosed_entities);
    let hits = raw_hits.into_iter().map(
        |(
            subject,
            aggressor,
            source,
            projectile,
            damage,
            power_attack,
            sneak_attack,
            bash_attack,
            blocked,
        )| {
            let projectile = (projectile != 0).then_some(projectile);
            RawHit {
                subject,
                subject_form: form_bindings.get(&subject).copied(),
                aggressor: Some(aggressor),
                aggressor_form: form_bindings.get(&aggressor).copied(),
                source: Some(source),
                source_form: form_bindings.get(&source).copied(),
                projectile,
                projectile_form: projectile.and_then(|entity| form_bindings.get(&entity).copied()),
                damage,
                power_attack,
                sneak_attack,
                bash_attack,
                blocked,
            }
        },
    );

    with_extension_host(world, "hit", |host| {
        // #7593 — rows of references that left the world are retained under their forms first, so a returning
        // form's new entity rebinds them here.
        host.retain_departed_rows(|entity| form_bindings.get(&entity).copied());
        host.dispatch_hits_with_projections(hits, &projections)
    });
}

/// Late-stage owner of manifest-declared recurring extension callbacks.
pub(crate) fn extension_update_dispatch_system(world: &World, dt: f32) {
    with_extension_host(world, "update", |host| {
        host.dispatch_recurring_updates(dt)
    });
}

pub(super) fn emit_diagnostics(diagnostics: Vec<ExtensionDiagnostic>) {
    for diagnostic in diagnostics {
        match diagnostic {
            ExtensionDiagnostic::Log {
                extension,
                component,
                entry,
            } => match entry.level {
                LogLevel::Debug => {
                    log::debug!("extension {extension}/{component}: {}", entry.message)
                }
                LogLevel::Info => {
                    log::info!("extension {extension}/{component}: {}", entry.message)
                }
                LogLevel::Warn => {
                    log::warn!("extension {extension}/{component}: {}", entry.message)
                }
                LogLevel::Error => {
                    log::error!("extension {extension}/{component}: {}", entry.message)
                }
            },
            ExtensionDiagnostic::Fault {
                extension,
                component,
                message,
            } => log::error!("extension {extension}/{component} fault: {message}"),
        }
    }
}
