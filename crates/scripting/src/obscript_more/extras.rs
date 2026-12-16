//! The last slice of the command surface of [`super`]: the challenge, casino, calendar, music, texture,
//! weapon-use, placement and reload commands, with the requests and derived tables they need.

use std::collections::HashMap;

use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::World;
use byroredux_plugin::esm::records::EsmIndex;

use super::{answer, caller, done, flag, ledger, MenuRequest, PendingMenus};
use crate::obscript_actions::{Action, Context};
use crate::obscript_cmd::{Command, Games};
use crate::obscript_effects::{form_arg, live, num};
use crate::obscript_vm::ObScriptValue;

/// The strings of the command being run, handed over by the VM just before the call (`SwapTexture`'s
/// slot and texture, `EssentialDeathReload`'s message). `NOT_SAVED_BY_DESIGN`: transient.
#[derive(Debug, Default)]
pub struct TextArguments(pub Vec<String>);

impl byroredux_core::ecs::Resource for TextArguments {}

/// A track `PlayMusic` can name, by music type.
#[derive(Debug, Clone, PartialEq)]
pub struct MusicTrack {
    pub form_id: u32,
    /// Relative to the `music\` archive folder.
    pub file: String,
    pub looping: bool,
    /// The authored level; only a negative value attenuates.
    pub decibels: f32,
}

/// The load order's music types (`MUSC`) by lowercased editor ID. `NOT_SAVED_BY_DESIGN`: rebuilt from the
/// records at every content load.
#[derive(Debug, Default, Clone)]
pub struct MusicTracks {
    by_editor_id: crate::name_table::EditorIdTable<MusicTrack>,
    /// FormID → its editor ID, for `by_form`.
    by_form: HashMap<u32, String>,
}

impl byroredux_core::ecs::Resource for MusicTracks {}

impl MusicTracks {
    pub fn from_index(index: &EsmIndex) -> Self {
        let mut out = Self::default();
        // A type with no file is kept: `PlayMusic 1NoMusic` silences the scripted layer (MUS-SRC-004).
        for musc in index.music_types.values() {
            out.by_form.insert(musc.form_id, musc.editor_id.clone());
            if !musc.editor_id.is_empty() {
                out.by_editor_id.insert(&musc.editor_id, MusicTrack { form_id: musc.form_id, file: musc.file.clone(), looping: musc.looping(), decibels: musc.decibels });
            }
        }
        out
    }

    pub fn by_editor_id(&self, name: &str) -> Option<&MusicTrack> {
        self.by_editor_id.get(name)
    }

    pub fn by_form(&self, form: u32) -> Option<&MusicTrack> {
        self.by_editor_id.get(self.by_form.get(&form)?)
    }

    pub(crate) fn contains_form(&self, form: u32) -> bool {
        self.by_form.contains_key(&form)
    }
}

/// A track a script asked to play (`PlayMusic`), for the app's audio. `NOT_SAVED_BY_DESIGN`: drained by
/// the audio system the frame it is raised.
#[derive(Debug, Default)]
pub struct PendingMusic(pub Vec<MusicTrack>);

impl byroredux_core::ecs::Resource for PendingMusic {}

/// What an Oblivion script asked `StreamMusic` to play, as written: a quoted path relative to the game
/// folder, or `Public`, `Explore`, `Dungeon`, `Random` (CS *StreamMusic*; Game Music MUS-SCR-003).
/// `NOT_SAVED_BY_DESIGN`: drained by the music system the frame it is raised.
#[derive(Debug, Default)]
pub struct PendingStreamMusic(pub Vec<String>);

impl byroredux_core::ecs::Resource for PendingStreamMusic {}

