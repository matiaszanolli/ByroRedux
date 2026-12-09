//! M47.2 — Papyrus reference scripts on the VM: a script attached to a placed
//! reference (its own `VMAD` or its base record's) that no recognizer models
//! runs its events through [`super::vm`].
//!
//! The cell loader attaches such a script when [`check_reference_script`]
//! accepts every handler it has of the [`DELIVERED_EVENTS`]; the
//! [`PapyrusReferenceScripts`] component names it with its properties. The
//! script's own state — its variables and its Papyrus state — lives in the
//! saved script-variable stores under the reference's FormID, so it outlives
//! the cell unload that despawns the entity, as the component, re-derived at
//! the next attach, does not need to.
//!
//! [`reference_script_event_system`] turns the engine's event markers into
//! Papyrus events (CK *OnInit*, *OnLoad - ObjectReference*, *OnCellLoad -
//! ObjectReference*): a reference's cell load delivers `OnInit` the first
//! time the reference loads, then `OnLoad` and `OnCellLoad` every time;
//! `ActivateEvent` delivers `OnActivate(akActionRef)`; a trigger crossing
//! `OnTriggerEnter(akActionRef)`; a `HitEvent` `OnHit`; an `OnDeathEvent`
//! `OnDeath(akKiller)`. Each runs as an `Effect::Interpret` owned
//! by the reference, through the fragment runtime — so its natives, its
//! waits and its quest-stage advances behave as a quest fragment's do.
//!
//! Not modelled: `OnInit` holding back the script's other events while it
//! waits, and the variable reset a cell reset brings.

use super::*;
use crate::translate::effects::VmStored;
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::Component;
use byroredux_plugin::esm::records::condition::ConditionStringId;
use byroredux_plugin::esm::records::script_instance::ScriptInstance;

/// The engine-raised events a reference script *and* an alias script receive (an alias
/// script hears the events of the reference it is filled with), in the order one cell load
/// delivers the first four (CK *OnCellAttach*: "reliably called before OnCellLoad"; attach
/// and load are one moment here). [`DELIVERED_EVENTS`] and
/// [`DELIVERED_ALIAS_EVENTS`](super::alias_scripts::DELIVERED_ALIAS_EVENTS) are built from
/// it, so a new shared event is added once.
pub(super) const SHARED_REFERENCE_EVENTS: [&str; 14] = [
    "OnInit",
    "OnCellAttach",
    "OnLoad",
    "OnCellLoad",
    "OnActivate",
    "OnTriggerEnter",
    "OnHit",
    "OnEnterBleedout",
    "OnCombatStateChanged",
    "OnLocationChange",
    "OnDying",
    "OnDeath",
    "OnCellDetach",
    "OnUnload",
];

/// Raised outside a script run, by `raise_reference_event`: a destructible object's stage
/// worsening, and a trap body touching a live actor. Reference-only by design —
/// `raise_reference_event` reaches `PapyrusReferenceScripts`, never an alias script.
const REFERENCE_ONLY_EVENTS: [&str; 4] = ["OnDestructionStageChanged", "OnTrapHit", "OnTrapHitStart", "OnTrapHitStop"];

/// The events reference scripts receive: [`SHARED_REFERENCE_EVENTS`], then the
/// reference-only ones.
pub const DELIVERED_EVENTS: [&str; 18] = {
    let mut out = [""; 18];
    let mut i = 0;
    while i < SHARED_REFERENCE_EVENTS.len() {
        out[i] = SHARED_REFERENCE_EVENTS[i];
        i += 1;
    }
    let mut j = 0;
    while j < REFERENCE_ONLY_EVENTS.len() {
        out[SHARED_REFERENCE_EVENTS.len() + j] = REFERENCE_ONLY_EVENTS[j];
        j += 1;
    }
    out
};

/// An event the runtime delivers — to a reference, or an update to the
/// script that registered for it. One the script does not handle in its
/// current state does nothing.
pub(super) fn is_delivered_event(name: &str) -> bool {
    DELIVERED_EVENTS
        .iter()
        .chain(&["OnUpdate", "OnUpdateGameTime", "OnTimer", "OnTimerGameTime", "OnAnimationEvent", "OnAnimationEventUnregistered"])
        .any(|event| event.eq_ignore_ascii_case(name))
}

pub use super::vm::check_reference_script;

/// One Papyrus script the VM runs on a reference.
#[derive(Debug, Clone)]
pub struct ReferenceScript {
    /// The script's name, as the VM's script store keys it.
    pub script: String,
    /// The script's properties: its own `VMAD` entry.
    pub vmad: Arc<ScriptInstanceData>,
    /// The [`DELIVERED_EVENTS`] it handles.
    pub events: Vec<String>,
}

impl ReferenceScript {
    fn handles(&self, event: &str) -> bool {
        self.events.iter().any(|handled| handled.eq_ignore_ascii_case(event))
    }
}

/// M47.2 — the Papyrus scripts the VM runs on this reference.
#[derive(Debug, Clone, Default)]
pub struct PapyrusReferenceScripts(pub Vec<ReferenceScript>);

impl PapyrusReferenceScripts {
    pub fn handles(&self, event: &str) -> bool {
        self.0.iter().any(|script| script.handles(event))
    }
}

impl Component for PapyrusReferenceScripts {
    type Storage = SparseSetStorage<Self>;
    // The trap-owner cache re-derives when a reference gains or loses its
    // scripts (#6312).
    const TRACK_CHANGES: bool = true;
}

/// FormID → entity for the references that carry [`PapyrusReferenceScripts`]
/// (#5763). `script_update_system` and the VM's cross-reference calls used to
/// find a reference by scanning every attached entity (and `entity_of` scans
/// every FormID-tagged one) each time; this answers in one hash lookup.
///
/// Maintained on attach: [`attach_reference_script`] marks the set changed, and
/// the next lookup rebuilds the map once from the attached components — the
/// FormID is read then, so a reference whose `FormIdComponent` lands after its
/// scripts is still found. Unloading is not tracked: a cell unload despawns
/// the entity, and [`ReferenceScriptIndex::lookup`] re-checks the entity it
/// finds, so a despawned or reused one reads as not loaded. A reload attaches
/// again and the next lookup picks it up. Transient: never saved.
#[derive(Debug, Default)]
pub struct ReferenceScriptIndex {
    by_form: HashMap<u32, EntityId>,
    /// Bumped by every attach; the map is current when `built == attached`.
    attached: u64,
    built: u64,
}

