//! M47.2 perk entry-point composition against the shipped FalloutNV.esm: the
//! vanilla perks the composer's rules were derived from, composed end to end
//! (`parse_esm` → [`install_perk_entry_points`] → [`compose_entry_point`]).
//!
//! **Opt-in / `#[ignore]`d** — needs FalloutNV.esm on disk:
//! ```bash
//! cargo test -p byroredux-scripting --test perk_entry_points_real_data -- --ignored
//! ```
//! Skips gracefully (passing) when the game data isn't present.

use std::path::PathBuf;

use byroredux_core::character::{PerkEntryPointDialect, Perks};
use byroredux_core::ecs::components::{ActorValues, EquippedWeapon, InventoryIndex};
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::world::World;
use byroredux_plugin::esm::records::{EsmIndex, PerkEntryBody, PerkFunctionData};
use byroredux_plugin::esm::test_paths;
use byroredux_scripting::condition::is_modeled;
use byroredux_scripting::perk_entry_points::{
    hook, HookState,

    compose_damage_threshold, compose_entry_point, compose_entry_point_traced, compose_outgoing_damage, compose_sneak_attack_mult, fnv,
    install_perk_entry_points, PerkEntryTable,
};

mod common;

fn fnv_index() -> Option<EsmIndex> {
    let dir = std::env::var(test_paths::FNV_ENV).unwrap_or_else(|_| test_paths::FNV_DEFAULT.into());
    let bytes = std::fs::read(PathBuf::from(dir).join("FalloutNV.esm")).ok()?;
    byroredux_plugin::esm::parse_esm(&bytes).ok()
}

fn fo4_index() -> Option<EsmIndex> {
    let bytes = std::fs::read(test_paths::fo4_data_dir().join("Fallout4.esm")).ok()?;
    byroredux_plugin::esm::parse_esm(&bytes).ok()
}

/// An effect of the base effect `mgef` running on an actor, with nothing else about it set.
fn marker_effect(mgef: u32) -> byroredux_scripting::magic_effects::ActiveEffect {
    byroredux_scripting::magic_effects::ActiveEffect {
        source: 0,
        mgef,
        caster: 0,
        script: 0,
        duration: 60.0,
        indefinite: false,
        elapsed: 0.0,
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

fn actor_with(index: &EsmIndex, owned: &[(u32, u8)]) -> (World, byroredux_core::ecs::storage::EntityId) {
    let mut world = World::new();
    byroredux_scripting::register(&mut world);
    world.register::<Perks>();
    install_perk_entry_points(&mut world, index);
    let actor = world.spawn();
    let mut perks = Perks::default();
    for &(perk, rank) in owned {
        perks.set_rank(perk, rank);
    }
    world.insert(actor, perks);
    (world, actor)
}

#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn vanilla_fnv_perks_compose_as_their_descriptions_say() {
    let Some(index) = fnv_index() else {
        common::require_or_skip("FalloutNV.esm", &"fnv_index()");
        eprintln!("SKIP: FalloutNV.esm not found");
        return;
    };
    const BLOODY_MESS: u32 = 0x94EBA; // "5% extra damage with all weapons"
    const EDUCATED: u32 = 0x31DD8; // "two more skill points every level"
    const DEMOLITION_EXPERT: u32 = 0x31DAB; // ×1.2 / ×1.4 / ×1.6 explosive damage
    const SWIFT_LEARNER: u32 = 0x31DD3; // +10% / 20% / 30% experience

    let id = |editor_id: &str| {
        index
            .perks
            .values()
            .find(|perk| perk.editor_id == editor_id)
            .unwrap_or_else(|| panic!("{editor_id} is a vanilla FNV perk"))
            .form_id
    };
    assert_eq!(id("BloodyMess"), BLOODY_MESS);
    assert_eq!(id("Educated"), EDUCATED);
    assert_eq!(id("DemolitionExpert"), DEMOLITION_EXPERT);
    assert_eq!(id("SwiftLearner"), SWIFT_LEARNER);
    let weapon_handling = id("WeaponHandling"); // −2 weapon Strength requirement

    let (world, actor) = actor_with(&index, &[(BLOODY_MESS, 1)]);
    let damage = compose_entry_point(&world, actor, fnv::CALCULATE_WEAPON_DAMAGE, 100.0, &[]);
    assert!((damage - 105.0).abs() < 1e-3, "Bloody Mess: {damage}");

    let (world, actor) = actor_with(&index, &[(EDUCATED, 1)]);
    let points = compose_entry_point(&world, actor, fnv::ADJUST_GAINED_SKILL_POINTS, 15.0, &[]);
    assert_eq!(points, 17.0, "Educated");

    // Demolition Expert's multiplier is conditioned on the weapon being an
    // explosive: with no weapon subject supplied it must NOT fire, at any rank.
    for rank in 1..=3u8 {
        let (world, actor) = actor_with(&index, &[(DEMOLITION_EXPERT, rank)]);
        let out = compose_entry_point(&world, actor, fnv::CALCULATE_WEAPON_DAMAGE, 50.0, &[]);
        assert_eq!(out, 50.0, "rank {rank}: a weapon-conditioned entry with no weapon");
    }

    for (rank, factor) in [(1u8, 1.1f32), (2, 1.2), (3, 1.3)] {
        let (world, actor) = actor_with(&index, &[(SWIFT_LEARNER, rank)]);
        let xp = compose_entry_point(&world, actor, fnv::ADJUST_EXPERIENCE_POINTS, 100.0, &[]);
        assert!((xp - 100.0 * factor).abs() < 1e-3, "Swift Learner rank {rank}: {xp}");
    }

    // Weapon Handling: function 1 on the subtract hook 53.
    let (world, actor) = actor_with(&index, &[(weapon_handling, 1)]);
    let trace = compose_entry_point_traced(&world, actor, 53, 7.0, &[None]);
    assert_eq!(trace.value, 5.0, "Weapon Handling: {trace:?}");
}

/// A world for a real load order, with what the conditions read: the game, the form lists, and actors.
fn combat_world(index: &EsmIndex, owned: &[(u32, u8)]) -> (World, EntityId, EntityId) {
    let (mut world, owner) = actor_with(index, owned);
    world.insert_resource(byroredux_scripting::ScriptGame(index.game));
    byroredux_scripting::form_lists::install_form_lists(&mut world, index);
    world.register::<EquippedWeapon>();
    world.register::<ActorValues>();
    world.insert(owner, ActorValues::default());
    let other = world.spawn();
    world.insert(other, ActorValues::default());
    (world, owner, other)
}

fn equip(world: &mut World, actor: EntityId, base_form_id: u32) {
    world.insert(actor, EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id, damage: 1.0, reach: 0.0, speed: 0.0 });
}

