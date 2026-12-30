//! Fallout 3 / New Vegas critical hits and on-hit knockdown rolls (#8139).
//!
//! **Critical chance.** The GECK *Critical Hit Chance Formula* is
//! `PerkModifiers(ConditionPenalty * CritChanceActorValue * WeaponMultiplier) + VATSBonus`, with
//! `ConditionPenalty = fWeaponConditionCriticalChanceMult * WeaponCondition` (`0.1` × a weapon condition of 10
//! at 100 %), `CritChanceActorValue` the derived `CritChance` actor value (`fAVDCritLuckBase +
//! fAVDCritLuckMult × Luck`, plus its modifier layers — Finesse adds 5), and `WeaponMultiplier` the weapon's
//! `CRDT` Crit % Mult, divided by Attack Shots/Sec for an automatic weapon. `PerkModifiers` is *Calculate My
//! Critical Hit Chance* (FO3 / FNV hook 1) with the weapon on tab 1 and the target on tab 2. `VATSBonus` is
//! `fVATSCriticalChanceBonus` (`VatsModel::critical_chance_bonus`: 15 FO3 default, 5 in FNV) on a V.A.T.S. attack.
//! The target's *Modify Enemy Critical Hit Chance* (hook 36; the attacker's weapon on tab 1, the attacker on
//! tab 2) then modifies the chance (`Dream Crusher` ×0.5). The formula's source puts the VATS bonus after the
//! attacker's perk modifiers and says nothing about the defender hook's place, so this implementation applies
//! the defender hook after the bonus. A weapon whose Crit % Mult is 0 never critically hits (GECK *Weapons*,
//! "even for sneak attacks").
//!
//! **Critical damage.** A critical hit adds `PerkCritModifiers(CritDamage)` — the weapon's `CRDT` Critical Damage,
//! or for an unarmed hit `damage × fCombatUnarmedCritDamageMult` — through *Calculate My Critical Hit Damage*
//! (hook 2). A sneak attack already includes its guaranteed critical in [`crate::combat::sneak_strike`], so this
//! module only flags it and does not add a second bonus. The bonus is added before the damage funnel's defenses,
//! as the existing sneak critical is.
//!
//! **Knockdown.** *Knockdown Chance* (FNV hook 52) modifies a 0..1 chance over each weapon hit (`SuperSlam` sets
//! 0.15 for one-handed/unarmed and 0.30 for two-handed melee through its `IsWeaponInList` and
//! `GetWeaponAnimType` conditions; `And Stay Back`-style shotgun perks use the same hook). A successful roll
//! queues the existing `PushActorRequest` knockdown (`systems::knockdown`) against a non-player target with the
//! engine-policy force [`KNOCKDOWN_FORCE`]; no source gives a perk knockdown's force. Both rolls draw from the
//! session's deterministic `StoryManagerRng`, so a seed reproduces them.
//!
//! Limits: Fallout 3 / New Vegas only; the critical effect spell/actor effect on a `CRDT` is not applied; the
//! critical bonus's separate DR bypass is not modelled; only the attack paths that call this module roll
//! (player melee, projectiles, NPC melee AI and V.A.T.S.); explosions and scripted trap hits do not.

use byroredux_core::character::VatsModel;
use byroredux_core::ecs::components::{ActorVitals, Dead, EquippedWeapon, Inventory};
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::World;
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::esm::records::{EsmIndex, ItemKind};

use crate::systems::PlayerEntity;

/// `fWeaponConditionCriticalChanceMult` fallback (GECK default) — at full condition, `0.1 × 10 = 1`.
const DEFAULT_WEAPON_CONDITION_CRIT_MULT: f32 = 0.1;
/// The GECK's `WeaponCondition`: 10 at 100 % condition, 5 at 50 %.
const FULL_WEAPON_CONDITION: f32 = 10.0;
/// `fCombatUnarmedCritDamageMult` fallback (GECK default; both Fallout masters author 1.0).
const DEFAULT_UNARMED_CRIT_DAMAGE_MULT: f32 = 0.5;
/// The push speed (BU/s) a hook-52 knockdown gives its ragdoll. No source gives one for the perk; this matches
/// the engine's mid-range `PushActorAway` force and stays under `fKnockbackForceMax` (512 in the masters).
const KNOCKDOWN_FORCE: f32 = 100.0;

