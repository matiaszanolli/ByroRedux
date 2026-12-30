//! Combat input: player Attack/Block/ReadyWeapon edges, melee swing and gun fire.

use byroredux_core::ecs::components::{
    Dead, EquippedWeapon,
};
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::World;

use crate::combat::*;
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
/// Ranger Takedown's knockdown push (`PushActorAway` force) on a back unarmed power attack. The GECK names no
/// number for the move; this matches the script command's mid-range force, well below `fKnockbackForceMax`.
const RANGER_TAKEDOWN_FORCE: f32 = 100.0;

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
pub(crate) fn fire_player_gun(world: &World, player: EntityId, origin: byroredux_core::math::Vec3, direction: byroredux_core::math::Vec3) -> bool {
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
    // #8142 — equip/reload mechanics: a gun being drawn or reloading refuses the press; the magazine's
    // rounds gate the shot. The gate composes the equip/reload perk hooks before any ECS guard is held.
    match crate::combat::gun_fire_gate(world, player, &index, weapon) {
        crate::combat::GunReadiness::Ready => {}
        crate::combat::GunReadiness::Equipping => {
            record_miss(world, "equipping weapon");
            return true;
        }
        crate::combat::GunReadiness::Reloading => {
            record_miss(world, "reloading");
            return true;
        }
        crate::combat::GunReadiness::Empty => {
            record_miss(world, "out of ammunition");
            return true;
        }
    }
    let Some(ammo) = crate::systems::projectiles::player_ammo_for(world, &index, player, weapon) else {
        record_miss(world, "out of ammunition");
        return true;
    };
    // #8142 — Calculate Gun Spread (hook 34): deflect the aim by the FNV player-spread cone before the shot.
    let spread = crate::combat::gun_spread_radians(world, player, &index, weapon);
    let direction = crate::combat::spread_direction(world, direction, spread);
    match crate::systems::projectiles::player_shot(world, &index, player, weapon, ammo, origin, direction) {
        Ok(shot) => {
            byroredux_scripting::fragment::remove_items(world, player, ammo, 1, None);
            crate::item_condition::wear_equipped_weapon(world, player);
            crate::ammo_recovery::recover_spent_casing(world, player, ammo);
            crate::combat::note_gun_shot(world, player, &index, weapon);
            if let Some(mut active) = world.try_resource_mut::<crate::systems::projectiles::ActiveProjectiles>() {
                active.0.push(shot);
            }
            log::debug!("player fires {weapon:08X} ({ammo:08X}) spread {:.4} rad", spread);
        }
        Err(why) => record_miss(world, &format!("the shot could not be made: {why}")),
    }
    true
}

/// A swing or shot of the player's that struck nothing.
pub(super) fn record_miss(world: &World, outcome: &str) {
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
pub(super) fn draw_weapon(world: &World, player: EntityId) {
    if world.has::<byroredux_scripting::obscript_state::WeaponDrawn>(player) {
        return;
    }
    if let Some(mut drawn) = world.query_mut::<byroredux_scripting::obscript_state::WeaponDrawn>() {
        drawn.insert(player, byroredux_scripting::obscript_state::WeaponDrawn);
    }
}

/// The direction/state the player's attack edge carried, snapshotted with the press. `counter_ready` is the
/// Scribe Counter window a blocked melee/unarmed hit opened (`MeleeState::counter_window_remaining`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct AttackDirection {
    pub(crate) counter_ready: bool,
    pub(crate) forward: bool,
    pub(crate) backward: bool,
    pub(crate) left: bool,
    pub(crate) right: bool,
}

