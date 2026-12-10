//! First playable melee-combat vertical slice.
//!
//! A physical Attack action casts from the active camera, resolves a hit
//! ragdoll bone through [`ActorColliderOwner`], and emits the canonical
//! scripting [`HitEvent`]. A same-frame consumer applies weapon/unarmed
//! damage to the target's Health actor value and owns the alive→dead
//! transition. Transient HitEvent cleanup remains in the scripting Late stage.

use byroredux_core::animation::AnimationPlayer;
use byroredux_core::character::{
    CharacterLevel, CharacterRuleset, DerivedOutput, DerivedScope, MeleeDamageConfig,
};
use byroredux_core::ecs::components::{
    ActorValues, ActorVitals, CreatureAttack, Dead, EquippedWeapon,
};
use byroredux_core::ecs::storage::{Component, EntityId};
use std::collections::HashMap;
use byroredux_core::ecs::{Resource, SparseSetStorage, World};

use crate::components::AnimationTarget;
use crate::interaction::{camera_ray, ActionState, InputAction};
use crate::systems::{PlayerEntity, PlayerMode};

/// Camera-forward melee reach in Bethesda units — the unarmed / no-weapon
/// baseline where the game has no `fCombatDistance` reach (Starfield) or no
/// load order is installed. Elsewhere the baseline is the load order's
/// `fCombatDistance`, else the profile's default for it ([`melee_reach_baseline`],
/// LMC-SET-002). `EquippedWeapon::reach` is an authored *multiplier* on the
/// baseline (`fCombatDistance * NPCScale * Reach`), not an absolute distance.
pub(crate) const MELEE_REACH_BU: f32 = 180.0;
/// #5160 — the swing's swept corridor radius (BU). A swing resolves through
/// a ball cast along the camera ray, not a zero-width line: authored actor
/// bone colliders are 16-18 BU boxes with real gaps, and a line aimed dead
/// centre on an actor can pass between two bones (the GSSettlerCM repro
/// where 1.6° of pitch decided hit vs miss). 12 BU ≈ an 18 cm blade sweep —
/// wide enough to bridge adjacent bone gaps, narrow enough that a genuinely
/// clear miss stays a miss.
pub(crate) const MELEE_SWING_CORRIDOR_RADIUS_BU: f32 = 12.0;
/// One attack edge per cooldown. Holding Attack never auto-repeats because
/// ActionState contributes only the initial press edge. This is the
/// unarmed / no-weapon baseline; `EquippedWeapon::speed` is an authored
/// cadence multiplier (>1.0 = faster attacks, matching the CS wiki's
/// "numbers greater than one mean a fast weapon") that divides it.
pub(crate) const MELEE_COOLDOWN_SECONDS: f32 = 0.45;
/// Authored player records may start without a weapon. Keep that state
/// playable with one explicit unarmed damage rule instead of inventing an
/// item/equipment record.
pub(crate) const UNARMED_DAMAGE: f32 = 8.0;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CombatTraceEntry {
    pub(crate) target: Option<EntityId>,
    /// The hit's damage before the target's defenses (Block, Damage
    /// Threshold) — what the aggressor's weapon and perks produced.
    pub(crate) incoming: f32,
    /// The damage applied.
    pub(crate) damage: f32,
    pub(crate) health_before: Option<f32>,
    pub(crate) health_after: Option<f32>,
    pub(crate) killed: bool,
    pub(crate) outcome: String,
}

/// Session-wide melee telemetry: counters and the last resolved
/// attack/hit/death, for `combat.status` and smoke-test evidence.
///
/// #3709 (ECS-P2-06) — `cooldown_remaining`/`blocking` used to live here
/// too, but those are per-combatant facts, not session-global ones; a
/// single `Resource` field can only ever represent one combatant's
/// cooldown/block state at a time, and two combatants would have shared one
/// cooldown clock. Split out to [`MeleeState`], a per-entity component.
///
/// #7801 — `hits_landed`, `kills` and `last` cover every combatant, NPCs
/// included. The `player_*` fields are the player's own share of them
/// (`combat.status player`); `attacks_started` counts only the player.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct CombatState {
    pub(crate) attacks_started: u64,
    pub(crate) hits_landed: u64,
    pub(crate) kills: u64,
    pub(crate) last: Option<CombatTraceEntry>,
    pub(crate) player_hits: u64,
    pub(crate) player_kills: u64,
    pub(crate) player_last: Option<CombatTraceEntry>,
}

impl Resource for CombatState {}

impl CombatState {
    /// Keep the player's entry apart too, so that an NPC's strike does not
    /// replace the only record of the player's swing (#7801).
    fn record(&mut self, by_player: bool, entry: CombatTraceEntry) {
        if by_player {
            self.player_last = Some(entry.clone());
        }
        self.last = Some(entry);
    }
}

/// Per-combatant melee timing: this entity's own attack-cooldown clock and
/// block-held flag. #3709 (ECS-P2-06) — split out of [`CombatState`],
/// which could only ever represent one combatant since it was a
/// `Resource`. `SparseSetStorage` matches the sibling per-actor behavior
/// components in `crate::components` (e.g. `AnimationTarget`) — most
/// entities never fight, so a dense/packed storage would waste space.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct MeleeState {
    pub(crate) cooldown_remaining: f32,
    pub(crate) blocking: bool,
}

impl Component for MeleeState {
    type Storage = SparseSetStorage<Self>;
}

/// Death transitions produced inside parallel systems are queued here and
/// reconciled by one Late-stage exclusive sink. The persisted [`Dead`] marker
/// is the fact; this queue only defers the structural AI/animation/ragdoll
/// consequences until it is safe to mutate their component storages.
#[derive(Debug, Default)]
pub(crate) struct PendingDeathReconciliations {
    actors: Vec<EntityId>,
    /// Corpses a cell load is still assembling (#6133): authored Starts-Dead
    /// actors and parked-dead restores. Reconciling one builds its awake
    /// ragdoll from the current bone poses, and statics later in the cell's
    /// reference order have no collider yet, so the body would fall past
    /// them. They wait here until the cell's reference load completes
    /// ([`release_held_dead_actor_reconciliations`]) and then join `actors`.
    held: Vec<EntityId>,
}

impl Resource for PendingDeathReconciliations {}

#[cfg(test)]
impl PendingDeathReconciliations {
    /// The actors awaiting the Late-stage sink, in queue order.
    pub(crate) fn queued(&self) -> &[EntityId] {
        &self.actors
    }

    /// The corpses held back until their cell's reference load completes.
    pub(crate) fn held(&self) -> &[EntityId] {
        &self.held
    }
}

pub(crate) fn queue_dead_actor_reconciliation(world: &World, actor: EntityId) {
    let Some(mut pending) = world.try_resource_mut::<PendingDeathReconciliations>() else {
        log::error!("PendingDeathReconciliations missing; actor {actor} remains unreconciled");
        return;
    };
    if !pending.actors.contains(&actor) {
        pending.actors.push(actor);
    }
}

/// Queue a corpse's death teardown like [`queue_dead_actor_reconciliation`],
/// but hold it until the cell load that is spawning it completes (#6133): the
/// ragdoll is dynamic and awake from the first step, so building it before the
/// cell's later statics have colliders drops the body past them. Used only by
/// the load-time corpse stamps (`apply_starts_dead`, the parked-dead restore);
/// every runtime death queues immediately.
pub(crate) fn queue_dead_actor_reconciliation_after_cell_load(world: &World, actor: EntityId) {
    let Some(mut pending) = world.try_resource_mut::<PendingDeathReconciliations>() else {
        log::error!("PendingDeathReconciliations missing; actor {actor} remains unreconciled");
        return;
    };
    if !pending.actors.contains(&actor) && !pending.held.contains(&actor) {
        pending.held.push(actor);
    }
}

/// A cell's reference load completed (or a resident-restore sweep finished):
/// hand the corpses it held to the Late-stage sink. Statics spawned by the
/// load register their colliders at the next physics sync, which runs before
/// that sink in the same scheduler pass.
pub(crate) fn release_held_dead_actor_reconciliations(world: &World) {
    let Some(mut pending) = world.try_resource_mut::<PendingDeathReconciliations>() else {
        return;
    };
    let held = std::mem::take(&mut pending.held);
    for actor in held {
        if !pending.actors.contains(&actor) {
            pending.actors.push(actor);
        }
    }
}

/// Physical Attack/Block action frontend and melee-hit producer.
pub(crate) fn combat_input_system(world: &World, dt: f32) {
    let (attack_pressed, block_held, ready_pressed) = world
        .try_resource::<ActionState>()
        .map(|actions| {
            (
                actions.was_pressed(InputAction::Attack),
                actions.is_held(InputAction::Block),
                actions.was_pressed(InputAction::ReadyWeapon),
            )
        })
        .unwrap_or((false, false, false));

    // Resolved once up front: both the cooldown arm below and the reach
    // used for the ray cast need the equipped weapon.
    let aggressor = PlayerEntity::get(world);

    // Player-archery BOW-DRW-001: a bow draws and releases through `bow::player_bow_system`; it is never a melee
    // swing, so its attack edge arms no swing and no cooldown here.
    let attack_pressed = attack_pressed && !crate::bow::bow_in_hand(world);

    // #3033 — the eligibility gate must be read BEFORE the `CombatState`
    // mutation, not after it. Pre-fix the attack edge was consumed, the
    // cooldown armed and `attacks_started` incremented, and only *then* was
    // the mode checked — so a fly-cam session inflated the swing counter and
    // reported a cooldown the player never incurred, corrupting the very
    // telemetry `combat.status` (the P2 gate's console surface) reads.
    let can_swing = world
        .try_resource::<PlayerMode>()
        .is_some_and(|mode| *mode == PlayerMode::Character)
        // #4701 — a dead player's attack edge is not a swing either; #7337 —
        // nor one a script's DisablePlayerControls locked out.
        && crate::systems::player_may_fight(world);

    // #7337 — read once, outside `MeleeState`'s write guard below.
    let fight_allowed = crate::systems::player_may_fight(world);
    if ready_pressed
        && let Some(player) = aggressor {
            toggle_ready_weapon(world, player, can_swing);
        }

    // #3697 (ECS-P2-01) — resolved before `CombatState`'s write guard opens,
    // not from inside it. `attack_cooldown_seconds` reads `EquippedWeapon`,
    // and calling it while `try_resource_mut::<CombatState>()` is still held
    // records a `CombatState(write) -> EquippedWeapon(read)` edge in the
    // global lock-order graph — exactly the "snapshot into an owned local
    // and drop your guards before calling a helper that locks" pattern
    // `crates/core/src/ecs/world.rs`'s house rule forbids. Cheap either way
    // (one component lookup), so precomputing it unconditionally rather
    // than only on the frames that arm a cooldown is the simpler flattening.
    let armed_cooldown = aggressor.map_or(MELEE_COOLDOWN_SECONDS, |aggressor| {
        attack_cooldown_seconds(world, aggressor)
    });

    // #3709 (ECS-P2-06) — cooldown/blocking are per-combatant facts, tracked
    // on `MeleeState` (the aggressor entity's own component), not on the
    // session-global `CombatState` resource; without an aggressor entity
    // there is nowhere to attach that state, and no attack could resolve
    // past the `let Some(aggressor) = aggressor else { record_miss(...) }`
    // bail below regardless.
    let attack_ready = match aggressor {
        Some(aggressor) => world.query_mut::<MeleeState>().is_some_and(|mut melee| {
            if melee.get_mut(aggressor).is_none() {
                melee.insert(aggressor, MeleeState::default());
            }
            let state = melee
                .get_mut(aggressor)
                .expect("just inserted if it was missing");
            // Continuous state, not an edge: the cooldown clock and the
            // block flag keep tracking in every mode, so entering and
            // leaving fly-cam neither freezes a running cooldown nor
            // strands `blocking` true.
            // #7337 — a locked-out player does not hold a guard either.
            state.blocking = block_held && fight_allowed;
            state.cooldown_remaining = (state.cooldown_remaining - dt.max(0.0)).max(0.0);
            if attack_pressed && can_swing && state.cooldown_remaining <= 0.0 {
                state.cooldown_remaining = armed_cooldown;
                true
            } else {
                false
            }
        }),
        None => false,
    };
    if attack_ready {
        if let Some(mut state) = world.try_resource_mut::<CombatState>() {
            state.attacks_started = state.attacks_started.saturating_add(1);
        }
        // M65 (SNK-DET-016) — the attack's sound, the weapon's `VNAM` level, for the next detection tick.
        if let Some(aggressor) = aggressor {
            note_attack_noise(world, aggressor);
        }
    }
    if !attack_ready {
        if attack_pressed {
            let cooldown = aggressor.and_then(|actor| {
                world
                    .query::<MeleeState>()
                    .and_then(|q| q.get(actor).map(|state| state.cooldown_remaining))
            });
            log::debug!(
                "combat.input: attack edge rejected player={aggressor:?} can_swing={can_swing} cooldown={cooldown:?} dt={dt}"
            );
        }
        // Deliberately NOT `record_miss`: every miss reason below describes a
        // swing that happened and failed to connect. A press outside
        // character mode (or during cooldown) is not a swing at all, so
        // `CombatState.last` keeps the previous real attempt rather than
        // being overwritten by a non-event. #3033.
        return;
    }

    let Some(aggressor) = aggressor else {
        record_miss(world, "no player entity");
        return;
    };
    let Some((origin, direction)) = camera_ray(world) else {
        record_miss(world, "no active camera ray");
        return;
    };

    // A gun fires: one round of the ammunition the player carries, as a projectile along the
    // camera's aim. A melee weapon (or none) swings below.
    if fire_player_gun(world, aggressor, origin, direction) {
        return;
    }
    if world.has::<EquippedWeapon>(aggressor) {
        draw_weapon(world, aggressor);
    }

    let reach = attack_reach_bu(world, aggressor);
    let (target, collider_entity) = match actor_in_reach(world, aggressor, origin, direction, reach, MELEE_SWING_CORRIDOR_RADIUS_BU) {
        Ok(found) => found,
        Err(why) => {
            record_miss(world, why.melee_message());
            return;
        }
    };

    let damage = attack_damage_against(world, aggressor, target);
    // M65 (SNK-ATK-001, -003) — the sneaking player's strike on an unaware target.
    let (damage, sneak_attack) = sneak_strike(world, aggressor, target, damage);
    // #7302 — resolved before the events guard is taken (it reads `EquippedWeapon` and the
    // loaded-cell index), as the VATS producer does: nothing is acquired under the HitEvent write.
    let ignores_resistance = weapon_ignores_resistance(world, aggressor);
    let physical = wielded_weapon_base_damage(world, aggressor).map(byroredux_scripting::events::PhysicalHit::from_attacker);
    let Some(mut events) = world.query_mut::<byroredux_scripting::HitEvent>() else {
        record_miss(world, "HitEvent storage is not registered");
        return;
    };
    events.insert(
        target,
        byroredux_scripting::HitEvent {
            aggressor,
            // Equipped weapons are inventory records rather than standalone
            // ECS entities today. Use the aggressor as the source until item
            // instances acquire stable entities; the damage that weapon was
            // worth rides on the event itself (`damage` below) rather than
            // being re-derived from `source`.
            source: aggressor,
            projectile: 0,
            // #2980 — resolved once, here. `combat_damage_system` used to
            // call `attack_damage(world, event.aggressor)` a second time and
            // this producer's value was discarded; the comment above claimed
            // the opposite. Same-frame equality made that harmless but
            // undetectable, and a scripted producer has no `EquippedWeapon`
            // to recompute from.
            damage,
            physical,
            power_attack: false,
            sneak_attack,
            bash_attack: false,
            // `block_held` is the *aggressor's* own Block state, snapshotted
            // above (#2976). Canonically `HitEvent::blocked` describes the
            // target's defense, but no producer models a target's own guard
            // yet — neither this player path nor `npc_combat_ai_system`'s
            // NPC strikes (#4324). Wiring the aggressor's own hold here at least makes the
            // field live and testable rather than a permanently-false
            // constant: swinging while holding Block now deals no damage
            // instead of costing the player nothing. `projectile`,
            // `power_attack` and `bash_attack` stay `false` — no power-attack
            // charge or bash input exists. `sneak_attack` is M65's (above).
            blocked: block_held,
            arrow: false,
            ignores_resistance,
        },
    );
    drop(events);
    if let Some(mut state) = world.try_resource_mut::<CombatState>() {
        state.record(
            true,
            CombatTraceEntry {
                target: Some(target),
                incoming: damage,
                damage,
                health_before: None,
                health_after: None,
                killed: false,
                outcome: format!("HitEvent queued from collider {collider_entity}"),
            },
        );
    }
}

/// #6942 — the Ready Weapon key: put a drawn weapon away, or draw the equipped one. Drawing is
/// gated like a swing (`can_draw`: the character mode, a player able to act); putting it away
/// is never refused. With nothing equipped there is nothing to draw, as the attack paths agree.
fn toggle_ready_weapon(world: &World, player: EntityId, can_draw: bool) {
    if world.has::<byroredux_scripting::obscript_state::WeaponDrawn>(player) {
        holster_weapon(world, player);
    } else if can_draw && world.has::<EquippedWeapon>(player) {
        draw_weapon(world, player);
    }
}

/// Put `actor`'s weapon away: clear its `WeaponDrawn` mark, so `IsWeaponOut` reads 0 unless it
/// is fighting (#6942). The Ready Weapon key and losing the equipped weapon both end here.
pub(crate) fn holster_weapon(world: &World, actor: EntityId) {
    if let Some(mut drawn) = world.query_mut::<byroredux_scripting::obscript_state::WeaponDrawn>() {
        drawn.remove(actor);
    }
}

/// An attack with a weapon draws it: the player's `WeaponDrawn` mark (`IsWeaponOut`, which New
/// Vegas's shooting tutorial bottles test before they count a hit). It stays until the Ready
/// Weapon key puts the weapon away, the weapon is unequipped, or a script clears it (#6942).
fn draw_weapon(world: &World, player: EntityId) {
    if world.has::<byroredux_scripting::obscript_state::WeaponDrawn>(player) {
        return;
    }
    if let Some(mut drawn) = world.query_mut::<byroredux_scripting::obscript_state::WeaponDrawn>() {
        drawn.insert(player, byroredux_scripting::obscript_state::WeaponDrawn);
    }
}

/// Why a sweep along the player's aim found no live actor ([`actor_in_reach`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReachMiss {
    /// Nothing was hit within the reach.
    Nothing,
    /// The body hit has no ECS owner.
    NoOwner,
    /// The first obstruction is not an actor.
    NotAnActor,
    /// The actor is the aggressor itself or already dead.
    InvalidActor,
}

impl ReachMiss {
    /// The melee trace's wording for the miss.
    fn melee_message(self) -> &'static str {
        match self {
            Self::Nothing => "melee swing missed",
            Self::NoOwner => "hit body has no ECS owner",
            Self::NotAnActor => "first obstruction is not an actor",
            Self::InvalidActor => "actor target is invalid or already dead",
        }
    }
}

/// Resolve the first obstruction along `direction` from `origin` to a live actor and its collider entity.
/// Melee uses a sweep of radius `corridor`; Touch uses a ray with radius zero. The aggressor's body is skipped.
pub(crate) fn actor_in_reach(
    world: &World,
    aggressor: EntityId,
    origin: byroredux_core::math::Vec3,
    direction: byroredux_core::math::Vec3,
    reach: f32,
    corridor: f32,
) -> Result<(EntityId, EntityId), ReachMiss> {
    // Resolve Rapier body ownership before acquiring PhysicsWorld. This keeps
    // component/resource guards non-overlapping and follows the interaction
    // ray's lock order.
    let (excluded_body, owners) = match world.query::<byroredux_physics::RapierHandles>() {
        Some(handles) => {
            let excluded = handles.get(aggressor).map(|handles| handles.body);
            let owners = handles.iter().map(|(entity, handles)| (entity, handles.body)).collect::<Vec<_>>();
            (excluded, owners)
        }
        None => (None, Vec::new()),
    };
    let hit = world
        .try_resource::<byroredux_physics::PhysicsWorld>()
        .and_then(|physics| physics.cast_ray_corridor(origin, direction, reach, corridor, excluded_body));
    let hit_body = hit.and_then(|hit| hit.body).ok_or(ReachMiss::Nothing)?;
    let collider_entity = owners
        .iter()
        .find_map(|(entity, body)| (*body == hit_body).then_some(*entity))
        .ok_or(ReachMiss::NoOwner)?;
    let target = resolve_actor_root(world, collider_entity).ok_or(ReachMiss::NotAnActor)?;
    if target == aggressor || world.get::<Dead>(target).is_some() {
        return Err(ReachMiss::InvalidActor);
    }
    Ok((target, collider_entity))
}

/// Fire the player's equipped gun, if it is one: a weapon that is not a melee type and takes
/// ammunition. Spends one round the player carries and launches the shot; with none left the
/// gun clicks empty (a miss naming it). Returns whether the attack was a gun's — `false` leaves
/// it to the melee swing.
fn fire_player_gun(world: &World, player: EntityId, origin: byroredux_core::math::Vec3, direction: byroredux_core::math::Vec3) -> bool {
    let Some(weapon) = world.get::<EquippedWeapon>(player).map(|weapon| weapon.base_form_id) else {
        return false;
    };
    let Some(index) = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()) else {
        return false;
    };
    let gun = matches!(
        index.items.get(&weapon).map(|item| &item.kind),
        Some(byroredux_plugin::esm::records::ItemKind::Weapon { ammo_form, anim_type, .. })
            if *ammo_form != 0 && !crate::limbs::is_melee_anim_type(*anim_type)
    );
    if !gun {
        return false;
    }
    draw_weapon(world, player);
    let Some(ammo) = crate::systems::projectiles::player_ammo_for(world, &index, player, weapon) else {
        record_miss(world, "out of ammunition");
        return true;
    };
    match crate::systems::projectiles::player_shot(world, &index, player, weapon, ammo, origin, direction) {
        Ok(shot) => {
            byroredux_scripting::fragment::remove_items(world, player, ammo, 1, None);
            if let Some(mut active) = world.try_resource_mut::<crate::systems::projectiles::ActiveProjectiles>() {
                active.0.push(shot);
            }
            log::debug!("player fires {weapon:08X} ({ammo:08X})");
        }
        Err(why) => record_miss(world, &format!("the shot could not be made: {why}")),
    }
    true
}

/// Record the body location a killing blow struck on `target`'s [`DismemberRecord`] (VATS-LIMB-008), creating the
/// record on first use. A world with no storage for it records nothing.
fn record_killing_blow(world: &World, target: EntityId, location: u8) {
    use byroredux_core::character::DismemberRecord;
    if let Some(mut records) = world.query_mut::<DismemberRecord>() {
        match records.get_mut(target) {
            Some(record) => record.killing_blow = Some(location),
            None => {
                records.insert(target, DismemberRecord { gone: 0, killing_blow: Some(location) });
            }
        }
    }
}

/// What the target's worn armor and Resist Normal Weapons stop of a weapon hit, as shares (0 to 1).
#[derive(Debug, Clone, Copy, PartialEq)]
struct WeaponDefense {
    armor_stopped: f32,
    resisted: f32,
}

impl WeaponDefense {
    /// The share of the hit that gets through both.
    fn factor(self) -> f32 {
        (1.0 - self.armor_stopped) * (1.0 - self.resisted)
    }
}

/// Oblivion's armor rating and Resist Normal Weapons against an actor's weapon hit (UESP *Oblivion:The Complete Damage
/// Formula*; `ArmorRatingModel`), or `None` where the game has no such rule or the hit is not an actor's (a trap or a script's).
/// The combined rating is the sum of the pieces the target wears, each worth its `ARMO` rating at the wearer's Light or Heavy
/// Armor (a piece covering several slots counts once), capped; a Master Sneak attack ignores it. A blow from an aggressor
/// that wields no weapon and is not the player's arrow is outside the resistance when it is a creature's natural attack or
/// a fist at Journeyman Hand to Hand (#7195, `ArmorRatingModel::unarmed_ignores_resistance`); a negative resistance is a
/// weakness and raises the hit. The test rests on `EquippedWeapon` and `arrow` alone (#7234): every shot and script strike
/// lands through the `TrapHit` flush with `projectile: 0`, so the projectile id tells nothing apart. A shooter firing a
/// weapon it does not wield (a script's `UseWeapon`) would read as unarmed; no Oblivion path produces one (no UseWeapon
/// procedure, NPC archery or scripted fire), and a producer that adds one must carry the weapon.
/// Not modelled: armor condition (read as full) and Shield-like boosting effects.
fn weapon_defense(world: &World, event: &byroredux_scripting::HitEvent, target: EntityId) -> Option<WeaponDefense> {
    use byroredux_core::character::{weapon_resistance_factor, ArmorRatingModel};
    use byroredux_core::ecs::components::{EquipmentSlots, Inventory};
    use byroredux_plugin::esm::records::ItemKind;
    let model = *world.try_resource::<ArmorRatingModel>()?;
    world.get::<ActorVitals>(event.aggressor)?;
    let skill = |name: &str| crate::detection::actor_value(world, target, name);
    let (light, heavy) = (skill("LightArmor"), skill("HeavyArmor"));
    let mut combined = 0.0;
    if let (Some(slots), Some(inventory), Some(index)) = (
        world.get::<EquipmentSlots>(target).map(|slots| (*slots).clone()),
        world.get::<Inventory>(target).map(|inventory| (*inventory).clone()),
        world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()),
    ) {
        let mut seen = Vec::new();
        for row in slots.occupants.iter().flatten() {
            if seen.contains(&row.0) {
                continue;
            }
            seen.push(row.0);
            let Some(stack) = inventory.items.get(row.0 as usize) else { continue };
            if let Some(ItemKind::Armor { armor_rating_x100, armor_type, .. }) = index.items.get(&stack.base_form_id).map(|item| &item.kind) {
                combined += model.piece_rating(*armor_rating_x100, if *armor_type == Some(1) { heavy } else { light });
            }
        }
    }
    let master_sneak = event.sneak_attack && model.is_master_sneak(crate::detection::actor_value(world, event.aggressor, "Sneak"));
    let through_armor = model.armor_factor(combined, master_sneak);
    let unarmed = !event.arrow && world.get::<EquippedWeapon>(event.aggressor).is_none();
    let ignores_resistance = event.ignores_resistance
        || (unarmed
            && model.unarmed_ignores_resistance(
                world.get::<byroredux_core::ecs::components::CreatureActor>(event.aggressor).is_some(),
                crate::detection::actor_value(world, event.aggressor, "HandToHand"),
            ));
    let through_resistance = weapon_resistance_factor(skill("ResistNormalWeapons"), ignores_resistance);
    Some(WeaponDefense { armor_stopped: 1.0 - through_armor, resisted: 1.0 - through_resistance })
}

