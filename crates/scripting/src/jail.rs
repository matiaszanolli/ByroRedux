//! Paying the fine and going to jail (Oblivion): `PayFineThief`, `PayFine`,
//! `GoToJail` and the sentence they start.
//!
//! The CS wiki's definitions:
//!
//! * *PayFineThief*: "takes the amount of gold out your inventory equal to your
//!   crime gold, and wipes your crime gold clean."
//! * *PayFine*: that, plus "takes all stolen items out of your inventory and
//!   sends you to the exit of the nearest jail."
//! * *GoToJail*: "wipes your crime gold, takes all stolen items out of your
//!   inventory and sends you to the nearest jail ... After the player was moved
//!   to the cell, the game waits for the player to rest and then teleports him
//!   to the prison's exit." The sentence is "player bounty / iCrimeDaysInPrisonMod"
//!   days ([`CrimeModel::sentence_days`]).
//!
//! A jail is "a linked pair of `PrisonMarker` doors, one in the prison cell
//! (interior) and one at the exit (exterior)", read from the load order into
//! [`JailTable`]; nothing here names a city. "Nearest" is the jail whose exit
//! lies in the player's worldspace, then the closest of those; a player who is
//! indoors, or in a worldspace without a jail, gets none and the command is
//! declined whole (no half-paid fine).
//!
//! Resting in the cell's bed ends the sentence: the app's bed interaction
//! (`crime::jail_bed_system`) calls [`serve_sentence`]; the `jail.serve`
//! console command is the same call without the walk.
//!
//! The confiscated goods go to the jail's `StolenGoods` chest ("the stolen items
//! are put into the Stolengoods chest that needs to be placed in the same
//! interior cell as the Prisonmarker"), where the player can fetch them back.
//! On this path and on Skyrim's, the chest (resident or not) takes them through
//! [`EvidenceChestDeposit`] within the confiscation, with the [`ItemInstance`]
//! state they had on the player (#7561), and a copy leaves the inventory only
//! once the chest has it, so the goods are never in neither place (#6573,
//! #7589). A jail with no usable chest (none placed, or one whose container
//! authors its own contents: a deposit never replaces them) and a chest that
//! cannot be reached leave the goods with the player, still on record as
//! stolen; the fine and the sentence apply as usual. That is an engine choice:
//! the CS wiki does not say what the original does without the chest.
//!
//! **Skyrim** (`Faction.SendPlayerToJail`): the CK's *Creating a Custom Crime Faction* has a guard's
//! dialogue call `akSpeaker.GetCrimeFaction().SendPlayerToJail()`. The jail is the one whose exit is the
//! faction's `JAIL` "Exterior Jail Marker"; the sentence is the faction's crime gold over
//! `iCrimeDaysInPrisonMod`; `abRemoveInventory` moves everything the player holds into the faction's `PLCN`
//! "Player Inventory Container" (nothing is taken when the faction has none: the goods would vanish);
//! `abRealJail = false` is the "fake" jail a script stages itself, so nobody is moved. The Story Manager's
//! `ARRT` (Arrest Event) is raised with the speaking guard in `R1`, the player in `R2` and the location in
//! `L1`; the crime type (`aiCrime`) is not known to the call and rides as none (`-1`, the CK's value).
//! Leaving the cell for the open air while the sentence runs, without serving it, is an escape
//! ([`detect_escape`]): the sentence ends and `ESJA` is raised. The escape bounty (`CRVA`'s escape gold) is
//! not charged: the sentence does not remember its faction.
//!
//! Not modelled: the skill loss for time served (UESP gives no rule for which
//! skill).

use std::sync::Arc;

use byroredux_core::character::CrimeModel;
use byroredux_core::ecs::components::GlobalTransform;
use byroredux_core::ecs::resources::ItemInstance;
use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::world::World;
use byroredux_plugin::esm::records::EsmIndex;
use byroredux_plugin::esm::cell::CellRef;

use crate::cell_kind::{cell_kind_of, CellKind};
use crate::fragment::{copies_to_remove, remove_items, PlayerMoveRequest};
use crate::guards::{bounty_of, can_pay_bounty, CURRENCY_FORM};
use crate::obscript_ledger::{JailSentence, ObScriptLedger};
use crate::obscript_more::PendingSleep;

/// The editor id of the door base a jail is built from (CS wiki *Jail*: "a
/// predefined door with this name"). It is the modding contract: a mod that
/// places a linked pair of these makes a jail.
pub const JAIL_MARKER_EDITOR_ID: &str = "PrisonMarker";

/// The editor id of the container a jail keeps confiscated goods in (CS wiki
/// *Jail*: "a Stolengoods container, placed in the jail interior cell").
pub const JAIL_EVIDENCE_EDITOR_ID: &str = "StolenGoods";

/// Put `count` of `item` into the placed reference `chest`, loaded or not (`chest`, `item`, `count`, and the
/// state those copies had); `false`
/// when the chest can be neither found nor parked. The engine installs the real one
/// (`cell_loader::reference_state::deposit_into_reference`: parking needs the load order's FormID resolver
/// and the persistent reference store, which this crate does not link); without one nothing is deposited and
/// no jail takes anything. `NOT_SAVED_BY_DESIGN`.
#[derive(Clone, Copy)]
pub struct EvidenceChestDeposit(pub fn(&World, u32, u32, u32, Option<&ItemInstance>) -> bool);

impl Resource for EvidenceChestDeposit {}

/// One jail: the marker inside the cell and the one at the exit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Jail {
    /// The interior `PrisonMarker` reference — where `GoToJail` puts the player.
    pub cell_marker: u32,
    /// The exterior `PrisonMarker` reference — where the player is released.
    pub exit_marker: u32,
    /// The worldspace the exit stands in.
    pub exit_worldspace: u32,
    /// The exit's placement, in Bethesda (Z-up) units.
    pub exit_position: [f32; 3],
    /// The `StolenGoods` chest in the jail's cell, when it authors no contents of its own.
    pub evidence_chest: Option<u32>,
}

/// Every jail the load order defines. Rebuilt from the records each boot.
#[derive(Debug, Default, Clone)]
pub struct JailTable(Arc<Vec<Jail>>);