/// Oblivion's music categories as OBSE reads and writes them (`GetCellMusicType`,
/// `SetCellMusicType`; Game Music MUS-SCR-004): `0` Default, `1` Public, `2` Dungeon.
///
/// `NOT_SAVED_BY_DESIGN`, and not cleared by a load (#6930). Sourced: `Cmd_SetCellMusicType_Execute`
/// (xOBSE `obse/obse/Commands_Cell.cpp`) writes an `ExtraCellMusicType` into the cell's in-memory
/// extra data and marks no change on the form, so Oblivion's save does not carry it and a fresh
/// process starts without it. Inferred, not measured: that a load in the same process keeps it
/// (nothing reloads the cell's extra data from the master). No Oblivion.exe load-path reading or
/// in-game capture backs that half yet. These overrides keep it across a load.
#[derive(Debug, Default)]
pub struct CellMusicTypes {
    /// The player's cell's category, published by the music system each frame.
    pub current: u32,
    /// Categories `SetCellMusicType` gave cells, by CELL FormID; read before the cell's `XCMT`.
    pub overrides: HashMap<u32, u32>,
    /// Bumped on every change, so the music system re-resolves the Location layer.
    pub changes: u64,
}

impl byroredux_core::ecs::Resource for CellMusicTypes {}

/// A texture swap a script asked for (`SwapTexture <ref> "<slot>" "<texture>"`): the meshes under `target`
/// whose texture is named `slot` take `texture`. `NOT_SAVED_BY_DESIGN`: drained by the render-side swap
/// system the frame it is raised.
#[derive(Debug, Clone, PartialEq)]
pub struct TextureSwap {
    pub target: EntityId,
    pub slot: String,
    pub texture: String,
}

#[derive(Debug, Default)]
pub struct PendingTextureSwaps(pub Vec<TextureSwap>);

impl byroredux_core::ecs::Resource for PendingTextureSwaps {}

/// `UseWeapon`: the actor draws `weapon` and uses it on `target` `shots` times. `NOT_SAVED_BY_DESIGN`:
/// the app's weapon-use system consumes it over the next seconds; a save mid-volley loses the rest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UseWeaponRequest {
    pub weapon: u32,
    /// The target's reference, or 0 to fire along the actor's own facing (AIP-UW-007).
    pub target: u32,
    pub shots: u32,
    /// The shots hit but deal no damage (the PACK's Do No Damage flag).
    pub harmless: bool,
    /// What only a UseWeapon *package* asks for; the ObScript command leaves it at its default.
    pub options: UseWeaponOptions,
}

/// The `PKW3` / flag options of a UseWeapon package (M42 AIP-UW-003..005). The default is the ObScript
/// command's behaviour: fire on the weapon's attack interval, with no hit guarantee and no blocker check.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct UseWeaponOptions {
    /// Shots in one volley; the actor pauses [`Self::pause_secs`] after each. 0 fires continuously.
    pub volley_shots: u32,
    /// Seconds between volleys (AIP-UW-005).
    pub pause_secs: f32,
    /// Always Hit: each shot lands on the target whatever stands in the way (AIP-UW-004).
    pub always_hit: bool,
    /// Hold Fire When Blocked: no shot while a movable object is in the line of fire (AIP-UW-003).
    pub hold_fire_when_blocked: bool,
    /// Crouch To Reload: the actor holds its crouched reload pose through each pause between volleys
    /// (AIP-UW-006).
    pub crouch_to_reload: bool,
}

impl byroredux_core::ecs::storage::Component for UseWeaponRequest {
    type Storage = byroredux_core::ecs::sparse_set::SparseSetStorage<Self>;
}

/// `EssentialDeathReload "message"`: the game is to show the message, then load the last save.
/// `NOT_SAVED_BY_DESIGN`: consumed the frame it is raised.
#[derive(Debug, Default)]
pub struct ReloadRequest(pub Option<String>);

impl byroredux_core::ecs::Resource for ReloadRequest {}

/// The two ash-pile activators (`DefaultAshPile1`, `DefaultAshPile2`: *AttachAshPile* "iType: 1 = normal
/// ash pile, 2 = plasma goo pile"). `NOT_SAVED_BY_DESIGN`: found in the records at every content load.
#[derive(Debug, Default, Clone, Copy)]
pub struct AshPiles {
    pub normal: u32,
    pub goo: u32,
}

impl byroredux_core::ecs::Resource for AshPiles {}

impl AshPiles {
    pub fn from_index(index: &EsmIndex) -> Self {
        let find = |name: &str| index.activators.iter().find(|(_, acti)| acti.editor_id.eq_ignore_ascii_case(name)).map(|(&form, _)| form).unwrap_or(0);
        Self { normal: find("DefaultAshPile1"), goo: find("DefaultAshPile2") }
    }
}