/// PERK-HOOK-014 on the real records: each of the seven wired hooks composes the value its perk describes.
#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn vanilla_fnv_perk_hook_014_entries_compose() {
    use byroredux_core::ecs::components::{EquipmentSlots, FormIdComponent, Inventory, ItemStack};
    use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
    use byroredux_plugin::esm::records::ItemKind;
    use byroredux_scripting::perk_entry_points::{
        compose_attack_speed_mult, compose_chem_duration, compose_critical_damage, compose_light_items_flag,
        compose_mine_trigger_chance, compose_radiation_consumed, compose_run_speed_mult,
    };
    let Some(index) = fnv_index() else {
        common::require_or_skip("FalloutNV.esm", &"fnv_index()");
        return;
    };
    let weapon_of_skill = |wanted: u32| {
        index
            .items
            .values()
            .filter(|item| matches!(item.kind, ItemKind::Weapon { skill_actor_value, .. } if skill_actor_value == Some(wanted)))
            .map(|item| item.form_id)
            .min()
            .unwrap_or_else(|| panic!("a vanilla weapon of skill {wanted}"))
    };
    const GUNS: u32 = 41;
    const MELEE: u32 = 38;
    let owned: Vec<(u32, u8)> = ["LightStep", "Chemist", "LeadBelly", "PackRat", "FastShot", "TravelLight", "Ninja"]
        .iter()
        .map(|name| (perk_id(&index, name), 1))
        .collect();
    let (mut world, owner, other) = combat_world(&index, &owned);
    let (mut bare, nobody, _) = combat_world(&index, &[]);
    // `GetDetected` reads the player by reference, and the sight test: nobody sees anybody here.
    let mut pool = FormIdPool::default();
    let player_pair = pool.intern(FormIdPair { plugin: PluginId::from_filename("FalloutNV.esm"), local: LocalFormId(1) });
    world.insert_resource(pool);
    world.register::<FormIdComponent>();
    world.insert(owner, FormIdComponent(player_pair));
    world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(owner));
    world.insert_resource(byroredux_scripting::SightQuery(|_, _, _| false));
    equip(&mut bare, nobody, weapon_of_skill(MELEE));
    let close = |out: f32, want: f32, what: &str| assert!((out - want).abs() < 1e-3, "{what}: {out}, want {want}");

    close(compose_mine_trigger_chance(&world, owner, other), 0.0, "Light Step");
    close(compose_mine_trigger_chance(&bare, nobody, nobody), 100.0, "no perk");
    close(compose_chem_duration(&world, owner, 240.0), 480.0, "Chemist");
    close(compose_radiation_consumed(&world, owner, 10.0), 5.0, "Lead Belly");
    assert!(compose_light_items_flag(&world, owner) && !compose_light_items_flag(&bare, nobody), "Pack Rat");

    equip(&mut world, owner, weapon_of_skill(GUNS));
    close(compose_attack_speed_mult(&world, owner), 1.2, "Fast Shot, a gun");
    close(compose_critical_damage(&world, owner, other, 20.0), 20.0, "Ninja, a gun");
    equip(&mut world, owner, weapon_of_skill(MELEE));
    close(compose_attack_speed_mult(&world, owner), 1.0, "Fast Shot, a melee weapon");
    close(compose_critical_damage(&world, owner, other, 20.0), 25.0, "Ninja, a melee weapon");

    // Travel Light: `GetEquipped` over the list of armor that is not light.
    const LISTED_ARMOR: u32 = 0x0012_51C9; // first entry of `NVTravelLightBadArmorList`
    world.register::<Inventory>();
    world.register::<EquipmentSlots>();
    let mut inventory = Inventory::new();
    inventory.items.push(ItemStack::new(LISTED_ARMOR, 1));
    world.insert(owner, inventory);
    let mut slots = EquipmentSlots::default();
    world.insert(owner, slots.clone());
    close(compose_run_speed_mult(&world, owner), 1.1, "Travel Light, no listed armor");
    slots.occupants[2] = Some(InventoryIndex(0));
    world.insert(owner, slots);
    close(compose_run_speed_mult(&world, owner), 1.0, "Travel Light, a listed armor");
}

/// #8144 on the real records: ComputerWhiz's Ignore Locked Terminal (20) and Infiltrator's Ignore
/// Broken Lock (32) compose as flags from the shipped masters' Set-to-1.0 entries.
#[test]
#[ignore = "needs FalloutNV.esm and Fallout3.esm on disk"]
fn vanilla_fnv_ignore_lock_hooks_compose() {
    for (master, dir) in [("FalloutNV.esm", test_paths::fnv_data_dir()), ("Fallout3.esm", test_paths::fo3_data_dir())] {
        let Some(index) = master_index(dir.join(master)) else {
            common::require_or_skip(master, &dir.join(master).display());
            continue;
        };
        let (world, actor) = actor_with(&index, &[(perk_id(&index, "ComputerWhiz"), 1), (perk_id(&index, "Infiltrator"), 1)]);
        assert!(byroredux_scripting::perk_entry_points::ignores_locked_terminal(&world, actor), "{master}: ComputerWhiz");
        assert!(byroredux_scripting::perk_entry_points::ignores_broken_lock(&world, actor), "{master}: Infiltrator");
        let (bare, actor) = actor_with(&index, &[]);
        assert!(!byroredux_scripting::perk_entry_points::ignores_locked_terminal(&bare, actor), "{master}: without the perk");
        assert!(!byroredux_scripting::perk_entry_points::ignores_broken_lock(&bare, actor), "{master}: without the perk");
    }
}

/// #8145 on the real records: ChemResistant's Multiply-0.5 entry on *Modify Addiction Chance* (23)
/// halves the chance the GECK *Addiction Formula* hands the hook.
#[test]
#[ignore = "needs FalloutNV.esm and Fallout3.esm on disk"]
fn vanilla_fnv_chem_resistant_halves_the_addiction_chance() {
    for (master, dir) in [("FalloutNV.esm", test_paths::fnv_data_dir()), ("Fallout3.esm", test_paths::fo3_data_dir())] {
        let Some(index) = master_index(dir.join(master)) else {
            common::require_or_skip(master, &dir.join(master).display());
            continue;
        };
        let (world, actor) = actor_with(&index, &[(perk_id(&index, "ChemResistant"), 1)]);
        let chance = byroredux_scripting::perk_entry_points::compose_addiction_chance(&world, actor, 0.2);
        assert!((chance - 0.1).abs() < 1e-6, "{master}: ChemResistant should halve 20% to 10%, got {chance}");
        let (bare, actor) = actor_with(&index, &[]);
        assert_eq!(
            byroredux_scripting::perk_entry_points::compose_addiction_chance(&bare, actor, 0.2),
            0.2,
            "{master}: without the perk"
        );
    }
}

/// #8142 on the real records: the FNV weapon-handling perks compose their weapon-tab hooks — Fast Shot /
/// Trigger Discipline on gun spread, Weapon Handling's subtract-2 Strength requirement, Rapid Reload,
/// QuickDraw and Run 'n Gun (whose GetWeaponAnimType == 4 condition the catalog now reads).
#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn vanilla_weapon_handling_hooks_compose() {
    use byroredux_plugin::esm::records::ItemKind;
    use byroredux_scripting::perk_entry_points::{
        compose_aiming_move_speed, compose_equip_speed, compose_gun_spread, compose_reload_speed,
        compose_weapon_strength_req,
    };
    let Some(index) = master_index(test_paths::fnv_data_dir().join("FalloutNV.esm")) else {
        common::require_or_skip("FalloutNV.esm", &"vanilla_weapon_handling_hooks_compose()");
        return;
    };
    let weapon_where = |label: &str, wanted_skill: u32, pistol: bool| {
        index
            .items
            .values()
            .filter(|item| {
                matches!(&item.kind, ItemKind::Weapon { skill_actor_value, anim_type, .. }
                    if *skill_actor_value == Some(wanted_skill) && (!pistol || matches!(*anim_type, 3 | 4)))
            })
            .map(|item| item.form_id)
            .min()
            .unwrap_or_else(|| panic!("a vanilla {label}"))
    };
    let gun = weapon_where("gun", 41, false);
    let pistol = weapon_where("one-handed gun", 41, true);
    let melee = weapon_where("melee weapon", 38, false);
    let check = |perk: &str, weapon: u32, expected: f32, what: &str, f: &dyn Fn(&World, EntityId, u32) -> f32| {
        let (mut world, actor, _) = combat_world(&index, &[(perk_id(&index, perk), 1)]);
        equip(&mut world, actor, weapon);
        let got = f(&world, actor, weapon);
        assert!((got - expected).abs() < 1e-4, "{perk} {what}: {got}, want {expected}");
        let (bare, actor, _) = combat_world(&index, &[]);
        let mut world = bare;
        equip(&mut world, actor, weapon);
        let base = f(&world, actor, weapon);
        assert_ne!(base, expected, "{perk} {what}: without the perk must differ");
    };
    // Hook 34: the two weapon-conditioned multipliers and the two hidden spread records.
    let spread = |world: &World, actor: EntityId, _weapon: u32| compose_gun_spread(world, actor, 10.0);
    check("FastShot", gun, 12.0, "Fast Shot ×1.2", &spread);
    check("TriggerDiscipline", gun, 8.0, "Trigger Discipline ×0.8", &spread);
    // The condition is on weapon skill 41/34, so a melee weapon leaves both untouched.
    let (mut world, actor, _) = combat_world(&index, &[(perk_id(&index, "FastShot"), 1)]);
    equip(&mut world, actor, melee);
    assert_eq!(compose_gun_spread(&world, actor, 10.0), 10.0, "Fast Shot is conditioned on guns / energy weapons");
    check("NVWeaponSpreadPenalty1", gun, 11.0, "Add 1.0", &spread);
    check("NVSteadyChemPerk", gun, 0.0, "Set 0.0", &spread);
    // Hook 53: Weapon Handling subtracts 2 from the requirement, floored at 0.
    let strength = |world: &World, actor: EntityId, _weapon: u32| compose_weapon_strength_req(world, actor, 7.0);
    check("WeaponHandling", gun, 5.0, "subtract 2", &strength);
    let (mut world, actor, _) = combat_world(&index, &[(perk_id(&index, "WeaponHandling"), 1)]);
    equip(&mut world, actor, gun);
    assert_eq!(compose_weapon_strength_req(&world, actor, 1.0), 0.0, "floored at zero");
    // Hooks 37, 38 and 54.
    let reload = |world: &World, actor: EntityId, _weapon: u32| compose_reload_speed(world, actor, 1.0);
    check("RapidReload", gun, 1.25, "×1.25", &reload);
    let equip_speed = |world: &World, actor: EntityId, _weapon: u32| compose_equip_speed(world, actor, 1.0);
    check("QuickDraw", gun, 1.5, "×1.5", &equip_speed);
    let aim = |world: &World, actor: EntityId, _weapon: u32| compose_aiming_move_speed(world, actor, 1.0);
    check("RunNGun", pistol, 2.0, "×2.0 on a one-handed gun", &aim);
}

