use super::*;
use byroredux_plugin::esm::reader::GameKind;
use byroredux_core::ecs::components::{ActorValues, Dead};
use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue, RunOn};
use byroredux_plugin::esm::records::{AvifRecord, PerkEntry, PerkRecord};

fn entry_point(
    rank: u8,
    priority: u8,
    entry_point_index: u8,
    function: u8,
    function_data: PerkFunctionData,
    tabs: Vec<PerkConditionTab>,
) -> PerkEntry {
    PerkEntry {
        rank,
        priority,
        body: PerkEntryBody::EntryPoint {
            entry_point_index,
            function,
            tab_count: 3,
            param_type: 1,
            function_data,
            formatter: Vec::new(),
            extra_flags: Vec::new(),
            details: Default::default(),
        },
        condition_tabs: tabs,
    }
}

fn float(x: f32) -> PerkFunctionData {
    PerkFunctionData::Float(x)
}

fn perk(form_id: u32, entries: Vec<PerkEntry>) -> PerkRecord {
    PerkRecord {
        form_id,
        editor_id: format!("Perk{form_id:X}"),
        entries,
        ..Default::default()
    }
}

fn index(game: GameKind, perks: Vec<PerkRecord>) -> EsmIndex {
    use byroredux_core::character::CharacterRulesProfile;
    // The parser selects the profile from the game (#5921 reads the
    // entry-point dialect off it); FO3/FNV share theirs.
    let character_rules = match game {
        GameKind::Oblivion => CharacterRulesProfile::OBLIVION,
        GameKind::Fallout3NV => CharacterRulesProfile::FALLOUT_NEW_VEGAS,
        GameKind::Skyrim => CharacterRulesProfile::SKYRIM,
        GameKind::Fallout4 => CharacterRulesProfile::FALLOUT4,
        GameKind::Fallout76 => CharacterRulesProfile::FALLOUT76,
        GameKind::Starfield => CharacterRulesProfile::STARFIELD,
    };
    let mut index = EsmIndex {
        game,
        character_rules,
        ..Default::default()
    };
    for record in perks {
        index.perks.insert(record.form_id, record);
    }
    index
}

/// A world with the table installed, and an actor owning `owned`
/// `(perk, one-based rank)`.
fn world_with(index: &EsmIndex, owned: &[(u32, u8)]) -> (World, EntityId) {
    let mut world = World::new();
    crate::register(&mut world);
    world.register::<Perks>();
    world.register::<ActorValues>();
    world.register::<Dead>();
    install_perk_entry_points(&mut world, index);
    let actor = world.spawn();
    let mut perks = Perks::default();
    for &(perk, rank) in owned {
        perks.set_rank(perk, rank);
    }
    world.insert(actor, perks);
    (world, actor)
}

fn condition(function_index: u32, comparand: f32) -> Condition {
    Condition {
        function_index,
        comparator: ComparisonOp::Eq,
        comparand: ConditionValue::Literal(comparand),
        run_on: RunOn::Subject,
        ..Default::default()
    }
}

fn tab(tab: i8, conditions: Vec<Condition>) -> PerkConditionTab {
    PerkConditionTab { tab, conditions }
}

const DAMAGE: u8 = fnv::CALCULATE_WEAPON_DAMAGE;
const GET_DEAD: u32 = 46;

/// The vanilla entry shape: `BloodyMess` multiplies weapon damage by 1.05
/// and its three condition tabs are empty, so it applies unconditionally.
#[test]
fn bloody_mess_multiplies_weapon_damage() {
    let idx = index(
        GameKind::Fallout3NV,
        vec![perk(0x94EBA, vec![entry_point(0, 0, DAMAGE, 3, float(1.05), vec![])])],
    );
    let (world, actor) = world_with(&idx, &[(0x94EBA, 1)]);
    let out = compose_entry_point(&world, actor, DAMAGE, 20.0, &[]);
    assert!((out - 21.0).abs() < 1e-5, "{out}");
}

/// The rank rule, on vanilla `DemolitionExpert`'s shape: ×1.2 / ×1.4 / ×1.6
/// at zero-based ranks 0 / 1 / 2 are *totals* — rank 2 (held rank 3) gives
/// ×1.6 alone, not ×1.2 × ×1.4 × ×1.6.
#[test]
fn only_the_current_ranks_entry_applies() {
    let idx = index(
        GameKind::Fallout3NV,
        vec![perk(
            0x31DAB,
            vec![
                entry_point(0, 0, DAMAGE, 3, float(1.2), vec![]),
                entry_point(1, 0, DAMAGE, 3, float(1.4), vec![]),
                entry_point(2, 0, DAMAGE, 3, float(1.6), vec![]),
            ],
        )],
    );
    for (held, expected) in [(1u8, 1.2f32), (2, 1.4), (3, 1.6)] {
        let (world, actor) = world_with(&idx, &[(0x31DAB, held)]);
        let out = compose_entry_point(&world, actor, DAMAGE, 100.0, &[]);
        assert!((out - 100.0 * expected).abs() < 1e-3, "held rank {held}: {out}");
    }
    // Not owned: nothing applies.
    let (world, actor) = world_with(&idx, &[]);
    assert_eq!(compose_entry_point(&world, actor, DAMAGE, 100.0, &[]), 100.0);
}

/// Hooks other than the asked one, actors without perks and worlds without a
/// table are all the identity.
#[test]
fn other_hooks_unowned_perks_and_a_missing_table_leave_the_value_alone() {
    let idx = index(
        GameKind::Fallout3NV,
        vec![perk(1, vec![entry_point(0, 0, DAMAGE, 2, float(5.0), vec![])])],
    );
    let (mut world, actor) = world_with(&idx, &[(1, 1)]);
    assert_eq!(
        compose_entry_point(&world, actor, fnv::GET_MAX_CARRY_WEIGHT, 200.0, &[]),
        200.0
    );
    let bystander = world.spawn();
    assert_eq!(compose_entry_point(&world, bystander, DAMAGE, 7.0, &[]), 7.0);

    let mut bare = World::new();
    crate::register(&mut bare);
    bare.register::<Perks>();
    let actor = bare.spawn();
    let mut perks = Perks::default();
    perks.set_rank(1, 1);
    bare.insert(actor, perks);
    assert_eq!(compose_entry_point(&bare, actor, DAMAGE, 7.0, &[]), 7.0);
}

#[test]
fn set_add_multiply_absolute_compose_in_priority_order() {
    // Skyrim `EagleEye30`-style: a Set at the high priority number applies
    // after the priority-0 multiplier, so it wins; the multiplier is not
    // lost to ordering the other way round.
    let idx = index(
        GameKind::Skyrim,
        vec![
            perk(1, vec![entry_point(0, 0, 35, 3, float(2.0), vec![])]),
            perk(2, vec![entry_point(0, 15, 35, 1, float(10.0), vec![])]),
            perk(3, vec![entry_point(0, 5, 35, 2, float(1.0), vec![])]),
        ],
    );
    // Held in the order 2, 1, 3: priority still orders them 0, 5, 15.
    let (world, actor) = world_with(&idx, &[(2, 1), (1, 1), (3, 1)]);
    let trace = compose_entry_point_traced(&world, actor, 35, 4.0, &[]);
    let order: Vec<u32> = trace.applied.iter().map(|a| a.perk).collect();
    assert_eq!(order, vec![1, 3, 2]);
    // ×2 → 8, +1 → 9, Set 10 → 10.
    assert_eq!(trace.value, 10.0);

    // Equal priority: the actor's perk order, then entry order.
    let tie = index(
        GameKind::Fallout3NV,
        vec![
            perk(10, vec![entry_point(0, 0, 0, 2, float(1.0), vec![])]),
            perk(11, vec![entry_point(0, 0, 0, 3, float(2.0), vec![])]),
        ],
    );
    let (world, actor) = world_with(&tie, &[(11, 1), (10, 1)]);
    // 11 first: (3 × 2) + 1 = 7, not (3 + 1) × 2 = 8.
    assert_eq!(compose_entry_point(&world, actor, 0, 3.0, &[]), 7.0);

    let idx = index(
        GameKind::Skyrim,
        vec![
            perk(1, vec![entry_point(0, 0, 36, 7, PerkFunctionData::None, vec![])]),
        ],
    );
    let (world, actor) = world_with(&idx, &[(1, 1)]);
    assert_eq!(compose_entry_point(&world, actor, 36, 4.0, &[]), -4.0);
    let idx = index(
        GameKind::Skyrim,
        vec![perk(1, vec![entry_point(0, 0, 36, 6, PerkFunctionData::None, vec![])])],
    );
    let (world, actor) = world_with(&idx, &[(1, 1)]);
    assert_eq!(compose_entry_point(&world, actor, 36, -4.0, &[]), 4.0);
}

/// Vanilla `WeaponHandling` (hook 53, function 1, 2.0: "-2 Strength
/// requirement") and `PiercingStrike` (hook 58, function 1, 15.0): on the
/// three subtract-table hooks function 1 subtracts; elsewhere it sets.
#[test]
fn function_one_subtracts_on_the_subtract_table_hooks_only() {
    let idx = index(
        GameKind::Fallout3NV,
        vec![
            perk(1, vec![entry_point(0, 0, 53, 1, float(2.0), vec![])]),
            perk(2, vec![entry_point(0, 0, fnv::MODIFY_DAMAGE_THRESHOLD_ATTACKER, 1, float(15.0), vec![])]),
            perk(3, vec![entry_point(0, 0, 52, 1, float(0.15), vec![])]),
        ],
    );
    let (world, actor) = world_with(&idx, &[(1, 1), (2, 1), (3, 1)]);
    assert_eq!(compose_entry_point(&world, actor, 53, 7.0, &[]), 5.0);
    assert_eq!(
        compose_entry_point(&world, actor, fnv::MODIFY_DAMAGE_THRESHOLD_ATTACKER, 20.0, &[]),
        5.0
    );
    // Knockdown Chance (52): plain Set Value, as SuperSlam authors it.
    assert_eq!(compose_entry_point(&world, actor, 52, 0.5, &[]), 0.15);
    // The same function byte on Skyrim is always Set.
    let sky = index(
        GameKind::Skyrim,
        vec![perk(1, vec![entry_point(0, 0, 53, 1, float(2.0), vec![])])],
    );
    let (world, actor) = world_with(&sky, &[(1, 1)]);
    assert_eq!(compose_entry_point(&world, actor, 53, 7.0, &[]), 2.0);
}

/// Condition tabs: tab 0 runs on the owner, the others on the subject the
/// calculation supplies — and a conditioned tab with no subject fails.
#[test]
fn condition_tabs_run_on_their_own_subject() {
    let owner_dead = tab(0, vec![condition(GET_DEAD, 1.0)]);
    let target_dead = tab(2, vec![condition(GET_DEAD, 1.0)]);
    let idx = index(
        GameKind::Fallout3NV,
        vec![
            perk(1, vec![entry_point(0, 0, DAMAGE, 3, float(2.0), vec![owner_dead])]),
            perk(2, vec![entry_point(0, 0, DAMAGE, 3, float(3.0), vec![target_dead])]),
        ],
    );
    let (mut world, owner) = world_with(&idx, &[(1, 1), (2, 1)]);
    let target = world.spawn();
    let weapon = world.spawn();
    let subjects = [Some(weapon), Some(target)];

    // Nobody is dead.
    assert_eq!(compose_entry_point(&world, owner, DAMAGE, 1.0, &subjects), 1.0);
    // The target dies: the tab-2 entry fires, the owner's does not.
    world.insert(target, Dead);
    assert_eq!(compose_entry_point(&world, owner, DAMAGE, 1.0, &subjects), 3.0);
    // Without a supplied target subject the conditioned tab cannot be judged.
    assert_eq!(compose_entry_point(&world, owner, DAMAGE, 1.0, &[Some(weapon)]), 1.0);
    // The owner dies too: both fire.
    world.insert(owner, Dead);
    assert_eq!(compose_entry_point(&world, owner, DAMAGE, 1.0, &subjects), 6.0);
}

/// A condition the evaluator cannot model reads 0.0, which `== 0` would
/// satisfy: an entry gated on one must not fire.
#[test]
fn an_unmodelled_condition_keeps_the_entry_from_firing() {
    let unknown = tab(0, vec![condition(9_999, 0.0)]);
    let idx = index(
        GameKind::Fallout3NV,
        vec![perk(1, vec![entry_point(0, 0, DAMAGE, 3, float(2.0), vec![unknown])])],
    );
    let (world, actor) = world_with(&idx, &[(1, 1)]);
    assert_eq!(compose_entry_point(&world, actor, DAMAGE, 1.0, &[]), 1.0);
}

/// The actor-value functions read the owner's composed value; the AV index
/// resolves to its AVIF FormID through the load order.
#[test]
fn actor_value_functions_read_the_owners_value() {
    let mut idx = index(
        GameKind::Skyrim,
        vec![perk(
            1,
            vec![
                // Multiply 1 + AV Mult: Skyrim `PerkSkillBoosts` shape (AV
                // index 6 = One-Handed → AVIF 0x44C).
                entry_point(
                    0,
                    0,
                    35,
                    14,
                    PerkFunctionData::ActorValueMult { actor_value: 6, mult: 0.01 },
                    vec![],
                ),
            ],
        )],
    );
    idx.actor_values.insert(0x44C, AvifRecord::default());
    let (mut world, actor) = world_with(&idx, &[(1, 1)]);
    let mut values = ActorValues::new();
    values.set_base(0x44C, 50.0);
    world.insert(actor, values);
    // 10 × (1 + 50 × 0.01) = 15.
    assert!((compose_entry_point(&world, actor, 35, 10.0, &[]) - 15.0).abs() < 1e-5);

    // An index with no AVIF in the load order contributes nothing: ×(1+0).
    let mut bare = idx;
    bare.actor_values.clear();
    let (mut world, actor) = world_with(&bare, &[(1, 1)]);
    let mut values = ActorValues::new();
    values.set_base(0x44C, 50.0);
    world.insert(actor, values);
    assert_eq!(compose_entry_point(&world, actor, 35, 10.0, &[]), 10.0);
}

#[test]
fn add_range_draws_between_its_bounds() {
    let idx = index(
        GameKind::Fallout3NV,
        vec![perk(
            1,
            vec![entry_point(0, 0, DAMAGE, 4, PerkFunctionData::Range { min: 2.0, max: 6.0 }, vec![])],
        )],
    );
    let (mut world, actor) = world_with(&idx, &[(1, 1)]);
    world.insert_resource(StoryManagerRng { state: 7 });
    for _ in 0..64 {
        let out = compose_entry_point(&world, actor, DAMAGE, 10.0, &[]);
        assert!((12.0..=16.0).contains(&out), "{out}");
    }
}

/// Games whose PERK entry layout is not established get an empty table, and
/// entries whose function is not value math (leveled list, spell, text) are
/// left out of it.
#[test]
fn unsupported_games_and_non_numeric_functions_are_not_tabulated() {
    let record = perk(1, vec![entry_point(0, 0, DAMAGE, 3, float(2.0), vec![])]);
    assert!(PerkEntryTable::from_index(&index(GameKind::Starfield, vec![record.clone()])).is_empty());
    assert!(PerkEntryTable::from_index(&index(GameKind::Oblivion, vec![record])).is_empty());

    let idx = index(
        GameKind::Skyrim,
        vec![perk(
            2,
            vec![
                entry_point(0, 0, 51, 10, PerkFunctionData::FormId(0xAB), vec![]),
                entry_point(0, 0, 21, 8, PerkFunctionData::FormId(0xCD), vec![]),
                // Declared Multiply but its parameters did not decode.
                entry_point(0, 0, 35, 3, PerkFunctionData::None, vec![]),
            ],
        )],
    );
    assert!(PerkEntryTable::from_index(&idx).is_empty());
}

// ── PERK-SUB-002 / -003: the weapon and Damage Threshold target subjects ─────

const MELEE_WEAPONS: u32 = 38;
const EXPLOSIVES: u32 = 35;
const GUNS: u32 = 41;
const UNARMED: u32 = 45;
const IS_WEAPON_SKILL_TYPE: u32 = 109;
const IS_IN_LIST: u32 = 372;
const GET_IS_ID: u32 = 72;
const KNIFE: u32 = 0x4000;
const PISTOL: u32 = 0x4001;
const GRENADE: u32 = 0x4002;
const FISTS: u32 = 0x1F4;
const SHOTGUN_LIST: u32 = 0x4100;
const DEFENDER_HOOK: u8 = fnv::MODIFY_DAMAGE_THRESHOLD_DEFENDER;
const ATTACKER_HOOK: u8 = fnv::MODIFY_DAMAGE_THRESHOLD_ATTACKER;