fn loaded_index(world: &World) -> Option<std::sync::Arc<EsmIndex>> {
    world
        .try_resource::<crate::components::LoadedCellIndex>()
        .map(|index| index.0.clone())
}

/// The weapon's condition fraction (1.0 when the actor wields no matching stack or carries no inventory).
fn weapon_condition_fraction(world: &World, actor: EntityId, weapon: u32) -> f32 {
    let equipped = world.get::<EquippedWeapon>(actor).map(|equipped| *equipped);
    let Some(equipped) = equipped.filter(|equipped| equipped.base_form_id == weapon) else {
        return 1.0;
    };
    let stack = world
        .get::<Inventory>(actor)
        .and_then(|inventory| inventory.get(equipped.inventory_index).copied());
    stack.map_or(1.0, |stack| crate::item_condition::stack_condition_fraction(world, &stack))
}

/// The attacker's critical hit chance in percent against `target` with `weapon_form`, 0 on a non-FO3/FNV load
/// order or a non-weapon/zero-crit-multiplier weapon. `vats` adds `fVATSCriticalChanceBonus`.
pub(crate) fn critical_hit_chance(
    world: &World,
    attacker: EntityId,
    target: EntityId,
    weapon_form: Option<u32>,
    vats: bool,
) -> f32 {
    let Some(index) = loaded_index(world) else {
        return 0.0;
    };
    if index.game != GameKind::Fallout3NV {
        return 0.0;
    }
    let crit_actor_value = index
        .actor_value_form_id("CritChance")
        .map(|avif| {
            byroredux_scripting::condition::actor_value_view(
                world,
                attacker,
                avif,
                byroredux_scripting::condition::ActorValueView::Current,
            )
        })
        .unwrap_or(0.0)
        .max(0.0);
    let (condition_penalty, weapon_multiplier) = match weapon_form {
        Some(weapon) => {
            let Some(ItemKind::Weapon { crit_mult, attack, .. }) = index.items.get(&weapon).map(|item| &item.kind) else {
                return 0.0;
            };
            if !crit_mult.is_finite() || *crit_mult <= 0.0 {
                return 0.0;
            }
            let mut multiplier = *crit_mult;
            if let Some(attack) = attack
                && attack.automatic
                && attack.shots_per_sec.is_finite()
                && attack.shots_per_sec > 0.0
            {
                multiplier /= attack.shots_per_sec;
            }
            let condition_setting = index
                .game_setting_float("fWeaponConditionCriticalChanceMult")
                .filter(|value| value.is_finite() && *value >= 0.0)
                .unwrap_or(DEFAULT_WEAPON_CONDITION_CRIT_MULT);
            let condition = weapon_condition_fraction(world, attacker, weapon).clamp(0.0, 1.0);
            ((condition_setting * FULL_WEAPON_CONDITION * condition).max(0.0), multiplier.max(0.0))
        }
        None => (1.0, 1.0),
    };
    let base = (condition_penalty * crit_actor_value * weapon_multiplier).max(0.0);
    let attacker_modified = byroredux_scripting::perk_entry_points::compose_critical_chance(
        world,
        attacker,
        target,
        weapon_form,
        base,
    );
    let vats_bonus = if vats {
        world
            .try_resource::<VatsModel>()
            .map_or(0.0, |model| model.critical_chance_bonus.max(0.0))
    } else {
        0.0
    };
    let with_vats = (attacker_modified + vats_bonus).clamp(0.0, 100.0);
    byroredux_scripting::perk_entry_points::compose_enemy_critical_hit_chance(
        world,
        target,
        attacker,
        weapon_form,
        with_vats,
    )
}