/// #8143 on the real records: HeaveHo and LooseCannon compose Modify Throwing Velocity (59), and
/// SplashDamage composes Adjust Explosion Radius (72). LooseCannon's `IsInList` condition fires only for
/// the weapons in `PerkLooseCannonWeapons`.
#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn vanilla_throwing_and_explosion_hooks_compose() {
    use byroredux_scripting::perk_entry_points::{compose_explosion_radius, compose_throwing_velocity};
    let Some(index) = master_index(test_paths::fnv_data_dir().join("FalloutNV.esm")) else {
        common::require_or_skip("FalloutNV.esm", &"vanilla_throwing_and_explosion_hooks_compose()");
        return;
    };
    let weapon_named = |name: &str| {
        index
            .items
            .values()
            .find(|item| item.common.editor_id == name)
            .unwrap_or_else(|| panic!("a vanilla weapon {name}"))
            .form_id
    };
    let grenade = weapon_named("WeapGrenadeFrag");
    let not_listed = weapon_named("WeapNVGrenadeIncendiary");

    let (mut world, actor, _) = combat_world(&index, &[(perk_id(&index, "HeaveHo"), 1)]);
    equip(&mut world, actor, grenade);
    assert!((compose_throwing_velocity(&world, actor, 1200.0) - 1800.0).abs() < 1e-3, "HeaveHo ×1.5");
    let (bare, actor, _) = combat_world(&index, &[]);
    let mut world = bare;
    equip(&mut world, actor, grenade);
    assert!((compose_throwing_velocity(&world, actor, 1200.0) - 1200.0).abs() < 1e-3, "without HeaveHo");

    let (mut world, actor, _) = combat_world(&index, &[(perk_id(&index, "LooseCannon"), 1)]);
    equip(&mut world, actor, grenade);
    assert!((compose_throwing_velocity(&world, actor, 1200.0) - 900.0).abs() < 1e-3, "LooseCannon ×0.75");
    equip(&mut world, actor, not_listed);
    assert!(
        (compose_throwing_velocity(&world, actor, 1200.0) - 1200.0).abs() < 1e-3,
        "LooseCannon skips a weapon outside PerkLooseCannonWeapons"
    );

    let (world, actor, _) = combat_world(&index, &[(perk_id(&index, "SplashDamage"), 1)]);
    assert!((compose_explosion_radius(&world, actor, Some(grenade), 900.0) - 1125.0).abs() < 1e-3, "SplashDamage ×1.25");
    let (world, actor, _) = combat_world(&index, &[]);
    assert!((compose_explosion_radius(&world, actor, Some(grenade), 900.0) - 900.0).abs() < 1e-3, "without SplashDamage");
}

/// #8139 on the real records: SetLasersForFunPerk, Ninja and LaserCommander compose Calculate My Critical
/// Hit Chance (1); Dream Crusher composes Modify Enemy Critical Hit Chance (36); SuperSlam composes Knockdown
/// Chance (52) for melee and unarmed weapons, not automatic melee or guns.
#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn vanilla_critical_and_knockdown_hooks_compose() {
    use byroredux_plugin::esm::records::ItemKind;
    use byroredux_scripting::perk_entry_points::{
        compose_critical_chance, compose_enemy_critical_hit_chance, compose_knockdown_chance,
    };
    let Some(index) = master_index(test_paths::fnv_data_dir().join("FalloutNV.esm")) else {
        common::require_or_skip("FalloutNV.esm", &"vanilla_critical_and_knockdown_hooks_compose()");
        return;
    };
    let weapon_named = |name: &str| {
        index
            .items
            .values()
            .find(|item| item.common.editor_id == name)
            .unwrap_or_else(|| panic!("a vanilla weapon {name}"))
            .form_id
    };
    let energy = weapon_named("WeapLaserRifle");
    let one_hand = weapon_named("WeapNVMachete");
    let two_hand = weapon_named("WeapSuperSledge");
    let automatic_melee = weapon_named("WeapRipper");
    let gun = index
        .items
        .values()
        .find(|item| matches!(&item.kind, ItemKind::Weapon { anim_type: 3, skill_actor_value: Some(41), .. }))
        .expect("a vanilla pistol")
        .form_id;

    // Hook 1: Set Lasers for Fun adds +2/+4 to Energy Weapons only.
    for (rank, want) in [(1u8, 12.0f32), (2, 14.0)] {
        let (mut world, actor, target) = combat_world(&index, &[(perk_id(&index, "SetLasersForFunPerk"), rank)]);
        assert!((compose_critical_chance(&world, actor, target, Some(energy), 10.0) - want).abs() < 1e-3, "rank {rank}: Energy Weapons");
        equip(&mut world, actor, energy);
        assert!((compose_critical_chance(&world, actor, target, Some(gun), 10.0) - 10.0).abs() < 1e-3, "rank {rank}: a gun");
    }
    // Ninja multiplies critical chance for melee/unarmed, not guns.
    let (world, actor, target) = combat_world(&index, &[(perk_id(&index, "Ninja"), 1)]);
    assert!((compose_critical_chance(&world, actor, target, Some(one_hand), 10.0) - 11.5).abs() < 1e-3, "Ninja ×1.15 melee");
    assert!((compose_critical_chance(&world, actor, target, Some(gun), 10.0) - 10.0).abs() < 1e-3, "Ninja leaves a gun");
    // Laser Commander adds +10 for its laser list.
    let (world, actor, target) = combat_world(&index, &[(perk_id(&index, "LaserCommander"), 1)]);
    assert!((compose_critical_chance(&world, actor, target, Some(energy), 10.0) - 20.0).abs() < 1e-3, "Laser Commander adds 10");
    assert!((compose_critical_chance(&world, actor, target, Some(gun), 10.0) - 10.0).abs() < 1e-3, "not a listed laser");

    // Hook 36: Dream Crusher halves the enemy's critical chance against the perk owner.
    let (world, defender, attacker) = combat_world(&index, &[(perk_id(&index, "MS03DreamCrusherPerk"), 1)]);
    assert!((compose_enemy_critical_hit_chance(&world, defender, attacker, Some(gun), 20.0) - 10.0).abs() < 1e-3, "Dream Crusher ×0.5");
    let (world, defender, attacker) = combat_world(&index, &[]);
    assert!((compose_enemy_critical_hit_chance(&world, defender, attacker, Some(gun), 20.0) - 20.0).abs() < 1e-3, "without Dream Crusher");

    // Hook 52: Super Slam's 15% / 30% is gated by IsWeaponInList and GetWeaponAnimType.
    let (mut world, actor, _) = combat_world(&index, &[(perk_id(&index, "SuperSlam"), 1)]);
    for (weapon, want, what) in [
        (one_hand, 0.15, "one-handed melee is 15%"),
        (two_hand, 0.30, "two-handed melee is 30%"),
        (automatic_melee, 0.0, "automatic melee is excluded"),
        (gun, 0.0, "a gun is not melee"),
    ] {
        equip(&mut world, actor, weapon);
        assert!((compose_knockdown_chance(&world, actor, Some(weapon), 0.0) - want).abs() < 1e-5, "{what}");
    }
}