/// Install (or, for a game without armor-rating rules, remove) the
/// [`ArmorRatingModel`](byroredux_core::character::ArmorRatingModel) for a freshly loaded index, retuned by `fMaxArmorRating`.
pub(crate) fn install_armor_rating_model(world: &mut World, index: &byroredux_plugin::esm::records::EsmIndex) {
    match index.character_rules.armor_rating() {
        Some(model) => {
            world.insert_resource(model.with_gmst(|name| index.game_setting_float(name)));
        }
        None => {
            world.remove_resource::<byroredux_core::character::ArmorRatingModel>();
        }
    }
}

/// Whether the weapon `actor` wields ignores a target's Resist Normal Weapons (Oblivion: a silver, daedric or enchanted
/// weapon, `ItemKind::Weapon::ignores_normal_resistance`). An actor with no weapon, or a game that decodes none, reads
/// `false`: its blows are normal ones.
pub(crate) fn weapon_ignores_resistance(world: &World, actor: EntityId) -> bool {
    let Some(base) = world.get::<EquippedWeapon>(actor).map(|weapon| weapon.base_form_id) else {
        return false;
    };
    world
        .try_resource::<crate::components::LoadedCellIndex>()
        .is_some_and(|index| item_ignores_resistance(index.items.get(&base).map(|item| &item.kind)))
}

/// Whether `weapon` (an item record's kind) is a weapon that ignores Resist Normal Weapons; `false` for anything else.
/// The one reading of the flag for every hit producer: the wielded weapon above, and a script's `UseWeapon` (#7234).
pub(crate) fn item_ignores_resistance(weapon: Option<&byroredux_plugin::esm::records::ItemKind>) -> bool {
    matches!(weapon, Some(byroredux_plugin::esm::records::ItemKind::Weapon { ignores_normal_resistance: true, .. }))
}

/// The share of a physical attack stopped by the target's guard and Block skill.
fn target_block(world: &World, event: &byroredux_scripting::HitEvent, target: EntityId) -> Option<f32> {
    use byroredux_core::character::BlockModel;
    let model = *world.try_resource::<BlockModel>()?;
    if !world.query::<MeleeState>()?.get(target)?.blocking {
        return None;
    }
    world.get::<ActorVitals>(event.aggressor)?;
    let skill = crate::detection::actor_value(world, target, "Block");
    let (guard, shield_form) = block_guard(world, model, target);
    match model {
        BlockModel::Oblivion => byroredux_core::character::block::oblivion_block_reduction(
            skill, guard, world.has::<EquippedWeapon>(event.aggressor),
        ),
        BlockModel::Skyrim(model) => {
            let hit = event.physical?;
            if !incoming_within_guard(world, target, event.aggressor, hit.toward_source, model.half_angle_degrees) {
                return None;
            }
            let base_rating = match shield_form {
                Some(form) => shield_base_armor(world, form)?,
                None => hit.weapon_base_damage,
            };
            model.reduction(skill, guard, base_rating, event.power_attack)
        }
    }
}

fn incoming_within_guard(
    world: &World,
    defender: EntityId,
    attacker: EntityId,
    toward_source: Option<byroredux_core::math::Vec3>,
    half_angle_degrees: f32,
) -> bool {
    use byroredux_core::ecs::components::GlobalTransform;
    use byroredux_core::math::{Quat, Vec3};

    let position = |actor| world.get::<GlobalTransform>(actor).map(|pose| pose.translation);
    let toward_source = toward_source.or_else(|| {
        position(attacker).zip(position(defender)).map(|(source, target)| source - target)
    });
    let rotation = if Some(defender) == PlayerEntity::get(world) {
        // The character capsule keeps its own rotation. Block follows the camera's current yaw.
        world.try_resource::<crate::components::InputState>().map(|input| Quat::from_rotation_y(input.yaw))
    } else {
        world.get::<GlobalTransform>(defender).map(|pose| pose.rotation)
    };
    let Some(rotation) = rotation else { return false };
    let forward = rotation * Vec3::NEG_Z;
    let horizontal = |v: Vec3| Vec3::new(v.x, 0.0, v.z).try_normalize();
    horizontal(forward).zip(toward_source.and_then(horizontal)).is_some_and(|(forward, toward)| {
        forward.dot(toward) >= half_angle_degrees.to_radians().cos()
    })
}

fn shield_base_armor(world: &World, form: u32) -> Option<f32> {
    let index = world.try_resource::<crate::components::LoadedCellIndex>()?;
    match index.items.get(&form)?.kind {
        byroredux_plugin::esm::records::ItemKind::Armor { armor_rating_x100, .. } => Some(armor_rating_x100 as f32 / 100.0),
        _ => None,
    }
}

/// The actual WEAP damage at the strike. Tempering and perk calculations belong to `HitEvent::damage`.
pub(crate) fn wielded_weapon_base_damage(world: &World, actor: EntityId) -> Option<f32> {
    let form = world.get::<EquippedWeapon>(actor).map(|weapon| weapon.base_form_id);
    let Some(form) = form else { return Some(0.0) };
    let index = world.try_resource::<crate::components::LoadedCellIndex>()?;
    match index.items.get(&form)?.kind {
        byroredux_plugin::esm::records::ItemKind::Weapon { damage, .. } => Some(damage as f32),
        _ => None,
    }
}

/// What `actor` blocks with. Where the hands are modelled (Skyrim; Hand Equipment HND-READ-004) the left
/// hand answers: a shield, else a torch or weapon in either hand (UESP *Skyrim:Block*: "To block with a
/// shield or torch, equip one to your left hand"), else bare hands. Elsewhere the shield's biped bit and
/// the wielded weapon do (Oblivion).
fn block_guard(
    world: &World,
    model: byroredux_core::character::BlockModel,
    actor: EntityId,
) -> (byroredux_core::character::BlockGuard, Option<u32>) {
    use byroredux_core::character::BlockGuard;
    use byroredux_scripting::hands::{hand_item, Hand, HandCatalog, HandItem};
    if world.try_resource::<HandCatalog>().is_some_and(|catalog| catalog.is_active()) {
        let (left, right) = (hand_item(world, actor, Hand::Left), hand_item(world, actor, Hand::Right));
        return match (left, right) {
            (HandItem::Shield { base, .. }, _) => (BlockGuard::Shield, Some(base)),
            (HandItem::Weapon { .. } | HandItem::Torch { .. }, _) | (_, HandItem::Weapon { .. }) => (BlockGuard::Weapon, None),
            _ => (BlockGuard::Hands, None),
        };
    }
    let shield = model.legacy_shield_bit().is_some_and(|bit| {
        world.get::<byroredux_core::ecs::components::EquipmentSlots>(actor)
            .is_some_and(|slots| slots.occupants[usize::from(bit)].is_some())
    });
    let guard = if shield {
        BlockGuard::Shield
    } else if world.has::<EquippedWeapon>(actor) {
        BlockGuard::Weapon
    } else {
        BlockGuard::Hands
    };
    (guard, None)
}

/// Install (or, for a game without fall damage, remove) the [`FallModel`](byroredux_core::character::FallModel) for a freshly
/// loaded index, retuned by the load order's `fJumpFall*` settings (#7056).
pub(crate) fn install_fall_model(world: &mut World, index: &byroredux_plugin::esm::records::EsmIndex) {
    match index.character_rules.fall() {
        Some(model) => {
            world.insert_resource(model.with_gmst(|name| index.game_setting_float(name)));
        }
        None => {
            world.remove_resource::<byroredux_core::character::FallModel>();
        }
    }
}

/// Install (or, for a game without block rules, remove) the [`BlockModel`](byroredux_core::character::BlockModel) for a
/// freshly loaded index.
pub(crate) fn install_block_model(world: &mut World, index: &byroredux_plugin::esm::records::EsmIndex) {
    match index.character_rules.block() {
        Some(model) => {
            world.insert_resource(model.with_gmst(|name| index.game_setting_float(name)));
        }
        None => {
            world.remove_resource::<byroredux_core::character::BlockModel>();
        }
    }
}

/// Same-frame HitEvent → Health damage → death transition.
pub(crate) fn combat_damage_system(world: &World, _dt: f32) {
    let events: Vec<(EntityId, byroredux_scripting::HitEvent)> = world
        .query::<byroredux_scripting::HitEvent>()
        .map(|events| {
            events
                .iter()
                .map(|(entity, event)| (entity, *event))
                .collect()
        })
        .unwrap_or_default();

    for (target, event) in events {
        if world.get::<Dead>(target).is_some() {
            continue;
        }
        let Some(vitals) = world.get::<ActorVitals>(target).map(|vitals| *vitals) else {
            continue;
        };
        // `blocked` is the target's defense, so it is resolved here rather
        // than folded into the producer's `damage` (#2980); so is its
        // Damage Threshold (M47.2).
        // M47.2 — a ghost "cannot be harmed by a weapon or spell in any way"
        // (CS / GECK *SetGhost*): the hit lands for nothing.
        // VATS-LIMB-002/-003 - a VATS volley also carries each landed shot's own damage, already multiplied by the
        // struck part's `BPND` multiplier, so each shot meets the threshold at its own value. Snapshotted so the
        // component guard dies before the defence reads below take theirs.
        let mut strikes = world
            .get::<byroredux_scripting::HitParts>(target)
            .map(|parts| parts.0.clone());
        let damage = if event.blocked || byroredux_scripting::is_ghost(world, target) {
            0.0
        } else {
            // #6440 — DT is a per-shot defence: a folded VATS volley carries its shot
            // count beside the event, and each shot meets the threshold on its own
            // (`max(d − DT, d·m)` per shot, not `max(N·d − DT, N·d·m)` on the sum).
            let mitigated = |per_shot: f32| {
                // Skyrim: the wearer's armor rating takes its share (a no-op where the book is empty).
                crate::armor::mitigate(
                    world,
                    target,
                    apply_damage_threshold(world, event.aggressor, target, per_shot),
                )
            };
            match &mut strikes {
                Some(strikes) if !strikes.is_empty() => {
                    for strike in &mut *strikes {
                        strike.damage = mitigated(strike.damage.max(0.0));
                    }
                    strikes.iter().map(|strike| strike.damage).sum()
                }
                _ => {
                    let shots = world
                        .get::<byroredux_scripting::HitShots>(target)
                        .map_or(1, |shots| shots.0.max(1));
                    shots as f32 * mitigated(event.damage.max(0.0) / shots as f32)
                }
            }
        };
        // #7054 — the target's own guard can stop a share of the hit.
        let guard = if event.blocked { None } else { target_block(world, &event, target) };
        // Oblivion's armor rating and Resist Normal Weapons (the weapon-damage formula's last two terms).
        let defense = weapon_defense(world, &event, target);
        let vats_multiplier = if PlayerEntity::get(world) == Some(target) && crate::systems::vats::vats_active(world) {
            world
                .try_resource::<byroredux_core::character::VatsModel>()
                .map_or(1.0, |model| model.player_damage_mult)
        } else {
            1.0
        };
        let scale_damage = |damage| {
            let damage = guard.map_or(damage, |stopped| damage * (1.0 - stopped));
            defense.map_or(damage, |defense| damage * defense.factor()) * vats_multiplier
        };
        let damage = scale_damage(damage);
        // Judged before the strike lands: a kill clears the victim's combat state. A kill in a fight the player
        // started is murder although the victim is fighting back (#7803).
        let crime = crate::crime::player_strike_is_crime(world, event.aggressor, target);
        let players_fight = !crime && crate::crime::player_started_fight(world, event.aggressor, target);
        let Some((before, after)) = apply_health_damage(world, target, vitals.health, damage)
        else {
            continue;
        };
        // M47.2 — an essential actor (or a protected one, unless the player
        // struck) goes into bleedout instead of dying.
        let spared =
            after <= 0.0 && byroredux_scripting::spare_from_death(world, target, Some(event.aggressor));
        let killed = after <= 0.0 && !spared;
        let mut outcome = format!("health {:.1} -> {:.1}", before, after);
        if let Some(stopped) = guard {
            outcome.push_str(&format!("; blocked {:.0}%", stopped * 100.0));
        }
        if let Some(defense) = defense {
            if defense.armor_stopped > 0.0 {
                outcome.push_str(&format!("; armor {:.0}%", defense.armor_stopped * 100.0));
            }
            if defense.resisted > 0.0 {
                outcome.push_str(&format!("; resisted {:.0}%", defense.resisted * 100.0));
            }
        }
        if spared {
            outcome.push_str("; bleedout");
        }
        note_player_damage(world, event.aggressor, target, before - after.max(0.0));
        // Oblivion skill-use leveling (#7051): the blow landed on a living target, so it feeds the
        // weapon's skill (the player's blow) or the struck armor piece's (the player's hit).
        let seed = world
            .try_resource::<CombatState>()
            .map_or(0, |state| state.hits_landed)
            ^ (u64::from(target) << 32 | u64::from(event.aggressor));
        // An arrow that dealt nothing (a ghost, a blocked shot, a harmless launch) is no hit (BOW-USE-002).
        let arrow = event.arrow && damage > 0.0;
        crate::skill_use_emit::on_landed_hit(world, event.aggressor, target, event.blocked, arrow, guard.is_some(), seed);

        if killed {
            if let Some(mut dead) = world.query_mut::<Dead>() {
                dead.insert(target, Dead);
            }
            // A folded volley can kill before its last shot. Use the first strike whose
            // cumulative damage after defenses reaches the target's starting health.
            let mut cumulative = 0.0;
            let killing_strike = strikes.as_ref().and_then(|strikes| {
                strikes.iter().find(|strike| {
                    cumulative += strike.damage;
                    before > 0.0 && scale_damage(cumulative) >= before
                })
            });
            if let Some(location) = killing_strike.and_then(|strike| strike.body_location) {
                record_killing_blow(world, target, location);
            }
            // #5366 / #5434 — KILL story event, raised on the slain actor
            // (R1 = victim, R2 = killer; corpus-verified — `WIKill06`
            // fills its `Victim` alias from R1 and `DA08KillFriendNode`'s
            // tutorial-documented killer conditions run on R2). The
            // Story Manager dispatcher consumes it same-frame or next
            // (Pattern B marker); on pre-Creation titles it is a no-op.
            crate::systems::story_events::raise_kill_story_event(
                world,
                target,
                Some(event.aggressor),
            );
            outcome.push_str(&reconcile_new_death(world, target));
            award_kill_experience(world, target, vitals.health);
            add_death_leveled_lists(world, event.aggressor, target);
        }
        if crime || (killed && players_fight) {
            crate::crime::report_strike(world, event.aggressor, target, killed);
        }

        let by_player = PlayerEntity::get(world) == Some(event.aggressor);
        if let Some(mut state) = world.try_resource_mut::<CombatState>() {
            state.hits_landed = state.hits_landed.saturating_add(1);
            if by_player {
                state.player_hits = state.player_hits.saturating_add(1);
            }
            if killed {
                state.kills = state.kills.saturating_add(1);
                if by_player {
                    state.player_kills = state.player_kills.saturating_add(1);
                }
            }
            state.record(
                by_player,
                CombatTraceEntry {
                    target: Some(target),
                    incoming: event.damage,
                    damage,
                    health_before: Some(before),
                    health_after: Some(after),
                    killed,
                    outcome,
                },
            );
        }
    }
}

fn resolve_actor_root(world: &World, collider_entity: EntityId) -> Option<EntityId> {
    world
        .get::<byroredux_physics::ActorColliderOwner>(collider_entity)
        .map(|owner| owner.0)
        .or_else(|| {
            world
                .get::<ActorVitals>(collider_entity)
                .map(|_| collider_entity)
        })
        .filter(|actor| world.get::<ActorVitals>(*actor).is_some())
}

/// [`attack_damage`] composed with the aggressor's perk entry points
/// (`Calculate Weapon Damage` / `Mod Attack Damage`, M47.2) for a strike on
/// `target`. The target's defenses (Block, Damage Threshold) are resolved
/// where the hit lands, in [`combat_damage_system`] (#2980). Callers must
/// hold no storage guard: the composition evaluates perk conditions, which
/// lock arbitrary components.
pub(crate) fn attack_damage_against(world: &World, aggressor: EntityId, target: EntityId) -> f32 {
    let base = attack_damage(world, aggressor);
    byroredux_scripting::perk_entry_points::compose_outgoing_damage(world, aggressor, target, base)
        .max(0.0)
}

/// Fallout 3 / New Vegas kill experience (M47.2), from the GECK *Experience
/// Settings* page: a kill of an NPC or a creature rewards the player with the
/// `iXPRewardKillNPC*` / `iXPRewardKillOpponent*` of the difficulty band the
/// victim's level falls in (each band's upper level is `iXPLevelKillNPC*` /
/// `iXPLevelKillCreature*`; above the last, "very hard"), but only when the
/// player dealt at least `iXPDeathRewardHealthThreshold` percent of the
/// victim's health. Installed when the load order authors those settings.
///
/// Neither master authors the five `iXPRewardKillNPC*` rewards, so they take
/// the engine defaults [`NPC_KILL_REWARD_DEFAULTS`].
#[derive(Debug, Clone, Default)]
pub(crate) struct ExperienceRules {
    /// `(highest level, reward)` per band, easiest first.
    npc_bands: Vec<(f32, f32)>,
    creature_bands: Vec<(f32, f32)>,
    /// The share of a victim's health the player must have dealt.
    health_share: f32,
    /// Creature base records (`CREA`) — the other bases are NPCs.
    creature_bases: std::collections::HashSet<u32>,
}

impl Resource for ExperienceRules {}

impl ExperienceRules {
    fn reward(&self, level: f32, creature: bool) -> f32 {
        let bands = if creature {
            &self.creature_bands
        } else {
            &self.npc_bands
        };
        bands
            .iter()
            .find(|(highest, _)| level <= *highest)
            .or(bands.last())
            .map_or(0.0, |(_, reward)| *reward)
    }
}

/// The player's damage dealt to each actor still standing, for the kill
/// experience share. Session state, `NOT_SAVED_BY_DESIGN`.
#[derive(Debug, Default)]
pub(crate) struct PlayerDamageDealt(pub HashMap<EntityId, f32>);

impl Resource for PlayerDamageDealt {}

/// The engine defaults of `iXPRewardKillNPC{VeryEasy,Easy,Average,Hard,VeryHard}`
/// — 0 / 10 / 20 / 30 / 50 on the GECK *Experience Settings* page and in
/// `Fallout3.exe`'s static setting table (each value precedes a pointer to its
/// name). Read when a load order does not author the setting; FalloutNV.esm
/// and Fallout3.esm author none of the five.
const NPC_KILL_REWARD_DEFAULTS: [(&str, f32); 5] = [
    ("iXPRewardKillNPCVeryEasy", 0.0),
    ("iXPRewardKillNPCEasy", 10.0),
    ("iXPRewardKillNPCAverage", 20.0),
    ("iXPRewardKillNPCHard", 30.0),
    ("iXPRewardKillNPCVeryHard", 50.0),
];

/// Install (or remove) [`ExperienceRules`] for a load order.
pub(crate) fn install_experience_rules(
    world: &mut World,
    index: &byroredux_plugin::esm::records::EsmIndex,
) -> bool {
    const DIFFICULTIES: [&str; 5] = ["VeryEasy", "Easy", "Average", "Hard", "VeryHard"];
    // The GECK page documents Fallout 3 / New Vegas. Skyrim.esm authors the
    // same `iXPLevelKill*` / `iXPRewardKillOpponent*` names but levels by
    // skill use and awards no kill experience — the profile's row (#5921).
    if !index.character_rules.awards_kill_experience() {
        world.remove_resource::<ExperienceRules>();
        return false;
    }
    let setting = |name: String| {
        index.game_setting_float(&name).or_else(|| {
            NPC_KILL_REWARD_DEFAULTS
                .iter()
                .find(|(default, _)| *default == name)
                .map(|(_, value)| *value)
        })
    };
    let bands = |reward: &str, level: &str| -> Option<Vec<(f32, f32)>> {
        DIFFICULTIES
            .iter()
            .map(|band| {
                Some((
                    setting(format!("iXPLevelKill{level}{band}"))?,
                    setting(format!("iXPRewardKill{reward}{band}"))?,
                ))
            })
            .collect()
    };
    let rules = (|| {
        Some(ExperienceRules {
            npc_bands: bands("NPC", "NPC")?,
            creature_bands: bands("Opponent", "Creature")?,
            health_share: setting("iXPDeathRewardHealthThreshold".into())? / 100.0,
            creature_bases: index.creatures.keys().copied().collect(),
        })
    })();
    match rules {
        Some(rules) => {
            world.insert_resource(rules);
            world.init_resource::<PlayerDamageDealt>();
            true
        }
        None => {
            world.remove_resource::<ExperienceRules>();
            false
        }
    }
}

/// Add the player's `dealt` damage on `target` to its kill-experience share.
fn note_player_damage(world: &World, aggressor: EntityId, target: EntityId, dealt: f32) {
    let is_player = PlayerEntity::get(world) == Some(aggressor);
    if !is_player || dealt <= 0.0 || world.try_resource::<ExperienceRules>().is_none() {
        return;
    }
    if let Some(mut dealt_by_player) = world.try_resource_mut::<PlayerDamageDealt>() {
        *dealt_by_player.0.entry(target).or_default() += dealt;
    }
}

/// PERK-HOOK-006 — the leveled lists the killer's *Add Leveled List On Death* perks add to the victim: expanded at
/// the victim's level into its inventory directly, so no inventory-add script event runs (GECK *Entry Point*:
/// "Adds to the inventory of the target without causing OnAdd blocks to run").
fn add_death_leveled_lists(world: &World, killer: EntityId, victim: EntityId) {
    let lists = byroredux_scripting::perk_entry_points::compose_death_leveled_lists(world, killer, victim);
    if lists.is_empty() {
        return;
    }
    let Some(index) = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()) else {
        return;
    };
    add_to_corpse(world, victim, &lists, &index);
}

/// #7809 — the death item (`INAM`) an actor still has coming. Stamped at spawn from its "Use Traits" record (CK
/// *Template Data* lists death items under it) and taken by the first death. Not saved: once granted the item is in
/// the saved inventory, and a restored or reloaded corpse drops this instead of granting again.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PendingDeathItem(pub(crate) u32);

impl Component for PendingDeathItem {
    type Storage = SparseSetStorage<Self>;
}

/// Remove and return `actor`'s [`PendingDeathItem`] list.
pub(crate) fn take_death_item(world: &World, actor: EntityId) -> Option<u32> {
    let mut pending = world.query_mut::<PendingDeathItem>()?;
    pending.remove(actor).map(|item| item.0)
}

/// Expand `lists` at the victim's level straight into its inventory, so no inventory-add script event runs (GECK
/// *Traits Tab*: a death item is added "without causing OnAdd blocks to run"). A form that is no list is itself.
pub(crate) fn add_to_corpse(world: &World, victim: EntityId, lists: &[u32], index: &byroredux_plugin::esm::records::EsmIndex) {
    let level = world
        .get::<byroredux_core::character::CharacterLevel>(victim)
        .map_or(1, |level| level.level.max(1));
    let mut items: Vec<(u32, u32)> = Vec::new();
    for &list in lists {
        byroredux_plugin::equip::expand_leveled_loot(list, 1, level, index, &|global| byroredux_scripting::globals::live_value(world, global), &mut items);
    }
    if items.is_empty() {
        return;
    }
    let Some(mut inventories) = world.query_mut::<byroredux_core::ecs::components::Inventory>() else {
        return;
    };
    if inventories.get_mut(victim).is_none() {
        inventories.insert(victim, byroredux_core::ecs::components::Inventory::new());
    }
    if let Some(inventory) = inventories.get_mut(victim) {
        for (base, count) in items {
            inventory.add(byroredux_core::ecs::components::ItemStack::new(base, count));
        }
    }
}

/// Award the player the kill experience for `victim` (see
/// [`ExperienceRules`]), composed by the player's `Adjust Experience Points`
/// perks (hook 9 — Swift Learner), and roll over any level it completes.
fn award_kill_experience(world: &World, victim: EntityId, health_avif: u32) {
    use byroredux_core::character::CharacterLevel;
    let Some(rules) = world
        .try_resource::<ExperienceRules>()
        .map(|rules| (*rules).clone())
    else {
        return;
    };
    let dealt = world
        .try_resource_mut::<PlayerDamageDealt>()
        .and_then(|mut dealt| dealt.0.remove(&victim))
        .unwrap_or(0.0);
    let health = world
        .get::<ActorValues>(victim)
        .and_then(|values| values.get(health_avif).map(|value| value.undamaged()))
        .unwrap_or(0.0);
    if health <= 0.0 || dealt < rules.health_share * health {
        return;
    }
    let Some(player) = crate::systems::PlayerEntity::get(world)
    else {
        return;
    };
    let level = world
        .get::<CharacterLevel>(victim)
        .map_or(1.0, |level| f32::from(level.level));
    let creature = world
        .get::<byroredux_scripting::SceneAliasCandidate>(victim)
        .is_some_and(|candidate| rules.creature_bases.contains(&candidate.base_form_id));
    let reward = rules.reward(level, creature);
    if reward <= 0.0 {
        return;
    }
    let xp = byroredux_scripting::perk_entry_points::compose_calculation(
        world,
        player,
        byroredux_scripting::perk_entry_points::PerkCalculation::ExperienceGain,
        reward,
        &[],
    )
    .max(0.0)
    .round() as u32;
    log::info!("Kill experience: +{xp} XP");
    grant_experience(world, player, xp);
}

/// Add `xp` to `player`'s progress, rolling levels by the ruleset's
/// `LevelingModel` up to its cap, and bank what each level grants (M47.2):
/// Whether the character-generation state was on at the last pass, so its end awards the levels the XP
/// earned meanwhile. `NOT_SAVED_BY_DESIGN`: derived from the saved ledger flag.
#[derive(Debug, Default)]
pub(crate) struct ChargenWatch(bool);

impl Resource for ChargenWatch {}

/// When `SetInChargen 0` ends the state, award the levels the accumulated XP is worth ("when the player
/// leaves this state, the appropriate number of levels will be immediately awarded" — GECK).
pub(crate) fn chargen_catch_up_system(world: &World, _dt: f32) {
    let now = byroredux_scripting::obscript_more::in_chargen(world);
    let was = match world.try_resource_mut::<ChargenWatch>() {
        Some(mut watch) => std::mem::replace(&mut watch.0, now),
        None => return,
    };
    if was && !now
        && let Some(player) = PlayerEntity::get(world) {
            grant_experience(world, player, 0);
        }
}