/// This slice's resources and components.
pub fn install(world: &mut World) {
    world.init_resource::<TextArguments>();
    world.init_resource::<MusicTracks>();
    world.init_resource::<PendingMusic>();
    world.init_resource::<PendingStreamMusic>();
    world.init_resource::<CellMusicTypes>();
    world.init_resource::<PendingTextureSwaps>();
    world.init_resource::<ReloadRequest>();
    world.init_resource::<AshPiles>();
    world.register::<UseWeaponRequest>();
}

fn texts(world: &World) -> Vec<String> {
    world.try_resource_mut::<TextArguments>().map(|mut texts| std::mem::take(&mut texts.0)).unwrap_or_default()
}

fn elapsed_days(world: &World) -> u64 {
    world.try_resource::<crate::globals::GameCalendar>().map_or(0, |calendar| calendar.days_elapsed)
}

// ── challenges (GECK *Challenge*) ──────────────────────────────────────────────────────────
fn challenge(world: &World, _fallout: bool, cmd: u16, args: &[ObScriptValue], _ctx: &Context) -> Action {
    match form_arg(args, 0) {
        Some(challenge) => {
            let known = if cmd == 0x125e { crate::challenges::unlock(world, challenge) } else { crate::challenges::remove_recurring(world, challenge) };
            if known {
                done(format!("{} {challenge:08X}", if cmd == 0x125e { "UnlockChallenge" } else { "RemoveRecurringFromChallenge" }))
            } else {
                Action::Declined
            }
        }
        None => Action::Declined,
    }
}

fn cmd_1266(world: &World, _fallout: bool, _cmd: u16, args: &[ObScriptValue], _ctx: &Context) -> Action {
    match form_arg(args, 0).and_then(|challenge| crate::challenges::completed(world, challenge)) {
        Some(completed) => flag(completed),
        None => Action::Declined,
    }
}

// ── casinos ────────────────────────────────────────────────────────────────────────────────
// `GetCasinoWinningsLevel <casino>`: the winnings level (1 small, 2 big, 3 whale, 4 banned — the
// casino-comps scripts' `SmallFry` / `BigWinner` / `Whale` / `Banned`) of what the player has won
// there. The engine runs no casino game, so nothing has been won: level 0.
fn get_casino_winnings_level(world: &World, _fallout: bool, _cmd: u16, args: &[ObScriptValue], _ctx: &Context) -> Action {
    match form_arg(args, 0) {
        Some(casino) => answer(ledger(world, |l| l.value(0x125c, casino)).flatten().unwrap_or(0.0)),
        None => Action::Declined,
    }
}

// The blackjack, roulette and slot-machine screens: asked of the UI that shows them.
fn cmd_1254(world: &World, _fallout: bool, cmd: u16, args: &[ObScriptValue], _ctx: &Context) -> Action {
    // GECK *MenuTypes*: 1081 Blackjack, 1082 Roulette, 1080 Slot Machine.
    let (menu, code) = match cmd {
        0x1254 => ("blackjack", 1081),
        0x1256 => ("roulette", 1082),
        _ => ("slot machine", 1080),
    };
    let casino = form_arg(args, 0).unwrap_or(0);
    if let Some(mut menus) = world.try_resource_mut::<PendingMenus>() {
        menus.0.push(MenuRequest::coded(menu, Some(code), casino));
    }
    done(format!("Show{menu}Menu {casino:08X}"))
}

// ── calendar ───────────────────────────────────────────────────────────────────────────────
// GECK / CS *GetDayOfWeek*: 0 Sunday .. 6 Saturday.
fn get_day_of_week(world: &World, _fallout: bool, _cmd: u16, _args: &[ObScriptValue], _ctx: &Context) -> Action {
    answer(crate::globals::day_of_week(world, elapsed_days(world)) as f32)
}