impl Resource for JailTable {}

impl JailTable {
    /// A table of `jails`, for tests that stand in for a load order.
    #[cfg(test)]
    pub(crate) fn for_test(jails: Vec<Jail>) -> Self {
        Self(Arc::new(jails))
    }

    pub fn jails(&self) -> &[Jail] {
        &self.0
    }
}

/// Install the load order's jails: each interior `PrisonMarker` whose teleport
/// names an exterior `PrisonMarker` placed in a worldspace.
pub fn install_jail_table(world: &mut World, index: &EsmIndex) {
    let markers: Vec<u32> = index
        .cells
        .statics
        .iter()
        .filter(|(_, object)| object.editor_id.eq_ignore_ascii_case(JAIL_MARKER_EDITOR_ID))
        .map(|(&form, _)| form)
        .collect();
    let mut jails = Vec::new();
    if !markers.is_empty() {
        // The evidence chests whose container authors no contents (a deposit must not replace them).
        let empty_chests: Vec<u32> = index
            .containers
            .iter()
            .filter(|(_, container)| container.editor_id.eq_ignore_ascii_case(JAIL_EVIDENCE_EDITOR_ID) && container.contents.is_empty())
            .map(|(&form, _)| form)
            .collect();
        // Each interior's evidence chest, the lowest FormID winning. A chest is an ordinary container, which its
        // cell lets go of, so the chests come from the placement facts.
        let mut chests: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
        for &(reference, base) in &index.placement_facts().empty_containers {
            if empty_chests.contains(&base)
                && let Some(CellRef::Interior { editor_id }) = index.cells.cell_for_refr_form_id(reference)
            {
                let chest = chests.entry(editor_id.to_owned()).or_insert(reference);
                *chest = (*chest).min(reference);
            }
        }
        // Interior markers with a teleport: (cell, marker, destination). Every cell keeps its load doors.
        let mut cell_markers: Vec<(String, u32, u32)> = index
            .cells
            .held_references()
            .filter(|(_, placed)| markers.contains(&placed.base_form_id))
            .filter_map(|(cell_ref, placed)| {
                let CellRef::Interior { editor_id } = cell_ref else { return None };
                Some((editor_id.to_owned(), placed.form_id, placed.teleport?.destination))
            })
            .collect();
        cell_markers.sort_unstable_by_key(|(_, marker, _)| *marker);
        cell_markers.dedup_by_key(|(_, marker, _)| *marker);
        for (cell, cell_marker, exit_marker) in cell_markers {
            // The far side counts only when it is a marker standing in a worldspace.
            let exit = index.cells.locate_refr(exit_marker).and_then(|(cell_ref, placed)| {
                let CellRef::Exterior { worldspace, .. } = cell_ref else { return None };
                let worldspace = index.cells.worldspaces.get(&worldspace.to_ascii_lowercase())?;
                markers.contains(&placed.base_form_id).then_some((worldspace.form_id, placed.position))
            });
            if let Some((exit_worldspace, exit_position)) = exit {
                jails.push(Jail {
                    cell_marker,
                    exit_marker,
                    exit_worldspace,
                    exit_position,
                    evidence_chest: chests.get(&cell).copied(),
                });
            }
        }
        jails.sort_by_key(|jail| jail.cell_marker);
    }
    world.insert_resource(JailTable(Arc::new(jails)));
}

/// The jail nearest the player: those whose exit is in the player's worldspace,
/// then the closest exit. `None` for a player indoors or in a worldspace without one.
pub fn nearest_jail(world: &World, player: EntityId) -> Option<Jail> {
    let CellKind::Exterior { worldspace } = cell_kind_of(world, player)? else {
        return None;
    };
    let here = byroredux_core::math::coord::yup_to_zup_pos(world.get::<GlobalTransform>(player)?.translation.to_array());
    let squared = |jail: &Jail| {
        jail.exit_position.iter().zip(here).map(|(a, b)| (a - b) * (a - b)).sum::<f32>()
    };
    world
        .try_resource::<JailTable>()?
        .jails()
        .iter()
        .filter(|jail| jail.exit_worldspace == worldspace)
        .min_by(|a, b| squared(a).total_cmp(&squared(b)))
        .copied()
}

fn player_of(world: &World) -> Option<EntityId> {
    crate::papyrus_demo::PapyrusPlayerEntity::get(world)
}

/// Move up to `count` of `item` from the player into the chest `chest`, each copy with the state it has, and
/// answer how many moved. A copy leaves the inventory only once the chest has taken it (#6573, #7589): with no
/// installed seam, or a chest the load order cannot reach, the player keeps it.
fn move_to_chest(world: &World, player: EntityId, chest: u32, item: u32, count: u32) -> u32 {
    let Some(deposit) = world.try_resource::<EvidenceChestDeposit>().map(|seam| seam.0) else {
        log::warn!("jail: no evidence-chest deposit is installed; {item:08X} stays with the player");
        return 0;
    };
    let mut moved = 0;
    for (copies, state) in copies_to_remove(world, player, item, count) {
        if !deposit(world, chest, item, copies, state.as_ref()) {
            log::warn!("jail: chest {chest:08X} cannot be reached; {item:08X} stays with the player");
            break;
        }
        moved += copies;
    }
    // `remove_items` takes the same copies in the same order, so what leaves is what the chest took.
    remove_items(world, player, item, moved, None);
    moved
}

/// Move the stolen goods the player still holds into the jail's chest. What no chest takes stays with the
/// player and stays on record as stolen.
fn confiscate_stolen_goods(world: &World, player: EntityId, chest: Option<u32>) {
    let stolen = world.try_resource::<ObScriptLedger>().map(|ledger| ledger.stolen_goods()).unwrap_or_default();
    if chest.is_none() && !stolen.is_empty() {
        log::warn!("jail: no usable evidence chest; the stolen goods stay with the player");
    }
    for (item, recorded) in stolen {
        let held: u32 = world
            .get::<byroredux_core::ecs::components::Inventory>(player)
            .map_or(0, |inventory| inventory.count_of(item));
        let due = held.min(recorded);
        let moved = chest.map_or(0, |chest| move_to_chest(world, player, chest, item, due));
        // What stays on record is what is still held and was not taken; whatever was recorded but is no longer
        // held (sold, used, dropped) leaves the stolen goods.
        if let Some(mut ledger) = world.try_resource_mut::<ObScriptLedger>() {
            ledger.set_stolen(item, due - moved);
        }
    }
}