/// FO3 / FNV skill points (`base + int_mult·INT`, composed by the Adjust
/// Gained Skill Points hook 10 — `Educated`) and a perk on the cadence.
/// Callers hold no storage guard.
pub(crate) fn grant_experience(world: &World, player: EntityId, xp: u32) {
    use byroredux_core::character::{CharacterLevel, LevelUpPoints};
    // #5874 — progression reaches the player as notices, not only the log.
    if xp > 0 {
        // GUI-PAGE-005 — the game's word for experience points (`sStatsXP`).
        let xp_word = world.try_resource::<byroredux_core::ui_labels::UiLabels>().map_or_else(|| "XP".into(), |labels| labels.shared("XP"));
        crate::notifications::push(world, format!("+{xp} {xp_word}"));
    }
    let leveling = world
        .try_resource::<CharacterRuleset>()
        .map(|ruleset| ruleset.leveling);
    let mut reached = Vec::new();
    {
        let Some(mut levels) = world.query_mut::<CharacterLevel>() else {
            return;
        };
        let Some(progress) = levels.get_mut(player) else {
            return;
        };
        progress.xp = progress.xp.saturating_add(xp);
        // `SetInChargen 1`: XP accumulates and the levels wait for the state to end
        // ([`chargen_catch_up_system`] awards them then).
        if let Some(leveling) = leveling.filter(|_| !byroredux_scripting::obscript_more::in_chargen(world)) {
            // #5918 — the bounded roll lives on the model.
            reached = leveling.roll_levels(progress);
        }
    }
    if !reached.is_empty() {
        // MUS-STG-002 — one level-up sting however many levels the award reached; the path
        // `levelup xp <n>` takes too (MUS-RPT-004).
        crate::music::raise_sting(world, crate::music::Sting::LevelUp);
    }
    for level in &reached {
        log::info!("Player reached level {level}");
        crate::notifications::push(world, format!("Level up! You reached level {level}"));
        // M43 — the Story Manager's `LEVL` (Increase Level) event.
        crate::systems::story_events::raise_level_story_event(world, player, u32::from(*level));
    }
    let Some(leveling) = leveling else {
        return;
    };
    if reached.is_empty() {
        return;
    }
    // #5917 — Skill Rate reads only the *base* INT at level-up: temporary INT
    // (apparel, chems) and damage do not change it (`charal-fnv-fo3-ruleset.md`
    // :78). `Base` is the AV's own base plus its set-override layer; the
    // permanent-modifier layer is left out because it also carries equipped
    // gear and cannot be told apart from implant-style bonuses.
    let intelligence = player_intelligence(world, player, byroredux_scripting::condition::ActorValueView::Base);
    let mut granted = (0.0f32, 0u32);
    let mut pool_picks = 0u32;
    for level in reached {
        let Some((points, perk)) = leveling.skill_point_reward(level, intelligence) else {
            // Skyrim's `SkillXp` model has no skill points (#5916): each level
            // grants a perk and one Health / Magicka / Stamina pick instead.
            // Dropping them here lost them for good — the level is saved, so
            // a later spend UI could not recover them.
            granted.1 += u32::from(leveling.grants_perk_at(level));
            pool_picks += u32::from(leveling.pool_pick_gain().is_some());
            continue;
        };
        // Hook 10 is Adjust Gained Skill Points on FO3 / FNV only; FO4's
        // level grants no skill points to adjust.
        if points > 0.0 {
            granted.0 += byroredux_scripting::perk_entry_points::compose_calculation(
                world,
                player,
                byroredux_scripting::perk_entry_points::PerkCalculation::GainedSkillPoints,
                points,
                &[],
            )
            .max(0.0);
        }
        granted.1 += u32::from(perk);
    }
    let Some(mut rewards) = world.query_mut::<LevelUpPoints>() else {
        return;
    };
    if rewards.get(player).is_none() {
        rewards.insert(player, LevelUpPoints::default());
    }
    let rewards = rewards.get_mut(player).expect("present or inserted");
    rewards.grant_skill_points(granted.0);
    rewards.perk_points = rewards.perk_points.saturating_add(granted.1);
    rewards.pool_picks = rewards.pool_picks.saturating_add(pool_picks);
    log::info!(
        "Level-up rewards: +{:.1} skill points, +{} perks, +{} pool picks (unspent {} / {} / {})",
        granted.0,
        granted.1,
        pool_picks,
        rewards.skill_points,
        rewards.perk_points,
        rewards.pool_picks
    );
    // Report what is banked. The Fallout menu reads these same rewards once
    // gameplay can hand over input.
    let (skill_points, perk_points, pool_total) =
        (rewards.skill_points, rewards.perk_points, rewards.pool_picks);
    if granted.0 > 0.0 {
        crate::notifications::push(world, format!("+{:.0} skill points ({skill_points} unspent)", granted.0));
    }
    if granted.1 > 0 {
        crate::notifications::push(world, format!("+{} perk point(s) ({perk_points} unspent)", granted.1));
    }
    if pool_picks > 0 {
        crate::notifications::push(
            world,
            format!("+{pool_picks} Health/Magicka/Stamina pick(s) ({pool_total} unspent)"),
        );
    }
}

/// New Vegas Damage Threshold (M47.2): the flat damage an actor's DT absorbs
/// from each hit. Installed when the load order authors both the
/// `AVDamageThreshold` actor value (the GECK *Stats List*: "the actor's base
/// Damage Threshold level") and `fMinDamMultiplier` — New Vegas; Fallout 3
/// authors neither.
#[derive(Debug, Clone, Default)]
pub(crate) struct DamageThresholdRules {
    /// The `AVDamageThreshold` AVIF FormID.
    pub actor_value: u32,
    /// `fMinDamMultiplier` — "the proportion of damage an actor takes from a
    /// shot that would be negated by their Damage Threshold" (GECK, 0.2).
    pub min_damage_mult: f32,
    /// Each armor's `DNAM` DT, for the armors that author one.
    pub armor_dt: HashMap<u32, f32>,
}

impl Resource for DamageThresholdRules {}

/// Install (or, for a load order without DT, remove) [`DamageThresholdRules`].
pub(crate) fn install_damage_threshold_rules(
    world: &mut World,
    index: &byroredux_plugin::esm::records::EsmIndex,
) -> bool {
    let actor_value = index
        .actor_values
        .values()
        .find(|av| av.editor_id.eq_ignore_ascii_case("AVDamageThreshold"))
        .map(|av| av.form_id);
    let (Some(actor_value), Some(min_damage_mult)) =
        (actor_value, index.game_setting_float("fMinDamMultiplier"))
    else {
        world.remove_resource::<DamageThresholdRules>();
        return false;
    };
    let armor_dt = index
        .items
        .iter()
        .filter_map(|(&form_id, item)| match item.kind {
            byroredux_plugin::esm::records::ItemKind::Armor { dt, .. } if dt > 0.0 => {
                Some((form_id, dt))
            }
            _ => None,
        })
        .collect();
    world.insert_resource(DamageThresholdRules {
        actor_value,
        min_damage_mult,
        armor_dt,
    });
    true
}

/// `target`'s Damage Threshold: its `DamageThreshold` actor value plus the DT
/// of every armor it has equipped. Each guard is released before the next is
/// taken (#3580's order-independence).
fn damage_threshold(world: &World, rules: &DamageThresholdRules, target: EntityId) -> f32 {
    use byroredux_core::ecs::components::{ActorValues, EquipmentSlots, Inventory};
    let base = world
        .get::<ActorValues>(target)
        .map_or(0.0, |values| values.current(rules.actor_value));
    let Some(equipped) = world
        .get::<EquipmentSlots>(target)
        .map(|slots| slots.equipped_indices().collect::<Vec<_>>())
    else {
        return base;
    };
    let worn: Vec<u32> = world
        .get::<Inventory>(target)
        .map(|inventory| {
            equipped
                .iter()
                .filter_map(|index| inventory.items.get(index.0 as usize))
                .map(|stack| stack.base_form_id)
                .collect()
        })
        .unwrap_or_default();
    let mut seen = std::collections::HashSet::new();
    base + worn
        .into_iter()
        .filter(|form_id| seen.insert(*form_id))
        .filter_map(|form_id| rules.armor_dt.get(&form_id))
        .sum::<f32>()
}

/// `damage` after the target's Damage Threshold, perk-composed
/// (`compose_damage_threshold`): `max(damage − DT, damage ·
/// fMinDamMultiplier)`, the GECK's floor on what DT can negate. Unchanged
/// where the load order has no DT.
fn apply_damage_threshold(world: &World, aggressor: EntityId, target: EntityId, damage: f32) -> f32 {
    let Some(rules) = world
        .try_resource::<DamageThresholdRules>()
        .map(|rules| (*rules).clone())
    else {
        return damage;
    };
    let base = damage_threshold(world, &rules, target);
    let threshold = byroredux_scripting::perk_entry_points::compose_damage_threshold(
        world, aggressor, target, base,
    )
    .max(0.0);
    (damage - threshold).max(damage * rules.min_damage_mult)
}

pub(crate) fn attack_damage(world: &World, aggressor: EntityId) -> f32 {
    // #3762 — a creature's authored `CREA.DATA.Damage`, stamped at spawn as
    // `CreatureAttack`. Checked before the weapon arm only in the sense of
    // the fallback it replaces: a creature carrying an equipped weapon
    // (rare, but authored — brahmin-drovers' pack items aside, a few FNV
    // creatures do equip) still resolves through the weapon arm, because an
    // equipped weapon is the more specific statement about what the actor
    // is swinging. What this arm replaces is the flat `UNARMED_DAMAGE`
    // fallback, which was making every FO3/FNV creature hit for 8.
    //
    // The CHARAL `MeleeDamage` bonus is deliberately NOT added here: the
    // capture document scopes `STR × 0.5` to *Melee Weapon* damage, and a
    // creature's `DATA.Damage` is already its whole authored attack, not a
    // weapon's base to be modified.
    //
    // #3473 — the weapon's damage is snapshotted here, once, so the
    // `EquippedWeapon` read guard dies at the end of this statement.
    // Matching on the `ComponentRef` directly bound it for the whole arm,
    // and the arm calls `melee_damage_charal_bonus`, which nests
    // `MeleeDamageConfig` -> `CharacterRuleset` -> `ActorValues` ->
    // `CharacterLevel` beneath it: a five-deep hold stack established
    // across a helper call, which is exactly what `world.rs`'s "snapshot
    // before you iterate" house rule (#2270) exists to prohibit. It also
    // collapses what used to be two separate `EquippedWeapon` lookups.
    let weapon_damage = world
        .get::<EquippedWeapon>(aggressor)
        .map(|weapon| weapon.damage);
    if weapon_damage.is_none()
        && let Some(attack) = world.get::<CreatureAttack>(aggressor)
            && attack.damage.is_finite() && attack.damage > 0.0 {
                return attack.damage;
            }
    match weapon_damage {
        // The capture document is explicit that Melee Damage is "an
        // additive bonus to Melee Weapon damage" and that "Unarmed has its
        // own stat" (Unarmed Damage, a different AVIF-governed formula) —
        // the two are gated on whether a weapon is actually equipped, not
        // both stacked onto every swing regardless. Wiring Unarmed Damage
        // itself is a separate, deferred gap (#3092's own suggested fix only
        // names Melee Damage); UNARMED_DAMAGE stays the flat engine baseline
        // it always was for the no-weapon case.
        // GAME-2 — GECK *Weapon Damage Formula*: `MeleeDamageActorValue` is a term of Melee Damage
        // only. Gun Damage has none, and Unarmed Damage (hand to hand, animation type 0) takes the
        // Unarmed actor value instead, so a VATS pistol volley gained Strength x 0.5 a shot. The
        // weapon's animation type decides; an unknown one (no record in the index) keeps the bonus.
        Some(damage) => {
            let anim_type = equipped_weapon_anim_type(world, aggressor);
            let melee = anim_type.is_none_or(crate::limbs::is_melee_anim_type);
            let bonus = if melee { melee_damage_charal_bonus(world, aggressor) } else { 0.0 };
            damage.max(0.0) + bonus + melee_arm_condition_penalty(anim_type, world, aggressor, damage)
        }
        None => UNARMED_DAMAGE,
    }
}

/// The `WEAP` animation type of `aggressor`'s equipped weapon, from its record: `None` with no weapon, no
/// loaded index or no record. Tells a melee weapon from a gun and hand to hand (GAME-2, VATS-LIMB-011).
fn equipped_weapon_anim_type(world: &World, aggressor: EntityId) -> Option<u8> {
    let weapon = world.get::<EquippedWeapon>(aggressor).map(|weapon| weapon.base_form_id)?;
    world.try_resource::<crate::components::LoadedCellIndex>().and_then(|index| match &index.items.get(&weapon)?.kind {
        byroredux_plugin::esm::records::ItemKind::Weapon { anim_type, .. } => Some(*anim_type),
        _ => None,
    })
}

/// VATS-LIMB-011 - `MeleeArmConditionPenalty` of the GECK *Weapon Damage Formula* for the swing `aggressor` is
/// making: negative when a crippled arm reduces it, `0.0` for a gun, no equipped weapon, healthy arms or a load
/// order with no limb effects. The weapon's animation type (read from the record) tells a melee or hand-to-hand
/// weapon from a gun, and which arms hold it. With no weapon there is no base damage for the term to scale: the
/// masters' `Fists` record authors 0.
fn melee_arm_condition_penalty(anim_type: Option<u8>, world: &World, aggressor: EntityId, base_weapon_damage: f32) -> f32 {
    match anim_type.and_then(crate::limbs::arm_penalty_counts_both_arms) {
        Some(both_arms) => crate::limbs::melee_arm_penalty(world, aggressor, base_weapon_damage.max(0.0), both_arms),
        None => 0.0,
    }
}

/// CHARAL-derived additive Melee Damage bonus on top of a weapon's own
/// authored damage (#3092) — FO3/FNV `STR × 0.5`, per
/// `docs/engine/charal-fnv-fo3-ruleset.md`'s "an **additive** bonus to Melee
/// Weapon damage". #5240 — the GECK *Stats Tab — NPC* page says
/// "Melee Damage: Not used." for NPCs; if an in-engine check confirms the AV
/// never enters NPC attack math, this bonus and the row's `ActorGeneral`
/// scope both narrow to the player (today the bonus reaches every aggressor
/// with the row, including `npc_combat_ai_system`'s) — until then the
/// status quo stands, per the capture's CONFLICTED row. (matching how `resolve_inherited_stats`/similar CHARAL
/// consumers degrade: a missing piece means zero contribution, never a
/// panic). `0.0` — not an error — whenever any link in the chain is
/// unavailable: no [`MeleeDamageConfig`] (the loaded game authors no
/// `MeleeDamage` AVIF at all — FO4, TES), no live [`CharacterRuleset`], no
/// `ActorValues` on the aggressor (a non-actor swinging, or a test fixture
/// that doesn't need this), or the row simply doesn't resolve for this
/// actor. `DerivedOutput::Multiplier` (FO4's `×(1 + STR/10)`) still has no
/// reader — vanilla FO4 authors no AVIF to key a derived row on at all (see
/// `fallout4_ruleset`'s docstring, #3093), so there is nothing here to route
/// it through yet; that gap stays open and undocumented-as-solved rather
/// than papered over with an invented lookup.
fn melee_damage_charal_bonus(world: &World, aggressor: EntityId) -> f32 {
    // #3473 — scoped, not shadowed. `let config = *config;` copied the value
    // but left the original binding (and therefore the `MeleeDamageConfig`
    // read guard) live to the end of the function, so the guard sat under
    // every acquisition below it. The block ends the borrow at the copy.
    let Some(melee_damage_avif) = world
        .try_resource::<MeleeDamageConfig>()
        .map(|config| config.melee_damage_avif)
    else {
        return 0.0;
    };
    // `CharacterRuleset` -> `ActorValues` is the direction settled by #3441
    // (see `docs/engine/ecs.md`'s canonical order): the resource is the
    // outer lock, and the `GetActorValue` arm in
    // `crates/scripting/src/condition/eval.rs` — the only site that reads the
    // component first — clones and drops before touching the ruleset. Do not
    // invert these two.
    let Some(ruleset) = world.try_resource::<CharacterRuleset>() else {
        return 0.0;
    };
    let Some(avs) = world.get::<ActorValues>(aggressor) else {
        return 0.0;
    };
    let level = world
        .get::<CharacterLevel>(aggressor)
        .map_or(1, |level| level.level);
    // #4452 — DerivedScope's consumer contract, the same both-fields check
    // as `GetActorValue` in `crates/scripting/src/condition/eval.rs`: this
    // helper evaluates the row for an *arbitrary* aggressor, so a `PlayerOnly`
    // row must not leak its
    // player formula onto an NPC, and a `Multiplier` row's raw ratio must
    // not be added to weapon damage (#2933's leak shape). Tautologically
    // false for every shipped MeleeDamage row (FO3/FNV's is
    // ActorGeneral + Absolute) — the check exists so a future row cannot
    // silently violate the contract a copy of this helper would skip.
    let Some(formula) = ruleset.derived_formula(melee_damage_avif) else {
        return 0.0;
    };
    if formula.scope != DerivedScope::ActorGeneral
        || formula.kind != DerivedOutput::Absolute
    {
        return 0.0;
    }
    // #5042 — the composer `GetActorValue` shares: the formula plus the
    // modifier layers a constant ability left (FNV `MotorRunnerBuff` +10),
    // or an authored carried value. The bare `derived_value` dropped the
    // ability, so the two CHARAL consumers disagreed on the same actor.
    ruleset.actor_value(melee_damage_avif, &avs, level)
}

/// LMC-SET-002 — the unarmed melee reach: the load order's `fCombatDistance`, else the profile's default for it
/// (`CharacterRulesProfile::combat_distance`), else [`MELEE_REACH_BU`] where the game's setting is not this reach or
/// no load order is installed. A non-finite or non-positive authored value is ignored.
fn melee_reach_baseline(world: &World) -> f32 {
    world
        .try_resource::<crate::components::LoadedCellIndex>()
        .and_then(|index| {
            let default = index.0.character_rules.combat_distance()?;
            Some(index.game_setting_float("fCombatDistance").filter(|reach| reach.is_finite() && *reach > 0.0).unwrap_or(default))
        })
        .unwrap_or(MELEE_REACH_BU)
}

/// Weapon-scaled melee reach. `EquippedWeapon::reach` is a multiplier on
/// the baseline ([`melee_reach_baseline`]; 1.0 = same reach as a longsword/mace);
/// `0.0` means the source game's weapon layout isn't decoded yet (see
/// `ItemKind::Weapon::reach`), so it falls back to the flat baseline —
/// same rule the unarmed case already uses.
pub(crate) fn attack_reach_bu(world: &World, aggressor: EntityId) -> f32 {
    let baseline = melee_reach_baseline(world);
    world.get::<EquippedWeapon>(aggressor).filter(|weapon| weapon.reach > 0.0).map_or(baseline, |weapon| baseline * weapon.reach)
}

/// M65 (SNK-ATK-001 to -004) — whether the player's strike on `target` is a sneak attack, and its damage. It is
/// when the player is in the stance and `target` is unaware of them by the row's bar
/// (`detection::unaware_of_player`; V12). Its damage is the row's (`StealthRules::sneak_attack`): FO3 / FNV a
/// critical times the melee or ranged multiplier; Oblivion the Sneak-mastery ladder for the weapon class; Skyrim
/// the class multiplier through *Mod Sneak Attack Mult* (18), flagged only above 1. A sight-only row keeps the
/// damage and sets the flag. Any other strike is `(damage, false)`.
pub(crate) fn sneak_strike(world: &World, aggressor: EntityId, target: EntityId, damage: f32) -> (f32, bool) {
    if PlayerEntity::get(world) != Some(aggressor)
        || !world.has::<byroredux_core::ecs::components::Sneaking>(aggressor)
        || world.get::<Dead>(target).is_some()
        || !crate::detection::unaware_of_player(world, target)
    {
        return (damage, false);
    }
    let base = world.get::<EquippedWeapon>(aggressor).map(|weapon| weapon.base_form_id);
    let weapon = base.map(|base| {
        world
            .try_resource::<crate::inventory::InventoryCatalog>()
            .and_then(|catalog| catalog.weapon_sneak(base))
            // A weapon the catalog does not describe: no critical data, counted as a one-handed melee weapon
            // (FO3 / FNV and Skyrim animation type 1, Oblivion's `DATA` type 0).
            .unwrap_or(byroredux_core::stealth::SneakWeapon { anim_type: 1, ..Default::default() })
    });
    let rules = world.try_resource::<byroredux_core::stealth::StealthRules>().map(|rules| *rules);
    let sneak_skill = crate::detection::actor_value(world, aggressor, "Sneak");
    // SNK-PERK-005 — Skyrim's *Mod Sneak Attack Mult* over the weapon class's multiplier.
    let mod_sneak_attack_mult =
        |mult| byroredux_scripting::perk_entry_points::compose_sneak_attack_mult(world, aggressor, target, mult);
    rules
        .and_then(|rules| rules.sneak_attack(damage, weapon, sneak_skill, &mod_sneak_attack_mult))
        .unwrap_or((damage, true))
}

/// M65 (SNK-DET-016) — record the player's attack as an action sound for the
/// detection tick: the equipped weapon's `VNAM` sound level, nothing for an
/// unarmed strike or a weapon whose game authors none.
fn note_attack_noise(world: &World, aggressor: EntityId) {
    let Some(base) = world.get::<EquippedWeapon>(aggressor).map(|weapon| weapon.base_form_id) else {
        return;
    };
    let Some(sound) = world
        .try_resource::<crate::inventory::InventoryCatalog>()
        .and_then(|catalog| catalog.weapon_sound(base))
    else {
        return;
    };
    if let Some(mut noise) = world.try_resource_mut::<crate::detection::PlayerActionNoise>() {
        noise.rating = noise.rating.max(sound.rating());
    }
}

/// Weapon-scaled swing cooldown. `EquippedWeapon::speed` is a cadence
/// multiplier (>1.0 = faster attacks) on [`MELEE_COOLDOWN_SECONDS`]; `0.0`
/// (unset/undecoded) falls back to the flat baseline.
pub(crate) fn attack_cooldown_seconds(world: &World, aggressor: EntityId) -> f32 {
    world
        .get::<EquippedWeapon>(aggressor)
        .filter(|weapon| weapon.speed > 0.0)
        .map_or(MELEE_COOLDOWN_SECONDS, |weapon| {
            MELEE_COOLDOWN_SECONDS / weapon.speed
        })
}

fn apply_health_damage(
    world: &World,
    target: EntityId,
    health_form_id: u32,
    damage: f32,
) -> Option<(f32, f32)> {
    let mut values = world.query_mut::<ActorValues>()?;
    let values = values.get_mut(target)?;
    let before = values.current(health_form_id);
    values.apply_damage(health_form_id, damage.max(0.0));
    Some((before, values.current(health_form_id)))
}

fn remove_component<T: Component>(world: &World, entity: EntityId) {
    if let Some(mut query) = world.query_mut::<T>() {
        query.remove(entity);
    }
}

fn disable_actor_ai(world: &World, actor: EntityId) {
    crate::npc_spawn::ai_package::clear_ambient_behavior(world, actor);
}

/// [`reconcile_dead_actor`] for an actor that has just died (a combat kill, a scripted `Kill`),
/// as opposed to a corpse the save-load sweep re-reaches. A death ends the actor's magic effects
/// (`magic_effects`' module contract: an effect finishes when "the duration elapsed, or `Dispel` /
/// death"), so they are marked ending here and `ScriptEffectFinish` runs once at the next effect
/// pass. Left alone, effect scripts kept running against a corpse, and an indefinite effect never
/// finished (#6288). Not part of [`reconcile_dead_actor`] itself: that also runs over every saved
/// corpse on a load, which must not execute effect scripts.
pub(crate) fn reconcile_new_death(world: &World, actor: EntityId) -> String {
    byroredux_scripting::magic_effects::dispel(world, actor, None);
    // #7809 — taken before the reconcile, which strips it from every corpse it rebuilds, and added after, so the
    // empty-inventory rule there judges the corpse as it died.
    let death_item = take_death_item(world, actor);
    let outcome = reconcile_dead_actor(world, actor);
    if let Some(list) = death_item {
        match world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()) {
            Some(index) => add_to_corpse(world, actor, &[list], &index),
            None => log::warn!("actor {actor}: death item {list:08X} lost, no record index is loaded"),
        }
    }
    outcome
}