// ── actors ─────────────────────────────────────────────────────────────────────────────────
// `GetOwnerLastTarget`: the last actor the calling actor (the owner of the effect or script)
// struck. No page documents it; the one vanilla use is `Set UnluckyDude to GetOwnerLastTarget`
// in the Miss Fortune ability's `OnHit`, which then casts at him.
fn get_owner_last_target(world: &World, _fallout: bool, _cmd: u16, _args: &[ObScriptValue], ctx: &Context) -> Action {
    match caller(world, ctx) {
        Some((form, _)) => Action::Done {
            value: Some(ObScriptValue::Ref(ledger(world, |l| l.last_target(form)).flatten().unwrap_or(0))),
            effect: String::new(),
        },
        None => Action::Declined,
    }
}

// GECK *UseWeapon <weapon> <where to stand> <target> <shots> [crouch] [hold fire] [always hit]
// [no damage] [target place]*: "has an actor use its weapon".
fn cmd_119c(world: &World, _fallout: bool, _cmd: u16, args: &[ObScriptValue], ctx: &Context) -> Action {
    match (caller(world, ctx), form_arg(args, 0), form_arg(args, 2)) {
        (Some((_, actor)), Some(weapon), Some(target)) => {
            if let Some(mut requests) = world.query_mut::<UseWeaponRequest>() {
                requests.insert(actor, UseWeaponRequest { weapon, target, shots: num(args, 3).max(1.0) as u32, harmless: false, options: UseWeaponOptions::default() });
            }
            done(format!("UseWeapon {weapon:08X} on {target:08X}"))
        }
        _ => Action::Declined,
    }
}

// ── presentation ───────────────────────────────────────────────────────────────────────────
// GECK *PlayMusic <music type>*: plays the music type in place of the cell's music (#6899: vanilla
// scripts rely on it replacing what plays; `PlayMusic 1NoMusic` silences it).
fn cmd_11ff(world: &World, _fallout: bool, _cmd: u16, args: &[ObScriptValue], _ctx: &Context) -> Action {
    match args.first() {
        Some(ObScriptValue::Ref(form)) if *form != 0 => {
            let Some(track) = world.try_resource::<MusicTracks>().and_then(|tracks| tracks.by_form(*form).cloned()) else { return Action::Declined };
            if let Some(mut pending) = world.try_resource_mut::<PendingMusic>() {
                pending.0.push(track);
            }
            done(format!("PlayMusic {form:08X}"))
        }
        _ => Action::Declined,
    }
}

// CS *StreamMusic "<file>" | Public | Explore | Dungeon | Random*: "start playing a new track or play a
// specific music file" — the music system's Script layer (MUS-SCR-003).
fn stream_music(world: &World, _fallout: bool, _cmd: u16, _args: &[ObScriptValue], _ctx: &Context) -> Action {
    let Some(text) = texts(world).into_iter().next().filter(|text| !text.trim().is_empty()) else { return Action::Declined };
    let summary = format!("StreamMusic {text}");
    if let Some(mut pending) = world.try_resource_mut::<PendingStreamMusic>() {
        pending.0.push(text);
    }
    done(summary)
}

// CS *GetCellMusicType* (OBSE v0014): "Returns the music type of the player's current cell."
fn get_cell_music_type(world: &World, _fallout: bool, _cmd: u16, _args: &[ObScriptValue], _ctx: &Context) -> Action {
    answer(world.try_resource::<CellMusicTypes>().map_or(0, |types| types.current) as f32)
}

// CS *SetCellMusicType cell:ref musicType:int* (OBSE v0021): "Sets the music type used in the
// specified cell" — 0 Default, 1 Public, 2 Dungeon.
fn set_cell_music_type(world: &World, _fallout: bool, _cmd: u16, args: &[ObScriptValue], _ctx: &Context) -> Action {
    let (Some(cell), value) = (form_arg(args, 0).filter(|cell| *cell != 0), num(args, 1)) else { return Action::Declined };
    if !(0.0..=2.0).contains(&value) || value.fract() != 0.0 {
        return Action::Declined;
    }
    let Some(mut types) = world.try_resource_mut::<CellMusicTypes>() else { return Action::Declined };
    // A script that sets the same category every frame changes nothing: bumping `changes` anyway
    // re-translated the music each frame (AUD-6).
    if types.overrides.insert(cell, value as u32) != Some(value as u32) {
        types.changes += 1;
    }
    done(format!("SetCellMusicType {cell:08X} {value}"))
}

