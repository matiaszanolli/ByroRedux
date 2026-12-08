//! Ambient package flags (docs/prd/ai-packages-completion.md §5.7, AIP-FLG): the `PKDT` general flags the
//! ambient selection reads. The bit numbers are xEdit's `wbPackageFlags` (`wbDefinitionsCommon.pas`):
//! *Must Complete* 2, *Continue If PC Near* 9, *Once Per Day* 10; the meanings are the GECK *Packages* page's.
//!
//! * **Once Per Day** (AIP-FLG-001): "a 24 hour block beginning when the package was first selected". A package
//!   that is not the running one cannot win again until 24 game hours after it was first selected; the running
//!   one carries on while its window is open. The block is [`PackageDayBlocks`].
//! * **Must Complete** (AIP-FLG-002): the running package keeps winning past its schedule window until its
//!   procedure reports done — Travel arrived, Find's count met or target dealt with, UseWeapon's bursts fired.
//!   A procedure with no Done state (Sleep, Eat, Wander, Sandbox, Guard, …) never reports done, so it holds
//!   until a higher-priority package or `EvaluatePackage` ends it, as the GECK describes (#7224). An explicit
//!   `EvaluatePackage` drops the hold for that one selection (GECK *EvaluatePackage*: "EVP will still drop that
//!   package and force a reevaluation", #7243): the package keeps running only if its own window is open.
//! * **Continue If PC Near** (AIP-FLG-003): "will not terminate ... so long as the PC is nearby. Primarily used
//!   to keep shops open" — the running package keeps winning past its window while the player is in the
//!   actor's cell. The GECK gives no radius for "nearby"; the cell is the PRD's stand-in (Phase 0: verify).
//!
//! A kept package still loses to an earlier (higher-priority) one whose window is open, and still needs its
//! conditions to pass: only the *schedule* is extended.

use std::collections::{HashMap, HashSet};

use byroredux_core::ecs::components::{CellFormId, CellRoot, FindProgress, FormIdComponent, GlobalTransform, Traveled};
use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::storage::EntityId;
use byroredux_core::ecs::World;
use byroredux_core::form_id::FormId;
use byroredux_plugin::esm::records::{PackClock, PackRecord};

pub(super) const PKDT_MUST_COMPLETE: u32 = 0x0000_0004;
pub(super) const PKDT_CONTINUE_IF_PC_NEAR: u32 = 0x0000_0200;
pub(super) const PKDT_ONCE_PER_DAY: u32 = 0x0000_0400;

/// Game hours a Once Per Day block lasts.
const ONCE_PER_DAY_HOURS: f64 = 24.0;

/// When each `(actor, package)` Once Per Day package was first selected, in game hours since the runtime
/// began. `NOT_SAVED_BY_DESIGN`: a load restarts the 24-hour block, like the rest of the ambient runtime
/// state (`AmbientPackageRuntime`); it is cleared before the load's cell reload, whose spawns note their own (#7252).
///
/// #7317 — keyed by the actor's placed reference ([`BlockOwner`]), not its `EntityId`: streaming evicts and
/// respawns an actor under a fresh id (ids are never recycled), and a block keyed by the old id let the
/// package win again inside its 24 hours (AIP-FLG-001). A stream round trip inside one session keeps the block.
#[derive(Debug, Default, Clone)]
pub(crate) struct PackageDayBlocks(HashMap<(BlockOwner, u32), f64>);

/// Who a piece of per-actor state belongs to: the actor's placed reference when it has one, which a
/// stream respawn keeps, else the entity. A Once Per Day block is keyed by it (an NPC selects its first
/// package inside its spawn job, before the caller stamps the reference: [`adopt_entity_day_blocks`] moves
/// those onto it), and so is the set of dead bodies already found (#7709).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum BlockOwner {
    Reference(FormId),
    Entity(EntityId),
}

/// The owner of `actor`'s state. Reads `FormIdComponent` alone; callers take [`PackageDayBlocks`] after.
pub(crate) fn block_owner(world: &World, actor: EntityId) -> BlockOwner {
    world
        .get::<FormIdComponent>(actor)
        .map(|form| BlockOwner::Reference(form.0))
        .unwrap_or(BlockOwner::Entity(actor))
}