/// Resolve one hit's critical roll: returns `(damage including the critical bonus, was_critical)`.
///
/// `already_sneak` marks a sneak attack whose guaranteed critical is already in `damage` (SNK-ATK-003): it is
/// flagged critical when the weapon allows criticals and no second bonus is added. The roll draws from
/// `StoryManagerRng` (`unit_inclusive() * 100 < chance`); without an RNG only a 100 % chance or a sneak critical
/// succeeds. Non-FO3/FNV load orders leave the hit unchanged.
pub(crate) fn resolve_critical_hit(
    world: &World,
    attacker: EntityId,
    target: EntityId,
    weapon_form: Option<u32>,
    damage: f32,
    already_sneak: bool,
    vats: bool,
) -> (f32, bool) {
    let Some(index) = loaded_index(world) else {
        return (damage, false);
    };
    if index.game != GameKind::Fallout3NV || !damage.is_finite() || damage <= 0.0 {
        return (damage, false);
    }
    let weapon = weapon_form.and_then(|form| match index.items.get(&form).map(|item| &item.kind) {
        Some(ItemKind::Weapon { crit_mult, crit_damage, .. }) => Some((*crit_mult, *crit_damage)),
        _ => None,
    });
    if let Some((crit_mult, _)) = weapon
        && (!crit_mult.is_finite() || crit_mult <= 0.0)
    {
        return (damage, false);
    }
    let can_crit = weapon_form.is_none() || weapon.is_some();
    if already_sneak {
        return (damage, can_crit);
    }
    let chance = critical_hit_chance(world, attacker, target, weapon_form, vats);
    if !chance.is_finite() || chance <= 0.0 {
        return (damage, false);
    }
    let critical = chance >= 100.0 || {
        world
            .try_resource_mut::<byroredux_scripting::story_manager::StoryManagerRng>()
            .is_some_and(|mut rng| rng.unit_inclusive() * 100.0 < chance)
    };
    if !critical {
        return (damage, false);
    }
    let crit_damage = match (weapon_form, weapon) {
        (Some(_), Some((_, crit_damage))) => crit_damage.max(0.0),
        (None, _) => {
            let mult = index
                .game_setting_float("fCombatUnarmedCritDamageMult")
                .filter(|value| value.is_finite() && *value >= 0.0)
                .unwrap_or(DEFAULT_UNARMED_CRIT_DAMAGE_MULT);
            (damage * mult).max(0.0)
        }
        (Some(_), None) => 0.0,
    };
    let bonus = byroredux_scripting::perk_entry_points::compose_critical_damage_for_weapon(
        world, attacker, target, weapon_form, crit_damage,
    );
    let bonus = if bonus.is_finite() { bonus.max(0.0) } else { 0.0 };
    (damage + bonus, true)
}