/// `PayFineThief`: gold equal to the bounty leaves the inventory and the bounty is
/// wiped. Declined (`false`) with nothing changed when there is no crime model or
/// the player cannot pay.
pub fn pay_fine_thief(world: &World) -> bool {
    let Some(player) = player_of(world) else { return false };
    if world.try_resource::<CrimeModel>().is_none() || !can_pay_bounty(world, player) {
        return false;
    }
    take_payment(world, player);
    true
}

fn take_payment(world: &World, player: EntityId) {
    let bounty = bounty_of(world, player);
    if bounty > 0 {
        remove_items(world, player, CURRENCY_FORM, bounty as u32, None);
    }
    if let Some(mut ledger) = world.try_resource_mut::<ObScriptLedger>() {
        ledger.crime_gold = 0;
    }
    crate::crime_knowledge::forgive_player(world);
}

/// `PayFine`: `PayFineThief`, then the stolen goods are confiscated and the player
/// is sent to the exit of the nearest jail. Declined whole when any part cannot be
/// done.
pub fn pay_fine(world: &World) -> bool {
    let Some(player) = player_of(world) else { return false };
    if world.try_resource::<CrimeModel>().is_none() || !can_pay_bounty(world, player) {
        return false;
    }
    let Some(jail) = nearest_jail(world, player) else { return false };
    take_payment(world, player);
    confiscate_stolen_goods(world, player, jail.evidence_chest);
    request_move(world, jail.exit_marker)
}

/// `GoToJail`: the bounty is wiped (no gold is taken), the stolen goods are
/// confiscated, and the player is sent to the nearest jail's cell to serve
/// `bounty / iCrimeDaysInPrisonMod` days. Declined whole when there is no jail
/// to go to or the player is already serving.
pub fn go_to_jail(world: &World) -> bool {
    let Some(player) = player_of(world) else { return false };
    let Some(model) = world.try_resource::<CrimeModel>().map(|model| *model) else { return false };
    if world.try_resource::<ObScriptLedger>().is_none_or(|ledger| ledger.jail.is_some()) {
        return false;
    }
    let Some(jail) = nearest_jail(world, player) else { return false };
    let sentence_gold = bounty_of(world, player).max(0);
    let days = model.sentence_days(bounty_of(world, player));
    confiscate_stolen_goods(world, player, jail.evidence_chest);
    if let Some(mut ledger) = world.try_resource_mut::<ObScriptLedger>() {
        ledger.crime_gold = 0;
        ledger.jail = Some(JailSentence { exit_marker: jail.exit_marker, days });
    }
    crate::crime_knowledge::forgive_player(world);
    let sent = request_move(world, jail.cell_marker);
    if sent {
        // M43 — the Story Manager's `JAIL` (Jail Event): `OnStoryJail(akGuard, akCrimeGroup,
        // akLocation, aiCrimeGold)`. This path has no guard reference or crime group; `L1` is the
        // location the player was sent from and the gold rides `V1`.
        let location = world.try_resource::<crate::location::PlayerLocation>().and_then(|here| here.0);
        crate::story_manager::raise_story_event(
            world,
            player,
            crate::story_manager::StoryEvent {
                mnemonic: *b"JAIL",
                reference_1: player,
                reference_2: None,
                location_1: location,
                location_2: None,
                scripted: Some(crate::story_manager::ScriptedStoryEvent {
                    keyword: 0,
                    values: [sentence_gold, 0],
                    has_reference_1: false,
                }),
            },
        );
    }
    sent
}

/// Whether the player is serving a sentence (CS *IsPlayerInJail*).
pub fn player_in_jail(world: &World) -> bool {
    world.try_resource::<ObScriptLedger>().is_some_and(|ledger| ledger.jail.is_some())
}

/// The player has rested out their sentence: the clock runs the sentence's days,
/// the player is sent to the exit, and the sentence ends. `false` when none is
/// being served. The trigger is the player resting in the cell bed
/// (`crime::jail_bed_system`); the `jail.serve` console command calls it too.
pub fn serve_sentence(world: &World) -> bool {
    let Some(sentence) = world.try_resource::<ObScriptLedger>().and_then(|ledger| ledger.jail) else {
        return false;
    };
    if let Some(mut sleep) = world.try_resource_mut::<PendingSleep>() {
        sleep.0 += sentence.days * 24.0;
    }
    if let Some(mut ledger) = world.try_resource_mut::<ObScriptLedger>() {
        ledger.jail = None;
    }
    request_move(world, sentence.exit_marker)
}