impl Resource for ReferenceScriptIndex {}

impl ReferenceScriptIndex {
    fn note_attached(&mut self) {
        self.attached += 1;
    }

    /// Rebuild the map when an attach has happened since it was built.
    fn refresh(world: &World) {
        let stale = world
            .try_resource::<ReferenceScriptIndex>()
            .is_some_and(|index| index.built != index.attached);
        if !stale {
            return;
        }
        let mut by_form = HashMap::new();
        if let Some(attached) = world.query::<PapyrusReferenceScripts>() {
            for (entity, _) in attached.iter() {
                if let Some(form) = crate::condition::entity_global_form_id(world, entity) {
                    by_form.insert(form, entity);
                }
            }
        }
        if let Some(mut index) = world.try_resource_mut::<ReferenceScriptIndex>() {
            index.by_form = by_form;
            index.built = index.attached;
        }
    }

    /// The loaded reference with FormID `form` that carries VM scripts;
    /// `None` when there is none (never attached, or its cell unloaded).
    pub fn lookup(world: &World, form: u32) -> Option<EntityId> {
        Self::refresh(world);
        let entity = world.try_resource::<ReferenceScriptIndex>()?.by_form.get(&form).copied()?;
        // Re-check what the map says: the entity may have been despawned (its
        // cell unloaded) or its id reused since the map was built.
        world.get::<PapyrusReferenceScripts>(entity)?;
        (crate::condition::entity_global_form_id(world, entity) == Some(form)).then_some(entity)
    }
}

/// Attach `instance` — a script [`check_reference_script`] accepted, handling
/// `events`, with the `scripts` its runs need — to `entity`.
pub fn attach_reference_script(
    world: &mut World,
    entity: EntityId,
    instance: &ScriptInstance,
    events: Vec<String>,
    scripts: Vec<Arc<byroredux_papyrus::ast::Script>>,
) {
    {
        let mut fragments = world.resource_mut::<QuestStageFragments>();
        for script in scripts {
            fragments.insert_vm_script(script);
        }
    }
    // The stores the script's state lives in.
    world.init_resource::<crate::QuestScriptVariables>();
    world.init_resource::<crate::QuestScriptObjects>();
    world.register::<PapyrusReferenceScripts>();
    let script = ReferenceScript {
        script: instance.name.clone(),
        vmad: Arc::new(ScriptInstanceData {
            version: 5,
            object_format: 2,
            scripts: vec![instance.clone()],
        }),
        events,
    };
    {
        let mut attached = world.query_mut::<PapyrusReferenceScripts>().expect("registered above");
        match attached.get_mut(entity) {
            Some(scripts) => scripts.0.push(script),
            None => {
                attached.insert(entity, PapyrusReferenceScripts(vec![script]));
            }
        }
    }
    world.init_resource::<ReferenceScriptIndex>();
    world.resource_mut::<ReferenceScriptIndex>().note_attached();
}

/// Where whether `script` has run its `OnInit` on a reference is kept, among
/// the reference's script variables.
pub(crate) fn initialized_key(script: &str) -> ConditionStringId {
    ConditionStringId::from_text(&format!("::init::{}", script.to_ascii_lowercase()))
}

/// One event delivery.
struct Delivery {
    owner: u32,
    /// The script's name and properties; its handled-event list stays with the
    /// component (cloning it per delivery was most of a burst's cost).
    script: String,
    vmad: Arc<ScriptInstanceData>,
    event: &'static str,
    args: Vec<VmStored>,
    /// Whether `OnInit` runs once per reference (the reference scripts'
    /// first-load gate); an alias script's is gated by its quest starting.
    init_gated: bool,
}

/// Which markers a delivery pass reads (#5991). `HitEvent` is produced late in
/// the frame — projectile flight and the `ProcessTrapHit` flush land after the
/// script systems — so its `OnHit` deliveries are a pass of their own,
/// [`reference_script_hit_system`], scheduled after every producer; everything
/// else is delivered by [`reference_script_event_system`] where the other
/// markers' producers have run.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Markers {
    Frame,
    Hits,
}

/// Deliver this frame's events to the reference scripts the VM runs — every
/// marker but `HitEvent` (see [`reference_script_hit_system`]).
pub fn reference_script_event_system(world: &World, _dt: f32) {
    super::events::prune_stopped_quests(world);
    relay_engine_events(world, Markers::Frame);
    let mut deliveries = world
        .try_resource_mut::<PendingUnloadDeliveries>()
        .map(|mut pending| std::mem::take(&mut pending.0))
        .unwrap_or_default();
    deliveries.extend(collect_deliveries(world, Markers::Frame));
    run_deliveries(world, deliveries);
}

/// Deliver this frame's `HitEvent`s as `OnHit` to the reference and alias
/// scripts (and to remote registrants), after every producer of the marker
/// (#5991). The melee / NPC strikes are produced before
/// [`reference_script_event_system`] runs, but the `Weapon.Fire` projectiles and the
/// `ProcessTrapHit` flush land after it, and `event_cleanup_system` drains the
/// marker at frame end — a delivery pass ahead of those producers never saw
/// their hits, so a script reacting to a dart trap's damage never ran.
pub fn reference_script_hit_system(world: &World, _dt: f32) {
    relay_engine_events(world, Markers::Hits);
    let deliveries = collect_deliveries(world, Markers::Hits);
    run_deliveries(world, deliveries);
}

/// The unload events raised for references about to be despawned, delivered by
/// the next [`reference_script_event_system`] run. Transient: never saved.
#[derive(Default)]
pub struct PendingUnloadDeliveries(Vec<Delivery>);