fn is_skill(skill: u32) -> Condition {
    Condition { param_1: skill, ..condition(IS_WEAPON_SKILL_TYPE, 1.0) }
}

/// An FNV load order with the three test weapons, plus `Fists` at its real FormID.
fn fnv_arsenal(perks: Vec<PerkRecord>) -> EsmIndex {
    use byroredux_plugin::esm::records::{FlstRecord, ItemKind, ItemRecord};
    let mut idx = index(GameKind::Fallout3NV, perks);
    for (form_id, skill) in [(KNIFE, MELEE_WEAPONS), (PISTOL, GUNS), (GRENADE, EXPLOSIVES), (FISTS, UNARMED)] {
        idx.items.insert(
            form_id,
            ItemRecord {
                form_id,
                common: Default::default(),
                kind: ItemKind::weapon_stub(10, 1).with_weapon_skill(skill),
            },
        );
    }
    idx.form_lists.insert(
        SHOTGUN_LIST,
        FlstRecord { form_id: SHOTGUN_LIST, entries: vec![PISTOL], ..Default::default() },
    );
    idx
}

fn equip(world: &mut World, actor: EntityId, base_form_id: u32) {
    use byroredux_core::ecs::components::{EquippedWeapon, InventoryIndex};
    world.register::<EquippedWeapon>();
    world.insert(actor, EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id, damage: 1.0, reach: 0.0, speed: 0.0 });
}

/// `world_with`, plus the game and the form lists a real load order installs. The owner is an actor;
/// the second entity is a second actor with no perks.
fn fnv_world(idx: &EsmIndex, owned: &[(u32, u8)]) -> (World, EntityId, EntityId) {
    let (mut world, owner) = world_with(idx, owned);
    world.insert_resource(crate::ScriptGame(GameKind::Fallout3NV));
    crate::form_lists::install_form_lists(&mut world, idx);
    world.insert(owner, ActorValues::default());
    let other = world.spawn();
    world.insert(other, ActorValues::default());
    (world, owner, other)
}

/// PERK-SUB-002 / §7.2 A2 — Piercing Strike's shape: hook 58, `Subtract`, a weapon tab that only the
/// attacker's melee or unarmed weapons pass.
#[test]
fn weapon_tab_subject_answers_weapon_form() {
    let idx = fnv_arsenal(vec![perk(
        1,
        vec![entry_point(0, 0, ATTACKER_HOOK, 1, float(15.0), vec![tab(1, vec![is_skill(MELEE_WEAPONS)])])],
    )]);
    let (mut world, attacker, target) = fnv_world(&idx, &[(1, 1)]);
    equip(&mut world, attacker, KNIFE);
    assert_eq!(compose_damage_threshold(&world, attacker, target, 20.0), 5.0, "a melee weapon passes");
    equip(&mut world, attacker, PISTOL);
    assert_eq!(compose_damage_threshold(&world, attacker, target, 20.0), 20.0, "a gun does not");
}

/// Shotgun Surgeon's shape: `IsInList` on the weapon tab reads the lent base form, which has no
/// FormID of its own for the ObScript getter to call on.
#[test]
fn weapon_tab_answers_form_list_membership() {
    let in_list = Condition { param_1: SHOTGUN_LIST, ..condition(IS_IN_LIST, 1.0) };
    let idx = fnv_arsenal(vec![perk(
        1,
        vec![entry_point(0, 0, ATTACKER_HOOK, 1, float(10.0), vec![tab(1, vec![in_list])])],
    )]);
    let (mut world, attacker, target) = fnv_world(&idx, &[(1, 1)]);
    equip(&mut world, attacker, PISTOL);
    assert_eq!(compose_damage_threshold(&world, attacker, target, 20.0), 10.0, "in the list");
    equip(&mut world, attacker, KNIFE);
    assert_eq!(compose_damage_threshold(&world, attacker, target, 20.0), 20.0, "not in the list");
}

/// PERK-SUB-002's verify item — Stonewall's shape: hook 56's owner is the actor hit, and its Target tab
/// tests the attack, so it names the attacker. The defender's own weapon must not answer.
#[test]
fn hook_56_target_tab_names_the_attacker() {
    let idx = fnv_arsenal(vec![perk(
        1,
        vec![entry_point(0, 0, DEFENDER_HOOK, 2, float(5.0), vec![tab(2, vec![is_skill(MELEE_WEAPONS)])])],
    )]);
    let (mut world, defender, attacker) = fnv_world(&idx, &[(1, 1)]);
    equip(&mut world, attacker, KNIFE);
    equip(&mut world, defender, PISTOL);
    assert_eq!(compose_damage_threshold(&world, attacker, defender, 10.0), 15.0, "hit by a knife");
    equip(&mut world, attacker, PISTOL);
    equip(&mut world, defender, KNIFE);
    assert_eq!(compose_damage_threshold(&world, attacker, defender, 10.0), 10.0, "shot, holding a knife");
}

/// A bare-handed actor attacks with `Fists` (Unarmed, on the weapon tab and when asked as an actor). A
/// creature's natural attack and a non-actor have no weapon form, so they answer nothing.
#[test]
fn bare_hands_answer_as_fists_and_creatures_answer_nothing() {
    use byroredux_core::ecs::components::CreatureActor;
    let idx = fnv_arsenal(vec![
        perk(1, vec![entry_point(0, 0, ATTACKER_HOOK, 1, float(15.0), vec![tab(1, vec![is_skill(UNARMED)])])]),
        perk(2, vec![entry_point(0, 0, DEFENDER_HOOK, 2, float(5.0), vec![tab(2, vec![is_skill(UNARMED)])])]),
    ]);
    let (mut world, puncher, defender) = fnv_world(&idx, &[(1, 1)]);
    assert_eq!(compose_damage_threshold(&world, puncher, defender, 20.0), 5.0, "weapon tab");
    let mut perks = Perks::default();
    perks.set_rank(2, 1);
    world.insert(defender, perks);
    assert_eq!(compose_damage_threshold(&world, puncher, defender, 20.0), 10.0, "target tab too");

    let creature = world.spawn();
    world.insert(creature, ActorValues::default());
    world.register::<CreatureActor>();
    world.insert(creature, CreatureActor);
    assert_eq!(compose_damage_threshold(&world, creature, defender, 20.0), 20.0, "a creature");
    let trap = world.spawn();
    assert_eq!(compose_damage_threshold(&world, trap, defender, 20.0), 20.0, "a trap");
}

/// The loan ends with the composition: a candidate left on the scratch entity would be a placeless
/// alias candidate (#6571).
#[test]
fn the_weapon_loan_is_taken_back() {
    let idx = fnv_arsenal(vec![perk(
        1,
        vec![entry_point(0, 0, ATTACKER_HOOK, 1, float(15.0), vec![tab(1, vec![is_skill(MELEE_WEAPONS)])])],
    )]);
    let (mut world, attacker, target) = fnv_world(&idx, &[(1, 1)]);
    equip(&mut world, attacker, KNIFE);
    compose_damage_threshold(&world, attacker, target, 20.0);
    compose_outgoing_damage(&world, attacker, target, 20.0);
    let subject = world.resource::<WeaponSubject>().0;
    assert!(!world.has::<crate::scene::SceneAliasCandidate>(subject));
}

/// Demolition Expert's shape on the weapon-damage hook, which supplies the target tab as well.
#[test]
fn outgoing_damage_reads_the_weapon_tab() {
    let idx = fnv_arsenal(vec![perk(
        1,
        vec![entry_point(0, 0, DAMAGE, 3, float(2.0), vec![tab(1, vec![is_skill(EXPLOSIVES)])])],
    )]);
    let (mut world, attacker, target) = fnv_world(&idx, &[(1, 1)]);
    equip(&mut world, attacker, GRENADE);
    assert_eq!(compose_outgoing_damage(&world, attacker, target, 10.0), 20.0, "an explosive");
    equip(&mut world, attacker, PISTOL);
    assert_eq!(compose_outgoing_damage(&world, attacker, target, 10.0), 10.0, "a gun");
}

/// Skyrim authors its weapon tabs on the base form too (the Ebony Blade's `GetIsID`). The same subject
/// answers there, on both of its damage hooks.
#[test]
fn skyrim_weapon_tab_reads_the_lent_base_form() {
    let is_blade = Condition { param_1: KNIFE, ..condition(GET_IS_ID, 1.0) };
    let idx = index(
        GameKind::Skyrim,
        vec![perk(
            1,
            vec![entry_point(0, 0, skyrim::MOD_ATTACK_DAMAGE, 3, float(2.0), vec![tab(1, vec![is_blade])])],
        )],
    );
    let (mut world, attacker) = world_with(&idx, &[(1, 1)]);
    world.insert_resource(crate::ScriptGame(GameKind::Skyrim));
    world.insert(attacker, ActorValues::default());
    let target = world.spawn();
    equip(&mut world, attacker, KNIFE);
    assert_eq!(compose_outgoing_damage(&world, attacker, target, 10.0), 20.0);
    equip(&mut world, attacker, PISTOL);
    assert_eq!(compose_outgoing_damage(&world, attacker, target, 10.0), 10.0);
}

/// `IsWeaponSkillType` is modeled only where a weapon decode names the skill. Elsewhere it stays out of
/// the fail-closed gates rather than reading "no skill" from an empty table, and Oblivion's 109 is
/// another function altogether.
#[test]
fn is_weapon_skill_type_is_modeled_where_a_decode_names_the_skill() {
    let weapon_cond = is_skill(MELEE_WEAPONS);
    for (game, modeled) in [
        (GameKind::Fallout3NV, true),
        (GameKind::Oblivion, false),
        (GameKind::Skyrim, true),
        (GameKind::Fallout4, false),
        (GameKind::Fallout76, false),
        (GameKind::Starfield, false),
    ] {
        let mut world = World::new();
        world.insert_resource(crate::ScriptGame(game));
        assert_eq!(crate::condition::is_modeled(&world, &weapon_cond), modeled, "{game:?}");
    }
}

/// #6422 — vanilla `ConcentratedFire` (FO3 / FNV, form 0x44CAF in FalloutNV.esm) authors one entry:
/// hook 33, function 1 (Set), 1.0, no conditions. Held, it turns the flag on; unheld, or on a game
/// with no FO3/FNV dialect, it stays off.
#[test]
fn concentrated_fire_is_a_flag_the_perk_sets() {
    let idx = index(
        GameKind::Fallout3NV,
        vec![perk(0x44CAF, vec![entry_point(0, 0, fnv::HAS_CONCENTRATED_FIRE, 1, float(1.0), vec![])])],
    );
    let (held, actor) = world_with(&idx, &[(0x44CAF, 1)]);
    assert!(has_concentrated_fire(&held, actor));
    let (unheld, actor) = world_with(&idx, &[]);
    assert!(!has_concentrated_fire(&unheld, actor), "no perk, no flag");

    let skyrim = index(
        GameKind::Skyrim,
        vec![perk(0x44CAF, vec![entry_point(0, 0, fnv::HAS_CONCENTRATED_FIRE, 1, float(1.0), vec![])])],
    );
    let (world, actor) = world_with(&skyrim, &[(0x44CAF, 1)]);
    assert!(!has_concentrated_fire(&world, actor), "entry 33 is not this hook outside FO3/FNV");
}

/// #8144 — vanilla `ComputerWhiz` and `Infiltrator` (FO3 / FNV) each author one entry: hook 20 and
/// hook 32, function 1 (Set), 1.0, no conditions. Held, each turns its flag on; unheld, or on a game
/// without the FO3/FNV dialect, both stay off.
#[test]
fn computer_whiz_and_infiltrator_are_flags_the_perks_set() {
    let idx = index(
        GameKind::Fallout3NV,
        vec![
            perk(0x31DC4, vec![entry_point(0, 0, fnv::IGNORE_LOCKED_TERMINAL, 1, float(1.0), vec![])]),
            perk(0x44CB0, vec![entry_point(0, 0, fnv::IGNORE_BROKEN_LOCK, 1, float(1.0), vec![])]),
        ],
    );
    let (held, actor) = world_with(&idx, &[(0x31DC4, 1), (0x44CB0, 1)]);
    assert!(ignores_locked_terminal(&held, actor), "Computer Whiz: Ignore Locked Terminal");
    assert!(ignores_broken_lock(&held, actor), "Infiltrator: Ignore Broken Lock");
    let (unheld, actor) = world_with(&idx, &[]);
    assert!(!ignores_locked_terminal(&unheld, actor), "no perk, no flag");
    assert!(!ignores_broken_lock(&unheld, actor), "no perk, no flag");

    let skyrim = index(
        GameKind::Skyrim,
        vec![
            perk(0x31DC4, vec![entry_point(0, 0, fnv::IGNORE_LOCKED_TERMINAL, 1, float(1.0), vec![])]),
            perk(0x44CB0, vec![entry_point(0, 0, fnv::IGNORE_BROKEN_LOCK, 1, float(1.0), vec![])]),
        ],
    );
    let (world, actor) = world_with(&skyrim, &[(0x31DC4, 1), (0x44CB0, 1)]);
    assert!(!ignores_locked_terminal(&world, actor), "hooks 20 and 32 are FO3/FNV only");
    assert!(!ignores_broken_lock(&world, actor), "hooks 20 and 32 are FO3/FNV only");
}

/// #8145 — vanilla `ChemResistant` (FO3 / FNV) authors one Multiply-0.5 entry on hook 23: the
/// addiction chance is halved, and stays unmodified without the perk or on a game without the dialect.
#[test]
fn chem_resistant_halves_the_addiction_chance() {
    let idx = index(
        GameKind::Fallout3NV,
        vec![perk(
            0x99827,
            vec![entry_point(0, 0, fnv::MODIFY_ADDICTION_CHANCE, 3, float(0.5), vec![])],
        )],
    );
    let (held, actor) = world_with(&idx, &[(0x99827, 1)]);
    assert!((compose_addiction_chance(&held, actor, 0.2) - 0.1).abs() < 1e-6, "ChemResistant halves 20% to 10%");
    let (unheld, actor) = world_with(&idx, &[]);
    assert_eq!(compose_addiction_chance(&unheld, actor, 0.2), 0.2, "no perk, no change");
    let skyrim = index(
        GameKind::Skyrim,
        vec![perk(
            0x99827,
            vec![entry_point(0, 0, fnv::MODIFY_ADDICTION_CHANCE, 3, float(0.5), vec![])],
        )],
    );
    let (world, actor) = world_with(&skyrim, &[(0x99827, 1)]);
    assert_eq!(compose_addiction_chance(&world, actor, 0.2), 0.2, "hook 23 is FO3/FNV only");
}

