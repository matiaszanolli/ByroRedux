//! VATS mode machine (#6350) — the enter/exit transitions on the VATS
//! key edge, and (Phase 3c) the targeting scan + queue execution that
//! ride the same resource.
//!
//! The system runs in `Stage::Early` after `refresh_action_state_system`
//! (so this frame's `ActionState` edges are refreshed, #8041) and — like every
//! Early system — it runs even while the world is frozen: dt is a
//! parameter, not a precondition, the same property the loading cover's
//! debug drain already relies on.

use crate::components::{PlaybackStep, VatsCamera, VatsClock, VatsMode, VatsPlayback, VatsState};
use crate::interaction::ActionState;
use crate::interaction::InputAction::Vats;
use crate::systems::{player_can_act, PlayerEntity, PlayerMode};
use byroredux_core::character::VatsModel;
use byroredux_core::ecs::{EntityId, World};

/// Enter/exit VATS on the bound key's press edge.
///
/// Entry gates (each its own degraded "no", never a failure):
/// * a live [`VatsModel`] — non-Fallout loads never enter;
/// * `player_can_act` — a dead player, or none at all (fly-cam, tests);
/// * the scripting layer's `Control::Vats` domain enabled
///   (`InputEnableLayer`'s first reader — absent resource = enabled).
///
/// Exit clears the scan and queue; un-executed AP reservations are the
/// caller's to refund (Phase 3c's confirm path owns the spend).
pub(crate) fn vats_mode_system(world: &World, _dt: f32) {
    // #6625 — a player who died inside a VATS mode (a bleed-out, a hit before
    // confirm) leaves it: `vats_entry_refusal` only gates ENTERING, and the
    // frozen world would otherwise stay frozen under a dead player.
    if vats_active(world) && player_is_dead(world) {
        end_vats_for_world_change(world);
        return;
    }
    // A confirmed sequence plays out: the VATS key does not cancel it (its AP is already spent).
    if world.try_resource::<VatsState>().is_some_and(|vats| vats.mode == VatsMode::Playback) {
        return;
    }
    let pressed = world
        .try_resource::<ActionState>()
        .is_some_and(|actions| actions.was_pressed(Vats));
    if !pressed {
        return;
    }
    // Read-only mode check first, then drop the guard before the gate
    // checks: `player_can_act` itself reads `VatsState` (the VATS
    // suppression gate), and holding this write lock across it is the
    // same-thread deadlock the lock tracker exists to catch.
    let entering = world
        .try_resource::<VatsState>()
        .is_some_and(|vats| vats.mode == VatsMode::None);
    if !entering {
        if let Some(mut vats) = world.try_resource_mut::<VatsState>() {
            vats.exit_all();
        }
        return;
    }
    let _ = vats_enter(world);
}

/// Enter and scan through the same gates for the action binding and both consoles.
pub(crate) fn vats_enter(world: &World) -> Result<(), &'static str> {
    if vats_active(world) {
        return Ok(());
    }
    if let Some(reason) = vats_entry_refusal(world) {
        return Err(reason);
    }
    world.try_resource_mut::<VatsState>().ok_or("no VATS state (engine boot)")?.mode = VatsMode::TargetSelect;
    vats_scan(world);
    Ok(())
}

/// Whether the player entity carries `Dead`. A world with no player (fly-cam,
/// tests) is not dead.
fn player_is_dead(world: &World) -> bool {
    PlayerEntity::get(world).is_some_and(|player| world.get::<Dead>(player).is_some())
}

/// End any VATS mode because the session the targeting state names has
/// changed under it: an in-process save load, a cell transition (#6625), or
/// the player's death. `VatsState` is entity-keyed (targets and queue name the
/// outgoing cell's actors) and publishes a zero world time scale while a mode
/// is active, so leaving it would freeze the new world and let a confirm
/// charge AP for the stale queue. Nothing is charged here: AP is spent only by
/// [`vats_confirm`]. `roll_state` is kept, so the replayable die sequence is
/// unaffected. Idempotent.
pub(crate) fn end_vats_for_world_change(world: &World) {
    if let Some(mut vats) = world.try_resource_mut::<VatsState>() {
        vats.exit_all();
        vats.sequence_targets.clear();
    }
}

/// Why VATS cannot be entered right now, or `None` when it can: the one list
/// of entry gates the key ([`vats_mode_system`]) and `vats.enter` share, so
/// the two cannot drift apart (#6469). The caller has already read the mode.
pub(crate) fn vats_entry_refusal(world: &World) -> Option<&'static str> {
    if world.try_resource::<VatsModel>().is_none() {
        return Some("no VATS tuning (non-Fallout load?)");
    }
    if !player_can_act(world) {
        return Some("player cannot act");
    }
    if world
        .try_resource::<PlayerMode>()
        .is_none_or(|mode| *mode == PlayerMode::FlyCam)
    {
        return Some("no player body (fly-cam)");
    }
    if !control_vats_enabled(world) {
        return Some("the VATS control is disabled");
    }
    None
}

/// The `Control::Vats` input-enable domain — the first reader of the
/// domain the scripting crate has tracked since it was written
/// (`input_layers.rs`: "VATS … answer the Is…Enabled queries; nothing
/// reads them yet"). Absent layer resource or absent layer stack
/// defaults to enabled.
fn control_vats_enabled(world: &World) -> bool {
    world
        .try_resource::<byroredux_scripting::input_layers::InputLayers>()
        .is_none_or(|layers| layers.enabled(byroredux_scripting::input_layers::Control::Vats))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::VatsMode;
    use crate::components::InputState;
    use crate::interaction::{refresh_action_state, ActionBindings};
    use crate::systems::PlayerEntity;
    use byroredux_core::ecs::components::Dead;
    use byroredux_scripting::input_layers::{Control, InputLayers};
    use winit::keyboard::KeyCode;

    fn armed_world() -> World {
        let mut world = World::new();
        world.insert_resource(InputState::default());
        world.insert_resource(ActionBindings::default());
        world.insert_resource(ActionState::default());
        world.insert_resource(VatsState::default());
        world.insert_resource(VatsModel::FALLOUT3);
        world.insert_resource(PlayerMode::Character);
        let player = world.spawn();
        world.insert_resource(PlayerEntity(Some(player)));
        world
    }

    fn press_vats(world: &World) {
        world
            .resource_mut::<InputState>()
            .keys_held
            .insert(KeyCode::KeyV);
        refresh_action_state(world);
    }

    fn release_all(world: &World) {
        world.resource_mut::<InputState>().keys_held.clear();
        refresh_action_state(world);
    }

    /// A confirmed sequence plays out: its AP is spent, so the VATS key does not cancel it.
    #[test]
    fn the_vats_key_does_not_cancel_playback() {
        let world = armed_world();
        {
            let mut vats = world.resource_mut::<VatsState>();
            vats.mode = VatsMode::Playback;
            vats.playback = Some(VatsPlayback::new(Vec::new()));
        }
        press_vats(&world);
        vats_mode_system(&world, 0.0);
        let vats = world.resource::<VatsState>();
        assert_eq!(vats.mode, VatsMode::Playback);
        assert!(vats.playback.is_some());
    }

    #[test]
    fn vats_key_enters_and_exits_target_select() {
        let world = armed_world();
        assert_eq!(
            world.resource::<VatsState>().mode,
            VatsMode::None,
            "idle state"
        );
        assert_eq!(world.resource::<VatsState>().world_time_scale(), 1.0);

        press_vats(&world);
        vats_mode_system(&world, 0.0);
        let vats = world.resource::<VatsState>();
        assert_eq!(vats.mode, VatsMode::TargetSelect);
        // The published world time scale: FO3/FNV freeze solid.
        assert_eq!(vats.world_time_scale(), 0.0);
        // Normal player input is suppressed while targeting.
        assert!(!crate::systems::player_can_act(&world));
        drop(vats);

        // Release, press again: exit restores the running world.
        release_all(&world);
        press_vats(&world);
        vats_mode_system(&world, 0.0);
        let vats = world.resource::<VatsState>();
        assert_eq!(vats.mode, VatsMode::None);
        assert_eq!(vats.world_time_scale(), 1.0);
        assert!(crate::systems::player_can_act(&world));
    }

    #[test]
    fn entry_refuses_without_a_model_a_live_player_or_on_foot() {
        // No VatsModel (a non-Fallout load): never enters.
        let mut world = armed_world();
        world.remove_resource::<VatsModel>();
        press_vats(&world);
        vats_mode_system(&world, 0.0);
        assert_eq!(world.resource::<VatsState>().mode, VatsMode::None);

        // Dead player: no.
        let mut world = armed_world();
        let player = world.resource::<PlayerEntity>().0.unwrap();
        world.insert(player, Dead);
        press_vats(&world);
        vats_mode_system(&world, 0.0);
        assert_eq!(world.resource::<VatsState>().mode, VatsMode::None);

        // Fly-cam: no.
        let mut world = armed_world();
        world.remove_resource::<PlayerMode>();
        world.insert_resource(PlayerMode::FlyCam);
        press_vats(&world);
        vats_mode_system(&world, 0.0);
        assert_eq!(world.resource::<VatsState>().mode, VatsMode::None);
    }

    /// A VATS session with a scan and a confirmed-but-unexecuted queue naming entities of the
    /// current cell, as it stands when the session ends under it.
    fn vats_with_a_stale_queue(world: &World) {
        let part = VatsTargetPart {
            entity: EntityId::from(9u32),
            part_index: 0,
            part_name: "Torso".into(),
            anchor: None,
            hit_chance: 50.0,
            ap_cost: 20.0,
            damage_mult: 1.0,
            body_location: Some(0),
            limb_actor_value: 255,
        };
        let mut vats = world.resource_mut::<VatsState>();
        vats.mode = VatsMode::TargetSelect;
        vats.targets = vec![part.clone()];
        vats.queue = vec![part];
        vats.ap_reserved = 20.0;
        vats.roll_state = 0xDEAD_BEEF;
    }

    fn assert_vats_ended(world: &World) {
        let vats = world.resource::<VatsState>();
        assert_eq!(vats.mode, VatsMode::None, "the mode ends");
        assert!(vats.targets.is_empty() && vats.queue.is_empty(), "the stale entity lists are dropped");
        assert_eq!(vats.ap_reserved, 0.0, "the reservation is dropped, not charged");
        assert_eq!(vats.world_time_scale(), 1.0, "the world is not left frozen");
        assert_eq!(vats.roll_state, 0xDEAD_BEEF, "the replayable die sequence is kept");
        drop(vats);
        assert!(!vats_confirm(world), "nothing is left to confirm, so no AP can be charged for it");
    }

    /// #6625 — player death while in a VATS mode ends it. Entry already refuses a dead player;
    /// nothing used to look after entry.
    #[test]
    fn player_death_ends_vats_mode() {
        let mut world = armed_world();
        vats_with_a_stale_queue(&world);
        // Alive: the per-frame system leaves the mode alone.
        vats_mode_system(&world, 0.0);
        assert_eq!(world.resource::<VatsState>().mode, VatsMode::TargetSelect);

        let player = world.resource::<PlayerEntity>().0.unwrap();
        world.insert(player, Dead);
        vats_mode_system(&world, 0.0);
        assert_vats_ended(&world);
    }

    /// #6625 — a cell transition ends the mode. The dispatch point is `App::step_cell_transition`
    /// (it needs a window and a device), so this pins the helper it calls and, by source scan,
    /// that the call precedes the destination dispatch.
    #[test]
    fn a_cell_transition_ends_vats_mode() {
        let world = armed_world();
        vats_with_a_stale_queue(&world);
        end_vats_for_world_change(&world);
        assert_vats_ended(&world);
        end_vats_for_world_change(&world); // idempotent
        assert_vats_ended(&world);

        let step = byroredux_core::source_scan::production_text(include_str!("../app_step.rs"));
        let start = step.find("pub(crate) fn step_cell_transition(").expect("step_cell_transition");
        let body = &step[start..];
        let ends = body
            .find("crate::systems::vats::end_vats_for_world_change(&self.world)")
            .expect("step_cell_transition must end VATS mode (#6625)");
        let dispatch = body.find("self.loading_screen.begin(").expect("the destination dispatch");
        assert!(ends < dispatch, "VATS must end before the destination dispatches");
    }

    /// #6625 — an in-process save load ends the mode through the same helper (#6508 pins the
    /// resulting state in `live_reload_tests`; this pins that it is the shared entry point).
    #[test]
    fn a_save_load_ends_vats_mode_through_the_shared_helper() {
        let load = byroredux_core::source_scan::production_text(include_str!("../save_io/live_load.rs"));
        assert!(load.contains("crate::systems::vats::end_vats_for_world_change(world)"));
    }

    /// #6350 — the first reader of the `Control::Vats` input-enable
    /// domain: a Papyrus layer that disables VATS blocks entry, and an
    /// absent layer resource defaults to enabled.
    #[test]
    fn entry_honours_the_vats_control_domain() {
        let mut world = armed_world();
        let mut layers = InputLayers::default();
        let layer = layers.create();
        layers.set_enabled(layer, Control::Vats, false);
        world.insert_resource(layers);
        press_vats(&world);
        vats_mode_system(&world, 0.0);
        assert_eq!(world.resource::<VatsState>().mode, VatsMode::None);

        // Re-enable through the layer: entry works again.
        let mut layers = world.resource_mut::<InputLayers>();
        layers.set_enabled(layer, Control::Vats, true);
        drop(layers);
        release_all(&world);
        press_vats(&world);
        vats_mode_system(&world, 0.0);
        assert_eq!(world.resource::<VatsState>().mode, VatsMode::TargetSelect);
    }

    /// #6469 — the key and `vats.enter` share one gate list, so each reason the key refuses for is a
    /// reason the console refuses for too (it used to skip the fly-cam and control-domain gates).
    #[test]
    fn the_entry_refusal_covers_every_gate_the_key_applies() {
        assert_eq!(vats_entry_refusal(&armed_world()), None);

        let mut world = armed_world();
        world.remove_resource::<VatsModel>();
        assert!(vats_entry_refusal(&world).is_some_and(|why| why.contains("tuning")));

        let mut world = armed_world();
        let player = world.resource::<PlayerEntity>().0.unwrap();
        world.insert(player, Dead);
        assert!(vats_entry_refusal(&world).is_some_and(|why| why.contains("cannot act")));

        let mut world = armed_world();
        world.remove_resource::<PlayerMode>();
        world.insert_resource(PlayerMode::FlyCam);
        assert!(vats_entry_refusal(&world).is_some_and(|why| why.contains("fly-cam")));

        let mut world = armed_world();
        let mut layers = InputLayers::default();
        let layer = layers.create();
        layers.set_enabled(layer, Control::Vats, false);
        world.insert_resource(layers);
        assert!(vats_entry_refusal(&world).is_some_and(|why| why.contains("disabled")));
    }
}

// ── Phase 3c: the targeting scan, the queue, and execution ──────────

use crate::components::LoadedCellIndex;
use crate::components::VatsTargetPart;
use crate::interaction::camera_ray;
use byroredux_core::character::VatsHitInput;
use byroredux_core::ecs::components::{
    ActorValues, ActorVitals, CreatureActor, Dead, EquippedWeapon, FormIdComponent,
    GlobalTransform,
};
use byroredux_core::math::Vec3;
use byroredux_plugin::esm::records::{BptdPart, DEFAULT_BODY_PART_DATA, ItemKind};
use byroredux_physics::RigidBodyHandle;
use byroredux_scripting::vats_context::VatsSides;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Head-height offset above an actor root (Bethesda units).
const EYE_HEIGHT_BU: f32 = 64.0;

/// The skill value [`VatsModel::to_hit_chance`] treats as neutral
/// (`skill_term = 1 + (skill/100 - 0.5)` is 1.0 at 50).
const NEUTRAL_SKILL: f32 = 50.0;

/// The per-part occlusion fan: the part's visible fraction is sampled by
/// three rays across its vertical extent (centre ± 18 BU ≈ a limb's
/// scale on a humanoid). Not yet the full projected-area integration
/// `fVATSScreenPercentFactor` describes — `VatsHitInput::screen_percent`
/// (0..=1) is the refinement seam, and the smoke gate's plumbing-scope
/// note says exactly that.
const PART_FAN_OFFSETS: [f32; 3] = [0.0, 18.0, -18.0];

/// The player's weapon inputs, snapshotted once per scan/confirm —
/// every number straight from the load order's records.
struct VatsWeapon {
    base_to_hit: f32,
    ap_cost: f32,
    /// The AVIF of the skill the weapon uses; `None` when the load order does not name one.
    skill_form: Option<u32>,
}

fn resolve_weapon(
    world: &World,
    index: &byroredux_plugin::esm::records::EsmIndex,
    player: EntityId,
) -> Option<VatsWeapon> {
    let base_form_id = world.get::<EquippedWeapon>(player)?.base_form_id;
    let ItemKind::Weapon {
        ap_cost,
        vats_base_to_hit,
        skill_actor_value,
        ..
    } = &index.items.get(&base_form_id)?.kind
    else {
        return None;
    };
    // The weapon's regular cost is DNAM@68 (`ap_cost`); a weapon that authors none falls to
    // the per-anim-type standard (pistol for this gate — the anim-type mapping is Phase-4
    // polish). The `VATS` sub-record's AP is the melee special attack's (#6450), not this
    // attack's, so it is never charged here.
    let base_ap = if *ap_cost > 0.0 { *ap_cost } else { world.resource::<VatsModel>().ap.attack_pistol };
    let ap_cost = byroredux_scripting::perk_entry_points::compose_action_points(
        world,
        player,
        byroredux_scripting::perk_entry_points::PerkCalculation::VatsActionPointCost,
        base_ap,
    );
    Some(VatsWeapon {
        base_to_hit: *vats_base_to_hit,
        ap_cost,
        // `DNAM`'s skill is an actor-value code; `ActorValues` is keyed by the code's AVIF.
        skill_form: skill_actor_value.and_then(|code| {
            byroredux_scripting::obscript_actor_values::actor_value_form(world, code as f32)
        }),
    })
}