impl Resource for PendingUnloadDeliveries {}

/// A save load replaced the session: the `OnCellDetach` / `OnUnload`
/// deliveries its own cell teardown queued describe references of the
/// outgoing timeline, and Bethesda raises no unload event for a load. Left
/// queued they would run against the restored quest / script state on the
/// first frame after the load (#6083).
pub fn discard_pending_unload_deliveries(world: &World) {
    if let Some(mut pending) = world.try_resource_mut::<PendingUnloadDeliveries>() {
        pending.0.clear();
    }
}

/// Raise `OnCellDetach` and `OnUnload` (CK *OnCellDetach*, *OnUnload*) for the
/// `victims` of a cell unload — references the scripts attached to, and the
/// ones quest aliases are filled with, before they despawn. Delivered with the
/// next frame's events.
pub fn raise_unload_events(world: &World, victims: &[EntityId]) {
    super::anim_events::unregister_unloaded(world, victims);
    // The alias standing takes the quest-state guard: before the reference
    // scripts' query is held (see `collect_deliveries`).
    let aliases = alias_script_targets(world);
    let Some(attached) = world.query::<PapyrusReferenceScripts>() else {
        if aliases.is_empty() {
            return;
        }
        return raise_alias_unloads(world, victims, &aliases);
    };
    let mut pending = Vec::new();
    for &victim in victims {
        let Some(scripts) = attached.get(victim) else {
            continue;
        };
        let Some(owner) = crate::condition::entity_global_form_id(world, victim) else {
            continue;
        };
        for script in &scripts.0 {
            for event in UNLOAD_EVENTS {
                if script.handles(event) {
                    pending.push(Delivery {
                        owner,
                        script: script.script.clone(),
                        vmad: Arc::clone(&script.vmad),
                        event,
                        args: Vec::new(),
                        init_gated: true,
                    });
                }
            }
        }
    }
    drop(attached);
    if !pending.is_empty()
        && let Some(mut queue) = world.try_resource_mut::<PendingUnloadDeliveries>() {
            queue.0.append(&mut pending);
        }
    if !aliases.is_empty() {
        raise_alias_unloads(world, victims, &aliases);
    }
}

/// Queue `event` with `args` for the scripts on `entity` that handle it, delivered
/// by the next [`reference_script_event_system`] run (an event the engine raises
/// outside a script run, such as a destruction stage changing).
pub fn raise_reference_event(world: &World, entity: EntityId, event: &'static str, args: Vec<VmStored>) {
    let Some(owner) = crate::condition::entity_global_form_id(world, entity) else {
        return;
    };
    let pending: Vec<Delivery> = {
        let Some(attached) = world.query::<PapyrusReferenceScripts>() else {
            return;
        };
        let Some(scripts) = attached.get(entity) else {
            return;
        };
        scripts
            .0
            .iter()
            .filter(|script| script.handles(event))
            .map(|script| Delivery {
                owner,
                script: script.script.clone(),
                vmad: Arc::clone(&script.vmad),
                event,
                args: args.clone(),
                init_gated: false,
            })
            .collect()
    };
    if let Some(mut queue) = world.try_resource_mut::<PendingUnloadDeliveries>() {
        queue.0.extend(pending);
    }
}

/// Queue a call of `function` on every script the VM runs on `entity`, delivered by
/// the next [`reference_script_event_system`] run: what a script's own call to its
/// function does, for the debug console (`script.call`). Returns how many scripts
/// were queued. The function name is leaked (a handful of console calls).
pub fn raise_reference_call(world: &World, entity: EntityId, function: &str, args: Vec<VmStored>) -> usize {
    let Some(owner) = crate::condition::entity_global_form_id(world, entity) else {
        return 0;
    };
    let function: &'static str = Box::leak(function.to_owned().into_boxed_str());
    let pending: Vec<Delivery> = {
        let Some(attached) = world.query::<PapyrusReferenceScripts>() else {
            return 0;
        };
        let Some(scripts) = attached.get(entity) else {
            return 0;
        };
        scripts
            .0
            .iter()
            .map(|script| Delivery {
                owner,
                script: script.script.clone(),
                vmad: Arc::clone(&script.vmad),
                event: function,
                args: args.clone(),
                init_gated: false,
            })
            .collect()
    };
    let count = pending.len();
    if let Some(mut queue) = world.try_resource_mut::<PendingUnloadDeliveries>() {
        queue.0.extend(pending);
    }
    count
}

/// Run `function` of the quest script `script` now, with `args` (the debug console's
/// `script.qcall`: what a dialogue fragment's call into its quest script does).
/// The quest is the first whose `VMAD` carries `script`; returns its FormID.
pub fn run_quest_script_function(world: &World, script: &str, function: &str, args: Vec<VmStored>) -> Result<u32, String> {
    let (quest, vmad) = {
        let instances = world
            .try_resource::<crate::QuestScriptInstances>()
            .ok_or_else(|| "no quest script instances installed".to_owned())?;
        instances
            .0
            .iter()
            .filter(|(_, vmad)| vmad.scripts.iter().any(|s| s.name.eq_ignore_ascii_case(script)))
            .min_by_key(|(quest, _)| quest.0)
            .map(|(quest, vmad)| (*quest, vmad.clone()))
            .ok_or_else(|| format!("no quest carries a script named {script}"))?
    };
    let effect = Effect::interpret(script, function, args);
    let advances = apply_fragment_guard_free(world, std::slice::from_ref(&effect), quest, Some(&vmad));
    flush_advances(world, advances);
    Ok(quest.0)
}