/// `Faction.SendPlayerToJail(abRemoveInventory, abRealJail)` on crime faction `faction`, called by `guard`
/// (the speaker of the dialogue line that ran it). Raises `ARRT`; a real jail then starts the sentence and
/// moves the player, and a fake one stops there. Returns whether the player was sent to a cell.
pub fn send_player_to_jail(world: &World, faction: u32, guard: Option<EntityId>, remove_inventory: bool, real_jail: bool) -> bool {
    let Some(player) = player_of(world) else { return false };
    let location = world.try_resource::<crate::location::PlayerLocation>().and_then(|here| here.0);
    let raise = |mnemonic: [u8; 4], reference_1: EntityId, reference_2: Option<EntityId>, values: [i32; 2]| {
        crate::story_manager::raise_story_event(
            world,
            player,
            crate::story_manager::StoryEvent {
                mnemonic,
                reference_1,
                reference_2,
                location_1: location,
                location_2: None,
                scripted: Some(crate::story_manager::ScriptedStoryEvent { keyword: 0, values, has_reference_1: false }),
            },
        );
    };
    log::info!("SendPlayerToJail: faction {faction:08X}, real={real_jail}; raising ARRT");
    // `OnStoryArrest(akArrestingGuard, akCriminal, akLocation, aiCrime)`.
    raise(*b"ARRT", guard.unwrap_or(player), Some(player), [-1, 0]);
    if !real_jail || world.try_resource::<ObScriptLedger>().is_none_or(|ledger| ledger.jail.is_some()) {
        return false;
    }
    let Some(crime) = world.try_resource::<crate::crime_faction::CrimeFactionData>().and_then(|data| data.get(faction).cloned()) else {
        return false;
    };
    let Some(jail) = world
        .try_resource::<JailTable>()
        .and_then(|table| table.jails().iter().find(|jail| jail.exit_marker == crime.exterior_jail_marker).copied())
    else {
        return false;
    };
    // No CHARAL crime model for this game means no sentence, never Skyrim's (`character/mod.rs`:
    // `None` is "no CHARAL here", not "use the default"); declined before anything is taken, as the siblings do.
    let Some(model) = world.try_resource::<CrimeModel>().map(|model| *model) else { return false };
    let (nonviolent, violent) = world.try_resource::<crate::FactionCrimeGold>().map_or((0, 0), |gold| gold.of(faction));
    let sentence_gold = nonviolent.saturating_add(violent).max(0);
    if let Some(mut gold) = world.try_resource_mut::<crate::FactionCrimeGold>() {
        for violent in [false, true] {
            gold.apply(crate::CrimeGoldChange::Set { faction, violent, amount: 0 });
        }
    }
    if remove_inventory && crime.player_inventory_container != 0 {
        deposit_inventory(world, player, crime.player_inventory_container);
    }
    if let Some(mut ledger) = world.try_resource_mut::<ObScriptLedger>() {
        ledger.jail = Some(JailSentence { exit_marker: jail.exit_marker, days: model.sentence_days(sentence_gold) });
    }
    crate::crime_knowledge::forgive_player(world);
    let sent = request_move(world, jail.cell_marker);
    if sent {
        // `OnStoryJail(akGuard, akCrimeGroup, akLocation, aiCrimeGold)`.
        raise(*b"JAIL", guard.unwrap_or(player), None, [sentence_gold, 0]);
    }
    sent
}

/// Everything the player holds, into the chest `chest`, item by item ([`move_to_chest`]). There is no record
/// on this path, so what the chest cannot take must stay with the player (#6573). A chest that authors contents
/// of its own is refused whole: a parked deposit replaces them.
fn deposit_inventory(world: &World, player: EntityId, chest: u32) {
    if world.try_resource::<crate::crime_faction::CrimeFactionData>().is_some_and(|data| data.chest_is_stocked(chest)) {
        log::warn!("SendPlayerToJail: chest {chest:08X} authors contents of its own; the inventory stays with the player");
        return;
    }
    let mut seen = std::collections::HashSet::new();
    let held: Vec<(u32, u32)> = world
        .get::<byroredux_core::ecs::components::Inventory>(player)
        .map(|inventory| {
            inventory
                .items
                .iter()
                .filter(|stack| stack.count > 0 && seen.insert(stack.base_form_id))
                .map(|stack| (stack.base_form_id, inventory.count_of(stack.base_form_id)))
                .collect()
        })
        .unwrap_or_default();
    for (item, count) in held {
        move_to_chest(world, player, chest, item, count);
    }
}

/// Watches a served-or-not sentence for an escape. `NOT_SAVED_BY_DESIGN`: set once the player has been
/// seen inside the cell, so the frames before the move to it land are not an escape.
#[derive(Debug, Default)]
pub struct JailEscapeWatch(pub bool);

impl Resource for JailEscapeWatch {}

/// A player serving a sentence who steps out into the open air without serving it has escaped: the
/// sentence ends and the Story Manager's `ESJA` (Escape Jail) is raised (`OnStoryEscapeJail(akLocation,
/// akCrimeGroup)`: `L1` the location; the crime group is not an event slot). True on the frame it happens.
pub fn detect_escape(world: &World) -> bool {
    let Some(player) = player_of(world) else { return false };
    if !player_in_jail(world) {
        if let Some(mut watch) = world.try_resource_mut::<JailEscapeWatch>() {
            watch.0 = false;
        }
        return false;
    }
    match cell_kind_of(world, player) {
        Some(CellKind::Interior) => {
            if let Some(mut watch) = world.try_resource_mut::<JailEscapeWatch>() {
                watch.0 = true;
            }
            false
        }
        Some(CellKind::Exterior { .. }) if world.try_resource::<JailEscapeWatch>().is_some_and(|watch| watch.0) => {
            if let Some(mut ledger) = world.try_resource_mut::<ObScriptLedger>() {
                ledger.jail = None;
            }
            if let Some(mut watch) = world.try_resource_mut::<JailEscapeWatch>() {
                watch.0 = false;
            }
            let location = world.try_resource::<crate::location::PlayerLocation>().and_then(|here| here.0);
            crate::story_manager::raise_story_event(
                world,
                player,
                crate::story_manager::StoryEvent {
                    mnemonic: *b"ESJA",
                    reference_1: player,
                    reference_2: None,
                    location_1: location,
                    location_2: None,
                    scripted: None,
                },
            );
            log::info!("jail escape detected; raising ESJA");
            true
        }
        _ => false,
    }
}