/// Whether the actor is a creature, and the `CREA.PNAM` body-part-data form its limb table is linked by (`None`
/// for a humanoid, which resolves through the engine-reserved default record). The index maps key on the remapped
/// global form id; the runtime FormId resolves through the pool (`FormIdPool::local_of`).
fn actor_limb_source(
    world: &World,
    index: &byroredux_plugin::esm::records::EsmIndex,
    entity: EntityId,
    form_id: byroredux_core::form_id::FormId,
) -> (bool, Option<u32>) {
    let is_creature = world.get::<CreatureActor>(entity).is_some();
    let global_form = world
        .try_resource::<byroredux_core::form_id::FormIdPool>()
        .and_then(|pool| pool.local_of(form_id));
    let body_form = if is_creature {
        global_form.and_then(|form| index.creatures.get(&form).and_then(|r| r.body_part_form))
    } else {
        None
    };
    (is_creature, body_form)
}

/// One body part of an actor's limb table and the limb-condition value it names (`vats.limbs`, VATS-LIMB-001).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LimbRow {
    pub(crate) name: String,
    /// `BPND` @5, the body location.
    pub(crate) body_location: u8,
    /// `BPND` @0, the damage multiplier.
    pub(crate) damage_mult: f32,
    /// The limb-condition value the part names: `None` when the part names none (`255`), the load order has no
    /// such actor value, or the actor does not carry it.
    pub(crate) condition: Option<f32>,
}

impl LimbRow {
    /// Crippled when the condition is present and at or below zero (GECK *GetVATSValue*).
    pub(crate) fn crippled(&self) -> bool {
        self.condition.is_some_and(|value| value <= 0.0)
    }
}

/// What `vats.limbs` reports for one actor.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LimbReport {
    /// Where the limb table came from, or why it did not resolve.
    pub(crate) table: String,
    /// The table's parts, empty when it did not resolve (the scan then degrades to one implicit Body part).
    pub(crate) rows: Vec<LimbRow>,
}

/// The FO3/FNV actor-value enum range the `BPND` limb-condition byte uses (`25..=31`, Perception ... Brain) and
/// the condition values it names, in the enum's order.
fn limb_condition_name(av_enum: u8) -> Option<&'static str> {
    byroredux_plugin::consumables::BODY_CONDITION_VALUES.get(usize::from(av_enum.checked_sub(25)?)).copied()
}

/// Report an actor's limb table and the condition value each part names (VATS-LIMB-001, §6 row 4): `None` when
/// the entity is not an actor with a form id or no record index is loaded. An actor whose table did not resolve
/// reports so in `table` with no rows - the metric of how many actors lose limb targeting.
pub(crate) fn limb_report(world: &World, entity: EntityId) -> Option<LimbReport> {
    let index = world.try_resource::<LoadedCellIndex>().map(|idx| Arc::clone(&idx.0))?;
    world.get::<ActorVitals>(entity)?;
    let form_id = world.get::<FormIdComponent>(entity).map(|form| form.0)?;
    let (is_creature, body_form) = actor_limb_source(world, &index, entity, form_id);
    let Some(parts) = resolve_limb_table(&index, body_form, is_creature) else {
        return Some(LimbReport {
            table: "unresolved (the scan degrades to one implicit Body part)".into(),
            rows: Vec::new(),
        });
    };
    let table = match body_form.filter(|_| is_creature) {
        Some(form) => format!("creature body-part data {form:08X}"),
        None => "DefaultBodyPartData".into(),
    };
    let values = world.get::<ActorValues>(entity);
    let rows = parts
        .iter()
        .map(|part| LimbRow {
            name: part.name.clone(),
            body_location: part.part_type,
            damage_mult: part.damage_mult,
            condition: limb_condition_name(part.actor_value)
                .and_then(|name| index.actor_value_form_id(name))
                .and_then(|avif| values.as_ref().and_then(|values| values.get(avif)))
                .map(|value| value.current()),
        })
        .collect();
    Some(LimbReport { table, rows })
}

/// Resolve an actor's limb table: `CREA.PNAM` for creatures, the
/// engine-reserved `DefaultBodyPartData` slot for humanoids, and `None`
/// when neither resolves — the caller then degrades to the implicit
/// single-part table (#6350's rule: a modded load order must never fail
/// the scan, it must degrade).
fn resolve_limb_table(
    index: &byroredux_plugin::esm::records::EsmIndex,
    body_form: Option<u32>,
    is_creature: bool,
) -> Option<&[BptdPart]> {
    let slot = body_form
        .filter(|_| is_creature)
        .unwrap_or(DEFAULT_BODY_PART_DATA);
    index
        .body_parts
        .get(&slot)
        .map(|bptd| bptd.parts.as_slice())
        .filter(|parts| !parts.is_empty())
}

/// A part's first-shot chance after the player's *Calculate To Hit Chance* perk entries (FO3 / FNV hook 8, the
/// perk PRD's §10 Q6; `vats.status` shows the composed chance, VATS-PERK-003), held to `fVATSMaxChance` again. A
/// chance the model zeroed (out of engage range) stays zero: that is a gate, and a perk's additive entry must not
/// reopen it. The model caps at the maximum after its own steps; whether the original caps again after the perk
/// is not sourced, and a displayed chance above the setting that names the maximum would be a worse guess.
fn perk_hit_chance(world: &World, player: EntityId, target: EntityId, model: &VatsModel, chance: f32) -> f32 {
    if chance <= 0.0 {
        return chance;
    }
    byroredux_scripting::perk_entry_points::compose_vats_hit_chance(world, player, target, chance)
        .clamp(0.0, model.max_chance)
}

/// Run the targeting scan: every living actor inside the engage
/// distance contributes its limb table's parts, each priced through
/// [`VatsModel::to_hit_chance`] with the equipped weapon. Ranged
/// weapons only for this gate — melee's reach/warp dialect is a
/// follow-up lane; with no weapon at all the scan yields empty and the
/// mode exits cleanly.
pub(crate) fn vats_scan(world: &World) {
    if let Some(mut vats) = world.try_resource_mut::<VatsState>() {
        vats.targets.clear();
        vats.menu_feed = None;
    }
    let Some(model) = world.try_resource::<VatsModel>().map(|model| *model) else {
        return;
    };
    let Some(index) = world
        .try_resource::<LoadedCellIndex>()
        .map(|loaded| Arc::clone(&loaded.0))
    else {
        return;
    };
    let Some(player) = PlayerEntity::get(world) else {
        return;
    };
    let Some((eye, _aim)) = camera_ray(world) else {
        return;
    };
    // No equipped weapon -> nothing to price (and no AP cost to charge):
    // the scan yields empty and the mode exits cleanly. Pricing a
    // weaponless part at `f32::MAX` AP once let one queued shot drive the
    // pool to -3.4e38 (#6422).
    let Some(weapon) = resolve_weapon(world, &index, player) else {
        return;
    };
    // A weapon that names no skill is priced at the neutral skill, not at the
    // absent-AV default 0 — which would read as "unskilled" and halve the
    // chance. A skill the player does not carry keeps the neutral value too —
    // whether the `ActorValues` component is absent altogether or merely lacks
    // that entry (`ActorValues::current` reads 0.0 for an absent entry, so the
    // entry is looked up, #6441). A carried skill that really is 0 stays 0.
    let skill = weapon
        .skill_form
        .and_then(|form| {
            world
                .get::<ActorValues>(player)
                .and_then(|avs| avs.get(form).map(|av| av.current()))
        })
        .unwrap_or(NEUTRAL_SKILL);
    let excluded_body = world
        .query::<byroredux_physics::RapierHandles>()
        .and_then(|handles| handles.get(player).map(|h| h.body));

    let mut targets = Vec::<VatsTargetPart>::new();
    let mut group_rows = HashMap::new();
    // #6444 — gather the candidates and drop the `GlobalTransform` guard
    // before pricing anything (the #5954 gather-then-filter pattern). Holding
    // it across the loop took `ActorVitals`, `RapierHandles`, the pools and a
    // second `GlobalTransform` read under it, closing the existing
    // `ActorVitals -> RapierHandles -> GlobalTransform` chain.
    let candidates: Vec<(EntityId, Vec3)> = {
        let Some(actors) = world.query::<GlobalTransform>() else {
            return;
        };
        actors.iter().map(|(entity, transform)| (entity, transform.translation)).collect()
    };
    // Built once per scan, not once per priced part.
    let bodies_by_target = target_bodies_by_owner(world);
    for (entity, translation) in candidates {
        // Actor-ness is the vitals marker; the form id reaches the
        // creature's PNAM limb-table link. Single-component queries +
        // `world.get` per the #4104 house pattern.
        if world.get::<ActorVitals>(entity).is_none() {
            continue;
        }
        let Some(form_id) = world.get::<FormIdComponent>(entity).map(|form| form.0) else {
            continue;
        };
        if entity == player || world.get::<Dead>(entity).is_some() {
            continue;
        }
        let center = translation + Vec3::Y * EYE_HEIGHT_BU;
        let center_distance = (center - eye).length();
        if center_distance > model.max_engage_distance {
            continue;
        }
        let (is_creature, body_form) = actor_limb_source(world, &index, entity, form_id);
        let base_to_hit = weapon.base_to_hit;
        let ap_cost = weapon.ap_cost;
        match resolve_limb_table(&index, body_form, is_creature) {
            Some(parts) => {
                for (part_index, part) in parts.iter().enumerate() {
                    let position =
                        bone_position(world, entity, &part.vats_target_node).unwrap_or(center);
                    let distance = (position - eye).length();
                    if distance > model.max_engage_distance {
                        continue;
                    }
                    let hit_chance = perk_hit_chance(
                        world,
                        player,
                        entity,
                        &model,
                        model.to_hit_chance(VatsHitInput {
                            weapon_base_to_hit: base_to_hit,
                            part_to_hit: part.to_hit_chance as f32,
                            distance,
                            skill,
                            screen_percent: visible_fraction(
                                world, &bodies_by_target, eye, position, entity, excluded_body,
                            ),
                            // Always the first shot here: the Concentrated Fire step is
                            // the *perk's* bonus (GECK iVATSConcentratedFireBonus), and
                            // which shot a part is depends on what is already queued, so
                            // `vats_queue_part` prices each repeat (#6422).
                            concentrated_shot: 1,
                        }),
                    );
                    let priced = VatsTargetPart {
                        entity,
                        part_index,
                        part_name: part.name.clone(),
                        hit_chance,
                        ap_cost,
                        damage_mult: part.damage_mult,
                        body_location: Some(part.part_type),
                        limb_actor_value: part.actor_value,
                        anchor: Some(position),
                    };
                    // One entry per limb-condition value. Use the best shot
                    // among its parts so cover over one part leaves the other
                    // available. Ties preserve authored order.
                    if part.actor_value != u8::MAX {
                        let row = group_rows.entry((entity, part.actor_value)).or_insert(targets.len());
                        if let Some(current) = targets.get_mut(*row) {
                            if priced.hit_chance > current.hit_chance {
                                *current = priced;
                            }
                            continue;
                        }
                    }
                    targets.push(priced);
                }
            }
            None => {
                // Degraded: no resolvable limb table -> one implicit
                // whole-body part at the default profile.
                targets.push(VatsTargetPart {
                    entity,
                    part_index: usize::MAX,
                    part_name: "Body".to_string(),
                    hit_chance: perk_hit_chance(
                        world,
                        player,
                        entity,
                        &model,
                        model.to_hit_chance(VatsHitInput {
                            weapon_base_to_hit: base_to_hit,
                            part_to_hit: 100.0,
                            distance: center_distance,
                            skill,
                            screen_percent: visible_fraction(
                                world, &bodies_by_target, eye, center, entity, excluded_body,
                            ),
                            concentrated_shot: 1,
                        }),
                    ),
                    ap_cost,
                    damage_mult: VatsTargetPart::NO_LIMB_DATA.0,
                    body_location: VatsTargetPart::NO_LIMB_DATA.1,
                    limb_actor_value: VatsTargetPart::NO_LIMB_DATA.2,
                    anchor: Some(center),
                });
            }
        }
    }
    if let Some(mut vats) = world.try_resource_mut::<VatsState>() {
        vats.targets = targets;
    }
}

/// A bone's world position through the actor's subtree name map. `None`
/// when the skeleton carries no such node — the part falls back to the
/// actor's centre.
fn bone_position(world: &World, actor: EntityId, node: &str) -> Option<Vec3> {
    let key = world
        .try_resource::<byroredux_core::string::StringPool>()
        .and_then(|pool| pool.get(node))?;
    let bone = world
        .try_resource::<crate::components::SubtreeCache>()
        .and_then(|subtrees| subtrees.map.get(&actor)?.get(&key).copied())?;
    world.get::<GlobalTransform>(bone).map(|t| t.translation)
}

/// Every actor-collider body, grouped by the actor it belongs to (#6444): the
/// bodies a ray may touch without counting as cover. Built once per scan from the
/// sparse `ActorColliderOwner` column (ragdoll bodies only), then one
/// `RapierHandles` lookup per owned collider, instead of walking every physics
/// entity the world registered, statics included (#6484). Each guard is dropped
/// before the next lookup, so no two component locks are held together.
fn target_bodies_by_owner(world: &World) -> HashMap<EntityId, HashSet<RigidBodyHandle>> {
    let owned: Vec<(EntityId, EntityId)> = world
        .query::<byroredux_physics::ActorColliderOwner>()
        .map(|owners| owners.iter().map(|(collider, owner)| (collider, owner.0)).collect())
        .unwrap_or_default();
    group_bodies_by_target(owned.into_iter().filter_map(|(collider, target)| {
        let body = world.get::<byroredux_physics::RapierHandles>(collider)?.body;
        Some((target, body))
    }))
}

/// Collect `(actor, body)` pairs into each actor's body set.
fn group_bodies_by_target(
    pairs: impl IntoIterator<Item = (EntityId, RigidBodyHandle)>,
) -> HashMap<EntityId, HashSet<RigidBodyHandle>> {
    let mut by_target: HashMap<EntityId, HashSet<RigidBodyHandle>> = HashMap::new();
    for (target, body) in pairs {
        by_target.entry(target).or_default().insert(body);
    }
    by_target
}

/// The fraction of a part's occlusion fan that reaches the target
/// unobstructed: partial cover degrades the chance instead of gating
/// it (the area-not-point rule; see `PART_FAN_OFFSETS`). A ray is
/// blocked when it stops short on a body that is not the target's own
/// (`bodies_by_target`, from [`target_bodies_by_owner`]).
fn visible_fraction(
    world: &World,
    bodies_by_target: &HashMap<EntityId, HashSet<RigidBodyHandle>>,
    eye: Vec3,
    target_point: Vec3,
    target: EntityId,
    excluded_body: Option<RigidBodyHandle>,
) -> f32 {
    let Some(physics) = world.try_resource::<byroredux_physics::PhysicsWorld>() else {
        return 1.0;
    };
    let empty = HashSet::new();
    let target_bodies = bodies_by_target.get(&target).unwrap_or(&empty);
    let mut visible = 0usize;
    for offset in PART_FAN_OFFSETS {
        let point = target_point + Vec3::Y * offset;
        let delta = point - eye;
        let dist = delta.length();
        let dir = delta.normalize_or_zero();
        let blocked = physics
            .cast_ray(eye, dir, dist, excluded_body)
            .is_some_and(|hit| {
                hit.distance < dist - 1.0
                    && !hit.body.is_some_and(|body| target_bodies.contains(&body))
            });
        if !blocked {
            visible += 1;
        }
    }
    visible as f32 / PART_FAN_OFFSETS.len() as f32
}

/// Why [`vats_queue_part`] declined a part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum VatsQueueRefusal {
    /// The scan no longer lists that (entity, part).
    PartGone,
    /// The queue's total AP would exceed what the player has.
    NotEnoughAp { needed: f32, available: f32 },
    /// VATS is not active: nothing to queue into (#6469).
    NotInVats,
}

/// Whether any VATS mode is up.
pub(crate) fn vats_active(world: &World) -> bool {
    world
        .try_resource::<VatsState>()
        .is_some_and(|vats| vats.mode != VatsMode::None)
}

/// The player's ActionPoints AVIF and its current value, when the player
/// carries the pool. `None` on a load order that resolves no AP AVIF or a
/// player without the stamped pool — VATS then has no AP economy to
/// enforce (the degraded rule: a modded load order must never fail the
/// mode, it degrades).
pub(crate) fn player_ap(world: &World) -> Option<(u32, f32)> {
    let player = PlayerEntity::get(world)?;
    let avif = world
        .try_resource::<LoadedCellIndex>()
        .and_then(|index| index.0.actor_value_form_id("ActionPoints"))?;
    let avs = world.get::<ActorValues>(player)?;
    avs.get(avif).map(|_| (avif, avs.current(avif)))
}

pub(crate) fn pool_regen_tick_system(world: &World, dt: f32) {
    use byroredux_scripting::perk_entry_points::{PerkCalculation, compose_action_points};

    byroredux_core::character::regen::pool_regen_tick_with_player_ap_rate(world, dt, |rate| {
        let player = PlayerEntity::get(world)?;
        Some((player, compose_action_points(world, player, PerkCalculation::ActionPointRegen, rate)))
    });
}

/// Whether `needed` AP exceeds `available`. NaN counts as unaffordable.
fn exceeds_ap(needed: f32, available: f32) -> bool {
    needed.is_nan() || needed > available
}