/// #8140 — the unarmed special moves are flag hooks composed from 0: Paralyzing Palm (29, FO3 and FNV) and the
/// four New Vegas directional/counter moves (61, 62, 64, 65, 66). The back and counter hooks carry the weapon and
/// target tabs, so a target-conditioned entry fires only once the target is supplied.
#[test]
fn unarmed_special_moves_are_flags_their_perks_set() {
    use crate::perk_entry_points::{UnarmedSpecialMove, compose_paralyzing_palm, compose_unarmed_special_move};
    let idx = index(
        GameKind::Fallout3NV,
        vec![
            perk(1, vec![entry_point(0, 0, fnv::HAS_PARALYZING_PALM, 1, float(1.0), vec![])]),
            perk(2, vec![entry_point(0, 0, fnv::HAS_UNARMED_FORWARD_POWER_ATTACK, 1, float(1.0), vec![])]),
            perk(3, vec![entry_point(0, 0, fnv::HAS_UNARMED_BACK_POWER_ATTACK, 1, float(1.0), vec![])]),
            perk(4, vec![entry_point(0, 0, fnv::HAS_UNARMED_COUNTER_ATTACK, 1, float(1.0), vec![])]),
            perk(5, vec![entry_point(0, 0, fnv::HAS_UNARMED_LEFT_POWER_ATTACK, 1, float(1.0), vec![])]),
            perk(6, vec![entry_point(0, 0, fnv::HAS_UNARMED_RIGHT_POWER_ATTACK, 1, float(1.0), vec![])]),
        ],
    );
    let (world, actor) = world_with(&idx, &[(1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1)]);
    assert!(compose_paralyzing_palm(&world, actor), "Paralyzing Palm (29)");
    for (move_, name) in [
        (UnarmedSpecialMove::ForwardPowerAttack, "forward (61)"),
        (UnarmedSpecialMove::BackPowerAttack, "back (62)"),
        (UnarmedSpecialMove::CounterAttack, "counter (64)"),
        (UnarmedSpecialMove::LeftPowerAttack, "left (65)"),
        (UnarmedSpecialMove::RightPowerAttack, "right (66)"),
    ] {
        assert!(compose_unarmed_special_move(&world, actor, move_, None), "{name}");
        assert_eq!(move_.calculation().hook(PerkEntryPointDialect::Fallout3NV), Some(match move_ {
            UnarmedSpecialMove::ForwardPowerAttack => 61,
            UnarmedSpecialMove::BackPowerAttack => 62,
            UnarmedSpecialMove::CounterAttack => 64,
            UnarmedSpecialMove::LeftPowerAttack => 65,
            UnarmedSpecialMove::RightPowerAttack => 66,
        }));
    }
    let (bare, actor) = world_with(&idx, &[]);
    assert!(!compose_paralyzing_palm(&bare, actor), "no perk, no Paralyzing Palm");
    for move_ in [
        UnarmedSpecialMove::ForwardPowerAttack,
        UnarmedSpecialMove::BackPowerAttack,
        UnarmedSpecialMove::CounterAttack,
        UnarmedSpecialMove::LeftPowerAttack,
        UnarmedSpecialMove::RightPowerAttack,
    ] {
        assert!(!compose_unarmed_special_move(&bare, actor, move_, None), "no perk, no {}", move_.name());
    }

    // Back (62) and counter (64) supply the target tab: a target-conditioned entry is gated until one is given.
    let idx = index(
        GameKind::Fallout3NV,
        vec![perk(
            7,
            vec![entry_point(
                0,
                0,
                fnv::HAS_UNARMED_BACK_POWER_ATTACK,
                1,
                float(1.0),
                vec![tab(2, vec![condition(GET_DEAD, 1.0)])],
            )],
        )],
    );
    let (mut world, actor) = world_with(&idx, &[(7, 1)]);
    let target = world.spawn();
    assert!(!compose_unarmed_special_move(&world, actor, UnarmedSpecialMove::BackPowerAttack, Some(target)));
    world.insert(target, Dead);
    assert!(compose_unarmed_special_move(&world, actor, UnarmedSpecialMove::BackPowerAttack, Some(target)));
    assert!(!compose_unarmed_special_move(&world, actor, UnarmedSpecialMove::BackPowerAttack, None), "no target subject");

    let skyrim = index(
        GameKind::Skyrim,
        vec![perk(1, vec![entry_point(0, 0, fnv::HAS_PARALYZING_PALM, 1, float(1.0), vec![])])],
    );
    let (world, actor) = world_with(&skyrim, &[(1, 1)]);
    assert!(!compose_paralyzing_palm(&world, actor), "hook 29 is FO3/FNV only");
}

/// #8146 — Comprehension (FO3 / FNV hook 11, Add 1.0) turns a skill book's one-point base into two;
/// without the perk the base stands, and a game with no hook 11 leaves the base alone.
#[test]
fn comprehension_adds_one_book_skill_point() {
    let idx = index(
        GameKind::Fallout3NV,
        vec![perk(0x31DE1, vec![entry_point(0, 0, fnv::ADJUST_BOOK_SKILL_POINTS, 2, float(1.0), vec![])])],
    );
    let (held, actor) = world_with(&idx, &[(0x31DE1, 1)]);
    assert_eq!(compose_book_skill_points(&held, actor, 1.0), 2.0, "Comprehension: 1 + 1");
    let (unheld, actor) = world_with(&idx, &[]);
    assert_eq!(compose_book_skill_points(&unheld, actor, 1.0), 1.0, "no perk, base one point");
    let skyrim = index(
        GameKind::Skyrim,
        vec![perk(0x31DE1, vec![entry_point(0, 0, fnv::ADJUST_BOOK_SKILL_POINTS, 2, float(1.0), vec![])])],
    );
    let (world, actor) = world_with(&skyrim, &[(0x31DE1, 1)]);
    assert_eq!(compose_book_skill_points(&world, actor, 1.0), 1.0, "hook 11 is FO3/FNV only");
    assert_eq!(PerkCalculation::BookSkillPoints.hook(PerkEntryPointDialect::Fallout3NV), Some(11));
}

/// #8147 — Jury Rigging (FNV hook 48) is a flag from 0; *Modify Item Damage* (hook 68) scales a wear amount
/// (Regular/Full Maintenance cut it, Built to Destroy raises it), and neither hook fires on a game without the
/// FO3/FNV dialect.
#[test]
fn jury_rigging_flag_and_item_damage_compose() {
    use super::{compose_item_damage, compose_jury_rigging};
    let idx = index(
        GameKind::Fallout3NV,
        vec![
            perk(0x165815, vec![entry_point(0, 0, fnv::HAS_JURY_RIGGING, 1, float(1.0), vec![])]),
            perk(0x15C610, vec![entry_point(0, 0, fnv::MODIFY_ITEM_DAMAGE, 3, float(0.5), vec![])]),
            perk(0x15D2BC, vec![entry_point(0, 0, fnv::MODIFY_ITEM_DAMAGE, 3, float(0.25), vec![])]),
            perk(0x137B02, vec![entry_point(0, 0, fnv::MODIFY_ITEM_DAMAGE, 3, float(1.15), vec![])]),
        ],
    );
    let (bare, actor) = world_with(&idx, &[]);
    assert!(!compose_jury_rigging(&bare, actor), "flag starts at 0");
    assert_eq!(compose_item_damage(&bare, actor, 0.2), 0.2, "no perk, base wear");
    let (rigged, actor) = world_with(&idx, &[(0x165815, 1)]);
    assert!(compose_jury_rigging(&rigged, actor), "Jury Rigging sets the flag");
    for (perk, factor) in [(0x15C610, 0.5), (0x15D2BC, 0.25), (0x137B02, 1.15)] {
        let (world, actor) = world_with(&idx, &[(perk, 1)]);
        assert!((compose_item_damage(&world, actor, 0.2) - 0.2 * factor).abs() < 1e-5, "{perk:X}");
    }
    let skyrim = index(
        GameKind::Skyrim,
        vec![perk(0x137B02, vec![entry_point(0, 0, fnv::MODIFY_ITEM_DAMAGE, 3, float(1.15), vec![])])],
    );
    let (world, actor) = world_with(&skyrim, &[(0x137B02, 1)]);
    assert!(!compose_jury_rigging(&world, actor));
    assert_eq!(compose_item_damage(&world, actor, 0.2), 0.2, "hook 68 is FO3/FNV only");
    assert_eq!(PerkCalculation::JuryRigging.hook(PerkEntryPointDialect::Fallout3NV), Some(48));
    assert_eq!(PerkCalculation::ItemDamage.hook(PerkEntryPointDialect::Fallout3NV), Some(68));
}

/// #8148 — *Modify Chance for Ammo Item* (FNV hook 57) composes a base casing chance (HandLoader/VigilantRecycler
/// author Multiply 2.0), clamps to 0..=100, and leaves a world without the perk unchanged.
#[test]
fn ammo_case_chance_composes_and_clamps() {
    use super::compose_ammo_case_chance;
    let idx = index(
        GameKind::Fallout3NV,
        vec![perk(
            0x16581B,
            vec![entry_point(0, 0, fnv::MODIFY_CHANCE_FOR_AMMO_ITEM, 3, float(2.0), vec![])],
        )],
    );
    let (world, actor) = world_with(&idx, &[(0x16581B, 1)]);
    assert_eq!(compose_ammo_case_chance(&world, actor, 25.0), 50.0);
    assert_eq!(compose_ammo_case_chance(&world, actor, 80.0), 100.0, "clamped to 100");
    assert_eq!(compose_ammo_case_chance(&world, actor, 0.0), 0.0);
    let (bare, actor) = world_with(&idx, &[]);
    assert_eq!(compose_ammo_case_chance(&bare, actor, 25.0), 25.0);
    let skyrim = index(
        GameKind::Skyrim,
        vec![perk(0x1, vec![entry_point(0, 0, fnv::MODIFY_CHANCE_FOR_AMMO_ITEM, 3, float(2.0), vec![])])],
    );
    let (world, actor) = world_with(&skyrim, &[(0x1, 1)]);
    assert_eq!(compose_ammo_case_chance(&world, actor, 25.0), 25.0, "hook 57 is FO3/FNV only");
    assert_eq!(PerkCalculation::AmmoCaseChance.hook(PerkEntryPointDialect::Fallout3NV), Some(57));
}

/// #8141 — the VATS helper flags (28 Mysterious Stranger, 41 Miss Fortune) and Meltdown flag (46) compose
/// from 0, and hook 67 scales the helper chance (Friendly Help ×2) clamped to a fraction.
#[test]
fn vats_helper_flags_and_chance_compose() {
    use super::{compose_has_meltdown, compose_miss_fortune, compose_mysterious_stranger, compose_vats_helper_chance};
    let idx = index(
        GameKind::Fallout3NV,
        vec![
            perk(0x31DBC, vec![entry_point(0, 0, fnv::MYSTERIOUS_STRANGER, 1, float(1.0), vec![])]),
            perk(0x137800, vec![entry_point(0, 0, fnv::MISS_FORTUNE, 1, float(1.0), vec![])]),
            perk(0x14609A, vec![entry_point(0, 0, fnv::HAS_MELTDOWN, 1, float(1.0), vec![])]),
            perk(0x15EAE3, vec![entry_point(0, 0, fnv::VATS_HELPER_CHANCE, 3, float(2.0), vec![])]),
        ],
    );
    let (world, actor) = world_with(&idx, &[(0x31DBC, 1), (0x137800, 1), (0x14609A, 1), (0x15EAE3, 1)]);
    assert!(compose_mysterious_stranger(&world, actor));
    assert!(compose_miss_fortune(&world, actor));
    assert!(compose_has_meltdown(&world, actor));
    assert!((compose_vats_helper_chance(&world, actor, 0.1) - 0.2).abs() < 1e-6);
    assert_eq!(compose_vats_helper_chance(&world, actor, 0.8), 1.0, "clamped to one");
    let (bare, actor) = world_with(&idx, &[]);
    assert!(!compose_mysterious_stranger(&bare, actor));
    assert!(!compose_miss_fortune(&bare, actor));
    assert!(!compose_has_meltdown(&bare, actor));
    assert_eq!(compose_vats_helper_chance(&bare, actor, 0.1), 0.1);
    let skyrim = index(GameKind::Skyrim, vec![perk(1, vec![entry_point(0, 0, fnv::MYSTERIOUS_STRANGER, 1, float(1.0), vec![])])]);
    let (world, actor) = world_with(&skyrim, &[(1, 1)]);
    assert!(!compose_mysterious_stranger(&world, actor), "VATS helper hooks are FO3/FNV only");
    for calculation in [
        PerkCalculation::MysteriousStranger,
        PerkCalculation::MissFortune,
        PerkCalculation::HasMeltdown,
        PerkCalculation::VatsHelperChance,
    ] {
        assert!(calculation.hook(PerkEntryPointDialect::Fallout3NV).is_some());
    }
}

/// #8142 — the weapon-handling hooks compose over their weapon-tab values: Fast Shot ×1.2 and Trigger
/// Discipline ×0.8 on gun spread, Weapon Handling's subtract-2 Strength requirement, Rapid Reload ×1.25,
/// QuickDraw ×1.5 and Run 'n Gun ×2.0. Games without the FO3/FNV dialect leave every base unchanged.
#[test]
fn weapon_handling_hooks_compose_and_gate_on_the_weapon_tab() {
    use super::{
        compose_aiming_move_speed, compose_equip_speed, compose_gun_spread, compose_reload_speed,
        compose_weapon_strength_req,
    };
    use byroredux_core::ecs::components::{EquippedWeapon, InventoryIndex};
    use byroredux_plugin::esm::records::common::CommonItemFields;
    use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue, RunOn};
    use byroredux_plugin::esm::records::{ItemKind, ItemRecord};
    // A weapon-skill condition (fn 109, IsWeaponSkillType) on tab 1: 41 Guns, 34 Energy Weapons.
    let skill_cond = |skill: u32| vec![PerkConditionTab {
        tab: 1,
        conditions: vec![Condition {
            function_index: 109,
            param_1: skill,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(1.0),
            run_on: RunOn::Subject,
            ..Default::default()
        }],
    }];
    let build = |ranks: &[(u32, u8)], skill: Option<u32>| {
        let mut idx = index(
            GameKind::Fallout3NV,
            vec![
                perk(0x135EC7, vec![entry_point(0, 0, fnv::CALCULATE_GUN_SPREAD, 3, float(1.2), skill_cond(41))]),
                perk(0x135EC8, vec![entry_point(0, 0, fnv::CALCULATE_GUN_SPREAD, 3, float(0.8), skill_cond(34))]),
                perk(0xA9016, vec![entry_point(0, 0, fnv::CALCULATE_GUN_SPREAD, 2, float(1.0), vec![])]),
                perk(0xCED89, vec![entry_point(0, 0, fnv::CALCULATE_GUN_SPREAD, 1, float(0.0), vec![])]),
                perk(0x1377FD, vec![entry_point(0, 0, fnv::RELOAD_SPEED, 3, float(1.25), vec![])]),
                perk(0x1377FE, vec![entry_point(0, 0, fnv::EQUIP_SPEED, 3, float(1.5), vec![])]),
                perk(0x146097, vec![entry_point(0, 0, fnv::MODIFY_WEAPON_STRENGTH_REQ, 1, float(2.0), vec![])]),
                perk(0x14609D, vec![entry_point(0, 0, fnv::MODIFY_AIMING_MOVE_SPEED, 3, float(2.0), vec![])]),
            ],
        );
        idx.items.insert(0x41, ItemRecord {
            form_id: 0x41,
            common: CommonItemFields::default(),
            kind: ItemKind::weapon_stub(10, 12).with_weapon_skill(skill.unwrap_or(41)),
        });
        let (mut world, actor) = world_with(&idx, ranks);
        world.register::<EquippedWeapon>();
        if skill.is_some() {
            world.insert(
                actor,
                EquippedWeapon { inventory_index: InventoryIndex(0), base_form_id: 0x41, damage: 1.0, reach: 0.0, speed: 0.0 },
            );
        }
        (world, actor)
    };
    let all = [(0x135EC7, 1), (0x135EC8, 1), (0x1377FD, 1), (0x1377FE, 1), (0x146097, 1), (0x14609D, 1)];
    // The real weapon-subject condition runs against the equipped weapon's skill: 41 gets Fast Shot, 34
    // Trigger Discipline.
    let (world, actor) = build(&all, Some(41));
    assert!((compose_gun_spread(&world, actor, 10.0) - 12.0).abs() < 1e-5, "Fast Shot ×1.2");
    assert!((compose_reload_speed(&world, actor, 1.0) - 1.25).abs() < 1e-5, "Rapid Reload");
    assert!((compose_equip_speed(&world, actor, 1.0) - 1.5).abs() < 1e-5, "QuickDraw");
    assert!((compose_weapon_strength_req(&world, actor, 7.0) - 5.0).abs() < 1e-5, "Weapon Handling subtracts 2");
    assert_eq!(compose_weapon_strength_req(&world, actor, 1.0), 0.0, "clamped at zero");
    assert!((compose_aiming_move_speed(&world, actor, 1.0) - 2.0).abs() < 1e-5, "Run 'n Gun ×2");
    let (world, actor) = build(&all, Some(34));
    assert!((compose_gun_spread(&world, actor, 10.0) - 8.0).abs() < 1e-5, "Trigger Discipline ×0.8");
    let (bare, actor) = build(&[], Some(41));
    assert_eq!(compose_gun_spread(&bare, actor, 10.0), 10.0);
    assert_eq!(compose_reload_speed(&bare, actor, 1.0), 1.0);
    assert_eq!(compose_equip_speed(&bare, actor, 1.0), 1.0);
    assert_eq!(compose_weapon_strength_req(&bare, actor, 7.0), 7.0);
    assert_eq!(compose_aiming_move_speed(&bare, actor, 1.0), 1.0);
    // Set-0 and Add-1 entries compose as the vanilla spread records do; games without the dialect ignore them.
    let (world, actor) = build(&[(0xA9016, 1)], None);
    assert_eq!(compose_gun_spread(&world, actor, 10.0), 11.0, "NVWeaponSpreadPenalty1 adds 1");
    let (world, actor) = build(&[(0xCED89, 1)], None);
    assert_eq!(compose_gun_spread(&world, actor, 10.0), 0.0, "NVSteadyChemPerk sets 0");
    let sky = index(GameKind::Skyrim, vec![perk(1, vec![entry_point(0, 0, fnv::CALCULATE_GUN_SPREAD, 3, float(2.0), vec![])])]);
    let (world, actor) = world_with(&sky, &[(1, 1)]);
    assert_eq!(compose_gun_spread(&world, actor, 10.0), 10.0, "hooks are FO3/FNV only");
    for calculation in [
        PerkCalculation::GunSpread,
        PerkCalculation::ReloadSpeed,
        PerkCalculation::EquipSpeed,
        PerkCalculation::WeaponStrengthReq,
        PerkCalculation::AimingMoveSpeed,
    ] {
        assert!(calculation.hook(PerkEntryPointDialect::Fallout3NV).is_some());
    }
}