// `SwapTexture <ref> "<slot>" "<texture>"`: the end-slide screens' picture.
fn swap_texture(world: &World, _fallout: bool, _cmd: u16, args: &[ObScriptValue], _ctx: &Context) -> Action {
    let strings = texts(world);
    match (form_arg(args, 0).and_then(|form| live(world, form)), strings.as_slice()) {
        (Some(target), [slot, texture]) => {
            if let Some(mut pending) = world.try_resource_mut::<PendingTextureSwaps>() {
                pending.0.push(TextureSwap { target, slot: slot.clone(), texture: texture.clone() });
            }
            done(format!("SwapTexture {slot} {texture}"))
        }
        _ => Action::Declined,
    }
}

// CS *EssentialDeathReload "message"*: "force reload of the game (same as when the player dies). The
// message will appear first, then the reload menu."
fn cmd_114d(world: &World, _fallout: bool, _cmd: u16, _args: &[ObScriptValue], _ctx: &Context) -> Action {
    let message = texts(world).into_iter().next().unwrap_or_default();
    crate::obscript_state::show_warning(world, &message);
    if let Some(mut reload) = world.try_resource_mut::<ReloadRequest>() {
        reload.0 = Some(message);
    }
    done("EssentialDeathReload")
}

// ── placement ──────────────────────────────────────────────────────────────────────────────
// GECK *AttachAshPile [type]*: "attaches an ash pile to the calling reference" — 1 the normal one,
// 2 the plasma goo pile.
fn cmd_1211(world: &World, _fallout: bool, _cmd: u16, args: &[ObScriptValue], ctx: &Context) -> Action {
    match caller(world, ctx) {
        Some((at, _)) => {
            let piles = world.try_resource::<AshPiles>().map(|piles| *piles).unwrap_or_default();
            let base = if num(args, 0) as i32 == 2 { piles.goo } else { piles.normal };
            if base == 0 {
                return Action::Declined;
            }
            match place_at_reference(world, base, at) {
                Some(form) => Action::Done { value: Some(ObScriptValue::Ref(form)), effect: format!("AttachAshPile {base:08X} at {at:08X}") },
                None => Action::Declined,
            }
        }
        None => Action::Declined,
    }
}

// GECK *PlaceAtReticle <object> [i1 i2 distance]*: "places the object at the spot the crosshair is
// pointing at" — the reticle's hit point, asked through the query the app installs.
fn cmd_1263(world: &World, _fallout: bool, _cmd: u16, args: &[ObScriptValue], _ctx: &Context) -> Action {
    match (form_arg(args, 0), super::engine_queries(world)) {
        (Some(base), queries) => {
            let distance = if args.len() > 3 { num(args, 3) } else { 0.0 };
            let (Some(point), Some(place)) = (queries.reticle_point.and_then(|reticle| reticle(world, distance)), queries.placement_at) else {
                return Action::Declined;
            };
            let Some(placement) = place(world, point) else { return Action::Declined };
            let Some(mut created) = world.try_resource_mut::<crate::CreatedReferences>() else { return Action::Declined };
            let Some(form) = created.scripted_ids().next() else { return Action::Declined };
            created.create_scripted(form, base, crate::PLAYER_REFERENCE, false);
            created.place(form, placement);
            Action::Done { value: Some(ObScriptValue::Ref(form)), effect: format!("PlaceAtReticle {base:08X}") }
        }
        _ => Action::Declined,
    }
}

// GECK *DisableAllMines*: "disables all the mines located in the cell the player is in" — every
// placed mine (a weapon of the mine animation types) the player's cell holds.
fn disable_all_mines(world: &World, _fallout: bool, _cmd: u16, _args: &[ObScriptValue], ctx: &Context) -> Action {
    let mines = mines_in_player_cell(world);
    for &mine in &mines {
        crate::obscript_cmd::run(world, 0x1022, &[], &Context { caller: Some(mine), ..*ctx });
    }
    done(format!("DisableAllMines {}", mines.len()))
}