/// The unarmed special move `aggressor`'s attack makes against `target`: the first candidate direction or the
/// counter window whose FO3 / FNV flag hook (`Has Unarmed …`, PERK-HOOK-014) the player's perks answer true.
/// `None` for an armed attacker, a plain attack with no direction, or a direction the player has not learned;
/// the caller then takes the ordinary swing path. The back and counter hooks carry the attacker's weapon and the
/// target as condition tabs, so `target` is supplied to the composition.
pub(crate) fn unarmed_special_move(
    world: &World,
    aggressor: EntityId,
    target: EntityId,
    direction: AttackDirection,
) -> Option<byroredux_scripting::perk_entry_points::UnarmedSpecialMove> {
    use byroredux_scripting::perk_entry_points::{compose_unarmed_special_move, UnarmedSpecialMove};
    if !is_unarmed_attacker(world, aggressor) {
        return None;
    }
    let candidates = [
        (direction.counter_ready, UnarmedSpecialMove::CounterAttack),
        (direction.forward, UnarmedSpecialMove::ForwardPowerAttack),
        (direction.backward, UnarmedSpecialMove::BackPowerAttack),
        (direction.left, UnarmedSpecialMove::LeftPowerAttack),
        (direction.right, UnarmedSpecialMove::RightPowerAttack),
    ];
    candidates
        .into_iter()
        .find_map(|(wanted, move_)| {
            (wanted && compose_unarmed_special_move(world, aggressor, move_, Some(target))).then_some(move_)
        })
}