/// #8143 — the thrown-weapon and explosion-radius hooks compose over their weapon-tab values: HeaveHo
/// ×1.5 on throwing velocity, LooseCannon ×0.75 only for the weapons of `PerkLooseCannonWeapons` (an
/// `IsInList` condition on tab 1), and SplashDamage ×1.25 on an explosion radius. Games without the
/// FO3/FNV dialect leave every base unchanged.
#[test]
fn throwing_and_explosion_hooks_compose_on_the_weapon_tab() {
    use super::{compose_explosion_radius, compose_throwing_velocity};
    use byroredux_plugin::esm::records::FlstRecord;
    const LOOSE_CANNON_LIST: u32 = 0x4101;
    let in_list = Condition { param_1: LOOSE_CANNON_LIST, ..condition(IS_IN_LIST, 1.0) };
    let mut idx = fnv_arsenal(vec![
        perk(1, vec![entry_point(0, 0, fnv::MODIFY_THROWING_VELOCITY, 3, float(1.5), vec![])]),
        perk(
            2,
            vec![entry_point(0, 0, fnv::MODIFY_THROWING_VELOCITY, 3, float(0.75), vec![tab(1, vec![in_list])])],
        ),
        perk(3, vec![entry_point(0, 0, fnv::ADJUST_EXPLOSION_RADIUS, 3, float(1.25), vec![])]),
    ]);
    idx.form_lists.insert(
        LOOSE_CANNON_LIST,
        FlstRecord { form_id: LOOSE_CANNON_LIST, entries: vec![GRENADE], ..Default::default() },
    );
    let (mut world, attacker, _) = fnv_world(&idx, &[(1, 1)]);
    equip(&mut world, attacker, GRENADE);
    assert!((compose_throwing_velocity(&world, attacker, 1200.0) - 1800.0).abs() < 1e-3, "HeaveHo ×1.5");
    let (mut world, attacker, _) = fnv_world(&idx, &[(2, 1)]);
    equip(&mut world, attacker, GRENADE);
    assert!((compose_throwing_velocity(&world, attacker, 1200.0) - 900.0).abs() < 1e-3, "LooseCannon ×0.75");
    equip(&mut world, attacker, KNIFE);
    assert!((compose_throwing_velocity(&world, attacker, 1200.0) - 1200.0).abs() < 1e-3, "a weapon not in the list");
    let (mut world, attacker, _) = fnv_world(&idx, &[(1, 1), (2, 1)]);
    equip(&mut world, attacker, GRENADE);
    assert!((compose_throwing_velocity(&world, attacker, 1200.0) - 1350.0).abs() < 1e-3, "both velocity entries");
    let (world, attacker, _) = fnv_world(&idx, &[(3, 1)]);
    assert!((compose_explosion_radius(&world, attacker, Some(GRENADE), 900.0) - 1125.0).abs() < 1e-3, "SplashDamage ×1.25");
    assert!((compose_explosion_radius(&world, attacker, None, 900.0) - 1125.0).abs() < 1e-3, "no condition needs the subject");

    let (world, attacker, _) = fnv_world(&idx, &[]);
    assert_eq!(compose_throwing_velocity(&world, attacker, 1200.0), 1200.0);
    assert_eq!(compose_explosion_radius(&world, attacker, Some(GRENADE), 900.0), 900.0);
    let sky = index(
        GameKind::Skyrim,
        vec![perk(1, vec![entry_point(0, 0, fnv::MODIFY_THROWING_VELOCITY, 3, float(2.0), vec![])])],
    );
    let (world, attacker) = world_with(&sky, &[(1, 1)]);
    assert_eq!(compose_throwing_velocity(&world, attacker, 1200.0), 1200.0, "hooks are FO3/FNV only");
    assert_eq!(compose_explosion_radius(&world, attacker, Some(GRENADE), 900.0), 900.0);
    for calculation in [PerkCalculation::ThrowingVelocity, PerkCalculation::ExplosionRadius] {
        assert!(calculation.hook(PerkEntryPointDialect::Fallout3NV).is_some());
        assert!(calculation.hook(PerkEntryPointDialect::Skyrim).is_none());
    }
}

/// #8139 — the critical and knockdown hooks compose over their weapon and target tabs: Calculate My Critical
/// Hit Chance adds/multiplies for the right weapons, Modify Enemy Critical Hit Chance halves the target's
/// chance, and Knockdown Chance sets the chance only for a melee weapon in its lists and animation type.
#[test]
fn critical_and_knockdown_hooks_compose_on_their_tabs() {
    use super::{
        compose_critical_chance, compose_enemy_critical_hit_chance, compose_knockdown_chance,
    };
    use byroredux_plugin::esm::records::FlstRecord;
    const LASER_LIST: u32 = 0x4201;
    const MELEE_LIST: u32 = 0x4202;
    const AUTOMATIC_LIST: u32 = 0x4203;
    let in_list = |list| Condition { param_1: list, ..condition(IS_IN_LIST, 1.0) };
    let on = |f: u32, p1: u32, comparand: f32| Condition {
        function_index: f,
        param_1: p1,
        comparand: ConditionValue::Literal(comparand),
        run_on: RunOn::Subject,
        ..Default::default()
    };
    let mut idx = fnv_arsenal(vec![
        perk(1, vec![entry_point(0, 0, fnv::CALCULATE_MY_CRITICAL_HIT_CHANCE, 2, float(10.0), vec![tab(1, vec![in_list(LASER_LIST)])])]),
        perk(2, vec![entry_point(0, 0, fnv::CALCULATE_MY_CRITICAL_HIT_CHANCE, 3, float(1.15), vec![tab(1, vec![is_skill(MELEE_WEAPONS)])])]),
        perk(3, vec![entry_point(0, 0, fnv::MODIFY_ENEMY_CRITICAL_HIT_CHANCE, 3, float(0.5), vec![])]),
        perk(4, vec![entry_point(0, 0, fnv::KNOCKDOWN_CHANCE, 1, float(0.15), vec![
            tab(0, vec![
                Condition { comparator: ComparisonOp::Ne, ..on(399, AUTOMATIC_LIST, 1.0) },
                on(399, MELEE_LIST, 1.0),
                Condition { comparator: ComparisonOp::Lt, ..on(108, 0, 3.0) },
            ]),
        ])]),
        perk(5, vec![entry_point(0, 0, fnv::KNOCKDOWN_CHANCE, 1, float(0.3), vec![
            tab(0, vec![
                Condition { comparator: ComparisonOp::Ne, ..on(399, AUTOMATIC_LIST, 1.0) },
                on(399, MELEE_LIST, 1.0),
                on(108, 0, 3.0),
            ]),
        ])]),
    ]);
    idx.form_lists.insert(LASER_LIST, FlstRecord { form_id: LASER_LIST, entries: vec![PISTOL], ..Default::default() });
    idx.form_lists.insert(MELEE_LIST, FlstRecord { form_id: MELEE_LIST, entries: vec![KNIFE], ..Default::default() });
    idx.form_lists.insert(AUTOMATIC_LIST, FlstRecord { form_id: AUTOMATIC_LIST, entries: vec![], ..Default::default() });
    let (world, actor, target) = fnv_world(&idx, &[(1, 1), (2, 1)]);
    assert!((compose_critical_chance(&world, actor, target, Some(PISTOL), 10.0) - 20.0).abs() < 1e-4, "laser list adds 10");
    assert!((compose_critical_chance(&world, actor, target, Some(KNIFE), 10.0) - 11.5).abs() < 1e-4, "melee ×1.15");

    let (world, defender, attacker) = fnv_world(&idx, &[(3, 1)]);
    assert!((compose_enemy_critical_hit_chance(&world, defender, attacker, Some(PISTOL), 20.0) - 10.0).abs() < 1e-4, "Dream Crusher ×0.5");
    let (world, _actor, attacker) = fnv_world(&idx, &[]);
    assert!((compose_enemy_critical_hit_chance(&world, attacker, attacker, Some(PISTOL), 20.0) - 20.0).abs() < 1e-4, "no perk");

    let (mut world, actor, _) = fnv_world(&idx, &[(4, 1), (5, 1)]);
    equip(&mut world, actor, KNIFE);
    // Set the weapon type code by editing the weapon record used: KNIFE has anim_type 0 -> GetWeaponAnimType 1 (<3).
    assert!((compose_knockdown_chance(&world, actor, Some(KNIFE), 0.0) - 0.15).abs() < 1e-4, "one-handed 15%");
    // A gun is not in the melee list.
    equip(&mut world, actor, PISTOL);
    assert!((compose_knockdown_chance(&world, actor, Some(PISTOL), 0.0) - 0.0).abs() < 1e-4);
    for calculation in [PerkCalculation::CriticalChance, PerkCalculation::EnemyCriticalHitChance, PerkCalculation::KnockdownChance] {
        assert!(calculation.hook(PerkEntryPointDialect::Fallout3NV).is_some());
        assert!(calculation.hook(PerkEntryPointDialect::Skyrim).is_none());
    }
}

/// #6760 -- the entry-point dialect is the profile's row, not a `GameKind`
/// match: an index whose game and profile disagree decodes by the profile.
#[test]
fn entry_point_dialect_follows_the_profile_not_the_game() {
    use byroredux_core::character::CharacterRulesProfile;
    let perks = || vec![perk(0x94EBA, vec![entry_point(0, 0, DAMAGE, 3, float(1.05), vec![])])];

    // A Skyrim-game index carrying the FNV profile composes the FNV hook.
    let mut idx = index(GameKind::Skyrim, perks());
    idx.character_rules = CharacterRulesProfile::FALLOUT_NEW_VEGAS;
    let (world, actor) = world_with(&idx, &[(0x94EBA, 1)]);
    let out = compose_entry_point(&world, actor, DAMAGE, 20.0, &[]);
    assert!((out - 21.0).abs() < 1e-5, "{out}");

    // An FNV-game index carrying a no-dialect profile composes nothing.
    let mut idx = index(GameKind::Fallout3NV, perks());
    idx.character_rules = CharacterRulesProfile::STARFIELD;
    let (world, actor) = world_with(&idx, &[(0x94EBA, 1)]);
    assert_eq!(compose_entry_point(&world, actor, DAMAGE, 20.0, &[]), 20.0);
}

// --- PERK-BODY: Ability and Quest entries follow the actor's perks --------------------------------

mod bodies {
    use super::*;
    use crate::magic::{SpellCatalog, SpellList};
    use crate::quest_stages::{QuestFormId, QuestStageState};
    use byroredux_plugin::esm::records::{
        ActorValueRef, MagicArchetype, MagicEffectItem, MgefRecord, SpelRecord, SpellType,
    };

    const HEALTH: u32 = 0x100;
    const FORTIFY_HEALTH: u32 = 0x10;
    /// Fortify Health abilities of 25 and 40: vanilla's authored-per-rank ability shape (FO3 `IronFist`).
    const ABILITY_RANK_1: u32 = 0x20;
    const ABILITY_RANK_2: u32 = 0x21;
    const PERK: u32 = 0x0001_0000;
    const QUEST: u32 = 0x0002_0000;

    fn ability(rank: u8, spell: u32) -> PerkEntry {
        PerkEntry { rank, priority: 0, body: PerkEntryBody::Ability { spell_form_id: spell }, condition_tabs: Vec::new() }
    }

    fn quest_entry(rank: u8, stage: u16) -> PerkEntry {
        PerkEntry { rank, priority: 0, body: PerkEntryBody::Quest { quest_form_id: QUEST, stage }, condition_tabs: Vec::new() }
    }

    fn body_world(entries: Vec<PerkEntry>, owned: &[(u32, u8)]) -> (World, EntityId) {
        let mut idx = index(GameKind::Fallout3NV, vec![perk(PERK, entries)]);
        idx.actor_values.insert(HEALTH, AvifRecord { form_id: HEALTH, ..Default::default() });
        idx.magic_effects.insert(
            FORTIFY_HEALTH,
            MgefRecord {
                form_id: FORTIFY_HEALTH,
                effect_flags: byroredux_plugin::esm::records::MGEF_FLAG_RECOVER, // a persistent fortify, not a per-second change
                archetype: Some(MagicArchetype::ValueModifier),
                primary_actor_value: Some(ActorValueRef::Form(HEALTH)),
                ..Default::default()
            },
        );
        for (form_id, magnitude) in [(ABILITY_RANK_1, 25.0), (ABILITY_RANK_2, 40.0)] {
            idx.spells.insert(
                form_id,
                SpelRecord {
                    form_id,
                    spell_type: SpellType::Ability,
                    effects: vec![MagicEffectItem {
                        effect_form_id: FORTIFY_HEALTH,
                        magnitude,
                        area: 0,
                        duration: 0,
                        actor_value: None,
                        script_form_id: 0,
                        range: None,
                        script_school: None,
                        conditions: Vec::new(),
                    }],
                    ..Default::default()
                },
            );
        }
        let (mut world, actor) = world_with(&idx, owned);
        world.insert_resource(SpellCatalog::from_index(&idx));
        world.insert_resource(QuestStageState::default());
        world.insert_resource(crate::quest_stages::QuestObjectiveState::default());
        let mut values = ActorValues::new();
        values.set_base(HEALTH, 100.0);
        world.insert(actor, values);
        world.insert(actor, SpellList::default());
        (world, actor)
    }

    fn spells(world: &World, actor: EntityId) -> Vec<u32> {
        world.get::<SpellList>(actor).map(|list| list.0.clone()).unwrap_or_default()
    }

    fn health(world: &World, actor: EntityId) -> f32 {
        world.get::<ActorValues>(actor).unwrap().current(HEALTH)
    }

    fn set_rank(world: &World, actor: EntityId, rank: u8) {
        let mut perks = world.query_mut::<Perks>().unwrap();
        let owned = perks.get_mut(actor).unwrap();
        owned.remove(PERK);
        owned.set_rank(PERK, rank);
    }

    /// PERK-BODY-001 / A2 -- the spell is in the list for as long as the perk is held at the rank the entry is
    /// authored for, and its value changes come and go with it.
    #[test]
    fn ability_entry_spell_follows_the_perk() {
        let (world, actor) = body_world(vec![ability(0, ABILITY_RANK_1), ability(1, ABILITY_RANK_2)], &[]);
        reconcile_perk_bodies(&world);
        assert!(spells(&world, actor).is_empty(), "not held: no spell");

        set_rank(&world, actor, 1);
        reconcile_perk_bodies(&world);
        assert_eq!(spells(&world, actor), vec![ABILITY_RANK_1]);
        assert_eq!(health(&world, actor), 125.0);

        // Rank 2 replaces rank 1's ability: each rank's entry is the total at that rank.
        set_rank(&world, actor, 2);
        reconcile_perk_bodies(&world);
        assert_eq!(spells(&world, actor), vec![ABILITY_RANK_2]);
        assert_eq!(health(&world, actor), 140.0);

        // Nothing changed: nothing is applied again.
        reconcile_perk_bodies(&world);
        assert_eq!(health(&world, actor), 140.0);

        // The perk goes (a script's RemovePerk): the spell goes with it.
        world.query_mut::<Perks>().unwrap().get_mut(actor).unwrap().remove(PERK);
        reconcile_perk_bodies(&world);
        assert!(spells(&world, actor).is_empty());
        assert_eq!(health(&world, actor), 100.0);
    }

    /// PERK-BODY-002 -- a reload finds the spell in the saved `SpellList` and its value change in the saved
    /// `ActorValues`; the first reconcile after it adds neither again.
    #[test]
    fn a_reload_finds_the_ability_already_applied() {
        let (world, actor) = body_world(vec![ability(0, ABILITY_RANK_1)], &[(PERK, 1)]);
        // What the save holds: the spell listed once and its +25 in the actor values.
        world.query_mut::<SpellList>().unwrap().get_mut(actor).unwrap().0.push(ABILITY_RANK_1);
        world.query_mut::<ActorValues>().unwrap().get_mut(actor).unwrap().set_base(HEALTH, 125.0);

        reconcile_perk_bodies(&world);
        reconcile_perk_bodies(&world);
        assert_eq!(spells(&world, actor), vec![ABILITY_RANK_1], "listed exactly once");
        assert_eq!(health(&world, actor), 125.0, "counted once");
        // And it still leaves with the perk after the reload.
        world.query_mut::<Perks>().unwrap().get_mut(actor).unwrap().remove(PERK);
        reconcile_perk_bodies(&world);
        assert!(spells(&world, actor).is_empty());
    }