// CS *TrapUpdate*: "special function which allows traps to deal damage ... everytime it's called it
// checks whether any actor is in contact with the trap and takes care of the damage", by the
// variables the trap's script declares (the VM hands them over): `fTrapDamage` each time the trap
// affects an actor, `fTrapPushBack` the push, `fTrapMinVelocity` the speed the trap must have
// relative to the actor, `bTrapContinuous` (0 only on first contact, 1 every call while in contact),
// `fLevelledDamage` extra per level of the actor.
fn trap_update_command(world: &World, _fallout: bool, _cmd: u16, args: &[ObScriptValue], ctx: &Context) -> Action {
    trap_update(world, args, ctx)
}

/// The xNVSE / OBSE load-order query `cmd` answered from the active load order (#7621). `None` when the loaded
/// game's extender has no such opcode or no load order is installed.
pub(crate) fn load_order_answer(world: &World, cmd: u16, plugin: &str) -> Option<f32> {
    use crate::obscript::ObscriptDialect::{Obse, Xnvse};
    use byroredux_sdk::virtual_legacy_index::{
        adapt_virtual_legacy_obscript_load_order, VirtualLegacyObscriptCall as Call, VirtualLegacyObscriptResult as Answer,
    };
    let dialect = world.try_resource::<crate::obscript::ScriptExtender>().and_then(|extender| extender.0)?;
    let plugin = plugin.to_owned();
    let call = match (dialect, cmd) {
        (Xnvse, 0x14ae) | (Obse, 0x1651) => Call::IsModLoaded { plugin },
        (Xnvse, 0x14af) | (Obse, 0x165e) => Call::GetModIndex { plugin },
        (Xnvse, 0x14b0) => Call::GetNumLoadedMods,
        _ => return None,
    };
    let catalog = world.try_resource::<crate::LegacyObscriptContentCatalog>()?.0.clone();
    let virtual_legacy_index = world.try_resource::<crate::LegacyObscriptVirtualLegacyIndex>()?.0.clone();
    if catalog.is_empty() {
        return None;
    }
    let result = adapt_virtual_legacy_obscript_load_order(&virtual_legacy_index, &catalog, call);
    match result {
        Answer::Bool(value) => Some(f32::from(u8::from(value))),
        Answer::Integer(value) => Some(value as f32),
        Answer::String(_) => None,
    }
}

// The string forms arrive already answered: `text_argument` leads the arguments with the value.
fn mod_query_command(_world: &World, _fallout: bool, _cmd: u16, args: &[ObScriptValue], _ctx: &Context) -> Action {
    match args.first() {
        Some(&ObScriptValue::Num(value)) => answer(value),
        _ => Action::Declined,
    }
}

fn loaded_mod_count_command(world: &World, _fallout: bool, cmd: u16, _args: &[ObScriptValue], _ctx: &Context) -> Action {
    load_order_answer(world, cmd, "").map_or(Action::Declined, answer)
}

