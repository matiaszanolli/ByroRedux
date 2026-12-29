//! Picking a lock (M43) — the player action behind the Story Manager's `LOCK` event.
//!
//! Fallout 4's `PlayerLockpickSuccess` / `CA_PickLock` story events have no player action to hang from here:
//! `lock.rs` says outright that lockpicking "is not implemented yet". This is the smallest action that gives
//! the event a producer, and it is **engine policy**, not the original's rule — no local source documents
//! Fallout 4's lock rules (the Locksmith perk's ranks, the minigame, when a pin breaks):
//!
//! - **What can be picked.** The CK's FO4 `GetLockLevel` page: `0` unlocked, `25` Novice, `50` Advanced,
//!   `75` Expert, `100` Master, and `251..=255` Barred / Chained / Terminal Only / Inaccessible / Requires
//!   Key — so a lock of level `0..=100` is pickable and anything above is not.
//! - **What it takes.** A pick in the inventory: the misc item whose editor id is `BobbyPin` (Fallout 4) or
//!   `Lockpick` (Skyrim and earlier; checked against `Fallout4.esm`'s `EDID`s). There is no minigame, so the
//!   pick works every time and is not used up, and no tier needs a perk.
//! - **Where it applies.** On a title whose Story Manager tree has a `LOCK` root (Fallout 4 and later), and —
//!   since #8144 — on Fallout 3 / New Vegas, whose locks are skill-gated (below) with no Story Manager tree.
//!
//! **Fallout 3 / New Vegas lock rules (#8144).** The charal ruleset's Lockpick table gives the five tiers as
//! deterministic threshold gates (`Very Easy` 0, `Easy` 25, `Average` 50, `Hard` 75, `Very Hard` 100), the
//! GECK *Lock* page's 25/50/75/100 levels. With no minigame in the engine, the instantaneous pick is the
//! "force lock" action: it succeeds when the player's `Lockpick` skill clears the lock level and otherwise
//! **breaks the lock**. A broken lock still takes its key; picking it again needs the FO3/FNV *Ignore Broken
//! Lock* hook (32, Infiltrator) — one extra chance, spent on a second failure (`LockOverride::Broken`).
//! A terminal's hack difficulty is the `TERM` `DNAM` tier (`HackDifficulty`, mapped to the same levels by
//! `terminal_lock`) and its Science threshold is the wiki's 0/25/50/75/100 table; a failed hack **locks the
//! terminal out**, and the *Ignore Locked Terminal* hook (20, Computer Whiz) grants one extra attempt
//! (`LockOverride::LockedOut`). A terminal the `DNAM` flags mark Unlocked is stamped without a lock. The
//! broken / locked-out state, and whether the one extra chance was spent, live in the persisted
//! `ReferenceLockState` ledger so they survive a cell reload and a save.
//!
//! **Terminals** (`HACK`): a locked terminal at the same pickable levels is *hacked* instead — no item, no
//! word game. On Fallout 4 and later the attempt always succeeds (engine policy; the Hacker perk ranks and
//! the minigame are not modelled). It unlocks the terminal and raises `HACK` as `OnStoryHackTerminal(
//! akComputer, abSucceeded)`: the terminal's reference in `R1` and `abSucceeded` in `V1` (always `1` here).
//! A terminal is a reference whose base is a `TERM` record. Terminal menus, bodies and selections are a
//! separate surface.
//!
//! A picked lock is recorded like a key unlock (the persistent lock ledger), and `LOCK` is raised as
//! `OnStoryPickLock(akActor, akLock)` — the player in `R1`, the lock's reference in `R2` (the signature is
//! read from `Quest.pex` in `Fallout4 - Misc.ba2`).

use byroredux_core::ecs::components::{Inventory, Locked};
use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::world::World;
use byroredux_plugin::esm::cell::LockData;
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::esm::records::{EsmIndex, HackDifficulty, TermRecord};
use byroredux_scripting::perk_entry_points::{ignores_broken_lock, ignores_locked_terminal};
use byroredux_scripting::story_manager::{raise_story_event, SmTree, StoryEvent};
use byroredux_scripting::{LockOverride, ReferenceLockState};