/// Run `function` of quest `quest`'s own script `script` now, with `args`: the engine calling into a
/// checked quest script ([`QuestOwnScripts`]), as the Mod Configuration Menu host does.
pub fn run_quest_own_script(
    world: &World,
    quest: QuestFormId,
    script: &str,
    function: &str,
    args: Vec<VmStored>,
) -> Result<(), String> {
    let vmad = world
        .try_resource::<QuestOwnScripts>()
        .and_then(|scripts| {
            scripts
                .running_scripts()
                .find(|(owner, _)| *owner == quest)
                .and_then(|(_, scripts)| scripts.iter().find(|s| s.script.eq_ignore_ascii_case(script)).map(|s| Arc::clone(&s.vmad)))
        })
        .ok_or_else(|| format!("quest {:08X} runs no script {script}", quest.0))?;
    let effect = Effect::interpret(script, function, args);
    let advances = run_papyrus_call(world, quest, Some(&vmad), effect);
    flush_advances(world, advances);
    Ok(())
}

/// Run `script.function(args)`, a global function, now, under `owner`'s frame budget (MCM Helper's
/// `CallGlobalFunction`). The script must be installed and the function checked
/// ([`check_installed_function`]).
pub fn run_global_function(world: &World, owner: QuestFormId, script: &str, function: &str, args: Vec<VmStored>) {
    let effect = Effect::interpret(script, function, args);
    let advances = run_papyrus_call(world, owner, None, effect);
    flush_advances(world, advances);
}

/// Whether the VM runs `script.function` over the scripts it has installed, installing what the run
/// needs: a call a mod's data names (MCM Helper's `action`) is checked like a script's own entry points,
/// so it is declined whole instead of stopping halfway.
pub fn check_installed_function(world: &World, script: &str, function: &str) -> Result<(), String> {
    let installed = world
        .try_resource::<crate::QuestStageFragments>()
        .map(|fragments| fragments.vm_scripts())
        .ok_or("no installed scripts")?;
    let target = installed.get(&script.to_ascii_lowercase()).cloned().ok_or_else(|| format!("script {script} is not installed"))?;
    let needed = super::vm::check_installed(target, function, &installed)?;
    let mut fragments = world.resource_mut::<crate::QuestStageFragments>();
    for script in needed {
        fragments.insert_vm_script(script);
    }
    Ok(())
}

/// Run one Papyrus statement now (the debug console's `script.exec`): it is wrapped in a
/// quest script's function, parsed, installed for the VM and run with no properties, so it can
/// name `Game` calls and what they return (`Game.GetPlayer().AddItem(Game.GetCredits() as
/// Form, 5)`) but no script property. A statement the VM cannot run stops the run with its
/// usual warning in the log.
pub fn run_debug_statement(world: &World, statement: &str) -> Result<(), String> {
    let source = format!("ScriptName DebugExec extends Quest\nFunction Run()\n{statement}\nEndFunction\n");
    let (script, _) = byroredux_papyrus::parse_script(&source)
        .map_err(|errors| format!("does not parse: {}", errors.first().map_or(String::new(), |e| e.to_string())))?;
    {
        let mut fragments = world
            .try_resource_mut::<crate::QuestStageFragments>()
            .ok_or_else(|| "no quest fragments resource".to_owned())?;
        fragments.insert_vm_script(Arc::new(script));
    }
    let effect = Effect::interpret("DebugExec", "Run", Vec::new());
    apply_fragment_guard_free(world, std::slice::from_ref(&effect), QuestFormId(0), None);
    Ok(())
}

/// The events a reference receives when its cell unloads, in order.
const UNLOAD_EVENTS: [&str; 2] = ["OnCellDetach", "OnUnload"];

fn raise_alias_unloads(world: &World, victims: &[EntityId], aliases: &HashMap<EntityId, Vec<(u32, AliasScript)>>) {
    let mut pending = Vec::new();
    for victim in victims {
        for (owner, script) in aliases.get(victim).into_iter().flatten() {
            for event in UNLOAD_EVENTS {
                if script.handles(event) {
                    pending.push(Delivery {
                        owner: *owner,
                        script: script.script.clone(),
                        vmad: Arc::clone(&script.vmad),
                        event,
                        args: Vec::new(),
                        init_gated: false,
                    });
                }
            }
        }
    }
    if !pending.is_empty()
        && let Some(mut queue) = world.try_resource_mut::<PendingUnloadDeliveries>() {
            queue.0.append(&mut pending);
        }
}

/// Run `deliveries` in order, each as an interpreted event of its owner.
fn run_deliveries(world: &World, deliveries: Vec<Delivery>) {
    if deliveries.is_empty() {
        return;
    }
    let mut advances = Vec::new();
    for delivery in deliveries {
        let owner = QuestFormId(delivery.owner);
        if delivery.event == "OnInit" && delivery.init_gated {
            let key = initialized_key(&delivery.script);
            let Some(mut variables) = world.try_resource_mut::<crate::QuestScriptVariables>() else {
                continue;
            };
            if variables.get(owner, key).is_some() {
                continue;
            }
            variables.set(owner, key, 1.0);
        }
        log::debug!(
            "reference {:08X}: {}.{}",
            delivery.owner,
            delivery.script,
            delivery.event
        );
        let effect = Effect::interpret(delivery.script.clone(), delivery.event.to_owned(), delivery.args);
        // The frame-budget gate and the advance flush live in one place
        // (`dispatch`) — this used to be a hand-copied 25-line tail.
        advances.extend(run_papyrus_call(world, owner, Some(&delivery.vmad), effect));
    }
    flush_advances(world, advances);
}

/// What changed about the actors since the reference scripts last looked: the
/// state `OnEnterBleedout`, `OnCombatStateChanged` and `OnLocationChange` are
/// delivered for. Compared against [`ActorWatch`].
#[derive(Debug, Default)]
struct ActorChanges {
    /// Actors that went into bleedout.
    bleedout: HashSet<EntityId>,
    /// Actors whose combat target changed, with the new target (`None`: they
    /// left combat).
    combat: HashMap<EntityId, Option<EntityId>>,
    /// The player's location, if it changed: (old, new).
    player_location: Option<(Option<u32>, Option<u32>)>,
}