/// Physical Attack/Block action frontend and melee-hit producer.
pub(crate) fn combat_input_system(world: &World, dt: f32) {
    // #8142 — advance the equipped weapon's equip/reload clocks before consuming the attack edge.
    crate::combat::tick_weapon_handling(world, dt);
    let (attack_pressed, block_held, ready_pressed, move_forward, move_backward, strafe_left, strafe_right) = world
        .try_resource::<ActionState>()
        .map(|actions| {
            (
                actions.was_pressed(InputAction::Attack),
                actions.is_held(InputAction::Block),
                actions.was_pressed(InputAction::ReadyWeapon),
                actions.is_held(InputAction::MoveForward),
                actions.is_held(InputAction::MoveBackward),
                actions.is_held(InputAction::StrafeLeft),
                actions.is_held(InputAction::StrafeRight),
            )
        })
        .unwrap_or((false, false, false, false, false, false, false));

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
    let (attack_ready, counter_ready) = match aggressor {
        Some(aggressor) => world.query_mut::<MeleeState>().map_or((false, false), |mut melee| {
            if melee.get_mut(aggressor).is_none() {
                melee.insert(aggressor, MeleeState::default());
            }
            let state = melee
                .get_mut(aggressor)
                .expect("just inserted if it was missing");
            // Continuous state, not an edge: the cooldown clock, block flag
            // and counter window keep tracking in every mode, so entering
            // and leaving fly-cam neither freezes a running cooldown nor
            // strands `blocking` true.
            // #7337 — a locked-out player does not hold a guard either.
            state.blocking = block_held && fight_allowed;
            state.cooldown_remaining = (state.cooldown_remaining - dt.max(0.0)).max(0.0);
            state.counter_window_remaining = (state.counter_window_remaining - dt.max(0.0)).max(0.0);
            if attack_pressed && can_swing && state.cooldown_remaining <= 0.0 {
                state.cooldown_remaining = armed_cooldown;
                let counter = state.counter_window_remaining > 0.0;
                state.counter_window_remaining = 0.0;
                (true, counter)
            } else {
                (false, false)
            }
        }),
        None => (false, false),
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

    // A thrown weapon (FNV/FO3 grenade, dynamite, knife, spear, hatchet) spends one carried copy and
    // launches the weapon's projectile along the camera's aim; its speed composes Modify Throwing Velocity (59).
    if throw_player_weapon(world, aggressor, origin, direction) {
        return;
    }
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

    // #8140 — a directional unarmed attack, or a standard attack inside the Scribe Counter window, runs the
    // learned special move when the player's perk flag hook composes true. `power_attack` marks the four
    // directional power attacks; the counter is a standard attack out of a block (`ScribeCounter`).
    let special_move = unarmed_special_move(
        world,
        aggressor,
        target,
        AttackDirection {
            counter_ready,
            forward: move_forward,
            backward: move_backward,
            left: strafe_left,
            right: strafe_right,
        },
    );
    let power_attack = matches!(
        special_move,
        Some(
            byroredux_scripting::perk_entry_points::UnarmedSpecialMove::ForwardPowerAttack
                | byroredux_scripting::perk_entry_points::UnarmedSpecialMove::BackPowerAttack
                | byroredux_scripting::perk_entry_points::UnarmedSpecialMove::LeftPowerAttack
                | byroredux_scripting::perk_entry_points::UnarmedSpecialMove::RightPowerAttack
        )
    );
    let damage = attack_damage_against(world, aggressor, target);
    // M65 (SNK-ATK-001, -003) — the sneaking player's strike on an unaware target.
    let (damage, sneak_attack) = sneak_strike(world, aggressor, target, damage);
    // #8139 — the critical-chance roll (hooks 1 / 36) and the on-hit knockdown chance (hook 52).
    let weapon_form = world.get::<EquippedWeapon>(aggressor).map(|weapon| weapon.base_form_id);
    let (damage, _critical) = resolve_critical_hit(world, aggressor, target, weapon_form, damage, sneak_attack, false);
    roll_knockdown(world, aggressor, target, weapon_form);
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
            power_attack,
            sneak_attack,
            bash_attack: false,
            // `block_held` is the *aggressor's* own Block state, snapshotted
            // above (#2976). Canonically `HitEvent::blocked` describes the
            // target's defense, but no producer models a target's own guard
            // yet — neither this player path nor `npc_combat_ai_system`'s
            // NPC strikes (#4324). Wiring the aggressor's own hold here at least makes the
            // field live and testable rather than a permanently-false
            // constant: swinging while holding Block now deals no damage
            // instead of costing the player nothing. `projectile` and
            // `bash_attack` stay `false` — no bash input exists;
            // `power_attack` is #8140's directional unarmed power attack;
            // `sneak_attack` is M65's (above).
            blocked: block_held,
            arrow: false,
            ignores_resistance,
        },
    );
    drop(events);
    // Ranger Takedown (`RangerTakedown` perk, hook 62): a backward unarmed power attack knocks the target
    // down through the existing `PushActorAway` ragdoll cycle. The other directional moves are the power
    // attack itself (`power_attack` above); Khan Trick's dirt stun and Legion Assault's extra knockback are
    // not modelled (`docs/engine/charal-fnv-fo3-ruleset.md`).
    if special_move == Some(byroredux_scripting::perk_entry_points::UnarmedSpecialMove::BackPowerAttack)
        && let Some(mut requests) = world.query_mut::<byroredux_scripting::obscript_more::PushActorRequest>()
    {
        requests.insert(
            target,
            byroredux_scripting::obscript_more::PushActorRequest { from: aggressor, force: RANGER_TAKEDOWN_FORCE },
        );
    }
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
                outcome: match special_move {
                    Some(move_) => format!("HitEvent queued from collider {collider_entity} ({})", move_.name()),
                    None => format!("HitEvent queued from collider {collider_entity}"),
                },
            },
        );
    }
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
/// (unset/undecoded) falls back to the flat baseline. The attacker's *Modify
/// Attack Speed* perks (FNV) divide it.
pub(crate) fn attack_cooldown_seconds(world: &World, aggressor: EntityId) -> f32 {
    let weapon_speed = world
        .get::<EquippedWeapon>(aggressor)
        .map(|weapon| weapon.speed)
        .filter(|&speed| speed > 0.0)
        .unwrap_or(1.0);
    let perks = byroredux_scripting::perk_entry_points::compose_attack_speed_mult(world, aggressor);
    let speed = weapon_speed * if perks.is_finite() && perks > 0.0 { perks } else { 1.0 };
    MELEE_COOLDOWN_SECONDS / speed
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