/// The `SMEN` mnemonic of the lockpick-success event.
pub(crate) const LOCK: [u8; 4] = *b"LOCK";

/// The way the player gets past a lock without its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bypass {
    /// A lock opened with a held pick.
    Pick,
    /// A terminal hacked.
    Hack,
}

/// What a load order's `TERM` record says a terminal's lock is on Fallout 3 / New Vegas (#8144).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TerminalRule {
    /// `DNAM` byte 0's hack difficulty; `None` on Fallout 4 and later (their lock is the REFR's XLOC).
    pub(crate) hack_difficulty: Option<HackDifficulty>,
    /// `DNAM` byte 1 bit 1: the terminal starts unlocked and needs no hack.
    pub(crate) unlocked: bool,
    /// `PNAM` — the password note that opens it without hacking.
    pub(crate) password_note: Option<u32>,
}

/// The base forms of the load order's terminals (`TERM`) and, on FO3/FNV, their hack rule.
/// `NOT_SAVED_BY_DESIGN`: rebuilt from the records every boot.
#[derive(Debug, Default, Clone)]
pub(crate) struct TerminalBases(std::collections::HashMap<u32, TerminalRule>);

impl Resource for TerminalBases {}

impl TerminalBases {
    fn rule(&self, base: u32) -> Option<TerminalRule> {
        self.0.get(&base).copied()
    }
}

pub(crate) fn install_terminal_bases(world: &mut World, index: &EsmIndex) {
    let bases = index
        .terminals
        .iter()
        .map(|(&form_id, term)| {
            (
                form_id,
                TerminalRule {
                    hack_difficulty: term.hack_difficulty,
                    unlocked: term.unlocked,
                    password_note: term.password_note,
                },
            )
        })
        .collect();
    world.insert_resource(TerminalBases(bases));
}

/// #8144 — the lock a Fallout 3 / New Vegas `TERM` placement carries from its record's `DNAM`. `None`
/// on Fallout 4 and later (the placed reference's `XLOC` is the lock there) and for a terminal whose
/// `DNAM` flags mark it Unlocked.
pub(crate) fn terminal_lock(record: &TermRecord, game: GameKind) -> Option<LockData> {
    if game != GameKind::Fallout3NV || record.unlocked {
        return None;
    }
    let difficulty = record.hack_difficulty?;
    Some(LockData {
        lock_level: difficulty.lock_level(),
        key_form_id: record.password_note,
        flags: 0,
    })
}

/// The `SMEN` mnemonic of the hack-terminal event (editor id `HackComputer`).
pub(crate) const HACK: [u8; 4] = *b"HACK";

/// The highest lock level a pick can open (`Master`).
const MAX_PICKABLE_LEVEL: u8 = 100;

/// ObScript *Actor Value Code* 36 — `Lockpick` (Fallout 3 / New Vegas).
const LOCKPICK_AV_CODE: u32 = 36;
/// ObScript *Actor Value Code* 40 — `Science` (Fallout 3 / New Vegas).
const SCIENCE_AV_CODE: u32 = 40;

/// The base form of the player's picks. `NOT_SAVED_BY_DESIGN`: rebuilt from the records every boot.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct LockpickItem(pub(crate) Option<u32>);

impl Resource for LockpickItem {}

pub(crate) fn install_lockpick_item(world: &mut World, index: &EsmIndex) {
    let form = index
        .items
        .values()
        .filter(|item| matches!(item.common.editor_id.as_str(), "BobbyPin" | "Lockpick"))
        .map(|item| item.form_id)
        .min();
    world.insert_resource(LockpickItem(form));
}

fn has_root(world: &World, mnemonic: [u8; 4]) -> bool {
    world.try_resource::<SmTree>().is_some_and(|tree| tree.roots_by_mnemonic.contains_key(&mnemonic))
}

/// The `TERM` rule of `target`'s base, when it is a terminal.
fn terminal_rule(world: &World, target: EntityId) -> Option<TerminalRule> {
    world
        .get::<byroredux_scripting::SceneAliasCandidate>(target)
        .zip(world.try_resource::<TerminalBases>())
        .and_then(|(candidate, terminals)| terminals.rule(candidate.base_form_id))
}