fn request_move(world: &World, reference: u32) -> bool {
    match world.try_resource_mut::<PlayerMoveRequest>() {
        Some(mut request) => {
            request.0 = Some(reference);
            true
        }
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::ecs::components::{CellFormId, CellRoot, Inventory, ItemStack};
    use byroredux_core::ecs::resources::ItemInstancePool;

    const BRAVIL: u32 = 0xB0;
    const ANVIL: u32 = 0xA0;
    const ARROW: u32 = 0x5678;

    /// One deposit the stand-in chest took.
    #[derive(Debug, PartialEq)]
    struct Taken {
        chest: u32,
        item: u32,
        count: u32,
        state: Option<ItemInstance>,
    }

    /// What the stand-in chest has taken, and how many more deposits it will take: 0 is an unreachable chest.
    struct Landed {
        deposits: Vec<Taken>,
        room: usize,
    }
    impl Default for Landed {
        fn default() -> Self {
            Self { deposits: Vec::new(), room: usize::MAX }
        }
    }
    impl Resource for Landed {}

    /// The test seam: lands the goods in `Landed` while it has room.
    fn land(world: &World, chest: u32, item: u32, count: u32, state: Option<&ItemInstance>) -> bool {
        let mut landed = world.resource_mut::<Landed>();
        if landed.room == 0 {
            return false;
        }
        landed.room -= 1;
        landed.deposits.push(Taken { chest, item, count, state: state.cloned() });
        true
    }

    fn jail(cell_marker: u32, exit_marker: u32, worldspace: u32, at: [f32; 3]) -> Jail {
        Jail { cell_marker, exit_marker, exit_worldspace: worldspace, exit_position: at, evidence_chest: Some(0xC0FFEE) }
    }

    /// A player in the exterior of `worldspace` at `at` (Z-up), holding `gold` and the arrows.
    fn world_with_player(worldspace: u32, at: [f32; 3], gold: u32) -> (World, EntityId) {
        let mut world = World::new();
        crate::register(&mut world);
        world.register::<GlobalTransform>();
        world.register::<Inventory>();
        world.register::<CellFormId>();
        world.register::<CellRoot>();
        world.register::<crate::cell_kind::ExteriorCell>();
        world.insert_resource(CrimeModel::OBLIVION);
        world.insert_resource(PendingSleep::default());
        world.insert_resource(Landed::default());
        world.insert_resource(EvidenceChestDeposit(land));
        world.insert_resource(PlayerMoveRequest::default());
        world.insert_resource(JailTable(Arc::new(vec![
            jail(1, 2, BRAVIL, [1000.0, 0.0, 0.0]),
            jail(3, 4, BRAVIL, [5000.0, 0.0, 0.0]),
            jail(5, 6, ANVIL, [10.0, 0.0, 0.0]),
        ])));
        let player = world.spawn();
        let yup = byroredux_core::math::coord::zup_to_yup_pos(at);
        world.insert(player, GlobalTransform::new(byroredux_core::math::Vec3::from_array(yup), Default::default(), 1.0));
        world.insert(player, Inventory { items: vec![ItemStack::new(CURRENCY_FORM, gold), ItemStack::new(ARROW, 10)] });
        world.insert_resource(crate::papyrus_demo::PapyrusPlayerEntity(player));
        world.insert_resource(crate::cell_kind::PlayerCellKind(Some(CellKind::Exterior { worldspace })));
        (world, player)
    }

    fn held(world: &World, player: EntityId, item: u32) -> u32 {
        world.get::<Inventory>(player).unwrap().count_of(item)
    }

    fn start(world: &mut World, bounty: i32, stolen: &[(u32, u32)]) {
        let mut ledger = ObScriptLedger::default();
        ledger.crime_gold = bounty;
        for &(item, count) in stolen {
            ledger.note_stolen(item, count);
        }
        world.insert_resource(ledger);
    }

    #[test]
    fn the_nearest_jail_is_the_closest_exit_in_the_players_worldspace() {
        let (world, player) = world_with_player(BRAVIL, [4500.0, 0.0, 0.0], 0);
        assert_eq!(nearest_jail(&world, player).map(|j| j.exit_marker), Some(4), "4500 is nearer 5000 than 1000");
        let (world, player) = world_with_player(ANVIL, [4500.0, 0.0, 0.0], 0);
        assert_eq!(nearest_jail(&world, player).map(|j| j.exit_marker), Some(6), "another worldspace's jail is the only one");
        let (world, player) = world_with_player(0xC0, [0.0; 3], 0);
        assert_eq!(nearest_jail(&world, player), None, "a worldspace with no jail");
        let (mut world, player) = world_with_player(BRAVIL, [0.0; 3], 0);
        world.insert_resource(crate::cell_kind::PlayerCellKind(Some(CellKind::Interior)));
        assert_eq!(nearest_jail(&world, player), None, "indoors");
    }

    #[test]
    fn pay_fine_thief_takes_the_gold_and_wipes_the_bounty_only() {
        let (mut world, player) = world_with_player(BRAVIL, [0.0; 3], 100);
        start(&mut world, 40, &[(ARROW, 4)]);
        assert!(pay_fine_thief(&world));
        assert_eq!(held(&world, player, CURRENCY_FORM), 60);
        assert_eq!(world.resource::<ObScriptLedger>().crime_gold, 0);
        assert_eq!(held(&world, player, ARROW), 10, "the stolen goods stay");
        assert_eq!(world.resource::<PlayerMoveRequest>().0, None, "and so does the player");
    }

    #[test]
    fn a_player_who_cannot_pay_changes_nothing() {
        let (mut world, player) = world_with_player(BRAVIL, [0.0; 3], 39);
        start(&mut world, 40, &[(ARROW, 4)]);
        assert!(!pay_fine_thief(&world) && !pay_fine(&world));
        assert_eq!(held(&world, player, CURRENCY_FORM), 39);
        assert_eq!(world.resource::<ObScriptLedger>().crime_gold, 40);
        assert_eq!(held(&world, player, ARROW), 10);
    }

    #[test]
    fn pay_fine_pays_confiscates_what_is_still_held_and_leaves_by_the_exit() {
        let (mut world, player) = world_with_player(BRAVIL, [900.0, 0.0, 0.0], 100);
        // Six arrows recorded as stolen, but only 10 held of which the player may keep 4: the
        // confiscation takes the six; a second item that is long gone leaves the record.
        start(&mut world, 40, &[(ARROW, 6), (0x9999, 3)]);
        assert!(pay_fine(&world));
        assert_eq!(held(&world, player, CURRENCY_FORM), 60);
        assert_eq!(held(&world, player, ARROW), 4);
        let ledger = world.resource::<ObScriptLedger>();
        assert_eq!(ledger.crime_gold, 0);
        assert!(ledger.stolen_goods().is_empty());
        assert_eq!(world.resource::<PlayerMoveRequest>().0, Some(2), "the exit of the nearest jail");
        assert_eq!(ledger.jail, None);
        assert_eq!(
            world.resource::<Landed>().deposits,
            vec![Taken { chest: 0xC0FFEE, item: ARROW, count: 6, state: None }],
            "the six arrows are in the jail's chest when the command returns"
        );
    }

    /// #7561 — confiscated goods reach the chest with the state they had. Plain copies are taken first.
    #[test]
    fn confiscated_goods_reach_the_chest_with_their_state() {
        let (mut world, player) = world_with_player(BRAVIL, [900.0, 0.0, 0.0], 100);
        let worn = give_worn_arrows(&mut world, player, 2);
        start(&mut world, 40, &[(ARROW, 11)]);
        assert!(pay_fine(&world));
        let arrows = |count, state| Taken { chest: 0xC0FFEE, item: ARROW, count, state };
        assert_eq!(world.resource::<Landed>().deposits, vec![arrows(10, None), arrows(1, Some(worn))]);
        assert_eq!(held(&world, player, ARROW), 1, "one conditioned arrow was not stolen");
    }

    /// #7589 — a jail with no chest, a chest that cannot be reached and a host with no deposit seam take nothing:
    /// the player keeps the goods, still on record as stolen, while the fine and the sentence go through.
    #[test]
    fn goods_no_chest_takes_stay_with_the_player_and_stay_stolen() {
        type Setup = fn(&mut World);
        let cases: [(&str, Setup); 3] = [
            ("no chest", |world| {
                world.insert_resource(JailTable(Arc::new(vec![Jail { evidence_chest: None, ..jail(1, 2, BRAVIL, [0.0; 3]) }])));
            }),
            ("unreachable chest", |world| world.resource_mut::<Landed>().room = 0),
            ("no deposit seam", |world| {
                world.remove_resource::<EvidenceChestDeposit>();
            }),
        ];
        for (case, setup) in cases {
            for command in [pay_fine as fn(&World) -> bool, go_to_jail] {
                let (mut world, player) = world_with_player(BRAVIL, [0.0; 3], 100);
                setup(&mut world);
                start(&mut world, 40, &[(ARROW, 6), (0x9999, 3)]);
                assert!(command(&world), "{case}: the command still runs");
                assert_eq!(held(&world, player, ARROW), 10, "{case}");
                assert!(world.resource::<Landed>().deposits.is_empty(), "{case}");
                let ledger = world.resource::<ObScriptLedger>();
                assert_eq!(ledger.stolen_goods(), vec![(ARROW, 6)], "{case}: what is no longer held leaves the record");
                assert_eq!(ledger.crime_gold, 0, "{case}");
            }
        }
    }

    /// #7589 — when a chest takes only some of an item's rows, exactly those copies leave the inventory, and a
    /// later confiscation takes the rest.
    #[test]
    fn only_the_copies_the_chest_took_leave_and_a_later_arrest_takes_the_rest() {
        let (mut world, player) = world_with_player(BRAVIL, [0.0; 3], 100);
        let worn = give_worn_arrows(&mut world, player, 2);
        start(&mut world, 40, &[(ARROW, 12)]);
        world.resource_mut::<Landed>().room = 1;
        assert!(pay_fine(&world));
        assert_eq!(held(&world, player, ARROW), 2, "the plain ten left; the worn two stay");
        let row = world.get::<Inventory>(player).unwrap().items[0];
        assert_eq!(row.instance.and_then(|id| world.resource::<ItemInstancePool>().get(id).cloned()), Some(worn.clone()));
        assert_eq!(world.resource::<ObScriptLedger>().stolen_goods(), vec![(ARROW, 2)]);

        world.resource_mut::<Landed>().room = usize::MAX;
        world.resource_mut::<ObScriptLedger>().crime_gold = 40;
        assert!(pay_fine(&world));
        assert_eq!(held(&world, player, ARROW), 0);
        assert_eq!(world.resource::<Landed>().deposits.last(), Some(&Taken { chest: 0xC0FFEE, item: ARROW, count: 2, state: Some(worn) }));
        assert!(world.resource::<ObScriptLedger>().stolen_goods().is_empty());
        assert_eq!(world.resource::<ItemInstancePool>().live_count(), 0);
    }

    #[test]
    fn pay_fine_without_a_jail_to_go_to_is_declined_whole() {
        let (mut world, player) = world_with_player(0xC0, [0.0; 3], 100);
        start(&mut world, 40, &[(ARROW, 6)]);
        assert!(!pay_fine(&world));
        assert_eq!((held(&world, player, CURRENCY_FORM), held(&world, player, ARROW)), (100, 10));
        assert_eq!(world.resource::<ObScriptLedger>().crime_gold, 40, "nothing was half done");
    }

    #[test]
    fn go_to_jail_wipes_the_bounty_for_free_and_starts_a_sentence() {
        let (mut world, player) = world_with_player(BRAVIL, [900.0, 0.0, 0.0], 5);
        start(&mut world, 250, &[(ARROW, 6)]);
        assert!(go_to_jail(&world));
        assert_eq!(held(&world, player, CURRENCY_FORM), 5, "no gold is taken, even a player who could not pay");
        assert_eq!(held(&world, player, ARROW), 4);
        let sentence = world.resource::<ObScriptLedger>().jail.expect("serving");
        assert_eq!((sentence.exit_marker, sentence.days), (2, 2.5), "250 gold is 2.5 days");
        assert_eq!(world.resource::<ObScriptLedger>().crime_gold, 0);
        assert_eq!(world.resource::<PlayerMoveRequest>().0, Some(1), "to the cell, not the exit");
        assert!(player_in_jail(&world));
        assert!(!go_to_jail(&world), "already serving");
    }

    /// M43 — a sentence that starts raises `JAIL` once, with the gold in `V1`.
    #[test]
    fn going_to_jail_raises_the_jail_story_event() {
        let (mut world, _player) = world_with_player(BRAVIL, [900.0, 0.0, 0.0], 0);
        crate::story_manager::register(&mut world);
        start(&mut world, 250, &[]);
        assert!(go_to_jail(&world));
        let event = world
            .query::<crate::story_manager::StoryEvent>()
            .and_then(|events| events.iter().map(|(_, e)| *e).find(|e| e.mnemonic == *b"JAIL"))
            .expect("JAIL raised");
        assert_eq!(event.slots().values, [250, 0]);
    }

    #[test]
    fn serving_the_sentence_runs_the_clock_and_releases_at_the_exit() {
        let (mut world, _player) = world_with_player(BRAVIL, [900.0, 0.0, 0.0], 0);
        start(&mut world, 250, &[]);
        assert!(!serve_sentence(&world), "nothing to serve yet");
        assert!(go_to_jail(&world));
        world.resource_mut::<PlayerMoveRequest>().0 = None;
        assert!(serve_sentence(&world));
        assert_eq!(world.resource::<PendingSleep>().0, 60.0, "2.5 days");
        assert_eq!(world.resource::<PlayerMoveRequest>().0, Some(2));
        assert!(!player_in_jail(&world));
    }

    #[test]
    fn paying_or_serving_forgives_what_the_witnesses_knew() {
        use crate::crime_knowledge::{CrimeEntry, CrimeKnowledge};
        use byroredux_core::character::CrimeKind;
        let entry = |criminal| CrimeEntry { knower: 0xA1, criminal, kind: CrimeKind::Steal, victim: 0 };
        for go_to_jail_instead in [false, true] {
            let (mut world, _player) = world_with_player(BRAVIL, [900.0, 0.0, 0.0], 100);
            start(&mut world, 40, &[]);
            let mut knowledge = CrimeKnowledge::default();
            knowledge.record(entry(crate::PLAYER_REFERENCE));
            knowledge.record(entry(0xEE));
            world.insert_resource(knowledge);
            assert!(if go_to_jail_instead { go_to_jail(&world) } else { pay_fine_thief(&world) });
            let knowledge = world.resource::<CrimeKnowledge>();
            assert!(!knowledge.knows(0xA1, crate::PLAYER_REFERENCE, None, None), "the player is forgiven");
            assert!(knowledge.knows(0xA1, 0xEE, None, None), "someone else's crime is not");
        }
    }

    #[test]
    fn a_game_without_a_crime_model_has_no_fines_or_jail() {
        let (mut world, _player) = world_with_player(BRAVIL, [0.0; 3], 100);
        start(&mut world, 40, &[]);
        world.remove_resource::<CrimeModel>();
        assert!(!pay_fine_thief(&world) && !pay_fine(&world) && !go_to_jail(&world));
    }

    const WHITERUN: u32 = 0x28170;
    const CHEST: u32 = 0xC4E57;

    /// A Skyrim player with a crime faction whose exterior jail marker is jail 2's exit, 150 gold of crime
    /// on it, and `ARRT` / `JAIL` / `ESJA` roots in the tree.
    fn skyrim_world() -> (World, EntityId, EntityId) {
        let (mut world, player) = world_with_player(BRAVIL, [0.0; 3], 100);
        world.insert_resource(CrimeModel::SKYRIM);
        world.insert_resource(ObScriptLedger::default());
        world.insert_resource(crate::FactionCrimeGold::default());
        world.resource_mut::<crate::FactionCrimeGold>().apply(crate::CrimeGoldChange::Mod { faction: WHITERUN, violent: true, amount: 150 });
        world.insert_resource(crate::crime_faction::CrimeFactionData::from_map(std::collections::HashMap::from([(
            WHITERUN,
            byroredux_plugin::esm::records::FactionCrime { exterior_jail_marker: 2, player_inventory_container: CHEST, ..Default::default() },
        )])));
        let guard = world.spawn();
        (world, player, guard)
    }

    /// The markers on entities plus the events a collision queued instead (one marker per entity).
    fn raised(world: &World) -> Vec<crate::story_manager::StoryEvent> {
        let mut events: Vec<_> = world
            .query::<crate::story_manager::StoryEvent>()
            .map(|events| events.iter().map(|(_, e)| *e).collect())
            .unwrap_or_default();
        if let Some(pending) = world.try_resource::<crate::story_manager::PendingScriptStoryEvents>() {
            events.extend(pending.0.iter().copied());
        }
        events
    }

    /// `SendPlayerToJail()`: `ARRT` names the guard and the player, the sentence runs the faction's gold, the
    /// faction is forgiven, the inventory goes to the `PLCN` chest, and the player is sent to the jail whose
    /// exit is the faction's marker.
    #[test]
    fn a_real_jail_sends_the_player_to_the_factions_cell_and_takes_everything() {
        let (world, player, guard) = skyrim_world();
        assert!(send_player_to_jail(&world, WHITERUN, Some(guard), true, true));
        assert_eq!(world.resource::<PlayerMoveRequest>().0, Some(1), "jail 2's cell marker is 1");
        assert_eq!(world.resource::<ObScriptLedger>().jail, Some(JailSentence { exit_marker: 2, days: 1.5 }));
        assert_eq!(world.resource::<crate::FactionCrimeGold>().of(WHITERUN), (0, 0));
        assert_eq!(held(&world, player, CURRENCY_FORM) + held(&world, player, ARROW), 0);
        let landed = world.resource::<Landed>();
        assert_eq!(landed.deposits.len(), 2, "both stacks reached the chest");
        assert!(landed.deposits.iter().all(|d| d.chest == CHEST));
        let events = raised(&world);
        assert!(events.iter().any(|e| e.mnemonic == *b"ARRT" && e.reference_1 == guard && e.reference_2 == Some(player)));
        assert!(events.iter().any(|e| e.mnemonic == *b"JAIL" && e.reference_1 == guard));
    }

    /// Give `player` a condition-carrying row of `count` arrows ahead of the plain one, and say what it carries.
    fn give_worn_arrows(world: &mut World, player: EntityId, count: u32) -> ItemInstance {
        let worn = ItemInstance { condition: Some(0.4), ..Default::default() };
        let mut pool = ItemInstancePool::new();
        let instance = Some(pool.allocate(worn.clone()));
        world.insert_resource(pool);
        world.get_mut::<Inventory>(player).unwrap().items.insert(0, ItemStack { instance, ..ItemStack::new(ARROW, count) });
        worn
    }

    /// #7561 — each row reaches the chest with its own state, in the order removal takes them: plain first.
    #[test]
    fn a_real_jail_deposits_each_rows_state() {
        let (mut world, player, guard) = skyrim_world();
        let worn = give_worn_arrows(&mut world, player, 2);
        assert!(send_player_to_jail(&world, WHITERUN, Some(guard), true, true));
        let arrows: Vec<(u32, Option<ItemInstance>)> = world
            .resource::<Landed>()
            .deposits
            .iter()
            .filter(|deposit| deposit.item == ARROW)
            .map(|deposit| (deposit.count, deposit.state.clone()))
            .collect();
        assert_eq!(arrows, vec![(10, None), (2, Some(worn))]);
        assert_eq!(held(&world, player, ARROW), 0);
        assert_eq!(world.resource::<ItemInstancePool>().live_count(), 0, "the player's slot is freed");
    }

    /// A fake jail, a faction with no jail of its own, and a player already serving all stop at `ARRT`.
    #[test]
    fn a_fake_jail_or_a_jailless_faction_only_arrests() {
        let (world, player, guard) = skyrim_world();
        assert!(!send_player_to_jail(&world, WHITERUN, Some(guard), true, false), "abRealJail = false");
        assert_eq!(world.resource::<PlayerMoveRequest>().0, None);
        assert_eq!(held(&world, player, ARROW), 10, "nothing taken");
        assert!(world.resource::<ObScriptLedger>().jail.is_none());
        assert!(raised(&world).iter().any(|e| e.mnemonic == *b"ARRT" && e.reference_1 == guard && e.reference_2 == Some(player)));

        let (world, _, guard) = skyrim_world();
        assert!(!send_player_to_jail(&world, 0xDEAD, Some(guard), true, true), "no crime data for the faction");
    }

    /// #6573 — the goods leave the inventory only once the chest has taken them. A chest the load order cannot
    /// reach takes nothing, so the player keeps everything (it used to be removed first and queued for a deposit
    /// that was dropped on failure, leaving no copy anywhere); the sentence itself still starts.
    #[test]
    fn an_unreachable_chest_takes_nothing_from_the_player() {
        let (world, player, guard) = skyrim_world();
        world.resource_mut::<Landed>().room = 0;
        assert!(send_player_to_jail(&world, WHITERUN, Some(guard), true, true), "the player is still jailed");
        assert_eq!(held(&world, player, ARROW), 10);
        assert_eq!(held(&world, player, CURRENCY_FORM), 100);
        assert!(world.resource::<Landed>().deposits.is_empty());
    }

    /// #6573 — with no deposit seam installed (a host that cannot park goods) nothing is taken either.
    #[test]
    fn without_a_deposit_seam_the_inventory_stays() {
        let (mut world, player, guard) = skyrim_world();
        world.remove_resource::<EvidenceChestDeposit>();
        assert!(send_player_to_jail(&world, WHITERUN, Some(guard), true, true));
        assert_eq!(held(&world, player, ARROW), 10);
        assert_eq!(held(&world, player, CURRENCY_FORM), 100);
    }

    /// #6573 — a parked deposit replaces a container's authored contents at respawn, so a `PLCN` chest whose
    /// base authors contents is refused whole.
    #[test]
    fn a_chest_that_authors_contents_is_not_confiscated_into() {
        let (mut world, player, guard) = skyrim_world();
        let crime = byroredux_plugin::esm::records::FactionCrime { exterior_jail_marker: 2, player_inventory_container: CHEST, ..Default::default() };
        world.insert_resource(
            crate::crime_faction::CrimeFactionData::from_map(std::collections::HashMap::from([(WHITERUN, crime)])).with_stocked_chest(CHEST),
        );
        assert!(send_player_to_jail(&world, WHITERUN, Some(guard), true, true));
        assert_eq!(held(&world, player, ARROW), 10);
        assert!(world.resource::<Landed>().deposits.is_empty());
    }

    /// A game with no CHARAL crime model (everything but Skyrim) must not be sentenced by Skyrim's divisor:
    /// the arrest is still raised, but nothing is taken, no sentence is set and the player stays put.
    #[test]
    fn a_game_without_a_crime_model_is_not_sent_to_a_skyrim_jail() {
        let (mut world, player, guard) = skyrim_world();
        world.remove_resource::<CrimeModel>();
        assert!(!send_player_to_jail(&world, WHITERUN, Some(guard), true, true));
        assert_eq!(world.resource::<PlayerMoveRequest>().0, None);
        assert!(world.resource::<ObScriptLedger>().jail.is_none());
        assert_eq!(held(&world, player, ARROW), 10, "nothing taken");
        assert_eq!(world.resource::<crate::FactionCrimeGold>().of(WHITERUN), (0, 150), "the faction's gold is untouched");
        assert!(raised(&world).iter().any(|e| e.mnemonic == *b"ARRT"));
    }

    /// Without a `PLCN` container the goods would vanish, so nothing is taken.
    #[test]
    fn nothing_is_taken_without_a_player_inventory_container() {
        let (mut world, player, guard) = skyrim_world();
        world.insert_resource(crate::crime_faction::CrimeFactionData::from_map(std::collections::HashMap::from([(
            WHITERUN,
            byroredux_plugin::esm::records::FactionCrime { exterior_jail_marker: 2, ..Default::default() },
        )])));
        assert!(send_player_to_jail(&world, WHITERUN, Some(guard), true, true));
        assert_eq!(held(&world, player, ARROW), 10);
    }

    /// Stepping out into the open without serving ends the sentence and raises `ESJA` — but not on the
    /// frames before the move into the cell lands (the player is still outside).
    #[test]
    fn leaving_the_jail_for_the_open_air_is_an_escape() {
        let (mut world, _player, guard) = skyrim_world();
        world.insert_resource(JailEscapeWatch::default());
        assert!(send_player_to_jail(&world, WHITERUN, Some(guard), false, true));
        assert!(!detect_escape(&world), "still outside: the move has not landed yet");
        assert!(player_in_jail(&world));
        world.insert_resource(crate::cell_kind::PlayerCellKind(Some(CellKind::Interior)));
        assert!(!detect_escape(&world), "inside the cell");
        world.insert_resource(crate::cell_kind::PlayerCellKind(Some(CellKind::Exterior { worldspace: BRAVIL })));
        assert!(detect_escape(&world));
        assert!(!player_in_jail(&world));
        assert!(raised(&world).iter().any(|e| e.mnemonic == *b"ESJA"));
        assert!(!detect_escape(&world), "once");
    }
}