/// #8141 on the real records: Mysterious Stranger (FO3 and FNV), Miss Fortune, Meltdown and Friendly Help
/// compose their vanilla VATS hooks.
#[test]
#[ignore = "needs FalloutNV.esm and Fallout3.esm on disk"]
fn vanilla_vats_helper_and_meltdown_hooks_compose() {
    use byroredux_scripting::perk_entry_points::{
        compose_has_meltdown, compose_miss_fortune, compose_mysterious_stranger, compose_vats_helper_chance,
    };
    for (master, dir) in [("Fallout3.esm", test_paths::fo3_data_dir()), ("FalloutNV.esm", test_paths::fnv_data_dir())] {
        let Some(index) = master_index(dir.join(master)) else {
            common::require_or_skip(master, &dir.join(master).display());
            continue;
        };
        let stranger = perk_id(&index, "MysteriousStranger");
        let (world, actor) = actor_with(&index, &[(stranger, 1)]);
        assert!(compose_mysterious_stranger(&world, actor), "{master}: Mysterious Stranger");
        let (bare, actor) = actor_with(&index, &[]);
        assert!(!compose_mysterious_stranger(&bare, actor), "{master}: without the perk");
        if master == "FalloutNV.esm" {
            assert_eq!(index.default_meltdown_explosion, Some(0x0007_078C), "DOBJ slot 24 is MinePlasmaExplosion");
            let fortune = perk_id(&index, "MissFortunePerk");
            let (world, actor) = actor_with(&index, &[(fortune, 1)]);
            assert!(compose_miss_fortune(&world, actor), "Miss Fortune");
            let melter = perk_id(&index, "Meltdown");
            let (world, actor) = actor_with(&index, &[(melter, 1)]);
            assert!(compose_has_meltdown(&world, actor), "Meltdown");
            let friendly = perk_id(&index, "VATSHelperChallengePerk");
            let (world, actor) = actor_with(&index, &[(friendly, 1)]);
            assert!((compose_vats_helper_chance(&world, actor, 0.1) - 0.2).abs() < 1e-5, "Friendly Help doubles");
            let (bare, actor) = actor_with(&index, &[]);
            assert!(!compose_miss_fortune(&bare, actor));
            assert!(!compose_has_meltdown(&bare, actor));
            assert!((compose_vats_helper_chance(&bare, actor, 0.1) - 0.1).abs() < 1e-6);
        }
    }
}

/// #8148 on the real records: Hand Loader (Guns) and Vigilant Recycler (Energy Weapons) double the
/// *Modify Chance for Ammo Item* (57) only for a weapon of their skill type.
#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn vanilla_hand_loader_and_vigilant_recycler_double_case_chance() {
    use byroredux_plugin::esm::records::ItemKind;
    use byroredux_scripting::perk_entry_points::compose_ammo_case_chance;
    let Some(index) = master_index(test_paths::fnv_data_dir().join("FalloutNV.esm")) else {
        common::require_or_skip("FalloutNV.esm", &"vanilla_hand_loader_and_vigilant_recycler_double_case_chance()");
        return;
    };
    let weapon_of_skill = |wanted: u32| {
        index
            .items
            .values()
            .filter(|item| matches!(item.kind, ItemKind::Weapon { skill_actor_value, .. } if skill_actor_value == Some(wanted)))
            .map(|item| item.form_id)
            .min()
            .unwrap_or_else(|| panic!("a vanilla weapon of skill {wanted}"))
    };
    let guns = weapon_of_skill(41);
    let energy = weapon_of_skill(34);
    for (name, matching, other) in [("HandLoader", guns, energy), ("VigilantRecycler", energy, guns)] {
        let (mut world, actor, _) = combat_world(&index, &[(perk_id(&index, name), 1)]);
        equip(&mut world, actor, matching);
        assert!((compose_ammo_case_chance(&world, actor, 25.0) - 50.0).abs() < 1e-4, "{name}: matching skill doubles");
        equip(&mut world, actor, other);
        assert_eq!(compose_ammo_case_chance(&world, actor, 25.0), 25.0, "{name}: other skill is not doubled");
    }
}

#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn vanilla_living_anatomy_gates_target_health() {
    use byroredux_scripting::perk_entry_points::compose_see_enemy_health;
    let Some(index) = master_index(test_paths::fnv_data_dir().join("FalloutNV.esm")) else {
        common::require_or_skip("FalloutNV.esm", &"vanilla_living_anatomy_gates_target_health()");
        return;
    };
    let (bare, player) = actor_with(&index, &[]);
    assert!(!compose_see_enemy_health(&bare, player));
    let (world, player) = actor_with(&index, &[(perk_id(&index, "LivingAnatomy"), 1)]);
    assert!(compose_see_enemy_health(&world, player));
}

/// #8147 on the real records: Jury Rigging's Set-1.0 *Has Jury Rigging* (48) flag composes true, and
/// *Modify Item Damage* (68) scales condition damage by the Maintenance perks and Built to Destroy.
#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn vanilla_jury_rigging_and_item_damage_perks_compose() {
    use byroredux_scripting::perk_entry_points::{compose_item_damage, compose_jury_rigging};
    let Some(index) = master_index(test_paths::fnv_data_dir().join("FalloutNV.esm")) else {
        common::require_or_skip("FalloutNV.esm", &"vanilla_jury_rigging_and_item_damage_perks_compose()");
        return;
    };
    let jury = perk_id(&index, "JuryRigging");
    let (world, actor) = actor_with(&index, &[(jury, 1)]);
    assert!(compose_jury_rigging(&world, actor));
    let (bare, actor) = actor_with(&index, &[]);
    assert!(!compose_jury_rigging(&bare, actor));
    for (name, factor) in [("FullMaintenance", 0.25f32), ("RegularMaintenance", 0.5), ("BuiltToDestroy", 1.15)] {
        let perk = perk_id(&index, name);
        let (world, actor) = actor_with(&index, &[(perk, 1)]);
        let damage = compose_item_damage(&world, actor, 0.2);
        assert!((damage - 0.2 * factor).abs() < 1e-5, "{name}: {damage}");
    }
}

/// #8146 on the real records: Comprehension's Add-1.0 entry on *Adjust Book Skill Points* (11) makes a
/// skill book's one-point base two, on both Fallout 3 and New Vegas.
#[test]
#[ignore = "needs FalloutNV.esm and Fallout3.esm on disk"]
fn vanilla_comprehension_adds_a_book_skill_point() {
    use byroredux_scripting::perk_entry_points::compose_book_skill_points;
    for (master, dir) in [("Fallout3.esm", test_paths::fo3_data_dir()), ("FalloutNV.esm", test_paths::fnv_data_dir())] {
        let Some(index) = master_index(dir.join(master)) else {
            common::require_or_skip(master, &dir.join(master).display());
            continue;
        };
        let comprehension = perk_id(&index, "Comprehension");
        let (world, actor) = actor_with(&index, &[(comprehension, 1)]);
        assert_eq!(compose_book_skill_points(&world, actor, 1.0), 2.0, "{master}: Comprehension adds one");
        let (bare, actor) = actor_with(&index, &[]);
        assert_eq!(compose_book_skill_points(&bare, actor, 1.0), 1.0, "{master}: without Comprehension");
    }
}

/// #8140 on the real records: the unarmed special moves' flag hooks compose from their vanilla perks —
/// Paralyzing Palm on both masters, and New Vegas's four learned moves (Legion Assault, Ranger Takedown,
/// Scribe Counter, Khan Trick's two lateral variants).
#[test]
#[ignore = "needs FalloutNV.esm and Fallout3.esm on disk"]
fn vanilla_unarmed_special_moves_compose_from_their_perks() {
    use byroredux_scripting::perk_entry_points::{
        compose_paralyzing_palm, compose_unarmed_special_move, UnarmedSpecialMove,
    };
    for (master, dir) in [("Fallout3.esm", test_paths::fo3_data_dir()), ("FalloutNV.esm", test_paths::fnv_data_dir())] {
        let Some(index) = master_index(dir.join(master)) else {
            common::require_or_skip(master, &dir.join(master).display());
            continue;
        };
        let paralyzing = perk_id(&index, "ParalyzingPalm");
        let (world, actor) = actor_with(&index, &[(paralyzing, 1)]);
        assert!(compose_paralyzing_palm(&world, actor), "{master}: ParalyzingPalm");
        let (bare, actor) = actor_with(&index, &[]);
        assert!(!compose_paralyzing_palm(&bare, actor), "{master}: without ParalyzingPalm");

        if master == "FalloutNV.esm" {
            for (name, moves) in [
                ("LegionAssault", &[UnarmedSpecialMove::ForwardPowerAttack][..]),
                ("RangerTakedown", &[UnarmedSpecialMove::BackPowerAttack][..]),
                ("ScribeCounter", &[UnarmedSpecialMove::CounterAttack][..]),
                ("KhanTrick", &[UnarmedSpecialMove::LeftPowerAttack, UnarmedSpecialMove::RightPowerAttack][..]),
            ] {
                let perk = perk_id(&index, name);
                let (world, actor) = actor_with(&index, &[(perk, 1)]);
                for &move_ in moves {
                    assert!(compose_unarmed_special_move(&world, actor, move_, None), "{master}: {name} grants {}", move_.name());
                }
                let (bare, actor) = actor_with(&index, &[]);
                assert!(!compose_unarmed_special_move(&bare, actor, moves[0], None), "{master}: {name} is not held");
            }
        }
    }
}