    /// PERK-BODY-004 -- an NPC's perks (stamped from `PRKR` at spawn) grant their abilities like the player's.
    #[test]
    fn an_npcs_perk_grants_its_ability() {
        let (mut world, player) = body_world(vec![ability(0, ABILITY_RANK_1)], &[]);
        world.insert_resource(crate::papyrus_demo::PapyrusPlayerEntity(player));
        let npc = world.spawn();
        let mut perks = Perks::default();
        perks.set_rank(PERK, 1);
        world.insert(npc, perks);
        world.insert(npc, SpellList::default());
        reconcile_perk_bodies(&world);
        assert_eq!(spells(&world, npc), vec![ABILITY_RANK_1]);
        assert!(spells(&world, player).is_empty(), "the player holds no perk");
    }

    fn stage(world: &World) -> u16 {
        world.resource::<QuestStageState>().get_stage(QuestFormId(QUEST))
    }

    /// PERK-BODY-003 -- gaining the rank a Quest entry is authored for starts the quest at the entry's stage; a
    /// perk the actor already held when it was first seen (a loaded save) does not fire again.
    #[test]
    fn a_quest_entry_fires_when_its_rank_is_gained() {
        // Vanilla `IntenseTraining`'s shape: one entry per rank, each its own stage of the same quest.
        let (mut world, player) = body_world(vec![quest_entry(0, 101), quest_entry(1, 102)], &[]);
        world.insert_resource(crate::papyrus_demo::PapyrusPlayerEntity(player));
        reconcile_perk_bodies(&world); // baseline: no perks
        assert!(!world.resource::<QuestStageState>().is_started(QuestFormId(QUEST)));

        set_rank(&world, player, 1);
        reconcile_perk_bodies(&world);
        assert!(world.resource::<QuestStageState>().is_started(QuestFormId(QUEST)));
        assert_eq!(stage(&world), 101);

        set_rank(&world, player, 2);
        reconcile_perk_bodies(&world);
        assert_eq!(stage(&world), 102, "the second rank's entry, not a replay of the first");

        // Nothing changed: no re-fire (the stage is moved by hand and must stay).
        world.resource_mut::<QuestStageState>().set_stage(QuestFormId(QUEST), 500);
        reconcile_perk_bodies(&world);
        assert_eq!(stage(&world), 500);
    }

    #[test]
    fn a_perk_held_at_the_first_sight_of_an_actor_is_a_baseline_not_an_acquisition() {
        let (mut world, player) = body_world(vec![quest_entry(0, 101)], &[(PERK, 1)]);
        world.insert_resource(crate::papyrus_demo::PapyrusPlayerEntity(player));
        reconcile_perk_bodies(&world);
        assert!(!world.resource::<QuestStageState>().is_started(QuestFormId(QUEST)));
    }

    #[test]
    fn only_the_players_perks_start_quests() {
        let (mut world, player) = body_world(vec![quest_entry(0, 101)], &[]);
        world.insert_resource(crate::papyrus_demo::PapyrusPlayerEntity(player));
        let npc = world.spawn();
        world.insert(npc, Perks::default());
        reconcile_perk_bodies(&world); // baselines both
        world.query_mut::<Perks>().unwrap().get_mut(npc).unwrap().set_rank(PERK, 1);
        reconcile_perk_bodies(&world);
        assert!(!world.resource::<QuestStageState>().is_started(QuestFormId(QUEST)));
    }

    /// A Quest entry whose tab carries a condition nothing supplies a subject for does not fire (the
    /// fail-closed rule the composer keeps).
    #[test]
    fn a_quest_entry_gated_on_an_unsupplied_subject_stays_quiet() {
        let mut gated = quest_entry(0, 101);
        gated.condition_tabs = vec![tab(1, vec![condition(GET_DEAD, 0.0)])];
        let (mut world, player) = body_world(vec![gated], &[]);
        world.insert_resource(crate::papyrus_demo::PapyrusPlayerEntity(player));
        reconcile_perk_bodies(&world);
        set_rank(&world, player, 1);
        reconcile_perk_bodies(&world);
        assert!(!world.resource::<QuestStageState>().is_started(QuestFormId(QUEST)));
    }
}

// --- PERK-GATE: taking a perk at the level-up menu -----------------------------------------------

mod gates {
    use super::*;
    use byroredux_core::character::CharacterLevel;

    fn gated(form_id: u32, level: u8, playable: bool, num_ranks: u8, next: u32, conditions: Vec<Condition>) -> PerkRecord {
        PerkRecord { form_id, editor_id: format!("Perk{form_id:X}"), level, playable, num_ranks, next_perk: next, conditions, ..Default::default() }
    }

    fn player_world(game: GameKind, perks: Vec<PerkRecord>, level: u16, owned: &[(u32, u8)]) -> (World, EntityId) {
        let idx = index(game, perks);
        let (mut world, player) = world_with(&idx, owned);
        world.register::<CharacterLevel>();
        world.insert(player, CharacterLevel { level, xp: 0 });
        (world, player)
    }

    /// PERK-GATE-003.
    #[test]
    fn an_unplayable_perk_is_refused() {
        let (world, player) = player_world(GameKind::Fallout3NV, vec![gated(1, 0, false, 1, 0, vec![])], 10, &[]);
        assert_eq!(plan_take_perk(&world, player, 1), Err(PerkRefusal::NotPlayable(1)));
    }

    /// PERK-GATE-002 (and Skyrim, where every vanilla perk authors 0).
    #[test]
    fn a_perk_above_the_players_level_is_refused() {
        for game in [GameKind::Fallout3NV, GameKind::Skyrim] {
            let (world, player) = player_world(game, vec![gated(1, 6, true, 1, 0, vec![])], 5, &[]);
            assert_eq!(plan_take_perk(&world, player, 1), Err(PerkRefusal::LevelTooLow { perk: 1, required: 6, level: 5 }));
            world.query_mut::<CharacterLevel>().unwrap().get_mut(player).unwrap().level = 6;
            assert_eq!(plan_take_perk(&world, player, 1), Ok(PerkTake { perk: 1, rank: 1, replaces: None, max_rank: 1 }));
        }
    }

    /// PERK-GATE-001 / A6 -- the failing condition function is named, and passes once it holds.
    #[test]
    fn a_failing_record_condition_is_named() {
        let (mut world, player) = player_world(GameKind::Fallout3NV, vec![gated(1, 0, true, 1, 0, vec![condition(GET_DEAD, 1.0)])], 10, &[]);
        let refusal = plan_take_perk(&world, player, 1).unwrap_err();
        assert_eq!(
            refusal,
            PerkRefusal::Condition { perk: 1, index: GET_DEAD, function: "GetDead".into(), modelled: true },
            "{refusal}"
        );
        assert!(refusal.to_string().contains("GetDead"));
        world.insert(player, Dead);
        assert!(plan_take_perk(&world, player, 1).is_ok());
    }

    /// FNV's SPECIAL / skill requirements are `GetPermanentActorValue` (495): base plus permanent changes,
    /// never a temporary modifier (GECK *GetPermanentActorValue*). Swift Learner's shape: INT >= 4.
    #[test]
    fn a_permanent_actor_value_requirement_reads_base_and_permanent_layers_only() {
        const INTELLIGENCE: u32 = 0x100;
        let needs_int_4 = Condition {
            function_index: 495,
            comparator: ComparisonOp::Ge,
            comparand: ConditionValue::Literal(4.0),
            run_on: RunOn::Subject,
            param_1: INTELLIGENCE,
            ..Default::default()
        };
        let (mut world, player) = player_world(GameKind::Fallout3NV, vec![gated(1, 0, true, 1, 0, vec![needs_int_4])], 10, &[]);
        let mut values = ActorValues::new();
        values.set_base(INTELLIGENCE, 3.0);
        world.insert(player, values);
        let refused = plan_take_perk(&world, player, 1).unwrap_err();
        assert!(matches!(refused, PerkRefusal::Condition { index: 495, modelled: true, .. }), "{refused}");
        assert!(refused.to_string().contains("GetPermanentActorValue"), "{refused}");
        // A chem's +3 is temporary: it does not meet the requirement.
        world.get_mut::<ActorValues>(player).unwrap().mod_temporary(INTELLIGENCE, 3.0);
        assert!(plan_take_perk(&world, player, 1).is_err(), "a temporary modifier is not permanent");
        // A permanent +1 (a skill book, an implant) does.
        world.get_mut::<ActorValues>(player).unwrap().mod_permanent(INTELLIGENCE, 1.0);
        assert!(plan_take_perk(&world, player, 1).is_ok());
    }

    /// A condition the evaluator cannot read is refused by name, not granted on a guessed 0.0.
    #[test]
    fn an_unmodelled_record_condition_is_refused() {
        let unknown = 0x7FFF;
        let (world, player) = player_world(GameKind::Fallout3NV, vec![gated(1, 0, true, 1, 0, vec![condition(unknown, 0.0)])], 10, &[]);
        assert!(matches!(
            plan_take_perk(&world, player, 1),
            Err(PerkRefusal::Condition { index, modelled: false, .. }) if index == unknown
        ));
    }

    #[test]
    fn an_unknown_perk_and_a_maxed_perk_are_refused() {
        let (world, player) = player_world(GameKind::Fallout3NV, vec![gated(1, 0, true, 2, 0, vec![])], 10, &[(1, 2)]);
        assert_eq!(plan_take_perk(&world, player, 9), Err(PerkRefusal::UnknownPerk(9)));
        assert_eq!(plan_take_perk(&world, player, 1), Err(PerkRefusal::AtMaxRank { perk: 1, max_rank: 2 }));
    }

    /// A multi-rank perk with no `NNAM` raises its own rank (FO3/FNV).
    #[test]
    fn a_multi_rank_perk_without_a_next_perk_raises_its_rank() {
        let (world, player) = player_world(GameKind::Fallout3NV, vec![gated(1, 0, true, 3, 0, vec![])], 10, &[(1, 1)]);
        assert_eq!(plan_take_perk(&world, player, 1), Ok(PerkTake { perk: 1, rank: 2, replaces: None, max_rank: 3 }));
    }

    /// PERK-GATE-004 -- the next rank is the `NNAM` record, which replaces the held one: Skyrim's chain
    /// (`LightFingers00 -> 20 -> ...`), ending at a record with no `NNAM`.
    #[test]
    fn the_next_rank_of_a_chain_is_the_next_perk() {
        let chain = vec![gated(1, 0, true, 3, 2, vec![]), gated(2, 0, true, 3, 3, vec![]), gated(3, 0, true, 3, 0, vec![])];
        let (world, player) = player_world(GameKind::Skyrim, chain, 1, &[(1, 1)]);
        // Taking the perk again moves up the chain; it does not raise record 1 to rank 2.
        assert_eq!(plan_take_perk(&world, player, 1), Ok(PerkTake { perk: 2, rank: 1, replaces: Some(1), max_rank: 3 }));
        // The chain's last record has no next rank and its own Num Ranks of 3 is not a second route.
        let (world, player) = player_world(GameKind::Skyrim, vec![gated(3, 0, true, 1, 0, vec![])], 1, &[(3, 1)]);
        assert_eq!(plan_take_perk(&world, player, 3), Err(PerkRefusal::AtMaxRank { perk: 3, max_rank: 1 }));
    }

    /// Fallout 4's chains are rings: the last rank's `NNAM` is the first record, a lower-level one.
    #[test]
    fn a_ring_stops_at_the_link_back_to_a_lower_level_record() {
        let ring = vec![gated(1, 0, true, 3, 2, vec![]), gated(2, 9, true, 3, 3, vec![]), gated(3, 18, true, 3, 1, vec![])];
        let (world, player) = player_world(GameKind::Fallout4, ring.clone(), 30, &[(3, 1)]);
        assert_eq!(plan_take_perk(&world, player, 3), Err(PerkRefusal::AtLastRank { perk: 3 }));
        // Mid-ring, the next rank still checks the NEXT record's level.
        let (world, player) = player_world(GameKind::Fallout4, ring.clone(), 10, &[(2, 1)]);
        assert_eq!(plan_take_perk(&world, player, 2), Err(PerkRefusal::LevelTooLow { perk: 3, required: 18, level: 10 }));
        // A ring with no level drop is bounded by "already held".
        let flat = vec![gated(1, 0, true, 2, 2, vec![]), gated(2, 0, true, 2, 1, vec![])];
        let (world, player) = player_world(GameKind::Fallout4, flat, 5, &[(1, 1), (2, 1)]);
        assert_eq!(plan_take_perk(&world, player, 1), Err(PerkRefusal::AtLastRank { perk: 1 }));
    }
}

// --- PERK-HOOK-001/002/011: the hook catalog -----------------------------------------------------

mod catalog {
    use super::*;
    use byroredux_core::source_scan::function_text;