/// Rebuild the runtime consequences of the persisted [`Dead`] fact.
///
/// Live-load deltas are intentionally additive, so absence of AI and
/// animation components is not serialized as a second, generic tombstone
/// format. Both the combat transition and save-load drain call this one
/// reconciler, keeping those derived removals consistent (#3022).
pub(crate) fn reconcile_dead_actor(world: &World, actor: EntityId) -> String {
    // #5432 — a corpse stops talking: cut any dialogue voice line (and other
    // entity-anchored sound) the actor was speaking. Death sounds are
    // detached one-shots, so they are not affected.
    crate::systems::dialogue_voice::stop_line_voice(world, actor);
    // M47.2 — a dead `Boss` can clear its location (idempotent, so the
    // save-load sweep re-reaching a corpse is harmless).
    byroredux_scripting::note_actor_death(world, actor);
    // #7809 — a corpse the save-load sweep rebuilds already has its death item
    // in the saved inventory.
    remove_component::<PendingDeathItem>(world, actor);
    // A freshly respawned corpse can regain its authored weapon before the
    // save's empty inventory is overlaid. Absence of EquippedWeapon is not a
    // saved tombstone, so reconstruct the take-all result from saved inventory.
    if world
        .get::<byroredux_core::ecs::components::Inventory>(actor)
        .is_some_and(|inventory| inventory.is_empty())
    {
        if let Some(mut equipment) =
            world.query_mut::<byroredux_core::ecs::components::EquipmentSlots>()
            && let Some(slots) = equipment.get_mut(actor) {
                *slots = byroredux_core::ecs::components::EquipmentSlots::new();
            }
        remove_component::<EquippedWeapon>(world, actor);
    }
    disable_actor_ai(world, actor);
    // #5870 — the package the actor was running ends with it: report
    // `-> None` so its Change fragment runs and `GetCurrentPackage` stops
    // answering with a corpse's last package. A second reconcile (save-load
    // sweep) finds nothing reported and is a no-op.
    if let Some(Some(package)) = byroredux_scripting::reported_package(world, actor) {
        byroredux_scripting::report_package_transition(world, actor, Some(package), None);
    }
    // #5861 — a corpse's behavior-graph runtime goes with its animation
    // players. Left in place, the graph step, `graph_locomotion_system` (which
    // sends `moveStop` for a parked corpse) and the lazy-clip restart in
    // `resolve_wanted` (every actor sharing the graph) all put a clip back on
    // it through `apply_playback_for`. While the graph lives its clips fight
    // the ragdoll writeback on every rig, so it goes at death.
    remove_component::<byroredux_scripting::ObjectAnimationGraph>(world, actor);
    remove_component::<crate::systems::GraphLocomotion>(world, actor);
    remove_component::<crate::systems::ConsoleWalk>(world, actor);
    // #3708 (ECS-P2-03) — `disable_actor_ai` -> `clear_ambient_behavior`
    // deliberately does NOT remove `AmbientPackageRuntime` (it's shared
    // with the live schedule-handover path, where that runtime state must
    // survive), so a corpse kept it forever: its
    // `last_evaluated_game_minute` marker froze at the actor's final live
    // evaluation, permanently satisfying `ambient_ai_package_system`'s
    // pass-2 "due" gate on every subsequent frame whose game-minute
    // differs, and pass 3 paid a real `package_candidates` clone (plus a
    // `Dead` lookup) for it every time before the pass-3 loop's `Dead`
    // skip ever ran. A corpse has no package to select — remove the
    // runtime here, in the death-only path, not in the shared handover
    // function. `EvaluatePackageRequest` is comparatively low-priority
    // (it's a one-shot marker `scripting::package::scene_package_system`
    // drains every tick regardless), removed alongside for the same
    // reason: a corpse needs neither.
    remove_component::<crate::components::AmbientPackageRuntime>(world, actor);
    remove_component::<byroredux_scripting::EvaluatePackageRequest>(world, actor);
    // #4693 (GAME-D4-2026-09-21-01) — `AiCombatState` was torn down only by
    // `npc_combat_ai_system`'s own dead-attacker branch, so it survived one
    // tick past death; that branch also wrote the corpse's `Transform` to
    // world origin as a side effect of the unconditional decision apply,
    // and `Transform` is a saved mutable delta — the corpse root landed at
    // (0,0,0) in any save taken after the kill. Death teardown owns the
    // removal now (same #3708 precedent as `AmbientPackageRuntime`), and
    // the combat system keeps its own branch as the one-tick fallback for
    // deaths its reconcile pass doesn't see.
    remove_component::<byroredux_scripting::AiCombatState>(world, actor);
    // #6289 — ObScript `Look`'s forced head-track: `head_look_system` turns the head bone by a delta
    // on whatever pose the clip left, and a corpse has no clip (nor a ragdoll writing last), so the
    // head drifted. Only `StopLook` or a vanished target removed it.
    remove_component::<byroredux_scripting::obscript_anim::HeadLook>(world, actor);
    // NPC playback can be owned by the placed actor, with root_entity
    // targeting the skeleton. Removing only the skeleton's player leaves
    // that controller sampling over the corpse every frame.
    remove_component::<AnimationPlayer>(world, actor);
    remove_component::<byroredux_core::animation::AnimationStack>(world, actor);
    let Some(skeleton_root) = world
        .get::<AnimationTarget>(actor)
        .map(|target| target.skeleton_root)
    else {
        return "; no ragdoll target".to_owned();
    };
    remove_component::<AnimationPlayer>(world, skeleton_root);
    remove_component::<byroredux_core::animation::AnimationStack>(world, skeleton_root);
    // #4814 — reconciliation can reach one corpse twice (an authored
    // "Starts Dead" actor queued at spawn, then swept again by a save
    // load's `reconcile_dead_actor_runtime_state`). `activate_ragdoll`
    // builds a fresh multibody every call, so the second pass must not.
    if world
        .get::<crate::ragdoll::RagdollActive>(skeleton_root)
        .is_some()
    {
        return "; ragdoll already active".to_owned();
    }
    // #5015 — an authored corpse is posed before its bodies are seeded, so it
    // lies where the plugin placed it instead of collapsing from the spawn
    // pose. One-shot: the pose is consumed whether or not it applies, and a
    // refused pose (an unfamiliar skeleton) falls back to the collapse.
    let posed = remove_component_taking::<crate::ragdoll_pose::AuthoredRagdollPose>(world, actor)
        .map(|pose| crate::ragdoll_pose::pose_skeleton(world, skeleton_root, &pose.0));
    let pose_note = match posed {
        Some(Ok(bones)) => format!("; posed {bones} bones from XRGD"),
        Some(Err(reason)) => {
            log::debug!("actor {actor}: XRGD pose not applied: {reason}");
            format!("; XRGD pose not applied ({reason})")
        }
        None => String::new(),
    };
    match crate::ragdoll::activate_ragdoll(world, skeleton_root) {
        Ok(body_count) => format!("{pose_note}; ragdoll activated ({body_count} bodies)"),
        Err(error) => format!("{pose_note}; ragdoll unavailable: {error}"),
    }
}

/// Remove `T` from `entity` and hand it back (`remove_component` discards it).
fn remove_component_taking<T: Component>(world: &World, entity: EntityId) -> Option<T> {
    world.query_mut::<T>()?.remove(entity)
}

/// M47.2 — `Game.RewardPlayerXP`'s XP modifier (FO4): `fXPModBase +
/// fXPModMult · INT` (Fallout4.esm authors 1.0 / 0.03 — 3% per point, the
/// Fallout wiki's measured Intelligence rule). Installed where both settings
/// are authored.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct XpModifierRules {
    base: f32,
    per_intelligence: f32,
}

impl Resource for XpModifierRules {}

pub(crate) fn install_xp_modifier_rules(
    world: &mut World,
    index: &byroredux_plugin::esm::records::EsmIndex,
) -> bool {
    match (
        index.game_setting_float("fXPModBase"),
        index.game_setting_float("fXPModMult"),
    ) {
        (Some(base), Some(per_intelligence)) => {
            world.insert_resource(XpModifierRules {
                base,
                per_intelligence,
            });
            true
        }
        _ => {
            world.remove_resource::<XpModifierRules>();
            false
        }
    }
}

/// The player's Intelligence in `view`, through the ruleset's composition.
fn player_intelligence(
    world: &World,
    player: EntityId,
    view: byroredux_scripting::condition::ActorValueView,
) -> f32 {
    world
        .try_resource::<byroredux_scripting::ActorValueNames>()
        .and_then(|names| names.resolve("Intelligence"))
        .map_or(0.0, |intelligence| {
            byroredux_scripting::condition::actor_value_view(world, player, intelligence, view)
        })
}

/// M47.2 — script `Game.RewardPlayerXP` grants (`PendingPlayerXp`): a
/// non-direct grant takes the XP modifier, then the shared level roll.
pub(crate) fn scripted_experience_system(world: &World, _dt: f32) {
    let grants = world
        .try_resource_mut::<byroredux_scripting::story_manager::PendingPlayerXp>()
        .map(|mut pending| std::mem::take(&mut pending.0))
        .unwrap_or_default();
    if grants.is_empty() {
        return;
    }
    let Some(player) = crate::systems::PlayerEntity::get(world)
    else {
        return;
    };
    let modifier = world.try_resource::<XpModifierRules>().map(|rules| *rules);
    for (amount, direct) in grants {
        let xp = match modifier {
            Some(rules) if !direct => {
                let mult = rules.base
                    + rules.per_intelligence
                        * player_intelligence(world, player, byroredux_scripting::condition::ActorValueView::Current);
                (amount as f32 * mult).round().max(0.0) as u32
            }
            _ => amount,
        };
        log::info!("Script experience: +{xp} XP");
        grant_experience(world, player, xp);
    }
}

/// M47.2 — script `Game.AdvanceSkill` calls (`PendingSkillAdvances`): the
/// usage XP banks against the player's skill, and each skill rank it reaches
/// feeds character XP (`LevelingModel::xp_from_skill_rank`) through the shared
/// level roll. Skyrim's skill-XP model only: another ruleset's player has no
/// skill-use leveling, so the call changes nothing there.
pub(crate) fn scripted_skill_system(world: &World, _dt: f32) {
    let advances = world
        .try_resource_mut::<byroredux_scripting::PendingSkillAdvances>()
        .map(|mut pending| std::mem::take(&mut pending.0))
        .unwrap_or_default();
    if advances.is_empty() {
        return;
    }
    let Some(player) = crate::systems::PlayerEntity::get(world)
    else {
        return;
    };
    let leveling = world
        .try_resource::<CharacterRuleset>()
        .map(|ruleset| ruleset.leveling);
    for (skill, magnitude) in advances {
        let reached = byroredux_scripting::advance_skill(world, player, &skill, magnitude);
        for level in reached {
            log::info!("Script skill advance: {skill} reached {level}");
            if let Some(xp) = leveling.and_then(|leveling| leveling.xp_from_skill_rank(level)) {
                grant_experience(world, player, xp.round().max(0.0) as u32);
            }
        }
    }
}

/// Oblivion skill-use leveling (OSL-XP-007): the one system that drains `PendingSkillUse`, the skill uses
/// the combat, magic, movement and detection systems queued, into the experience entry point for the
/// player. A ruleset that does not level by skill use drops them unapplied.
pub(crate) fn skill_use_system(world: &World, _dt: f32) {
    byroredux_scripting::oblivion_skill_use::skill_use_system(world, crate::systems::PlayerEntity::get(world));
}

/// M47.2 — script `Kill` requests (`PendingScriptKills`), through the same
/// death path as a lethal hit: an essential victim goes into bleedout
/// instead (the CK *Kill* console page: "Essential actors will be made
/// 'unconscious'"); otherwise `Dead`, the KILL story event with the script's
/// killer, and the queued teardown. `Kill` does not change Health.
pub(crate) fn scripted_kill_system(world: &World, _dt: f32) {
    let kills = world
        .try_resource_mut::<byroredux_scripting::story_manager::PendingScriptKills>()
        .map(|mut pending| std::mem::take(&mut pending.0))
        .unwrap_or_default();
    for (victim, killer, silent) in kills {
        if world.get::<Dead>(victim).is_some()
            || byroredux_scripting::spare_from_death(world, victim, killer)
        {
            continue;
        }
        if let Some(mut dead) = world.query_mut::<Dead>() {
            dead.insert(victim, Dead);
        }
        queue_dead_actor_reconciliation(world, victim);
        if silent {
            // CK *KillSilent*: "without a kill event" — the Story Manager's
            // KILL is not raised; the victim's own `OnDeath` still is.
            crate::systems::story_events::raise_death_event(world, victim, killer);
        } else {
            crate::systems::story_events::raise_kill_story_event(world, victim, killer);
        }
    }
}

/// Drain parallel-safe death notifications after all producers have run.
pub(crate) fn reconcile_pending_dead_actors_system(world: &World, _dt: f32) {
    let actors = world
        .try_resource_mut::<PendingDeathReconciliations>()
        .map(|mut pending| std::mem::take(&mut pending.actors))
        .unwrap_or_default();
    for actor in actors {
        if world.get::<Dead>(actor).is_some() {
            // #6070 — the one record of a queued death's outcome (an authored
            // corpse's XRGD pose, its ragdoll); a combat kill traces its own.
            let outcome = reconcile_new_death(world, actor);
            log::debug!("actor {actor}: death reconciled{outcome}");
        }
    }
}

/// Reconcile every saved death marker after a freshly loaded cell has had its
/// mutable deltas applied. Returns the number of dead actors processed.
pub(crate) fn reconcile_dead_actor_runtime_state(world: &World) -> usize {
    let actors: Vec<EntityId> = world
        .query::<Dead>()
        .map(|dead| dead.iter().map(|(entity, _)| entity).collect())
        .unwrap_or_default();
    if !actors.is_empty() {
        // Save deltas just changed local placements, and fresh NIF bones
        // may still carry model-space globals. Seed physics only after the
        // full hierarchy reflects those placements. Once built, a dynamic
        // ragdoll owns its pose; a later ordinary propagation cannot repair
        // a body accidentally created at the world origin.
        byroredux_core::ecs::make_transform_propagation_system()(world, 0.0);
    }
    for actor in actors.iter().copied() {
        reconcile_dead_actor(world, actor);
    }
    actors.len()
}

/// A swing or shot of the player's that struck nothing.
fn record_miss(world: &World, outcome: &str) {
    if let Some(mut state) = world.try_resource_mut::<CombatState>() {
        state.record(
            true,
            CombatTraceEntry {
                target: None,
                incoming: 0.0,
                damage: 0.0,
                health_before: None,
                health_after: None,
                killed: false,
                outcome: outcome.to_owned(),
            },
        );
    }
}

/// #5432 — death teardown cuts the corpse's voice. A headless world has no
/// audio manager to observe, so the shared reconciler's call is pinned by
/// source (every live and restored death funnels through it).
#[cfg(test)]
mod death_voice_source_tests {
    #[test]
    fn dead_actor_reconciler_stops_the_actors_voice_line() {
        let src = include_str!("combat.rs");
        let start = src
            .find("pub(crate) fn reconcile_dead_actor(")
            .expect("the shared death reconciler must exist");
        let body = &src[start..];
        let body = &body[..body.find("\n}\n").expect("function closes at column 0")];
        assert!(
            body.contains("dialogue_voice::stop_line_voice(world, actor)"),
            "reconcile_dead_actor must cut the dead actor's voice line (#5432)"
        );
    }
}

/// M65 PRD §7.2 scenario 8 (A8, SNK-ATK-001, -003) on FO3 and FNV.
#[cfg(test)]
mod sneak_attack_tests {
    use super::*;
    use byroredux_core::ecs::components::{Awareness, GlobalTransform, LightSource, Sneaking};
    use byroredux_core::math::{Quat, Vec3};
    use byroredux_core::stealth::{StealthKind, StealthRules};

    /// A sneaking player 400 BU down −Z from a detector at the origin. `aware`: the detector faces the player
    /// and a lamp lights them; otherwise it faces away in the dark.
    fn scene(kind: StealthKind, aware: bool) -> (World, EntityId, EntityId) {
        let mut world = World::new();
        world.register::<GlobalTransform>();
        world.register::<Awareness>();
        world.register::<Sneaking>();
        world.register::<LightSource>();
        world.register::<Dead>();
        world.register::<EquippedWeapon>();
        let player = world.spawn();
        world.insert(player, GlobalTransform::new(Vec3::new(0.0, 0.0, -400.0), Quat::IDENTITY, 1.0));
        world.insert(player, Sneaking);
        world.insert_resource(PlayerEntity(Some(player)));
        let target = world.spawn();
        let facing = if aware { Quat::IDENTITY } else { Quat::from_rotation_y(std::f32::consts::PI) };
        world.insert(target, GlobalTransform::new(Vec3::ZERO, facing, 1.0));
        if aware {
            let lamp = world.spawn();
            world.insert(lamp, GlobalTransform::new(Vec3::new(0.0, 0.0, -400.0), Quat::IDENTITY, 1.0));
            world.insert(
                lamp,
                LightSource {
                    emitter: byroredux_core::lighting::Emitter::from_legacy_world_units(
                        512.0,
                        [1.0; 3],
                        byroredux_core::lighting::EmitterKind::Point,
                        [0.0; 3],
                        0.0,
                        1.0,
                        byroredux_core::lighting::VisibilityMask::for_legacy_local_light(),
                    ),
                    ..Default::default()
                },
            );
        }
        // Both masters author ranged ×2 and the unarmed crit ×1; melee ×5 is the executable's.
        world.insert_resource(
            StealthRules::resolve(kind, |name| match name {
                "fCombatDamageBonusSneakingMult" => Some(2.0),
                "fCombatUnarmedCritDamageMult" => Some(1.0),
                _ => None,
            })
            .0,
        );
        world.insert_resource(crate::detection::DetectionConfig { max_distance: 1500.0, exterior_mult: 2.0 });
        (world, player, target)
    }

    #[test]
    fn a_strike_on_an_unaware_detector_is_a_sneak_attack_with_the_games_multiplier() {
        for kind in [StealthKind::Fallout3, StealthKind::FalloutNv] {
            // Unarmed: a critical of the damage × 1, then melee ×5.
            let (world, player, target) = scene(kind, false);
            assert_eq!(sneak_strike(&world, player, target, 10.0), ((10.0 + 10.0) * 5.0, true), "{kind:?} unaware");

            let (world, player, target) = scene(kind, true);
            assert_eq!(sneak_strike(&world, player, target, 10.0), (10.0, false), "{kind:?} aware: neither");

            let (world, player, target) = scene(kind, false);
            world.query_mut::<Sneaking>().unwrap().remove(player);
            assert_eq!(sneak_strike(&world, player, target, 10.0), (10.0, false), "{kind:?} not in the stance");
            assert_eq!(sneak_strike(&world, target, player, 10.0), (10.0, false), "{kind:?} only the player's strikes");
        }
    }