/// A queued part's chance for its `prior_shots + 1`-th shot with Concentrated Fire: the model adds
/// the bonus per earlier shot after every other step and caps at `fVATSMaxChance`, so the first
/// shot's (already capped) chance plus the bonus, capped again, is exactly what the model gives.
fn concentrated_repeat_chance(first_shot: f32, prior_shots: usize, model: &VatsModel) -> f32 {
    (first_shot + model.concentrated_fire_bonus * prior_shots as f32).clamp(0.0, model.max_chance)
}

/// Queue one part (by entity + part index). The AP reservation
/// accumulates; the spend happens on confirm. A part the player cannot
/// pay for on top of what is already reserved is refused (vanilla: the
/// queue ends where the AP does).
pub(crate) fn vats_queue_part(
    world: &World,
    entity: EntityId,
    part_index: usize,
) -> Result<(), VatsQueueRefusal> {
    if !vats_active(world) {
        return Err(VatsQueueRefusal::NotInVats);
    }
    let Some(part) = world
        .try_resource::<VatsState>()
        .and_then(|vats| {
            vats.targets
                .iter()
                .find(|t| t.entity == entity && t.part_index == part_index)
                .cloned()
        })
    else {
        return Err(VatsQueueRefusal::PartGone);
    };
    // Concentrated Fire (#6422): with the perk, each further shot at a part that is already
    // queued gains `iVATSConcentratedFireBonus` per earlier shot. The chance is priced here,
    // where the repeat count is known, so the queue shows what confirm will roll.
    let mut part = part;
    let prior_shots = world.try_resource::<VatsState>().map_or(0, |vats| {
        vats.queue.iter().filter(|q| {
            q.entity == entity && (q.part_index == part_index
                || (part.limb_actor_value != u8::MAX && q.limb_actor_value == part.limb_actor_value))
        }).count()
    });
    if prior_shots > 0 {
        let perk = PlayerEntity::get(world).is_some_and(|player| {
            byroredux_scripting::perk_entry_points::has_concentrated_fire(world, player)
        });
        if let (true, Some(model)) = (perk, world.try_resource::<VatsModel>()) {
            part.hit_chance = concentrated_repeat_chance(part.hit_chance, prior_shots, &model);
        }
    }
    let reserved = world
        .try_resource::<VatsState>()
        .map_or(0.0, |vats| vats.ap_reserved);
    let needed = reserved + part.ap_cost;
    if let Some((_, available)) = player_ap(world)
        && exceeds_ap(needed, available) {
            return Err(VatsQueueRefusal::NotEnoughAp { needed, available });
        }
    if let Some(mut vats) = world.try_resource_mut::<VatsState>() {
        vats.ap_reserved = needed;
        vats.queue.push(part);
        vats.menu_feed = None;
    }
    Ok(())
}

/// Confirm the queue: charge the reserved AP and hand the queue to playback (VATS-PLAY-001). The attacks do not
/// roll or land here: [`vats_playback_system`] lands them one at a time (VATS-PLAY-002), so a confirm changes the
/// mode and the AP and nothing else. The die roll is a session-deterministic LCG (`VatsState::roll_state`) so gates
/// and tests can rely on it.
pub(crate) fn vats_confirm(world: &World) -> bool {
    if !vats_active(world) {
        return false;
    }
    // Playback is not re-confirmable: the queue it plays is already paid for.
    if world.try_resource::<VatsState>().is_some_and(|vats| vats.mode == VatsMode::Playback) {
        return false;
    }
    let (queue, reserved) = world
        .try_resource::<VatsState>()
        .map(|vats| (vats.queue.clone(), vats.ap_reserved))
        .unwrap_or_default();
    if queue.is_empty() {
        return false;
    }
    let Some(player) = PlayerEntity::get(world) else {
        return false;
    };

    // Charge the reserved AP (vanilla charges the queue on confirm). The
    // queue was gated at queue time and the world is frozen while VATS is
    // up, but the pool is re-read here so a stale or hand-built
    // reservation can never overdraw it.
    let ap = player_ap(world);
    if let Some((_, available)) = ap
        && exceeds_ap(reserved, available) {
            return false;
        }
    if let (Some((ap_avif, _)), Some(mut avs_q)) = (ap, world.query_mut::<ActorValues>())
        && let Some(avs) = avs_q.get_mut(player) {
            avs.apply_damage(ap_avif, reserved.max(0.0));
        }

    if let Some(mut vats) = world.try_resource_mut::<VatsState>() {
        // The scan and the queue are spent; the reservation is now a charge, not a hold.
        vats.targets.clear();
        vats.queue.clear();
        vats.menu_feed = None;
        vats.ap_reserved = 0.0;
        vats.sequence_targets.clear();
        vats.mode = VatsMode::Playback;
        vats.playback = Some(VatsPlayback::new(queue));
    }
    true
}

/// The player's weapon's authored VATS damage multiplier (1.0 where the record carries none).
fn equipped_weapon_vats_mult(world: &World, player: EntityId) -> f32 {
    world
        .get::<EquippedWeapon>(player)
        .and_then(|weapon| {
            let index = world.try_resource::<LoadedCellIndex>()?;
            match &index.items.get(&weapon.base_form_id)?.kind {
                ItemKind::Weapon { vats, .. } => Some(
                    vats.filter(|v| v.damage_mult > 0.0)
                        .map(|v| v.damage_mult)
                        .unwrap_or(1.0),
                ),
                _ => None,
            }
        })
        .unwrap_or(1.0)
}

/// Roll one playback attack against its chance (VATS-PLAY-002): `true` when it lands. Advances the session's
/// deterministic die.
fn roll_attack(world: &World, attack: &VatsTargetPart) -> bool {
    let Some(mut vats) = world.try_resource_mut::<VatsState>() else {
        return false;
    };
    vats.roll_state = vats.roll_state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let roll = (vats.roll_state >> 16) as f32 / 65_536.0 * 100.0;
    roll < attack.hit_chance.clamp(0.0, 100.0)
}

/// VATS-PLAY-008 — an automatic weapon's queued attack is a burst: the rounds it fires and the seconds it fires
/// them for. `None` for any other weapon, which fires once.
///
/// The seconds are `fVATSShotBurstTime`, or `fVATSShotLongBurstTime` for a "Long Burst" weapon; the GECK *VATS
/// Settings* page says they determine the number of shots. Taking that number as seconds times the weapon's
/// "Attack Shots/Sec", rounded down and at least one, with each round rolled on its own, is this engine's rule
/// (`docs/engine/vats.md`): no source states the rounding or the roll.
pub(crate) fn attack_burst(world: &World, player: EntityId) -> Option<(u32, f32)> {
    let base = world.get::<EquippedWeapon>(player)?.base_form_id;
    let attack = match &world.try_resource::<LoadedCellIndex>()?.0.items.get(&base)?.kind {
        ItemKind::Weapon { attack: Some(attack), .. } if attack.automatic => *attack,
        _ => return None,
    };
    let model = world.try_resource::<VatsModel>()?;
    let seconds = if attack.long_burst { model.shot_long_burst_time } else { model.shot_burst_time };
    // The epsilon keeps a product that is whole on paper (1.75 s x 20) from rounding down a round.
    let rounds = (seconds * attack.shots_per_sec + 1e-3).floor();
    let rounds = if rounds.is_finite() && rounds >= 1.0 { rounds as u32 } else { 1 };
    Some((rounds, seconds.max(0.0)))
}

/// Apply one playback attack's `hits` landed rounds: raise the funnel's events for the struck part. Returns the struck
/// target. The damage is the player's resolved attack damage × the weapon's authored VATS damage multiplier × the
/// struck part's BPTD damage multiplier (VATS-LIMB-003); routing a hit into the limb-condition actor values
/// (VATS-LIMB-004) waits on its Phase 0 formula.
///
/// `HitEvent` is one component per entity and the funnel reads it the frame it is raised, so a landing carries
/// its rounds as one event with `HitShots` and one `PartStrike` each: the funnel applies the target's per-shot
/// defences (Damage Threshold) to every round at its own part-adjusted damage.
fn apply_attack(world: &World, player: EntityId, attack: &VatsTargetPart, hits: u32) -> Option<(EntityId, bool)> {
    let target = attack.entity;
    // A target the sequence already killed (or that left the world) takes no further shot.
    if hits == 0 || world.has::<Dead>(target) {
        return None;
    }
    let shot = (crate::combat::attack_damage_against(world, player, target) * equipped_weapon_vats_mult(world, player)).max(0.0);
    let strike = byroredux_scripting::PartStrike {
        body_location: attack.body_location,
        limb_actor_value: attack.limb_actor_value,
        damage: shot * attack.damage_mult.max(0.0),
    };
    // M65 (SNK-ATK-001, -003) — the target's sneak attack, resolved before the events guard is taken. Only the
    // first round can be one: it is what alerts the target. The strike carries the bonus too, because the funnel
    // reads the strikes' damage over the event's.
    let (first_damage, sneak_attack) = crate::combat::sneak_strike(world, player, target, strike.damage);
    // #8139 — each landed round rolls its own critical chance (hook 1, hook 36 on the target, VATS bonus).
    let weapon_form = world
        .get::<byroredux_core::ecs::components::EquippedWeapon>(player)
        .map(|weapon| weapon.base_form_id);
    let (first_damage, mut any_critical) = crate::combat::resolve_critical_hit(
        world, player, target, weapon_form, first_damage, sneak_attack, true,
    );
    let mut strikes = vec![strike; hits as usize];
    strikes[0].damage = first_damage;
    for strike in strikes.iter_mut().skip(1) {
        let (damage, critical) = crate::combat::resolve_critical_hit(
            world, player, target, weapon_form, strike.damage, false, true,
        );
        strike.damage = damage;
        any_critical |= critical;
    }
    let damage = strikes.iter().map(|strike| strike.damage).sum();
    crate::combat::roll_knockdown(world, player, target, weapon_form);
    let mut events = world.query_mut::<byroredux_scripting::HitEvent>()?;
    events.insert(
        target,
        byroredux_scripting::HitEvent {
            aggressor: player,
            source: player,
            projectile: 0,
            damage,
            power_attack: false,
            sneak_attack,
            bash_attack: false,
            blocked: false,
            arrow: false,
            physical: None,
            ignores_resistance: false,
        },
    );
    drop(events);
    // Guards are taken one at a time: the shot detail lands after the events guard is released, still before
    // the funnel runs.
    if let Some(mut shot_counts) = world.query_mut::<byroredux_scripting::HitShots>() {
        shot_counts.insert(target, byroredux_scripting::HitShots(hits));
    }
    if let Some(mut parts) = world.query_mut::<byroredux_scripting::HitParts>() {
        parts.insert(target, byroredux_scripting::HitParts(strikes));
    }
    Some((target, any_critical))
}

/// The VATS action (xEdit `wbConditionVATSValueEnum`) a weapon's animation type (`wbWeaponAnimTypeEnum`) plays.
fn vats_action_for_anim_type(anim_type: u8) -> u32 {
    match anim_type {
        0 => 0,           // Hand to Hand -> Unarmed Attack
        1 => 1,           // Melee (1 Hand) -> One Hand Melee Attack
        2 => 2,           // Melee (2 Hand) -> Two Hand Melee Attack
        3 | 4 => 3,       // Pistol, ballistic / energy -> Fire Pistol
        5..=7 => 4,       // Rifle, ballistic / automatic / energy -> Fire Rifle
        8 => 5,           // Handle -> Fire Handle Weapon
        9 => 6,           // Launcher -> Fire Launcher
        10 => 7,          // Grenade Throw -> Throw Grenade
        11 | 12 => 8,     // Land Mine / Mine Drop -> Place Mine
        13 => 19,         // Thrown -> Throw Weapon
        _ => 3,
    }
}

/// PERK-HOOK-014 / #8140 — whether a landed unarmed VATS attack is a Paralyzing Palm strike. The hook (`Has
/// Paralyzing Palm`, FO3 / FNV 29) is a flag composed from 0; the chance per landed attack is the GECK *VATS
/// Settings* `fVATSParalyzePalmChance` (0.3). Only unarmed (`Hand to Hand` or bare-handed) attacks roll; the
/// roll uses the session's deterministic die so VATS playback stays replayable.
fn roll_paralyzing_palm(world: &World, player: EntityId, hits: u32) -> bool {
    if hits == 0
        || !crate::combat::is_unarmed_attacker(world, player)
        || !byroredux_scripting::perk_entry_points::compose_paralyzing_palm(world, player)
    {
        return false;
    }
    let chance = world
        .try_resource::<VatsModel>()
        .map_or(0.0, |model| model.paralyze_palm_chance);
    if !chance.is_finite() || chance <= 0.0 {
        return false;
    }
    if chance >= 1.0 {
        return true;
    }
    let Some(mut vats) = world.try_resource_mut::<VatsState>() else {
        return false;
    };
    vats.roll_state = vats.roll_state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let roll = (vats.roll_state >> 16) as f32 / 65_536.0;
    roll < chance
}

/// Which VATS helper the player's perks may call in (#8141).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VatsHelper {
    MysteriousStranger,
    MissFortune,
}

impl VatsHelper {
    /// The misc stat the appearance counts (`wbMiscStatEnum` 25 / 28 in `challenges::MISC_STAT_NAMES`).
    fn misc_stat(self) -> &'static str {
        match self {
            Self::MysteriousStranger => "Mysterious Stranger Visits",
            Self::MissFortune => "Miss Fortunate Occurrences",
        }
    }
    /// The authored vanilla helper weapon whose shot damage is used (the unique .44 Magnum / Miss Fortune gun).
    fn weapon_editor_id(self) -> &'static str {
        match self {
            Self::MysteriousStranger => "MysteriousStranger44Magnum",
            Self::MissFortune => "WeapNVMissFortuneGun",
        }
    }
    fn log_name(self) -> &'static str {
        match self {
            Self::MysteriousStranger => "Mysterious Stranger",
            Self::MissFortune => "Miss Fortune",
        }
    }
}

/// One deterministic VATS die in `[0, 1)` (the session's replayable LCG, `VatsState::roll_state`).
fn next_vats_die(world: &World) -> Option<f32> {
    let mut vats = world.try_resource_mut::<VatsState>()?;
    vats.roll_state = vats.roll_state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    Some((vats.roll_state >> 16) as f32 / 65_536.0)
}

/// `target`'s current Health actor value, when it carries both `ActorVitals` and the value's entry.
fn target_health(world: &World, target: EntityId) -> Option<f32> {
    let health = world.get::<byroredux_core::ecs::components::ActorVitals>(target)?.health;
    let value = world
        .get::<byroredux_core::ecs::components::ActorValues>(target)?
        .get(health)?
        .current();
    value.is_finite().then_some(value)
}

/// The authored damage of the helper's weapon (`editor_id`) from the loaded index; 0 when the record is missing.
fn helper_weapon_damage(world: &World, editor_id: &str) -> f32 {
    let Some(index) = world
        .try_resource::<LoadedCellIndex>()
        .map(|index| index.0.clone())
    else {
        return 0.0;
    };
    index
        .items
        .values()
        .find(|item| item.common.editor_id.eq_ignore_ascii_case(editor_id))
        .and_then(|item| match item.kind {
            ItemKind::Weapon { damage, .. } => Some(damage as f32),
            _ => None,
        })
        .unwrap_or(0.0)
}

/// #8141 — roll a VATS helper appearance for `player` at the end of a sequence, against the last living target
/// `target`.
///
/// The shared chance is `fVATSStrangerOdds` composed through *VATS HelperChance* (hook 67; Friendly Help ×2),
/// rolled on the session VATS die; the flag hooks gate which helper may appear (28 Mysterious Stranger, 41 Miss
/// Fortune). Taking both flags does not increase the chance — one shared roll runs, and a second die picks which
/// helper (Mysterious Stranger on a roll under 0.5) so the two never appear together. The helper only acts on a
/// living target at or below `iVATSStrangerMaxHP`, adds its misc-stat visit counter, and queues its unique
/// weapon's shot damage against the target via `PendingTrapHits`. Returns the helper chosen, if any.
pub(crate) fn roll_vats_helper(world: &World, player: EntityId, target: EntityId) -> Option<VatsHelper> {
    if world.has::<Dead>(player) || world.has::<Dead>(target) {
        return None;
    }
    let model = world.try_resource::<VatsModel>().map(|model| *model)?;
    let health = target_health(world, target)?;
    if health <= 0.0 || health > model.stranger_max_hp {
        return None;
    }
    let stranger = byroredux_scripting::perk_entry_points::compose_mysterious_stranger(world, player);
    let fortune = byroredux_scripting::perk_entry_points::compose_miss_fortune(world, player);
    if !stranger && !fortune {
        return None;
    }
    let chance = byroredux_scripting::perk_entry_points::compose_vats_helper_chance(world, player, model.stranger_odds);
    if !chance.is_finite() || chance <= 0.0 {
        return None;
    }
    if chance < 1.0 && next_vats_die(world).is_none_or(|roll| roll >= chance) {
        return None;
    }
    let helper = match (stranger, fortune) {
        (true, false) => VatsHelper::MysteriousStranger,
        (false, true) => VatsHelper::MissFortune,
        (true, true) => {
            if next_vats_die(world).unwrap_or(0.0) < 0.5 {
                VatsHelper::MysteriousStranger
            } else {
                VatsHelper::MissFortune
            }
        }
        (false, false) => return None,
    };
    let damage = helper_weapon_damage(world, helper.weapon_editor_id());
    if damage > 0.0
        && let Some(mut pending) = world.try_resource_mut::<byroredux_scripting::PendingTrapHits>()
    {
        pending.0.push(byroredux_scripting::TrapHit {
            target,
            trap: player,
            damage,
            physical: None,
            sneak_attack: false,
            arrow: false,
            ignores_resistance: false,
        });
    }
    byroredux_scripting::obscript_more::mod_misc_stat(world, helper.misc_stat(), 1);
    log::info!(
        "VATS: {} appeared against {target:?} (health {health:.1}, chance {:.1}%)",
        helper.log_name(),
        chance * 100.0
    );
    Some(helper)
}