    fn workspace_file(path: &str) -> String {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    /// `pub const NAME: u8 = N;` rows of the `pub mod <module>` block in `perk_entry_points.rs`.
    fn hook_constants(module: &str) -> Vec<(String, u8)> {
        let src = include_str!("../perk_entry_points.rs");
        let start = src.find(&format!("pub mod {module} {{")).unwrap_or_else(|| panic!("pub mod {module}"));
        let block = &src[start..];
        let block = &block[..block.find("\n}\n").expect("module closes")];
        block
            .lines()
            .filter_map(|line| {
                let rest = line.trim().strip_prefix("pub const ")?;
                let (name, value) = rest.split_once(": u8 = ")?;
                Some((name.to_string(), value.trim_end_matches(';').parse().ok()?))
            })
            .collect()
    }

    /// PERK-HOOK-001 -- the catalog is dense per dialect, and every hook constant the module names has its row.
    #[test]
    fn every_hook_constant_has_a_row_at_its_index() {
        for (dialect, module, len) in [
            (PerkEntryPointDialect::Fallout3NV, "fnv", 74usize),
            (PerkEntryPointDialect::Skyrim, "skyrim", 92),
            (PerkEntryPointDialect::Fallout4, "fo4", 158),
        ] {
            let rows = hooks(dialect);
            assert_eq!(rows.len(), len, "{dialect:?}: xEdit's table size (docs/prd/perk-entry-points.md §3.4)");
            for (i, row) in rows.iter().enumerate() {
                assert_eq!(usize::from(row.index), i, "{dialect:?}: rows are indexed by hook number");
                assert!(!row.name.is_empty());
            }
            let constants = hook_constants(module);
            assert!(constants.len() >= 5, "{module}: the scan found only {constants:?}");
            for (name, index) in constants {
                assert!(hook(dialect, index).is_some(), "{module}::{name} = {index} has no catalog row");
            }
        }
        assert!(hooks(PerkEntryPointDialect::None).is_empty());
    }

    /// The names the engine already uses agree with xEdit's.
    #[test]
    fn hook_constants_match_their_xedit_names() {
        let name = |dialect, index| hook(dialect, index).unwrap().name;
        assert_eq!(name(PerkEntryPointDialect::Fallout3NV, fnv::CALCULATE_WEAPON_DAMAGE), "Calculate Weapon Damage");
        assert_eq!(name(PerkEntryPointDialect::Fallout3NV, fnv::ADJUST_EXPERIENCE_POINTS), "Adjust Experience Points");
        assert_eq!(name(PerkEntryPointDialect::Fallout3NV, fnv::GET_MAX_CARRY_WEIGHT), "Get Max Carry Weight");
        assert_eq!(name(PerkEntryPointDialect::Fallout3NV, fnv::HAS_CONCENTRATED_FIRE), "Has Concentrated Fire");
        assert_eq!(name(PerkEntryPointDialect::Fallout3NV, fnv::MODIFY_DAMAGE_THRESHOLD_DEFENDER), "Modify Damage Threshold (defender)");
        assert_eq!(name(PerkEntryPointDialect::Skyrim, skyrim::GET_MAX_CARRY_WEIGHT), "Get Max Carry Weight");
        assert_eq!(name(PerkEntryPointDialect::Skyrim, skyrim::MOD_ATTACK_DAMAGE), "Mod Attack Damage");
        assert_eq!(name(PerkEntryPointDialect::Skyrim, skyrim::MOD_TEMPERING_HEALTH), "Mod Tempering Health");
    }

    /// PERK-HOOK-001 -- a Consumed row names `path::function`, and that function's source calls a composer.
    #[test]
    fn every_consumed_hook_names_a_function_that_calls_a_composer() {
        let mut consumed = 0;
        for dialect in [PerkEntryPointDialect::Fallout3NV, PerkEntryPointDialect::Skyrim, PerkEntryPointDialect::Fallout4] {
            for row in hooks(dialect) {
                let HookState::Consumed { site } = row.state else { continue };
                consumed += 1;
                let (path, function) = site.split_once("::").unwrap_or_else(|| panic!("{} site `{site}` is not path::function", row.name));
                let src = workspace_file(path);
                let body = function_text(&src, &format!("fn {function}("));
                let calls_a_composer = body.contains("compose_")
                    || body.contains("has_concentrated_fire(")
                    || body.contains("ignores_running_during_detection(")
                    || body.contains("ignores_broken_lock(")
                    || body.contains("ignores_locked_terminal(");
                assert!(calls_a_composer, "{dialect:?} hook {} ({}): `{site}` calls no compose_* function", row.index, row.name);
            }
        }
        assert!(consumed >= 16, "the catalog should hold the hooks the engine composes today, found {consumed}");
    }

    /// PERK-HOOK-002 -- the GECK's seven "Not Implemented" hooks are Inert on `Fallout3NV`.
    #[test]
    fn the_gecks_not_implemented_hooks_are_inert() {
        for name in [
            "Adjust Range Penalty",
            "Calculate Inventory AP Cost",
            "Calculate Weapon Range",
            "Get Bad Karma",
            "Get Good Karma",
            "Get Should Assist",
            "Get Should Attack",
        ] {
            let row = hooks(PerkEntryPointDialect::Fallout3NV).iter().find(|row| row.name == name).unwrap_or_else(|| panic!("{name}"));
            assert!(
                matches!(row.state, HookState::Inert { source } if source.contains("GECK Entry Point")),
                "{name}: {:?}",
                row.state
            );
        }
    }

    /// PERK-HOOK-011 -- Skyrim's Adjust Limb Damage (4) and Calculate Mine Explode Chance (3).
    #[test]
    fn skyrims_not_used_hooks_are_inert() {
        for (index, name) in [(4u8, "Adjust Limb Damage"), (3, "Calculate Mine Explode Chance")] {
            let row = hook(PerkEntryPointDialect::Skyrim, index).unwrap();
            assert_eq!(row.name, name);
            assert!(matches!(row.state, HookState::Inert { source } if source.contains("CK Perk Entry Point")), "{:?}", row.state);
        }
    }

    /// The Q6 hook, the VATS hooks and the hooks not yet built carry the requirement that builds them. Fallout 4's
    /// *Activate* is consumed on FO3 / FNV, Skyrim and Fallout 4 (PERK-HOOK-007), each with Target as tab 1.
    #[test]
    fn hooks_the_prd_builds_are_pending_under_their_ids() {
        let pending = |dialect, index| match hook(dialect, index).unwrap().state {
            HookState::Pending { id } => id,
            other => panic!("{index}: {other:?}"),
        };
        assert_eq!(pending(PerkEntryPointDialect::Fallout3NV, 3), "PERK-HOOK-005");
        assert_eq!(pending(PerkEntryPointDialect::Skyrim, 51), "PERK-HOOK-009");
        for (dialect, index) in [(PerkEntryPointDialect::Fallout3NV, fnv::ACTIVATE), (PerkEntryPointDialect::Skyrim, skyrim::ACTIVATE), (PerkEntryPointDialect::Fallout4, fo4::ACTIVATE)] {
            let row = hook(dialect, index).unwrap();
            assert_eq!(row.name, "Activate");
            assert!(matches!(row.state, HookState::Consumed { .. }), "{dialect:?}: {:?}", row.state);
            assert_eq!(row.subjects, Some(&["Target"][..]));
        }
        assert_eq!(HookState::Pending { id: "X" }.report(), "pending: X");
    }

    /// PERK-HOOK-014: of the hooks only a vanilla perk asks for, those whose calculation the engine has are
    /// composed, and those with no calculation are Blocked on the issue that owns the mechanic.
    #[test]
    fn vanilla_fnv_hooks_without_a_calculation_are_blocked_on_an_owning_issue() {
        let state = |index| hook(PerkEntryPointDialect::Fallout3NV, index).unwrap().state;
        for index in [12, 51, 69, 70, 71] {
            let HookState::Blocked { owner, .. } = state(index) else { panic!("hook {index}: {:?}", state(index)) };
            assert!(owner.starts_with('#'), "hook {index} names an issue: {owner}");
        }
        for index in [1, 2, 4, 11, 20, 23, 25, 28, 29, 32, 34, 36, 37, 38, 41, 42, 43, 44, 46, 47, 48, 52, 53, 54, 55, 57, 59, 61, 62, 64, 65, 66, 67, 68, 72] {
            assert!(matches!(state(index), HookState::Consumed { .. }), "hook {index}: {:?}", state(index));
        }
    }

    /// PERK-NG-002: *Adjust Limb Damage* (FO3 / FNV 6) modifies the damage to the player's own limbs (GECK *Entry
    /// Point*), a calculation the engine does not have. It is Blocked on the VATS PRD's incoming-limb path
    /// (VATS-PERK-006, #6649), not Pending under this PRD, and the catalog says so.
    #[test]
    fn adjust_limb_damage_is_blocked_on_the_vats_incoming_limb_path() {
        let row = hook(PerkEntryPointDialect::Fallout3NV, 6).unwrap();
        assert_eq!(row.name, "Adjust Limb Damage");
        assert_eq!(
            row.state,
            HookState::Blocked { system: "the player's incoming limb damage", owner: "VATS-PERK-006 (#6649)" }
        );
        assert_eq!(row.state.name(), "blocked");
        assert_eq!(row.state.report(), "blocked: the player's incoming limb damage, VATS-PERK-006 (#6649)");
    }

    #[test]
    fn action_point_hooks_are_consumed_with_a_weapon_subject() {
        for (calculation, index) in [
            (PerkCalculation::ActionPointRegen, fnv::ACTION_POINT_REGEN),
            (PerkCalculation::VatsActionPointCost, fnv::ACTION_POINT_COST),
        ] {
            let dialect = PerkEntryPointDialect::Fallout3NV;
            assert_eq!(calculation.hook(dialect), Some(index));
            let row = hook(dialect, index).unwrap();
            assert!(matches!(row.state, HookState::Consumed { .. }));
            assert_eq!(row.subjects, Some(&["Weapon"][..]));
        }
    }

    /// FO3/FNV tab subjects are xEdit's `epc*` classes: Calculate Weapon Damage runs on the weapon and the target.
    #[test]
    fn fnv_tab_subjects_come_from_xedit() {
        let subjects = |index| hook(PerkEntryPointDialect::Fallout3NV, index).unwrap().subjects;
        assert_eq!(subjects(0), Some(&["Weapon", "Target"][..]));
        assert_eq!(subjects(22), Some(&[][..]), "Get Max Carry Weight has the perk owner alone");
        assert_eq!(subjects(17), Some(&["Item"][..]));
    }

    /// Skyrim's are UESP's "Condition Types" column of *Skyrim Mod:Mod File Format/PERK*.
    #[test]
    fn skyrim_tab_subjects_come_from_uesp() {
        let subjects = |index| hook(PerkEntryPointDialect::Skyrim, index).unwrap().subjects;
        assert_eq!(subjects(0), Some(&["Weapon", "Target"][..]));
        assert_eq!(subjects(8), Some(&["Target"][..]), "Mod Buy Prices runs on the merchant");
        assert_eq!(subjects(10), Some(&[][..]), "Get Max Carry Weight has the perk owner alone");
        assert_eq!(subjects(76), Some(&["Item"][..]));
    }

    /// PERK-SUB-001: every Consumed FO3 / FNV and Skyrim hook lists its tab subjects.
    #[test]
    fn every_consumed_hook_lists_its_tab_subjects() {
        for dialect in [PerkEntryPointDialect::Fallout3NV, PerkEntryPointDialect::Skyrim] {
            for row in hooks(dialect) {
                if matches!(row.state, HookState::Consumed { .. }) {
                    assert!(row.subjects.is_some(), "{dialect:?} hook {} {}", row.index, row.name);
                }
            }
        }
    }
}

// --- PERK-DX: observability ----------------------------------------------------------------------

mod observability {
    use super::*;
    use super::super::bodies::unknown_perks;

    /// PERK-DX-005 -- a held perk with no PERK record is found, contributes nothing, and is reported once.
    #[test]
    fn a_held_perk_with_no_record_is_reported_once_and_contributes_nothing() {
        let idx = index(GameKind::Fallout3NV, vec![perk(1, vec![entry_point(0, 0, DAMAGE, 3, float(2.0), vec![])])]);
        let (world, actor) = world_with(&idx, &[(1, 1), (0x6055_0001, 1)]);
        let table = world.resource::<PerkEntryTable>();
        let held = world.get::<Perks>(actor).unwrap().entries.clone();
        assert_eq!(unknown_perks(&table, &held), vec![0x6055_0001]);
        drop(table);
        assert_eq!(compose_entry_point(&world, actor, DAMAGE, 10.0, &[]), 20.0, "the known perk composes; the unknown adds nothing");
        // Reconciling twice reports the missing record once (the first call claims the report).
        super::super::reconcile_perk_bodies(&world);
        super::super::reconcile_perk_bodies(&world);
    }

    /// PERK-DX-003 -- every held entry on the hook that did not apply says why.
    #[test]
    fn the_traced_composition_says_why_a_held_entry_did_not_apply() {
        let weapon_only = vec![tab(1, vec![condition(GET_DEAD, 0.0)])];
        let unknown_function = vec![tab(0, vec![condition(0x7FFF, 0.0)])];
        let owner_must_be_dead = vec![tab(0, vec![condition(GET_DEAD, 1.0)])];
        let idx = index(
            GameKind::Fallout3NV,
            vec![
                perk(1, vec![entry_point(0, 0, DAMAGE, 3, float(2.0), vec![])]),
                perk(2, vec![entry_point(0, 0, DAMAGE, 3, float(3.0), weapon_only)]),
                perk(3, vec![entry_point(0, 0, DAMAGE, 3, float(5.0), unknown_function)]),
                perk(4, vec![entry_point(0, 0, DAMAGE, 3, float(7.0), owner_must_be_dead)]),
                perk(5, vec![entry_point(1, 0, DAMAGE, 3, float(11.0), vec![])]),
            ],
        );
        let (world, actor) = world_with(&idx, &[(1, 1), (2, 1), (3, 1), (4, 1), (5, 1)]);
        let traced = compose_entry_point_traced(&world, actor, DAMAGE, 10.0, &[]);
        assert_eq!(traced.value, 20.0);
        assert_eq!(traced.applied.len(), 1);
        let reason = |perk| traced.skipped.iter().find(|entry| entry.perk == perk).map(|entry| entry.reason);
        assert_eq!(reason(2), Some(SkipReason::SubjectGated { tab: 1 }));
        assert_eq!(reason(3), Some(SkipReason::Unmodelled { function_index: 0x7FFF }));
        assert_eq!(reason(4), Some(SkipReason::ConditionsNotMet));
        assert_eq!(reason(5), Some(SkipReason::WrongRank { authored: 1, held: 1 }));
        assert_eq!(traced.skipped.len(), 4);
    }

    /// PERK-DX-004 -- the install summary counts entries by what happens to them, and exists with no perks.
    #[test]
    fn the_install_summary_counts_entries_by_hook_state() {
        let idx = index(
            GameKind::Fallout3NV,
            vec![
                perk(1, vec![entry_point(0, 0, DAMAGE, 3, float(2.0), vec![])]),
                // Hook 5 (Adjust Range Penalty) is Inert; hook 3 is Pending; hook 22 is Consumed but
                // function 9 (Add Activate Choice) is not value math.
                perk(2, vec![entry_point(0, 0, 5, 3, float(1.0), vec![]), entry_point(0, 0, 3, 3, float(1.0), vec![])]),
                perk(3, vec![entry_point(0, 0, fnv::GET_MAX_CARRY_WEIGHT, 9, float(1.0), vec![])]),
                perk(4, vec![ability_body(0x20), quest_body(0x30, 10)]),
            ],
        );
        let summary = PerkEntryTable::from_index(&idx).summary().clone();
        assert_eq!(summary.perks, 4);
        assert_eq!(summary.entry_point_entries, 4);
        assert_eq!((summary.composed, summary.skipped_undecoded), (1, 1));
        assert_eq!((summary.pending, summary.blocked, summary.inert), (1, 0, 1));
        assert_eq!((summary.ability_entries, summary.quest_entries), (1, 1));
        let line = summary.to_string();
        assert!(line.contains("Fallout3NV") && line.contains("1 composed") && line.contains("1 skipped"), "{line}");
        // No perks at all still yields a line (PERK-DX-004: "including when the perk count is 0").
        let empty = PerkEntryTable::from_index(&index(GameKind::Skyrim, vec![]));
        assert!(empty.summary().to_string().contains("Skyrim, 0 perks"), "{}", empty.summary());
    }

    fn ability_body(spell: u32) -> PerkEntry {
        PerkEntry { rank: 0, priority: 0, body: PerkEntryBody::Ability { spell_form_id: spell }, condition_tabs: Vec::new() }
    }

    fn quest_body(quest: u32, stage: u16) -> PerkEntry {
        PerkEntry { rank: 0, priority: 0, body: PerkEntryBody::Quest { quest_form_id: quest, stage }, condition_tabs: Vec::new() }
    }
}

// --- PERK-DIA-002 / -003: the translation boundary ------------------------------------------------

mod dialect_boundary {
    use super::*;

    /// PERK-DIA-002 -- a calculation maps to a hook per dialect, and composes to its base where the dialect has none.
    #[test]
    fn a_calculation_maps_to_one_hook_per_dialect() {
        use PerkEntryPointDialect::{Fallout3NV, Fallout4, Skyrim};
        assert_eq!(PerkCalculation::ExperienceGain.hook(Fallout3NV), Some(9));
        assert_eq!(PerkCalculation::ExperienceGain.hook(Skyrim), None, "Skyrim levels by skill use");
        assert_eq!(PerkCalculation::MaxCarryWeight.hook(Fallout3NV), Some(22));
        assert_eq!(PerkCalculation::MaxCarryWeight.hook(Skyrim), Some(10));
        assert_eq!(PerkCalculation::TemperingHealth.hook(Skyrim), Some(76));
        assert_eq!(PerkCalculation::TemperingHealth.hook(Fallout3NV), None);
        // PERK-HOOK-010: Fallout 4 reaches the same calculations through its own indices.
        assert_eq!(PerkCalculation::MaxCarryWeight.hook(Fallout4), Some(10));
        assert_eq!(PerkCalculation::DeathLeveledList.hook(Fallout4), Some(9));
        assert_eq!(PerkCalculation::WeaponDamage.hook(Fallout3NV), Some(0));
        assert_eq!(PerkCalculation::WeaponDamage.hook(Skyrim), Some(35));
        assert_eq!(PerkCalculation::WeaponDamage.hook(Fallout4), Some(35), "index 0 is Mod Breath Timer there");
        assert_eq!(PerkCalculation::ProjectedWeaponDamage.hook(Skyrim), Some(0));
        assert_eq!(PerkCalculation::ProjectedWeaponDamage.hook(Fallout4), None);
        assert_eq!(PerkCalculation::VatsHitChance.hook(Fallout3NV), Some(8));
        assert_eq!(PerkCalculation::VatsHitChance.hook(Skyrim), None);
        assert_eq!(PerkCalculation::VatsHitChance.hook(Fallout4), None);
        assert_eq!(PerkCalculation::ExperienceGain.hook(Fallout4), Some(22), "Mod Exp: all EXP the owner earns");

        let idx = index(GameKind::Skyrim, vec![perk(1, vec![entry_point(0, 0, 9, 3, float(2.0), vec![])])]);
        let (world, actor) = world_with(&idx, &[(1, 1)]);
        // Hook 9 is a different hook on Skyrim (Add Leveled List On Death) and no calculation names it for
        // Experience gain there: the base value comes back whatever perk the actor holds.
        assert_eq!(compose_calculation(&world, actor, PerkCalculation::ExperienceGain, 100.0, &[]), 100.0);
    }