/// The persistent ledger key of `target`: its placed-reference form id.
fn ledger_form_id(world: &World, target: EntityId) -> Option<u32> {
    world
        .get::<byroredux_scripting::SceneAliasCandidate>(target)
        .map(|candidate| candidate.reference_form_id)
        .filter(|form| *form != 0)
        .or_else(|| byroredux_scripting::condition::entity_global_form_id(world, target))
}

fn lock_state(world: &World, target: EntityId) -> Option<LockOverride> {
    let form_id = ledger_form_id(world, target)?;
    world.try_resource::<ReferenceLockState>()?.override_for(form_id)
}

fn player_holds_pick(world: &World, player: EntityId) -> bool {
    let Some(pick) = world.try_resource::<LockpickItem>().and_then(|item| item.0) else {
        return false;
    };
    world
        .get::<Inventory>(player)
        .is_some_and(|inventory| inventory.count_of(pick) > 0)
}

/// How the player could get past the lock on `target` now, if at all: it is locked at a pickable level and
/// either it is a terminal in a game with the `HACK` event, or the game has the `LOCK` event and the player
/// holds a pick. On Fallout 3 / New Vegas the lock rules are the skill-gated ones in the module docs, and a
/// broken lock or locked-out terminal is offered again only while the *Ignore Broken Lock* /
/// *Ignore Locked Terminal* hook grants its still-unspent extra chance.
pub(crate) fn bypass_of(world: &World, target: EntityId) -> Option<Bypass> {
    let lock = world.get::<Locked>(target).map(|lock| *lock)?;
    if lock.lock_level > MAX_PICKABLE_LEVEL {
        return None;
    }
    let terminal = terminal_rule(world, target);
    if byroredux_scripting::ScriptGame::is_fallout3_nv(world) {
        let player = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world)?;
        let state = lock_state(world, target);
        if terminal.is_some() {
            if let Some(LockOverride::LockedOut { retried, .. }) = state {
                return (!retried && ignores_locked_terminal(world, player)).then_some(Bypass::Hack);
            }
            if matches!(state, Some(LockOverride::Broken { .. })) {
                return None;
            }
            return Some(Bypass::Hack);
        }
        if !player_holds_pick(world, player) {
            return None;
        }
        if let Some(LockOverride::Broken { retried, .. }) = state {
            return (!retried && ignores_broken_lock(world, player)).then_some(Bypass::Pick);
        }
        if matches!(state, Some(LockOverride::LockedOut { .. })) {
            return None;
        }
        return Some(Bypass::Pick);
    }
    if terminal.is_some() {
        return has_root(world, HACK).then_some(Bypass::Hack);
    }
    if !has_root(world, LOCK) {
        return None;
    }
    let player = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world)?;
    player_holds_pick(world, player).then_some(Bypass::Pick)
}

/// Whether the player could get past the lock on `target` now ([`bypass_of`]).
pub(crate) fn can_pick(world: &World, target: EntityId) -> bool {
    bypass_of(world, target).is_some()
}

/// The player's Fallout 3 / New Vegas skill named by ObScript actor-value `code`, as the engine's
/// `GetActorValue` answers it (current value, temporary boosts included). 0 when the load order's AVIF
/// or the player's ActorValues are absent.
fn skill_value(world: &World, player: EntityId, code: u32) -> f32 {
    let Some(avif) =
        byroredux_scripting::obscript_actor_values::actor_value_form(world, code as f32)
    else {
        return 0.0;
    };
    crate::level_up::skill_value(world, player, avif)
}

/// #8144 — whether the player's fall3/NV skill clears `bypass` at `lock_level`: the deterministic
/// Lockpick / Science threshold gate (0/25/50/75/100). Every other game's instantaneous attempt succeeds.
pub(crate) fn attempt_clears_skill_gate(world: &World, bypass: Bypass, lock_level: u8) -> bool {
    if !byroredux_scripting::ScriptGame::is_fallout3_nv(world) {
        return true;
    }
    let Some(player) = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world) else {
        return false;
    };
    let code = match bypass {
        Bypass::Pick => LOCKPICK_AV_CODE,
        Bypass::Hack => SCIENCE_AV_CODE,
    };
    skill_value(world, player, code) >= f32::from(lock_level)
}