/// The context `GetVATSValue` reads for one playback attack (VATS-PERK-002), as of its landing. `fatal` is the
/// damage funnel's outcome, so [`vats_camera_select_system`] sets it once the funnel has run. `critical`, `cripple`,
/// `explode` and `dismember` stay false because no hit does any of them: there is no critical-hit system, no hit
/// damages a limb's condition (VATS-LIMB-004) and none severs or explodes a part (VATS-NG-005).
/// `paralyzing_palm` is #8140's strike flag.
fn action_context(
    world: &World,
    player: EntityId,
    attack: &VatsTargetPart,
    hit: bool,
    paralyzing_palm: bool,
) -> byroredux_scripting::vats_context::VatsActionContext {
    use byroredux_scripting::condition::ConditionFunction;
    let (weapon, weapon_anim_type) = world
        .get::<EquippedWeapon>(player)
        .map(|weapon| {
            let anim = world
                .try_resource::<LoadedCellIndex>()
                .and_then(|index| match &index.items.get(&weapon.base_form_id)?.kind {
                    ItemKind::Weapon { anim_type, .. } => Some(*anim_type),
                    _ => None,
                })
                .unwrap_or(0);
            (weapon.base_form_id, anim)
        })
        .unwrap_or((0, 0));
    let position = |entity| world.get::<GlobalTransform>(entity).map(|transform| transform.translation);
    let target_distance = match (position(player), position(attack.entity)) {
        (Some(from), Some(to)) => from.distance(to),
        _ => 0.0,
    };
    let (area_free, target_visible) = room_around(world, player, attack.entity);
    byroredux_scripting::vats_context::VatsActionContext {
        weapon,
        weapon_anim_type,
        target_base: ConditionFunction::GetIsID.run_on_identity(attack.entity, world).unwrap_or(0),
        target_distance,
        targeted_part: (attack.limb_actor_value != u8::MAX).then_some(u32::from(attack.limb_actor_value)),
        action: vats_action_for_anim_type(weapon_anim_type),
        success: hit,
        paralyzing_palm,
        area_free,
        target_visible,
        ..Default::default()
    }
}

/// How far a side ray is followed before the side counts as open. Far beyond what any FO3 / FNV camera path asks
/// for (250 units of free room, 320 of visibility, at most).
const AREA_FREE_RANGE: f32 = 4096.0;

/// The room around the target for the camera-path side checks (#7725), one level ray from its centre out
/// through each side of the way it faces. Engine choices: no source consulted describes how the original measures
/// either reading. All 0 without a physics world.
///
/// - `area_free` (518-521): the distance to the first solid world geometry, actors and loose objects not counting;
///   the ray stands in for the camera's travel.
/// - `target_visible` (525-528): the distance to the first thing of any kind, actors and loose objects included,
///   the target's and the player's own bodies excepted. A camera that far out on that side has a clear line to
///   the target's centre, since that line is the same ray.
fn room_around(world: &World, player: EntityId, target: EntityId) -> (VatsSides, VatsSides) {
    use super::vats_view::{actor_point, CENTER_BONE};
    let rotation = world.get::<GlobalTransform>(target).map(|transform| transform.rotation);
    let (Some(origin), Some(rotation)) = (actor_point(world, target, CENTER_BONE), rotation) else {
        return Default::default();
    };
    let level = |direction: Vec3| Vec3::new(direction.x, 0.0, direction.z).try_normalize();
    let (Some(front), Some(right)) = (level(rotation * Vec3::NEG_Z), level(rotation * Vec3::X)) else {
        return Default::default();
    };
    // The player capsule is a kinematic body the solid probe does not mask by itself.
    let body = world.get::<byroredux_physics::RapierHandles>(player).map(|handles| handles.body);
    let own_bodies = super::faction_hostility::actor_owned_bodies(world, &[player, target]);
    let Some(physics) = world.try_resource::<byroredux_physics::PhysicsWorld>() else {
        return Default::default();
    };
    let sides = |reading: &dyn Fn(Vec3) -> Option<f32>| {
        let read = |direction| reading(direction).unwrap_or(AREA_FREE_RANGE);
        VatsSides { front: read(front), left: read(-right), back: read(-front), right: read(right) }
    };
    let area_free = sides(&|direction| physics.solid_ray_distance(origin, direction, AREA_FREE_RANGE, body));
    let not_own = |hit: byroredux_physics::RigidBodyHandle| !own_bodies.contains(&hit);
    let target_visible = sides(&|direction| {
        physics.cast_ray_corridor_where(origin, direction, AREA_FREE_RANGE, 0.0, &not_own).map(|hit| hit.distance)
    });
    (area_free, target_visible)
}

/// The camera an attack plays under (VATS-PLAY-004): the first, deepest `CPTH` whose conditions hold against the
/// context just written, and its resolved shots. No loaded path matching, or a matching path with no usable shot,
/// is the first-person fallback (VATS-PLAY-007) — an empty camera.
fn select_attack_camera(world: &World, player: EntityId) -> VatsCamera {
    let Some(index) = world.try_resource::<LoadedCellIndex>().map(|index| index.0.clone()) else {
        return VatsCamera::default();
    };
    let target_distance = world
        .try_resource::<byroredux_scripting::vats_context::VatsActionContext>()
        .map(|action| action.target_distance);
    let mut context = byroredux_scripting::ConditionContext::for_subject(player);
    if let Some(distance) = target_distance {
        context = context.with_camera_target_distance(distance);
    }
    let passes = |path: &byroredux_plugin::esm::records::CameraPathRecord| {
        // A path whose conditions were cut short cannot be trusted to hold: decline it.
        !path.malformed_conditions && byroredux_scripting::evaluate_condition_list(&path.conditions, world, &context)
    };
    let Some(path) = super::vats_camera::select_path(&index.camera_paths, &passes) else {
        return VatsCamera::default();
    };
    let shots = index
        .camera_paths
        .get(&path)
        .map(|record| super::vats_camera::resolve_shots(&index, record))
        .unwrap_or_default();
    VatsCamera { path: Some(path), shots, active: 0, elapsed: 0.0 }
}

/// VATS playback (VATS-PLAY-001, -002, -006): while `VatsMode::Playback` is up, land the confirmed attacks in
/// order, each when its slot comes up on [`VatsClock`] (the un-scaled frame time, so the sequence runs at the
/// same pace whatever scale the world is at), then return to `None` after the last.
///
/// An Early exclusive after `vats_mode_system`: the `HitEvent` it raises reaches this frame's Update consumers
/// (the damage funnel) before `event_cleanup_system` drains it.
pub(crate) fn vats_playback_system(world: &World, _dt: f32) {
    let Some(clock_dt) = world.try_resource::<VatsClock>().map(|clock| clock.0) else {
        return;
    };
    // VATS-PLAY-010 — the player's attack clip is loaded by the app loop; the next attack waits for it.
    if crate::systems::vats_anim::pending_attack_clip(world).is_some() {
        return;
    }
    skip_attacks_on_downed_targets(world);
    let step = {
        let Some(mut vats) = world.try_resource_mut::<VatsState>() else {
            return;
        };
        if vats.mode != VatsMode::Playback {
            return;
        }
        match vats.playback.as_mut() {
            Some(playback) => playback.advance(clock_dt),
            // Playback with nothing to play (a hand-built state): leave it.
            None => PlaybackStep::Done,
        }
    };
    match step {
        PlaybackStep::Waiting => {}
        PlaybackStep::Land(attack) => {
            let player = PlayerEntity::get(world);
            // VATS-PLAY-008 — an automatic weapon's attack rolls each round of its burst.
            let rounds = player.and_then(|player| attack_burst(world, player)).map_or(1, |(rounds, _)| rounds);
            let hits = (0..rounds).filter(|_| roll_attack(world, &attack)).count() as u32;
            let hit = hits > 0;
            let paralyzing_palm = player.is_some_and(|player| roll_paralyzing_palm(world, player, hits));
            if let Some(player) = player {
                // The context first (perks on the hit read it too), then the damage. The camera path is picked
                // after the funnel, by `vats_camera_select_system`.
                let next = action_context(world, player, &attack, hit, paralyzing_palm);
                if let Some(mut context) = world.try_resource_mut::<byroredux_scripting::vats_context::VatsActionContext>() {
                    *context = next;
                }
            }
            let struck = player.and_then(|player| apply_attack(world, player, &attack, hits));
            let struck_target = struck.map(|(target, _)| target);
            if let Some((_, critical)) = struck
                && let Some(mut context) = world.try_resource_mut::<byroredux_scripting::vats_context::VatsActionContext>()
            {
                context.critical = critical;
            }
            if paralyzing_palm
                && struck.is_some()
                && let Some(player) = player
            {
                // The default form's PerkParalyzingPalm spell: a 30-second Paralysis base effect whose own
                // condition excludes robots (GECK *Default Form* #5 / *Base Effect* #24).
                byroredux_scripting::magic_effects::cast_spell(
                    world,
                    Some(player),
                    attack.entity,
                    byroredux_scripting::magic_effects::PARALYZING_PALM_SPELL,
                );
            }
            // The attack's slot is as long as its animation (VATS-PLAY-010).
            let slot_secs = player.map_or(0.0, |player| {
                crate::systems::vats_anim::attack_slot_secs(world, player)
            });
            if let Some(mut vats) = world.try_resource_mut::<VatsState>()
                && let Some(playback) = vats.playback.as_mut()
            {
                playback.landed(slot_secs);
                playback.pending_camera = Some(struck_target);
                if let Some(target) = struck_target
                    && !playback.struck.contains(&target)
                {
                    playback.struck.push(target);
                }
            }
        }
        PlaybackStep::Done => {
            if let Some(mut vats) = world.try_resource_mut::<VatsState>() {
                // PERK-HOOK-004: the sequence is settled once the funnel has resolved its hits.
                let struck = vats.playback.take().map(|playback| playback.struck).unwrap_or_default();
                vats.exit_all();
                vats.sequence_targets = struck;
            }
        }
    }
}

/// Whether a queued attack's target can no longer be shot: it died earlier in the sequence, or left the world
/// (an actor that is loaded always carries its vitals).
fn target_is_downed(world: &World, target: EntityId) -> bool {
    world.has::<Dead>(target) || world.get::<ActorVitals>(target).is_none()
}

/// #7727 - an attack still queued on a target that is already dead is dropped when its turn comes: it rolls no
/// hit, plays no animation or camera and takes no playback time, and its AP is given back. Attacks on targets
/// that are still up play on. Engine rule, chosen by the project owner: no source consulted says what the
/// original game does (`docs/engine/vats.md`).
fn skip_attacks_on_downed_targets(world: &World) {
    let mut refund = 0.0f32;
    let mut skipped = 0u32;
    loop {
        let next = world
            .try_resource::<VatsState>()
            .filter(|vats| vats.mode == VatsMode::Playback)
            .and_then(|vats| vats.playback.as_ref()?.attacks.get(vats.playback.as_ref()?.next).cloned());
        let Some(attack) = next else { break };
        if !target_is_downed(world, attack.entity) {
            break;
        }
        refund += attack.ap_cost.max(0.0);
        skipped += 1;
        if let Some(mut vats) = world.try_resource_mut::<VatsState>()
            && let Some(playback) = vats.playback.as_mut()
        {
            // The slot of the attack before it is untouched: the next living attack still waits it out.
            playback.next += 1;
        }
    }
    if skipped == 0 {
        return;
    }
    if let (Some(player), Some((ap_avif, _))) = (PlayerEntity::get(world), player_ap(world))
        && let Some(mut avs_q) = world.query_mut::<ActorValues>()
        && let Some(avs) = avs_q.get_mut(player)
    {
        avs.restore(ap_avif, refund);
    }
    log::info!("VATS: {skipped} queued attack(s) on a downed target dropped, {refund} action points refunded");
}

/// Pick the camera of the attack that landed this frame (VATS-PLAY-004), after the damage funnel has resolved its
/// hit, so that a path conditioned on *Is Fatal* reads what happened (VATS-PERK-002): the attack was fatal when it
/// struck a target that is now dead. An essential actor sent into bleedout is not.
pub(crate) fn vats_camera_select_system(world: &World, _dt: f32) {
    let pending = world
        .try_resource_mut::<VatsState>()
        .and_then(|mut vats| vats.playback.as_mut()?.pending_camera.take());
    let (Some(struck), Some(player)) = (pending, PlayerEntity::get(world)) else {
        return;
    };
    let fatal = struck.is_some_and(|target| world.has::<Dead>(target));
    if let Some(mut context) = world.try_resource_mut::<byroredux_scripting::vats_context::VatsActionContext>() {
        context.fatal = fatal;
    }
    let camera = select_attack_camera(world, player);
    if let Some(mut vats) = world.try_resource_mut::<VatsState>()
        && let Some(playback) = vats.playback.as_mut()
    {
        playback.camera = camera;
    }
}

/// PERK-HOOK-004 — settle a confirmed VATS sequence once the damage funnel has run: when at least one of its
/// targets died, the player's *Player Kill AP Reward* perks (FO3 / FNV hook 35, composed from a base of 0) restore
/// that many action points ("Modifies the AP reward from 0 to another value", GECK *Entry Point*). The weapon
/// and the slain target are the hook's tabs (xEdit FNV `epcWeaponTarget`).
pub(crate) fn vats_sequence_end_system(world: &World, _dt: f32) {
    let targets = match world.try_resource_mut::<VatsState>() {
        Some(mut vats) if !vats.sequence_targets.is_empty() => std::mem::take(&mut vats.sequence_targets),
        _ => return,
    };
    let Some(player) = PlayerEntity::get(world) else {
        return;
    };
    if let Some(killed) = targets.iter().copied().find(|&target| world.has::<Dead>(target)) {
        let reward = byroredux_scripting::perk_entry_points::compose_player_kill_ap_reward(world, player, killed);
        if reward > 0.0
            && let Some((ap_avif, _)) = player_ap(world)
        {
            if let Some(mut avs_q) = world.query_mut::<ActorValues>()
                && let Some(avs) = avs_q.get_mut(player) {
                    avs.restore(ap_avif, reward);
                }
            log::info!("VATS: a kill restored {reward} action points");
        }
    }
    // #8141 — the VATS helper event runs at the end of the sequence against the last struck target (if it
    // survived), after the damage funnel has resolved the last attack.
    if let Some(&last) = targets.last() {
        let _ = roll_vats_helper(world, player, last);
    }
}

/// Cancel: leave every mode without spending.
pub(crate) fn vats_cancel(world: &World) {
    if let Some(mut vats) = world.try_resource_mut::<VatsState>() {
        vats.exit_all();
    }
}

#[cfg(test)]
mod scan_tests {
    use super::*;
    use crate::components::VatsMode;
    use byroredux_core::ecs::components::ActorVitals;
    use byroredux_core::ecs::{EntityId, Transform};
    use byroredux_core::ecs::{ActiveCamera, TotalTime};
    use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
    use byroredux_core::ecs::components::InventoryIndex;
    use byroredux_plugin::esm::records::{BptdPart, BptdRecord, GameSetting, SettingValue};

    /// The fixture weapon's skill AVIF, which its `DNAM` code 41 resolves to.
    const GUNS_AVIF: u32 = 0x40BB;

    /// A scan-ready world: player at the origin with an equipped 10mm
    /// (65 % base / 17 AP), one settler-class NPC 512 BU ahead wired to
    /// the DefaultBodyPartData slot, camera behind the player.
    fn scan_world() -> (World, EntityId) {
        let mut world = World::new();
        world.register::<ActorValues>();
        world.register::<ActorVitals>();
        world.register::<EquippedWeapon>();
        world.register::<Dead>();
        world.register::<FormIdComponent>();
        world.register::<GlobalTransform>();
        world.register::<byroredux_scripting::HitEvent>();
        world.register::<byroredux_scripting::HitShots>();
        world.register::<byroredux_scripting::HitParts>();
        world.insert_resource(VatsState {
            mode: VatsMode::TargetSelect,
            ..Default::default()
        });
        world.insert_resource(VatsModel::FALLOUT3);
        world.insert_resource(crate::interaction::ActionState::default());
        world.insert_resource(PlayerMode::Character);
        world.insert_resource(TotalTime(0.0));

        // Index: DefaultBodyPartData with a head + torso, the ActionPoints
        // AVIF, and the 10mm weapon record.
        let mut index = byroredux_plugin::esm::records::EsmIndex::default();
        index.body_parts.insert(
            DEFAULT_BODY_PART_DATA,
            BptdRecord {
                form_id: DEFAULT_BODY_PART_DATA,
                editor_id: "DefaultBodyPartData".into(),
                skeleton_model: String::new(),
                parts: vec![
                    BptdPart {
                        name: "Head".into(),
                        node: "Bip01 Neck1".into(),
                        vats_target_node: "Bip01 Head".into(),
                        damage_mult: 2.0,
                        part_type: 1,
                        to_hit_chance: 20,
                        actor_value: 25,
                        ..Default::default()
                    },
                    BptdPart {
                        name: "Torso".into(),
                        node: "Bip01".into(),
                        vats_target_node: "Bip01 Spine2".into(),
                        damage_mult: 1.0,
                        to_hit_chance: 60,
                        actor_value: 26,
                        ..Default::default()
                    },
                ],
            },
        );
        index.actor_values.insert(
            0x40AA,
            byroredux_plugin::esm::records::AvifRecord {
                form_id: 0x40AA,
                editor_id: "ActionPoints".into(),
                ..Default::default()
            },
        );
        index.insert_game_setting(GameSetting {
            form_id: 0x1,
            editor_id: "fVATSMaxChance".into(),
            value: SettingValue::Float(95.0),
        });
        index.items.insert(
            0x0434F,
            byroredux_plugin::esm::records::ItemRecord {
                form_id: 0x0434F,
                common: byroredux_plugin::esm::records::common::CommonItemFields::default(),
                kind: ItemKind::weapon_stub(22, 12).with_weapon_vats_stats(17.0, 65.0).with_weapon_skill(41),
            },
        );
        // The 10mm's skill code 41 is the record `AVSmallGuns` (FNV's "Guns").
        for (form_id, name) in [(0x5D5u32, "PerceptionCondition"), (0x5D6, "EnduranceCondition")] {
            index.actor_values.insert(
                form_id,
                byroredux_plugin::esm::records::AvifRecord { form_id, editor_id: name.into(), ..Default::default() },
            );
        }
        index.actor_values.insert(
            GUNS_AVIF,
            byroredux_plugin::esm::records::AvifRecord {
                form_id: GUNS_AVIF,
                editor_id: "AVSmallGuns".into(),
                ..Default::default()
            },
        );
        world.insert_resource(byroredux_scripting::ScriptGame(
            byroredux_plugin::esm::reader::GameKind::Fallout3NV,
        ));
        world.insert_resource(byroredux_scripting::actor_value_names::ActorValueNames::from_index(&index));
        world.insert_resource(crate::components::LoadedCellIndex(std::sync::Arc::new(
            index,
        )));

        // The player, camera, and one NPC ahead.
        let player = world.spawn();
        world.insert_resource(PlayerEntity(Some(player)));
        world.insert(player, ActorValues::from_pairs([]));
        world.insert(player, EquippedWeapon {
            inventory_index: InventoryIndex(0),
            base_form_id: 0x0434F,
            damage: 22.0,
            reach: 0.0,
            speed: 1.0,
        });
        let camera = world.spawn();
        world.insert(camera, Transform::from_translation(Vec3::new(0.0, 64.0, 0.0)));
        world.insert_resource(ActiveCamera(camera));

        // Pool-interned global form id for the NPC's record lookup.
        let mut pool = FormIdPool::default();
        let npc_form = pool.intern(FormIdPair {
            plugin: PluginId::from_filename("FalloutNV.esm"),
            local: LocalFormId(0x0007A1),
        });
        world.insert_resource(pool);

        let npc = world.spawn();
        world.insert(
            npc,
            Transform::from_translation(Vec3::new(0.0, 0.0, -512.0)),
        );
        world.insert(npc, GlobalTransform {
            translation: Vec3::new(0.0, 0.0, -512.0),
            rotation: Default::default(),
            scale: 1.0,
        });
        world.insert(npc, ActorVitals { health: 0 });
        world.insert(npc, FormIdComponent(npc_form));
        (world, npc)
    }