fn actor_changes(world: &World) -> ActorChanges {
    let mut changes = ActorChanges::default();
    let bleeding: HashSet<EntityId> = world
        .query::<crate::bleedout::Bleedout>()
        .map(|bleedouts| bleedouts.iter().map(|(entity, _)| entity).collect())
        .unwrap_or_default();
    let combat: HashMap<EntityId, EntityId> = world
        .query::<crate::AiCombatState>()
        .map(|states| states.iter().map(|(entity, state)| (entity, state.target)).collect())
        .unwrap_or_default();
    let location = world.try_resource::<crate::location::PlayerLocation>().map(|l| l.0);
    let Some(mut watch) = world.try_resource_mut::<ActorWatch>() else {
        return changes;
    };
    changes.bleedout = bleeding.difference(&watch.bleeding).copied().collect();
    for (&entity, &target) in &combat {
        if watch.combat.get(&entity) != Some(&target) {
            changes.combat.insert(entity, Some(target));
        }
    }
    for &entity in watch.combat.keys() {
        if !combat.contains_key(&entity) {
            changes.combat.insert(entity, None);
        }
    }
    if let Some(location) = location
        && watch.player_location != Some(location) {
            // The first sight of the location is a baseline, not a change.
            if let Some(old) = watch.player_location {
                changes.player_location = Some((old, location));
            }
            watch.player_location = Some(location);
        }
    watch.bleeding = bleeding;
    watch.combat = combat;
    changes
}

/// A save load replaced the session: [`ActorWatch`] still holds the outgoing
/// timeline's bleedout / combat sets (keyed by session-local `EntityId`s) and
/// the player's pre-load location, so the first pass after the load would
/// deliver `OnEnterBleedout` / `OnCombatStateChanged` / `OnLocationChange`
/// across timelines (#6083). Re-baseline against the loaded world, whose
/// actors did not just enter bleedout or combat, and drop the location so
/// its next sight is a baseline again (the player's location is republished
/// by a system, not saved).
pub fn rebaseline_actor_watch(world: &World) {
    let _ = actor_changes(world);
    if let Some(mut watch) = world.try_resource_mut::<ActorWatch>() {
        watch.player_location = None;
    }
}

/// What the reference scripts last saw of the actors. Transient.
#[derive(Debug, Default)]
pub struct ActorWatch {
    bleeding: HashSet<EntityId>,
    combat: HashMap<EntityId, EntityId>,
    player_location: Option<Option<u32>>,
}

impl Resource for ActorWatch {}

/// The alias scripts of the quests that run, by the entity their alias is
/// filled with: (owner id, script). Only loaded fills can receive events.
fn alias_script_targets(world: &World) -> HashMap<EntityId, Vec<(u32, AliasScript)>> {
    let mut targets: HashMap<EntityId, Vec<(u32, AliasScript)>> = HashMap::new();
    let Some(alias_scripts) = world.try_resource::<QuestAliasScripts>() else {
        return targets;
    };
    let quests: Vec<(QuestFormId, Arc<Vec<AliasScript>>)> = alias_scripts
        .checked_quests()
        .filter_map(|quest| Some((quest, Arc::clone(alias_scripts.scripts(quest)?))))
        .collect();
    drop(alias_scripts);
    if quests.is_empty() {
        return targets;
    }
    let running: Vec<bool> = {
        let stages = world.resource::<QuestStageState>();
        quests.iter().map(|(quest, _)| stages.is_running(*quest)).collect()
    };
    let (Some(bindings), Some(owners)) = (
        world.try_resource::<crate::SceneActorBindings>(),
        world.try_resource::<AliasScriptOwners>(),
    ) else {
        return targets;
    };
    for ((quest, scripts), running) in quests.iter().zip(running) {
        if !running {
            continue;
        }
        for script in scripts.iter() {
            let Some(entity) = bindings.resolve(*quest, i32::from(script.alias)) else {
                continue;
            };
            let Some(owner) = owners.owner_of(*quest, script.alias) else {
                continue;
            };
            targets.entry(entity).or_default().push((owner, script.clone()));
        }
    }
    targets
}

/// Whether this frame raised any `T` marker.
fn raised<T: byroredux_core::ecs::Component>(
    marker: &Option<byroredux_core::ecs::QueryRead<'_, T>>,
) -> bool {
    marker.as_ref().is_some_and(|q| !q.is_empty())
}