/// #8144 — record a failed pick or hack attempt: a normal lock breaks / terminal locks out, and a
/// broken lock's or locked-out terminal's granted extra chance is spent on the second failure.
pub(crate) fn record_failed_attempt(world: &World, target: EntityId, bypass: Bypass, lock: Locked) {
    let Some(form_id) = ledger_form_id(world, target) else {
        return;
    };
    let Some(mut state) = world.try_resource_mut::<ReferenceLockState>() else {
        return;
    };
    if matches!(
        state.override_for(form_id),
        Some(LockOverride::Broken { .. } | LockOverride::LockedOut { .. })
    ) {
        state.spend_retry(form_id);
        return;
    }
    match bypass {
        Bypass::Pick => state.set_broken(form_id, lock.lock_level, lock.key_form_id),
        Bypass::Hack => state.set_locked_out(form_id, lock.lock_level, lock.key_form_id),
    }
}

/// The terminal `target` was hacked by the player: raise `HACK`, `OnStoryHackTerminal(akComputer,
/// abSucceeded)` — the terminal in `R1`, success in `V1`.
pub(crate) fn raise_hack_event(world: &World, target: EntityId) {
    let Some(player) = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world) else {
        return;
    };
    log::info!("terminal hacked: {target:?}; raising HACK");
    raise_story_event(
        world,
        player,
        StoryEvent {
            mnemonic: HACK,
            reference_1: target,
            reference_2: None,
            location_1: None,
            location_2: None,
            scripted: Some(byroredux_scripting::story_manager::ScriptedStoryEvent { keyword: 0, values: [1, 0], has_reference_1: false }),
        },
    );
}