/// Move the blocks noted against `entity` itself onto its placed reference, once the spawn path has stamped
/// one (`stamp_quest_reference`). The earlier start wins where the reference already holds a block for the
/// same package (a respawn whose spawn job re-selected it), so the 24 hours run from the first selection.
///
/// #7340 — the spawn job could not see that earlier block (it had no reference to key it by), so a package
/// still inside its 24 hours may have won the spawn scan and been installed as running, which the block then
/// exempts. When the reference's earlier, live block names the package the spawn installed, that install is
/// undone and the actor reselects on its next pass, where the block applies.
pub(crate) fn adopt_entity_day_blocks(world: &World, entity: EntityId) {
    let BlockOwner::Reference(reference) = block_owner(world, entity) else {
        return;
    };
    let now = now_hours(world);
    let blocked: Vec<u32> = {
        let Some(mut blocks) = world.try_resource_mut::<PackageDayBlocks>() else {
            return;
        };
        let moved: Vec<(u32, f64)> = blocks
            .0
            .iter()
            .filter(|((owner, _), _)| *owner == BlockOwner::Entity(entity))
            .map(|((_, package), first)| (*package, *first))
            .collect();
        let mut blocked = Vec::new();
        for (package, first) in moved {
            blocks.0.remove(&(BlockOwner::Entity(entity), package));
            let kept = blocks.0.entry((BlockOwner::Reference(reference), package)).or_insert(first);
            if *kept < first && now - *kept < ONCE_PER_DAY_HOURS {
                blocked.push(package);
            }
            *kept = kept.min(first);
        }
        blocked
    };
    let running = world
        .get::<crate::components::AmbientPackageRuntime>(entity)
        .and_then(|runtime| runtime.active_package_form_id);
    if running.is_some_and(|package| blocked.contains(&package)) {
        super::ai_package::clear_ambient_behavior(world, entity);
        if let Some(mut runtimes) = world.query_mut::<crate::components::AmbientPackageRuntime>()
            && let Some(runtime) = runtimes.get_mut(entity)
        {
            runtime.active_package_form_id = None;
            runtime.last_evaluated_game_minute = None;
        }
    }
}

impl Resource for PackageDayBlocks {}

/// #7350 — after a load's re-seat, keep a Once Per Day block only for the package its actor is running. The reload's
/// spawns noted a block for the package each actor picked at spawn, under the clock the spawn saw;
/// [`restart_day_blocks_at_loaded_clock`] dated those from the load, and the re-seat then ran at the restored clock and
/// may have installed another package (an actor spawned at 09:00 under its breakfast package, from an evening save).
/// A block for a package the actor is not running would suppress it for 24 hours from the load for no run, so it goes;
/// the saved session's own block lapses as the clock jumps ahead, as a cold start from the same save would have it.
pub(crate) fn drop_day_blocks_of_packages_not_running(world: &World) {
    let running: Vec<(EntityId, u32)> = world
        .query::<crate::components::AmbientPackageRuntime>()
        .map(|runtimes| {
            runtimes
                .iter()
                .filter_map(|(actor, runtime)| runtime.active_package_form_id.map(|package| (actor, package)))
                .collect()
        })
        .unwrap_or_default();
    // Owners are read after the runtime guard drops: `block_owner` takes `FormIdComponent`.
    let keep: HashSet<(BlockOwner, u32)> =
        running.into_iter().map(|(actor, package)| (block_owner(world, actor), package)).collect();
    if let Some(mut blocks) = world.try_resource_mut::<PackageDayBlocks>() {
        blocks.0.retain(|key, _| keep.contains(key));
    }
}

/// #7341 — start every Once Per Day block at the clock a load just restored. A load clears the blocks before its
/// cell reload (#7252), so every block held now was noted by the reload's own spawns, which ran under the OUTGOING
/// session's clock (`GameTimeRes` is restored after the reload). Left there, a block from a later session suppressed
/// its package for the gap between the two clocks on top of its 24 hours; a load restarts the blocks instead.
pub(crate) fn restart_day_blocks_at_loaded_clock(world: &World) {
    let now = now_hours(world);
    if let Some(mut blocks) = world.try_resource_mut::<PackageDayBlocks>() {
        for first in blocks.0.values_mut() {
            *first = now;
        }
    }
}

#[cfg(test)]
impl PackageDayBlocks {
    /// Note a block directly (tests outside this module, which cannot reach [`note_selected`]).
    /// `actor`'s own entity key: these tests' actors carry no placed reference.
    pub(crate) fn note(&mut self, actor: EntityId, package: u32, at_hours: f64) {
        self.0.insert((BlockOwner::Entity(actor), package), at_hours);
    }

    pub(crate) fn holds(&self, actor: EntityId, package: u32) -> bool {
        self.0.contains_key(&(BlockOwner::Entity(actor), package))
    }
}

/// Whether `package`'s procedure has reported done for `actor` (the Must Complete test).
fn procedure_done(world: &World, actor: EntityId, package: &PackRecord) -> bool {
    use byroredux_plugin::esm::records::misc::pack::PROCEDURE_TRAVEL;
    if package.is_find() {
        return world.get::<FindProgress>(actor).is_some_and(|progress| progress.done);
    }
    match package.procedure_type {
        PROCEDURE_TRAVEL => world.has::<Traveled>(actor),
        byroredux_plugin::esm::records::misc::pack::PROCEDURE_USE_WEAPON => {
            world.has::<byroredux_core::ecs::components::UseWeaponPackageStarted>(actor)
                && !world.has::<crate::systems::script_requests::UseWeaponRun>(actor)
        }
        // A procedure with no Done state never reports done, so a Must Complete one holds past its window
        // until something else ends it (a higher-priority package, `EvaluatePackage`, a script package).
        // That is the GECK's own account, not a stand-in (#7224): *OnPackageDone* says a package completes
        // when "the duration has expired, unless the Must Reach Location or Must Complete flags are
        // checked", and that "wanders, sleeps and eats, cannot 'complete', as they have no Done state";
        // *Guard Package* says one marked Must Complete "can never complete, therefore the package will
        // never reevaluate". The pages that call the flag "Invalid" (Sandbox, Accompany, Guard) warn
        // against setting it; they do not say the engine ignores it.
        _ => false,
    }
}