    /// PRD §7.2 scenario 8 (Oblivion, Skyrim; SNK-ATK-002, -004). Both read the target's stored value toward the
    /// player (V12), and the strike carries a one-handed weapon the catalog does not describe: Oblivion's Novice
    /// melee ladder (×4), Skyrim's one-handed sword (×2, `SkyrimSE.exe`'s default).
    #[test]
    fn oblivion_and_skyrim_strikes_read_the_stored_value_and_take_their_multipliers() {
        use byroredux_core::ecs::components::InventoryIndex;
        for (kind, expected) in [(StealthKind::Oblivion, 40.0), (StealthKind::Skyrim, 20.0)] {
            let strike = |stored: f32, fighting: bool| {
                let (mut world, player, target) = scene(kind, false);
                world.insert_resource(StealthRules::resolve(kind, |_| None).0);
                let weapon = EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: 0x1234, damage: 10.0, reach: 0.0, speed: 0.0 };
                world.insert(player, weapon);
                world.insert(target, Awareness { terms: byroredux_core::stealth::DetectionTerms { value: stored, ..Default::default() }, ..Default::default() });
                if fighting {
                    world.register::<byroredux_scripting::AiCombatState>();
                    world.insert(target, byroredux_scripting::AiCombatState { target: player, attack_cooldown_remaining: 0.0 });
                }
                sneak_strike(&world, player, target, 10.0)
            };
            assert_eq!(strike(-5.0, false), (expected, true), "{kind:?}: stored value at most 0");
            assert_eq!(strike(3.0, false), (10.0, false), "{kind:?}: stored value above 0");
        }
        let oblivion = |stored, fighting| {
            let (mut world, player, target) = scene(StealthKind::Oblivion, false);
            world.insert_resource(StealthRules::resolve(StealthKind::Oblivion, |_| None).0);
            world.insert(target, Awareness { terms: byroredux_core::stealth::DetectionTerms { value: stored, ..Default::default() }, ..Default::default() });
            if fighting {
                world.register::<byroredux_scripting::AiCombatState>();
                world.insert(target, byroredux_scripting::AiCombatState { target: player, attack_cooldown_remaining: 0.0 });
            }
            sneak_strike(&world, player, target, 10.0).1
        };
        assert!(!oblivion(-30.0, true), "fighting the player: above iAICombatMinDetection (-50) is aware");
        assert!(oblivion(-60.0, true));
    }

    #[test]
    fn oblivion_sneak_attack_reads_the_players_installed_skill() {
        use byroredux_core::ecs::components::ActorValues;
        use byroredux_plugin::esm::{reader::{GameKind, GlobalSlot}, records::EsmIndex};
        let (mut world, player, target) = scene(StealthKind::Oblivion, false);
        let mut index = EsmIndex { game: GameKind::Oblivion, ..Default::default() };
        index.install_oblivion_actor_values(GlobalSlot::Regular(1)).unwrap();
        byroredux_scripting::install_actor_value_names(&mut world, &index);
        let sneak = index.actor_value_form_id("Sneak").unwrap();
        world.insert(player, ActorValues::from_pairs([(sneak, 20.0)]));
        world.insert(target, Awareness { terms: byroredux_core::stealth::DetectionTerms { value: -5.0, ..Default::default() }, ..Default::default() });
        assert_eq!(sneak_strike(&world, player, target, 10.0), (40.0, true));
        world.get_mut::<ActorValues>(player).unwrap().set_base(sneak, 100.0);
        assert_eq!(sneak_strike(&world, player, target, 10.0), (60.0, true));
    }

    /// Player-archery BOW-DMG-004: a hit from the player's arrow takes the bow's sneak multiplier from the stealth rules
    /// (Oblivion: 2 at Sneak 0 to 24, 3 from 25), not the melee ladder's 4 and 6, and not a bow-local copy.
    #[test]
    fn a_bow_hit_takes_the_bow_sneak_multiplier() {
        use byroredux_core::ecs::components::{ActorValues, EquippedWeapon, InventoryIndex};
        use byroredux_plugin::esm::records::{common::CommonItemFields, ItemKind, ItemRecord};
        use byroredux_plugin::esm::{reader::{GameKind, GlobalSlot}, records::EsmIndex};
        const BOW: u32 = 0x25231;
        let (mut world, player, target) = scene(StealthKind::Oblivion, false);
        let mut index = EsmIndex { game: GameKind::Oblivion, ..Default::default() };
        index.install_oblivion_actor_values(GlobalSlot::Regular(1)).unwrap();
        let mut kind = ItemKind::weapon_stub(8, 0);
        if let ItemKind::Weapon { oblivion_type, .. } = &mut kind {
            *oblivion_type = 5;
        }
        index.items.insert(BOW, ItemRecord { form_id: BOW, common: CommonItemFields::default(), kind });
        byroredux_scripting::install_actor_value_names(&mut world, &index);
        crate::inventory::install_catalog(&mut world, &index);
        // `Oblivion.esm`'s authored bow ladder (2 at Novice, 3 above) over the executable's defaults.
        world.insert_resource(
            StealthRules::resolve(StealthKind::Oblivion, |name| match name {
                "fPerkSneakAttackMarksmanNoviceMult" => Some(2.0),
                "fPerkSneakAttackMarksmanApprenticeMult"
                | "fPerkSneakAttackMarksmanJourneymanMult"
                | "fPerkSneakAttackMarksmanExpertMult"
                | "fPerkSneakAttackMarksmanMasterMult" => Some(3.0),
                _ => None,
            })
            .0,
        );
        world.register::<EquippedWeapon>();
        world.insert(player, EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: BOW, damage: 8.0, reach: 0.0, speed: 1.0 });
        let sneak = index.actor_value_form_id("Sneak").unwrap();
        world.insert(player, ActorValues::from_pairs([(sneak, 20.0)]));
        world.insert(target, Awareness { terms: byroredux_core::stealth::DetectionTerms { value: -5.0, ..Default::default() }, ..Default::default() });
        assert_eq!(sneak_strike(&world, player, target, 10.0), (20.0, true), "bow, Novice: x2");
        world.get_mut::<ActorValues>(player).unwrap().set_base(sneak, 30.0);
        assert_eq!(sneak_strike(&world, player, target, 10.0), (30.0, true), "bow, Apprentice: x3");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::AmbientPackageRuntime;
    use byroredux_core::ecs::components::InventoryIndex;
    use byroredux_core::ecs::components::{FollowBehavior, FollowState};
    use byroredux_scripting::EvaluatePackageRequest;
    use std::sync::Arc;

    /// #4452 — the melee-damage helper honours DerivedScope's consumer
    /// contract (same both-fields check as `GetActorValue`): only an
    /// ActorGeneral + Absolute row may contribute weapon damage for an
    /// arbitrary aggressor. PlayerOnly rows must not leak their player
    /// formula, and a Multiplier row's raw ratio is not a damage addend.
    #[test]
    fn melee_charal_bonus_honors_scope_and_output_contracts() {
        use byroredux_core::character::{DerivedInput, DerivedStatFormula, LevelingModel};
        const STR: u32 = 0x05;
        const MELEE: u32 = 0x2E0;
        let world_with = |formula: DerivedStatFormula| {
            let mut world = World::new();
            world.insert_resource(MeleeDamageConfig {
                melee_damage_avif: MELEE,
            });
            world.insert_resource(
                CharacterRuleset::new(LevelingModel::FO4).with_derived(MELEE, formula),
            );
            let actor = world.spawn();
            world.insert(actor, ActorValues::from_pairs([(STR, 6.0)]));
            world.insert(actor, CharacterLevel { level: 3, xp: 0 });
            (world, actor)
        };
        let affine = || DerivedStatFormula::affine(DerivedInput::actor_value(STR), 0.5, 2.0);

        let (world, actor) = world_with(affine());
        assert_eq!(melee_damage_charal_bonus(&world, actor), 5.0);

        let (world, actor) = world_with(affine().player_only());
        assert_eq!(
            melee_damage_charal_bonus(&world, actor),
            0.0,
            "PlayerOnly MeleeDamage row must not apply to an arbitrary aggressor"
        );

        let (world, actor) = world_with(affine().as_multiplier());
        assert_eq!(
            melee_damage_charal_bonus(&world, actor),
            0.0,
            "a Multiplier row's raw ratio is not a damage addend"
        );

        // #5042 — FNV `MotorRunnerBuff` shape: a constant MeleeDamage +10 on
        // an actor whose derivation carries no MeleeDamage adds to the
        // formula instead of being dropped.
        let (mut world, actor) = world_with(affine());
        world
            .get_mut::<ActorValues>(actor)
            .unwrap()
            .mod_permanent(MELEE, 10.0);
        assert_eq!(melee_damage_charal_bonus(&world, actor), 15.0);
    }

    fn damage_fixture(
        health: f32,
        weapon_damage: Option<f32>,
        blocked: bool,
    ) -> (World, EntityId, EntityId) {
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<ActorValues>();
        world.register::<ActorVitals>();
        world.register::<EquippedWeapon>();
        world.register::<Dead>();
        world.insert_resource(CombatState::default());

        let aggressor = world.spawn();
        if let Some(damage) = weapon_damage {
            world.insert(
                aggressor,
                EquippedWeapon {
                    inventory_index: InventoryIndex(0),
                    base_form_id: 0x1CB64,
                    damage,
                    reach: 0.0,
                    speed: 0.0,
                },
            );
        }
        let target = world.spawn();
        world.insert(target, ActorValues::from_pairs([(0x2D4, health)]));
        world.insert(target, ActorVitals { health: 0x2D4 });
        // Mirror the live producer: resolve damage once, at production
        // time, and put it on the event (#2980).
        world.insert(
            target,
            byroredux_scripting::HitEvent {
                aggressor,
                source: aggressor,
                projectile: 0,
                damage: attack_damage(&world, aggressor),
                power_attack: false,
                sneak_attack: false,
                bash_attack: false,
                blocked,
                arrow: false,
                physical: None,
                ignores_resistance: false,
            },
        );
        (world, aggressor, target)
    }

    /// #7054 — Oblivion's Block, from the defender's side: a defender holding Block stops the documented share of an actor's
    /// hit (a shield 1% a level to 75%, a weapon 0.5%, bare hands 0.25% of an unarmed attacker and nothing of an armed one),
    /// the blocking player earns Block once at 1.25 per blocked hit, and a defender not holding Block, or a hit that is not an
    /// actor's strike, takes it all and earns nothing.
    #[test]
    fn a_blocking_defender_stops_a_share_of_the_hit_and_earns_block() {
        use byroredux_core::character::{BlockModel, CharacterRuleset, LevelingModel};
        use byroredux_core::ecs::components::EquipmentSlots;
        use byroredux_plugin::esm::records::{AvifRecord, EsmIndex};
        use byroredux_scripting::oblivion_skill_use::PendingSkillUse;
        const BLOCK_AV: u32 = 0x3F;
        // (blocking, shield worn, weapon wielded, attacker armed, attacker is an actor) -> (health left, Block uses queued)
        let run = |blocking: bool, shield: bool, weapon: bool, armed: bool, actor: bool, skill: f32| {
            let (mut world, aggressor, target) = damage_fixture(100.0, armed.then_some(20.0), false);
            if !armed {
                world.get_mut::<byroredux_scripting::HitEvent>(target).unwrap().damage = 20.0;
            }
            if actor {
                world.insert(aggressor, ActorVitals { health: 0x2D4 });
            }
            let mut index = EsmIndex::default();
            index.actor_values.insert(BLOCK_AV, AvifRecord { form_id: BLOCK_AV, editor_id: "AVBlock".into(), ..Default::default() });
            world.insert_resource(byroredux_scripting::ActorValueNames::from_index(&index));
            world.insert_resource(BlockModel::OBLIVION);
            world.insert_resource(CharacterRuleset::new(LevelingModel::OBLIVION));
            world.insert_resource(PendingSkillUse::default());
            world.insert_resource(PlayerEntity(Some(target)));
            world.register::<MeleeState>();
            world.register::<EquipmentSlots>();
            world.insert(target, MeleeState { cooldown_remaining: 0.0, blocking });
            world.get_mut::<ActorValues>(target).unwrap().set_base(BLOCK_AV, skill);
            if weapon {
                world.insert(target, EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: 0x1, damage: 5.0, reach: 0.0, speed: 0.0 });
            }
            if shield {
                let mut slots = EquipmentSlots::new();
                slots.occupants[13] = Some(InventoryIndex(1));
                world.insert(target, slots);
            }
            combat_damage_system(&world, 0.0);
            let health = world.get::<ActorValues>(target).unwrap().current(0x2D4);
            let uses: Vec<f32> = world.resource::<PendingSkillUse>().0.iter().filter(|record| record.skill == 15).map(|record| record.amount).collect();
            (health, uses)
        };
        let near = |(health, uses): (f32, Vec<f32>), want_health: f32, want_uses: &[f32]| {
            assert!((health - want_health).abs() < 1e-3, "health {health} vs {want_health}");
            assert_eq!(uses, want_uses);
        };
        near(run(false, false, true, true, true, 40.0), 80.0, &[]);
        near(run(true, false, true, true, true, 40.0), 84.0, &[1.25]); // a weapon: 0.5% x 40 = 20% of 20
        near(run(true, true, true, true, true, 100.0), 95.0, &[1.25]); // a shield: 75% of 20 stopped
        near(run(true, true, false, true, true, 40.0), 88.0, &[1.25]); // a shield, 40%
        near(run(true, false, false, true, true, 40.0), 80.0, &[]); // bare hands against a weapon: no effect
        near(run(true, false, false, false, true, 40.0), 82.0, &[1.25]); // bare hands against an unarmed attacker: 10% of 20
        near(run(true, false, true, true, false, 40.0), 80.0, &[]); // a trap's or script's hit is not blocked
    }

    #[test]
    fn skyrim_block_guard_uses_canonical_hands() {
        use byroredux_core::character::{BlockGuard, BlockModel};
        use byroredux_core::ecs::components::{EquipmentSlots, GlobalTransform, Inventory, ItemStack};
        use byroredux_core::math::{Quat, Vec3};
        use byroredux_plugin::esm::records::{AvifRecord, EsmIndex, ItemKind, ItemRecord, SlotHands};
        use byroredux_scripting::hands::{HandCatalog, HandWeapon};

        const SHIELD: u32 = 0x300;
        const TORCH: u32 = 0x301;
        const SWORD: u32 = 0x302;
        const ARMOR: u32 = 0x303;
        const BLOCK_AV: u32 = 0x304;

        let (mut world, attacker, actor) = damage_fixture(100.0, Some(20.0), false);
        world.register::<GlobalTransform>();
        world.register::<MeleeState>();
        world.register::<Inventory>();
        world.register::<EquipmentSlots>();
        world.insert(attacker, ActorVitals { health: 0x2D4 });
        world.insert(attacker, GlobalTransform::new(Vec3::NEG_Z, Quat::IDENTITY, 1.0));
        world.insert(actor, GlobalTransform::IDENTITY);
        world.insert(actor, MeleeState { blocking: true, ..Default::default() });
        world.insert_resource(BlockModel::SKYRIM);
        world.insert_resource(PlayerEntity(Some(actor)));
        world.insert_resource(crate::components::InputState::default());
        let mut index = EsmIndex::default();
        index.actor_values.insert(BLOCK_AV, AvifRecord { form_id: BLOCK_AV, editor_id: "AVBlock".into(), ..Default::default() });
        index.items.insert(SHIELD, ItemRecord {
            form_id: SHIELD,
            common: Default::default(),
            kind: ItemKind::Armor {
                biped_flags: 1 << 12, dt: 0.0, dr: 0, health: 0, armor_rating_x100: 1500,
                equip_type: 0, armor_type: None, female_model_path: String::new(), armatures: Vec::new(),
            },
        });
        world.insert_resource(byroredux_scripting::ActorValueNames::from_index(&index));
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
        world.get_mut::<byroredux_scripting::HitEvent>(actor).unwrap().physical =
            Some(byroredux_scripting::events::PhysicalHit::from_attacker(17.0));
        let mut catalog = HandCatalog::default();
        catalog.insert_shield(SHIELD);
        catalog.insert_torch(TORCH);
        catalog.insert_weapon(SWORD, HandWeapon { anim_type: 1, hands: SlotHands::Right });
        world.insert_resource(catalog);

        let mut inventory = Inventory::new();
        let shield = inventory.push(ItemStack::new(SHIELD, 1));
        let torch = inventory.push(ItemStack::new(TORCH, 1));
        let sword = inventory.push(ItemStack::new(SWORD, 1));
        let armor = inventory.push(ItemStack::new(ARMOR, 1));
        world.insert(actor, inventory);

        let fallback = BlockModel::OBLIVION;
        let mut shield_and_sword = EquipmentSlots { weapon: Some(sword), ..Default::default() };
        shield_and_sword.equip(1 << 12, shield);
        // An ordinary armor item in the fallback shield bit must not hide the right-hand guard.
        let mut right_sword = EquipmentSlots { weapon: Some(sword), ..Default::default() };
        right_sword.equip(1 << fallback.legacy_shield_bit().unwrap(), armor);
        let left_torch = EquipmentSlots { left_hand: Some(torch), ..Default::default() };
        let left_sword = EquipmentSlots { left_hand: Some(sword), ..Default::default() };

        for (case, slots, expected, health) in [
            ("shield takes priority over right-hand sword", shield_and_sword, BlockGuard::Shield, 90.5),
            ("left torch", left_torch.clone(), BlockGuard::Weapon, 87.7),
            ("right sword", right_sword, BlockGuard::Weapon, 87.7),
            ("left sword", left_sword, BlockGuard::Weapon, 87.7),
            ("empty hands", EquipmentSlots::new(), BlockGuard::Hands, 80.0),
        ] {
            world.insert(actor, slots);
            world.insert(actor, ActorValues::from_pairs([(0x2D4, 100.0), (BLOCK_AV, 100.0)]));
            assert_eq!(block_guard(&world, BlockModel::SKYRIM, actor).0, expected, "{case}");
            combat_damage_system(&world, 0.0);
            let actual = world.get::<ActorValues>(actor).unwrap().current(0x2D4);
            assert!((actual - health).abs() < 1e-4, "{case}: {actual} vs {health}");
        }

        world.insert(actor, left_torch);
        let event = *world.get::<byroredux_scripting::HitEvent>(actor).unwrap();
        world.resource_mut::<crate::components::InputState>().yaw = std::f32::consts::PI;
        assert_eq!(target_block(&world, &event, actor), None, "the attacker is behind the player's view");
        world.resource_mut::<crate::components::InputState>().yaw = 0.0;
        let trap = byroredux_scripting::HitEvent { physical: None, ..event };
        assert_eq!(target_block(&world, &trap, actor), None, "an event lacking physical attack provenance bypasses the guard");
        let arrow = byroredux_scripting::HitEvent {
            physical: Some(byroredux_scripting::events::PhysicalHit { weapon_base_damage: 17.0, toward_source: Some(Vec3::Z) }),
            ..event
        };
        assert_eq!(target_block(&world, &arrow, actor), None, "a shot's impact direction overrides the shooter's current position");
    }

    /// Oblivion's armor rating and Resist Normal Weapons, from the defender's side (UESP *The Complete Damage Formula*): the
    /// pieces worn add up at the wearer's Heavy or Light Armor and cap at 85, a piece covering two slots counts once, a
    /// Master Sneak attack ignores the armor, Resist Normal Weapons scales the hit unless the weapon ignores it, and a hit that
    /// is not an actor's (a trap's or a script's) is not reduced.
    #[test]
    fn worn_armor_and_resistance_stop_a_share_of_a_weapon_hit() {
        use byroredux_core::character::ArmorRatingModel;
        use byroredux_core::ecs::components::{EquipmentSlots, Inventory, ItemStack};
        use byroredux_plugin::esm::records::{common::CommonItemFields, AvifRecord, EsmIndex, ItemKind, ItemRecord};
        const HEAVY: u32 = 0x41;
        const SNEAK: u32 = 0x42;
        const RESIST: u32 = 0x43;
        const CUIRASS: u32 = 0x900;
        const GREAVES: u32 = 0x901;
        let armor = |form_id: u32, stored: u32| ItemRecord {
            form_id,
            common: CommonItemFields::default(),
            kind: ItemKind::Armor {
                biped_flags: 0,
                dt: 0.0,
                dr: 0,
                health: 300,
                armor_rating_x100: stored,
                equip_type: 0,
                armor_type: Some(1),
                female_model_path: String::new(),
                armatures: Vec::new(),
            },
        };
        // (pieces worn, Heavy Armor, resist, ignores resistance, sneak attack at Sneak, actor attacker) -> health left of 100
        let run = |worn: &[u32], heavy: f32, resist: f32, ignores: bool, sneak: Option<f32>, actor: bool| {
            let (mut world, aggressor, target) = damage_fixture(100.0, None, false);
            if actor {
                world.insert(aggressor, ActorVitals { health: 0x2D4 });
            }
            {
                let mut events = world.query_mut::<byroredux_scripting::HitEvent>().unwrap();
                let event = events.get_mut(target).unwrap();
                event.damage = 20.0;
                event.ignores_resistance = ignores;
                event.sneak_attack = sneak.is_some();
            }
            let mut index = EsmIndex::default();
            for (form, name) in [(HEAVY, "HeavyArmor"), (SNEAK, "Sneak"), (RESIST, "ResistNormalWeapons")] {
                index.actor_values.insert(form, AvifRecord { form_id: form, editor_id: format!("AV{name}"), ..Default::default() });
            }
            index.items.insert(CUIRASS, armor(CUIRASS, 1000));
            index.items.insert(GREAVES, armor(GREAVES, 550));
            world.insert_resource(byroredux_scripting::ActorValueNames::from_index(&index));
            world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
            world.insert_resource(ArmorRatingModel::OBLIVION);
            world.register::<EquipmentSlots>();
            world.register::<Inventory>();
            let mut inventory = Inventory::new();
            let mut slots = EquipmentSlots::new();
            for (row, form) in worn.iter().enumerate() {
                inventory.push(ItemStack::new(*form, 1));
                slots.occupants[2 + row] = Some(InventoryIndex(row as u32));
                if *form == CUIRASS {
                    slots.occupants[3] = Some(InventoryIndex(row as u32)); // upper and lower body: one piece
                }
            }
            world.insert(target, inventory);
            world.insert(target, slots);
            world.get_mut::<ActorValues>(target).unwrap().set_base(HEAVY, heavy);
            world.get_mut::<ActorValues>(target).unwrap().set_base(RESIST, resist);
            if let Some(skill) = sneak {
                world.insert(aggressor, ActorValues::from_pairs([(SNEAK, skill)]));
            }
            combat_damage_system(&world, 0.0);
            world.get::<ActorValues>(target).unwrap().current(0x2D4)
        };
        let near = |got: f32, want: f32| assert!((got - want).abs() < 1e-2, "{got} vs {want}");
        near(run(&[], 50.0, 0.0, false, None, true), 80.0); // no armor: the whole hit
        // The cuirass at Heavy Armor 50 is 6.75, so 6.75% stopped of 20: 100 - 18.65. It covers two slots and counts once.
        near(run(&[CUIRASS], 50.0, 0.0, false, None, true), 100.0 - 20.0 * 0.9325);
        // Cuirass 6.75 + greaves 5.5 * 0.675 = 3.7125: 10.4625% stopped.
        near(run(&[CUIRASS, GREAVES], 50.0, 0.0, false, None, true), 100.0 - 20.0 * (1.0 - 0.104625));
        near(run(&[CUIRASS], 50.0, 0.0, false, None, false), 80.0); // a hit that is not an actor's
        near(run(&[CUIRASS], 50.0, 0.0, false, Some(100.0), true), 80.0); // Master Sneak ignores armor
        near(run(&[CUIRASS], 50.0, 0.0, false, Some(60.0), true), 100.0 - 20.0 * 0.9325); // a lesser sneaker does not
        near(run(&[], 50.0, 100.0, false, None, true), 100.0); // a ghost takes nothing from a normal weapon
        near(run(&[], 50.0, 100.0, true, None, true), 80.0); // but a silver, daedric or enchanted one hurts it
        near(run(&[], 50.0, 25.0, false, None, true), 85.0); // Resist Normal Weapons 25%
        near(run(&[], 50.0, -50.0, false, None, true), 70.0); // #7195: 50% Weakness to Normal Weapons, 20 becomes 30
    }

    /// #7195 — which unweaponed blows Resist Normal Weapons stops (UESP *Oblivion:Resist Normal Weapons*): a creature's
    /// natural attack is unaffected, a fist is a normal weapon only below Journeyman Hand to Hand (50), and an armed
    /// attacker's blow is its weapon's.
    #[test]
    fn creature_attacks_and_journeyman_fists_are_outside_resist_normal_weapons() {
        use byroredux_core::character::ArmorRatingModel;
        use byroredux_core::ecs::components::CreatureActor;
        use byroredux_plugin::esm::records::{AvifRecord, EsmIndex};
        const RESIST: u32 = 0x43;
        const HAND_TO_HAND: u32 = 0x44;
        // (armed, creature, Hand to Hand) against a 50% resistance -> health left of 100 after a 20-point blow
        let run = |armed: bool, creature: bool, hand_to_hand: f32| {
            let (mut world, aggressor, target) = damage_fixture(100.0, armed.then_some(20.0), false);
            world.insert(aggressor, ActorVitals { health: 0x2D4 });
            world.register::<CreatureActor>();
            if creature {
                world.insert(aggressor, CreatureActor);
            }
            world.query_mut::<byroredux_scripting::HitEvent>().unwrap().get_mut(target).unwrap().damage = 20.0;
            let mut index = EsmIndex::default();
            for (form, name) in [(RESIST, "ResistNormalWeapons"), (HAND_TO_HAND, "HandToHand")] {
                index.actor_values.insert(form, AvifRecord { form_id: form, editor_id: format!("AV{name}"), ..Default::default() });
            }
            world.insert_resource(byroredux_scripting::ActorValueNames::from_index(&index));
            world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
            world.insert_resource(ArmorRatingModel::OBLIVION);
            world.get_mut::<ActorValues>(target).unwrap().set_base(RESIST, 50.0);
            world.insert(aggressor, ActorValues::from_pairs([(HAND_TO_HAND, hand_to_hand)]));
            combat_damage_system(&world, 0.0);
            world.get::<ActorValues>(target).unwrap().current(0x2D4)
        };
        let near = |got: f32, want: f32| assert!((got - want).abs() < 1e-2, "{got} vs {want}");
        near(run(false, true, 0.0), 80.0); // a creature's natural attack: unaffected
        near(run(false, false, 49.0), 90.0); // an Apprentice's fist is a normal weapon
        near(run(false, false, 50.0), 80.0); // a Journeyman's is not
        near(run(true, false, 100.0), 90.0); // an armed blow is its (normal) weapon's, whatever the fists could do
    }

    /// A player strike on a bystander NPC in an Oblivion-ruled world with one
    /// onlooker in sight: `(world, player, victim)`.
    fn crime_strike_fixture(health: f32, weapon_damage: f32) -> (World, EntityId, EntityId) {
        use byroredux_core::ecs::components::{FactionRanks, GlobalTransform};
        use byroredux_core::math::Vec3;
        use byroredux_plugin::esm::records::{ActorAiData, Aggression, Confidence};
        let (mut world, player, victim) = damage_fixture(health, Some(weapon_damage), false);
        world.register::<GlobalTransform>();
        world.register::<FactionRanks>();
        world.register::<crate::systems::faction_hostility::CombatDisposition>();
        world.register::<crate::crime::AssaultedByPlayer>();
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        world.insert_resource(byroredux_core::character::CrimeModel::OBLIVION);
        world.insert_resource(byroredux_scripting::obscript_ledger::ObScriptLedger::default());
        world.insert_resource(crate::notifications::PlayerNotifications::default());
        world.insert_resource(crate::detection::DetectionConfig { max_distance: 1000.0, exterior_mult: 1.0 });
        world.insert(player, GlobalTransform::new(Vec3::ZERO, Default::default(), 1.0));
        world.insert(player, FactionRanks::from_pairs([(0xAAA, 1)]));
        world.insert(victim, GlobalTransform::new(Vec3::new(0.0, 0.0, 100.0), Default::default(), 1.0));
        world.insert(victim, FactionRanks::from_pairs([(0xAAA, 0), (0xBBB, 0)]));
        let calm = ActorAiData {
            aggression: Aggression::Unaggressive,
            confidence: Confidence::Average,
            responsibility: None,
            attack_radius: None,
        };
        world.insert(victim, crate::systems::faction_hostility::CombatDisposition(calm));
        let witness = world.spawn();
        world.insert(witness, GlobalTransform::new(Vec3::new(0.0, 0.0, 300.0), Default::default(), 1.0));
        world.insert(witness, crate::systems::faction_hostility::CombatDisposition(calm));
        (world, player, victim)
    }

    fn strike_again(world: &World, player: EntityId, victim: EntityId, damage: f32) {
        world.query_mut::<byroredux_scripting::HitEvent>().unwrap().insert(
            victim,
            byroredux_scripting::HitEvent {
                aggressor: player,
                source: player,
                projectile: 0,
                damage,
                power_attack: false,
                sneak_attack: false,
                bash_attack: false,
                blocked: false,
                arrow: false,
                physical: None,
                ignores_resistance: false,
            },
        );
        combat_damage_system(world, 0.0);
    }

    /// Oblivion assault (CS *Crime Overview*): striking a non-hostile NPC adds
    /// `iCrimeGoldAttack` once, flags the victim's factions the player belongs
    /// to, and a later blow while the victim is still calm is not charged again.
    #[test]
    fn striking_a_bystander_is_an_assault_charged_once() {
        use byroredux_scripting::obscript_ledger::{FactionFlag, ObScriptLedger};
        let (world, player, victim) = crime_strike_fixture(100.0, 10.0);
        combat_damage_system(&world, 0.0);
        {
            let ledger = world.resource::<ObScriptLedger>();
            assert_eq!(ledger.crime_gold, 40);
            assert_eq!(ledger.infamy, 0.0);
            assert!(ledger.flag(FactionFlag::Attack, 0xAAA), "the player belongs to 0xAAA");
            assert!(!ledger.flag(FactionFlag::Attack, 0xBBB), "but not to 0xBBB");
        }
        strike_again(&world, player, victim, 10.0);
        assert_eq!(world.resource::<ObScriptLedger>().crime_gold, 40, "the same victim is charged once");
    }

    /// A kill in one blow is only a murder (UESP *Oblivion:Crime*): 1000 gold,
    /// one infamy, and the Murder flag on every faction of the victim.
    #[test]
    fn killing_a_bystander_in_one_blow_is_a_murder_only() {
        use byroredux_scripting::obscript_ledger::{FactionFlag, ObScriptLedger};
        let (world, _player, _victim) = crime_strike_fixture(5.0, 10.0);
        combat_damage_system(&world, 0.0);
        let ledger = world.resource::<ObScriptLedger>();
        assert_eq!(ledger.crime_gold, 1000, "no assault fine on top");
        assert_eq!(ledger.infamy, 1.0);
        assert!(ledger.flag(FactionFlag::Murder, 0xAAA) && ledger.flag(FactionFlag::Murder, 0xBBB));
    }

    /// An unseen murder still flags the factions but costs no bounty.
    #[test]
    fn an_unwitnessed_murder_flags_the_faction_but_costs_nothing() {
        use byroredux_scripting::obscript_ledger::{FactionFlag, ObScriptLedger};
        let (mut world, _player, victim) = crime_strike_fixture(5.0, 10.0);
        world.insert(victim, byroredux_core::ecs::components::GlobalTransform::new(
            byroredux_core::math::Vec3::new(0.0, 0.0, 100.0), Default::default(), 1.0));
        // The onlooker is the only other NPC: move it out of detection range.
        let far = byroredux_core::math::Vec3::new(0.0, 0.0, 9000.0);
        let onlooker = world
            .query::<crate::systems::faction_hostility::CombatDisposition>()
            .unwrap()
            .iter()
            .map(|(entity, _)| entity)
            .find(|entity| *entity != victim)
            .unwrap();
        world.insert(onlooker, byroredux_core::ecs::components::GlobalTransform::new(far, Default::default(), 1.0));
        combat_damage_system(&world, 0.0);
        let ledger = world.resource::<ObScriptLedger>();
        assert_eq!(ledger.crime_gold, 0);
        assert!(ledger.flag(FactionFlag::Murder, 0xAAA));
    }

    /// Self-defence is not a crime: a victim already fighting the player, a
    /// creature, and a strike by anyone but the player cost nothing.
    #[test]
    fn self_defence_creatures_and_npc_strikes_are_not_crimes() {
        use byroredux_scripting::obscript_ledger::ObScriptLedger;
        let (mut world, player, victim) = crime_strike_fixture(100.0, 10.0);
        world.insert(victim, byroredux_scripting::AiCombatState { target: player, attack_cooldown_remaining: 0.0 });
        combat_damage_system(&world, 0.0);
        assert_eq!(world.resource::<ObScriptLedger>().crime_gold, 0, "the victim was already fighting");

        let (mut world, _player, victim) = crime_strike_fixture(100.0, 10.0);
        world.register::<byroredux_core::ecs::components::CreatureActor>();
        world.insert(victim, byroredux_core::ecs::components::CreatureActor);
        combat_damage_system(&world, 0.0);
        assert_eq!(world.resource::<ObScriptLedger>().crime_gold, 0, "a creature");

        let (mut world, _player, victim) = crime_strike_fixture(100.0, 10.0);
        let guard = world.spawn();
        world.insert(victim, byroredux_scripting::HitEvent {
            aggressor: guard, source: guard, projectile: 0, damage: 10.0,
            power_attack: false, sneak_attack: false, bash_attack: false, blocked: false,
            arrow: false,
            physical: None,
            ignores_resistance: false,
        });
        combat_damage_system(&world, 0.0);
        assert_eq!(world.resource::<ObScriptLedger>().crime_gold, 0, "an NPC's strike");
    }

    /// #7678 — the player strikes a bystander. The first blow is judged a crime *before* the victim is
    /// fighting back (`provocation_system` runs after the damage pass), so it is charged as assault; the
    /// victim then turns on the player. #7803 — the fight is the player's, so the blow that kills it is still
    /// a murder (self-defence is legal only against an *unprovoked* assault), with the Murder faction flag.
    /// A victim that never answers keeps the same outcome: assault, then murder.
    #[test]
    fn a_struck_bystander_fights_back_after_the_first_blow_is_charged() {
        use crate::systems::faction_hostility::provocation_system;
        use byroredux_core::character::CrimeModel;
        use byroredux_scripting::obscript_ledger::{FactionFlag, ObScriptLedger};
        let model = CrimeModel::OBLIVION;
        let gold = |world: &World| world.resource::<ObScriptLedger>().crime_gold;

        // Health 25, blows of 10: the third one kills.
        let (world, player, victim) = crime_strike_fixture(25.0, 10.0);
        combat_damage_system(&world, 0.0);
        assert_eq!(gold(&world), model.attack_gold, "the first blow is an assault, judged before the victim reacts");
        assert!(world.get::<byroredux_scripting::AiCombatState>(victim).is_none(), "the damage pass arms nothing itself");
        provocation_system(&world, 0.0);
        assert_eq!(
            world.get::<byroredux_scripting::AiCombatState>(victim).map(|state| state.target),
            Some(player),
            "the struck bystander turns on the player"
        );
        combat_damage_system(&world, 0.0);
        assert!(!world.has::<Dead>(victim));
        assert_eq!(gold(&world), model.attack_gold, "a later blow in the fight is not charged again");
        combat_damage_system(&world, 0.0);
        assert!(world.has::<Dead>(victim), "the third blow kills");
        assert_eq!(gold(&world), model.attack_gold + model.murder_gold, "a kill in the player's fight is murder");
        assert!(world.resource::<ObScriptLedger>().flag(FactionFlag::Murder, 0xBBB));

        // The contrast: with no answer from the victim the same blows are an assault and a murder.
        let (world, _player, victim) = crime_strike_fixture(15.0, 10.0);
        combat_damage_system(&world, 0.0);
        combat_damage_system(&world, 0.0);
        assert!(world.has::<Dead>(victim));
        assert_eq!(gold(&world), model.attack_gold + model.murder_gold);
    }

    /// #7803 — the assault's mark lasts as long as the fight it started. Once the victim is out of it (lost
    /// contact, a stopped combat), a fight the NPC starts itself is self-defence: killing it is no murder.
    #[test]
    fn a_kill_in_a_fight_the_npc_started_after_the_assault_ended_is_self_defence() {
        use crate::systems::faction_hostility::provocation_system;
        use byroredux_core::character::CrimeModel;
        use byroredux_scripting::obscript_ledger::ObScriptLedger;
        use byroredux_scripting::AiCombatState;
        let model = CrimeModel::OBLIVION;
        let gold = |world: &World| world.resource::<ObScriptLedger>().crime_gold;

        let (world, player, victim) = crime_strike_fixture(15.0, 10.0);
        combat_damage_system(&world, 0.0);
        provocation_system(&world, 0.0);
        assert!(world.has::<crate::crime::AssaultedByPlayer>(victim), "the fight is under way");
        world.query_mut::<AiCombatState>().unwrap().remove(victim);
        world.query_mut::<byroredux_scripting::HitEvent>().unwrap().remove(victim);
        provocation_system(&world, 0.0);
        assert!(!world.has::<crate::crime::AssaultedByPlayer>(victim), "the fight ended, and its mark with it");

        // The NPC starts a fight of its own, and the player kills it.
        world.query_mut::<AiCombatState>().unwrap().insert(
            victim,
            AiCombatState { target: player, attack_cooldown_remaining: 0.0 },
        );
        strike_again(&world, player, victim, 10.0);
        combat_damage_system(&world, 0.0);
        assert!(world.has::<Dead>(victim));
        assert_eq!(gold(&world), model.attack_gold, "self-defence against an unprovoked fight is no crime");
    }

    /// #7803 — a game with no bounty model still marks the fight the player started, so its kill reaches
    /// `report_strike` as a murder (recorded in the witnesses' crime knowledge).
    #[test]
    fn the_players_fight_is_marked_without_a_bounty_model() {
        use crate::systems::faction_hostility::provocation_system;
        let (mut world, player, victim) = crime_strike_fixture(25.0, 10.0);
        world.remove_resource::<byroredux_core::character::CrimeModel>();
        combat_damage_system(&world, 0.0);
        provocation_system(&world, 0.0);
        assert!(crate::crime::player_started_fight(&world, player, victim));
        combat_damage_system(&world, 0.0);
        assert!(crate::crime::player_started_fight(&world, player, victim), "a blow that does not kill keeps the fight");
    }

    /// M47.2 — a strike carries the damage the aggressor's perks compose:
    /// vanilla FalloutNV `BloodyMess` (hook 0, ×1.05) at rank 1 turns an
    /// 18-damage weapon into 18.9, and an actor without the perk is
    /// unchanged.
    #[test]
    fn attack_damage_against_composes_the_aggressors_perk_entry_points() {
        use byroredux_core::character::Perks;
        use byroredux_plugin::esm::reader::GameKind;
        use byroredux_plugin::esm::records::{
            EsmIndex, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord,
        };

        const BLOODY_MESS: u32 = 0x94EBA;
        let mut index = EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        index.perks.insert(
            BLOODY_MESS,
            PerkRecord {
                form_id: BLOODY_MESS,
                entries: vec![PerkEntry {
                    rank: 0,
                    priority: 0,
                    body: PerkEntryBody::EntryPoint {
                        entry_point_index: 0,
                        function: 3,
                        tab_count: 3,
                        param_type: 1,
                        function_data: PerkFunctionData::Float(1.05),
                        formatter: Vec::new(),
                        extra_flags: Vec::new(),
                        details: Default::default(),
                    },
                    condition_tabs: Vec::new(),
                }],
                ..Default::default()
            },
        );
        let (mut world, aggressor, target) = damage_fixture(50.0, Some(18.0), false);
        world.register::<Perks>();
        byroredux_scripting::perk_entry_points::install_perk_entry_points(&mut world, &index);

        // No perk yet: the authored weapon damage.
        assert_eq!(attack_damage_against(&world, aggressor, target), 18.0);
        let mut perks = Perks::default();
        perks.set_rank(BLOODY_MESS, 1);
        world.insert(aggressor, perks);
        let composed = attack_damage_against(&world, aggressor, target);
        assert!((composed - 18.9).abs() < 1e-4, "{composed}");
        // The unperked target hits for the baseline.
        assert_eq!(attack_damage_against(&world, target, aggressor), UNARMED_DAMAGE);
    }

    /// PERK-HOOK-006 — a kill by a holder of an *Add Leveled List On Death* perk puts the entry's list in the victim's
    /// inventory, and a victim of an unperked killer gets nothing.
    #[test]
    fn a_kill_adds_the_death_perks_leveled_list_to_the_victims_inventory() {
        use byroredux_core::character::Perks;
        use byroredux_core::ecs::components::Inventory;
        use byroredux_plugin::esm::reader::GameKind;
        use byroredux_plugin::esm::records::{EsmIndex, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord};
        const PERK: u32 = 0x0004_0001;
        const LOOT: u32 = 0x0004_0002;
        let (mut world, killer, victim) = damage_fixture(50.0, Some(20.0), false);
        world.register::<Perks>();
        world.register::<Inventory>();
        let mut index = EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        index.perks.insert(
            PERK,
            PerkRecord {
                form_id: PERK,
                entries: vec![PerkEntry {
                    rank: 0,
                    priority: 0,
                    body: PerkEntryBody::EntryPoint {
                        entry_point_index: byroredux_scripting::perk_entry_points::fnv::ADD_LEVELED_LIST_ON_DEATH,
                        function: 8,
                        tab_count: 2,
                        param_type: 3,
                        function_data: PerkFunctionData::FormId(LOOT),
                        formatter: Vec::new(),
                        extra_flags: Vec::new(),
                        details: Default::default(),
                    },
                    condition_tabs: Vec::new(),
                }],
                ..Default::default()
            },
        );
        byroredux_scripting::perk_entry_points::install_perk_entry_points(&mut world, &index);
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
        world.insert(victim, Inventory::new());

        add_death_leveled_lists(&world, killer, victim);
        assert!(world.get::<Inventory>(victim).unwrap().items.is_empty(), "the killer holds no such perk");

        let mut perks = Perks::default();
        perks.set_rank(PERK, 1);
        world.insert(killer, perks);
        add_death_leveled_lists(&world, killer, victim);
        let held: Vec<u32> = world.get::<Inventory>(victim).unwrap().items.iter().map(|stack| stack.base_form_id).collect();
        assert_eq!(held, vec![LOOT], "the list (here a plain item form) is in the victim's inventory");
    }

    /// #7809 — a death adds the actor's death item once; a corpse the save-load sweep rebuilds, or a parked one
    /// `restore` brings back, never gets another.
    #[test]
    fn a_death_adds_the_death_item_once() {
        use byroredux_core::ecs::components::Inventory;
        const MEAT: u32 = 0x0010_0002;
        let mut world = World::new();
        world.register::<Inventory>();
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(Arc::new(Default::default())));
        let (killed, rebuilt) = (world.spawn(), world.spawn());
        for actor in [killed, rebuilt] {
            world.insert(actor, PendingDeathItem(MEAT));
            world.insert(actor, Dead);
        }
        let held = |world: &World, actor| {
            world.get::<Inventory>(actor).map_or_else(Vec::new, |inventory| {
                inventory.items.iter().map(|stack| (stack.base_form_id, stack.count)).collect()
            })
        };

        reconcile_new_death(&world, killed);
        reconcile_new_death(&world, killed);
        assert_eq!(held(&world, killed), vec![(MEAT, 1)]);

        reconcile_dead_actor(&world, rebuilt);
        reconcile_new_death(&world, rebuilt);
        assert_eq!(held(&world, rebuilt), vec![]);
    }

    /// M47.2 — New Vegas Damage Threshold: the target's armor DT absorbs a
    /// hit, a `Modify Damage Threshold (defender)` perk (vanilla `Toughness`,
    /// hook 56, Add 3) raises it, and `fMinDamMultiplier` floors what DT can
    /// negate.
    #[test]
    fn damage_threshold_absorbs_hits_down_to_the_floor() {
        use byroredux_core::character::Perks;
        use byroredux_core::ecs::components::{EquipmentSlots, Inventory, ItemStack};
        use byroredux_plugin::esm::reader::GameKind;
        use byroredux_plugin::esm::records::{
            EsmIndex, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord,
        };
        const LEGATE_ARMOR: u32 = 0x0010_0001;
        const TOUGHNESS: u32 = 0x0003_1DB9;
        let (mut world, aggressor, target) = damage_fixture(50.0, Some(20.0), false);
        world.register::<Perks>();
        world.register::<Inventory>();
        world.register::<EquipmentSlots>();
        world.insert_resource(DamageThresholdRules {
            actor_value: 0x5FA,
            min_damage_mult: 0.2,
            armor_dt: HashMap::from([(LEGATE_ARMOR, 15.0)]),
        });
        assert_eq!(apply_damage_threshold(&world, aggressor, target, 20.0), 20.0, "no armor");

        let mut inventory = Inventory::new();
        inventory.push(ItemStack::new(LEGATE_ARMOR, 1));
        world.insert(target, inventory);
        let mut slots = EquipmentSlots::new();
        slots.equip(0x4, InventoryIndex(0));
        world.insert(target, slots);
        assert_eq!(apply_damage_threshold(&world, aggressor, target, 20.0), 5.0, "20 − DT 15");

        let mut index = EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: byroredux_core::character::CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        index.perks.insert(
            TOUGHNESS,
            PerkRecord {
                form_id: TOUGHNESS,
                entries: vec![PerkEntry {
                    rank: 0,
                    priority: 0,
                    body: PerkEntryBody::EntryPoint {
                        entry_point_index: 56,
                        function: 2,
                        tab_count: 3,
                        param_type: 1,
                        function_data: PerkFunctionData::Float(3.0),
                        formatter: Vec::new(),
                        extra_flags: Vec::new(),
                        details: Default::default(),
                    },
                    condition_tabs: Vec::new(),
                }],
                ..Default::default()
            },
        );
        byroredux_scripting::perk_entry_points::install_perk_entry_points(&mut world, &index);
        let mut perks = Perks::default();
        perks.set_rank(TOUGHNESS, 1);
        world.insert(target, perks);
        // DT 18 would leave 2; the floor keeps 20 × 0.2 = 4.
        assert_eq!(apply_damage_threshold(&world, aggressor, target, 20.0), 4.0);
        // Where the hit lands: the trace keeps the incoming 20 and applies 4.
        combat_damage_system(&world, 0.0);
        let last = world.resource::<CombatState>().last.clone().unwrap();
        assert_eq!((last.incoming, last.damage), (20.0, 4.0));
    }

    /// #6440 — Damage Threshold is a per-shot defence: a folded volley of
    /// three 10-damage shots at DT 15 (`fMinDamMultiplier` 0.2) is
    /// 3 × max(10 − 15, 10 × 0.2) = 6, where applying DT once to the summed 30
    /// would leave max(30 − 15, 6) = 15. A lone hit (no `HitShots`) is one shot.
    #[test]
    fn damage_threshold_applies_once_per_folded_shot() {
        use byroredux_core::ecs::components::{EquipmentSlots, Inventory, ItemStack};
        const LEGATE_ARMOR: u32 = 0x0010_0001;
        let build = |shots: Option<u32>| {
            let (mut world, _aggressor, target) = damage_fixture(500.0, Some(30.0), false);
            world.register::<Inventory>();
            world.register::<EquipmentSlots>();
            world.insert_resource(DamageThresholdRules {
                actor_value: 0x5FA,
                min_damage_mult: 0.2,
                armor_dt: HashMap::from([(LEGATE_ARMOR, 15.0)]),
            });
            let mut inventory = Inventory::new();
            inventory.push(ItemStack::new(LEGATE_ARMOR, 1));
            world.insert(target, inventory);
            let mut slots = EquipmentSlots::new();
            slots.equip(0x4, InventoryIndex(0));
            world.insert(target, slots);
            if let Some(shots) = shots {
                world.insert(target, byroredux_scripting::HitShots(shots));
            }
            combat_damage_system(&world, 0.0);
            let last = world.resource::<CombatState>().last.clone().unwrap();
            (last.incoming, last.damage)
        };
        let (incoming, damage) = build(Some(3));
        assert_eq!(incoming, 30.0, "the trace keeps the summed incoming damage");
        assert!((damage - 6.0).abs() < 1e-4, "3 shots of 10 at DT 15 land for 6, got {damage}");
        let (_, single) = build(None);
        assert!((single - 15.0).abs() < 1e-4, "one 30-damage shot at DT 15 lands for 15, got {single}");
    }

    /// VATS-LIMB-002 / -003 - a volley that carries its per-shot part strikes meets Damage Threshold at each shot's
    /// own (part-adjusted) damage: a 5-damage body shot and a 25-damage head shot (a x5 part) at DT 15 and
    /// `fMinDamMultiplier` 0.2 land for max(5 - 15, 1) + (25 - 15) = 11, where the equal-shot fold of the same 30
    /// total would land 2 x max(15 - 15, 3) = 6. A hit without `HitParts` keeps the equal-shot reading.
    #[test]
    fn damage_threshold_applies_to_each_shot_at_its_own_part_damage() {
        use byroredux_core::ecs::components::{EquipmentSlots, Inventory, ItemStack};
        use byroredux_scripting::{HitParts, HitShots, PartStrike};
        const LEGATE_ARMOR: u32 = 0x0010_0001;
        let strike = |body_location, damage| PartStrike { body_location: Some(body_location), limb_actor_value: 255, damage };
        let build = |parts: Option<Vec<PartStrike>>| {
            let (mut world, _aggressor, target) = damage_fixture(500.0, Some(30.0), false);
            world.register::<Inventory>();
            world.register::<EquipmentSlots>();
            world.register::<HitParts>();
            world.insert_resource(DamageThresholdRules {
                actor_value: 0x5FA,
                min_damage_mult: 0.2,
                armor_dt: HashMap::from([(LEGATE_ARMOR, 15.0)]),
            });
            let mut inventory = Inventory::new();
            inventory.push(ItemStack::new(LEGATE_ARMOR, 1));
            world.insert(target, inventory);
            let mut slots = EquipmentSlots::new();
            slots.equip(0x4, InventoryIndex(0));
            world.insert(target, slots);
            world.insert(target, HitShots(2));
            if let Some(parts) = parts {
                world.insert(target, HitParts(parts));
            }
            combat_damage_system(&world, 0.0);
            world.resource::<CombatState>().last.clone().unwrap().damage
        };
        let per_part = build(Some(vec![strike(0, 5.0), strike(1, 25.0)]));
        assert!((per_part - 11.0).abs() < 1e-4, "5 -> 1 (floor) and 25 -> 10, got {per_part}");
        let equal_fold = build(None);
        assert!((equal_fold - 6.0).abs() < 1e-4, "the same 30 folded as two equal 15s lands 6, got {equal_fold}");
    }

    /// VATS-LIMB-008 — a lethal volley records the first strike that reaches the target's health.
    #[test]
    fn a_killing_volley_records_the_first_lethal_strike() {
        use byroredux_core::character::DismemberRecord;
        use byroredux_scripting::{HitParts, PartStrike};
        let strike = |location, damage| PartStrike { body_location: Some(location), limb_actor_value: 255, damage };
        let run = |health: f32, parts: Option<Vec<PartStrike>>| {
            let (mut world, _aggressor, target) = damage_fixture(health, Some(30.0), false);
            world.register::<DismemberRecord>();
            world.register::<HitParts>();
            world.insert_resource(PendingDeathReconciliations::default());
            world.register::<byroredux_scripting::story_manager::StoryEvent>();
            if let Some(parts) = parts {
                world.insert(target, HitParts(parts));
            }
            combat_damage_system(&world, 0.0);
            let killed = world.has::<Dead>(target);
            let record = world.get::<DismemberRecord>(target).map(|record| *record);
            (killed, record)
        };
        let two = || Some(vec![strike(0, 10.0), strike(1, 20.0)]);
        // 30 damage against 25 health: dead, and the head (the last shot) struck the killing blow.
        let (killed, record) = run(25.0, two());
        assert!(killed);
        assert_eq!(record.and_then(|r| r.killing_blow), Some(1));
        assert_eq!(record.map(|r| r.gone), Some(0), "nothing is recorded gone");
        let (killed, record) = run(8.0, two());
        assert!(killed);
        assert_eq!(record.and_then(|r| r.killing_blow), Some(0));
        // 30 damage against 500 health: alive, no record.
        let (killed, record) = run(500.0, two());
        assert!(!killed && record.is_none());
        // A kill by a hit that names no part leaves no location to report.
        let (killed, record) = run(25.0, None);
        assert!(killed && record.is_none());
    }

    /// M47.2 — a script `Kill` takes a plain actor through the death path
    /// (Dead, the KILL story event, the queued teardown) and puts an
    /// essential one into bleedout without touching Health.
    #[test]
    fn a_scripted_kill_takes_the_death_path_or_bleeds_out() {
        let (mut world, killer, target) = damage_fixture(50.0, None, false);
        world.insert_resource(PendingDeathReconciliations::default());
        world.register::<byroredux_scripting::story_manager::StoryEvent>();
        let essential = world.spawn();
        world.insert(essential, ActorValues::from_pairs([(0x2D4, 50.0)]));
        world.insert(essential, ActorVitals { health: 0x2D4 });
        world.insert(
            essential,
            byroredux_scripting::ActorProtection {
                essential: true,
                ..Default::default()
            },
        );
        world
            .resource_mut::<byroredux_scripting::story_manager::PendingScriptKills>()
            .0
            .extend([(target, Some(killer), false), (essential, None, false)]);

        scripted_kill_system(&world, 0.0);
        assert!(world.get::<Dead>(target).is_some());
        assert_eq!(world.resource::<PendingDeathReconciliations>().queued(), &[target]);
        assert!(world.get::<Dead>(essential).is_none());
        assert!(byroredux_scripting::is_bleeding_out(&world, essential));
        assert_eq!(world.get::<ActorValues>(essential).unwrap().current(0x2D4), 50.0);
        assert!(world
            .resource::<byroredux_scripting::story_manager::PendingScriptKills>()
            .0
            .is_empty());
    }

    /// M47.2 — `KillSilent` is the same death "without a kill event" (CK
    /// *KillSilent - Actor*): Dead and the queued teardown, the victim's own
    /// `OnDeath`, but no KILL story event.
    #[test]
    fn a_silent_scripted_kill_raises_no_kill_story_event() {
        let (mut world, killer, target) = damage_fixture(50.0, None, false);
        world.insert_resource(PendingDeathReconciliations::default());
        world.register::<byroredux_scripting::story_manager::StoryEvent>();
        world.register::<byroredux_scripting::OnDeathEvent>();
        world
            .resource_mut::<byroredux_scripting::story_manager::PendingScriptKills>()
            .0
            .push((target, Some(killer), true));
        scripted_kill_system(&world, 0.0);
        assert!(world.get::<Dead>(target).is_some());
        assert_eq!(world.resource::<PendingDeathReconciliations>().queued(), &[target]);
        assert!(world.get::<byroredux_scripting::story_manager::StoryEvent>(target).is_none());
        assert!(world.get::<byroredux_scripting::OnDeathEvent>(target).is_some());
    }

    /// M47.2 — a lethal hit on an essential actor leaves it in bleedout, not
    /// dead: no `Dead`, no KILL, no kill counted.
    #[test]
    fn a_lethal_hit_on_an_essential_actor_starts_bleedout() {
        let (mut world, _aggressor, target) = damage_fixture(10.0, Some(25.0), false);
        world.insert(
            target,
            byroredux_scripting::ActorProtection {
                essential: true,
                ..Default::default()
            },
        );
        combat_damage_system(&world, 0.0);
        assert!(world.get::<Dead>(target).is_none());
        assert!(byroredux_scripting::is_bleeding_out(&world, target));
        let state = world.resource::<CombatState>();
        let last = state.last.clone().unwrap();
        assert!(!last.killed);
        assert!(last.outcome.ends_with("; bleedout"), "{}", last.outcome);
        assert_eq!(state.kills, 0);
    }

    /// #7203 — the five player rule-row installers (spell cast, bow, armor rating, fall, block) follow the profile's
    /// row, not the game: an Oblivion profile under a Skyrim index installs Oblivion's rows, a Skyrim profile under an
    /// Oblivion index installs Skyrim's bow and clears the four rows Skyrim does not have, and a Fallout profile under
    /// an Oblivion index clears every one a previous load left behind.
    #[test]
    fn the_player_rule_row_installers_follow_the_profile_not_the_game() {
        use byroredux_core::character::{
            ArmorRatingModel, BlockModel, BowModel, CharacterRulesProfile, FallModel, SpellCastModel,
        };
        use byroredux_plugin::esm::reader::GameKind;
        use byroredux_plugin::esm::records::EsmIndex;
        let install_all = |world: &mut World, game: GameKind, profile: CharacterRulesProfile| {
            let index = EsmIndex { game, character_rules: profile, ..Default::default() };
            crate::player_cast::install_spell_cast_model(world, &index);
            crate::bow::install_bow_model(world, &index);
            install_armor_rating_model(world, &index);
            install_fall_model(world, &index);
            install_block_model(world, &index);
        };
        let mut world = World::new();
        install_all(&mut world, GameKind::Skyrim, CharacterRulesProfile::OBLIVION);
        assert_eq!(*world.resource::<SpellCastModel>(), SpellCastModel::OBLIVION);
        assert_eq!(*world.resource::<BowModel>(), BowModel::OBLIVION);
        assert_eq!(*world.resource::<ArmorRatingModel>(), ArmorRatingModel::OBLIVION);
        assert_eq!(*world.resource::<FallModel>(), FallModel::OBLIVION);
        assert_eq!(*world.resource::<BlockModel>(), BlockModel::OBLIVION);

        install_all(&mut world, GameKind::Oblivion, CharacterRulesProfile::SKYRIM);
        assert_eq!(*world.resource::<BowModel>(), BowModel::SKYRIM, "Skyrim's bow, under an Oblivion index");
        assert!(world.try_resource::<SpellCastModel>().is_none());
        assert!(world.try_resource::<ArmorRatingModel>().is_none());
        assert!(world.try_resource::<FallModel>().is_none());
        assert_eq!(*world.resource::<BlockModel>(), BlockModel::SKYRIM);

        install_all(&mut world, GameKind::Skyrim, CharacterRulesProfile::OBLIVION);
        install_all(&mut world, GameKind::Oblivion, CharacterRulesProfile::FALLOUT_NEW_VEGAS);
        assert!(world.try_resource::<SpellCastModel>().is_none());
        assert!(world.try_resource::<BowModel>().is_none());
        assert!(world.try_resource::<ArmorRatingModel>().is_none());
        assert!(world.try_resource::<FallModel>().is_none());
        assert!(world.try_resource::<BlockModel>().is_none());
    }

    /// #6760 -- `install_experience_rules` follows the profile's kill-experience
    /// row, not the game: FO3/FNV profiles install the bands (here under a Skyrim
    /// game), and a profile without kill experience removes a prior install (here
    /// under an FNV game).
    #[test]
    fn experience_rules_follow_the_profile_not_the_game() {
        use byroredux_core::character::CharacterRulesProfile;
        use byroredux_plugin::esm::reader::GameKind;
        use byroredux_plugin::esm::records::{EsmIndex, GameSetting, SettingValue};
        let mut fnv_profile = EsmIndex {
            game: GameKind::Skyrim,
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        let mut form_id = 0x10;
        let mut author = |index: &mut EsmIndex, name: String, value: f32| {
            index.game_settings.insert(
                form_id,
                GameSetting { form_id, editor_id: name, value: SettingValue::Float(value) },
            );
            form_id += 1;
        };
        for band in ["VeryEasy", "Easy", "Average", "Hard", "VeryHard"] {
            author(&mut fnv_profile, format!("iXPLevelKillNPC{band}"), 5.0);
            author(&mut fnv_profile, format!("iXPLevelKillCreature{band}"), 5.0);
            author(&mut fnv_profile, format!("iXPRewardKillOpponent{band}"), 7.0);
        }
        author(&mut fnv_profile, "iXPDeathRewardHealthThreshold".into(), 40.0);

        let mut world = World::new();
        assert!(install_experience_rules(&mut world, &fnv_profile));
        assert!(world.try_resource::<ExperienceRules>().is_some());

        let mut skyrim_profile = EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: CharacterRulesProfile::SKYRIM,
            ..Default::default()
        };
        skyrim_profile.game_settings = fnv_profile.game_settings.clone();
        assert!(!install_experience_rules(&mut world, &skyrim_profile));
        assert!(world.try_resource::<ExperienceRules>().is_none(), "the prior install is removed");
    }

    /// M47.2 — Fallout kill experience: a kill the player made (≥ the health
    /// share) pays the victim's difficulty band, and a level's worth rolls over.
    #[test]
    fn a_player_kill_pays_its_band_and_rolls_levels() {
        use byroredux_core::character::{CharacterLevel, LevelingModel};
        let rules = ExperienceRules {
            npc_bands: vec![(0.0, 0.0), (1.0, 10.0), (7.0, 20.0), (10.0, 30.0), (13.0, 50.0)],
            creature_bands: vec![(1.0, 1.0), (3.0, 5.0), (6.0, 10.0), (9.0, 25.0), (12.0, 50.0)],
            health_share: 0.4,
            creature_bases: std::collections::HashSet::from([0xC0]),
        };
        let kill = |victim_level: u16, damage: f32, player_xp: u32| {
            let (mut world, aggressor, target) = damage_fixture(50.0, Some(damage), false);
            world.register::<CharacterLevel>();
            world.insert_resource(crate::systems::PlayerEntity(Some(aggressor)));
            world.insert_resource(rules.clone());
            world.insert_resource(PlayerDamageDealt::default());
            world.insert_resource(CharacterRuleset::new(LevelingModel::FNV));
            world.insert(aggressor, CharacterLevel { level: 1, xp: player_xp });
            world.insert(target, CharacterLevel { level: victim_level, xp: 0 });
            combat_damage_system(&world, 0.0);
            let level = *world.get::<CharacterLevel>(aggressor).unwrap();
            (level.level, level.xp)
        };
        assert_eq!(kill(8, 60.0, 0), (1, 30), "level 8 is the Hard band");
        assert_eq!(kill(20, 60.0, 0), (1, 50), "above the last band pays Very Hard");
        assert_eq!(kill(8, 10.0, 0), (1, 0), "no kill, no experience");
        let to_next = LevelingModel::FNV.xp_to_next(1) as u32;
        assert_eq!(kill(8, 60.0, to_next - 10), (2, 20), "rolls over into level 2");
    }

    #[test]
    fn experience_roll_stops_at_the_fallout_new_vegas_level_cap() {
        use byroredux_core::character::{CharacterLevel, LevelingModel};

        let advance = |level| {
            let mut world = World::new();
            world.register::<CharacterLevel>();
            world.insert_resource(CharacterRuleset::new(LevelingModel::FNV));
            let player = world.spawn();
            world.insert(player, CharacterLevel { level, xp: 0 });
            grant_experience(&world, player, 10_000);
            *world
                .get::<CharacterLevel>(player)
                .expect("level remains present")
        };

        assert_eq!(
            advance(29),
            CharacterLevel {
                level: 30,
                xp: 5_600,
            },
            "level 29 crosses once and stops at the cap, retaining unused XP"
        );
        assert_eq!(
            advance(30),
            CharacterLevel {
                level: 30,
                xp: 10_000,
            },
            "a capped character may accumulate XP but cannot advance beyond 30"
        );
    }

    /// The rules install only where the load order authors both the
    /// `AVDamageThreshold` actor value and `fMinDamMultiplier`.
    #[test]
    fn damage_threshold_rules_install_only_with_their_records() {
        use byroredux_plugin::esm::records::{AvifRecord, EsmIndex, GameSetting, SettingValue};
        let mut world = World::new();
        let mut index = EsmIndex::default();
        index.actor_values.insert(
            0x5FA,
            AvifRecord {
                form_id: 0x5FA,
                editor_id: "AVDamageThreshold".into(),
                ..Default::default()
            },
        );
        assert!(!install_damage_threshold_rules(&mut world, &index), "no GMST");
        index.game_settings.insert(
            0x10,
            GameSetting {
                form_id: 0x10,
                editor_id: "fMinDamMultiplier".into(),
                value: SettingValue::Float(0.2),
            },
        );
        assert!(install_damage_threshold_rules(&mut world, &index));
        assert_eq!(world.resource::<DamageThresholdRules>().actor_value, 0x5FA);
        assert!(!install_damage_threshold_rules(&mut world, &EsmIndex::default()));
        assert!(world.try_resource::<DamageThresholdRules>().is_none());
    }

    #[test]
    fn equipped_weapon_hit_applies_authored_damage() {
        let (world, _aggressor, target) = damage_fixture(50.0, Some(18.0), false);
        combat_damage_system(&world, 0.0);

        assert_eq!(
            world.get::<ActorValues>(target).unwrap().current(0x2D4),
            32.0
        );
        assert!(world.get::<Dead>(target).is_none());
        let state = world.resource::<CombatState>();
        assert_eq!(state.hits_landed, 1);
        assert_eq!(state.kills, 0);
    }

    #[test]
    fn vats_scales_damage_taken_by_the_player_only_while_active() {
        use crate::components::{VatsMode, VatsState};
        use byroredux_core::character::VatsModel;

        for (model, mode, player_is_target, expected) in [
            (VatsModel::FALLOUT3, VatsMode::TargetSelect, true, 98.0),
            (VatsModel::FALLOUT_NV, VatsMode::Playback, true, 85.0),
            (VatsModel::FALLOUT_NV, VatsMode::None, true, 80.0),
            (VatsModel::FALLOUT_NV, VatsMode::TargetSelect, false, 80.0),
        ] {
            let (mut world, attacker, target) = damage_fixture(100.0, Some(20.0), false);
            world.insert_resource(PlayerEntity(Some(if player_is_target { target } else { attacker })));
            world.insert_resource(VatsState { mode, ..Default::default() });
            world.insert_resource(model);
            combat_damage_system(&world, 0.0);
            assert_eq!(world.get::<ActorValues>(target).unwrap().current(0x2D4), expected);
        }
    }

    #[test]
    fn lethal_hit_marks_dead_and_persists_trace() {
        let (mut world, aggressor, target) = damage_fixture(10.0, Some(18.0), false);
        world.register::<byroredux_scripting::story_manager::StoryEvent>();
        combat_damage_system(&world, 0.0);

        assert!(world.get::<Dead>(target).is_some());
        // #5434 — the combat producer routes through the shared KILL
        // helper: R1 = victim, R2 = the aggressor.
        let kill = world
            .query::<byroredux_scripting::story_manager::StoryEvent>()
            .and_then(|events| events.get(target).copied())
            .expect("a lethal hit raises KILL on the victim");
        assert_eq!(kill.reference_1, target);
        assert_eq!(kill.reference_2, Some(aggressor));
        let state = world.resource::<CombatState>();
        assert_eq!(state.kills, 1);
        let last = state.last.as_ref().unwrap();
        assert_eq!(last.health_before, Some(10.0));
        assert_eq!(last.health_after, Some(-8.0));
        assert!(last.killed);
    }

    /// #7801 — an NPC's strike takes over the session-wide trace and leaves
    /// the player's own swing readable.
    #[test]
    fn an_npc_hit_does_not_overwrite_the_players_last_swing() {
        let (mut world, player, npc) = damage_fixture(50.0, Some(18.0), false);
        world.insert_resource(PlayerEntity(Some(player)));
        combat_damage_system(&world, 0.0);

        let mut answer = *world.get::<byroredux_scripting::HitEvent>(npc).unwrap();
        answer.aggressor = npc;
        answer.source = npc;
        world.remove::<byroredux_scripting::HitEvent>(npc);
        world.insert(player, ActorValues::from_pairs([(0x2D4, 10.0)]));
        world.insert(player, ActorVitals { health: 0x2D4 });
        world.insert(player, answer);
        combat_damage_system(&world, 0.0);

        let state = world.resource::<CombatState>();
        assert_eq!((state.hits_landed, state.kills), (2, 1));
        assert_eq!(state.last.as_ref().unwrap().target, Some(player));
        assert_eq!((state.player_hits, state.player_kills), (1, 0));
        assert_eq!(state.player_last.as_ref().unwrap().target, Some(npc));
    }

    #[test]
    fn unarmed_hit_uses_explicit_fallback_damage() {
        let (world, _aggressor, target) = damage_fixture(20.0, None, false);
        combat_damage_system(&world, 0.0);
        assert_eq!(
            world.get::<ActorValues>(target).unwrap().current(0x2D4),
            12.0
        );
    }

    /// Regression for #3092. `attack_damage` bypassed CHARAL entirely —
    /// Strength contributed nothing to melee damage on any game. Wire a
    /// minimal FO3/FNV-shaped ruleset (`MeleeDamage = STR × 0.5`) and confirm
    /// it lands as a bonus ON TOP of the flat weapon/unarmed baseline, per
    /// the capture document's "additive bonus" wording — not a replacement.
    #[test]
    fn attack_damage_adds_the_charal_melee_damage_bonus() {
        use byroredux_core::character::{
            CharacterRuleset, DerivedInput, DerivedStatFormula, LevelingModel,
        };

        const STRENGTH: u32 = 0x05;
        const MELEE_DAMAGE: u32 = 0x2D2;

        let mut world = World::new();
        world.register::<ActorValues>();
        world.register::<EquippedWeapon>();

        let mut rs = CharacterRuleset::new(LevelingModel::FNV);
        rs.push_derived(
            MELEE_DAMAGE,
            DerivedStatFormula::affine(DerivedInput::actor_value(STRENGTH), 0.5, 0.0),
        );
        world.insert_resource(rs);
        world.insert_resource(MeleeDamageConfig {
            melee_damage_avif: MELEE_DAMAGE,
        });

        let aggressor = world.spawn();
        world.insert(
            aggressor,
            EquippedWeapon {
                inventory_index: byroredux_core::ecs::components::InventoryIndex(0),
                base_form_id: 0x1CB64,
                damage: 18.0,
                reach: 0.0,
                speed: 0.0,
            },
        );
        world.insert(aggressor, ActorValues::from_pairs([(STRENGTH, 10.0)]));

        // 18.0 weapon damage + (10.0 STR × 0.5) = 23.0, not 18.0.
        assert_eq!(attack_damage(&world, aggressor), 23.0);
    }

    /// GAME-2 — GECK *Weapon Damage Formula*: `MeleeDamageActorValue` is a term of Melee Damage only.
    /// A gun (Gun Damage) and a hand-to-hand weapon (Unarmed Damage, which takes the Unarmed actor
    /// value instead) get no Strength bonus; a melee weapon still does. A VATS pistol volley used to
    /// add Strength x 0.5 to every shot.
    #[test]
    fn the_melee_damage_bonus_is_for_melee_weapons_only() {
        use byroredux_core::character::{DerivedInput, DerivedStatFormula, LevelingModel};
        use byroredux_plugin::esm::records::{common::CommonItemFields, EsmIndex, ItemKind, ItemRecord};
        const STRENGTH: u32 = 0x2C2;
        const MELEE_DAMAGE: u32 = 0x2CA;
        const PISTOL: u32 = 0xB1;
        const MACHETE: u32 = 0xB2;
        const KNUCKLES: u32 = 0xB3;
        let mut index = EsmIndex::default();
        for (form_id, anim_type) in [(PISTOL, 3u8), (MACHETE, 1), (KNUCKLES, 0)] {
            let mut kind = ItemKind::weapon_stub(18, 0);
            if let ItemKind::Weapon { anim_type: slot, .. } = &mut kind {
                *slot = anim_type;
            }
            index.items.insert(form_id, ItemRecord { form_id, common: CommonItemFields::default(), kind });
        }
        let mut world = World::new();
        world.register::<ActorValues>();
        world.register::<EquippedWeapon>();
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
        let mut rs = CharacterRuleset::new(LevelingModel::FNV);
        rs.push_derived(MELEE_DAMAGE, DerivedStatFormula::affine(DerivedInput::actor_value(STRENGTH), 0.5, 0.0));
        world.insert_resource(rs);
        world.insert_resource(MeleeDamageConfig { melee_damage_avif: MELEE_DAMAGE });
        let attack = |world: &mut World, weapon: u32| {
            let actor = world.spawn();
            world.insert(actor, ActorValues::from_pairs([(STRENGTH, 10.0)]));
            world.insert(
                actor,
                EquippedWeapon {
                    inventory_index: byroredux_core::ecs::components::InventoryIndex(0),
                    base_form_id: weapon,
                    damage: 18.0,
                    reach: 0.0,
                    speed: 0.0,
                },
            );
            attack_damage(world, actor)
        };
        assert_eq!(attack(&mut world, PISTOL), 18.0, "a gun: no Melee Damage term");
        assert_eq!(attack(&mut world, KNUCKLES), 18.0, "hand to hand takes the Unarmed actor value, not this one");
        assert_eq!(attack(&mut world, MACHETE), 23.0, "a melee weapon: 18 + 10 STR x 0.5");
    }

    /// Regression for #3762. A `CREA` actor with an authored
    /// `DATA.Damage` and no weapon must attack for that damage, not the
    /// flat `UNARMED_DAMAGE` baseline.
    ///
    /// #3390 gave creatures SPECIAL + Health, which made them melee
    /// participants; nothing read the one number defining their attack, so
    /// all 692 FNV / 186 FO3 weaponless damage-authoring creatures hit for
    /// 8 — a Deathclaw's authored 125 included, a 15.6x shortfall.
    #[test]
    fn creature_attack_damage_beats_the_unarmed_baseline() {
        let mut world = World::new();
        world.register::<ActorValues>();
        world.register::<EquippedWeapon>();
        world.register::<CreatureAttack>();

        let deathclaw = world.spawn();
        world.insert(deathclaw, CreatureAttack { damage: 125.0 });

        assert_eq!(attack_damage(&world, deathclaw), 125.0);
        assert_ne!(attack_damage(&world, deathclaw), UNARMED_DAMAGE);
    }

    /// An actor with no `CreatureAttack` keeps the pre-#3762 baseline
    /// exactly — the new arm fills a gap, it does not move the floor.
    #[test]
    fn actors_without_a_creature_attack_keep_the_unarmed_baseline() {
        let mut world = World::new();
        world.register::<ActorValues>();
        world.register::<EquippedWeapon>();
        world.register::<CreatureAttack>();

        let human = world.spawn();
        assert_eq!(attack_damage(&world, human), UNARMED_DAMAGE);
    }

    /// An equipped weapon is the more specific statement about what the
    /// actor is swinging, so it still wins — and still takes the CHARAL
    /// bonus, which a natural attack does not (a creature's authored damage
    /// is its whole attack, not a weapon base to modify).
    #[test]
    fn an_equipped_weapon_still_outranks_a_natural_attack() {
        let mut world = World::new();
        world.register::<ActorValues>();
        world.register::<EquippedWeapon>();
        world.register::<CreatureAttack>();

        let actor = world.spawn();
        world.insert(actor, CreatureAttack { damage: 125.0 });
        world.insert(
            actor,
            EquippedWeapon {
                inventory_index: byroredux_core::ecs::components::InventoryIndex(0),
                base_form_id: 0x1CB64,
                damage: 18.0,
                reach: 0.0,
                speed: 0.0,
            },
        );

        // No MeleeDamageConfig resource here, so the CHARAL bonus is 0.0.
        assert_eq!(attack_damage(&world, actor), 18.0);
    }

    /// A non-finite or non-positive authored damage must not reach the
    /// damage pipeline. The spawn stamp already drops those, so this pins
    /// the second gate rather than a reachable state — cheap, and it keeps
    /// a future non-ESM producer of this component honest.
    #[test]
    fn a_degenerate_creature_attack_falls_back_to_the_baseline() {
        for damage in [0.0, -5.0, f32::NAN, f32::INFINITY] {
            let mut world = World::new();
            world.register::<ActorValues>();
            world.register::<EquippedWeapon>();
            world.register::<CreatureAttack>();
            let actor = world.spawn();
            world.insert(actor, CreatureAttack { damage });
            assert_eq!(
                attack_damage(&world, actor),
                UNARMED_DAMAGE,
                "damage {damage} must not reach the pipeline"
            );
        }
    }

    /// Companion to the above: no `MeleeDamageConfig` resource at all (FO4,
    /// TES, or simply not yet loaded) must fall back to the exact pre-#3092
    /// flat baseline, not panic or silently zero the weapon's own damage.
    #[test]
    fn attack_damage_falls_back_to_flat_baseline_without_a_melee_damage_config() {
        let mut world = World::new();
        world.register::<ActorValues>();
        world.register::<EquippedWeapon>();
        let aggressor = world.spawn();
        world.insert(
            aggressor,
            EquippedWeapon {
                inventory_index: byroredux_core::ecs::components::InventoryIndex(0),
                base_form_id: 0x1CB64,
                damage: 18.0,
                reach: 0.0,
                speed: 0.0,
            },
        );
        assert_eq!(attack_damage(&world, aggressor), 18.0);

        let unarmed = world.spawn();
        assert_eq!(attack_damage(&world, unarmed), UNARMED_DAMAGE);
    }

    /// Regression for #3092's gating. The capture document is explicit that
    /// Melee Damage is a bonus to *Melee Weapon* damage and that "Unarmed
    /// has its own stat" — a fully-wired CHARAL bonus must still NOT apply
    /// to a swing with no equipped weapon, even when the aggressor's own
    /// Strength would make it nonzero if it did.
    #[test]
    fn attack_damage_does_not_apply_the_melee_bonus_to_unarmed_swings() {
        use byroredux_core::character::{
            CharacterRuleset, DerivedInput, DerivedStatFormula, LevelingModel,
        };

        const STRENGTH: u32 = 0x05;
        const MELEE_DAMAGE: u32 = 0x2D2;

        let mut world = World::new();
        world.register::<ActorValues>();
        world.register::<EquippedWeapon>();

        let mut rs = CharacterRuleset::new(LevelingModel::FNV);
        rs.push_derived(
            MELEE_DAMAGE,
            DerivedStatFormula::affine(DerivedInput::actor_value(STRENGTH), 0.5, 0.0),
        );
        world.insert_resource(rs);
        world.insert_resource(MeleeDamageConfig {
            melee_damage_avif: MELEE_DAMAGE,
        });

        let unarmed = world.spawn();
        world.insert(unarmed, ActorValues::from_pairs([(STRENGTH, 10.0)]));

        assert_eq!(
            attack_damage(&world, unarmed),
            UNARMED_DAMAGE,
            "no equipped weapon means no Melee Damage bonus, regardless of Strength"
        );
    }

    /// VATS-LIMB-011 - a crippled arm reduces a melee swing's damage by `MeleeArmConditionPenalty`; healthy arms,
    /// a gun and a load order without limb effects leave it alone, and the handedness of the weapon decides which
    /// arm counts.
    #[test]
    fn a_crippled_arm_reduces_the_melee_swing() {
        use byroredux_core::character::LimbEffectModel;
        use byroredux_core::ecs::components::InventoryIndex;
        use byroredux_plugin::esm::records::{common::CommonItemFields, EsmIndex, ItemKind, ItemRecord};

        const LEFT_ARM: u32 = 0x5D7;
        const RIGHT_ARM: u32 = 0x5D8;
        const ONE_HANDED_MELEE: u32 = 0xA1;
        const TWO_HANDED_MELEE: u32 = 0xA2;
        const PISTOL: u32 = 0xA3;
        const POWER_FIST: u32 = 0xA4;

        let mut index = EsmIndex::default();
        for (form_id, anim_type) in [(ONE_HANDED_MELEE, 1u8), (TWO_HANDED_MELEE, 2), (PISTOL, 3), (POWER_FIST, 0)] {
            let mut kind = ItemKind::weapon_stub(30, 0);
            if let ItemKind::Weapon { anim_type: slot, .. } = &mut kind {
                *slot = anim_type;
            }
            index.items.insert(form_id, ItemRecord { form_id, common: CommonItemFields::default(), kind });
        }
        let mut world = World::new();
        world.register::<ActorValues>();
        world.register::<EquippedWeapon>();
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
        let swing = |world: &mut World, weapon: u32, left: f32, right: f32| {
            let actor = world.spawn();
            world.insert(actor, ActorValues::from_pairs([(LEFT_ARM, left), (RIGHT_ARM, right)]));
            world.insert(
                actor,
                EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: weapon, damage: 30.0, reach: 100.0, speed: 1.0 },
            );
            attack_damage(world, actor)
        };

        // No limb effects in the load order: the swing is the weapon's damage.
        assert_eq!(swing(&mut world, ONE_HANDED_MELEE, 100.0, 0.0), 30.0);
        world.insert_resource(crate::limbs::LimbEffects::for_tests(LimbEffectModel::FALLOUT, LEFT_ARM, RIGHT_ARM));
        assert_eq!(swing(&mut world, ONE_HANDED_MELEE, 100.0, 100.0), 30.0, "healthy arms");
        // The right arm: 30 * (0.2 - 1) / 2 = -12.
        assert!((swing(&mut world, ONE_HANDED_MELEE, 100.0, 0.0) - 18.0).abs() < 1e-4);
        assert_eq!(swing(&mut world, ONE_HANDED_MELEE, 0.0, 100.0), 30.0, "a one-handed weapon ignores the left arm");
        // Two-handed: one crippled arm is half the penalty, whichever arm it is.
        assert!((swing(&mut world, TWO_HANDED_MELEE, 0.0, 100.0) - 24.0).abs() < 1e-4);
        assert!((swing(&mut world, TWO_HANDED_MELEE, 100.0, 0.0) - 24.0).abs() < 1e-4);
        assert!((swing(&mut world, TWO_HANDED_MELEE, 0.0, 0.0) - 18.0).abs() < 1e-4);
        // Hand to hand counts both arms (#6943).
        assert_eq!(swing(&mut world, POWER_FIST, 100.0, 100.0), 30.0);
        assert!((swing(&mut world, POWER_FIST, 0.0, 100.0) - 24.0).abs() < 1e-4);
        assert!((swing(&mut world, POWER_FIST, 100.0, 0.0) - 24.0).abs() < 1e-4);
        assert!((swing(&mut world, POWER_FIST, 0.0, 0.0) - 18.0).abs() < 1e-4);
        // A gun is not a melee swing.
        assert_eq!(swing(&mut world, PISTOL, 0.0, 0.0), 30.0);
    }

    /// Regression for #2980. The producer resolved `damage` and the consumer
    /// threw it away, calling `attack_damage` a second time — two derivations
    /// of one number, indistinguishable while both ran same-frame against an
    /// unchanged `EquippedWeapon`. Pin the event as the single source: an
    /// aggressor with no `EquippedWeapon` at all (what a scripted producer
    /// looks like) must still land the damage the event carries, not the
    /// `UNARMED_DAMAGE` baseline a recompute would return.
    #[test]
    fn consumer_applies_the_producers_damage_rather_than_recomputing_it() {
        let (world, aggressor, target) = damage_fixture(100.0, None, false);
        assert_eq!(
            attack_damage(&world, aggressor),
            UNARMED_DAMAGE,
            "fixture precondition: a recompute would return the unarmed baseline"
        );
        if let Some(mut events) = world.query_mut::<byroredux_scripting::HitEvent>() {
            events.get_mut(target).unwrap().damage = 25.0;
        }

        combat_damage_system(&world, 0.0);

        assert_eq!(
            world.get::<ActorValues>(target).unwrap().current(0x2D4),
            75.0,
            "the consumer must apply HitEvent::damage, not re-derive it"
        );
        assert_eq!(
            world
                .resource::<CombatState>()
                .last
                .as_ref()
                .unwrap()
                .damage,
            25.0
        );
    }

    /// Companion: the live producer is what fills that field, so the
    /// end-to-end value must still be the weapon's own authored damage plus
    /// any CHARAL bonus — `attack_damage` moved, it did not disappear.
    #[test]
    fn producer_snapshots_attack_damage_onto_the_event() {
        let (world, aggressor, target) = damage_fixture(100.0, Some(18.0), false);
        let event = *world.get::<byroredux_scripting::HitEvent>(target).unwrap();
        assert_eq!(event.damage, attack_damage(&world, aggressor));
        assert_eq!(event.damage, 18.0);
    }

    /// Regression for #2976. `HitEvent::blocked` was hardcoded `false` at the
    /// sole producer, so this arm of `combat_damage_system` was unreachable
    /// from any live path. A blocked hit must apply zero damage while still
    /// landing (counted, traced, no death check skipped).
    #[test]
    fn blocked_hit_applies_zero_damage_but_still_lands() {
        let (world, _aggressor, target) = damage_fixture(50.0, Some(18.0), true);
        combat_damage_system(&world, 0.0);

        assert_eq!(
            world.get::<ActorValues>(target).unwrap().current(0x2D4),
            50.0,
            "a blocked hit must not reduce Health"
        );
        assert!(world.get::<Dead>(target).is_none());
        let state = world.resource::<CombatState>();
        assert_eq!(state.hits_landed, 1, "a blocked hit still counts as a hit");
        assert_eq!(state.kills, 0);
        let last = state.last.as_ref().unwrap();
        assert_eq!(last.damage, 0.0);
        assert_eq!(last.health_before, Some(50.0));
        assert_eq!(last.health_after, Some(50.0));
    }

    /// M47.2 — a ghost "cannot be harmed by a weapon or spell in any way"
    /// (CS / GECK *SetGhost*): the lethal hit lands for nothing.
    #[test]
    fn a_ghost_takes_no_weapon_damage() {
        let (mut world, _aggressor, target) = damage_fixture(10.0, Some(18.0), false);
        world.register::<byroredux_scripting::ActorControlState>();
        assert!(byroredux_scripting::update_actor_control(&world, target, |state| {
            state.ghost = true
        }));
        combat_damage_system(&world, 0.0);
        assert_eq!(world.get::<ActorValues>(target).unwrap().current(0x2D4), 10.0);
        assert!(world.get::<Dead>(target).is_none());
    }

    /// LMC-SET-002 — the melee reach baseline is the load order's `fCombatDistance`, else the profile's default for it
    /// (New Vegas 128, GECK wiki), and a weapon's authored Reach multiplies it. Starfield's setting is not this reach,
    /// so its baseline stays the engine's.
    #[test]
    fn melee_reach_is_the_load_orders_combat_distance() {
        use byroredux_core::character::CharacterRulesProfile;
        use byroredux_plugin::esm::records::{EsmIndex, GameSetting, SettingValue};
        let world_with = |index: EsmIndex| {
            let mut world = World::new();
            world.register::<EquippedWeapon>();
            world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(index)));
            let unarmed = world.spawn();
            let armed = world.spawn();
            world.insert(
                armed,
                EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: 0x1234, damage: 10.0, reach: 0.7, speed: 1.0 },
            );
            (world, unarmed, armed)
        };
        let fnv = || EsmIndex { character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS, ..Default::default() };

        let (world, unarmed, armed) = world_with(fnv());
        assert_eq!(attack_reach_bu(&world, unarmed), 128.0, "the profile's default where the load order authors none");
        assert!((attack_reach_bu(&world, armed) - 128.0 * 0.7).abs() < 1e-4);

        let mut retuned = fnv();
        retuned.insert_game_setting(GameSetting { form_id: 0x0000_0456, editor_id: "fCombatDistance".into(), value: SettingValue::Float(200.0) });
        let (world, unarmed, armed) = world_with(retuned);
        assert_eq!(attack_reach_bu(&world, unarmed), 200.0, "a mod's fCombatDistance is the reach");
        assert!((attack_reach_bu(&world, armed) - 200.0 * 0.7).abs() < 1e-4);

        let mut starfield = EsmIndex { character_rules: CharacterRulesProfile::STARFIELD, ..Default::default() };
        starfield.insert_game_setting(GameSetting { form_id: 0x0000_0457, editor_id: "fCombatDistance".into(), value: SettingValue::Float(2.0) });
        let (world, unarmed, _) = world_with(starfield);
        assert_eq!(attack_reach_bu(&world, unarmed), MELEE_REACH_BU, "Starfield's fCombatDistance is not a reach");
    }

    #[test]
    fn unarmed_or_undecoded_weapon_falls_back_to_flat_reach_and_cooldown() {
        let mut world = World::new();
        world.register::<EquippedWeapon>();
        let unarmed = world.spawn();
        assert_eq!(attack_reach_bu(&world, unarmed), MELEE_REACH_BU);
        assert_eq!(
            attack_cooldown_seconds(&world, unarmed),
            MELEE_COOLDOWN_SECONDS
        );

        // A weapon whose game's DNAM layout isn't decoded yet (reach/speed
        // still 0.0 — e.g. Skyrim) gets the same unarmed-style fallback,
        // not a zero-length / zero-cooldown swing.
        let undecoded = world.spawn();
        world.insert(
            undecoded,
            EquippedWeapon {
                inventory_index: InventoryIndex(0),
                base_form_id: 0x1234,
                damage: 10.0,
                reach: 0.0,
                speed: 0.0,
            },
        );
        assert_eq!(attack_reach_bu(&world, undecoded), MELEE_REACH_BU);
        assert_eq!(
            attack_cooldown_seconds(&world, undecoded),
            MELEE_COOLDOWN_SECONDS
        );
    }

    #[test]
    fn authored_reach_and_speed_scale_the_flat_baseline() {
        let mut world = World::new();
        world.register::<EquippedWeapon>();

        // A dagger: short reach (0.7x), fast cadence (1.5x) — shorter
        // cooldown, shorter effective range than a longsword.
        let dagger = world.spawn();
        world.insert(
            dagger,
            EquippedWeapon {
                inventory_index: InventoryIndex(0),
                base_form_id: 0xAAAA,
                damage: 6.0,
                reach: 0.7,
                speed: 1.5,
            },
        );
        // A warhammer: long reach (1.4x), slow cadence (0.5x).
        let warhammer = world.spawn();
        world.insert(
            warhammer,
            EquippedWeapon {
                inventory_index: InventoryIndex(0),
                base_form_id: 0xBBBB,
                damage: 40.0,
                reach: 1.4,
                speed: 0.5,
            },
        );

        let dagger_reach = attack_reach_bu(&world, dagger);
        let hammer_reach = attack_reach_bu(&world, warhammer);
        assert!(
            dagger_reach < hammer_reach,
            "dagger ({dagger_reach}) should reach less than a warhammer ({hammer_reach})"
        );
        assert!((dagger_reach - MELEE_REACH_BU * 0.7).abs() < 1e-6);
        assert!((hammer_reach - MELEE_REACH_BU * 1.4).abs() < 1e-6);

        let dagger_cooldown = attack_cooldown_seconds(&world, dagger);
        let hammer_cooldown = attack_cooldown_seconds(&world, warhammer);
        assert!(
            dagger_cooldown < hammer_cooldown,
            "dagger ({dagger_cooldown}) should swing faster than a warhammer ({hammer_cooldown})"
        );
    }

    #[test]
    fn dead_reconciliation_clears_respawned_equipment_only_for_empty_inventory() {
        use byroredux_core::ecs::components::{EquipmentSlots, Inventory, ItemStack};
        for looted in [false, true] {
            let (mut world, _, actor) = damage_fixture(10.0, None, false);
            world.insert(actor, Dead);
            let mut slots = EquipmentSlots::new();
            slots.equip_weapon(InventoryIndex(0));
            world.insert(actor, slots);
            world.insert(
                actor,
                EquippedWeapon {
                    inventory_index: InventoryIndex(0),
                    base_form_id: 0x1234,
                    damage: 12.0,
                    reach: 1.0,
                    speed: 1.0,
                },
            );
            world.insert(
                actor,
                Inventory {
                    items: if looted {
                        vec![]
                    } else {
                        vec![ItemStack::new(0x1234, 1)]
                    },
                },
            );
            reconcile_dead_actor_runtime_state(&world);
            assert_eq!(world.get::<EquippedWeapon>(actor).is_none(), looted);
            assert_eq!(
                world.get::<EquipmentSlots>(actor).unwrap().weapon.is_none(),
                looted
            );
        }
    }

    fn running_effect() -> byroredux_scripting::magic_effects::ActiveEffect {
        byroredux_scripting::magic_effects::ActiveEffect {
            source: 0x500,
            mgef: 0x77,
            caster: 0,
            script: 0,
            duration: 0.0,
            indefinite: true,
            elapsed: 3.0,
            started: true,
            ending: false,
            value: None,
            ticks: 0,
            locals: Vec::new(),
            ref_locals: Vec::new(),
            suspended: false,
            effect_index: 0,
        }
    }

    /// #6288 — a death ends the actor's magic effects (Finish runs at the next effect pass); the
    /// save-load sweep over an existing corpse does not touch them, so it cannot run effect
    /// scripts during a load.
    #[test]
    fn a_new_death_ends_the_actors_magic_effects_but_the_load_sweep_does_not() {
        use byroredux_scripting::magic_effects::ActiveMagicEffects;
        let effects_ending = |world: &World, actor| {
            world.get::<ActiveMagicEffects>(actor).unwrap().0.iter().map(|e| e.ending).collect::<Vec<_>>()
        };
        let mut world = World::new();
        world.register::<Dead>();
        let live = world.spawn();
        let corpse = world.spawn();
        for actor in [live, corpse] {
            world.insert(actor, Dead);
            world.insert(actor, ActiveMagicEffects(vec![running_effect(), running_effect()]));
        }
        reconcile_new_death(&world, live);
        assert_eq!(effects_ending(&world, live), [true, true], "an indefinite effect now ends with its host");
        reconcile_dead_actor(&world, corpse);
        assert_eq!(effects_ending(&world, corpse), [false, false], "the load sweep leaves a saved corpse's effects");
    }

    /// #6289 — a corpse stops head-tracking: `Look`'s `HeadLook` goes with the actor's other
    /// per-actor runtime, on both the live and the load path.
    #[test]
    fn death_removes_a_forced_head_look() {
        use byroredux_scripting::obscript_anim::HeadLook;
        let mut world = World::new();
        world.register::<Dead>();
        world.register::<HeadLook>();
        let actor = world.spawn();
        let target = world.spawn();
        world.insert(actor, Dead);
        world.insert(actor, HeadLook { target, yaw: 0.3, pitch: 0.1, head: None });
        reconcile_dead_actor(&world, actor);
        assert!(world.get::<HeadLook>(actor).is_none());
    }

    #[test]
    fn dead_state_reconciliation_removes_respawned_ai() {
        let mut world = World::new();
        world.register::<Dead>();
        world.register::<FollowBehavior>();
        world.register::<FollowState>();
        world.register::<AmbientPackageRuntime>();
        world.register::<EvaluatePackageRequest>();
        world.register::<AnimationPlayer>();
        let actor = world.spawn();
        world.insert(actor, Dead);
        world.insert(
            actor,
            FollowBehavior {
                target_form_id: Some(0x14),
                follow_distance: Some(64.0),
            },
        );
        world.insert(
            actor,
            FollowState {
                target_entity: Some(0),
            },
        );
        // #3708 — the corpse's ambient-package runtime state. Pre-fix this
        // survived death forever, keeping the actor in
        // `ambient_ai_package_system`'s pass-1 query and paying a real
        // `package_candidates` clone every frame its frozen minute marker
        // disagreed with the current one.
        world.insert(
            actor,
            AmbientPackageRuntime {
                package_candidates: vec![0x1000, 0x2000],
                active_package_form_id: Some(0x1000),
                actor_form_id: 0x14,
                last_evaluated_game_minute: Some(42),
                suspended_package: None,
            },
        );
        world.insert(actor, EvaluatePackageRequest);
        world.insert(actor, AnimationPlayer::new(0));

        assert_eq!(reconcile_dead_actor_runtime_state(&world), 1);
        assert!(world.get::<FollowBehavior>(actor).is_none());
        assert!(world.get::<FollowState>(actor).is_none());
        assert!(
            world.get::<AmbientPackageRuntime>(actor).is_none(),
            "a corpse must not retain its ambient-package runtime — it has \
             no package to select, and keeping it forever costs a \
             package_candidates clone every frame the minute marker \
             disagrees with the current one (#3708)"
        );
        assert!(
            world.get::<EvaluatePackageRequest>(actor).is_none(),
            "a corpse must not retain a pending package re-evaluation request"
        );
        assert!(world.get::<Dead>(actor).is_some());
        assert!(world.get::<AnimationPlayer>(actor).is_none());
    }

    #[test]
    fn restored_corpse_seeds_physics_from_saved_placement_not_stale_globals() {
        use crate::ragdoll::{RagdollActive, RagdollTemplate, RagdollTemplateBody};
        use byroredux_core::ecs::{Children, GlobalTransform, Parent, Transform};
        use byroredux_core::math::{Quat, Vec3};
        use byroredux_physics::{PhysicsWorld, Ragdoll};

        let mut world = World::new();
        world.register::<Dead>();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<Parent>();
        world.register::<Children>();
        world.register::<AnimationTarget>();
        world.register::<RagdollTemplate>();
        world.register::<Ragdoll>();
        world.register::<RagdollActive>();
        world.insert_resource(PhysicsWorld::new());
        world.register::<AnimationPlayer>();
        world.register::<byroredux_core::animation::AnimationStack>();
        let actor = world.spawn();
        let skeleton = world.spawn();
        for owner in [actor, skeleton] {
            let mut player = AnimationPlayer::new(0);
            player.root_entity = Some(skeleton);
            world.insert(owner, player);
            let mut stack = byroredux_core::animation::AnimationStack::new();
            stack.root_entity = Some(skeleton);
            stack.play(0, 0.0);
            world.insert(owner, stack);
        }
        let placement = Transform::new(
            Vec3::new(1200.0, 300.0, -700.0),
            Quat::from_rotation_y(0.7),
            1.5,
        );
        let local = Vec3::new(10.0, 50.0, 0.0);
        world.insert(actor, placement);
        world.insert(actor, Dead);
        world.insert(actor, Children(vec![skeleton]));
        world.insert(
            actor,
            AnimationTarget {
                skeleton_root: skeleton,
                consumed_idle_serial: 0,
            },
        );
        world.insert(skeleton, Parent(actor));
        world.insert(skeleton, Transform::new(local, Quat::IDENTITY, 1.0));
        // A freshly rebuilt hierarchy / just-applied save delta has not
        // reached PostUpdate propagation yet.
        world.insert(actor, GlobalTransform::IDENTITY);
        world.insert(skeleton, GlobalTransform::IDENTITY);
        world.insert(
            skeleton,
            RagdollTemplate {
                bodies: vec![RagdollTemplateBody {
                    inertia: None,
                    bone: skeleton,
                    local_translation: Vec3::ZERO,
                    local_rotation: Quat::IDENTITY,
                    shape: byroredux_core::ecs::components::CollisionShape::Ball { radius: 5.0 },
                    mass: 1.0,
                    linear_damping: 0.05,
                    angular_damping: 0.05,
                    friction: 0.5,
                    restitution: 0.0,
                    pose_bone_id: None,
                }],
                constraints: vec![],
            },
        );
        assert_eq!(reconcile_dead_actor_runtime_state(&world), 1);
        let handle = world.get::<Ragdoll>(skeleton).unwrap().bodies[0].1;
        for owner in [actor, skeleton] {
            assert!(world.get::<AnimationPlayer>(owner).is_none());
            assert!(world
                .get::<byroredux_core::animation::AnimationStack>(owner)
                .is_none());
        }
        let physics = world.resource::<PhysicsWorld>();
        let (position, rotation) = byroredux_physics::ragdoll::body_pose(&physics, handle).unwrap();
        let expected = placement.translation + placement.rotation * (local * placement.scale);
        assert!(
            (position - expected).length() < 0.001,
            "{position:?} != {expected:?}"
        );
        assert!(rotation.abs_diff_eq(placement.rotation, 0.0001));
    }

    // ── attack edge is gated on PlayerMode::Character (#3033) ───────────

    /// Drive the real input pipeline so the attack edge is produced the
    /// way the engine produces it, then run one `combat_input_system` tick.
    /// #3709 — spawns a real aggressor entity and installs it as
    /// `PlayerEntity`, rather than the pre-split fixture's `PlayerEntity
    /// (None)`. `MeleeState` (cooldown/blocking) now lives on that entity,
    /// so a fixture with no aggressor could no longer exercise arming at
    /// all — there is nowhere to attach the per-combatant state. Returns
    /// the aggressor's `EntityId` so callers can read its `MeleeState`.
    fn attack_edge_fixture(mode: PlayerMode) -> (World, EntityId) {
        use crate::components::InputState;
        use crate::interaction::{ActionBindings, InjectedKeyHold, InjectedKeyPulse};

        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<EquippedWeapon>();
        world.register::<Dead>();
        world.register::<MeleeState>();
        world.insert_resource(CombatState::default());
        world.insert_resource(InputState::default());
        world.insert_resource(ActionBindings::default());
        world.insert_resource(ActionState::default());
        world.insert_resource(InjectedKeyPulse::default());
        world.insert_resource(InjectedKeyHold::default());
        world.insert_resource(mode);
        let aggressor = world.spawn();
        world.insert_resource(PlayerEntity(Some(aggressor)));
        (world, aggressor)
    }

    fn melee_state_of(world: &World, entity: EntityId) -> MeleeState {
        world
            .query::<MeleeState>()
            .and_then(|q| q.get(entity).copied())
            .unwrap_or_default()
    }

    fn press_attack(world: &World) {
        use crate::components::InputState;
        use winit::keyboard::KeyCode;

        world
            .resource_mut::<InputState>()
            .keys_held
            .insert(KeyCode::KeyR);
        crate::interaction::refresh_action_state(world);
        assert!(world
            .resource::<ActionState>()
            .was_pressed(InputAction::Attack));
    }

    fn tap_ready_weapon(world: &World) {
        use crate::components::InputState;
        use winit::keyboard::KeyCode;

        world.resource_mut::<InputState>().keys_held.insert(KeyCode::KeyG);
        crate::interaction::refresh_action_state(world);
        assert!(world.resource::<ActionState>().was_pressed(InputAction::ReadyWeapon));
        combat_input_system(world, 1.0 / 60.0);
        world.resource_mut::<InputState>().keys_held.remove(&KeyCode::KeyG);
        crate::interaction::refresh_action_state(world);
    }

    /// #6942 — the first attack drew the player's weapon and nothing put it away, so `IsWeaponOut`
    /// read 1 for the rest of the save. The Ready Weapon key draws the equipped weapon and puts it
    /// away again; with nothing equipped, or in fly-cam, it draws nothing, but a drawn weapon is
    /// always put away.
    #[test]
    fn the_ready_weapon_key_draws_and_puts_away_the_equipped_weapon() {
        use byroredux_scripting::obscript_state::is_weapon_out;

        let (mut world, player) = attack_edge_fixture(PlayerMode::Character);
        tap_ready_weapon(&world);
        assert!(!is_weapon_out(&world, player), "nothing equipped, nothing to draw");

        world.insert(
            player,
            EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: 0x1234, damage: 10.0, reach: 0.0, speed: 0.0 },
        );
        tap_ready_weapon(&world);
        assert!(is_weapon_out(&world, player), "drawn");
        tap_ready_weapon(&world);
        assert!(!is_weapon_out(&world, player), "put away");

        // Drawn as a swing leaves it (`draw_weapon`); the key puts it away, in fly-cam too.
        world.insert(player, byroredux_scripting::obscript_state::WeaponDrawn);
        *world.resource_mut::<PlayerMode>() = PlayerMode::FlyCam;
        tap_ready_weapon(&world);
        assert!(!is_weapon_out(&world, player), "putting it away is never refused");
        tap_ready_weapon(&world);
        assert!(!is_weapon_out(&world, player), "drawing waits for the character mode");
    }

    /// Player-archery BOW-DRW-001 (`a_bow_does_not_melee`): with a bow in hand the attack edge arms no swing and no
    /// cooldown (the bow system owns the draw and the release), and the same press with a sword swings.
    #[test]
    fn a_bow_does_not_melee() {
        use byroredux_plugin::esm::records::{common::CommonItemFields, EsmIndex, ItemKind, ItemRecord};
        const WEAPON: u32 = 0x1234;
        let weapon_of = |oblivion_type: u8| {
            let mut kind = ItemKind::weapon_stub(8, 0);
            if let ItemKind::Weapon { oblivion_type: slot, .. } = &mut kind {
                *slot = oblivion_type;
            }
            let mut index = EsmIndex::default();
            index.items.insert(WEAPON, ItemRecord { form_id: WEAPON, common: CommonItemFields::default(), kind });
            index
        };
        for (oblivion_type, swings) in [(5u8, 0u64), (3, 1)] {
            let (mut world, aggressor) = attack_edge_fixture(PlayerMode::Character);
            world.insert_resource(byroredux_core::character::BowModel::OBLIVION);
            world.insert_resource(crate::components::LoadedCellIndex::from_arc(std::sync::Arc::new(weapon_of(oblivion_type))));
            world.insert(
                aggressor,
                EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: WEAPON, damage: 8.0, reach: 0.0, speed: 0.0 },
            );
            press_attack(&world);
            combat_input_system(&world, 1.0 / 60.0);
            assert_eq!(world.resource::<CombatState>().attacks_started, swings, "weapon type {oblivion_type}");
            assert_eq!(melee_state_of(&world, aggressor).cooldown_remaining > 0.0, swings == 1, "weapon type {oblivion_type}");
        }
    }

    /// #7337 — a script's `DisablePlayerControls` that selects fighting (CK `abFighting`, "the player's combat
    /// controls") stops the swing and the guard: the attack edge arms nothing, a held Block raises no guard, and the
    /// same press swings once the script gives the controls back.
    #[test]
    fn a_script_lock_on_fighting_stops_the_swing_and_the_guard() {
        use crate::components::InputState;
        use winit::keyboard::KeyCode;
        let (mut world, aggressor) = attack_edge_fixture(PlayerMode::Character);
        world.insert_resource(byroredux_scripting::PlayerControlState { fighting_enabled: false, ..Default::default() });
        world.resource_mut::<InputState>().keys_held.insert(KeyCode::KeyX);
        press_attack(&world);
        combat_input_system(&world, 1.0 / 60.0);
        assert_eq!(world.resource::<CombatState>().attacks_started, 0, "a locked-out press is no swing");
        assert!(!melee_state_of(&world, aggressor).blocking, "a locked-out player holds no guard");

        world.resource_mut::<byroredux_scripting::PlayerControlState>().fighting_enabled = true;
        world.resource_mut::<InputState>().keys_held.clear();
        crate::interaction::refresh_action_state(&world);
        world.resource_mut::<InputState>().keys_held.insert(KeyCode::KeyX);
        press_attack(&world);
        combat_input_system(&world, 1.0 / 60.0);
        assert_eq!(world.resource::<CombatState>().attacks_started, 1, "the controls are back");
        assert!(melee_state_of(&world, aggressor).blocking);
    }

    #[test]
    fn fly_cam_attack_press_does_not_burn_the_edge_or_arm_the_cooldown() {
        // #3033 — pre-fix the `CombatState` mutation ran *before* the
        // `PlayerMode::Character` gate, so a fly-cam press inflated
        // `attacks_started` and armed a cooldown the player never incurred,
        // corrupting the telemetry `combat.status` reports.
        let (world, aggressor) = attack_edge_fixture(PlayerMode::FlyCam);
        press_attack(&world);

        combat_input_system(&world, 1.0 / 60.0);

        let state = world.resource::<CombatState>();
        assert_eq!(
            state.attacks_started, 0,
            "a fly-cam press is not a swing and must not move the counter"
        );
        assert_eq!(
            melee_state_of(&world, aggressor).cooldown_remaining,
            0.0,
            "a fly-cam press must not arm the melee cooldown"
        );
        assert!(
            state.last.is_none(),
            "the mode bail deliberately leaves `last` untouched — it is not a miss"
        );
    }

    /// #4701 — a `Dead` player's attack edge is refused exactly like a
    /// fly-cam press: no swing counted, no cooldown armed, no `HitEvent`.
    #[test]
    fn dead_player_attack_press_is_not_a_swing() {
        let (mut world, aggressor) = attack_edge_fixture(PlayerMode::Character);
        world.insert(aggressor, Dead);
        press_attack(&world);

        combat_input_system(&world, 1.0 / 60.0);

        let state = world.resource::<CombatState>();
        assert_eq!(state.attacks_started, 0);
        assert!(state.last.is_none());
        drop(state);
        assert_eq!(melee_state_of(&world, aggressor).cooldown_remaining, 0.0);
        assert!(world
            .query::<byroredux_scripting::HitEvent>()
            .is_none_or(|events| events.iter().next().is_none()));
    }

    #[test]
    fn character_mode_attack_press_consumes_the_edge_and_arms_the_cooldown() {
        // Companion to the above: the gate must not have broken the real
        // path. In character mode the same press still counts and arms.
        let (world, aggressor) = attack_edge_fixture(PlayerMode::Character);
        press_attack(&world);

        combat_input_system(&world, 1.0 / 60.0);

        let state = world.resource::<CombatState>();
        assert_eq!(state.attacks_started, 1);
        assert_eq!(
            melee_state_of(&world, aggressor).cooldown_remaining,
            MELEE_COOLDOWN_SECONDS
        );
    }

    #[test]
    fn cooldown_keeps_ticking_down_in_fly_cam() {
        // The decay and the block flag are continuous state, not an edge:
        // entering fly-cam mid-cooldown must not freeze the clock, or the
        // player returns to character mode still locked out.
        let (world, aggressor) = attack_edge_fixture(PlayerMode::Character);
        press_attack(&world);
        combat_input_system(&world, 0.0);
        assert_eq!(
            melee_state_of(&world, aggressor).cooldown_remaining,
            MELEE_COOLDOWN_SECONDS
        );

        *world.resource_mut::<PlayerMode>() = PlayerMode::FlyCam;
        combat_input_system(&world, 0.2);
        let remaining = melee_state_of(&world, aggressor).cooldown_remaining;
        assert!(
            (remaining - (MELEE_COOLDOWN_SECONDS - 0.2)).abs() < 1e-5,
            "cooldown must keep decaying in fly-cam, got {remaining}"
        );
    }

    /// #3709 (ECS-P2-06) — the actual regression: `MeleeState` is a
    /// per-entity `SparseSet` component, not a shared `Resource` field, so
    /// two combatants' cooldown/block state cannot collide. There is no
    /// NPC melee producer yet (`combat_input_system` only ever arms its
    /// `PlayerEntity` aggressor), so this drives the real system for the
    /// player and confirms a second, independently-seeded combatant's
    /// `MeleeState` is completely untouched by it — the structural
    /// guarantee the pre-split resource could never make, since a single
    /// `cooldown_remaining` field can only ever represent one combatant.
    #[test]
    fn two_combatants_have_independent_cooldowns() {
        let (mut world, player) = attack_edge_fixture(PlayerMode::Character);
        let other = world.spawn();
        world.insert(
            other,
            MeleeState {
                cooldown_remaining: 0.2,
                blocking: true,
            },
        );
        press_attack(&world);

        combat_input_system(&world, 1.0 / 60.0);

        assert_eq!(
            melee_state_of(&world, player).cooldown_remaining,
            MELEE_COOLDOWN_SECONDS,
            "the player's cooldown must arm"
        );
        let other_state = melee_state_of(&world, other);
        assert_eq!(
            other_state.cooldown_remaining, 0.2,
            "a second combatant's cooldown must be untouched by the player's swing"
        );
        assert!(
            other_state.blocking,
            "a second combatant's block flag must be untouched by the player's swing"
        );
    }

    /// #3697 (ECS-P2-01) — `combat_input_system`'s cooldown-arming branch
    /// must resolve `attack_cooldown_seconds` (which reads `EquippedWeapon`)
    /// *before* opening `CombatState`'s write guard, not from a nested call
    /// while the guard is still live — otherwise it records a
    /// `CombatState(write) -> EquippedWeapon(read)` edge in the global
    /// lock-order graph.
    ///
    /// Establishes the canonical reverse edge (`EquippedWeapon` read, then
    /// `CombatState` write — the order every OTHER `CombatState` writer in
    /// this file already uses, since none of them read a component while
    /// holding the guard) before driving the real system. Pre-fix, this
    /// would have closed the cycle and panicked here; post-fix the weapon
    /// read and the `CombatState` write never nest.
    #[test]
    fn combat_input_system_does_not_close_combat_state_equipped_weapon_lock_cycle() {
        if std::env::var_os("BYRO_LOCK_ORDER_CHECK").as_deref() != Some(std::ffi::OsStr::new("1")) {
            return;
        }

        let (mut world, aggressor) = attack_edge_fixture(PlayerMode::Character);
        world.insert(
            aggressor,
            EquippedWeapon {
                inventory_index: InventoryIndex(0),
                base_form_id: 0x1CB64,
                damage: 10.0,
                reach: 0.0,
                speed: 1.5,
            },
        );
        press_attack(&world);

        // EquippedWeapon(read) -> CombatState(write): the canonical order.
        {
            let _weapon = world.query::<EquippedWeapon>().unwrap();
            let _state = world.resource_mut::<CombatState>();
        }

        combat_input_system(&world, 1.0 / 60.0);
    }
}