/// The lock on `target` was picked by the player: raise `LOCK` with `OnStoryPickLock(akActor, akLock)`'s
/// two references — the player in `R1`, the lock's reference in `R2` (`Quest.pex` of `Fallout4 - Misc.ba2`).
pub(crate) fn raise_lockpick_event(world: &World, target: EntityId) {
    let Some(player) = byroredux_scripting::papyrus_demo::PapyrusPlayerEntity::get(world) else {
        return;
    };
    log::info!("lock picked: {target:?}; raising LOCK");
    raise_story_event(
        world,
        player,
        StoryEvent {
            mnemonic: LOCK,
            reference_1: player,
            reference_2: Some(target),
            location_1: None,
            location_2: None,
            scripted: None,
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::ecs::components::ItemStack;
    use byroredux_plugin::esm::records::{SmNodeKind, SmNodeRecord};
    use std::collections::HashMap;

    const PIN: u32 = 0xA;

    fn setup(root: bool, pins: u32) -> (World, EntityId, EntityId) {
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<Inventory>();
        world.register::<Locked>();
        let player = world.spawn();
        world.insert(player, Inventory { items: if pins > 0 { vec![ItemStack::new(PIN, pins)] } else { Vec::new() } });
        world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(player));
        world.insert_resource(LockpickItem(Some(PIN)));
        let records = if root {
            HashMap::from([(0x10, SmNodeRecord { form_id: 0x10, kind: SmNodeKind::Event, event_mnemonic: Some(LOCK), ..Default::default() })])
        } else {
            HashMap::new()
        };
        byroredux_scripting::story_manager::install_story_manager(&mut world, &records);
        let door = world.spawn();
        (world, player, door)
    }

    #[test]
    fn a_pick_opens_levels_up_to_master_and_nothing_above() {
        let (mut world, _player, door) = setup(true, 1);
        for (level, pickable) in [(0, true), (25, true), (100, true), (101, false), (251, false), (255, false)] {
            world.insert(door, Locked { lock_level: level, key_form_id: None });
            assert_eq!(can_pick(&world, door), pickable, "level {level}");
        }
    }

    #[test]
    fn it_needs_a_pick_a_lock_and_a_game_with_the_event() {
        let (mut w, _p, door) = setup(true, 0);
        w.insert(door, Locked { lock_level: 25, key_form_id: None });
        assert!(!can_pick(&w, door), "no pick held");
        let (w, _p, door) = setup(true, 1);
        assert!(!can_pick(&w, door), "not locked");
        let (mut w, _p, door) = setup(false, 1);
        w.insert(door, Locked { lock_level: 25, key_form_id: None });
        assert!(!can_pick(&w, door), "no LOCK root: the game keeps its locks shut");
    }

    #[test]
    fn a_pick_success_raises_lock_on_the_player() {
        let (mut w, player, _door) = setup(true, 1);
        let lock = w.spawn();
        raise_lockpick_event(&w, lock);
        let event = w.get::<StoryEvent>(player).map(|e| *e).expect("raised");
        assert_eq!((event.mnemonic, event.reference_1, event.reference_2), (LOCK, player, Some(lock)));
    }

    // ── #8144 — Fallout 3 / New Vegas lock breaking and terminal lockout ─────

    const FNV_DOOR_REF: u32 = 0x1000;
    const FNV_TERM_REF: u32 = 0x2000;
    const TERM_BASE: u32 = 0x3000;
    const AV_LOCKPICK: u32 = 0x4000;
    const AV_SCIENCE: u32 = 0x4001;
    const COMPUTER_WHIZ: u32 = 0x31DC4;
    const INFILTRATOR: u32 = 0x44CB0;

    fn fnv_world(owned: &[(u32, u8)], lockpick: f32, science: f32) -> (World, EntityId) {
        use byroredux_core::character::{CharacterRulesProfile, Perks};
        use byroredux_core::ecs::components::ActorValues;
        use byroredux_plugin::esm::records::{
            AvifRecord, EsmIndex, HackDifficulty, PerkEntry, PerkEntryBody, PerkFunctionData, PerkRecord,
            TermRecord,
        };
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<Inventory>();
        world.register::<Locked>();
        world.register::<ActorValues>();
        world.register::<Perks>();
        world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Fallout3NV));
        world.insert_resource(ReferenceLockState::default());
        world.insert_resource(crate::notifications::PlayerNotifications::default());
        let mut index = EsmIndex {
            game: GameKind::Fallout3NV,
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        for (form_id, editor_id) in [(AV_LOCKPICK, "AVLockpick"), (AV_SCIENCE, "AVScience")] {
            index.actor_values.insert(
                form_id,
                AvifRecord { form_id, editor_id: editor_id.into(), ..Default::default() },
            );
        }
        let entry = |entry_point_index| PerkEntry {
            rank: 0,
            priority: 0,
            body: PerkEntryBody::EntryPoint {
                entry_point_index,
                function: 1,
                tab_count: 1,
                param_type: 1,
                function_data: PerkFunctionData::Float(1.0),
                formatter: Vec::new(),
                extra_flags: Vec::new(),
                details: Default::default(),
            },
            condition_tabs: Vec::new(),
        };
        index.perks.insert(
            COMPUTER_WHIZ,
            PerkRecord {
                form_id: COMPUTER_WHIZ,
                editor_id: "ComputerWhiz".into(),
                entries: vec![entry(byroredux_scripting::perk_entry_points::fnv::IGNORE_LOCKED_TERMINAL)],
                ..Default::default()
            },
        );
        index.perks.insert(
            INFILTRATOR,
            PerkRecord {
                form_id: INFILTRATOR,
                editor_id: "Infiltrator".into(),
                entries: vec![entry(byroredux_scripting::perk_entry_points::fnv::IGNORE_BROKEN_LOCK)],
                ..Default::default()
            },
        );
        index.terminals.insert(
            TERM_BASE,
            TermRecord {
                form_id: TERM_BASE,
                editor_id: "TestTerminal".into(),
                hack_difficulty: Some(HackDifficulty::Average),
                ..Default::default()
            },
        );
        byroredux_scripting::install_actor_value_names(&mut world, &index);
        byroredux_scripting::perk_entry_points::install_perk_entry_points(&mut world, &index);
        install_terminal_bases(&mut world, &index);
        world.insert_resource(LockpickItem(Some(PIN)));
        let player = world.spawn();
        world.insert(
            player,
            Inventory { items: vec![ItemStack::new(PIN, 1)] },
        );
        world.insert(
            player,
            ActorValues::from_pairs([(AV_LOCKPICK, lockpick), (AV_SCIENCE, science)]),
        );
        let mut perks = Perks::default();
        for &(perk, rank) in owned {
            perks.set_rank(perk, rank);
        }
        world.insert(player, perks);
        world.insert_resource(byroredux_scripting::papyrus_demo::PapyrusPlayerEntity(player));
        (world, player)
    }

    fn spawn_door(world: &mut World, level: u8) -> EntityId {
        let door = world.spawn();
        world.insert(door, Locked { lock_level: level, key_form_id: None });
        world.insert(
            door,
            byroredux_scripting::SceneAliasCandidate {
                reference_form_id: FNV_DOOR_REF,
                base_form_id: 0x9000,
                ..Default::default()
            },
        );
        door
    }

    fn spawn_terminal(world: &mut World, level: u8) -> EntityId {
        let terminal = world.spawn();
        world.insert(terminal, Locked { lock_level: level, key_form_id: None });
        world.insert(
            terminal,
            byroredux_scripting::SceneAliasCandidate {
                reference_form_id: FNV_TERM_REF,
                base_form_id: TERM_BASE,
                ..Default::default()
            },
        );
        terminal
    }

    /// #8144 — a Fallout 3 / New Vegas pick under the lock's Lockpick tier breaks the lock; Infiltrator's
    /// *Ignore Broken Lock* grants exactly one more attempt, spent on the next failure.
    #[test]
    fn a_fnv_pick_below_the_lock_level_breaks_it_and_infiltrator_grants_one_retry() {
        let (mut world, _player) = fnv_world(&[], 25.0, 0.0);
        let door = spawn_door(&mut world, 50);
        assert_eq!(bypass_of(&world, door), Some(Bypass::Pick));
        assert!(!attempt_clears_skill_gate(&world, Bypass::Pick, 50));
        record_failed_attempt(&world, door, Bypass::Pick, Locked { lock_level: 50, key_form_id: None });
        assert_eq!(
            world.resource::<ReferenceLockState>().override_for(FNV_DOOR_REF),
            Some(LockOverride::Broken { lock_level: 50, key_form_id: None, retried: false })
        );
        assert_eq!(bypass_of(&world, door), None, "without Infiltrator a broken lock stays shut");

        let (mut world, _player) = fnv_world(&[(INFILTRATOR, 1)], 25.0, 0.0);
        let door = spawn_door(&mut world, 50);
        record_failed_attempt(&world, door, Bypass::Pick, Locked { lock_level: 50, key_form_id: None });
        assert_eq!(bypass_of(&world, door), Some(Bypass::Pick), "Infiltrator grants one more try");
        record_failed_attempt(&world, door, Bypass::Pick, Locked { lock_level: 50, key_form_id: None });
        assert_eq!(
            world.resource::<ReferenceLockState>().override_for(FNV_DOOR_REF),
            Some(LockOverride::Broken { lock_level: 50, key_form_id: None, retried: true })
        );
        assert_eq!(bypass_of(&world, door), None, "the one extra chance is spent on the second failure");

        let (world, _player) = fnv_world(&[(INFILTRATOR, 1)], 75.0, 0.0);
        assert!(attempt_clears_skill_gate(&world, Bypass::Pick, 50), "Lockpick 75 clears an Average lock");
        assert!(attempt_clears_skill_gate(&world, Bypass::Pick, 75), "Lockpick 75 clears Hard");
        assert!(!attempt_clears_skill_gate(&world, Bypass::Pick, 76), "the gate is skill >= level");
    }

    /// #8144 — a Fallout 3 / New Vegas hack under the terminal's Science tier locks it out; Computer Whiz's
    /// *Ignore Locked Terminal* grants exactly one more attempt.
    #[test]
    fn a_fnv_hack_below_the_terminal_level_locks_it_out_and_computer_whiz_grants_one_retry() {
        let (mut world, _player) = fnv_world(&[], 0.0, 25.0);
        let terminal = spawn_terminal(&mut world, 50);
        assert_eq!(bypass_of(&world, terminal), Some(Bypass::Hack));
        assert!(!attempt_clears_skill_gate(&world, Bypass::Hack, 50));
        record_failed_attempt(&world, terminal, Bypass::Hack, Locked { lock_level: 50, key_form_id: None });
        assert_eq!(
            world.resource::<ReferenceLockState>().override_for(FNV_TERM_REF),
            Some(LockOverride::LockedOut { lock_level: 50, key_form_id: None, retried: false })
        );
        assert_eq!(bypass_of(&world, terminal), None, "without Computer Whiz a locked-out terminal stays shut");

        let (mut world, _player) = fnv_world(&[(COMPUTER_WHIZ, 1)], 0.0, 25.0);
        let terminal = spawn_terminal(&mut world, 50);
        record_failed_attempt(&world, terminal, Bypass::Hack, Locked { lock_level: 50, key_form_id: None });
        assert_eq!(bypass_of(&world, terminal), Some(Bypass::Hack), "Computer Whiz grants one more try");
        record_failed_attempt(&world, terminal, Bypass::Hack, Locked { lock_level: 50, key_form_id: None });
        assert_eq!(
            world.resource::<ReferenceLockState>().override_for(FNV_TERM_REF),
            Some(LockOverride::LockedOut { lock_level: 50, key_form_id: None, retried: true })
        );
        assert_eq!(bypass_of(&world, terminal), None, "the one extra chance is spent on the second failure");

        let (world, _player) = fnv_world(&[(COMPUTER_WHIZ, 1)], 0.0, 50.0);
        assert!(attempt_clears_skill_gate(&world, Bypass::Hack, 50), "Science 50 clears an Average terminal");
        assert!(!attempt_clears_skill_gate(&world, Bypass::Hack, 75), "Science 50 does not clear Hard");
    }

    /// #8144 — a terminal's lock comes from its `TERM` record (`DNAM` tier, Unlocked flag, password note);
    /// Fallout 4 and later keep the placed reference's own XLOC.
    #[test]
    fn a_terminal_lock_is_the_term_records_dnam_tier_and_password_note() {
        use byroredux_plugin::esm::records::HackDifficulty;
        let term = |difficulty, unlocked, password_note| TermRecord {
            hack_difficulty: difficulty,
            unlocked,
            password_note,
            ..Default::default()
        };
        assert_eq!(
            terminal_lock(
                &term(Some(HackDifficulty::Average), false, Some(0x77)),
                GameKind::Fallout3NV
            ),
            Some(LockData { lock_level: 50, key_form_id: Some(0x77), flags: 0 })
        );
        assert_eq!(
            terminal_lock(&term(Some(HackDifficulty::Hard), true, None), GameKind::Fallout3NV),
            None,
            "an Unlocked terminal is stamped without a lock"
        );
        assert_eq!(
            terminal_lock(&term(Some(HackDifficulty::RequiresKey), false, None), GameKind::Fallout3NV)
                .map(|lock| lock.lock_level),
            Some(255),
            "Requires Key cannot be hacked"
        );
        assert_eq!(
            terminal_lock(&term(Some(HackDifficulty::Easy), false, None), GameKind::Fallout4),
            None,
            "Fallout 4's locked terminal takes its lock from the placed reference's XLOC"
        );
    }

    /// #8144 — every game's instantaneous attempt succeeds; only Fallout 3 / New Vegas gate on the
    /// player's skill.
    #[test]
    fn only_fallout_fnv_skill_gates_its_instant_pick_and_hack() {
        let mut world = World::new();
        assert!(attempt_clears_skill_gate(&world, Bypass::Pick, 100));
        assert!(attempt_clears_skill_gate(&world, Bypass::Hack, 100));
        world.insert_resource(byroredux_scripting::ScriptGame(GameKind::Fallout4));
        assert!(attempt_clears_skill_gate(&world, Bypass::Pick, 100));
        assert!(attempt_clears_skill_gate(&world, Bypass::Hack, 100));
    }

    /// #8144 — the interaction flow: a Fallout 3 / New Vegas pick that misses breaks the lock, tells the
    /// player, and only the one retry Infiltrator grants can try again; a second miss spends it for good.
    #[test]
    fn a_fnv_pick_breaks_the_lock_and_infiltrator_adds_one_retry() {
        let (mut world, _player) = fnv_world(&[(INFILTRATOR, 1)], 25.0, 0.0);
        let door = spawn_door(&mut world, 50);
        assert!(!crate::interaction::open_lock_for_console(&world, door));
        assert!(world.get::<Locked>(door).is_some(), "the lock stays shut");
        assert_eq!(crate::notifications::drain(&world), vec!["The lock broke".to_owned()]);
        assert_eq!(
            world.resource::<ReferenceLockState>().override_for(FNV_DOOR_REF),
            Some(LockOverride::Broken { lock_level: 50, key_form_id: None, retried: false })
        );
        assert!(!crate::interaction::open_lock_for_console(&world, door), "Infiltrator's retry is attempted");
        assert_eq!(
            world.resource::<ReferenceLockState>().override_for(FNV_DOOR_REF),
            Some(LockOverride::Broken { lock_level: 50, key_form_id: None, retried: true }),
            "the retry failed and the one extra chance is spent"
        );
        assert_eq!(crate::notifications::drain(&world), vec!["The lock broke".to_owned()]);
        assert!(!crate::interaction::open_lock_for_console(&world, door));
        assert!(crate::notifications::drain(&world).is_empty(), "a permanently broken lock is refused before any attempt");
    }

    /// #8144 — the same flow for a terminal: a failed hack locks it out, and Computer Whiz grants one retry.
    #[test]
    fn a_fnv_hack_locks_the_terminal_out_and_computer_whiz_adds_one_retry() {
        let (mut world, _player) = fnv_world(&[(COMPUTER_WHIZ, 1)], 0.0, 25.0);
        let terminal = spawn_terminal(&mut world, 50);
        assert!(!crate::interaction::open_lock_for_console(&world, terminal));
        assert!(world.get::<Locked>(terminal).is_some());
        assert_eq!(crate::notifications::drain(&world), vec!["The terminal is locked out".to_owned()]);
        assert_eq!(
            world.resource::<ReferenceLockState>().override_for(FNV_TERM_REF),
            Some(LockOverride::LockedOut { lock_level: 50, key_form_id: None, retried: false })
        );
        assert!(!crate::interaction::open_lock_for_console(&world, terminal));
        assert_eq!(
            world.resource::<ReferenceLockState>().override_for(FNV_TERM_REF),
            Some(LockOverride::LockedOut { lock_level: 50, key_form_id: None, retried: true })
        );
        assert_eq!(crate::notifications::drain(&world), vec!["The terminal is locked out".to_owned()]);
        assert!(!crate::interaction::open_lock_for_console(&world, terminal));
        assert!(crate::notifications::drain(&world).is_empty());
    }

    /// #8144 — a skill that clears the lock opens it and records `Unlocked`; a broken lock still opens
    /// with its key.
    #[test]
    fn a_fnv_skill_clearing_attempt_opens_and_a_broken_lock_still_takes_its_key() {
        let (mut world, _player) = fnv_world(&[(INFILTRATOR, 1)], 50.0, 50.0);
        let door = spawn_door(&mut world, 50);
        assert!(crate::interaction::open_lock_for_console(&world, door));
        assert!(world.get::<Locked>(door).is_none());
        assert_eq!(
            world.resource::<ReferenceLockState>().override_for(FNV_DOOR_REF),
            Some(LockOverride::Unlocked)
        );
        assert_eq!(crate::notifications::drain(&world), vec!["Picked the lock".to_owned()]);

        const KEY: u32 = 0xBEEF;
        let (mut world, player) = fnv_world(&[], 25.0, 0.0);
        let locked = world.spawn();
        world.insert(locked, Locked { lock_level: 50, key_form_id: Some(KEY) });
        world.insert(
            locked,
            byroredux_scripting::SceneAliasCandidate {
                reference_form_id: FNV_DOOR_REF,
                base_form_id: 0x9000,
                ..Default::default()
            },
        );
        record_failed_attempt(&world, locked, Bypass::Pick, Locked { lock_level: 50, key_form_id: Some(KEY) });
        world
            .get_mut::<Inventory>(player)
            .unwrap()
            .push(ItemStack::new(KEY, 1));
        assert!(crate::interaction::open_lock_for_console(&world, locked), "the key opens the broken lock");
        assert!(world.get::<Locked>(locked).is_none());
        assert_eq!(
            world.resource::<ReferenceLockState>().override_for(FNV_DOOR_REF),
            Some(LockOverride::Unlocked),
            "the key clears the broken state"
        );
    }
}