/// Whether the player is in the cell `actor` stands in (both loaded, same known cell).
fn player_in_actors_cell(world: &World, actor: EntityId) -> bool {
    if crate::systems::PlayerEntity::get(world).is_none() {
        return false;
    }
    // The player survives cell teardown and has no CellRoot component.
    if let Some(root) = world.try_resource::<crate::cell_loader::CurrentCellRoot>().and_then(|root| root.0) {
        let cell_at_root = |root| world.get::<CellFormId>(root).map(|cell| cell.0);
        let actor_root = world.get::<CellRoot>(actor).map_or(actor, |root| root.0);
        let actor_cell = cell_at_root(actor_root);
        return actor_cell.is_some() && cell_at_root(root) == actor_cell;
    }
    // Outdoors the cell is the grid square the actor's position falls in. Its `CellRoot` cannot say: an
    // actor from the persistent CELL hangs off a root carrying that CELL's id, which is no grid cell's (#7862).
    let Some(player_grid) = world.try_resource::<crate::components::CurrentExteriorContext>().map(|c| c.grid)
        else { return false };
    world.get::<GlobalTransform>(actor).is_some_and(|at| {
        crate::streaming::world_pos_to_grid(at.translation.x, at.translation.z) == player_grid
    })
}

/// Game hours since the runtime began, for the Once Per Day block.
pub(super) fn now_hours(world: &World) -> f64 {
    world
        .try_resource::<crate::components::GameTimeRes>()
        .map_or(0.0, |time| time.day as f64 * 24.0 + f64::from(time.hour))
}

/// Which flag extends a running package's schedule past its window (#7698: what `pack.ambient` names).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeptBy {
    MustComplete,
    ContinueIfPcNear,
}

impl KeptBy {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::MustComplete => "must-complete",
            Self::ContinueIfPcNear => "continue-if-pc-near",
        }
    }
}

/// The flag, if any, that extends the schedule of `package` past its window for `actor` right now: it is the
/// running package and Must Complete is unmet, or Continue If PC Near holds.
/// `release_hold` is an explicit `EvaluatePackage` this pass (`ReleasePackageHold`): it ends the Must Complete
/// hold, which is all the GECK says EVP drops; Continue If PC Near is left as it is.
pub(crate) fn kept_by(world: &World, actor: EntityId, current: Option<u32>, release_hold: bool, package: &PackRecord) -> Option<KeptBy> {
    if current != Some(package.form_id) {
        return None;
    }
    if !release_hold && package.package_flags & PKDT_MUST_COMPLETE != 0 && !procedure_done(world, actor, package) {
        return Some(KeptBy::MustComplete);
    }
    (package.package_flags & PKDT_CONTINUE_IF_PC_NEAR != 0 && player_in_actors_cell(world, actor)).then_some(KeptBy::ContinueIfPcNear)
}

fn kept_past_window(world: &World, actor: EntityId, current: Option<u32>, release_hold: bool, package: &PackRecord) -> bool {
    kept_by(world, actor, current, release_hold, package).is_some()
}

/// Whether a Once Per Day `package` is inside its 24-hour block and not the running package. `resumed` is the
/// package a suspension (combat, knock-out, restraint, `SetActorsAI 0`) took from the actor (#7696): it was the
/// running package a moment ago, so its own block does not turn it away, the same as `current`.
fn once_per_day_blocked(world: &World, owner: BlockOwner, current: Option<u32>, resumed: Option<u32>, package: &PackRecord, now: f64) -> bool {
    once_per_day_hours_left(world, owner, current, resumed, package, now).is_some()
}

/// The game hours left of the Once Per Day block that turns `package` away, `None` when it is not blocked (the
/// answer [`once_per_day_blocked`] gives, with the time `pack.ambient` shows, #7698).
fn once_per_day_hours_left(world: &World, owner: BlockOwner, current: Option<u32>, resumed: Option<u32>, package: &PackRecord, now: f64) -> Option<f64> {
    if package.package_flags & PKDT_ONCE_PER_DAY == 0 || current == Some(package.form_id) || resumed == Some(package.form_id) {
        return None;
    }
    let first = world
        .try_resource::<PackageDayBlocks>()
        .and_then(|blocks| blocks.0.get(&(owner, package.form_id)).copied())?;
    let left = ONCE_PER_DAY_HOURS - (now - first);
    (left > 0.0).then_some(left)
}

/// What the selection flags make of `package` for `actor` now, for `pack.ambient` (#7698): the flag keeping a
/// window that has closed open, and the hours a Once Per Day block still has to run. Read through the same
/// predicates the scan uses, with the running package as `current`.
pub(crate) fn explain_flags(world: &World, actor: EntityId, current: Option<u32>, package: &PackRecord) -> (Option<KeptBy>, Option<f64>) {
    let owner = block_owner(world, actor);
    (
        kept_by(world, actor, current, false, package),
        once_per_day_hours_left(world, owner, current, None, package, now_hours(world)),
    )
}