    #[test]
    fn scan_prices_every_part_of_the_default_limb_table() {
        let (world, npc) = scan_world();
        vats_scan(&world);
        let vats = world.resource::<VatsState>();
        let parts: Vec<&VatsTargetPart> =
            vats.targets.iter().filter(|t| t.entity == npc).collect();
        assert_eq!(parts.len(), 2, "head + torso of the default table");
        let head = parts.iter().find(|p| p.part_name == "Head").unwrap();
        let torso = parts.iter().find(|p| p.part_name == "Torso").unwrap();
        // The authored bases: torso 60 > head 20 at any range, and both
        // under the neutral-conditions ceiling of 65 (weapon base).
        assert!(torso.hit_chance > head.hit_chance);
        assert!(torso.hit_chance <= 65.0 + 1e-3);
        assert!(head.hit_chance > 0.0, "a visible head is hittable");
        assert_eq!(head.ap_cost, 17.0, "the weapon's authored standard cost");
    }

    /// #6441 — a skill the player does not carry prices at the neutral 50, as
    /// the fallback comment says, not at `ActorValues::current`'s absent-AV
    /// 0.0 (which reads as "unskilled" and shrinks the chance); a carried
    /// skill is honoured, including a real 0.
    #[test]
    fn an_uncarried_weapon_skill_prices_at_the_neutral_skill() {
        const SKILL: u32 = GUNS_AVIF;
        let torso_chance = |world: &World, npc: EntityId| {
            vats_scan(world);
            world
                .resource::<VatsState>()
                .targets
                .iter()
                .find(|t| t.entity == npc && t.part_name == "Torso")
                .expect("the torso is priced")
                .hit_chance
        };
        let (world, npc) = scan_world();
        let player = world.resource::<PlayerEntity>().0.unwrap();
        // The fixture's `ActorValues` is present but carries no skill entry.
        let uncarried = torso_chance(&world, npc);
        world.query_mut::<ActorValues>().unwrap().get_mut(player).unwrap().set_base(SKILL, 50.0);
        let neutral = torso_chance(&world, npc);
        assert!(
            (uncarried - neutral).abs() < 1e-4,
            "an uncarried skill must price like the neutral 50: {uncarried} vs {neutral}"
        );
        world.query_mut::<ActorValues>().unwrap().get_mut(player).unwrap().set_base(SKILL, 0.0);
        let unskilled = torso_chance(&world, npc);
        assert!(unskilled < neutral, "a carried skill of 0 stays unskilled: {unskilled} vs {neutral}");
    }

    /// The shot is priced at the skill the weapon's own `DNAM` names, read from the player: more Guns
    /// helps the 10mm, and another skill does not.
    #[test]
    fn the_weapons_own_skill_prices_the_shot() {
        const MELEE_AVIF: u32 = 0x40BC;
        let torso_chance = |world: &World, npc: EntityId| {
            vats_scan(world);
            world
                .resource::<VatsState>()
                .targets
                .iter()
                .find(|t| t.entity == npc && t.part_name == "Torso")
                .expect("the torso is priced")
                .hit_chance
        };
        let (world, npc) = scan_world();
        let player = world.resource::<PlayerEntity>().0.unwrap();
        let set = |form: u32, value: f32| {
            world.query_mut::<ActorValues>().unwrap().get_mut(player).unwrap().set_base(form, value);
        };
        let neutral = torso_chance(&world, npc);
        set(MELEE_AVIF, 100.0);
        assert_eq!(torso_chance(&world, npc), neutral, "another skill does not price the shot");
        set(GUNS_AVIF, 100.0);
        let skilled = torso_chance(&world, npc);
        assert!(skilled > neutral, "Guns 100 beats the neutral 50: {skilled} vs {neutral}");
        set(GUNS_AVIF, 20.0);
        let green = torso_chance(&world, npc);
        assert!(green < neutral, "Guns 20 falls short of the neutral 50: {green} vs {neutral}");
    }

