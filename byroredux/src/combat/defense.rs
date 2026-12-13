//! Combat defense: Block, Armor Rating, Damage Threshold, and installers.

use byroredux_core::character::{weapon_resistance_factor, ArmorRatingModel, BlockModel, BlockGuard};
use byroredux_core::ecs::components::{ActorValues, ActorVitals, EquipmentSlots, Inventory};
use byroredux_core::ecs::storage::{Component, EntityId};
use byroredux_core::ecs::{Resource, SparseSetStorage, World};
use byroredux_core::math::{Quat, Vec3};
use byroredux_plugin::esm::records::ItemKind;
use byroredux_plugin::esm::records::EsmIndex;
use std::collections::HashMap;

use crate::components::AnimationTarget;
use crate::interaction::{camera_ray, ActionState, InputAction};
use crate::systems::{PlayerEntity, PlayerMode};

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
        ItemKind::Armor { armor_rating_x100, .. } => Some(armor_rating_x100 as f32 / 100.0),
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

/// Install (or, for a game without armor-rating rules, remove) the
/// [`ArmorRatingModel`](byroredux_core::character::ArmorRatingModel) for a freshly loaded index, retuned by `fMaxArmorRating`.
pub(crate) fn install_armor_rating_model(world: &mut World, index: &EsmIndex) {
    match index.character_rules.armor_rating() {
        Some(model) => {
            world.insert_resource(model.with_gmst(|name| index.game_setting_float(name)));
        }
        None => {
            world.remove_resource::<ArmorRatingModel>();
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

/// Install (or, for a game without armor-rating rules, remove) the
/// [`ArmorRatingModel`](byroredux_core::character::ArmorRatingModel) for a freshly loaded index, retuned by `fMaxArmorRating`.
pub(crate) fn install_armor_rating_model(world: &mut World, index: &EsmIndex) {
    match index.character_rules.armor_rating() {
        Some(model) => {
            world.insert_resource(model.with_gmst(|name| index.game_setting_float(name)));
        }
        None => {
            world.remove_resource::<ArmorRatingModel>();
        }
    }
}

/// Install (or, for a game without fall damage, remove) the [`FallModel`](byroredux_core::character::FallModel) for a freshly
/// loaded index, retuned by the load order's `fJumpFall*` settings (#7056).
pub(crate) fn install_fall_model(world: &mut World, index: &EsmIndex) {
    match index.character_rules.fall() {
        Some(model) => {
            world.insert_resource(model.with_gmst(|name| index.game_setting_float(name)));
        }
        None => {
            world.remove_resource::<FallModel>();
        }
    }
}

/// Install (or, for a game without block rules, remove) the [`BlockModel`](byroredux_core::character::BlockModel) for a
/// freshly loaded index.
pub(crate) fn install_block_model(world: &mut World, index: &EsmIndex) {
    match index.character_rules.block() {
        Some(model) => {
            world.insert_resource(model.with_gmst(|name| index.game_setting_float(name)));
        }
        None => {
            world.remove_resource::<BlockModel>();
        }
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
    index: &EsmIndex,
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
            ItemKind::Armor { dt, .. } if dt > 0.0 => {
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