/// The commands this file runs (#6139).
pub(crate) const EXTRAS_COMMANDS: &[Command] = &[
    Command { id: 0x125e, games: Games::Fallout, needs_caller: false, handler: challenge },
    Command { id: 0x126c, games: Games::Fallout, needs_caller: false, handler: challenge },
    Command { id: 0x1266, games: Games::Fallout, needs_caller: false, handler: cmd_1266 },
    Command { id: 0x125c, games: Games::Fallout, needs_caller: false, handler: get_casino_winnings_level },
    Command { id: 0x1254, games: Games::Fallout, needs_caller: false, handler: cmd_1254 },
    Command { id: 0x1256, games: Games::Fallout, needs_caller: false, handler: cmd_1254 },
    Command { id: 0x1252, games: Games::Fallout, needs_caller: false, handler: cmd_1254 },
    Command { id: 0x10aa, games: Games::Both, needs_caller: false, handler: get_day_of_week },
    Command { id: 0x124e, games: Games::Fallout, needs_caller: false, handler: get_owner_last_target },
    Command { id: 0x119c, games: Games::Fallout, needs_caller: false, handler: cmd_119c },
    Command { id: 0x11ff, games: Games::Fallout, needs_caller: false, handler: cmd_11ff },
    // `Oblivion.exe`'s command table: `StreamMusic` is 0x104e (the table reads `PlayMusic` as 0x11ff on Fallout3.exe).
    Command { id: 0x104e, games: Games::Oblivion, needs_caller: false, handler: stream_music },
    // OBSE opcodes, xOBSE's `CommandTable.cpp` registration order from 0x1400 (the order that gives the
    // five OBSE opcodes `obscript::push_known_call` decodes): GetCellMusicType 0x1617,
    // SetCellMusicType 0x19e5 (MUS-SCR-004).
    Command { id: 0x1617, games: Games::Oblivion, needs_caller: false, handler: get_cell_music_type },
    Command { id: 0x19e5, games: Games::Oblivion, needs_caller: false, handler: set_cell_music_type },
    // The load-order queries (#7621): xNVSE's, then xOBSE's. `GetNthModName` returns text, which this VM's
    // values cannot hold, so it has no row.
    Command { id: 0x14ae, games: Games::Fallout, needs_caller: false, handler: mod_query_command },
    Command { id: 0x14af, games: Games::Fallout, needs_caller: false, handler: mod_query_command },
    Command { id: 0x14b0, games: Games::Fallout, needs_caller: false, handler: loaded_mod_count_command },
    Command { id: 0x1651, games: Games::Oblivion, needs_caller: false, handler: mod_query_command },
    Command { id: 0x165e, games: Games::Oblivion, needs_caller: false, handler: mod_query_command },
    Command { id: 0x1269, games: Games::Fallout, needs_caller: false, handler: swap_texture },
    Command { id: 0x114d, games: Games::Oblivion, needs_caller: false, handler: cmd_114d },
    Command { id: 0x1211, games: Games::Fallout, needs_caller: false, handler: cmd_1211 },
    Command { id: 0x1263, games: Games::Fallout, needs_caller: false, handler: cmd_1263 },
    Command { id: 0x122f, games: Games::Fallout, needs_caller: false, handler: disable_all_mines },
    Command { id: 0x110c, games: Games::Both, needs_caller: false, handler: trap_update_command },
];


fn trap_update(world: &World, args: &[ObScriptValue], ctx: &Context) -> Action {
    let [damage, push, _death_push, min_speed, continuous, levelled] = [0, 1, 2, 3, 4, 5].map(|i| num(args, i));
    let Some((trap_form, trap)) = caller(world, ctx) else { return Action::Declined };
    let Some(contacts) = super::engine_queries(world).trap_contacts else { return Action::Declined };
    let now = contacts(world, trap);
    let before = world.try_resource::<super::ObTrapContacts>().and_then(|seen| seen.0.get(&trap_form).cloned()).unwrap_or_default();
    let mut touching = std::collections::BTreeSet::new();
    for contact in &now {
        touching.insert(contact.actor);
        // "Minimum velocity a trap must be moving at relative to the actor to do damage."
        if contact.relative_speed < min_speed {
            continue;
        }
        if continuous == 0.0 && before.contains(&contact.actor) {
            continue;
        }
        let level = world.get::<byroredux_core::character::CharacterLevel>(contact.actor).map_or(0.0, |level| f32::from(level.level));
        let total = damage + levelled * level;
        if total > 0.0
            && let Some(mut pending) = world.try_resource_mut::<crate::PendingTrapHits>() {
                pending.0.push(crate::TrapHit { target: contact.actor, trap, damage: total, sneak_attack: false, arrow: false, physical: None, ignores_resistance: false });
            }
        if push > 0.0
            && let Some(mut requests) = world.query_mut::<super::PushActorRequest>() {
                requests.insert(contact.actor, super::PushActorRequest { from: trap, force: push });
            }
    }
    if let Some(mut seen) = world.try_resource_mut::<super::ObTrapContacts>() {
        seen.0.insert(trap_form, touching);
    }
    Action::Done { value: None, effect: String::new() }
}

/// Create a reference of `base` at the reference `at`.
fn place_at_reference(world: &World, base: u32, at: u32) -> Option<u32> {
    let mut created = world.try_resource_mut::<crate::CreatedReferences>()?;
    let form = created.scripted_ids().next()?;
    created.create_scripted(form, base, at, false);
    Some(form)
}

