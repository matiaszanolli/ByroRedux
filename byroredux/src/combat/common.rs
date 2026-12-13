//! Shared combat utilities used by both damage and defense systems.

use byroredux_core::character::{weapon_resistance_factor, ArmorRatingModel, BlockModel, BlockGuard};
use byroredux_core::ecs::components::{ActorValues, ActorVitals, CreatureAttack, Dead, EquippedWeapon};
use byroredux_core::ecs::storage::{Component, EntityId};
use byroredux_core::ecs::{Resource, SparseSetStorage, World};
use byroredux_core::math::{Quat, Vec3};
use byroredux_plugin::esm::records::ItemKind;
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
pub(crate) fn install_armor_rating_model(world: &mut World, index: &byroredux_plugin::esm::records::EsmIndex) {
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