/// PERK-SUB-002 on the real records: each perk does what its description says, with the real weapons.
#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn vanilla_fnv_weapon_conditioned_perks_compose() {
    let Some(index) = fnv_index() else {
        common::require_or_skip("FalloutNV.esm", &"fnv_index()");
        eprintln!("SKIP: FalloutNV.esm not found");
        return;
    };
    let perk = |editor_id: &str| {
        index
            .perks
            .values()
            .find(|perk| perk.editor_id == editor_id)
            .unwrap_or_else(|| panic!("{editor_id} is a vanilla FNV perk"))
            .form_id
    };
    let weapon = |editor_id: &str| {
        index
            .items
            .values()
            .find(|item| item.common.editor_id == editor_id)
            .unwrap_or_else(|| panic!("{editor_id} is a vanilla FNV weapon"))
            .form_id
    };
    let (knife, pistol, grenade) = (weapon("WeapKnifeCombat"), weapon("Weap10mmPistol"), weapon("WeapGrenadeFrag"));
    let shotgun = weapon("WeapShotgunSawedOff");

    // Hook 58, the attacker's perks: "ignore" the target's DT.
    let (mut world, attacker, target) = combat_world(&index, &[(perk("PiercingStrike"), 1)]);
    equip(&mut world, attacker, knife);
    assert_eq!(compose_damage_threshold(&world, attacker, target, 20.0), 5.0, "Piercing Strike, melee");
    equip(&mut world, attacker, pistol);
    assert_eq!(compose_damage_threshold(&world, attacker, target, 20.0), 20.0, "Piercing Strike, a gun");
    let (world, puncher, target) = combat_world(&index, &[(perk("PiercingStrike"), 1)]);
    assert_eq!(compose_damage_threshold(&world, puncher, target, 20.0), 5.0, "Piercing Strike, bare hands");

    let (mut world, attacker, target) = combat_world(&index, &[(perk("ShotgunSurgeon"), 1)]);
    equip(&mut world, attacker, shotgun);
    assert_eq!(compose_damage_threshold(&world, attacker, target, 20.0), 10.0, "Shotgun Surgeon, a shotgun");
    equip(&mut world, attacker, pistol);
    assert_eq!(compose_damage_threshold(&world, attacker, target, 20.0), 20.0, "Shotgun Surgeon, a pistol");

    // Hook 56, the defender's perks: its Target tab tests the attack.
    let (mut world, defender, attacker) = combat_world(&index, &[(perk("Stonewall"), 1)]);
    equip(&mut world, attacker, knife);
    assert_eq!(compose_damage_threshold(&world, attacker, defender, 10.0), 15.0, "Stonewall, melee");
    equip(&mut world, attacker, pistol);
    assert_eq!(compose_damage_threshold(&world, attacker, defender, 10.0), 10.0, "Stonewall, a gun");
    let (mut world, defender, attacker) = combat_world(&index, &[(perk("HitTheDeck"), 1)]);
    equip(&mut world, attacker, grenade);
    assert_eq!(compose_damage_threshold(&world, attacker, defender, 10.0), 35.0, "Hit the Deck, explosive");
    equip(&mut world, attacker, knife);
    assert_eq!(compose_damage_threshold(&world, attacker, defender, 10.0), 10.0, "Hit the Deck, melee");

    // Hook 0, the weapon-damage hook.
    for (rank, factor) in [(1u8, 1.2f32), (2, 1.4), (3, 1.6)] {
        let (mut world, attacker, target) = combat_world(&index, &[(perk("DemolitionExpert"), rank)]);
        equip(&mut world, attacker, grenade);
        let out = compose_outgoing_damage(&world, attacker, target, 50.0);
        assert!((out - 50.0 * factor).abs() < 1e-3, "Demolition Expert rank {rank}: {out}");
        equip(&mut world, attacker, pistol);
        assert_eq!(compose_outgoing_damage(&world, attacker, target, 50.0), 50.0, "a gun, rank {rank}");
    }
}

/// M47.2 — the Damage Threshold hooks: Toughness (+3 / +6 DT, hook 56 on the
/// defender) raises the target's DT; Piercing Strike (hook 58 on the attacker)
/// is weapon-conditioned, so an attacker that is no actor has no weapon subject
/// and it does not fire. `vanilla_fnv_weapon_conditioned_perks_compose` has the
/// weapon cases.
#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn vanilla_fnv_damage_threshold_perks_compose() {
    let Some(index) = fnv_index() else {
        common::require_or_skip("FalloutNV.esm", &"fnv_index()");
        eprintln!("SKIP: FalloutNV.esm not found");
        return;
    };
    let id = |editor_id: &str| {
        index
            .perks
            .values()
            .find(|perk| perk.editor_id == editor_id)
            .unwrap_or_else(|| panic!("{editor_id} is a vanilla FNV perk"))
            .form_id
    };
    for (rank, dt) in [(1u8, 13.0f32), (2, 16.0)] {
        let (mut world, defender) = actor_with(&index, &[(id("Toughness"), rank)]);
        let attacker = world.spawn();
        let composed = compose_damage_threshold(&world, attacker, defender, 10.0);
        assert_eq!(composed, dt, "Toughness rank {rank}");
    }
    let (mut world, attacker) = actor_with(&index, &[(id("PiercingStrike"), 1)]);
    let defender = world.spawn();
    assert_eq!(compose_damage_threshold(&world, attacker, defender, 10.0), 10.0);
}

#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn the_fnv_table_is_populated() {
    let Some(index) = fnv_index() else {
        common::require_or_skip("FalloutNV.esm", &"fnv_index()");
        eprintln!("SKIP: FalloutNV.esm not found");
        return;
    };
    let mut world = World::new();
    let perks = install_perk_entry_points(&mut world, &index);
    // 176 PERK records, 143 entry-point entries: most carry value math.
    assert!(perks > 50, "{perks}");
}

fn master_index(path: PathBuf) -> Option<EsmIndex> {
    let bytes = std::fs::read(path).ok()?;
    byroredux_plugin::esm::parse_esm(&bytes).ok()
}

/// A combat world for a non-FNV load order: the game, the keyword table the weapon tab's `HasKeyword` reads, and
/// two actors (the owner and a target).
fn keyword_world(index: &EsmIndex, owned: &[(u32, u8)]) -> (World, EntityId, EntityId) {
    let (mut world, owner, other) = combat_world(index, owned);
    byroredux_scripting::keywords::install_keyword_table(&mut world, index);
    (world, owner, other)
}

/// The vanilla weapons that carry any of `keywords`, and one that carries none of them.
fn weapons_by_keywords(index: &EsmIndex, keywords: &[u32]) -> (u32, u32) {
    let mut forms: Vec<_> = index.items.values().filter(|item| matches!(item.kind, byroredux_plugin::esm::records::ItemKind::Weapon { .. })).collect();
    forms.sort_by_key(|item| item.form_id);
    let with = forms.iter().find(|item| item.common.keywords.iter().any(|k| keywords.contains(k))).expect("a vanilla weapon with the keyword");
    let without = forms
        .iter()
        .find(|item| !item.common.keywords.is_empty() && !item.common.keywords.iter().any(|k| keywords.contains(k)))
        .expect("a vanilla weapon without it");
    (with.form_id, without.form_id)
}

fn perk_id(index: &EsmIndex, editor_id: &str) -> u32 {
    index
        .perks
        .values()
        .find(|perk| perk.editor_id == editor_id)
        .unwrap_or_else(|| panic!("{editor_id} is a vanilla perk"))
        .form_id
}