/// #6133 — a load-time corpse waits for its cell's reference load, and a
/// release is idempotent and de-duplicating.
#[cfg(test)]
mod held_death_reconciliation_tests {
    use super::*;

    #[test]
    fn a_held_corpse_joins_the_queue_only_on_release() {
        let mut world = World::new();
        world.insert_resource(PendingDeathReconciliations::default());
        let late_static_corpse = world.spawn();
        let combat_kill = world.spawn();

        queue_dead_actor_reconciliation_after_cell_load(&world, late_static_corpse);
        // A second stamp of the same corpse (restore then apply_starts_dead) is one entry.
        queue_dead_actor_reconciliation_after_cell_load(&world, late_static_corpse);
        // A runtime death is never held.
        queue_dead_actor_reconciliation(&world, combat_kill);
        {
            let pending = world.resource::<PendingDeathReconciliations>();
            assert_eq!(pending.held(), &[late_static_corpse]);
            assert_eq!(pending.queued(), &[combat_kill]);
        }

        release_held_dead_actor_reconciliations(&world);
        release_held_dead_actor_reconciliations(&world);
        let pending = world.resource::<PendingDeathReconciliations>();
        assert!(pending.held().is_empty());
        assert_eq!(pending.queued(), &[combat_kill, late_static_corpse]);
    }
}