    /// FO4 *Mod Exp* (22) is the experience calculation's hook, and only it: the temporary XP bonuses multiply
    /// (Well Rested ×1.1, Lover's Embrace ×1.15 on `Fallout4.esm`), the three other XP hooks (*Mod Kill
    /// Experience* 82, *Mod Exp Location* 120, *Mod Exp Speech* 121) leave the value alone until the engine grants
    /// that experience (PERK-HOOK-013).
    #[test]
    fn fallout4_mod_exp_composes_the_experience_calculation() {
        const WELL_RESTED: u32 = 0x5C526;
        const LOVERS_EMBRACE: u32 = 0xF3C1A;
        const GIFT_OF_GAB: u32 = 0x178D54;
        const KILLER: u32 = 0x1F6B02;
        let idx = index(
            GameKind::Fallout4,
            vec![
                perk(WELL_RESTED, vec![entry_point(0, 0, fo4::MOD_EXP, 3, float(1.1), vec![])]),
                perk(LOVERS_EMBRACE, vec![entry_point(0, 0, fo4::MOD_EXP, 3, float(1.15), vec![])]),
                // Gift of Gab's two entries and Idiot Savant's kill boost sit on hooks 120, 121 and 82.
                perk(GIFT_OF_GAB, vec![entry_point(0, 0, 120, 3, float(2.0), vec![]), entry_point(0, 0, 121, 3, float(2.0), vec![])]),
                perk(KILLER, vec![entry_point(0, 0, 82, 3, float(3.0), vec![])]),
            ],
        );
        // 200 × 1.1 × 1.15 = 253; the other perks' hooks are not the experience calculation.
        let (world, actor) = world_with(&idx, &[(WELL_RESTED, 1), (LOVERS_EMBRACE, 1), (GIFT_OF_GAB, 1), (KILLER, 1)]);
        let both = compose_calculation(&world, actor, PerkCalculation::ExperienceGain, 200.0, &[]);
        assert!((both - 253.0).abs() < 1e-3, "{both}");
        let (world, actor) = world_with(&idx, &[(GIFT_OF_GAB, 1), (KILLER, 1)]);
        assert_eq!(compose_calculation(&world, actor, PerkCalculation::ExperienceGain, 200.0, &[]), 200.0);
        // Fallout 3 / New Vegas's own hook (9) is not Fallout 4's: the same entry on index 9 does nothing there.
        let idx = index(GameKind::Fallout4, vec![perk(WELL_RESTED, vec![entry_point(0, 0, 9, 3, float(1.1), vec![])])]);
        let (world, actor) = world_with(&idx, &[(WELL_RESTED, 1)]);
        assert_eq!(compose_calculation(&world, actor, PerkCalculation::ExperienceGain, 200.0, &[]), 200.0);
    }

    /// The four Fallout 4 experience hooks' states: *Mod Exp* is consumed with the perk owner alone, the others
    /// wait on a grant that does not exist (PERK-HOOK-013).
    #[test]
    fn the_fallout4_experience_hooks_have_their_states() {
        let dialect = PerkEntryPointDialect::Fallout4;
        let mod_exp = hook(dialect, fo4::MOD_EXP).unwrap();
        assert_eq!(mod_exp.name, "Mod Exp");
        assert!(matches!(mod_exp.state, HookState::Consumed { site } if site.ends_with("experience.rs::modified_experience")), "{:?}", mod_exp.state);
        assert_eq!(mod_exp.subjects, Some(&[][..]));
        for (index, name) in [(82u8, "Mod Kill Experience"), (120, "Mod Exp Location"), (121, "Mod Exp Speech")] {
            let row = hook(dialect, index).unwrap();
            assert_eq!(row.name, name);
            assert!(matches!(row.state, HookState::Pending { id: "PERK-HOOK-013" }), "{name}: {:?}", row.state);
        }
    }

    /// No consumer outside the module names a hook constant of a dialect (the translation boundary).
    #[test]
    fn no_consumer_outside_the_module_names_a_dialect_hook() {
        // Combat was split into multiple files; include all that might reference perk entry points.
        let combat_src = concat!(
            include_str!("../../../../byroredux/src/combat/damage.rs"),
            include_str!("../../../../byroredux/src/combat/experience.rs"),
            include_str!("../../../../byroredux/src/combat/common.rs"),
            include_str!("../../../../byroredux/src/combat/death.rs"),
            include_str!("../../../../byroredux/src/combat/defense.rs"),
            include_str!("../../../../byroredux/src/combat/input.rs"),
            include_str!("../../../../byroredux/src/combat/throwing.rs"),
        );
        for (name, src) in [
            ("byroredux/src/combat/damage.rs", combat_src),
            ("byroredux/src/encumbrance.rs", include_str!("../../../../byroredux/src/encumbrance.rs")),
            ("byroredux/src/barter.rs", include_str!("../../../../byroredux/src/barter.rs")),
            ("byroredux/src/systems/vats.rs", include_str!("../../../../byroredux/src/systems/vats.rs")),
            ("crates/scripting/src/tempering.rs", include_str!("../tempering.rs")),
        ] {
            let production = byroredux_core::source_scan::production_text_or_whole(src);
            assert!(
                !production.contains("perk_entry_points::fnv::") && !production.contains("perk_entry_points::skyrim::"),
                "{name} names a per-dialect hook index: name the calculation instead (PerkCalculation)"
            );
        }
    }

    /// PERK-DIA-003 -- the value-function set is the dialect's: 12-14 are Skyrim's, 8-11 are no dialect's.
    #[test]
    fn the_value_function_set_is_a_property_of_the_dialect() {
        use PerkEntryPointDialect::{Fallout3NV, Fallout4, Skyrim};
        for function in 1..=7u8 {
            assert!(
                Fallout3NV.has_value_function(function) && Skyrim.has_value_function(function) && Fallout4.has_value_function(function),
                "{function}"
            );
        }
        for function in [12u8, 13, 14] {
            assert!(Skyrim.has_value_function(function) && Fallout4.has_value_function(function), "{function}");
            assert!(!Fallout3NV.has_value_function(function), "{function}");
        }
        for function in [0u8, 8, 9, 10, 11, 15] {
            assert!(
                !Fallout3NV.has_value_function(function) && !Skyrim.has_value_function(function) && !Fallout4.has_value_function(function),
                "{function}"
            );
        }
        assert!(!PerkEntryPointDialect::None.has_value_function(1));
        // A function 13 entry on FNV is not composed; on Skyrim it is.
        let av = PerkFunctionData::ActorValueMult { actor_value: 5, mult: 0.5 };
        let fnv_idx = index(GameKind::Fallout3NV, vec![perk(1, vec![entry_point(0, 0, DAMAGE, 13, av.clone(), vec![])])]);
        assert!(PerkEntryTable::from_index(&fnv_idx).entries(1).is_none(), "function 13 is not value math on FNV");
        let sky_idx = index(GameKind::Skyrim, vec![perk(1, vec![entry_point(0, 0, DAMAGE, 13, av, vec![])])]);
        assert!(PerkEntryTable::from_index(&sky_idx).entries(1).is_some());
    }
}

// --- PERK-HOOK-006: Add Leveled List On Death ----------------------------------------------------

mod death_lists {
    use super::*;
    use super::super::compose_death_leveled_lists;

    const ON_DEATH: u8 = fnv::ADD_LEVELED_LIST_ON_DEATH;
    const LIST: u32 = 0x0010_0001;

    fn add_list(rank: u8, tabs: Vec<PerkConditionTab>) -> PerkEntry {
        entry_point(rank, 0, ON_DEATH, 8, PerkFunctionData::FormId(LIST), tabs)
    }

    /// The killer's perk adds its list for a victim whose Target tab passes, and only at the held rank.
    #[test]
    fn a_kill_adds_the_entrys_leveled_list_for_a_victim_the_tabs_accept() {
        let idx = index(
            GameKind::Fallout3NV,
            vec![
                perk(1, vec![add_list(0, vec![])]),
                // Target tab: the victim must not be dead already (GetDead == 0) - the victim is alive here.
                perk(2, vec![add_list(0, vec![tab(1, vec![condition(GET_DEAD, 0.0)])])]),
                perk(3, vec![add_list(1, vec![])]),
            ],
        );
        let (mut world, killer) = world_with(&idx, &[(1, 1), (2, 1), (3, 1)]);
        let victim = world.spawn();
        world.insert(victim, Dead);
        let lists = compose_death_leveled_lists(&world, killer, victim);
        // Perk 1 (no tabs) applies; perk 2's Target tab is GetDead == 0 and the victim IS dead: no; perk 3 is
        // authored for rank 2 and held at rank 1: no.
        assert_eq!(lists, vec![LIST]);
        // Not dead: perk 2 applies too.
        let alive = world.spawn();
        assert_eq!(compose_death_leveled_lists(&world, killer, alive), vec![LIST, LIST]);
    }

    #[test]
    fn nothing_is_added_without_a_hook_a_table_or_perks() {
        let idx = index(GameKind::Fallout3NV, vec![perk(1, vec![add_list(0, vec![])])]);
        let (world, killer) = world_with(&idx, &[]);
        assert!(compose_death_leveled_lists(&world, killer, killer).is_empty(), "no perk held");
        let bare = World::new();
        assert!(compose_death_leveled_lists(&bare, 0, 1).is_empty(), "no table");
    }
}

// --- PERK-DIA-001/004/005, PERK-HOOK-006/008/010: the Fallout 4 dialect ---------------------------

mod fallout4 {
    use super::*;
    use super::super::{compose_death_leveled_lists, compose_vats_hit_chance};
    use crate::papyrus_demo::PapyrusPlayerEntity;
    use crate::{FragmentSet, PendingPerkEntries, PerkEntryId, PerkEntryRun, PerkFragments};

    const WEAPON_DAMAGE: u8 = fo4::MOD_WEAPON_ATTACK_DAMAGE;
    /// The AVIF a vanilla FO4 AV-mult entry names by record (`HC_DamageMultPerk`'s is `0x849`).
    const AVIF: u32 = 0x0000_0849;
    const PERK: u32 = 0x0003_0000;

    fn fo4_index(perks: Vec<PerkRecord>) -> EsmIndex {
        index(GameKind::Fallout4, perks)
    }

    /// PERK-DIA-001 / §7.2 A2 -- the profile row selects the FO4 dialect, and an AV-mult entry names its AVIF by
    /// record: `HC_DamageMultPerk`'s shape (hook 35, Multiply Actor Value Mult).
    #[test]
    fn fo4_dialect_composes_avif_mult() {
        let mult = PerkFunctionData::ActorValueMult { actor_value: AVIF, mult: 0.1 };
        let mut idx = fo4_index(vec![perk(1, vec![entry_point(0, 0, WEAPON_DAMAGE, 14, mult, vec![])])]);
        idx.actor_values.insert(AVIF, AvifRecord::default());
        let (mut world, actor) = world_with(&idx, &[(1, 1)]);
        assert_eq!(world.resource::<PerkEntryTable>().dialect(), PerkEntryPointDialect::Fallout4);
        let mut values = ActorValues::new();
        values.set_base(AVIF, 5.0);
        world.insert(actor, values);
        // 10 x (1 + 5 x 0.1) = 15: the record id reached the actor's value.
        assert!((compose_entry_point(&world, actor, WEAPON_DAMAGE, 10.0, &[]) - 15.0).abs() < 1e-5);

        // A record the load order lacks contributes nothing.
        idx.actor_values.clear();
        let (mut world, actor) = world_with(&idx, &[(1, 1)]);
        let mut values = ActorValues::new();
        values.set_base(AVIF, 5.0);
        world.insert(actor, values);
        assert_eq!(compose_entry_point(&world, actor, WEAPON_DAMAGE, 10.0, &[]), 10.0);
    }

    /// PERK-DIA-004 -- the order is the dialect's: Skyrim applies the high number last, Fallout 4 the low one.
    #[test]
    fn fo4_composes_descending_priority_where_skyrim_ascends() {
        let perks = || {
            vec![
                perk(1, vec![entry_point(0, 0, 35, 3, float(2.0), vec![])]),
                perk(2, vec![entry_point(0, 15, 35, 1, float(10.0), vec![])]),
            ]
        };
        let (world, actor) = world_with(&index(GameKind::Skyrim, perks()), &[(1, 1), (2, 1)]);
        let skyrim = compose_entry_point_traced(&world, actor, 35, 4.0, &[]);
        assert_eq!(skyrim.applied.iter().map(|a| a.perk).collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(skyrim.value, 10.0, "the Set at priority 15 applies last");

        let (world, actor) = world_with(&fo4_index(perks()), &[(1, 1), (2, 1)]);
        let fo4 = compose_entry_point_traced(&world, actor, 35, 4.0, &[]);
        assert_eq!(fo4.applied.iter().map(|a| a.perk).collect::<Vec<_>>(), vec![2, 1]);
        assert_eq!(fo4.value, 20.0, "Set 10 first, then the priority-0 multiplier last");

        // The key itself: Fallout 4 sorts the lower number last, and a tie keeps the actor's perk order.
        assert!(compose_order_key(PerkEntryPointDialect::Fallout4, 1, 5, 0) > compose_order_key(PerkEntryPointDialect::Fallout4, 2, 0, 0));
        assert!(compose_order_key(PerkEntryPointDialect::Skyrim, 1, 5, 0) < compose_order_key(PerkEntryPointDialect::Skyrim, 2, 0, 0));
    }

    /// PERK-DIA-005 -- the FNV subtract table is the `Fallout3NV` dialect's alone.
    #[test]
    fn fo4_has_no_subtract_table() {
        for hook in [53u8, 56, 58] {
            let record = || vec![perk(1, vec![entry_point(0, 0, hook, 1, float(5.0), vec![])])];
            let (world, actor) = world_with(&index(GameKind::Fallout3NV, record()), &[(1, 1)]);
            assert_eq!(compose_entry_point(&world, actor, hook, 20.0, &[]), 15.0, "FNV hook {hook} subtracts");
            let (world, actor) = world_with(&fo4_index(record()), &[(1, 1)]);
            assert_eq!(compose_entry_point(&world, actor, hook, 20.0, &[]), 5.0, "FO4 hook {hook}: function 1 sets");
        }
    }

    /// PERK-HOOK-010 -- the weapon-damage calculation reaches FO4's hook 35 and not index 0 (`Mod Breath Timer`),
    /// where Skyrim's index 0 is its second damage hook.
    #[test]
    fn fo4_outgoing_damage_composes_hook_35_alone() {
        let idx = fo4_index(vec![
            perk(1, vec![entry_point(0, 0, WEAPON_DAMAGE, 3, float(2.0), vec![])]),
            perk(2, vec![entry_point(0, 0, 0, 3, float(3.0), vec![])]),
        ]);
        let (mut world, attacker) = world_with(&idx, &[(1, 1), (2, 1)]);
        world.insert(attacker, ActorValues::default());
        let target = world.spawn();
        assert_eq!(compose_outgoing_damage(&world, attacker, target, 10.0), 20.0);
    }

    /// PERK-HOOK-010 / -006 -- carry weight (10) and Add Leveled List On Death (9) reach their FO4 indices.
    #[test]
    fn fo4_carry_weight_and_death_lists_compose() {
        const LIST: u32 = 0x0010_0001;
        let idx = fo4_index(vec![
            perk(1, vec![entry_point(0, 0, fo4::SET_MAX_CARRY_WEIGHT, 2, float(50.0), vec![])]),
            perk(2, vec![entry_point(0, 0, fo4::ADD_LEVELED_LIST_ON_DEATH, 8, PerkFunctionData::FormId(LIST), vec![])]),
        ]);
        let (mut world, actor) = world_with(&idx, &[(1, 1), (2, 1)]);
        assert_eq!(compose_max_carry_weight(&world, actor, 200.0), 250.0);
        let victim = world.spawn();
        assert_eq!(compose_death_leveled_lists(&world, actor, victim), vec![LIST]);
        // The same indices mean other hooks on FNV: 10 is Adjust Gained Skill Points, 9 Adjust Experience Points.
        let fnv = index(GameKind::Fallout3NV, vec![perk(1, vec![entry_point(0, 0, fo4::SET_MAX_CARRY_WEIGHT, 2, float(50.0), vec![])])]);
        let (world, actor) = world_with(&fnv, &[(1, 1)]);
        assert_eq!(compose_max_carry_weight(&world, actor, 200.0), 200.0);
    }

    // PERK-HOOK-008 ----------------------------------------------------------------------------------

    fn with_entry_id(mut entry: PerkEntry, id: u16) -> PerkEntry {
        if let PerkEntryBody::EntryPoint { details, .. } = &mut entry.body {
            details.entry_id = Some(id);
        }
        entry
    }

    /// A world whose perk `PERK` binds a fragment to each id in `bound`, owned by the "player" (`0x14`).
    fn fragment_world(entries: Vec<PerkEntry>, bound: &[u16]) -> (World, EntityId) {
        let (mut world, actor) = world_with(&fo4_index(vec![perk(PERK, entries)]), &[(PERK, 1)]);
        world.insert_resource(PapyrusPlayerEntity(actor));
        world.insert_resource(PerkFragments::default());
        world.insert_resource(PendingPerkEntries::default());
        world.resource_mut::<PerkFragments>().insert(
            PERK,
            FragmentSet {
                vmad: None,
                fragments: bound
                    .iter()
                    .map(|&id| (PerkEntryId(u32::from(id)), "PRKF_Test".to_string(), format!("Fragment_Entry_{id:02}")))
                    .collect(),
            },
        );
        (world, actor)
    }

    fn reported(world: &World) -> Vec<PerkEntryRun> {
        world.resource::<PendingPerkEntries>().0.clone()
    }

    /// An applied FO4 entry whose `EPFB` has a bound fragment is reported with the owner and no target.
    #[test]
    fn a_composition_reports_the_applied_entry_that_has_a_fragment() {
        let entries = vec![
            with_entry_id(entry_point(0, 0, WEAPON_DAMAGE, 3, float(2.0), vec![]), 3),
            // Has an id, but the perk binds no fragment to it.
            with_entry_id(entry_point(0, 0, WEAPON_DAMAGE, 3, float(2.0), vec![]), 4),
            // No id (not an FO4 entry shape).
            entry_point(0, 0, WEAPON_DAMAGE, 3, float(2.0), vec![]),
        ];
        let (world, actor) = fragment_world(entries, &[3]);
        assert_eq!(compose_entry_point(&world, actor, WEAPON_DAMAGE, 1.0, &[]), 8.0);
        assert_eq!(reported(&world), vec![PerkEntryRun { perk: PERK, entry: 3, owner: crate::PLAYER_REFERENCE, target: None }]);
    }

    /// An entry that did not apply does not run, and the diagnostic trace never runs a perk's script.
    #[test]
    fn a_skipped_entry_and_the_trace_report_nothing() {
        let failing = vec![tab(1, vec![condition(GET_DEAD, 1.0)])];
        let entries = vec![with_entry_id(entry_point(0, 0, WEAPON_DAMAGE, 3, float(2.0), failing), 3)];
        let (mut world, actor) = fragment_world(entries, &[3]);
        let subject = world.spawn();
        world.insert(subject, ActorValues::default());
        assert_eq!(compose_entry_point(&world, actor, WEAPON_DAMAGE, 1.0, &[Some(subject)]), 1.0, "the Target tab fails");
        assert!(reported(&world).is_empty());

        let entries = vec![with_entry_id(entry_point(0, 0, WEAPON_DAMAGE, 3, float(2.0), vec![]), 3)];
        let (world, actor) = fragment_world(entries, &[3]);
        let traced = compose_entry_point_traced(&world, actor, WEAPON_DAMAGE, 1.0, &[]);
        assert_eq!(traced.value, 2.0);
        assert!(reported(&world).is_empty(), "perk.compose is a read-only diagnostic");
    }

    // §10 Q6: FO3 / FNV Calculate To Hit Chance --------------------------------------------------------

    /// Gunslinger / Sniper's shape: a multiplier on the VATS chance, conditioned on the weapon (tab 1) or the
    /// owner. FNV and FO3 compose it; Skyrim and Fallout 4 have no such hook.
    #[test]
    fn vats_hit_chance_composes_the_to_hit_perks() {
        let hit = fnv::CALCULATE_TO_HIT_CHANCE;
        let idx = fnv_arsenal(vec![
            perk(1, vec![entry_point(0, 0, hit, 3, float(1.25), vec![tab(1, vec![is_skill(GUNS)])])]),
            perk(2, vec![entry_point(0, 0, hit, 3, float(0.8), vec![])]),
        ]);
        let (mut world, player, target) = fnv_world(&idx, &[(1, 1), (2, 1)]);
        equip(&mut world, player, PISTOL);
        assert!((compose_vats_hit_chance(&world, player, target, 60.0) - 60.0).abs() < 1e-3, "x1.25 x0.8");
        equip(&mut world, player, KNIFE);
        assert!((compose_vats_hit_chance(&world, player, target, 60.0) - 48.0).abs() < 1e-3, "the gun perk needs a gun");

        // The same entry on Skyrim's index 8 (Mod Buy Prices) is not a hit chance.
        let sky = index(GameKind::Skyrim, vec![perk(1, vec![entry_point(0, 0, hit, 3, float(1.25), vec![])])]);
        let (world, player) = world_with(&sky, &[(1, 1)]);
        assert_eq!(compose_vats_hit_chance(&world, player, player, 60.0), 60.0);
    }

    /// The catalog row of the hook the Q6 entry builds.
    #[test]
    fn the_fo4_catalog_names_what_the_dialect_consumes() {
        let row = |index| hook(PerkEntryPointDialect::Fallout4, index).unwrap();
        assert_eq!(row(35).name, "Mod Weapon Attack Damage");
        assert_eq!(row(35).subjects, Some(&["Weapon", "Target"][..]));
        assert_eq!(row(93).name, "Mod Typed Weapon Attack Damage");
        assert!(matches!(row(10).state, HookState::Consumed { .. }) && matches!(row(9).state, HookState::Consumed { .. }));
        assert!(matches!(row(14).state, HookState::Consumed { .. }), "Activate should be consumed on FO4 (message-box page)");
        assert_eq!(row(14).subjects, Some(&["Target"][..]));
        assert!(matches!(row(52).state, HookState::Inert { .. }), "Apply Bashing Spell: the FO4 CK says it does not work");
        assert_eq!(row(52).name, "Apply Bashing Spell");
        assert_eq!(row(157).name, "Set Fatigue to AP Mult");
        assert_eq!(
            hook(PerkEntryPointDialect::Fallout3NV, fnv::CALCULATE_TO_HIT_CHANCE).unwrap().state.name(),
            "consumed"
        );
    }
}

/// PERK-HOOK-007 / PERK-HOOK-012 — the *Activate* hook: which choices an activation offers, and what one runs.
mod activate_choices {
    use super::*;
    use crate::papyrus_demo::PapyrusPlayerEntity;
    use crate::{FragmentSet, PendingPerkEntries, PerkEntryId, PerkEntryRun, PerkFragments};
    use byroredux_core::ecs::components::FormIdComponent;
    use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
    use byroredux_plugin::esm::records::{PerkEntryDetails, ScriptRecord, ScriptRef};