    #[test]
    fn degraded_actor_without_a_limb_table_gets_one_implicit_part() {
        let (mut world, npc) = scan_world();
        // Empty the default slot: the actor degrades to one Body part.
        let mut index = byroredux_plugin::esm::records::EsmIndex::default();
        index.items.insert(
            0x0434F,
            byroredux_plugin::esm::records::ItemRecord {
                form_id: 0x0434F,
                common: byroredux_plugin::esm::records::common::CommonItemFields::default(),
                kind: ItemKind::weapon_stub(22, 12).with_weapon_vats_stats(17.0, 65.0),
            },
        );
        world.insert_resource(crate::components::LoadedCellIndex(std::sync::Arc::new(
            index,
        )));
        vats_scan(&world);
        let vats = world.resource::<VatsState>();
        let parts: Vec<&VatsTargetPart> =
            vats.targets.iter().filter(|t| t.entity == npc).collect();
        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].part_name, "Body");
    }

    /// Seed the player's AP pool (the tests' stand-in for the ruleset's
    /// stamped `ActionPoints` row).
    fn seed_ap(world: &World, base: f32) {
        let player = world.resource::<PlayerEntity>().0.unwrap();
        let mut avs = world.query_mut::<ActorValues>().unwrap();
        avs.get_mut(player).unwrap().set_base(0x40AA, base);
    }

    fn ap(world: &World) -> f32 {
        let player = world.resource::<PlayerEntity>().0.unwrap();
        world.get::<ActorValues>(player).unwrap().current(0x40AA)
    }

    /// Give the fixture's equipped weapon FO3 / FNV attack data.
    fn set_attack_data(world: &mut World, automatic: bool, long_burst: bool, shots_per_sec: f32) {
        let mut loaded = world.resource_mut::<crate::components::LoadedCellIndex>();
        let index = std::sync::Arc::get_mut(&mut loaded.0).expect("the fixture's only handle");
        let item = index.items.get_mut(&0x0434F).expect("the equipped weapon");
        let ItemKind::Weapon { attack, .. } = &mut item.kind else {
            panic!("a weapon");
        };
        *attack = Some(byroredux_plugin::esm::records::WeaponAttack {
            animation: 32,
            automatic,
            long_burst,
            animation_mult: 1.0,
            attack_mult: 1.0,
            shots_per_sec,
        });
    }

    /// VATS-PLAY-008 - the rounds of a burst: burst time times shots a second, rounded down, at least one; the
    /// long burst setting for a "Long Burst" weapon; a weapon that is not automatic has no burst.
    #[test]
    fn a_burst_fires_its_burst_time_of_rounds() {
        let (mut world, _) = scan_world();
        let player = PlayerEntity::get(&world).expect("player");
        assert_eq!(attack_burst(&world, player), None, "no attack data");
        set_attack_data(&mut world, false, true, 20.0);
        assert_eq!(attack_burst(&world, player), None, "not automatic");
        for (long, shots_per_sec, rounds, seconds) in
            [(false, 9.0, 3, 0.43), (false, 12.0, 5, 0.43), (true, 20.0, 35, 1.75), (false, 1.0, 1, 0.43)]
        {
            set_attack_data(&mut world, true, long, shots_per_sec);
            assert_eq!(attack_burst(&world, player), Some((rounds, seconds)), "{long} {shots_per_sec}");
            assert_eq!(crate::systems::vats_anim::attack_slot_secs(&world, player), seconds);
        }
    }

    /// VATS-PLAY-008 - an automatic weapon's queued attack lands its rounds together: one event, one shot and one
    /// strike per round that hit, for one AP charge.
    #[test]
    fn an_automatic_attack_lands_a_burst() {
        let (mut world, npc) = scan_world();
        vats_scan(&world);
        let mut torso = torso(&world, npc);
        torso.hit_chance = 100.0;
        set_attack_data(&mut world, true, false, 9.0);
        seed_ap(&world, 40.0);
        assert_eq!(vats_queue_part(&world, npc, torso.part_index), Ok(()));
        world.resource_mut::<VatsState>().queue[0].hit_chance = 100.0;
        assert!(vats_confirm(&world));
        assert_eq!(player_ap(&world).map(|(_, ap)| ap), Some(23.0), "one 17 AP charge");
        let (landings, _) = play_out(&mut world, npc, 0.1);
        assert_eq!(landings.len(), 1);
        let landing = &landings[0];
        assert_eq!((landing.shots, landing.strikes.len()), (3, 3));
        let total: f32 = landing.strikes.iter().map(|strike| strike.damage).sum();
        assert!((landing.damage - total).abs() < 1e-4);
        assert!((landing.damage - 3.0 * landing.strikes[0].damage).abs() < 1e-4);
    }

    fn torso(world: &World, npc: EntityId) -> VatsTargetPart {
        world
            .resource::<VatsState>()
            .targets
            .iter()
            .find(|t| t.entity == npc && t.part_name == "Torso")
            .cloned()
            .unwrap()
    }

    /// One landing recorded by [`play_out`].
    #[derive(Debug)]
    struct Landing {
        damage: f32,
        shots: u32,
        strikes: Vec<byroredux_scripting::PartStrike>,
    }

    /// Run playback to its end at `clock_dt` seconds of `VatsClock` per frame, taking each frame's landed hit on
    /// `npc` off the target the way the frame cleanup does. Returns the landings in order and the frames run.
    /// One frame of playback: the landing, then the camera pick that follows the damage funnel.
    fn land(world: &World) {
        vats_playback_system(world, 0.0);
        vats_camera_select_system(world, 0.0);
    }

    fn play_out(world: &mut World, npc: EntityId, clock_dt: f32) -> (Vec<Landing>, usize) {
        let mut landings = Vec::new();
        let mut frames = 0;
        world.insert_resource(VatsClock(clock_dt));
        while world.resource::<VatsState>().mode == VatsMode::Playback {
            frames += 1;
            assert!(frames < 10_000, "playback never ended");
            land(world);
            if let Some(hit) = world.get::<byroredux_scripting::HitEvent>(npc).map(|hit| *hit) {
                landings.push(Landing {
                    damage: hit.damage,
                    shots: world.get::<byroredux_scripting::HitShots>(npc).map_or(0, |shots| shots.0),
                    strikes: world.get::<byroredux_scripting::HitParts>(npc).map(|parts| parts.0.clone()).unwrap_or_default(),
                });
                world.remove::<byroredux_scripting::HitEvent>(npc);
                world.remove::<byroredux_scripting::HitShots>(npc);
                world.remove::<byroredux_scripting::HitParts>(npc);
            }
        }
        (landings, frames)
    }

    /// VATS-PLAY-001 - confirm charges the queue once and enters Playback (value 4); it neither rolls nor
    /// lands an attack, and the queue plays out to `None`.
    #[test]
    fn confirm_spends_reserved_ap_and_enters_playback() {
        let (mut world, npc) = scan_world();
        vats_scan(&world);
        let mut torso = torso(&world, npc);
        torso.hit_chance = 100.0;
        assert_eq!(torso.ap_cost, 17.0);
        // 8 shots x 17 AP = 136 fits a 140 pool.
        seed_ap(&world, 140.0);
        for _ in 0..8 {
            assert_eq!(vats_queue_part(&world, npc, torso.part_index), Ok(()));
        }
        // The scan's own chance for the torso is not certain: make the queued shots sure ones.
        world.resource_mut::<VatsState>().queue.iter_mut().for_each(|shot| shot.hit_chance = 100.0);
        assert!(vats_confirm(&world));
        {
            let vats = world.resource::<VatsState>();
            assert_eq!(vats.mode, VatsMode::Playback, "confirm enters playback, not None");
            assert_eq!(vats.mode.as_u32(), 4);
            assert!(vats.queue.is_empty() && vats.targets.is_empty());
            assert_eq!(vats.ap_reserved, 0.0, "the hold became a charge");
            assert_eq!(vats.playback.as_ref().map(|p| (p.attacks.len(), p.next)), Some((8, 0)));
            assert!(
                (ap(&world) - (140.0 - 8.0 * 17.0)).abs() < 1e-3,
                "8 queued shots at 17 AP, charged once: {}",
                ap(&world)
            );
        }
        assert!(world.get::<byroredux_scripting::HitEvent>(npc).is_none(), "nothing has landed at confirm");
        let (landings, _) = play_out(&mut world, npc, 0.05);
        assert_eq!(landings.len(), 8, "every attack lands, in order");
        let vats = world.resource::<VatsState>();
        assert_eq!(vats.mode, VatsMode::None, "playback returns to None after the last attack");
        assert!(vats.playback.is_none());
        assert_eq!(vats.sequence_targets, vec![npc]);
        assert!((ap(&world) - (140.0 - 8.0 * 17.0)).abs() < 1e-3, "playback spends no further AP");
    }

    /// VATS-PLAY-002 - an attack applies when it lands, one per frame, and a rolled miss never damages the target.
    #[test]
    fn each_attack_lands_in_its_own_frame_and_a_miss_never_damages() {
        let (mut world, npc) = scan_world();
        vats_scan(&world);
        let mut sure = torso(&world, npc);
        sure.hit_chance = 100.0;
        let mut never = sure.clone();
        never.hit_chance = 0.0;
        seed_ap(&world, 140.0);
        {
            let mut vats = world.resource_mut::<VatsState>();
            vats.queue = vec![sure.clone(), never, sure.clone()];
            vats.ap_reserved = 3.0 * sure.ap_cost;
        }
        let player = world.resource::<PlayerEntity>().0.unwrap();
        let shot = crate::combat::attack_damage_against(&world, player, npc);
        assert!(shot > 0.0, "fixture must deal damage");
        assert!(vats_confirm(&world));
        // The first tick lands the first attack and only it.
        world.insert_resource(VatsClock(0.0));
        vats_playback_system(&world, 0.0);
        assert_eq!(world.resource::<VatsState>().playback.as_ref().map(|p| p.next), Some(1));
        let first = *world.get::<byroredux_scripting::HitEvent>(npc).expect("the first attack landed");
        assert!((first.damage - shot).abs() < 1e-3, "{} vs {shot}", first.damage);
        world.remove::<byroredux_scripting::HitEvent>(npc);
        // The second is a rolled miss: it passes its slot with no event.
        vats_playback_system(&world, 0.0);
        assert_eq!(world.resource::<VatsState>().playback.as_ref().map(|p| p.next), Some(2));
        assert!(world.get::<byroredux_scripting::HitEvent>(npc).is_none(), "a miss never damages");
        let (rest, _) = play_out(&mut world, npc, 0.0);
        assert_eq!(rest.len(), 1, "the third attack lands");
        assert_eq!(world.resource::<VatsState>().mode, VatsMode::None);
    }

    /// VATS-PLAY-006 - playback reads `VatsClock`, never the world's `dt`: the frame the system is handed is
    /// irrelevant, and a slot that has not run out on the clock holds the next attack back.
    #[test]
    fn playback_waits_out_a_slot_on_the_vats_clock_not_the_world_dt() {
        let mut playback = VatsPlayback::new(vec![VatsTargetPart {
            entity: EntityId::from(1u32),
            part_index: 0,
            part_name: "Torso".into(),
            hit_chance: 100.0,
            ap_cost: 1.0,
            damage_mult: 1.0,
            body_location: Some(0),
            limb_actor_value: 255,
            anchor: None,
        }; 2]);
        assert!(matches!(playback.advance(0.0), PlaybackStep::Land(_)), "the first attack lands at once");
        playback.landed(0.5);
        assert_eq!(playback.advance(0.2), PlaybackStep::Waiting, "0.2 s into a 0.5 s slot");
        assert_eq!(playback.advance(0.2), PlaybackStep::Waiting, "0.4 s");
        assert!(matches!(playback.advance(0.1), PlaybackStep::Land(_)), "the slot has run out");
        playback.landed(0.0);
        assert_eq!(playback.advance(0.0), PlaybackStep::Done, "both landed and the empty slot has run out");

        // The system reads the clock resource and nothing else: with none, it does not move a sequence.
        let (mut world, npc) = scan_world();
        vats_scan(&world);
        let mut sure = torso(&world, npc);
        sure.hit_chance = 100.0;
        seed_ap(&world, 100.0);
        world.resource_mut::<VatsState>().queue = vec![sure.clone(), sure.clone()];
        world.resource_mut::<VatsState>().ap_reserved = 2.0 * sure.ap_cost;
        assert!(vats_confirm(&world));
        vats_playback_system(&world, 5.0);
        assert_eq!(world.resource::<VatsState>().playback.as_ref().map(|p| p.next), Some(0), "no clock, no landing");
        let (landings, _) = play_out(&mut world, npc, 0.0);
        assert_eq!(landings.len(), 2);
    }

    /// A condition `GetVATSValue(query, 0) == wanted` for a camera path.
    fn vats_condition(query: u32, wanted: f32) -> byroredux_plugin::esm::records::condition::Condition {
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
        Condition {
            function_index: 408,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(wanted),
            param_1: query,
            ..Default::default()
        }
    }

    /// Install two top-level camera paths into the fixture's load order: the first plays when the attack
    /// succeeded (a slow-motion shot, then a normal-speed one), the second when it did not.
    fn install_camera_paths(world: &mut World) {
        use byroredux_plugin::esm::records::{CameraPathRecord, CameraShotData, CameraShotRecord};
        let data = |global, player, target, max_time| CameraShotData {
            action: 0,
            location: 0,
            target: 0,
            flags: 0,
            player_time_mult: player,
            target_time_mult: target,
            global_time_mult: global,
            max_time,
            min_time: 0.0,
            target_percent_between_actors: None,
            near_target_distance: None,
            location_spring: None,
            target_spring: None,
            rotation_offset: None,
        };
        // The fixture holds the only handle on its index: take it back, add the camera records, put it in.
        let loaded = world.remove_resource::<LoadedCellIndex>().expect("the fixture installs an index");
        let mut index = std::sync::Arc::try_unwrap(loaded.0).unwrap_or_else(|_| panic!("the fixture's index is shared"));
        for (form_id, shot) in [(0x701, data(0.25, 0.5, 2.0, 1.0)), (0x702, data(1.0, 1.0, 1.0, 0.0)), (0x703, data(0.5, 1.0, 1.0, 0.0))] {
            index.camera_shots.insert(
                form_id,
                CameraShotRecord {
                    form_id,
                    editor_id: String::new(),
                    model_path: None,
                    data: Some(shot),
                    imagespace_modifier: None,
                    conditions: Vec::new(),
                    malformed_conditions: false,
                },
            );
        }
        let path = |form_id, previous, success, shots: Vec<u32>| CameraPathRecord {
            form_id,
            editor_id: String::new(),
            parent: None,
            previous,
            zoom_or_flags: None,
            shots,
            conditions: vec![vats_condition(7, success)],
            malformed_conditions: false,
        };
        index.camera_paths.insert(0x601, path(0x601, None, 1.0, vec![0x701, 0x702]));
        index.camera_paths.insert(0x602, path(0x602, Some(0x601), 0.0, vec![0x703]));
        world.insert_resource(LoadedCellIndex(std::sync::Arc::new(index)));
    }

    /// VATS-PLAY-004 / -005 / VATS-PERK-002 - each attack plays under the first camera path whose
    /// `GetVATSValue` conditions hold for it: a landed hit takes the success path, a rolled miss the other, and the
    /// world's time scale follows the active shot's Global multiplier.
    #[test]
    fn each_attack_plays_under_the_camera_path_its_context_selects() {
        let (mut world, npc) = scan_world();
        install_camera_paths(&mut world);
        world.insert_resource(byroredux_scripting::vats_context::VatsActionContext::default());
        let player = world.resource::<PlayerEntity>().0.unwrap();
        world.insert(player, GlobalTransform { translation: Vec3::ZERO, rotation: Default::default(), scale: 1.0 });
        vats_scan(&world);
        let mut sure = torso(&world, npc);
        sure.hit_chance = 100.0;
        let mut never = sure.clone();
        never.hit_chance = 0.0;
        seed_ap(&world, 100.0);
        {
            let mut vats = world.resource_mut::<VatsState>();
            vats.queue = vec![sure.clone(), never];
            vats.ap_reserved = 2.0 * sure.ap_cost;
        }
        assert!(vats_confirm(&world));
        assert_eq!(world.resource::<VatsState>().world_time_scale(), 0.0, "no shot chosen yet: still frozen");

        world.insert_resource(VatsClock(0.0));
        land(&world);
        {
            let vats = world.resource::<VatsState>();
            let camera = &vats.playback.as_ref().unwrap().camera;
            assert_eq!(camera.path, Some(0x601), "a landed hit satisfies Is Success");
            assert_eq!(camera.shots.len(), 2);
            assert_eq!(vats.world_time_scale(), 0.25, "the first shot's Global multiplier");
            assert_eq!(vats.actor_time_scales(), (0.5, 2.0), "its Player and Target multipliers");
        }
        let context = world.resource::<byroredux_scripting::vats_context::VatsActionContext>().clone();
        assert_eq!((context.weapon, context.success, context.action), (0x434F, true, 0));
        assert!((context.target_distance - 512.0).abs() < 1e-3, "{}", context.target_distance);
        world.remove::<byroredux_scripting::HitEvent>(npc);

        land(&world);
        let vats = world.resource::<VatsState>();
        assert_eq!(vats.playback.as_ref().unwrap().camera.path, Some(0x602), "a rolled miss takes the other path");
        assert_eq!(vats.world_time_scale(), 0.5);
        assert!(!world.resource::<byroredux_scripting::vats_context::VatsActionContext>().success);
        drop(vats);
        let (_, _) = play_out(&mut world, npc, 0.0);
        assert_eq!(world.resource::<VatsState>().world_time_scale(), 1.0, "the world runs again after playback");
    }

    /// #8140 — Paralyzing Palm: the flag hook gates the roll, an unarmed attacker is required, and the chance is
    /// `fVATSParalyzePalmChance` (1.0 here makes the deterministic roll certain).
    #[test]
    fn paralyzing_palm_rolls_only_for_an_unarmed_attacker_holding_the_perk() {
        let (mut world, _npc) = scan_world();
        grant_hook_perk(&mut world, 0x0004_4CAA, 29, 1, 1.0);
        let player = PlayerEntity::get(&world).unwrap();
        // The scan fixture's weapon stub is hand-to-hand (anim_type 0); an equipped weapon the index does not
        // describe is the armed case `is_unarmed_attacker` refuses.
        world.query_mut::<EquippedWeapon>().unwrap().get_mut(player).unwrap().base_form_id = 0xDEAD_BEEF;
        world.insert_resource(VatsModel { paralyze_palm_chance: 1.0, ..VatsModel::FALLOUT3 });
        assert!(!roll_paralyzing_palm(&world, player, 1), "an armed attacker cannot Paralyzing Palm");
        world.query_mut::<EquippedWeapon>().unwrap().remove(player);
        assert!(roll_paralyzing_palm(&world, player, 1), "unarmed + perk + certain chance");
        assert!(!roll_paralyzing_palm(&world, player, 0), "no landed hit, no roll");
        world.insert_resource(VatsModel { paralyze_palm_chance: 0.0, ..VatsModel::FALLOUT3 });
        assert!(!roll_paralyzing_palm(&world, player, 1), "chance 0 never triggers");
    }

    /// #7725 - the camera-path area checks read the room around the target: one ray out from each side of the way it
    /// faces, to the first solid geometry. The visibility checks read the same rays, stopped by a loose object too.
    /// A path's `GetDistance` with no reference reads the distance to the target.
    #[test]
    fn camera_paths_read_the_room_around_the_target_and_the_distance_to_it() {
        use byroredux_core::ecs::components::{CollisionShape, MotionType, RigidBodyData};
        use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue};
        let (mut world, npc) = scan_world();
        install_camera_paths(&mut world);
        world.insert_resource(byroredux_physics::PhysicsWorld::new());
        world.register::<byroredux_physics::RapierHandles>();
        // The target stands at (0, 0, -512) facing -Z: a wall ahead, one to its right, one behind, none left.
        let target = Vec3::new(0.0, 0.0, -512.0);
        // A loose crate stands 80 to its left: it hides the target but does not stop the camera.
        let crate_body = RigidBodyData { motion_type: MotionType::Dynamic, mass: 10.0, ..RigidBodyData::static_body() };
        for (offset, body) in [
            (Vec3::new(0.0, 0.0, -100.0), RigidBodyData::static_body()),
            (Vec3::new(60.0, 0.0, 0.0), RigidBodyData::static_body()),
            (Vec3::new(0.0, 0.0, 200.0), RigidBodyData::static_body()),
            (Vec3::new(-80.0, 0.0, 0.0), crate_body),
        ] {
            let wall = world.spawn();
            world.insert(wall, Transform::new(target + offset, Default::default(), 1.0));
            world.insert(wall, GlobalTransform::new(target + offset, Default::default(), 1.0));
            world.insert(wall, CollisionShape::Cuboid { half_extents: Vec3::splat(5.0) });
            world.insert(wall, body);
        }
        byroredux_physics::physics_sync_system(&world, 0.0);
        world.resource_mut::<byroredux_physics::PhysicsWorld>().update_query_pipeline();
        let player = world.resource::<PlayerEntity>().0.unwrap();
        world.insert(player, GlobalTransform { translation: Vec3::ZERO, rotation: Default::default(), scale: 1.0 });
        vats_scan(&world);
        let attack = torso(&world, npc);

        let context = action_context(&world, player, &attack, true, false);
        let free = context.area_free;
        for (side, got, wanted) in [("front", free.front, 95.0), ("right", free.right, 55.0), ("back", free.back, 195.0)] {
            assert!((got - wanted).abs() < 0.5, "{side}: {got}");
        }
        assert_eq!(free.left, AREA_FREE_RANGE);
        let visible = context.target_visible;
        for (side, got, wanted) in
            [("front", visible.front, 95.0), ("right", visible.right, 55.0), ("back", visible.back, 195.0), ("left", visible.left, 75.0)]
        {
            assert!((got - wanted).abs() < 0.5, "visible {side}: {got}");
        }
        world.insert_resource(context);

        let test = |function_index, comparator, value| Condition {
            function_index,
            comparator,
            comparand: ConditionValue::Literal(value),
            ..Default::default()
        };
        let picked = |world: &mut World, conditions: Vec<Condition>| {
            let mut loaded = world.resource_mut::<LoadedCellIndex>();
            let index = std::sync::Arc::get_mut(&mut loaded.0).expect("the fixture's only handle");
            index.camera_paths.get_mut(&0x601).unwrap().conditions = conditions;
            index.camera_paths.get_mut(&0x602).unwrap().conditions = Vec::new();
            drop(loaded);
            select_attack_camera(world, player).path
        };
        // GetDistance (1): the target is 512 away.
        assert_eq!(picked(&mut world, vec![test(1, ComparisonOp::Le, 600.0)]), Some(0x601));
        assert_eq!(picked(&mut world, vec![test(1, ComparisonOp::Ge, 600.0)]), Some(0x602));
        // GetVATS{Right 518, Left 519, Back 520, Front 521}AreaFree.
        // GetVATS{Right 525, Left 526, Back 527, Front 528}TargetVisible.
        for (function, room) in
            [(518, 55.0), (519, AREA_FREE_RANGE), (520, 195.0), (521, 95.0), (525, 55.0), (526, 75.0), (527, 195.0), (528, 95.0)]
        {
            assert_eq!(picked(&mut world, vec![test(function, ComparisonOp::Ge, room - 1.0)]), Some(0x601), "{function}");
            assert_eq!(picked(&mut world, vec![test(function, ComparisonOp::Ge, room + 1.0)]), Some(0x602), "{function}");
        }
    }

    /// #7727 - shots still queued on a target that died are dropped, with their AP given back, and the sequence goes on
    /// with the targets still up: no roll, no landing, no camera, no extra playback time for the dropped ones.
    #[test]
    fn attacks_queued_on_a_dead_target_are_dropped_and_refunded() {
        use byroredux_scripting::vats_context::VatsActionContext;
        let (mut world, npc) = scan_world();
        install_camera_paths(&mut world);
        world.insert_resource(VatsActionContext::default());
        // A second target, standing next to the first.
        let other = world.spawn();
        world.insert(other, GlobalTransform { translation: Vec3::new(40.0, 0.0, -512.0), rotation: Default::default(), scale: 1.0 });
        world.insert(other, ActorVitals { health: 0 });
        vats_scan(&world);
        let mut sure = torso(&world, npc);
        sure.hit_chance = 100.0;
        let mut elsewhere = sure.clone();
        elsewhere.entity = other;
        seed_ap(&world, 100.0);
        {
            let mut vats = world.resource_mut::<VatsState>();
            // Two on the first target, one on the second, then one more on the first.
            vats.queue = vec![sure.clone(), sure.clone(), elsewhere.clone(), sure.clone()];
            vats.ap_reserved = 4.0 * sure.ap_cost;
        }
        assert!(vats_confirm(&world));
        let charged = ap(&world);
        world.insert_resource(VatsClock(0.0));

        land(&world);
        assert_eq!(world.resource::<VatsState>().playback.as_ref().unwrap().next, 1);
        // The first target dies to that landing.
        world.remove::<byroredux_scripting::HitEvent>(npc);
        world.query_mut::<Dead>().unwrap().insert(npc, Dead);

        // Its second and fourth attacks are dropped; the one on the living target lands.
        let rolls = world.resource::<VatsState>().roll_state;
        land(&world);
        {
            let vats = world.resource::<VatsState>();
            let playback = vats.playback.as_ref().unwrap();
            assert_eq!(playback.next, 3, "the dropped attack was passed over and the next one landed");
            assert_ne!(vats.roll_state, rolls, "one roll: the living target's attack");
        }
        assert!(world.get::<byroredux_scripting::HitEvent>(npc).is_none(), "the corpse is not struck");
        assert!(world.get::<byroredux_scripting::HitEvent>(other).is_some());
        assert!((ap(&world) - (charged + sure.ap_cost)).abs() < 1e-3, "one dropped attack so far: {}", ap(&world));
        world.remove::<byroredux_scripting::HitEvent>(other);
        world.remove::<byroredux_scripting::HitShots>(other);
        world.remove::<byroredux_scripting::HitParts>(other);

        // The last attack is also on the corpse: it is dropped and the sequence ends.
        let (landings, _) = play_out(&mut world, npc, 0.0);
        assert!(landings.is_empty());
        assert_eq!(world.resource::<VatsState>().mode, VatsMode::None);
        assert!((ap(&world) - (charged + 2.0 * sure.ap_cost)).abs() < 1e-3, "both dropped attacks refunded: {}", ap(&world));
    }

    /// VATS-PERK-002 - *Is Fatal* is the damage funnel's outcome: the same two attacks on one target take the
    /// non-fatal path while it lives and the fatal path when it dies.
    #[test]
    fn the_camera_path_is_picked_on_what_the_hit_did() {
        use byroredux_scripting::vats_context::{query, VatsActionContext};
        let (mut world, npc) = scan_world();
        install_camera_paths(&mut world);
        {
            let mut loaded = world.resource_mut::<LoadedCellIndex>();
            let index = std::sync::Arc::get_mut(&mut loaded.0).expect("the fixture's only handle");
            for (path, wanted) in [(0x601, 1.0), (0x602, 0.0)] {
                index.camera_paths.get_mut(&path).unwrap().conditions = vec![vats_condition(query::IS_FATAL, wanted)];
            }
        }
        world.insert_resource(VatsActionContext::default());
        vats_scan(&world);
        let mut sure = torso(&world, npc);
        sure.hit_chance = 100.0;
        seed_ap(&world, 100.0);
        {
            let mut vats = world.resource_mut::<VatsState>();
            vats.queue = vec![sure.clone(), sure.clone()];
            vats.ap_reserved = 2.0 * sure.ap_cost;
        }
        assert!(vats_confirm(&world));
        world.insert_resource(VatsClock(0.0));

        // The first hit leaves the target alive.
        land(&world);
        assert_eq!(world.resource::<VatsState>().playback.as_ref().unwrap().camera.path, Some(0x602));
        assert!(!world.resource::<VatsActionContext>().fatal);

        // The second one's funnel kills it, between the landing and the pick.
        vats_playback_system(&world, 0.0);
        world.query_mut::<Dead>().unwrap().insert(npc, Dead);
        vats_camera_select_system(&world, 0.0);
        assert_eq!(world.resource::<VatsState>().playback.as_ref().unwrap().camera.path, Some(0x601));
        assert!(world.resource::<VatsActionContext>().fatal);
    }

    /// VATS-PLAY-007 - with no camera path loaded (or none whose conditions hold) the attack plays under the
    /// first-person fallback: no shot, the world as frozen as target select leaves it, actors unscaled.
    #[test]
    fn no_resolved_path_is_the_first_person_fallback() {
        let (mut world, npc) = scan_world();
        vats_scan(&world);
        let mut sure = torso(&world, npc);
        sure.hit_chance = 100.0;
        seed_ap(&world, 100.0);
        world.resource_mut::<VatsState>().queue = vec![sure.clone()];
        world.resource_mut::<VatsState>().ap_reserved = sure.ap_cost;
        assert!(vats_confirm(&world));
        world.insert_resource(VatsClock(0.0));
        land(&world);
        let vats = world.resource::<VatsState>();
        let camera = &vats.playback.as_ref().unwrap().camera;
        assert_eq!((camera.path, camera.shots.len()), (None, 0));
        assert_eq!(vats.world_time_scale(), 0.0);
        assert_eq!(vats.actor_time_scales(), (1.0, 1.0));
        assert!(world.get::<byroredux_scripting::HitEvent>(npc).is_some(), "the attack still landed");
    }

    /// VATS-PLAY-005 / -006 - the shots of a path run on the clock: a shot hands over to the next once its
    /// `max_time` has elapsed, a zero `max_time` never hands over, and the last shot stays.
    #[test]
    fn camera_shots_advance_on_their_max_time() {
        let shot = |form_id, max_time| crate::components::VatsShot {
            form_id,
            global_mult: 1.0,
            player_mult: 1.0,
            target_mult: 1.0,
            max_time,
            view: None,
        };
        let mut camera = VatsCamera { path: Some(1), shots: vec![shot(1, 1.0), shot(2, 0.5), shot(3, 0.0)], active: 0, elapsed: 0.0 };
        camera.advance(0.9);
        assert_eq!(camera.active, 0);
        camera.advance(0.2);
        assert_eq!(camera.active, 1, "1.1 s into a 1.0 s shot");
        assert!((camera.elapsed - 0.1).abs() < 1e-5, "the overshoot carries into the next shot");
        camera.advance(10.0);
        assert_eq!(camera.active, 2, "the long tick runs through the 0.5 s shot");
        camera.advance(100.0);
        assert_eq!(camera.active, 2, "a zero max_time never hands over, and the last shot stays");
        let mut none = VatsCamera::default();
        none.advance(5.0);
        assert!(none.active_shot().is_none());
    }

    #[test]
    fn cancel_death_and_cell_change_preserve_unspent_vats_action_points() {
        let exits: [fn(&World); 3] = [
            vats_cancel,
            end_vats_for_world_change,
            |world| vats_mode_system(world, 0.0),
        ];
        for (end, dies) in exits.into_iter().zip([false, false, true]) {
            let (mut world, npc) = scan_world();
            vats_scan(&world);
            seed_ap(&world, 100.0);
            assert_eq!(vats_queue_part(&world, npc, torso(&world, npc).part_index), Ok(()));
            if dies {
                let player = PlayerEntity::get(&world).unwrap();
                world.insert(player, Dead);
            }

            end(&world);

            assert_eq!(ap(&world), 100.0);
            let vats = world.resource::<VatsState>();
            assert_eq!(vats.mode, VatsMode::None);
            assert!(vats.queue.is_empty());
            assert_eq!(vats.ap_reserved, 0.0);
        }
    }

    /// #6422 — the queue ends where the AP does. 95 AP buys five 17-AP
    /// shots (85); the sixth (102) is refused with the figures, the
    /// reservation stays 85, and confirm charges exactly that.
    #[test]
    fn queue_refuses_a_part_the_pool_cannot_pay() {
        let (world, npc) = scan_world();
        vats_scan(&world);
        let torso = torso(&world, npc);
        seed_ap(&world, 95.0);
        for _ in 0..5 {
            assert_eq!(vats_queue_part(&world, npc, torso.part_index), Ok(()));
        }
        assert_eq!(
            vats_queue_part(&world, npc, torso.part_index),
            Err(VatsQueueRefusal::NotEnoughAp {
                needed: 102.0,
                available: 95.0
            })
        );
        let vats = world.resource::<VatsState>();
        assert_eq!(vats.queue.len(), 5, "the refused shot is not queued");
        assert!((vats.ap_reserved - 85.0).abs() < 1e-3);
        drop(vats);
        assert!(vats_confirm(&world));
        assert!((ap(&world) - 10.0).abs() < 1e-3, "{}", ap(&world));
    }

    /// Give the fixture's player a perk with one unconditional FO3/FNV entry: `function` with `value` on
    /// entry point `entry_point`.
    fn grant_hook_perk(world: &mut World, perk: u32, entry_point: u8, function: u8, value: f32) {
        use byroredux_core::character::{CharacterRulesProfile, Perks};
        use byroredux_plugin::esm::reader::GameKind;
        use byroredux_plugin::esm::records::{PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord};
        let mut perk_index = byroredux_plugin::esm::records::EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        perk_index.perks.insert(
            perk,
            PerkRecord {
                form_id: perk,
                entries: vec![PerkEntry {
                    rank: 0,
                    priority: 0,
                    body: PerkEntryBody::EntryPoint {
                        entry_point_index: entry_point,
                        function,
                        tab_count: 1,
                        param_type: 1,
                        function_data: PerkFunctionData::Float(value),
                        formatter: Vec::new(),
                        extra_flags: Vec::new(),
                        details: Default::default(),
                    },
                    condition_tabs: Vec::new(),
                }],
                ..Default::default()
            },
        );
        byroredux_scripting::perk_entry_points::install_perk_entry_points(world, &perk_index);
        let player = world.resource::<PlayerEntity>().0.unwrap();
        world.register::<Perks>();
        let mut perks = Perks::default();
        perks.set_rank(perk, 1);
        world.insert(player, perks);
    }

    /// Give the fixture's player the vanilla `ConcentratedFire` perk: one unconditional Set 1.0 on FO3/FNV
    /// entry point 33 (`Has Concentrated Fire`), form 0x44CAF in FalloutNV.esm.
    fn grant_concentrated_fire(world: &mut World) {
        grant_hook_perk(world, 0x0004_4CAF, 33, 1, 1.0);
    }

    #[test]
    fn vats_ap_cost_hook_prices_the_scan_and_the_reservation() {
        let (mut world, npc) = scan_world();
        // FalloutNV.esm MathWrath applies Multiply 0.9 to entry point 40.
        grant_hook_perk(&mut world, 0x0013_5EC3, 40, 3, 0.9);
        vats_scan(&world);
        let torso = torso(&world, npc);
        assert!((torso.ap_cost - 15.3).abs() < 1e-4);
        seed_ap(&world, 16.0);
        assert_eq!(vats_queue_part(&world, npc, torso.part_index), Ok(()));
        assert!(vats_confirm(&world));
        assert!((ap(&world) - 0.7).abs() < 1e-4);
    }

    #[test]
    fn vats_ap_regen_hook_scales_the_rate_for_the_player() {
        use byroredux_core::character::regen::{ActionPointsRegen, POOL_REGEN_DT, PoolRegenAccumulator, PoolRegenConfig};

        let (mut world, npc) = scan_world();
        // FalloutNV.esm DLC03NervesOfSteel applies Multiply 1.2 to entry point 39.
        grant_hook_perk(&mut world, 0x000E_2C49, 39, 3, 1.2);
        world.insert_resource(PoolRegenAccumulator::default());
        world.insert_resource(PoolRegenConfig {
            fatigue_avif: None,
            magicka_avif: None,
            willpower_avif: None,
            stunted_magicka_avif: None,
            tes_rates: None,
            action_points: Some(ActionPointsRegen { avif: 0x40AA, per_second: 3.6 }),
        });
        let player = PlayerEntity::get(&world).unwrap();
        world.insert(npc, ActorValues::default());
        for entity in [player, npc] {
            let values = world.get_mut::<ActorValues>(entity).unwrap();
            values.set_base(0x40AA, 100.0);
            values.apply_damage(0x40AA, 100.0);
        }

        vats_cancel(&world);
        pool_regen_tick_system(&world, POOL_REGEN_DT);
        assert!((ap(&world) - 3.6 * 1.2 * POOL_REGEN_DT).abs() < 1e-5);
        let npc_ap = world.get::<ActorValues>(npc).unwrap().current(0x40AA);
        assert!((npc_ap - 3.6 * POOL_REGEN_DT).abs() < 1e-5);
    }

    /// §10 Q6 — the player's *Calculate To Hit Chance* entries (FO3 / FNV hook 8) scale every scanned part's chance
    /// (VATS-PERK-003: `vats.status` shows the composed chance), the result stays under `fVATSMaxChance`, and a
    /// part the model zeroed (out of range) is not reopened.
    #[test]
    fn the_to_hit_perks_scale_the_scanned_chance_and_stay_under_the_cap() {
        let scanned = |factor: Option<f32>| {
            let (mut world, npc) = scan_world();
            if let Some(factor) = factor {
                grant_hook_perk(&mut world, 0x0001_0008, 8, 3, factor);
            }
            vats_scan(&world);
            let vats = world.resource::<VatsState>();
            let chances: Vec<f32> = vats.targets.iter().filter(|t| t.entity == npc).map(|t| t.hit_chance).collect();
            chances
        };
        let plain = scanned(None);
        assert!(plain.iter().any(|c| *c > 0.0), "{plain:?}");
        for (p, h) in plain.iter().zip(scanned(Some(0.5))) {
            assert!((h - p * 0.5).abs() < 1e-3, "x0.5: {p} -> {h}");
        }
        let cap = VatsModel::FALLOUT3.max_chance;
        for (p, h) in plain.iter().zip(scanned(Some(100.0))) {
            assert_eq!(h, if *p > 0.0 { cap } else { 0.0 }, "x100: {p} -> {h}");
        }
    }

    /// PERK-HOOK-004 — a confirmed sequence that kills restores the Player Kill AP Reward (hook 35, base 0); one
    /// that kills nothing restores nothing, and the sequence is settled once.
    #[test]
    fn a_vats_sequence_that_kills_restores_the_kill_ap_reward() {
        use byroredux_core::character::{CharacterRulesProfile, Perks};
        use byroredux_plugin::esm::reader::GameKind;
        use byroredux_plugin::esm::records::{PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord};
        const REWARD_PERK: u32 = 0x0004_4CB0;
        let (mut world, npc) = scan_world();
        let mut perk_index = byroredux_plugin::esm::records::EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        perk_index.perks.insert(
            REWARD_PERK,
            PerkRecord {
                form_id: REWARD_PERK,
                entries: vec![PerkEntry {
                    rank: 0,
                    priority: 0,
                    body: PerkEntryBody::EntryPoint {
                        entry_point_index: byroredux_scripting::perk_entry_points::fnv::PLAYER_KILL_AP_REWARD,
                        function: 2, // Add Value
                        tab_count: 3,
                        param_type: 1,
                        function_data: PerkFunctionData::Float(15.0),
                        formatter: Vec::new(),
                        extra_flags: Vec::new(),
                        details: Default::default(),
                    },
                    condition_tabs: Vec::new(),
                }],
                ..Default::default()
            },
        );
        byroredux_scripting::perk_entry_points::install_perk_entry_points(&mut world, &perk_index);
        let player = world.resource::<PlayerEntity>().0.unwrap();
        world.register::<Perks>();
        let mut perks = Perks::default();
        perks.set_rank(REWARD_PERK, 1);
        world.insert(player, perks);
        seed_ap(&world, 80.0);
        world.query_mut::<ActorValues>().unwrap().get_mut(player).unwrap().apply_damage(0x40AA, 60.0);
        assert_eq!(ap(&world), 20.0);

        world.resource_mut::<VatsState>().sequence_targets = vec![npc];
        vats_sequence_end_system(&world, 0.0);
        assert_eq!(ap(&world), 20.0, "nothing died: no reward");
        assert!(world.resource::<VatsState>().sequence_targets.is_empty(), "the sequence is settled");

        world.resource_mut::<VatsState>().sequence_targets = vec![npc];
        if let Some(mut dead) = world.query_mut::<Dead>() {
            dead.insert(npc, Dead);
        }
        vats_sequence_end_system(&world, 0.0);
        assert_eq!(ap(&world), 35.0, "a kill restored 15 AP");
        vats_sequence_end_system(&world, 0.0);
        assert_eq!(ap(&world), 35.0, "settled once");
    }

    /// #6422 — the model's own worked example (63 % -> 68 % -> 73 %), the cap, and the first shot unchanged.
    #[test]
    fn a_repeat_shot_gains_the_bonus_per_earlier_shot_and_caps() {
        let model = VatsModel::FALLOUT3;
        assert_eq!(concentrated_repeat_chance(63.0, 0, &model), 63.0);
        assert_eq!(concentrated_repeat_chance(63.0, 1, &model), 68.0);
        assert_eq!(concentrated_repeat_chance(63.0, 2, &model), 73.0);
        assert_eq!(concentrated_repeat_chance(93.0, 3, &model), model.max_chance, "capped at fVATSMaxChance");
    }

    /// #6422 — without the perk a repeat shot rolls at the scan's chance; with it, each further shot at the
    /// SAME part gains the bonus, and a different part is its own first shot.
    #[test]
    fn concentrated_fire_prices_repeat_shots_at_the_same_part() {
        let bonus = VatsModel::FALLOUT3.concentrated_fire_bonus;
        let queued_chances = |perk: bool| {
            let (mut world, npc) = scan_world();
            if perk {
                grant_concentrated_fire(&mut world);
            }
            vats_scan(&world);
            seed_ap(&world, 140.0);
            let (torso, head) = (torso(&world, npc), {
                let vats = world.resource::<VatsState>();
                vats.targets.iter().find(|t| t.entity == npc && t.part_name == "Head").cloned().unwrap()
            });
            for part in [&torso, &torso, &head, &torso] {
                assert_eq!(vats_queue_part(&world, npc, part.part_index), Ok(()));
            }
            let chances: Vec<f32> = world.resource::<VatsState>().queue.iter().map(|q| q.hit_chance).collect();
            (chances, torso.hit_chance, head.hit_chance)
        };

        let (plain, ..) = queued_chances(false);
        assert_eq!(plain[0], plain[1]);
        assert_eq!(plain[1], plain[3], "no perk: repeats roll at the scan's chance");

        let (perked, torso_first, head_first) = queued_chances(true);
        assert!((perked[0] - torso_first).abs() < 1e-4, "the first shot is unchanged");
        assert!((perked[1] - (torso_first + bonus).min(95.0)).abs() < 1e-3, "{perked:?}");
        assert!((perked[2] - head_first).abs() < 1e-4, "another part is its own first shot");
        assert!((perked[3] - (torso_first + 2.0 * bonus).min(95.0)).abs() < 1e-3, "{perked:?}");
    }

    #[test]
    fn a_shared_limb_condition_keeps_one_target_row_and_one_repeat_count() {
        let (mut world, npc) = scan_world();
        grant_concentrated_fire(&mut world);
        seed_ap(&world, 100.0);
        let change_table = |world: &World, chance| {
            let mut loaded = world.resource_mut::<LoadedCellIndex>();
            let index = Arc::get_mut(&mut loaded.0).unwrap();
            let parts = &mut index.body_parts.get_mut(&DEFAULT_BODY_PART_DATA).unwrap().parts;
            parts.truncate(2);
            let mut second_head = parts[0].clone();
            second_head.name = "Second head".into();
            second_head.to_hit_chance = chance;
            parts.push(second_head);
        };
        let head_row = |world: &World| {
            let vats = world.resource::<VatsState>();
            let mut rows = vats.targets.iter().filter(|row| row.entity == npc && row.limb_actor_value == 25);
            let first = rows.next().unwrap().clone();
            assert!(rows.next().is_none());
            first
        };

        change_table(&world, 90);
        vats_scan(&world);
        let selected = head_row(&world);
        assert_eq!(selected.part_name, "Second head");
        assert_eq!(vats_queue_part(&world, npc, selected.part_index), Ok(()));

        change_table(&world, 5);
        vats_scan(&world);
        let selected = head_row(&world);
        assert_eq!(selected.part_name, "Head");
        assert_eq!(vats_queue_part(&world, npc, selected.part_index), Ok(()));
        let vats = world.resource::<VatsState>();
        assert_eq!(vats.queue[1].hit_chance, selected.hit_chance + 5.0);
    }

    #[test]
    #[ignore = "requires the installed vanilla FalloutNV.esm"]
    fn vanilla_concentrated_fire_prices_three_vats_shots() {
        use byroredux_core::character::Perks;
        use byroredux_plugin::esm::test_paths;

        let path = test_paths::fnv_data_dir().join("FalloutNV.esm");
        if !path.is_file() {
            test_paths::require_or_skip(&path.display().to_string());
            return;
        }
        let master = std::fs::read(path).expect("read vanilla FalloutNV.esm");
        let index = byroredux_plugin::esm::parse_esm(&master).expect("parse vanilla FalloutNV.esm");
        let perk = index.perks.values().find(|perk| perk.editor_id == "ConcentratedFire").unwrap();

        let (mut world, npc) = scan_world();
        world.insert_resource(VatsModel::FALLOUT_NV);
        byroredux_scripting::perk_entry_points::install_perk_entry_points(&mut world, &index);
        let player = PlayerEntity::get(&world).unwrap();
        world.register::<Perks>();
        let mut perks = Perks::default();
        perks.set_rank(perk.form_id, 1);
        world.insert(player, perks);

        vats_scan(&world);
        seed_ap(&world, 100.0);
        let part_index = torso(&world, npc).part_index;
        // Hold the example's first-shot percentage fixed to isolate the loaded perk.
        world.resource_mut::<VatsState>().targets.iter_mut()
            .find(|part| part.entity == npc && part.part_index == part_index).unwrap().hit_chance = 63.0;
        for _ in 0..3 {
            assert_eq!(vats_queue_part(&world, npc, part_index), Ok(()));
        }
        let vats = world.resource::<VatsState>();
        let chances: Vec<f32> = vats.queue.iter().map(|part| part.hit_chance).collect();
        assert_eq!(chances, [63.0, 68.0, 73.0]);
    }

    /// Damage already spent (regen has not caught up) shrinks what can be
    /// queued: the gate reads `current`, not `base`.
    #[test]
    fn queue_gate_reads_the_current_pool_not_the_base() {
        let (world, npc) = scan_world();
        vats_scan(&world);
        let torso = torso(&world, npc);
        seed_ap(&world, 95.0);
        let player = world.resource::<PlayerEntity>().0.unwrap();
        world
            .query_mut::<ActorValues>()
            .unwrap()
            .get_mut(player)
            .unwrap()
            .apply_damage(0x40AA, 80.0);
        assert!(matches!(
            vats_queue_part(&world, npc, torso.part_index),
            Err(VatsQueueRefusal::NotEnoughAp { .. })
        ));
    }

    /// #6469 — with no VATS mode up there is nothing to queue into or confirm: a
    /// dead or absent player cannot land VATS hits from the console.
    #[test]
    fn queue_and_confirm_refuse_outside_vats() {
        let (world, npc) = scan_world();
        vats_scan(&world);
        let torso = torso(&world, npc);
        seed_ap(&world, 140.0);
        assert_eq!(vats_queue_part(&world, npc, torso.part_index), Ok(()));
        world.resource_mut::<VatsState>().exit_all();
        // `exit_all` cleared the queue; refill it by hand as a stale reservation would.
        {
            let mut vats = world.resource_mut::<VatsState>();
            vats.queue.push(torso.clone());
            vats.ap_reserved = 17.0;
        }
        assert_eq!(
            vats_queue_part(&world, npc, torso.part_index),
            Err(VatsQueueRefusal::NotInVats)
        );
        assert!(!vats_confirm(&world), "no mode, no execution");
        assert_eq!(ap(&world), 140.0, "and no AP was spent");
        assert!(world.get::<byroredux_scripting::HitEvent>(npc).is_none());
    }

    /// A confirm whose reservation exceeds the pool (hand-built or stale)
    /// refuses and leaves both the pool and the queue untouched.
    #[test]
    fn confirm_refuses_an_overdrawn_reservation() {
        let (world, npc) = scan_world();
        vats_scan(&world);
        let torso = torso(&world, npc);
        seed_ap(&world, 10.0);
        {
            let mut vats = world.resource_mut::<VatsState>();
            vats.queue.push(torso);
            vats.ap_reserved = 17.0;
        }
        assert!(!vats_confirm(&world));
        assert_eq!(ap(&world), 10.0);
        assert_eq!(world.resource::<VatsState>().queue.len(), 1);
    }

    /// #6422 — no equipped weapon: the scan yields nothing (it used to
    /// price every part at `f32::MAX` AP).
    #[test]
    fn a_weaponless_scan_yields_no_targets() {
        let (mut world, _npc) = scan_world();
        let player = world.resource::<PlayerEntity>().0.unwrap();
        world.remove::<EquippedWeapon>(player);
        vats_scan(&world);
        assert!(world.resource::<VatsState>().targets.is_empty());
    }

    /// #6422 / #6440 / VATS-PLAY-002 - `HitEvent` is one component per entity and the funnel reads it the frame it
    /// is raised, so each landed shot is its own one-shot event (the funnel applies the target's per-shot defences
    /// to each); the landings together deal what the folded event did.
    #[test]
    fn landed_shots_at_one_target_land_as_one_shot_events() {
        let (mut world, npc) = scan_world();
        vats_scan(&world);
        let mut sure = torso(&world, npc);
        sure.hit_chance = 100.0; // a roll is always < 100
        seed_ap(&world, 95.0);
        {
            let mut vats = world.resource_mut::<VatsState>();
            for _ in 0..3 {
                vats.queue.push(sure.clone());
            }
            vats.ap_reserved = 3.0 * sure.ap_cost;
        }
        let player = world.resource::<PlayerEntity>().0.unwrap();
        let one_shot = crate::combat::attack_damage_against(&world, player, npc);
        assert!(one_shot > 0.0, "fixture must deal damage");
        assert!(vats_confirm(&world));
        let (landings, _) = play_out(&mut world, npc, 0.0);
        assert_eq!(landings.len(), 3, "each landed shot raises its own event");
        for landing in &landings {
            assert!((landing.damage - one_shot).abs() < 1e-3, "{} vs {one_shot}", landing.damage);
            // #6440 — the funnel needs the count to apply DT once per shot.
            assert_eq!(landing.shots, 1);
        }
    }

    /// VATS-LIMB-001 - `vats.limbs` reports the limb table, the condition value each part names, and which are
    /// crippled (at or below zero); a part whose condition the actor does not carry reports none rather than 0.
    #[test]
    fn the_limb_report_names_each_parts_condition_and_crippled_state() {
        let (mut world, npc) = scan_world();
        // The head names value 25 (Perception condition), the torso 26 (Endurance): cripple the head only.
        world.insert(npc, ActorValues::from_pairs([(0x5D5, 0.0), (0x5D6, 100.0)]));
        let report = limb_report(&world, npc).expect("an actor with a form id");
        assert_eq!(report.table, "DefaultBodyPartData");
        let rows: Vec<_> = report.rows.iter().map(|r| (r.name.as_str(), r.body_location, r.condition, r.crippled())).collect();
        assert_eq!(rows, [("Head", 1, Some(0.0), true), ("Torso", 0, Some(100.0), false)]);

        // An actor carrying no such value is not reported crippled: the absent-AV default of 0 is not a limb at 0.
        world.insert(npc, ActorValues::from_pairs([]));
        let bare = limb_report(&world, npc).unwrap();
        assert!(bare.rows.iter().all(|row| row.condition.is_none() && !row.crippled()));

        let text = crate::commands::format_limbs(npc, &report, Some(byroredux_core::character::DismemberRecord { gone: 0b10, killing_blow: Some(1) }));
        assert!(text.contains("Head loc=1 dmg_mult=2.00 condition=0 crippled"), "{text}");
        assert!(text.contains("Torso loc=0 dmg_mult=1.00 condition=100 healthy"), "{text}");
        assert!(text.contains("gone=[1] killing_blow=Some(1)"), "{text}");
        // A non-actor has no report.
        let object = world.spawn();
        assert!(limb_report(&world, object).is_none());
    }

    /// VATS-LIMB-001 / §6 row 4 - an actor whose limb table does not resolve says so instead of reporting an empty
    /// table as if it were one.
    #[test]
    fn an_actor_with_no_limb_table_reports_it_unresolved() {
        let (mut world, npc) = scan_world();
        world.insert_resource(crate::components::LoadedCellIndex(std::sync::Arc::new(
            byroredux_plugin::esm::records::EsmIndex::default(),
        )));
        let report = limb_report(&world, npc).unwrap();
        assert!(report.table.starts_with("unresolved"), "{}", report.table);
        assert!(report.rows.is_empty());
    }

    /// VATS-LIMB-002 / -003 - a landed shot reaches the funnel with the part it struck, at that part's `BPND`
    /// damage multiplier: two torso shots (x1) and a head shot (x2) at one target land in queue order, each as a
    /// one-shot event whose single strike names its body location.
    #[test]
    fn a_vats_hit_carries_the_part_it_struck_at_the_parts_multiplier() {
        let (mut world, npc) = scan_world();
        vats_scan(&world);
        let mut torso = torso(&world, npc);
        torso.hit_chance = 100.0;
        let mut head = world
            .resource::<VatsState>()
            .targets
            .iter()
            .find(|t| t.entity == npc && t.part_name == "Head")
            .cloned()
            .expect("the head is in the scan");
        head.hit_chance = 100.0;
        assert_eq!((torso.damage_mult, torso.body_location), (1.0, Some(0)));
        assert_eq!((head.damage_mult, head.body_location), (2.0, Some(1)), "the scan carries the part data");
        seed_ap(&world, 140.0);
        {
            let mut vats = world.resource_mut::<VatsState>();
            vats.queue = vec![torso.clone(), head.clone(), torso.clone()];
            vats.ap_reserved = 2.0 * torso.ap_cost + head.ap_cost;
        }
        let player = world.resource::<PlayerEntity>().0.unwrap();
        let shot = crate::combat::attack_damage_against(&world, player, npc);
        assert!(shot > 0.0);
        assert!(vats_confirm(&world));
        let (landings, _) = play_out(&mut world, npc, 0.0);
        let locations: Vec<_> = landings.iter().map(|l| l.strikes.iter().map(|s| s.body_location).collect::<Vec<_>>()).collect();
        assert_eq!(locations, [[Some(0)], [Some(1)], [Some(0)]], "each shot names the part it struck, in queue order");
        let damages: Vec<f32> = landings.iter().map(|l| l.damage).collect();
        for (got, want) in damages.iter().zip([shot, 2.0 * shot, shot]) {
            assert!((got - want).abs() < 1e-3, "{damages:?} vs the part-adjusted shots");
        }
        for landing in &landings {
            assert_eq!(landing.strikes.len(), 1);
            assert!((landing.strikes[0].damage - landing.damage).abs() < 1e-3);
        }
    }

    /// #6484 — the cover fan's own-body set groups every body of one actor together and keeps
    /// other actors' bodies out of it.
    #[test]
    fn bodies_group_by_their_owning_actor() {
        use byroredux_physics::RigidBodyHandle;
        let body = |index| RigidBodyHandle::from_raw_parts(index, 0);
        let (a, b) = (EntityId::from(1u32), EntityId::from(2u32));
        let grouped = group_bodies_by_target([(a, body(0)), (b, body(1)), (a, body(2)), (a, body(0))]);
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[&a], HashSet::from([body(0), body(2)]));
        assert_eq!(grouped[&b], HashSet::from([body(1)]));
    }

    /// #8141 — the VATS helper event: hooks 28 (Mysterious Stranger), 41 (Miss Fortune) and 67 (VATS HelperChance)
    /// compose at sequence end. With a certain chance the helper's unique weapon shot is queued and its misc-stat
    /// counter rises; a target above `iVATSStrangerMaxHP` or no helper perk never calls one.
    #[test]
    fn vats_helper_perks_call_a_helper_at_sequence_end() {
        use byroredux_core::character::{CharacterRulesProfile, Perks};
        use byroredux_plugin::esm::reader::GameKind;
        use byroredux_plugin::esm::records::common::CommonItemFields;
        use byroredux_plugin::esm::records::{
            EsmIndex, ItemKind, ItemRecord, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord,
        };
        use byroredux_scripting::perk_entry_points::{fnv, install_perk_entry_points};
        use byroredux_scripting::{MiscStats, PendingTrapHits};
        use std::sync::Arc;
        const STRANGER_PERK: u32 = 0x31DBC;
        const FORTUNE_PERK: u32 = 0x137800;
        const FRIENDLY_PERK: u32 = 0x15EAE3;
        const HEALTH: u32 = 0x2D4;
        const STRANGER_GUN: u32 = 0x10;
        const FORTUNE_GUN: u32 = 0x11;
        let entry = |hook, function, value| PerkEntry {
            rank: 0,
            priority: 0,
            body: PerkEntryBody::EntryPoint {
                entry_point_index: hook,
                function,
                tab_count: 1,
                param_type: 1,
                function_data: PerkFunctionData::Float(value),
                formatter: Vec::new(),
                extra_flags: Vec::new(),
                details: Default::default(),
            },
            condition_tabs: Vec::new(),
        };
        let mut perk_index = EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        for (form, hook, function, value) in [
            (STRANGER_PERK, fnv::MYSTERIOUS_STRANGER, 1, 1.0),
            (FORTUNE_PERK, fnv::MISS_FORTUNE, 1, 1.0),
            (FRIENDLY_PERK, fnv::VATS_HELPER_CHANCE, 3, 2.0),
        ] {
            perk_index.perks.insert(
                form,
                PerkRecord { form_id: form, entries: vec![entry(hook, function, value)], ..Default::default() },
            );
        }
        let misses_half = (1u32..)
            .find(|state| {
                let next = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (next >> 16) as f32 / 65_536.0 >= 0.5
            })
            .expect("a deterministic VATS die state that misses a half roll");
        let setup = |ranks: &[(u32, u8)], target_health: f32, odds: f32, roll_state: u32| {
            let (mut world, npc) = scan_world();
            let loaded = world.remove_resource::<LoadedCellIndex>().expect("the scan fixture has an index");
            let mut index = Arc::try_unwrap(loaded.0).unwrap_or_else(|_| panic!("the fixture index is unique"));
            let gun = |form, editor_id: &str, damage| ItemRecord {
                form_id: form,
                common: CommonItemFields { editor_id: editor_id.into(), ..Default::default() },
                kind: ItemKind::weapon_stub(damage, 6),
            };
            index.items.insert(STRANGER_GUN, gun(STRANGER_GUN, "MysteriousStranger44Magnum", 9000));
            index.items.insert(FORTUNE_GUN, gun(FORTUNE_GUN, "WeaponNVMissFortuneGun", 10));
            // The app's lookup is case-insensitive against the authored EDID.
            if let Some(item) = index.items.get_mut(&FORTUNE_GUN) {
                item.common.editor_id = "WeapNVMissFortuneGun".into();
            }
            world.insert_resource(LoadedCellIndex(Arc::new(index)));
            install_perk_entry_points(&mut world, &perk_index);
            world.register::<Perks>();
            let player = world.resource::<PlayerEntity>().0.unwrap();
            let mut perks = Perks::default();
            for &(perk, rank) in ranks {
                perks.set_rank(perk, rank);
            }
            world.insert(player, perks);
            world.insert(npc, ActorVitals { health: HEALTH });
            world.insert(npc, ActorValues::from_pairs([(HEALTH, target_health)]));
            world.insert_resource(MiscStats::default());
            world.insert_resource(PendingTrapHits::default());
            world.insert_resource(VatsModel { stranger_odds: odds, ..VatsModel::FALLOUT_NV });
            world.resource_mut::<VatsState>().roll_state = roll_state;
            (world, npc, player)
        };
        let hits = |world: &World| world.resource::<PendingTrapHits>().0.clone();

        let (world, npc, player) = setup(&[(STRANGER_PERK, 1)], 100.0, 1.0, 1);
        world.resource_mut::<VatsState>().sequence_targets = vec![npc];
        vats_sequence_end_system(&world, 0.0);
        assert_eq!(world.resource::<MiscStats>().get("Mysterious Stranger Visits"), 1);
        let queued = hits(&world);
        assert_eq!(queued.len(), 1, "one .44 Magnum shot");
        assert_eq!((queued[0].target, queued[0].trap, queued[0].damage), (npc, player, 9000.0));

        let (world, npc, _) = setup(&[(FORTUNE_PERK, 1)], 100.0, 1.0, 1);
        world.resource_mut::<VatsState>().sequence_targets = vec![npc];
        vats_sequence_end_system(&world, 0.0);
        assert_eq!(world.resource::<MiscStats>().get("Miss Fortunate Occurrences"), 1);
        assert_eq!(hits(&world)[0].damage, 10.0, "Miss Fortune's Bad Luck Bringer");

        // Both perks still trigger one shared roll and one visit, never two helpers.
        let (world, npc, _) = setup(&[(STRANGER_PERK, 1), (FORTUNE_PERK, 1)], 100.0, 1.0, 1);
        world.resource_mut::<VatsState>().sequence_targets = vec![npc];
        vats_sequence_end_system(&world, 0.0);
        let (visits, fortunes) = {
            let stats = world.resource::<MiscStats>();
            (
                stats.get("Mysterious Stranger Visits"),
                stats.get("Miss Fortunate Occurrences"),
            )
        };
        assert_eq!(visits + fortunes, 1);
        assert_eq!(hits(&world).len(), 1);

        // Hook 67 (Friendly Help, Multiply 2.0) turns a 0.5 base chance into 1.0 on a die that misses 0.5.
        let (world, npc, _) = setup(&[(STRANGER_PERK, 1)], 100.0, 0.5, misses_half);
        world.resource_mut::<VatsState>().sequence_targets = vec![npc];
        vats_sequence_end_system(&world, 0.0);
        assert!(hits(&world).is_empty(), "a 0.5 base chance misses this die without hook 67");
        let (world, npc, _) = setup(
            &[(STRANGER_PERK, 1), (FRIENDLY_PERK, 1)],
            100.0,
            0.5,
            misses_half,
        );
        world.resource_mut::<VatsState>().sequence_targets = vec![npc];
        vats_sequence_end_system(&world, 0.0);
        assert_eq!(hits(&world).len(), 1, "Friendly Help doubles a 0.5 chance to 1.0");
        assert_eq!(world.resource::<MiscStats>().get("Mysterious Stranger Visits"), 1);
        // With both helper flags, the doubled chance still makes one shared roll and calls one helper.
        let (world, npc, _) = setup(
            &[(STRANGER_PERK, 1), (FORTUNE_PERK, 1), (FRIENDLY_PERK, 1)],
            100.0,
            0.5,
            misses_half,
        );
        world.resource_mut::<VatsState>().sequence_targets = vec![npc];
        vats_sequence_end_system(&world, 0.0);
        let (visits, fortunes) = {
            let stats = world.resource::<MiscStats>();
            (
                stats.get("Mysterious Stranger Visits"),
                stats.get("Miss Fortunate Occurrences"),
            )
        };
        assert_eq!(visits + fortunes, 1, "one shared helper roll, never two helpers");
        assert_eq!(hits(&world).len(), 1);

        // The chance needs the flag, the target needs to be under iVATSStrangerMaxHP, and the helper needs a perk.
        let (world, npc, _) = setup(&[(STRANGER_PERK, 1)], 200.0, 1.0, 1);
        world.resource_mut::<VatsState>().sequence_targets = vec![npc];
        vats_sequence_end_system(&world, 0.0);
        assert!(hits(&world).is_empty(), "target above fVATSStrangerMaxHP");
        let (world, npc, _) = setup(&[(STRANGER_PERK, 1)], 100.0, 0.0, 1);
        world.resource_mut::<VatsState>().sequence_targets = vec![npc];
        vats_sequence_end_system(&world, 0.0);
        assert!(hits(&world).is_empty(), "zero chance");
        let (world, npc, _) = setup(&[(FRIENDLY_PERK, 1)], 100.0, 1.0, 1);
        world.resource_mut::<VatsState>().sequence_targets = vec![npc];
        vats_sequence_end_system(&world, 0.0);
        assert!(hits(&world).is_empty(), "no helper flag");
    }

}