/// Roll the on-hit *Knockdown Chance* (FNV hook 52) for an attack by `attacker` on `target` with `weapon_form`
/// and, on success, queue the existing `PushActorRequest` (force [`KNOCKDOWN_FORCE`]) for the target's knockdown.
/// The player is never a target (the ragdoll path has no player get-up); only a living actor is queued, and a
/// non-FO3/FNV load order ignores the hook.
pub(crate) fn roll_knockdown(world: &World, attacker: EntityId, target: EntityId, weapon_form: Option<u32>) {
    let Some(index) = loaded_index(world) else {
        return;
    };
    if index.game != GameKind::Fallout3NV
        || attacker == target
        || PlayerEntity::get(world) == Some(target)
        || world.has::<Dead>(target)
        || world.get::<ActorVitals>(target).is_none()
    {
        return;
    }
    let chance = byroredux_scripting::perk_entry_points::compose_knockdown_chance(world, attacker, weapon_form, 0.0);
    if !chance.is_finite() || chance <= 0.0 {
        return;
    }
    let knocked = chance >= 1.0 || {
        world
            .try_resource_mut::<byroredux_scripting::story_manager::StoryManagerRng>()
            .is_some_and(|mut rng| rng.unit_inclusive() < chance)
    };
    if !knocked {
        return;
    }
    if let Some(mut requests) = world.query_mut::<byroredux_scripting::obscript_more::PushActorRequest>() {
        requests.insert(
            target,
            byroredux_scripting::obscript_more::PushActorRequest { from: attacker, force: KNOCKDOWN_FORCE },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::character::{CharacterRulesProfile, Perks, VatsModel};
    use byroredux_core::ecs::components::{ActorValues, InventoryIndex, ItemStack};
    use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
    use byroredux_plugin::esm::records::common::CommonItemFields;
    use byroredux_plugin::esm::records::{
        AvifRecord, EsmIndex, GameSetting, ItemRecord, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord,
        SettingValue, WeaponAttack,
    };
    use byroredux_scripting::perk_entry_points::{fnv, install_perk_entry_points};

    const CRIT_AV: u32 = 0x2D3;
    const GUN: u32 = 0x500;
    const AUTO: u32 = 0x501;
    const ZERO_CRIT: u32 = 0x502;
    const CRIT_ADD: u32 = 0x600;
    const CRIT_MULT: u32 = 0x601;
    const DREAM_CRUSHER: u32 = 0x602;
    const SUPER_SLAM: u32 = 0x603;
    const BETTER_CRITICALS: u32 = 0x604;

    fn perk(form_id: u32, hook: u8, function: u8, value: f32) -> PerkRecord {
        PerkRecord {
            form_id,
            entries: vec![PerkEntry {
                rank: 0,
                priority: 0,
                body: PerkEntryBody::EntryPoint {
                    entry_point_index: hook,
                    function,
                    tab_count: 2,
                    param_type: 1,
                    function_data: PerkFunctionData::Float(value),
                    formatter: Vec::new(),
                    extra_flags: Vec::new(),
                    details: Default::default(),
                },
                condition_tabs: Vec::new(),
            }],
            ..Default::default()
        }
    }

    fn weapon(form_id: u32, crit_mult: f32, crit_damage: f32, automatic: bool, shots_per_sec: f32) -> ItemRecord {
        let mut kind = ItemKind::weapon_stub(10, 0);
        if let ItemKind::Weapon { crit_mult: cm, crit_damage: cd, attack, .. } = &mut kind {
            *cm = crit_mult;
            *cd = crit_damage;
            *attack = Some(WeaponAttack {
                animation: 32,
                automatic,
                long_burst: false,
                animation_mult: 1.0,
                attack_mult: 1.0,
                shots_per_sec,
            });
        }
        ItemRecord {
            form_id,
            common: CommonItemFields { editor_id: format!("Weapon{form_id:X}"), ..Default::default() },
            kind,
        }
    }

    fn fixture(owned: &[(u32, u8)]) -> (World, EntityId, EntityId) {
        let mut index = EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        index.actor_values.insert(
            CRIT_AV,
            AvifRecord { form_id: CRIT_AV, editor_id: "AVCritChance".into(), ..Default::default() },
        );
        index.items.insert(GUN, weapon(GUN, 1.0, 20.0, false, 0.0));
        index.items.insert(AUTO, weapon(AUTO, 1.0, 20.0, true, 8.0));
        index.items.insert(ZERO_CRIT, weapon(ZERO_CRIT, 0.0, 20.0, false, 0.0));
        index.insert_game_setting(GameSetting {
            form_id: 0x9100,
            editor_id: "fCombatUnarmedCritDamageMult".into(),
            value: SettingValue::Float(1.0),
        });
        for p in [
            perk(CRIT_ADD, fnv::CALCULATE_MY_CRITICAL_HIT_CHANCE, 2, 10.0),
            perk(CRIT_MULT, fnv::CALCULATE_MY_CRITICAL_HIT_CHANCE, 3, 1.5),
            perk(DREAM_CRUSHER, fnv::MODIFY_ENEMY_CRITICAL_HIT_CHANCE, 3, 0.5),
            perk(SUPER_SLAM, fnv::KNOCKDOWN_CHANCE, 1, 1.0),
            perk(BETTER_CRITICALS, fnv::CALCULATE_MY_CRITICAL_HIT_DAMAGE, 3, 1.5),
        ] {
            index.perks.insert(p.form_id, p);
        }
        let index = std::sync::Arc::new(index);
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<ActorValues>();
        world.register::<Perks>();
        world.register::<EquippedWeapon>();
        world.register::<Inventory>();
        world.register::<Dead>();
        world.register::<ActorVitals>();
        world.insert_resource(crate::components::LoadedCellIndex::from_arc(index.clone()));
        world.insert_resource(byroredux_scripting::ActorValueNames::from_index(&index));
        world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Fallout3NV));
        world.insert_resource(VatsModel::FALLOUT_NV);
        world.insert_resource(byroredux_scripting::story_manager::StoryManagerRng { state: 0x5EED });
        world.insert_resource(byroredux_core::ecs::resources::ItemInstancePool::default());
        install_perk_entry_points(&mut world, &index);
        let attacker = world.spawn();
        let mut perks = Perks::default();
        for &(perk, rank) in owned {
            perks.set_rank(perk, rank);
        }
        world.insert(attacker, perks);
        world.insert(attacker, ActorValues::from_pairs([(CRIT_AV, 10.0)]));
        world.insert(attacker, Inventory::new());
        world.insert(
            attacker,
            EquippedWeapon {
                inventory_index: InventoryIndex(0),
                base_form_id: GUN,
                damage: 10.0,
                reach: 0.0,
                speed: 0.0,
            },
        );
        let target = world.spawn();
        world.insert(target, ActorValues::from_pairs([(0x2D4, 100.0)]));
        world.insert(target, ActorVitals { health: 0x2D4 });
        (world, attacker, target)
    }

    fn set_perk(world: &mut World, actor: EntityId, perk: u32, rank: u8) {
        let mut perks = world.get::<Perks>(actor).map(|p| p.clone()).unwrap_or_default();
        perks.set_rank(perk, rank);
        world.insert(actor, perks);
    }

    #[test]
    fn critical_chance_follows_the_geck_formula_and_the_weapon_hooks() {
        let (world, attacker, target) = fixture(&[]);
        assert!((critical_hit_chance(&world, attacker, target, Some(GUN), false) - 10.0).abs() < 1e-4);
        assert!((critical_hit_chance(&world, attacker, target, Some(AUTO), false) - 1.25).abs() < 1e-4, "automatic divides by 8 shots/s");
        assert_eq!(critical_hit_chance(&world, attacker, target, Some(ZERO_CRIT), false), 0.0);
        assert!((critical_hit_chance(&world, attacker, target, Some(GUN), true) - 15.0).abs() < 1e-4, "FNV VATS bonus +5");

        let (world, attacker, target) = fixture(&[(CRIT_ADD, 1)]);
        assert!((critical_hit_chance(&world, attacker, target, Some(GUN), false) - 20.0).abs() < 1e-4);
        let (world, attacker, target) = fixture(&[(CRIT_MULT, 1)]);
        assert!((critical_hit_chance(&world, attacker, target, Some(GUN), false) - 15.0).abs() < 1e-4);
        let (mut world, attacker, target) = fixture(&[]);
        set_perk(&mut world, target, DREAM_CRUSHER, 1);
        assert!((critical_hit_chance(&world, attacker, target, Some(GUN), false) - 5.0).abs() < 1e-4, "Dream Crusher halves");
        assert!((critical_hit_chance(&world, attacker, target, Some(GUN), true) - 7.5).abs() < 1e-4, "VATS bonus then Dream Crusher");

        // A half-condition weapon carries half the condition penalty (`fWeaponConditionCriticalChanceMult * 10 * 0.5`).
        let (mut world, attacker, target) = fixture(&[]);
        let id = world
            .try_resource_mut::<ItemInstancePool>()
            .map(|mut pool| pool.allocate(ItemInstance { condition: Some(0.5), ..Default::default() }))
            .expect("the pool is registered");
        let mut inventory = Inventory::new();
        inventory.push(ItemStack { base_form_id: GUN, count: 1, instance: Some(id) });
        world.insert(attacker, inventory);
        assert!((critical_hit_chance(&world, attacker, target, Some(GUN), false) - 5.0).abs() < 1e-4);
    }

    #[test]
    fn a_critical_hit_adds_the_weapons_critical_damage_and_hook_2() {
        let (mut world, attacker, target) = fixture(&[]);
        // A guaranteed roll: the crit chance is 10%, so force 100 through a high CritChance actor value.
        world.get_mut::<ActorValues>(attacker).unwrap().set_base(CRIT_AV, 100.0);
        let (damage, critical) = resolve_critical_hit(&world, attacker, target, Some(GUN), 10.0, false, false);
        assert!(critical);
        assert!((damage - 30.0).abs() < 1e-4, "10 + 20 critical damage: {damage}");

        let (mut world, attacker, target) = fixture(&[(BETTER_CRITICALS, 1)]);
        world.get_mut::<ActorValues>(attacker).unwrap().set_base(CRIT_AV, 100.0);
        let (damage, critical) = resolve_critical_hit(&world, attacker, target, Some(GUN), 10.0, false, false);
        assert!(critical);
        assert!((damage - 40.0).abs() < 1e-4, "Better Criticals ×1.5 on 20: {damage}");

        let (mut world, attacker, target) = fixture(&[(SUPER_SLAM, 1)]);
        world.get_mut::<ActorValues>(attacker).unwrap().set_base(CRIT_AV, 100.0);
        // Unarmed: no weapon, the damage x fCombatUnarmedCritDamageMult (1.0) is the critical base.
        assert_eq!(resolve_critical_hit(&world, attacker, target, None, 10.0, false, false), (20.0, true));
        // A sneak attack's critical is already in the damage; it is flagged, never doubled.
        assert_eq!(resolve_critical_hit(&world, attacker, target, Some(GUN), 10.0, true, false), (10.0, true));
        assert_eq!(resolve_critical_hit(&world, attacker, target, Some(ZERO_CRIT), 10.0, true, false), (10.0, false));
        // Zero Crit % Mult never crits, even with a 100% chance.
        assert_eq!(resolve_critical_hit(&world, attacker, target, Some(ZERO_CRIT), 10.0, false, false), (10.0, false));
    }

    #[test]
    fn knockdown_queues_a_push_request_for_a_living_non_player_target() {
        let (world, attacker, target) = fixture(&[(SUPER_SLAM, 1)]);
        roll_knockdown(&world, attacker, target, Some(GUN));
        let request = world
            .get::<byroredux_scripting::obscript_more::PushActorRequest>(target)
            .map(|request| (request.from, request.force));
        assert_eq!(request, Some((attacker, 100.0)));

        let (world, attacker, target) = fixture(&[]);
        roll_knockdown(&world, attacker, target, Some(GUN));
        assert!(world.get::<byroredux_scripting::obscript_more::PushActorRequest>(target).is_none());

        // The player is never queued for the ragdoll knockdown path.
        let (mut world, attacker, target) = fixture(&[(SUPER_SLAM, 1)]);
        world.insert_resource(PlayerEntity(Some(target)));
        roll_knockdown(&world, attacker, target, Some(GUN));
        assert!(world.get::<byroredux_scripting::obscript_more::PushActorRequest>(target).is_none());

        // A dead target is not queued either.
        let (mut world, attacker, target) = fixture(&[(SUPER_SLAM, 1)]);
        world.insert(target, Dead);
        roll_knockdown(&world, attacker, target, Some(GUN));
        assert!(world.get::<byroredux_scripting::obscript_more::PushActorRequest>(target).is_none());
    }
}