/// #7236 — each player rule-row installer carries its own doc, naming the model it installs. One was inserted between
/// `install_block_model` and its doc, which then read as the first paragraph of `install_fall_model`'s.
#[cfg(test)]
mod installer_doc_source_tests {
    #[test]
    fn every_rule_row_installer_documents_its_own_model() {
        let src = include_str!("combat.rs");
        let lines: Vec<&str> = src.lines().collect();
        let mut seen = 0;
        for (at, line) in lines.iter().enumerate() {
            let Some(rest) = line.strip_prefix("pub(crate) fn install_") else { continue };
            let Some(row) = rest.split('(').next().and_then(|name| name.strip_suffix("_model")) else { continue };
            seen += 1;
            let model: String = row
                .split('_')
                .map(|word| word[..1].to_uppercase() + &word[1..])
                .chain(std::iter::once("Model".to_owned()))
                .collect();
            let doc: Vec<&str> = lines[..at].iter().rev().take_while(|line| line.starts_with("///")).copied().collect();
            let doc = doc.into_iter().rev().collect::<Vec<_>>().join(" ");
            assert!(doc.contains(&model), "install_{row}_model's doc must name {model}: {doc:?}");
            let others = ["BlockModel", "FallModel", "ArmorRatingModel"].into_iter().filter(|other| *other != model);
            for other in others {
                assert!(!doc.contains(&format!("[`{other}`]")), "install_{row}_model's doc names {other}: {doc:?}");
            }
        }
        assert!(seen >= 3, "the armor-rating, block and fall installers are scanned");
    }
}