/// PERK-DIA-001 / PERK-HOOK-010 on the real records (§7.2 A4, FO4 sibling): the Fallout 4 profile selects the FO4
/// dialect, and weapon-keyword multipliers on hook 35, named by record, double the damage of the weapons they name
/// and leave the others alone. `HeavyGunner05` requires keyword `0x4A0A3`; `Rifleman05` requires `0x4A0A1` and
/// carries `0x4A0A2` / `0x4A0A3` as exclusions (a weapon with `0x4A0A3` is the heavy gunner's, not the rifleman's).
#[test]
#[ignore = "needs Fallout4.esm on disk"]
fn vanilla_fo4_weapon_damage_perks_compose() {
    let Some(index) = master_index(test_paths::fo4_esm()) else {
        common::require_or_skip("Fallout4.esm", &test_paths::fo4_esm().display());
        return;
    };
    let weapons = || {
        let mut forms: Vec<_> = index
            .items
            .values()
            .filter(|item| matches!(item.kind, byroredux_plugin::esm::records::ItemKind::Weapon { .. }))
            .collect();
        forms.sort_by_key(|item| item.form_id);
        forms
    };
    let has = |item: &byroredux_plugin::esm::records::ItemRecord, keyword: u32| item.common.keywords.contains(&keyword);
    let heavy_gun = weapons().into_iter().find(|w| has(w, 0x4A0A3)).expect("a vanilla heavy gun").form_id;
    let rifle = weapons()
        .into_iter()
        .find(|w| has(w, 0x4A0A1) && !has(w, 0x4A0A2) && !has(w, 0x4A0A3))
        .expect("a vanilla rifle")
        .form_id;
    let compose = |editor_id: &str, weapon: u32| {
        let (mut world, attacker, target) = keyword_world(&index, &[(perk_id(&index, editor_id), 1)]);
        assert_eq!(world.resource::<PerkEntryTable>().dialect(), byroredux_core::character::PerkEntryPointDialect::Fallout4);
        equip(&mut world, attacker, weapon);
        compose_outgoing_damage(&world, attacker, target, 30.0)
    };
    assert!((compose("HeavyGunner05", heavy_gun) - 60.0).abs() < 1e-3, "Heavy Gunner, a heavy gun");
    assert_eq!(compose("HeavyGunner05", rifle), 30.0, "Heavy Gunner, a rifle");
    assert!((compose("Rifleman05", rifle) - 60.0).abs() < 1e-3, "Rifleman, a rifle");
    assert_eq!(compose("Rifleman05", heavy_gun), 30.0, "Rifleman, a heavy gun");
}

/// The Skyrim sibling of the FNV weapon-tab leg: `Armsman40` (x1.6 on four one-handed weapon keywords, hook 35).
#[test]
#[ignore = "needs Skyrim.esm on disk"]
fn vanilla_skyrim_weapon_conditioned_perks_compose() {
    let Some(index) = master_index(test_paths::skyrim_se_esm()) else {
        common::require_or_skip("Skyrim.esm", &test_paths::skyrim_se_esm().display());
        return;
    };
    let armsman = [0x0001_E711u32, 0x0001_E712, 0x0001_E713, 0x0001_E714];
    let (with, without) = weapons_by_keywords(&index, &armsman);
    let (mut world, attacker, target) = keyword_world(&index, &[(perk_id(&index, "Armsman40"), 1)]);
    equip(&mut world, attacker, with);
    let out = compose_outgoing_damage(&world, attacker, target, 10.0);
    assert!((out - 16.0).abs() < 1e-3, "Armsman, a one-handed weapon: {out}");
    equip(&mut world, attacker, without);
    assert_eq!(compose_outgoing_damage(&world, attacker, target, 10.0), 10.0, "Armsman, another weapon");
}

/// PERK-SUB-003 on the real records: `Backstab` (hook 18) tests `IsWeaponSkillType` One Handed (actor value 6)
/// on its weapon tab, which reads the skill Skyrim's `WEAP` `DNAM` carries.
#[test]
#[ignore = "needs Skyrim.esm on disk"]
fn vanilla_skyrim_weapon_skill_perks_compose() {
    const ONE_HANDED: u32 = 6;
    const ARCHERY: u32 = 8;
    let Some(index) = master_index(test_paths::skyrim_se_esm()) else {
        common::require_or_skip("Skyrim.esm", &test_paths::skyrim_se_esm().display());
        return;
    };
    let weapon_of_skill = |wanted: u32| {
        index
            .items
            .values()
            .filter(|item| {
                matches!(item.kind, byroredux_plugin::esm::records::ItemKind::Weapon { skill_actor_value, .. } if skill_actor_value == Some(wanted))
            })
            .map(|item| item.form_id)
            .min()
            .unwrap_or_else(|| panic!("a vanilla weapon of skill {wanted}"))
    };
    let (mut world, attacker, target) = combat_world(&index, &[(perk_id(&index, "Backstab"), 1)]);
    equip(&mut world, attacker, weapon_of_skill(ONE_HANDED));
    let out = compose_sneak_attack_mult(&world, attacker, target, 3.0);
    assert!((out - 6.0).abs() < 1e-3, "Backstab, a one-handed weapon: {out}");
    equip(&mut world, attacker, weapon_of_skill(ARCHERY));
    assert_eq!(compose_sneak_attack_mult(&world, attacker, target, 3.0), 3.0, "Backstab, a bow");
}

/// Skyrim condition 214 (`HasMagicEffect`) on the real records: `TGNightingaleShadowPerk`'s first entry authors it on
/// the Nightingale shadow effect (`TGNightingaleShadowFFSelf`, 0x17121) as its one condition. It is modelled on Skyrim
/// and reads the owner's active effects. (The entry's hook, 69, has no composer yet, so this reads the parsed
/// condition rather than composing the entry.)
#[test]
#[ignore = "needs Skyrim.esm on disk"]
fn vanilla_skyrim_has_magic_effect_condition_follows_the_active_effect() {
    use byroredux_scripting::condition::{evaluate_condition, is_modeled, ConditionContext};
    use byroredux_scripting::magic_effects::ActiveMagicEffects;
    const SHADOW_EFFECT: u32 = 0x0001_7121;
    let Some(index) = master_index(test_paths::skyrim_se_esm()) else {
        common::require_or_skip("Skyrim.esm", &test_paths::skyrim_se_esm().display());
        return;
    };
    let perk = perk_id(&index, "TGNightingaleShadowPerk");
    let condition = index.perks[&perk].entries[0]
        .condition_tabs
        .iter()
        .flat_map(|tab| tab.conditions.iter())
        .find(|condition| condition.function_index == 214)
        .expect("the entry tests HasMagicEffect");
    assert_eq!(condition.param_1, SHADOW_EFFECT, "its parameter is the Nightingale shadow effect");

    let (mut world, actor) = actor_with(&index, &[(perk, 1)]);
    world.insert_resource(byroredux_scripting::ScriptGame(index.game));
    let ctx = ConditionContext::for_subject(actor);
    assert!(is_modeled(&world, condition), "214 is answered on Skyrim");
    assert!(!evaluate_condition(condition, &world, &ctx), "no effect on the owner");
    world.insert(actor, ActiveMagicEffects(vec![marker_effect(0x0001_7122)]));
    assert!(!evaluate_condition(condition, &world, &ctx), "another effect");
    world.insert(actor, ActiveMagicEffects(vec![marker_effect(SHADOW_EFFECT)]));
    assert!(evaluate_condition(condition, &world, &ctx), "the shadow effect is running");
}

/// §10 Q6 on the real records: FO3 and FNV compose `Calculate To Hit Chance` (hook 8). Gunslinger x1.25 conditions
/// on the owner (tab 0), Fast Shot x0.8 on the weapon (tab 1).
#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn vanilla_fnv_to_hit_perks_compose() {
    let Some(index) = fnv_index() else {
        common::require_or_skip("FalloutNV.esm", &"fnv_index()");
        eprintln!("SKIP: FalloutNV.esm not found");
        return;
    };
    let table_hits = |editor_id: &str| {
        let (world, player, target) = combat_world(&index, &[(perk_id(&index, editor_id), 1)]);
        byroredux_scripting::perk_entry_points::compose_vats_hit_chance(&world, player, target, 50.0)
    };
    // MS08RewardPerk authors one unconditional x1.1 on hook 8.
    assert!((table_hits("MS08RewardPerk") - 55.0).abs() < 1e-3);
}