    /// `RoboticsExpert` (FalloutNV.esm `00031DC2`).
    const PERK: u32 = 0x0003_1DC2;
    const ROBOT: u32 = 0x0001_2345;

    /// An `Add Activate Choice` entry (function 9, `EPFT` 4) on `hook`.
    fn activate_entry(rank: u8, priority: u8, hook: u8, details: PerkEntryDetails, tabs: Vec<PerkConditionTab>) -> PerkEntry {
        let mut entry = entry_point(rank, priority, hook, 9, PerkFunctionData::None, tabs);
        if let PerkEntryBody::EntryPoint { details: slot, param_type, .. } = &mut entry.body {
            *slot = details;
            *param_type = 4;
        }
        entry
    }

    fn label(text: &str) -> PerkEntryDetails {
        PerkEntryDetails { button_label: text.to_owned(), ..Default::default() }
    }

    /// The target tab of vanilla `RoboticsExpert`, reduced to the one function the fixture world answers: the
    /// activated reference is not dead.
    fn alive_target_tab() -> PerkConditionTab {
        tab(1, vec![condition(GET_DEAD, 0.0)])
    }

    /// `RoboticsExpert`'s embedded script, bytes verbatim from FalloutNV.esm (`perk_entry_census` with
    /// `CENSUS_ENTRY_POINT=27`): `SetUnconscious 1`, `player.RewardXP 10`, `ModPCMiscStat "Robots Disabled" 1`.
    fn robotics_expert_script() -> ScriptRecord {
        ScriptRecord {
            compiled: vec![
                0xf1, 0x10, 0x07, 0x00, 0x01, 0x00, 0x6e, 0x01, 0x00, 0x00, 0x00, //
                0x1c, 0x00, 0x01, 0x00, 0x77, 0x11, 0x07, 0x00, 0x01, 0x00, 0x6e, 0x0a, 0x00, 0x00, 0x00, //
                0x37, 0x11, 0x09, 0x00, 0x02, 0x00, 0x16, 0x00, 0x6e, 0x01, 0x00, 0x00, 0x00,
            ],
            refs: vec![ScriptRef::Object(crate::PLAYER_REFERENCE)],
            ..Default::default()
        }
    }

    /// The perk owner is the player; `target` is a placed reference `ROBOT`.
    fn activation_world(idx: &EsmIndex) -> (World, EntityId, EntityId) {
        let (mut world, player) = world_with(idx, &[(PERK, 1)]);
        world.insert_resource(PapyrusPlayerEntity(player));
        world.insert_resource(crate::ScriptGame(idx.game));
        let mut pool = FormIdPool::new();
        let form = pool.intern(FormIdPair { plugin: PluginId::from_filename("Test.esm"), local: LocalFormId(ROBOT) });
        world.insert_resource(pool);
        world.register::<FormIdComponent>();
        let target = world.spawn();
        world.insert(target, FormIdComponent(form));
        (world, player, target)
    }

    fn labels(offers: &[ActivateChoiceOffer]) -> Vec<&str> {
        offers.iter().map(|offer| offer.choice.label.as_str()).collect()
    }

    /// PERK-HOOK-007 — an `Add Activate Choice` entry on *Activate* is offered when its Target tab (1) passes
    /// on the activated reference, and not otherwise; the same function on another hook offers nothing, and
    /// the install summary counts only the first as a body its consumer reads.
    #[test]
    fn the_activate_hook_offers_a_choice_for_the_target_its_tabs_accept() {
        let idx = index(
            GameKind::Fallout3NV,
            vec![perk(
                PERK,
                vec![
                    activate_entry(0, 0, fnv::ACTIVATE, label("Deactivate"), vec![alive_target_tab()]),
                    activate_entry(0, 0, fnv::GET_MAX_CARRY_WEIGHT, label("Not a choice"), vec![]),
                ],
            )],
        );
        let summary = PerkEntryTable::from_index(&idx).summary().clone();
        assert_eq!((summary.consumed_bodies, summary.skipped_undecoded), (1, 1), "{summary}");
        let (mut world, player, target) = activation_world(&idx);
        assert_eq!(labels(&compose_activate_choices(&world, player, target)), vec!["Deactivate"]);
        world.insert(target, Dead);
        assert!(compose_activate_choices(&world, player, target).is_empty(), "the Target tab reads the target");
        // A perk the activator does not hold offers nothing.
        let stranger = world.spawn();
        world.insert(stranger, Perks::default());
        assert!(compose_activate_choices(&world, stranger, target).is_empty());
    }

    /// M65 (SNK-PERK-002) — vanilla Robotics Expert's script calls only implemented commands and is offered;
    /// a choice whose script calls one the host lacks (Mister Sandman's `StartMisterSandman`, V17 #6937) is held.
    #[test]
    fn a_choice_whose_script_calls_an_unimplemented_command_is_held() {
        let mut robotics = label("Deactivate");
        robotics.script = Some(Box::new(robotics_expert_script()));
        let mut sandman = label("Sandman");
        // One statement: an opcode no command table row owns, no arguments (`[ff 1f][00 00]`).
        sandman.script = Some(Box::new(ScriptRecord { compiled: vec![0xff, 0x1f, 0x00, 0x00], ..Default::default() }));
        let idx = index(
            GameKind::Fallout3NV,
            vec![perk(
                PERK,
                vec![
                    activate_entry(0, 0, fnv::ACTIVATE, robotics, vec![alive_target_tab()]),
                    activate_entry(0, 0, fnv::ACTIVATE, sandman, vec![alive_target_tab()]),
                ],
            )],
        );
        let (world, player, target) = activation_world(&idx);
        assert!(crate::obscript_cmd::unimplemented_commands(&world, &robotics_expert_script().compiled).is_empty());
        assert_eq!(labels(&compose_activate_choices(&world, player, target)), vec!["Deactivate"]);
    }

    /// The choices follow the entry rank held and the composition order: Skyrim ascends by priority, as    /// The choices follow the entry rank held and the composition order: Skyrim ascends by priority, as
    /// vanilla `VampireFeed`'s 10 / 20 pair is authored.
    #[test]
    fn activate_choices_follow_the_rank_held_and_the_composition_order() {
        let idx = index(
            GameKind::Skyrim,
            vec![perk(
                PERK,
                vec![
                    activate_entry(0, 20, skyrim::ACTIVATE, label("Second"), vec![]),
                    activate_entry(0, 10, skyrim::ACTIVATE, label("First"), vec![]),
                    activate_entry(1, 0, skyrim::ACTIVATE, label("Rank two"), vec![]),
                ],
            )],
        );
        let (world, player, target) = activation_world(&idx);
        assert_eq!(labels(&compose_activate_choices(&world, player, target)), vec!["First", "Second"]);
    }

    /// Fallout 4's *Activate* (14) composes on the message-box page (PERK-HOOK-007): a passing *Add Activate
    /// Choice* entry is offered; picking it runs the entry (PERK-HOOK-012).
    #[test]
    fn fallout_4_activate_entries_compose_on_the_message_box() {
        let mut details = label("Hack");
        details.fragment_index = Some(0);
        let idx = index(GameKind::Fallout4, vec![perk(PERK, vec![activate_entry(0, 0, fo4::ACTIVATE, details, vec![])])]);
        let (mut world, player, target) = activation_world(&idx);
        world.insert_resource(PendingPerkEntries::default());
        let mut fragments = PerkFragments::default();
        fragments.insert(
            PERK,
            FragmentSet {
                vmad: None,
                fragments: vec![(PerkEntryId(0), "PRKF_Test".to_string(), "Fragment_0".to_string())],
            },
        );
        world.insert_resource(fragments);
        let offers = compose_activate_choices(&world, player, target);
        assert_eq!(offers.len(), 1);
        assert_eq!(offers[0].choice.label, "Hack");
        let run = run_activate_choice(&world, &offers[0], player, target);
        assert!(run.fragment && !run.script && !run.spell, "{run:?}");
        assert_eq!(
            world.resource::<PendingPerkEntries>().0,
            vec![PerkEntryRun { perk: PERK, entry: 0, owner: crate::PLAYER_REFERENCE, target: Some(ROBOT) }]
        );
    }

    /// PERK-HOOK-012 (A8) — picking an FO3 / FNV choice runs its embedded script as a reference script on the
    /// activated reference: vanilla `RoboticsExpert`'s `SetUnconscious 1` shuts down the robot itself.
    #[test]
    fn activate_choice_runs_its_entry() {
        let mut details = label("Deactivate");
        details.script = Some(Box::new(robotics_expert_script()));
        let idx = index(GameKind::Fallout3NV, vec![perk(PERK, vec![activate_entry(0, 0, fnv::ACTIVATE, details, vec![])])]);
        let (mut world, player, target) = activation_world(&idx);
        // What the ObScript host reads and writes on a booted FO3 / FNV world.
        world.insert_resource(crate::quest_stages::QuestStageState::default());
        world.insert_resource(crate::quest_stages::QuestObjectiveState::default());
        world.insert_resource(crate::obscript_quests::ObScriptQuestTimers::default());
        world.insert_resource(crate::obscript_quests::ObScriptQuestLocals::default());
        world.insert_resource(crate::obscript_quests::ObScriptEffectLog::default());
        let offers = compose_activate_choices(&world, player, target);
        assert_eq!(offers.len(), 1);
        let run = run_activate_choice(&world, &offers[0], player, target);
        assert!(run.script && !run.fragment && !run.spell, "{run:?}");
        assert!(
            world.get::<crate::ActorControlState>(target).is_some_and(|state| state.unconscious),
            "SetUnconscious ran on the activated reference"
        );
        assert!(
            world.get::<crate::ActorControlState>(player).is_none_or(|state| !state.unconscious),
            "not on the perk owner"
        );
    }

    /// PERK-HOOK-012 — a Skyrim entry reports the fragment its `EPF3` index binds, with the player as `akActor`
    /// and the activated reference as `akTargetRef`; an index the perk binds no fragment to reports nothing.
    #[test]
    fn a_skyrim_activate_entry_reports_its_fragment_with_the_target() {
        let entry = |index: u16| {
            let mut details = label("Feed");
            details.fragment_index = Some(index);
            activate_entry(0, 0, skyrim::ACTIVATE, details, vec![])
        };
        let idx = index(GameKind::Skyrim, vec![perk(PERK, vec![entry(0), entry(3)])]);
        let (mut world, player, target) = activation_world(&idx);
        world.insert_resource(PendingPerkEntries::default());
        let mut fragments = PerkFragments::default();
        fragments.insert(
            PERK,
            FragmentSet {
                vmad: None,
                fragments: vec![(PerkEntryId(0), "PRKF_Test".to_string(), "Fragment_0".to_string())],
            },
        );
        world.insert_resource(fragments);
        let offers = compose_activate_choices(&world, player, target);
        assert!(run_activate_choice(&world, &offers[0], player, target).fragment);
        assert!(!run_activate_choice(&world, &offers[1], player, target).ran(), "index 3 binds nothing");
        assert_eq!(
            world.resource::<PendingPerkEntries>().0,
            vec![PerkEntryRun { perk: PERK, entry: 0, owner: crate::PLAYER_REFERENCE, target: Some(ROBOT) }]
        );
    }
}