/// The first package, in priority order, whose (possibly extended) window is open, that is not blocked for
/// the day and whose conditions pass — `active_package` with the three flags. `release_hold`: see
/// [`kept_past_window`].
#[allow(clippy::too_many_arguments)]
pub(super) fn scan_with_flags<'a>(
    world: &World,
    actor: EntityId,
    clock: PackClock,
    current: Option<u32>,
    resumed: Option<u32>,
    release_hold: bool,
    packages: impl IntoIterator<Item = &'a PackRecord>,
    condition_met: impl Fn(&PackRecord) -> bool,
) -> Option<&'a PackRecord> {
    let now = now_hours(world);
    let owner = block_owner(world, actor);
    packages.into_iter().find(|package| {
        (package.scheduled_active_at(clock) || kept_past_window(world, actor, current, release_hold, package))
            && !once_per_day_blocked(world, owner, current, resumed, package, now)
            && condition_met(package)
    })
}

/// Start (or restart, once the last has lapsed) the 24-hour block of a Once Per Day package that has just
/// been selected.
pub(super) fn note_selected(world: &World, actor: EntityId, package_flags: u32, package: u32) {
    if package_flags & PKDT_ONCE_PER_DAY == 0 {
        return;
    }
    let now = now_hours(world);
    let owner = block_owner(world, actor);
    if let Some(mut blocks) = world.try_resource_mut::<PackageDayBlocks>() {
        // An entry past its 24 hours blocks nothing (`once_per_day_blocked`), so it is dropped here
        // rather than kept for an actor whose cell unloaded long ago (INC7-6: the map only grew).
        blocks.0.retain(|_, first| now - *first < ONCE_PER_DAY_HOURS);
        let first = blocks.0.entry((owner, package)).or_insert(now);
        if now - *first >= ONCE_PER_DAY_HOURS {
            *first = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::GameTimeRes;
    use byroredux_core::ecs::components::UseWeaponPackageStarted;
    use byroredux_plugin::esm::records::misc::pack::{PackSchedule, PROCEDURE_TRAVEL};

    /// A package open 08:00-12:00 with `flags`.
    fn morning(form_id: u32, flags: u32) -> PackRecord {
        PackRecord {
            form_id,
            package_flags: flags,
            procedure_type: PROCEDURE_TRAVEL,
            schedule: Some(PackSchedule { start_hour: Some(8), duration_minutes: 4 * 60, ..Default::default() }),
            ..Default::default()
        }
    }

    fn always(form_id: u32) -> PackRecord {
        PackRecord { form_id, ..Default::default() }
    }

    fn world_at(day: u64, hour: f32) -> (World, EntityId) {
        let mut world = World::new();
        world.register::<Traveled>();
        world.register::<FindProgress>();
        world.register::<UseWeaponPackageStarted>();
        world.register::<CellRoot>();
        world.register::<CellFormId>();
        let mut time = GameTimeRes::frozen_at(hour);
        time.day = day;
        world.insert_resource(time);
        world.insert_resource(PackageDayBlocks::default());
        let actor = world.spawn();
        (world, actor)
    }

    fn winner(world: &World, actor: EntityId, hour: f32, current: Option<u32>, packages: &[PackRecord]) -> Option<u32> {
        scan_with_flags(world, actor, PackClock::from(hour), current, None, false, packages.iter(), |_| true).map(|p| p.form_id)
    }

    /// The scan with an explicit `EvaluatePackage` releasing the running package's hold (#7243).
    fn winner_after_evp(world: &World, actor: EntityId, hour: f32, current: Option<u32>, packages: &[PackRecord]) -> Option<u32> {
        scan_with_flags(world, actor, PackClock::from(hour), current, None, true, packages.iter(), |_| true).map(|p| p.form_id)
    }

    /// INC7-6 -- an entry past its 24 hours blocks nothing, so the next selection drops it: the map does
    /// not keep every Once Per Day actor the session ever saw.
    #[test]
    fn expired_day_blocks_are_dropped_when_a_new_one_is_noted() {
        let (mut world, actor) = world_at(1, 9.0);
        let other = world.spawn();
        note_selected(&world, other, PKDT_ONCE_PER_DAY, 0x10);
        assert_eq!(world.resource::<PackageDayBlocks>().0.len(), 1);
        let mut later = GameTimeRes::frozen_at(10.0);
        later.day = 2;
        world.insert_resource(later);
        note_selected(&world, actor, PKDT_ONCE_PER_DAY, 0x20);
        let blocks = &world.resource::<PackageDayBlocks>().0;
        assert_eq!(blocks.len(), 1, "the other actor's expired block is gone");
        assert!(blocks.contains_key(&(BlockOwner::Entity(actor), 0x20)));
    }

    /// AIP-FLG-002 -- a Must Complete package keeps winning past its window until its procedure is done.
    #[test]
    fn a_must_complete_package_outlasts_its_window_until_it_is_done() {
        let (world, actor) = world_at(0, 14.0);
        let packages = [morning(1, PKDT_MUST_COMPLETE), always(2)];
        assert_eq!(winner(&world, actor, 14.0, None, &packages), Some(2), "closed window, not running: the fallback wins");
        assert_eq!(winner(&world, actor, 14.0, Some(1), &packages), Some(1), "running and not done: it stays");
        world.query_mut::<Traveled>().unwrap().insert(actor, Traveled);
        assert_eq!(winner(&world, actor, 14.0, Some(1), &packages), Some(2), "Travel arrived: it ends");
        // Without the flag the window ends it.
        let plain = [morning(1, 0), always(2)];
        assert_eq!(winner(&world, actor, 14.0, Some(1), &plain), Some(2));
    }

    /// #7224 -- a Must Complete package whose procedure has no Done state (a Sleep here) holds past its window
    /// for good: the GECK's *OnPackageDone* and *Guard Package* pages say the flag stops a package ending on
    /// its duration and that such a package never reevaluates. It still yields to a higher-priority open one.
    #[test]
    fn a_must_complete_package_with_no_done_state_holds_past_its_window() {
        let (world, actor) = world_at(0, 14.0);
        let sleep = PackRecord { procedure_type: byroredux_plugin::esm::records::misc::pack::PROCEDURE_SLEEP, ..morning(1, PKDT_MUST_COMPLETE) };
        let packages = [sleep.clone(), always(2)];
        assert_eq!(winner(&world, actor, 14.0, Some(1), &packages), Some(1), "past its window, still running");
        assert_eq!(winner(&world, actor, 14.0, None, &packages), Some(2), "not running: the closed window keeps it out");
        let preempted = [always(9), sleep];
        assert_eq!(winner(&world, actor, 14.0, Some(1), &preempted), Some(9), "a higher-priority open package ends it");
    }

    /// #7243 -- an explicit `EvaluatePackage` drops the Must Complete hold for that selection (GECK
    /// *EvaluatePackage*): past its window the package loses; inside it, it wins on its own schedule. Continue If
    /// PC Near, which the GECK does not name there, still holds.
    #[test]
    fn an_explicit_evaluate_package_releases_only_the_must_complete_hold() {
        let (mut world, actor) = world_at(0, 14.0);
        let sleep = PackRecord { procedure_type: byroredux_plugin::esm::records::misc::pack::PROCEDURE_SLEEP, ..morning(1, PKDT_MUST_COMPLETE) };
        let packages = [sleep, always(2)];
        assert_eq!(winner_after_evp(&world, actor, 14.0, Some(1), &packages), Some(2), "past its window: EVP ends it");
        assert_eq!(winner_after_evp(&world, actor, 9.0, Some(1), &packages), Some(1), "inside its window it still wins");

        let player = world.spawn();
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        let cell = world.spawn();
        world.insert(cell, CellFormId(0xA));
        world.insert(actor, CellRoot(cell));
        world.insert_resource(crate::cell_loader::CurrentCellRoot(Some(cell)));
        let shop = [morning(1, PKDT_CONTINUE_IF_PC_NEAR), always(2)];
        assert_eq!(winner_after_evp(&world, actor, 14.0, Some(1), &shop), Some(1), "Continue If PC Near is not released");
    }

    /// A kept package still yields to an earlier package whose window is open.
    #[test]
    fn a_kept_package_still_yields_to_a_higher_priority_open_one() {
        let (world, actor) = world_at(0, 14.0);
        let packages = [always(9), morning(1, PKDT_MUST_COMPLETE)];
        assert_eq!(winner(&world, actor, 14.0, Some(1), &packages), Some(9));
    }

    /// AIP-FLG-003 -- Continue If PC Near holds a package open while the player is in the actor's cell.
    #[test]
    fn continue_if_pc_near_holds_while_the_player_is_in_the_actors_cell() {
        let (mut world, actor) = world_at(0, 14.0);
        let player = world.spawn();
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        let (cell_a, cell_b) = (world.spawn(), world.spawn());
        world.insert(cell_a, CellFormId(0xA));
        world.insert(cell_b, CellFormId(0xB));
        world.insert(actor, CellRoot(cell_a));
        world.insert_resource(crate::cell_loader::CurrentCellRoot(Some(cell_b)));
        let packages = [morning(1, PKDT_CONTINUE_IF_PC_NEAR), always(2)];
        assert_eq!(winner(&world, actor, 14.0, Some(1), &packages), Some(2), "the player is elsewhere");
        world.insert_resource(crate::cell_loader::CurrentCellRoot(Some(cell_a)));
        assert_eq!(winner(&world, actor, 14.0, Some(1), &packages), Some(1), "the player is in the cell");
    }

    /// #7862 -- outdoors the actor's grid square comes from where it stands, whatever its `CellRoot` is: the
    /// persistent root carries the persistent CELL's id, which no grid cell has.
    #[test]
    fn continue_if_pc_near_uses_the_live_exterior_grid() {
        use crate::components::CurrentExteriorContext;
        let (mut world, actor) = world_at(0, 14.0);
        let player = world.spawn();
        world.insert_resource(crate::systems::PlayerEntity(Some(player)));
        let persistent_root = world.spawn();
        world.insert(persistent_root, CellFormId(0x846EA));
        world.insert(actor, CellRoot(persistent_root));
        // Authored (Z-up) square (3, 4), in the engine's Y-up frame.
        let units = byroredux_core::math::coord::EXTERIOR_CELL_UNITS;
        let position = byroredux_core::math::Vec3::new(3.5 * units, 0.0, -4.5 * units);
        world.insert(actor, GlobalTransform::new(position, byroredux_core::math::Quat::IDENTITY, 1.0));
        world.insert_resource(CurrentExteriorContext {
            worldspace_key: "wasteland".into(), esm_path: String::new(), masters: vec![],
            grid: (3, 4), radius_load: 1, radius_unload: 2,
        });
        let packages = [morning(1, PKDT_CONTINUE_IF_PC_NEAR), always(2)];
        assert_eq!(winner(&world, actor, 14.0, Some(1), &packages), Some(1), "the same square");
        world.resource_mut::<CurrentExteriorContext>().grid = (3, 5);
        assert_eq!(winner(&world, actor, 14.0, Some(1), &packages), Some(2), "the next square");
    }

    /// AIP-FLG-001 -- a Once Per Day package cannot win again within 24 game hours of its first selection, but
    /// the running one carries on; after the block it may win again.
    #[test]
    fn a_once_per_day_package_cannot_win_again_within_24_hours_of_its_first_selection() {
        let (mut world, actor) = world_at(0, 9.0);
        let packages = [morning(1, PKDT_ONCE_PER_DAY), always(2)];
        assert_eq!(winner(&world, actor, 9.0, None, &packages), Some(1), "first selection");
        note_selected(&world, actor, PKDT_ONCE_PER_DAY, 1);
        assert_eq!(winner(&world, actor, 9.0, Some(1), &packages), Some(1), "the running one carries on");
        // The window closes and reopens the next morning, 24 hours after the first selection at 09:00 day 0:
        // 08:00 on day 1 is 23 hours later, still blocked; 09:00 is 24 and free.
        let mut time = GameTimeRes::frozen_at(8.5);
        time.day = 1;
        world.insert_resource(time);
        assert_eq!(winner(&world, actor, 8.5, Some(2), &packages), Some(2), "23.5 hours in: blocked");
        let mut time = GameTimeRes::frozen_at(9.0);
        time.day = 1;
        world.insert_resource(time);
        assert_eq!(winner(&world, actor, 9.0, Some(2), &packages), Some(1), "24 hours in: free");
        // Re-selection restarts the block.
        note_selected(&world, actor, PKDT_ONCE_PER_DAY, 1);
        assert_eq!(winner(&world, actor, 9.0, Some(2), &packages), Some(2), "blocked again");
    }

    /// #7698 -- `explain_flags` reads the scan's own predicates: a closed window the running package is kept
    /// open past names its flag, a Once Per Day block names the hours it has left, and the running package is
    /// not blocked by its own block.
    #[test]
    fn explain_flags_names_the_flag_that_kept_or_blocked_a_package() {
        let (mut world, actor) = world_at(0, 14.0);
        let must = morning(1, PKDT_MUST_COMPLETE);
        assert_eq!(explain_flags(&world, actor, Some(1), &must), (Some(KeptBy::MustComplete), None));
        assert_eq!(explain_flags(&world, actor, None, &must), (None, None), "only the running package is kept");
        assert_eq!(explain_flags(&world, actor, Some(1), &morning(1, 0)), (None, None), "no flag, nothing kept");

        // Once Per Day, noted at 09:00 on day 0 and read at 14:00: 19 hours left.
        world.insert_resource(GameTimeRes::frozen_at(9.0));
        let once = morning(2, PKDT_ONCE_PER_DAY);
        note_selected(&world, actor, PKDT_ONCE_PER_DAY, 2);
        world.insert_resource(GameTimeRes::frozen_at(14.0));
        let (kept, left) = explain_flags(&world, actor, Some(9), &once);
        assert_eq!(kept, None);
        assert!((left.expect("blocked") - 19.0).abs() < 1e-6, "{left:?}");
        assert_eq!(explain_flags(&world, actor, Some(2), &once).1, None, "the running package is not turned away by its own block");
    }

    /// The scan's selection rule, which `PackRecord::active_package` used to restate (#7699): the first
    /// package in priority order whose schedule is open and whose conditions pass, so a daytime package
    /// outranks an evening fallback only while its window is open, and a package whose conditions fail
    /// is walked past.
    #[test]
    fn the_first_open_package_whose_conditions_pass_wins() {
        let (world, actor) = world_at(0, 10.0);
        let day = morning(1, 0);
        let evening = PackRecord { schedule: Some(PackSchedule { start_hour: Some(20), duration_minutes: 2 * 60, ..Default::default() }), ..always(2) };
        let fallback = always(3);
        let packages = [day, evening, fallback];
        let pick = |hour: f32, condition: &dyn Fn(&PackRecord) -> bool| {
            scan_with_flags(&world, actor, PackClock::from(hour), None, None, false, packages.iter(), condition).map(|p| p.form_id)
        };
        assert_eq!(pick(10.0, &|_| true), Some(1), "the daytime package outranks what is behind it");
        assert_eq!(pick(14.0, &|_| true), Some(3), "its window closed, the evening one has not opened: the fallback");
        assert_eq!(pick(21.0, &|_| true), Some(2), "the evening window is open and ranks above the fallback");
        assert_eq!(pick(10.0, &|p| p.form_id != 1), Some(3), "a package whose conditions fail is walked past");
        assert_eq!(pick(10.0, &|_| false), None, "nothing passes");
    }

    /// #6079 -- a package scheduled for another weekday is walked past to the next in priority order.
    #[test]
    fn a_package_scheduled_for_another_day_is_walked_past() {
        use byroredux_plugin::esm::records::misc::pack::PackDays;
        let (world, actor) = world_at(0, 9.0);
        let on = |form_id, days| PackRecord {
            schedule: Some(PackSchedule { start_hour: Some(8), duration_minutes: 4 * 60, days, ..Default::default() }),
            ..always(form_id)
        };
        let packages = [on(0x10, PackDays::MonWedFri), on(0x11, PackDays::TueThu)];
        let pick = |weekday| {
            let clock = PackClock { hour: 9.0, weekday: Some(weekday), day_of_month: None, month: None };
            scan_with_flags(&world, actor, clock, None, None, false, packages.iter(), |_| true).map(|p| p.form_id)
        };
        assert_eq!(pick(1), Some(0x10));
        assert_eq!(pick(2), Some(0x11));
        assert_eq!(pick(0), None);
    }

    /// A package with none of the flags is the plain priority / schedule / conditions scan.
    #[test]
    fn unflagged_packages_scan_as_before() {
        let (world, actor) = world_at(0, 9.0);
        let packages = [morning(1, 0), always(2)];
        assert_eq!(winner(&world, actor, 9.0, None, &packages), Some(1));
        assert_eq!(winner(&world, actor, 13.0, None, &packages), Some(2));
    }

    /// The placed reference an actor's `FormIdComponent` names.
    fn reference(world: &mut World, local: u32) -> FormId {
        use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
        world.init_resource::<FormIdPool>();
        world
            .resource_mut::<FormIdPool>()
            .intern(FormIdPair { plugin: PluginId::from_filename("FalloutNV.esm"), local: LocalFormId(local) })
    }

    /// #7317 -- a stream round trip despawns the actor and respawns it under a new `EntityId` (ids are never
    /// recycled); the Once Per Day block follows its placed reference, so the package does not win again
    /// inside its 24 hours (AIP-FLG-001).
    #[test]
    fn a_once_per_day_block_survives_the_actor_respawning() {
        let (mut world, actor) = world_at(1, 9.0);
        let placed = reference(&mut world, 0x1234);
        world.insert(actor, FormIdComponent(placed));
        let packages = [morning(1, PKDT_ONCE_PER_DAY), always(2)];
        assert_eq!(winner(&world, actor, 9.0, None, &packages), Some(1));
        note_selected(&world, actor, PKDT_ONCE_PER_DAY, 1);
        world.despawn(actor);
        let respawned = world.spawn();
        world.insert(respawned, FormIdComponent(placed));
        assert_eq!(winner(&world, respawned, 10.0, None, &packages), Some(2), "one hour in: still blocked");
        // An actor without a reference keeps the entity key.
        let unplaced = world.spawn();
        assert_eq!(winner(&world, unplaced, 10.0, None, &packages), Some(1));
    }

    /// #7317 -- an NPC selects its first package inside its spawn job, before `stamp_quest_reference` gives
    /// it a `FormIdComponent`, so that block is noted under the entity. The stamp moves it onto the
    /// reference, and where the reference already holds one (a respawn), the earlier start is kept.
    #[test]
    fn a_block_noted_before_the_reference_stamp_moves_onto_it_keeping_the_earlier_start() {
        let (mut world, actor) = world_at(1, 9.0);
        let placed = reference(&mut world, 0x1234);
        let earlier = now_hours(&world) - 5.0;
        world.resource_mut::<PackageDayBlocks>().0.insert((BlockOwner::Reference(placed), 1), earlier);
        note_selected(&world, actor, PKDT_ONCE_PER_DAY, 1);
        note_selected(&world, actor, PKDT_ONCE_PER_DAY, 3);
        world.insert(actor, FormIdComponent(placed));
        adopt_entity_day_blocks(&world, actor);
        let now = now_hours(&world);
        let blocks = &world.resource::<PackageDayBlocks>().0;
        assert!(blocks.keys().all(|(owner, _)| *owner != BlockOwner::Entity(actor)), "{blocks:?}");
        assert_eq!(blocks.get(&(BlockOwner::Reference(placed), 1)), Some(&earlier), "the earlier start wins");
        assert_eq!(blocks.get(&(BlockOwner::Reference(placed), 3)), Some(&now));
    }

    /// #7341 -- a load's cell reload notes its blocks under the outgoing session's clock (day 10 here), then
    /// restores the saved clock (day 4). Restarted at the loaded clock, the block lasts its 24 hours from the
    /// load, not the six days between the two clocks on top of them.
    #[test]
    fn a_load_restarts_the_reloads_blocks_at_the_saved_clock() {
        let (mut world, actor) = world_at(10, 9.0);
        let packages = [morning(1, PKDT_ONCE_PER_DAY), always(2)];
        note_selected(&world, actor, PKDT_ONCE_PER_DAY, 1);
        let mut saved = GameTimeRes::frozen_at(8.0);
        saved.day = 4;
        world.insert_resource(saved);
        restart_day_blocks_at_loaded_clock(&world);
        let at = |world: &mut World, day: u64, hour: f32| {
            let mut time = GameTimeRes::frozen_at(hour);
            time.day = day;
            world.insert_resource(time);
        };
        at(&mut world, 4, 9.0);
        assert_eq!(winner(&world, actor, 9.0, None, &packages), Some(2), "an hour after the load: blocked");
        at(&mut world, 5, 8.5);
        assert_eq!(winner(&world, actor, 8.5, None, &packages), Some(1), "24 hours after the load: free");
    }

    /// #7350 -- the reload's spawns noted a block for each actor's spawn package and the load restarted them all;
    /// the re-seat then ran at the restored clock. A block survives only for the package its actor is running (a
    /// reference-keyed one included), so a package the re-seat dropped is not left blocked for 24 hours from the load.
    #[test]
    fn a_load_keeps_a_day_block_only_for_the_package_its_actor_runs() {
        use crate::components::AmbientPackageRuntime;
        let (mut world, actor) = world_at(1, 9.0);
        world.register::<AmbientPackageRuntime>();
        let placed = reference(&mut world, 0x1234);
        world.insert(actor, FormIdComponent(placed));
        // Spawned under package 1 (breakfast), re-seated into 2 (evening); the load restarted both blocks.
        note_selected(&world, actor, PKDT_ONCE_PER_DAY, 1);
        adopt_entity_day_blocks(&world, actor);
        note_selected(&world, actor, PKDT_ONCE_PER_DAY, 2);
        world.insert(
            actor,
            AmbientPackageRuntime {
                package_candidates: vec![1, 2],
                active_package_form_id: Some(2),
                actor_form_id: 0,
                last_evaluated_game_minute: None,
                suspended_package: None,
            },
        );
        // Another actor with no placed reference keeps its entity-keyed block for the package it runs.
        let unplaced = world.spawn();
        note_selected(&world, unplaced, PKDT_ONCE_PER_DAY, 3);
        world.insert(
            unplaced,
            AmbientPackageRuntime {
                package_candidates: vec![3],
                active_package_form_id: Some(3),
                actor_form_id: 0,
                last_evaluated_game_minute: None,
                suspended_package: None,
            },
        );
        drop_day_blocks_of_packages_not_running(&world);
        let blocks = &world.resource::<PackageDayBlocks>().0;
        assert!(!blocks.contains_key(&(BlockOwner::Reference(placed), 1)), "the dropped package is not blocked: {blocks:?}");
        assert!(blocks.contains_key(&(BlockOwner::Reference(placed), 2)), "the running package keeps its block");
        assert!(blocks.contains_key(&(BlockOwner::Entity(unplaced), 3)), "an unplaced actor keeps its own");
        assert_eq!(blocks.len(), 2);
    }

    /// #7340 -- the spawn job picked package 1 before the reference was stamped, so it could not see the
    /// reference's live block for it and installed 1 as running (which the block exempts). The adoption undoes
    /// that install so the next pass reselects under the block; a pick the reference does not block is kept.
    #[test]
    fn a_spawn_pick_the_references_block_forbids_is_undone_at_the_stamp() {
        use crate::components::AmbientPackageRuntime;
        let runtime = |active| AmbientPackageRuntime {
            package_candidates: vec![1, 2],
            active_package_form_id: active,
            actor_form_id: 0,
            last_evaluated_game_minute: Some(5),
            suspended_package: None,
        };
        for (blocked_earlier, expect) in [(true, None), (false, Some(1))] {
            let (mut world, actor) = world_at(1, 9.0);
            world.register::<AmbientPackageRuntime>();
            let placed = reference(&mut world, 0x1234);
            if blocked_earlier {
                let earlier = now_hours(&world) - 5.0;
                world.resource_mut::<PackageDayBlocks>().0.insert((BlockOwner::Reference(placed), 1), earlier);
            }
            note_selected(&world, actor, PKDT_ONCE_PER_DAY, 1);
            world.insert(actor, runtime(Some(1)));
            world.insert(actor, FormIdComponent(placed));
            adopt_entity_day_blocks(&world, actor);
            let after = world.get::<AmbientPackageRuntime>(actor).unwrap().clone();
            assert_eq!(after.active_package_form_id, expect, "blocked earlier: {blocked_earlier}");
            assert_eq!(after.last_evaluated_game_minute.is_none(), expect.is_none(), "a reselect is forced only when undone");
        }
    }
}