/// Fallout 4 *Mod Exp* (22) on the real records: the temporary XP bonuses multiply by the percentages the Fallout
/// wiki lists (Well Rested +10 %, Lover's Embrace +15 %, Quiet Reflection +5 %, Squirrel Stew +2 %), Gift of
/// Gab (hooks 120 and 121) is not an all-experience perk, and Idiot Savant boosts a draw at the rate its entries
/// author (condition 214, `HasMagicEffect`, is modelled on Fallout 4).
#[test]
#[ignore = "needs Fallout4.esm on disk"]
fn vanilla_fo4_experience_perks_compose_as_their_descriptions_say() {
    use byroredux_scripting::perk_entry_points::{compose_calculation, PerkCalculation};
    const INTELLIGENCE: u32 = 0x2C6;
    let Some(index) = fo4_index() else {
        common::require_or_skip("Fallout4.esm", &"fo4_index()");
        eprintln!("SKIP: Fallout4.esm not found");
        return;
    };
    let id = |editor_id: &str| {
        index
            .perks
            .values()
            .find(|perk| perk.editor_id == editor_id)
            .unwrap_or_else(|| panic!("{editor_id} is a vanilla FO4 perk"))
            .form_id
    };
    let compose = |world: &World, actor: EntityId, base: f32| compose_calculation(world, actor, PerkCalculation::ExperienceGain, base, &[]);

    for (editor_id, factor) in [
        ("WellRestedXPBonus", 1.1f32),
        ("LoversEmbracePerk", 1.15),
        ("QuietReflectionXPBonus", 1.05),
        ("FortifyXPBonusFoodPerk", 1.02),
    ] {
        let (world, actor) = actor_with(&index, &[(id(editor_id), 1)]);
        let xp = compose(&world, actor, 1000.0);
        assert!((xp - 1000.0 * factor).abs() < 0.01, "{editor_id}: {xp}");
    }
    let (world, actor) = actor_with(&index, &[]);
    assert_eq!(compose(&world, actor, 1000.0), 1000.0, "no perk");
    // Gift of Gab's two entries sit on Mod Exp Location (120) and Mod Exp Speech (121), not on Mod Exp.
    let (world, actor) = actor_with(&index, &[(id("CompPiperPerk"), 1)]);
    assert_eq!(compose(&world, actor, 1000.0), 1000.0, "Gift of Gab is not an all-experience perk");

    // Idiot Savant (PERK-HOOK-013). Each of its entries on Mod Exp tests `HasMagicEffect` (214) on its own marker
    // effect being absent, an Intelligence value, and `GetRandomPercent <= t`: rank 1 (x3) authors t = 11 - Intelligence
    // for Intelligence 1..=10 and 0.5 above 10 (rank 1 also stands down for rank 2 by `HasPerk`), rank 2 (x5) the same
    // table. The draw is an integer in [0, 99], so `<= t` holds for t + 1 of 100: 11 % at Intelligence 1, 2 % at 10,
    // 1 % above. 20 000 seeded draws land within five standard deviations of each.
    const MARKER_EFFECT: u32 = 0x1F6B03;
    const DRAWS: usize = 20_000;
    let samples = |owned: &[&str], int: f32, marker: bool| {
        let owned: Vec<(u32, u8)> = owned.iter().map(|editor_id| (id(editor_id), 1)).collect();
        let (mut world, actor) = actor_with(&index, &owned);
        world.insert_resource(byroredux_scripting::ScriptGame(index.game));
        world.insert_resource(byroredux_scripting::story_manager::StoryManagerRng { state: 0x1D10_75A7 });
        world.register::<ActorValues>();
        world.insert(actor, ActorValues::from_pairs([(INTELLIGENCE, int)]));
        if marker {
            world.insert(actor, byroredux_scripting::magic_effects::ActiveMagicEffects(vec![marker_effect(MARKER_EFFECT)]));
        }
        (0..DRAWS).map(|_| compose(&world, actor, 100.0)).collect::<Vec<f32>>()
    };
    let count = |draws: &[f32], value: f32| draws.iter().filter(|draw| (**draw - value).abs() < 1e-3).count();
    let near = |got: usize, p: f64| {
        let mean = DRAWS as f64 * p;
        (got as f64 - mean).abs() <= 5.0 * (DRAWS as f64 * p * (1.0 - p)).sqrt()
    };

    for (owned, boost) in [(&["IdiotSavant01"][..], 300.0f32), (&["IdiotSavant02"][..], 500.0)] {
        for (int, p) in [(1.0f32, 0.11), (10.0, 0.02), (11.0, 0.01)] {
            let draws = samples(owned, int, false);
            let boosted = count(&draws, boost);
            assert_eq!(boosted + count(&draws, 100.0), DRAWS, "{owned:?} at {int}: a draw is the base or the boost");
            assert!(near(boosted, p), "{owned:?} at Intelligence {int}: {boosted} of {DRAWS} boosted, expected ~{p}");
        }
        // While the marker effect is on the actor, none of its entries applies.
        let held = samples(owned, 1.0, true);
        assert_eq!(count(&held, 100.0), DRAWS, "{owned:?} with its marker effect");
    }
    // Rank 1 stands down once rank 2 is owned (`HasPerk` 0x1D245F == 0): the draws are never x3 or x15.
    let both = samples(&["IdiotSavant01", "IdiotSavant02"], 1.0, false);
    assert_eq!(count(&both, 100.0) + count(&both, 500.0), DRAWS, "rank 1 does not stack on rank 2");
    assert!(near(count(&both, 500.0), 0.11));
    // Without the perk the base stands.
    let none = samples(&[], 1.0, false);
    assert_eq!(count(&none, 100.0), DRAWS);
}

/// PRD §8's three hook numbers for one master, as (numerator, denominator) pairs.
#[derive(Debug, PartialEq, Eq)]
struct HookMetrics {
    /// Entries on Consumed hooks ÷ entries on non-Inert hooks.
    coverage: (usize, usize),
    /// Entries on Consumed hooks that are Fireable at their call site (§3.2) ÷ entries on Consumed hooks.
    fireability: (usize, usize),
    /// Hooks with a vanilla entry and a state other than Pending ÷ hooks with a vanilla entry.
    classification: (usize, usize),
}

/// How many tabs above 0 each Consumed hook's call site lends a subject. Read off the call sites; a hook that
/// is Consumed and has no row here fails the measurement rather than being guessed at.
fn supplied_tabs(dialect: PerkEntryPointDialect, hook: u8) -> usize {
    match (dialect, hook) {
        (PerkEntryPointDialect::Fallout3NV, 9 | 10 | 11 | 20 | 22 | 23 | 25 | 28 | 29 | 31 | 32 | 33 | 41 | 42 | 44 | 46 | 47 | 48 | 55 | 61 | 65 | 66 | 67 | 68) => 0,
        (PerkEntryPointDialect::Fallout3NV, 4 | 21 | 27 | 34 | 37 | 38 | 39 | 40 | 43 | 52 | 53 | 54 | 57 | 59 | 72) => 1,
        (PerkEntryPointDialect::Fallout3NV, 0 | 1 | 2 | 8 | 35 | 36 | 56 | 58 | 62 | 64) => 2,
        (PerkEntryPointDialect::Skyrim, 10 | 15) => 0,
        (PerkEntryPointDialect::Skyrim, 8 | 9 | 14 | 47 | 48 | 57 | 60 | 76) => 1,
        (PerkEntryPointDialect::Skyrim, 0 | 18 | 35) => 2,
        _ => panic!("hook {hook} is Consumed on {dialect:?} but this measurement lends it no tabs"),
    }
}

fn hook_metrics(index: &EsmIndex) -> HookMetrics {
    // The resources `is_modeled` reads, installed as the engine installs them.
    let (mut world, _) = actor_with(index, &[]);
    byroredux_scripting::install_actor_value_names(&mut world, index);
    let dialect = world.resource::<PerkEntryTable>().dialect();

    let (mut consumed, mut live, mut fireable) = (0, 0, 0);
    let mut authored = std::collections::BTreeMap::new();
    for perk in index.perks.values() {
        for entry in &perk.entries {
            let PerkEntryBody::EntryPoint { entry_point_index, .. } = entry.body else { continue };
            let state = hook(dialect, entry_point_index).expect("every authored hook has a catalog row").state;
            authored.insert(entry_point_index, state);
            match state {
                HookState::Inert { .. } => continue,
                HookState::Consumed { .. } => consumed += 1,
                HookState::Pending { .. } | HookState::Blocked { .. } => {
                    live += 1;
                    continue;
                }
            }
            live += 1;
            let supplied = supplied_tabs(dialect, entry_point_index);
            let fires = entry.condition_tabs.iter().filter(|tab| !tab.conditions.is_empty()).all(|tab| {
                usize::try_from(tab.tab).is_ok_and(|tab| tab <= supplied)
                    && tab.conditions.iter().all(|condition| is_modeled(&world, condition))
            });
            if fires {
                fireable += 1;
            } else {
                let gated: Vec<i8> = entry.condition_tabs.iter()
                    .filter(|tab| !tab.conditions.is_empty() && !usize::try_from(tab.tab).is_ok_and(|tab| tab <= supplied))
                    .map(|tab| tab.tab)
                    .collect();
                let unmodelled: std::collections::BTreeSet<u32> = entry.condition_tabs.iter()
                    .flat_map(|tab| &tab.conditions)
                    .filter(|condition| !is_modeled(&world, condition))
                    .map(|condition| condition.function_index)
                    .collect();
                eprintln!(
                    "  not fireable: hook {entry_point_index} {} (subject-gated tabs {gated:?}, unmodelled functions {unmodelled:?})",
                    perk.editor_id
                );
            }
        }
    }
    let classified = authored.values().filter(|state| !matches!(state, HookState::Pending { .. })).count();
    HookMetrics {
        coverage: (consumed, live),
        fireability: (fireable, consumed),
        classification: (classified, authored.len()),
    }
}