/// The deliveries this frame's markers make, snapshotted before any runs:
/// a run takes the quest guards and may write the marker storages. A marker
/// on a reference reaches the scripts attached to it and the alias scripts of
/// the aliases it fills.
fn collect_deliveries(world: &World, markers: Markers) -> Vec<Delivery> {
    let frame = markers == Markers::Frame;
    // Pattern B: the frame pass owns `OnDeathEvent`; drain it first, whatever
    // follows.
    let deaths: HashMap<EntityId, Option<EntityId>> = if frame {
        let deaths = world
            .query::<crate::OnDeathEvent>()
            .map(|q| q.iter().map(|(entity, event)| (entity, event.killer)).collect())
            .unwrap_or_default();
        crate::scene::playback::drain::<crate::OnDeathEvent>(world);
        deaths
    } else {
        HashMap::new()
    };
    // Before `attached` is held: the quest standing read takes the quest-state
    // guard, which a VM run holds when it reaches for a reference's scripts.
    let aliases = alias_script_targets(world);
    let changes = if frame { actor_changes(world) } else { Default::default() };
    let attached = world.query::<PapyrusReferenceScripts>();
    let player = crate::papyrus_demo::PapyrusPlayerEntity::get(world);
    let form_of = |entity: EntityId| crate::condition::entity_global_form_id(world, entity);
    let cell_loads = frame.then(|| world.query::<crate::OnCellLoadEvent>()).flatten();
    let inits = frame.then(|| world.query::<crate::OnInitEvent>()).flatten();
    let activations = frame.then(|| world.query::<crate::ActivateEvent>()).flatten();
    let native = frame.then(|| world.query::<crate::NativeActivation>()).flatten();
    let triggers = frame.then(|| world.query::<crate::OnTriggerEnterEvent>()).flatten();
    let hits = (!frame).then(|| world.query::<crate::HitEvent>()).flatten();
    let weapons = world.query::<byroredux_core::ecs::components::EquippedWeapon>();
    // #5764 — every event below comes from one of these markers or watched
    // changes. A frame that raised none (nearly every frame) delivers
    // nothing, so it returns before the walk over every attached script —
    // that walk was the whole idle cost, linear in attached references.
    if deaths.is_empty()
        && changes.bleedout.is_empty()
        && changes.combat.is_empty()
        && changes.player_location.is_none()
        && !raised(&cell_loads)
        && !raised(&inits)
        && !raised(&activations)
        && !raised(&triggers)
        && !raised(&hits)
    {
        return Vec::new();
    }
    // Every entity a script is attached to or an alias script follows.
    let mut entities: Vec<EntityId> = attached
        .as_ref()
        .map(|attached| attached.iter().map(|(entity, _)| entity).collect())
        .unwrap_or_default();
    entities.extend(aliases.keys().copied().filter(|entity| attached.as_ref().is_none_or(|a| a.get(*entity).is_none())));
    let mut deliveries = Vec::new();
    for entity in entities {
        let loaded = cell_loads.as_ref().is_some_and(|q| q.get(entity).is_some());
        // An identity-only reference (no 3D, or a home cell that is not loaded)
        // is attached with `OnInitEvent` alone: `OnLoad` / `OnCellLoad` are
        // "sent only when the object's 3d is loaded", `OnInit` is not (#5997).
        let init_only = !loaded && inits.as_ref().is_some_and(|q| q.get(entity).is_some());
        // (`Activate(…, true)` is default processing only: no `OnActivate`.)
        let activator = activations
            .as_ref()
            .and_then(|q| q.get(entity))
            .filter(|_| native.as_ref().is_none_or(|marks| marks.get(entity).is_none()))
            .map(|event| event.activator);
        let triggerers: Vec<EntityId> = triggers
            .as_ref()
            .and_then(|q| q.get(entity))
            .map(|event| event.triggerers.clone())
            .unwrap_or_default();
        let death = deaths.get(&entity).copied();
        let hit = hits.as_ref().and_then(|q| q.get(entity)).copied();
        let bled = changes.bleedout.contains(&entity);
        let combat = changes.combat.get(&entity).copied();
        let relocated = (Some(entity) == player).then_some(changes.player_location).flatten();
        if !loaded
            && !init_only
            && activator.is_none()
            && triggerers.is_empty()
            && death.is_none()
            && hit.is_none()
            && !bled
            && combat.is_none()
            && relocated.is_none()
        {
            continue;
        }
        let reference = |entity: EntityId| VmStored::Form(form_of(entity).unwrap_or(0));
        // The events this reference received, in delivery order.
        let mut events: Vec<(&'static str, Vec<VmStored>)> = Vec::new();
        if loaded {
            for event in ["OnInit", "OnCellAttach", "OnLoad", "OnCellLoad"] {
                events.push((event, Vec::new()));
            }
        } else if init_only {
            events.push(("OnInit", Vec::new()));
        }
        if let Some(activator) = activator {
            events.push(("OnActivate", vec![reference(activator)]));
        }
        for &triggerer in &triggerers {
            events.push(("OnTriggerEnter", vec![reference(triggerer)]));
        }
        // `OnHit(akAggressor, akSource, akProjectile, abPowerAttack,
        // abSneakAttack, abBashAttack, abHitBlocked)`: the source is the
        // aggressor's equipped weapon (None unarmed — no weapon form is
        // invented); projectiles are not modelled.
        if let Some(hit) = hit {
            let source = weapons
                .as_ref()
                .and_then(|q| q.get(hit.aggressor))
                .map_or(VmStored::None, |weapon| VmStored::Form(weapon.base_form_id));
            events.push((
                "OnHit",
                vec![
                    reference(hit.aggressor),
                    source,
                    VmStored::None,
                    VmStored::Bool(hit.power_attack),
                    VmStored::Bool(hit.sneak_attack),
                    VmStored::Bool(hit.bash_attack),
                    VmStored::Bool(hit.blocked),
                ],
            ));
        }
        if bled {
            // CK *OnEnterBleedout - Actor*.
            events.push(("OnEnterBleedout", Vec::new()));
        }
        if let Some(target) = combat {
            // CK *OnCombatStateChanged - Actor*: the target (None leaving
            // combat) and the state entered — 0 not in combat, 1 in combat; 2
            // (searching) is not modelled.
            events.push((
                "OnCombatStateChanged",
                vec![target.map_or(VmStored::None, reference), VmStored::Int(i32::from(target.is_some()))],
            ));
        }
        if let Some((old, new)) = relocated {
            // CK *OnLocationChange - Actor*: the locations left and entered.
            // Only the player's location is tracked.
            let location = |location: Option<u32>| location.map_or(VmStored::None, VmStored::Form);
            events.push(("OnLocationChange", vec![location(old), location(new)]));
        }
        if let Some(killer) = death {
            let killer = killer.map_or(VmStored::None, reference);
            // CK *OnDying*: the actor "is starting to die", ahead of `OnDeath`;
            // both arrive with the death here.
            events.push(("OnDying", vec![killer.clone()]));
            events.push(("OnDeath", vec![killer]));
        }
        if let Some(scripts) = attached.as_ref().and_then(|attached| attached.get(entity)) {
            let Some(owner) = form_of(entity) else {
                log::debug!("reference script events on {entity:?} skipped: the reference has no FormID");
                continue;
            };
            for script in &scripts.0 {
                for (event, args) in &events {
                    if script.handles(event) {
                        deliveries.push(Delivery {
                            owner,
                            script: script.script.clone(),
                            vmad: Arc::clone(&script.vmad),
                            event,
                            args: args.clone(),
                            init_gated: true,
                        });
                    }
                }
            }
        }
        for (owner, script) in aliases.get(&entity).into_iter().flatten() {
            for (event, args) in &events {
                // An alias script starts with its quest, not with its
                // reference loading.
                if *event != "OnInit" && script.handles(event) {
                    deliveries.push(Delivery {
                        owner: *owner,
                        script: script.script.clone(),
                        vmad: Arc::clone(&script.vmad),
                        event,
                        args: args.clone(),
                        init_gated: false,
                    });
                }
            }
        }
    }
    deliveries
}

/// Start and shut down the alias scripts of the quests that run: a quest that
/// starts delivers `OnInit` and then `OnAliasInit` to each alias script (CK
/// *OnAliasInit*: "Other aliases in the quest will have also been filled by
/// this point"), and one that stops delivers `OnAliasShutdown`.
pub fn alias_script_event_system(world: &World, _dt: f32) {
    let (quests, standing) = {
        let Some(alias_scripts) = world.try_resource::<QuestAliasScripts>() else {
            return;
        };
        let mut quests: Vec<(QuestFormId, Arc<Vec<AliasScript>>)> = alias_scripts
            .checked_quests()
            .filter_map(|quest| Some((quest, Arc::clone(alias_scripts.scripts(quest)?))))
            .collect();
        quests.sort_unstable_by_key(|(quest, _)| quest.0);
        drop(alias_scripts);
        let stages = world.resource::<QuestStageState>();
        let standing: Vec<bool> = quests.iter().map(|(quest, _)| stages.is_running(*quest)).collect();
        (quests, standing)
    };
    if quests.is_empty() {
        return;
    }
    // A fill still pending would make `OnAliasInit` read an empty alias.
    let filling = world
        .try_resource::<crate::SceneActorBindings>()
        .is_some_and(|bindings| bindings.is_dirty());
    let mut deliveries = Vec::new();
    for ((quest, scripts), running) in quests.into_iter().zip(standing) {
        let started = world.try_resource::<AliasScriptOwners>().is_some_and(|o| o.is_started(quest));
        let phases: &[&'static str] = match (running, started) {
            (true, false) if !filling => &["OnInit", "OnAliasInit"],
            (false, true) => &["OnAliasShutdown"],
            _ => continue,
        };
        let Some(mut owners) = world.try_resource_mut::<AliasScriptOwners>() else {
            return;
        };
        if running {
            owners.mark_started(quest);
        } else {
            owners.mark_stopped(quest);
        }
        for event in phases {
            for script in scripts.iter() {
                if !script.handles(event) {
                    continue;
                }
                let Some(owner) = owners.ensure(quest, script.alias) else {
                    continue;
                };
                deliveries.push(Delivery {
                    owner,
                    script: script.script.clone(),
                    vmad: Arc::clone(&script.vmad),
                    event,
                    args: Vec::new(),
                    init_gated: false,
                });
            }
        }
    }
    run_deliveries(world, deliveries);
}

/// Deliver `OnInit` to the quest scripts the VM runs that have not had it in this save (CK *OnInit*:
/// quest scripts receive it "on game startup"); the gate is saved, so it runs once per save.
pub fn quest_script_init_system(world: &World, _dt: f32) {
    let pending: Vec<(QuestFormId, QuestScript)> = {
        let Some(scripts) = world.try_resource::<QuestOwnScripts>() else {
            return;
        };
        let variables = world.try_resource::<crate::QuestScriptVariables>();
        let mut pending: Vec<(QuestFormId, QuestScript)> = scripts
            .running_scripts()
            .flat_map(|(quest, scripts)| scripts.iter().map(move |script| (quest, script)))
            .filter(|(quest, script)| {
                script.handles("OnInit")
                    && variables.as_ref().is_none_or(|v| v.get(*quest, initialized_key(&script.script)).is_none())
            })
            .map(|(quest, script)| (quest, script.clone()))
            .collect();
        pending.sort_unstable_by(|a, b| (a.0 .0, &a.1.script).cmp(&(b.0 .0, &b.1.script)));
        pending
    };
    if pending.is_empty() {
        return;
    }
    let deliveries = pending
        .into_iter()
        .map(|(quest, script)| Delivery {
            owner: quest.0,
            script: script.script,
            vmad: script.vmad,
            event: "OnInit",
            args: Vec::new(),
            init_gated: true,
        })
        .collect();
    run_deliveries(world, deliveries);
}

/// The quest and its alias scripts' owners whose script state forgets its writes as `quest` starts (CK *OnInit*), or
/// `None` for a quest that does not reset: one without Papyrus scripts, or a Run Once quest.
pub(crate) fn quest_script_reset_owners(world: &World, quest: QuestFormId) -> Option<Vec<QuestFormId>> {
    let papyrus = world.try_resource::<crate::QuestScriptInstances>().is_some_and(|instances| instances.0.contains_key(&quest));
    let run_once = world
        .try_resource::<crate::quest_stages::QuestDefinitionRegistry>()
        .is_some_and(|registry| registry.is_run_once(quest));
    if !papyrus || run_once {
        return None;
    }
    Some(
        std::iter::once(quest)
            .chain(world.try_resource::<AliasScriptOwners>().into_iter().flat_map(|owners| {
                owners
                    .table()
                    .iter()
                    .filter(|(_, (owner_quest, _))| *owner_quest == quest.0)
                    .map(|(owner, _)| QuestFormId(*owner))
                    .collect::<Vec<_>>()
            }))
            .collect(),
    )
}

/// Forget every write to `owners`' scripts, numeric and object.
pub(crate) fn reset_quest_script_state(world: &World, owners: &[QuestFormId]) {
    if let Some(mut variables) = world.try_resource_mut::<crate::QuestScriptVariables>() {
        for owner in owners {
            variables.reset(*owner);
        }
    }
    if let Some(mut objects) = world.try_resource_mut::<crate::QuestScriptObjects>() {
        for owner in owners {
            objects.reset(*owner);
        }
    }
}

/// CK *OnInit*: "OnInit is called again when an object is reset. All your variables and properties
/// will be reset before OnInit is called. For Quests and Aliases this will happen when your quest
/// starts", unless the quest is Run Once ("Ticking the 'Run Once' flag, however, prevents the Quest
/// from being reset when it starts"). Each Papyrus quest (one whose QUST carries a `VMAD`) started
/// since the last call has its own scripts' and its alias scripts' writes forgotten, then its own
/// scripts' `OnInit` runs now, before its startup stage (its alias scripts start with it in
/// [`alias_script_event_system`]). The fragment dispatch calls this before each stage it runs.
pub(crate) fn reset_started_quests(world: &World) {
    let started = match world.try_resource_mut::<QuestStageState>() {
        Some(mut stages) => stages.take_started(),
        None => return,
    };
    if started.is_empty() {
        return;
    }
    let mut deliveries = Vec::new();
    for quest in started {
        // #7820 — a fragment that started the quest reset it where it did, so the writes it made after `Start()` stay.
        let already_reset = world.try_resource_mut::<QuestStageState>().is_some_and(|mut stages| stages.take_state_reset(quest));
        let Some(owners) = quest_script_reset_owners(world, quest) else {
            continue;
        };
        if !already_reset {
            reset_quest_script_state(world, &owners);
        }
        log::debug!("quest {:08X} started: its script state reset", quest.0);
        let scripts = world
            .try_resource::<QuestOwnScripts>()
            .and_then(|own| own.running_scripts().find(|(owner, _)| *owner == quest).map(|(_, scripts)| Arc::clone(scripts)));
        for script in scripts.iter().flat_map(|scripts| scripts.iter()).filter(|script| script.handles("OnInit")) {
            deliveries.push(Delivery {
                owner: quest.0,
                script: script.script.clone(),
                vmad: Arc::clone(&script.vmad),
                event: "OnInit",
                args: Vec::new(),
                init_gated: true,
            });
        }
    }
    run_deliveries(world, deliveries);
}

/// Relay this frame's engine events to the scripts registered for them
/// remotely (`RegisterForRemoteEvent`): the event a reference received, handled
/// by the registrant with the sender first and the event's own arguments after.
/// Read without draining: the consumers below and end-of-frame cleanup own the
/// markers.
fn relay_engine_events(world: &World, markers: Markers) {
    let frame = markers == Markers::Frame;
    let any = world
        .try_resource::<super::EventRegistrations>()
        .is_some_and(|registrations| registrations.entries().iter().any(|e| e.remote));
    if !any {
        return;
    }
    let form_of = |entity: EntityId| crate::condition::entity_global_form_id(world, entity);
    let reference = |entity: EntityId| VmStored::Form(form_of(entity).unwrap_or(0));
    let mut relays: Vec<(u32, &'static str, Vec<VmStored>)> = Vec::new();
    if let Some(events) = world.query::<crate::ActivateEvent>().filter(|_| frame) {
        // (Acquired after `ActivateEvent`, the order of the delivery pass above.)
        let native = world.query::<crate::NativeActivation>();
        for (entity, event) in events.iter() {
            if native.as_ref().is_some_and(|marks| marks.get(entity).is_some()) {
                continue;
            }
            if let Some(form) = form_of(entity) {
                relays.push((form, "OnActivate", vec![reference(event.activator)]));
            }
        }
    }
    if let Some(events) = world.query::<crate::OnTriggerEnterEvent>().filter(|_| frame) {
        for (entity, event) in events.iter() {
            if let Some(form) = form_of(entity) {
                for &triggerer in &event.triggerers {
                    relays.push((form, "OnTriggerEnter", vec![reference(triggerer)]));
                }
            }
        }
    }
    if let Some(events) = world.query::<crate::OnDeathEvent>().filter(|_| frame) {
        for (entity, event) in events.iter() {
            if let Some(form) = form_of(entity) {
                relays.push((form, "OnDeath", vec![event.killer.map_or(VmStored::None, reference)]));
            }
        }
    }
    if let Some(events) = world.query::<crate::HitEvent>().filter(|_| !frame) {
        for (entity, hit) in events.iter() {
            if let Some(form) = form_of(entity) {
                relays.push((
                    form,
                    "OnHit",
                    vec![
                        reference(hit.aggressor),
                        VmStored::None,
                        VmStored::None,
                        VmStored::Bool(hit.power_attack),
                        VmStored::Bool(hit.sneak_attack),
                        VmStored::Bool(hit.bash_attack),
                        VmStored::Bool(hit.blocked),
                    ],
                ));
            }
        }
    }
    for (sender, event, args) in relays {
        super::events::relay_remote(world, sender, event, &args);
    }
}

/// #6706 — this subsystem's world setup, owned here instead of the crate's `register` hub.
pub(super) fn install_reference(world: &mut byroredux_core::ecs::World) {
    // M47.2 — what the reference scripts last saw of the actors (transient).
    world.init_resource::<ActorWatch>();
    // M47.2 — unload events awaiting their frame (transient).
    world.init_resource::<PendingUnloadDeliveries>();
}

#[cfg(test)]
mod delivered_event_list_tests {
    use super::*;

    /// #6158 — both public lists are built from the shared table; pin that the build kept
    /// their content and order (the checker walks them in order, so order is observable).
    #[test]
    fn the_reference_and_alias_lists_keep_their_order_and_differ_only_where_documented() {
        assert_eq!(
            DELIVERED_EVENTS,
            [
                "OnInit", "OnCellAttach", "OnLoad", "OnCellLoad", "OnActivate", "OnTriggerEnter", "OnHit",
                "OnEnterBleedout", "OnCombatStateChanged", "OnLocationChange", "OnDying", "OnDeath",
                "OnCellDetach", "OnUnload", "OnDestructionStageChanged", "OnTrapHit", "OnTrapHitStart",
                "OnTrapHitStop",
            ]
        );
        assert_eq!(
            crate::DELIVERED_ALIAS_EVENTS,
            [
                "OnInit", "OnAliasInit", "OnAliasShutdown", "OnCellAttach", "OnLoad", "OnCellLoad",
                "OnActivate", "OnTriggerEnter", "OnHit", "OnEnterBleedout", "OnCombatStateChanged",
                "OnLocationChange", "OnDying", "OnDeath", "OnCellDetach", "OnUnload",
            ]
        );
    }
}