/// The references of placed mines in the player's cell.
fn mines_in_player_cell(world: &World) -> Vec<u32> {
    use byroredux_core::ecs::components::CellRoot;
    let Some(player) = crate::papyrus_demo::PapyrusPlayerEntity::get(world) else { return Vec::new() };
    let Some(cell) = world.get::<CellRoot>(player).map(|root| root.0) else { return Vec::new() };
    // #7469 — the entities first, with every guard dropped before a FormID is resolved: relocation's `live_body`
    // reads `CellRoot` while it holds `FormIdComponent` and `FormIdPool`, so `CellRoot` is never held across them.
    let mines: Vec<_> = {
        let Some(types) = world.try_resource::<crate::obscript_state::WeaponAnimTypes>() else { return Vec::new() };
        let Some(candidates) = world.query::<crate::scene::SceneAliasCandidate>() else { return Vec::new() };
        let Some(roots) = world.query::<CellRoot>() else { return Vec::new() };
        candidates
            .iter()
            // The stored `DNAM` animation types 11 and 12, which GECK *GetWeaponAnimType* calls 10 OneHandMine
            // and 11 OneHandLunchboxMine.
            .filter(|(entity, candidate)| {
                roots.get(*entity).is_some_and(|root| root.0 == cell) && types.get(candidate.base_form_id).is_some_and(|kind| kind == 11 || kind == 12)
            })
            .map(|(entity, _)| entity)
            .collect()
    };
    mines.into_iter().filter_map(|entity| crate::obscript_state::reference_form(world, entity)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::ecs::components::{CellRoot, FormIdComponent};
    use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
    use byroredux_plugin::esm::records::{EsmIndex, ItemKind, ItemRecord};

    const MINE_BASE: u32 = 0x0000_4A01;
    const HERE: u32 = 0x0000_4A02;
    const ELSEWHERE: u32 = 0x0000_4A03;

    /// #7469 — the player cell's mines, and the lock order they are read in: `FormIdComponent` and `FormIdPool`
    /// come before `CellRoot` (relocation's `live_body`). The held-pair block records that direction, so the
    /// lock-order detector fails the gather if it resolves a FormID under its `CellRoot` guard.
    #[test]
    fn the_player_cells_mines_are_resolved_with_no_cell_root_guard_held() {
        let mut kind = ItemKind::weapon_stub(1, 0);
        if let ItemKind::Weapon { anim_type, .. } = &mut kind {
            *anim_type = 11;
        }
        let mut index = EsmIndex { game: byroredux_plugin::esm::reader::GameKind::Fallout3NV, ..EsmIndex::default() };
        index.items.insert(MINE_BASE, ItemRecord { form_id: MINE_BASE, common: Default::default(), kind });

        let mut world = World::new();
        world.insert_resource(crate::obscript_state::WeaponAnimTypes::from_index(&index));
        let (cell, other_cell) = (world.spawn(), world.spawn());
        let player = world.spawn();
        world.insert(player, CellRoot(cell));
        world.insert_resource(crate::papyrus_demo::PapyrusPlayerEntity(player));
        let mut pool = FormIdPool::default();
        let mut mines = Vec::new();
        for (reference, root) in [(HERE, cell), (ELSEWHERE, other_cell)] {
            let id = pool.intern(FormIdPair { plugin: PluginId::from_filename("FalloutNV.esm"), local: LocalFormId(reference) });
            let mine = world.spawn();
            world.insert(mine, FormIdComponent(id));
            world.insert(mine, CellRoot(root));
            world.insert(
                mine,
                crate::scene::SceneAliasCandidate { reference_form_id: reference, base_form_id: MINE_BASE, ..Default::default() },
            );
            mines.push(mine);
        }
        world.insert_resource(pool);
        {
            let _ids = world.query::<FormIdComponent>().unwrap();
            let _pool = world.resource::<FormIdPool>();
            assert!(world.has::<CellRoot>(mines[0]));
        }

        assert_eq!(mines_in_player_cell(&world), vec![HERE]);
    }
}