/// PRD §8 — the hook numbers ROADMAP's M24.2 row publishes for FO3, New Vegas and Skyrim. A wired hook or a
/// newly modeled condition moves them: update the row with the pin. `--nocapture` lists what cannot fire.
#[test]
#[ignore = "needs Fallout3.esm, FalloutNV.esm and Skyrim.esm on disk"]
fn vanilla_hook_coverage_and_fireability() {
    let games = [
        ("Fallout3.esm", test_paths::fo3_data_dir(), (39, 42, 36, 20, 22)),
        ("FalloutNV.esm", test_paths::fnv_data_dir(), (135, 143, 130, 53, 53)),
        ("Skyrim.esm", test_paths::skyrim_se_data_dir(), (123, 449, 114, 10, 66)),
    ];
    let mut wrong = Vec::new();
    for (master, dir, (consumed, live, fireable, classified, authored)) in games {
        let Some(index) = master_index(dir.join(master)) else {
            common::require_or_skip(master, &dir.join(master).display());
            continue;
        };
        eprintln!("{master}:");
        let metrics = hook_metrics(&index);
        eprintln!("  {metrics:?}");
        let expected = HookMetrics {
            coverage: (consumed, live),
            fireability: (fireable, consumed),
            classification: (classified, authored),
        };
        if metrics != expected {
            wrong.push((master, metrics));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// PERK-SUB-001 — the masters' own condition-tab count agrees with the subjects the catalog lists (xEdit's FO3 /
/// FNV column, UESP's Skyrim one): an entry authors the perk owner's tab plus one per subject. No entry authors
/// more, and the few that author the owner's tab alone are pinned.
#[test]
#[ignore = "needs Fallout3.esm, FalloutNV.esm and the Skyrim SE masters on disk"]
fn vanilla_tab_counts_match_the_catalog_subjects() {
    let games = [
        ("Fallout3.esm", test_paths::fo3_data_dir()),
        ("FalloutNV.esm", test_paths::fnv_data_dir()),
        ("Skyrim.esm", test_paths::skyrim_se_data_dir()),
        ("Dawnguard.esm", test_paths::skyrim_se_data_dir()),
        ("Dragonborn.esm", test_paths::skyrim_se_data_dir()),
    ];
    let (mut wrong, mut owner_only) = (Vec::new(), Vec::new());
    let mut loaded = 0;
    for (master, dir) in &games {
        let Some(index) = master_index(dir.join(master)) else {
            common::require_or_skip(master, &dir.join(master).display());
            continue;
        };
        loaded += 1;
        let (world, _) = actor_with(&index, &[]);
        let dialect = world.resource::<PerkEntryTable>().dialect();
        for perk in index.perks.values() {
            for entry in &perk.entries {
                let PerkEntryBody::EntryPoint { entry_point_index, tab_count, .. } = entry.body else { continue };
                let row = hook(dialect, entry_point_index).expect("every authored hook has a catalog row");
                let at = format!("{master}: hook {entry_point_index} {}", perk.editor_id);
                let Some(subjects) = row.subjects else {
                    // Only a hook no calculation composes may go without a source.
                    if matches!(row.state, HookState::Consumed { .. }) {
                        wrong.push(format!("{at} is consumed with no sourced subjects"));
                    }
                    continue;
                };
                let listed = subjects.len() + 1;
                if usize::from(tab_count) > listed || (usize::from(tab_count) < listed && tab_count != 1) {
                    wrong.push(format!("{at} authors {tab_count} tabs, the catalog lists {subjects:?}"));
                } else if usize::from(tab_count) < listed {
                    owner_only.push(perk.editor_id.clone());
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    if loaded == games.len() {
        owner_only.sort();
        assert_eq!(owner_only, ["LightTouch80", "RangeOfMovement", "RangerTakedown", "ScribeCounter"]);
    }
}

/// §9 A5, over the records: the hooks `FalloutNV.esm` authors that are still Pending are the three companion
/// detection hooks (SNK-PERK-006). Composing one removes it from this list; the criterion holds when the list is
/// empty.
#[test]
#[ignore = "needs FalloutNV.esm on disk"]
fn vanilla_fnv_pending_hooks_are_the_known_ones() {
    let Some(index) = fnv_index() else {
        common::require_or_skip("FalloutNV.esm", &"fnv_index()");
        return;
    };
    let pending: std::collections::BTreeSet<u8> = index
        .perks
        .values()
        .flat_map(|perk| &perk.entries)
        .filter_map(|entry| {
            let PerkEntryBody::EntryPoint { entry_point_index, .. } = entry.body else { return None };
            let row = hook(PerkEntryPointDialect::Fallout3NV, entry_point_index).expect("every authored hook has a row");
            matches!(row.state, HookState::Pending { .. }).then_some(entry_point_index)
        })
        .collect();
    assert_eq!(pending.into_iter().collect::<Vec<_>>(), [0u8; 0]);
}

/// PERK-DIA-004 verify (in-game): FO4 composes descending priority — lower priority number
/// takes precedence. On `Fallout4.esm`, hook 35 (*Mod Weapon Attack Damage*) authors a Set Value
/// entry at priority 0 beside Multiply entries at higher priorities. Composing them with no
/// weapon subject: on FO4 the Set at priority 0 applies last and overwrites, so the result is
/// the Set value (not base × multiply). If FO4 used ascending priority, the Multiply at the
/// higher priority would apply last and win instead.
#[test]
#[ignore = "needs Fallout4.esm on disk"]
fn fo4_descending_priority_set_wins_over_multiply() {
    let Some(index) = fo4_index() else {
        common::require_or_skip("Fallout4.esm", &"fo4_index()");
        return;
    };

    // Find hook 35 entries with no condition tabs: a Set Value at priority 0 and a Multiply at
    // a higher priority. Entries with no tabs always fire (tab 0, the owner, is always supplied).
    let mut set_form = None;
    let mut set_val = None;
    let mut mult_form = None;
    let mut mult_val = None;

    for perk in index.perks.values() {
        for entry in &perk.entries {
            let PerkEntryBody::EntryPoint {
                entry_point_index,
                function,
                function_data,
                ..
            } = &entry.body
            else {
                continue;
            };
            if *entry_point_index != 35 || !entry.condition_tabs.is_empty() {
                continue;
            }
            match (function, entry.priority, function_data) {
                (1, 0, PerkFunctionData::Float(v)) => {
                    set_form = Some(perk.form_id);
                    set_val = Some(*v);
                }
                (3, p, PerkFunctionData::Float(v)) if p > 0 => {
                    mult_form = Some(perk.form_id);
                    mult_val = Some(*v);
                }
                _ => {}
            }
        }
    }

    let (Some(set_form), Some(set_val), Some(mult_form), Some(mult_val)) =
        (set_form, set_val, mult_form, mult_val)
    else {
        eprintln!("SKIP: no matching hook 35 entries in Fallout4.esm");
        return;
    };

    let (world, actor) = actor_with(&index, &[(set_form, 1), (mult_form, 1)]);
    let base = 100.0;
    let result = compose_entry_point(&world, actor, 35, base, &[]);

    // FO4 descending priority: priority 0 Set applies last → result = set_val
    assert!(
        (result - set_val).abs() < 1e-3,
        "FO4 descending priority: set {set_val} at priority 0 should overwrite multiply {mult_val} at higher priority, got {result}"
    );
}
