//! Combat damage: HitEvent → Health damage → death transition.

use byroredux_core::animation::AnimationPlayer;
use byroredux_core::character::{CharacterLevel, CharacterRuleset, DerivedOutput, DerivedScope, MeleeDamageConfig};
use byroredux_core::ecs::components::{
    ActorValues, ActorVitals, CreatureAttack, Dead, EquippedWeapon,
};
use byroredux_core::ecs::storage::{Component, EntityId};
use byroredux_core::ecs::{Resource, SparseSetStorage, World};
use byroredux_core::math::{Quat, Vec3};
use std::collections::HashMap;

use crate::components::AnimationTarget;
use crate::interaction::{camera_ray, ActionState, InputAction};
use crate::systems::{PlayerEntity, PlayerMode};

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

/// Resolve the actor root from a collider entity.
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

/// The `WEAP` animation type of `aggressor`'s equipped weapon, from its record: `None` with no weapon, no
/// loaded index or no record. Tells a melee weapon from a gun and hand to hand (GAME-2, VATS-LIMB-011).
fn equipped_weapon_anim_type(world: &World, aggressor: EntityId) -> Option<u8> {
    let weapon = world.get::<EquippedWeapon>(aggressor).map(|weapon| weapon.base_form_id)?;
    world.try_resource::<crate::components::LoadedCellIndex>().and_then(|index| match &index.items.get(&weapon)?.kind {
        byroredux_plugin::esm::records::ItemKind::Weapon { anim_type, .. } => Some(*anim_type),
        _ => None,
    })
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
        // #7054 — the target's own guard can stop a share of the hit.
        // Oblivion's armor rating and Resist Normal Weapons (the weapon-damage formula's last two terms).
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

/// Apply `damage` to `target`'s health. Returns `(before, after)` or `None` if `target` lacks `ActorValues`.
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

/// The player's damage dealt to each actor still standing, for the kill
/// experience share. Session state, `NOT_SAVED_BY_DESIGN`.
#[derive(Debug, Default)]
pub(crate) struct PlayerDamageDealt(pub HashMap<EntityId, f32>);

impl Resource for PlayerDamageDealt {}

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

/// #7935 — the creature template `list` puts on `actor`: the outermost list on the way
/// from `list` down to the actor that authors one (#7935). The nesting order is
/// an engine choice; no `Oblivion.esm` list gives one actor two answers.
pub fn leveled_actor_template(list: u32, actor: u32, index: &EsmIndex) -> Option<u32> {
    fn walk(list: u32, actor: u32, index: &EsmIndex, depth: u32) -> Option<Option<u32>> {
        let list = index.leveled_creatures.get(&list).or_else(|| index.leveled_npcs.get(&list))?;
        list.entries.iter().find_map(|entry| {
            let below = if entry.form_id == actor {
                None
            } else if depth + 1 < LVLI_MAX_DEPTH {
                walk(entry.form_id, actor, index, depth + 1)?
            } else {
                return None;
            };
            Some(list.creature_template.or(below))
        })
    }
    walk(list, actor, index, 0).flatten()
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

/// Base damage from the equipped weapon, or the creature's authored attack, or the flat unarmed baseline.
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