/// #7302 — the two melee `HitEvent` producers resolve the weapon's resistance flag before they take
/// the HitEvent write guard: reading `EquippedWeapon` and the loaded-cell index under it is an edge
/// the lock-order detector would record. A call back inside the guarded region is the regression.
#[cfg(test)]
mod hit_guard_tests {
    fn guarded_region<'a>(source: &'a str, guard: &str, end: &str) -> &'a str {
        let from = source.find(guard).expect("the HitEvent guard");
        let rest = &source[from..];
        &rest[..rest.find(end).expect("the guarded region ends")]
    }

    #[test]
    fn melee_hit_producers_resolve_resistance_before_the_events_guard() {
        let player = guarded_region(include_str!("combat.rs"), "let Some(mut events) = world.query_mut::<byroredux_scripting::HitEvent>() else {", "drop(events);");
        let npc = guarded_region(include_str!("systems/combat_ai.rs"), "if let Some(mut events) = world.query_mut::<byroredux_scripting::HitEvent>() {", "\n    }\n");
        for (name, region) in [("combat.rs", player), ("combat_ai.rs", npc)] {
            assert!(!region.contains("weapon_ignores_resistance("), "{name}: resolved under the HitEvent guard");
            assert!(region.contains("ignores_resistance,"), "{name}: the event takes the value resolved before the guard");
        }
    }
}
