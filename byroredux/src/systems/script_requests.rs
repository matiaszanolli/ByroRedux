//! M47.3 — the app's half of the ObScript commands that hand it a request: `UseWeapon`, `ResetInventory`,
//! `SetPCSleepHours`, `PlayMusic` and `EssentialDeathReload`. (`PushActorAway` and `ForceFlee` have their
//! own systems, [`super::knockdown`] and [`super::flee`].)

use super::locomotion::facing;
use byroredux_core::animation::AnimationPlayer;
use byroredux_core::ecs::components::{ActorVitals, Dead, GlobalTransform, Inventory, ItemInstanceId, Transform};
use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::Component;
use byroredux_core::ecs::{EntityId, World};
#[cfg(test)]
use byroredux_core::math::Quat;
use byroredux_plugin::esm::records::ItemKind;
use byroredux_scripting::obscript_more::{PendingSleep, ReloadRequest, ResetInventoryRequest, UseWeaponRequest};

// ── UseWeapon ──────────────────────────────────────────────────────────────────────────────────────

/// A `UseWeapon` volley under way. `NOT_SAVED_BY_DESIGN`: it lasts seconds, a save keeps the actor
/// standing.
#[derive(Debug, Clone, Copy)]
pub(crate) struct UseWeaponRun {
    request: UseWeaponRequest,
    cooldown: f32,
    /// Seconds spent unable to use the weapon (the target out of reach or out of sight).
    waited: f32,
    /// Shots fired in the current volley, for the package's pause between volleys (AIP-UW-005).
    volley_fired: u32,
    /// The crouched reload pose held through the current pause (AIP-UW-006), with the animation to hand back.
    crouch: Option<CrouchReload>,
}

/// AIP-UW-006 — the crouched (sneak) reload pose parked on the actor for the pause between volleys, and the
/// playback state to hand back when the pause ends.
///
/// The pause is this runtime's reload: a volley performs a burst, then the actor waits the `PKW3` pause.
/// Auto fire, whose burst is a clip, gives the actor no pause to crouch through.
#[derive(Debug, Clone, Copy)]
struct CrouchReload {
    /// The reload clip the actor is holding.
    handle: u32,
    /// The player's `(clip, speed, local_time)` before the pose, or `None` when the actor had no player (the
    /// pose is then the actor's only animation while it holds and is removed afterwards).
    previous: Option<(u32, f32, f32)>,
}

/// How long a volley waits for a shot it cannot take before the actor gives up.
const PATIENCE_SECS: f32 = 10.0;

impl Component for UseWeaponRun {
    type Storage = SparseSetStorage<Self>;
}

/// `UseWeapon`: the actor turns to its target and uses the weapon on it `shots` times — a ranged weapon
/// launches its projectile at the target's centre, a melee one strikes while the target is within reach.
/// A UseWeapon *package* adds [`UseWeaponOptions`]: a pause after each volley (AIP-UW-005), Always Hit
/// (AIP-UW-004), Hold Fire When Blocked (AIP-UW-003) and Crouch To Reload (AIP-UW-006); a request with target
/// 0 fires along the actor's facing (AIP-UW-007). Where to stand and the target's place are the package
/// system's gates.
pub(crate) fn use_weapon_system(world: &World, dt: f32) {
    // Start the volleys the scripts asked for.
    let asked = super::take_requests::<UseWeaponRequest>(world);
    if !asked.is_empty() {
        if let Some(mut runs) = world.query_mut::<UseWeaponRun>() {
            for (actor, request) in asked {
                log::info!("UseWeapon: actor {actor} uses {:08X} on {:08X} x{}", request.weapon, request.target, request.shots);
                // #8109 — a volley paused mid-reload still owes the actor its animation.
                let crouch = runs.get(actor).and_then(|run| run.crouch);
                runs.insert(actor, UseWeaponRun { request, cooldown: 0.0, waited: 0.0, volley_fired: 0, crouch });
            }
        } else {
            log::warn!("UseWeapon: the volley storage is not registered");
        }
    }
    let runs: Vec<(EntityId, UseWeaponRun)> = match world.query::<UseWeaponRun>() {
        Some(runs) if !runs.is_empty() => runs.iter().map(|(actor, run)| (actor, *run)).collect(),
        _ => return,
    };
    let Some(index) = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()) else {
        return;
    };
    // Unconscious / bleeding out / knocked down or fleeing / `SetActorsAI 0`: collected before the loop
    // takes its own queries (#5017). The volley survives a package handover (`clear_ambient_behavior`
    // leaves it), so it must be stopped here too (#6467).
    let mut incapacitated = Vec::new();
    byroredux_scripting::collect_unconscious(world, &mut incapacitated);
    for (actor, run) in runs {
        if incapacitated.contains(&actor) {
            log::info!("UseWeapon: actor {actor} is incapacitated; the volley ends");
            end_run(world, actor);
            continue;
        }
        // Target 0 is a package with no `PTD2`: fire along the actor's own facing (AIP-UW-007).
        let along_facing = run.request.target == 0;
        let options = run.request.options;
        let target = if along_facing {
            None
        } else {
            byroredux_scripting::condition::resolve_entity_by_global_form_id(world, run.request.target)
        };
        let actor_form = byroredux_scripting::obscript_state::reference_form(world, actor);
        let alive = |entity: EntityId| world.get::<ActorVitals>(entity).is_none() || !world.has::<Dead>(entity);
        let (true, Some(actor_form)) = (along_facing || target.is_some(), actor_form) else {
            log::warn!("UseWeapon: actor {actor} stops: target {:08X} resolved {target:?}, actor reference {actor_form:?}", run.request.target);
            end_run(world, actor);
            continue;
        };
        if !alive(actor) || target.is_some_and(|target| !alive(target)) || run.request.shots == 0 {
            end_run(world, actor);
            continue;
        }
        let Some(from) = world.get::<GlobalTransform>(actor).map(|t| t.translation) else {
            end_run(world, actor);
            continue;
        };
        // Face the target; with none, the actor keeps its facing.
        let to = match target {
            Some(target) => {
                let Some(to) = world.get::<GlobalTransform>(target).map(|t| t.translation) else {
                    end_run(world, actor);
                    continue;
                };
                if let Some(mut transforms) = world.query_mut::<Transform>()
                    && let Some(transform) = transforms.get_mut(actor) {
                        transform.rotation = facing(to.x - from.x, to.z - from.z);
                    }
                to
            }
            None => from,
        };
        let cooldown = run.cooldown - dt;
        if cooldown > 0.0 {
            store_run(world, actor, UseWeaponRun { cooldown, ..run });
            continue;
        }
        // AIP-UW-006: the pause is over, so the crouched reload pose hands the actor's animation back before
        // the next volley.
        let run = UseWeaponRun { crouch: stand_from_reload(world, actor, run.crouch), ..run };
        // AIP-UW-003: Hold Fire When Blocked waits, without giving up, while a movable object is in the
        // line of fire.
        if options.hold_fire_when_blocked && target.is_some_and(|target| crate::systems::movable_object_blocks_fire(world, actor, target)) {
            store_run(world, actor, UseWeaponRun { cooldown: 0.0, ..run });
            continue;
        }
        let weapon = index.items.get(&run.request.weapon).map(|item| &item.kind);
        // #7234 — the hit carries the fired weapon's Resist Normal Weapons flag, as a wielded weapon's does.
        let ignores_resistance = crate::combat::item_ignores_resistance(weapon);
        let fired = match weapon {
            Some(ItemKind::Weapon { ammo_form, .. }) if *ammo_form != 0 => {
                let launch = |aim_at: u32| {
                    if let Some(mut pending) = world.try_resource_mut::<byroredux_scripting::PendingProjectileLaunches>() {
                        pending.0.push(byroredux_scripting::projectile_requests::ProjectileLaunch { source: actor_form, weapon: run.request.weapon, ammo: 0, aim_at, harmless: run.request.harmless });
                    }
                };
                let land = |target: EntityId, weapon_damage: f32, ammo_damage: f32| {
                    if let Some(mut pending) = world.try_resource_mut::<byroredux_scripting::PendingTrapHits>() {
                        pending.0.push(byroredux_scripting::TrapHit {
                            target, trap: actor,
                            damage: if run.request.harmless { 0.0 } else { weapon_damage + ammo_damage.max(0.0) },
                            physical: (!run.request.harmless).then_some(byroredux_scripting::events::PhysicalHit::from_attacker(weapon_damage)),
                            sneak_attack: false, arrow: false, ignores_resistance,
                        });
                    }
                };
                match target {
                    // AIP-UW-007: no target, the shot goes along the facing and lands on nothing.
                    None => {
                        if crate::systems::projectiles::resolve_shot(&index, run.request.weapon, 0).is_ok() {
                            launch(0);
                        }
                        true
                    }
                    // AIP-UW-004: Always Hit lands the weapon's and ammunition's damage on the target, whatever
                    // stands in the way. A weapon whose records give no damage to land falls through to the
                    // ordinary shot.
                    Some(target) if options.always_hit && crate::systems::projectiles::resolve_ammunition(&index, run.request.weapon, 0).is_ok() => {
                        if let Ok((weapon_damage, ammo_damage, ..)) = crate::systems::projectiles::resolve_ammunition(&index, run.request.weapon, 0) {
                            land(target, weapon_damage, ammo_damage);
                        }
                        true
                    }
                    Some(_) if crate::systems::projectiles::resolve_shot(&index, run.request.weapon, 0).is_ok() => {
                        launch(run.request.target);
                        true
                    }
                    Some(target) => {
                        if let Ok((weapon_damage, ammo_damage, ..)) = crate::systems::projectiles::resolve_ammunition(&index, run.request.weapon, 0) {
                            // A gun whose records name no projectile (Fallout's WEAP carries the PROJ, which is not
                            // decoded yet): the shot lands, for the weapon's and the ammunition's damage, when the
                            // target is in sight.
                            let clear = crate::detection::has_line_of_sight(world, actor, target);
                            if clear {
                                land(target, weapon_damage, ammo_damage);
                            }
                            clear
                        } else {
                            false
                        }
                    }
                }
            }
            // A melee weapon strikes only what is within its reach; Always Hit strikes whatever the reach, and
            // with no target the swing meets air.
            Some(ItemKind::Weapon { damage, .. }) => {
                let reach = crate::combat::attack_reach_bu(world, actor);
                let near = target.is_none() || options.always_hit || from.distance(to) <= reach;
                if let (true, Some(target)) = (near, target)
                    && let Some(mut pending) = world.try_resource_mut::<byroredux_scripting::PendingTrapHits>() {
                        pending.0.push(byroredux_scripting::TrapHit {
                            target, trap: actor,
                            damage: if run.request.harmless { 0.0 } else { *damage as f32 },
                            physical: (!run.request.harmless).then_some(byroredux_scripting::events::PhysicalHit::from_attacker(*damage as f32)),
                            sneak_attack: false, arrow: false, ignores_resistance,
                        });
                    }
                near
            }
            _ => {
                log::warn!("UseWeapon: {:08X} is not a weapon; actor {actor} stops", run.request.weapon);
                end_run(world, actor);
                continue;
            }
        };
        if fired {
            log::debug!("UseWeapon: actor {actor} fires {:08X} at {:08X} ({} left)", run.request.weapon, run.request.target, run.request.shots - 1);
        }
        let waited = if fired { 0.0 } else { run.waited + dt };
        if waited >= PATIENCE_SECS {
            log::info!("UseWeapon: actor {actor} cannot reach {:08X} and gives up", run.request.target);
            end_run(world, actor);
            continue;
        }
        let remaining = if fired { run.request.shots - 1 } else { run.request.shots };
        let interval = crate::combat::attack_cooldown_seconds(world, actor).max(0.1);
        // AIP-UW-005: after a full volley the actor waits the package's pause (never less than the weapon's own
        // interval), then starts the next.
        let in_volley = if fired { run.volley_fired + 1 } else { run.volley_fired };
        let volley_done = fired && options.volley_shots > 0 && in_volley >= options.volley_shots;
        let (cooldown, volley_fired) = if volley_done {
            (interval.max(options.pause_secs), 0)
        } else {
            (interval, in_volley)
        };
        // AIP-UW-006: the pause is the reload, so the actor takes its crouched pose through it.
        let crouch = if volley_done && options.crouch_to_reload {
            crouch_to_reload(world, actor, weapon, run.crouch).or(run.crouch)
        } else {
            run.crouch
        };
        store_run(world, actor, UseWeaponRun { request: UseWeaponRequest { shots: remaining, ..run.request }, cooldown, waited, volley_fired, crouch });
        if remaining == 0 {
            end_run(world, actor);
        }
    }
}

/// AIP-UW-006 — park the actor on its crouched (sneak) reload pose for the pause between volleys. `None`
/// when the weapon's animation class ships no reload clip, the archive provider resolved none for this cell,
/// or the actor has no animation storage: the pose is presentation, never a gate on firing. `held` is the
/// pose still owed from an earlier pause: an actor back on that clip hands the same animation on (#8109).
fn crouch_to_reload(world: &World, actor: EntityId, weapon: Option<&ItemKind>, held: Option<CrouchReload>) -> Option<CrouchReload> {
    let ItemKind::Weapon { anim_type, .. } = weapon? else {
        return None;
    };
    let handle = world.try_resource::<crate::components::SneakReloadClips>()?.0.get(anim_type)?.0;
    let mut players = world.query_mut::<AnimationPlayer>()?;
    let current = players
        .get(actor)
        .map(|player| (player.clip_handle, player.speed, player.local_time, player.root_entity));
    let mut pose = AnimationPlayer::new(handle);
    if let Some(root) = current.and_then(|(_, _, _, root)| root) {
        pose = pose.with_root(root);
    }
    let previous = match held {
        Some(held) if current.is_some_and(|(clip, ..)| clip == held.handle) => held.previous,
        _ => current.map(|(clip, speed, local_time, _)| (clip, speed, local_time)),
    };
    match players.get_mut(actor) {
        Some(player) => *player = pose,
        None => {
            players.insert(actor, pose);
        }
    }
    Some(CrouchReload { handle, previous })
}

/// Hand the actor back the animation it held before the crouched reload pose, if it still holds that pose. A
/// player given something else meanwhile (a walk clip, a scripted idle) is left alone, and the record is kept:
/// that writer hands back the reload pose it found (#8109).
fn stand_from_reload(world: &World, actor: EntityId, crouch: Option<CrouchReload>) -> Option<CrouchReload> {
    let crouch = crouch?;
    let mut players = world.query_mut::<AnimationPlayer>()?;
    let (clip_handle, root) = players
        .get(actor)
        .map(|player| (player.clip_handle, player.root_entity))?;
    if clip_handle != crouch.handle {
        return Some(crouch);
    }
    match crouch.previous {
        Some((clip, speed, local_time)) => {
            let mut back = AnimationPlayer::new(clip);
            back.root_entity = root;
            back.speed = speed;
            back.local_time = local_time;
            back.prev_time = local_time;
            if let Some(player) = players.get_mut(actor) {
                *player = back;
            }
        }
        None => {
            players.remove(actor);
        }
    }
    None
}

fn store_run(world: &World, actor: EntityId, run: UseWeaponRun) {
    if let Some(mut runs) = world.query_mut::<UseWeaponRun>() {
        runs.insert(actor, run);
    }
}

/// Drop `actor`'s volley. Every removal goes through here (#8109).
pub(crate) fn end_run(world: &World, actor: EntityId) {
    // AIP-UW-006: a volley that ends mid-pause gives the actor its animation back.
    let crouch = world.get::<UseWeaponRun>(actor).and_then(|run| run.crouch);
    stand_from_reload(world, actor, crouch);
    if let Some(mut runs) = world.query_mut::<UseWeaponRun>() {
        runs.remove(actor);
    }
}

// ── ResetInventory ─────────────────────────────────────────────────────────────────────────────────

/// `ResetInventory`: "all previously added, removed, or calculated objects will be lost" — a container
/// goes back to what its `CONT` record authors (leveled lists drawn afresh at the player's level). An
/// actor's carried stacks are tied to its equipment slots, which a reset would orphan, so an actor is
/// left as it is.
pub(crate) fn reset_inventory_system(world: &World, _dt: f32) {
    let asked: Vec<EntityId> = super::take_requests::<ResetInventoryRequest>(world).into_iter().map(|(entity, _)| entity).collect();
    if asked.is_empty() {
        return;
    }
    let Some(index) = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()) else {
        return;
    };
    for entity in asked {
        let base = world.get::<byroredux_scripting::SceneAliasCandidate>(entity).map(|candidate| candidate.base_form_id);
        let authored = base.and_then(|base| crate::cell_loader::references::authored_container_inventory(world, base, &index));
        match authored {
            Some(fresh) => {
                let replaced = replace_inventory(world, entity, fresh);
                release_instances(world, &replaced);
                log::info!("ResetInventory: container {entity} is back to its record");
            }
            None => log::warn!("ResetInventory: {entity} is not a container with a record; left as it is"),
        }
    }
}

/// Swap `entity`'s [`Inventory`] for `fresh`, handing back the stacks it held (empty when it had none).
fn replace_inventory(world: &World, entity: EntityId, fresh: Inventory) -> Vec<ItemInstanceId> {
    let Some(mut inventories) = world.query_mut::<Inventory>() else {
        return Vec::new();
    };
    let instances = inventories.get(entity).map(|old| old.items.iter().filter_map(|stack| stack.instance).collect()).unwrap_or_default();
    inventories.insert(entity, fresh);
    instances
}

/// Release the dropped stacks' [`ItemInstancePool`] entries, as consumption does, so a reset does not orphan them.
fn release_instances(world: &World, instances: &[ItemInstanceId]) {
    if instances.is_empty() {
        return;
    }
    if let Some(mut pool) = world.try_resource_mut::<byroredux_core::ecs::resources::ItemInstancePool>() {
        for &instance in instances {
            pool.release(instance);
        }
    }
}

// ── SetPCSleepHours ────────────────────────────────────────────────────────────────────────────────

/// Run the clock for a confirmed player rest request or scripted sleep
/// (`SetPCSleepHours`, also used to serve a jail sentence).
pub(crate) fn sleep_system(world: &World, _dt: f32) {
    if crate::oblivion_rest::step_request(world) {
        return;
    }
    let hours = match world.try_resource_mut::<PendingSleep>() {
        Some(mut pending) if pending.0 > 0.0 => std::mem::take(&mut pending.0),
        _ => return,
    };
    finish_sleep(world, byroredux_scripting::oblivion_skill_use::SleepSource::Scripted, hours, false);
}

/// #7833 — the restore a completed bed sleep gives `sleeper`: Fallout 3's Health in full and every crippled limb healed
/// (`ResetHealth`'s own set), New Vegas's too outside Hardcore Mode. Where the profile has no such row it does nothing, and
/// waiting never gets here.
fn restore_on_waking(world: &World, sleeper: EntityId) {
    let Some(index) = world.try_resource::<crate::components::LoadedCellIndex>().map(|index| index.0.clone()) else {
        return;
    };
    let hardcore = world.try_resource::<byroredux_core::ecs::resources::HardcoreMode>().is_some_and(|mode| mode.enabled);
    if index.character_rules.bed_sleep_restore().restores(hardcore) && byroredux_scripting::obscript_actor_values::reset_health(world, sleeper) {
        log::info!("Bed sleep: Health restored and crippled limbs healed");
    }
}

pub(crate) fn finish_sleep(world: &World, source: byroredux_scripting::oblivion_skill_use::SleepSource, hours: f32, interrupted: bool) {
    if let Some(mut time) = world.try_resource_mut::<crate::components::GameTimeRes>() {
        time.advance_hours(hours);
        let origin = match source {
            byroredux_scripting::oblivion_skill_use::SleepSource::Scripted => "SetPCSleepHours",
            byroredux_scripting::oblivion_skill_use::SleepSource::Bed(_) => "Bed sleep",
        };
        log::info!("{origin}: the clock runs {hours} h to day {} {:.2}", time.day, time.hour);
    }
    // #7833 — a bed sleep that ran to its end gives back what the game's own data says it does.
    if let byroredux_scripting::oblivion_skill_use::SleepSource::Bed(sleeper) = source
        && !interrupted {
            restore_on_waking(world, sleeper);
        }
    // #7052 (OSL-SLP-001) — a sleep that ran to its end is the one event Oblivion's level-up reads, whether a script or
    // the jail bed or the rest menu asked for it.
    if let Some(mut completions) = world.try_resource_mut::<byroredux_scripting::oblivion_skill_use::SleepCompletions>() {
        completions.0.push(byroredux_scripting::oblivion_skill_use::SleepCompleted { hours, source, interrupted });
    }
}

// ── SetActorAlpha ──────────────────────────────────────────────────────────────────────────────────

/// The alpha each actor was last given and the meshes it was written to, so a change is applied once and
/// a return to full opacity takes the override back off. `NOT_SAVED_BY_DESIGN`: rebuilt from the saved
/// ledger value on the first frame.
#[derive(Debug, Default)]
pub(crate) struct ScriptAlphaApplied(std::collections::HashMap<u32, (f32, Vec<EntityId>)>);

impl byroredux_core::ecs::Resource for ScriptAlphaApplied {}

/// `SetActorAlpha <0..1>` (SAA): the meshes of the actor are drawn at that opacity — `AnimatedAlpha`, the
/// sink the renderer reads over the material's own alpha. 1 gives the material back.
pub(crate) fn actor_alpha_system(world: &World, _dt: f32) {
    use byroredux_core::ecs::components::AnimatedAlpha;
    let wanted = byroredux_scripting::obscript_more::actor_alphas(world);
    let applied_forms: Vec<u32> = world.try_resource::<ScriptAlphaApplied>().map(|applied| applied.0.keys().copied().collect()).unwrap_or_default();
    if wanted.is_empty() && applied_forms.is_empty() {
        return;
    }
    for &(form, alpha) in &wanted {
        let Some(entity) = byroredux_scripting::condition::resolve_entity_by_global_form_id(world, form) else { continue };
        let up_to_date = world.try_resource::<ScriptAlphaApplied>().is_some_and(|applied| applied.0.get(&form).is_some_and(|(current, _)| *current == alpha));
        if up_to_date {
            continue;
        }
        let meshes = crate::npc_spawn::loot_appearance::mesh_entities_under(world, entity);
        if let Some(mut alphas) = world.query_mut::<AnimatedAlpha>() {
            for &mesh in &meshes {
                if alpha < 1.0 {
                    alphas.insert(mesh, AnimatedAlpha(alpha));
                } else {
                    alphas.remove(mesh);
                }
            }
        }
        if let Some(mut applied) = world.try_resource_mut::<ScriptAlphaApplied>() {
            if alpha < 1.0 {
                applied.0.insert(form, (alpha, meshes));
            } else {
                applied.0.remove(&form);
            }
        }
    }
}

// ── menus, videos, ExitGame ────────────────────────────────────────────────────────────────────────

/// The screens and videos scripts asked for that the engine has no UI to show, most recent last: a
/// bounded log (`script.requests` prints it) so a request is neither dropped unseen nor queued for ever.
/// `NOT_SAVED_BY_DESIGN`: presentation.
#[derive(Debug, Default)]
pub(crate) struct ScriptRequestLog(pub(crate) std::collections::VecDeque<String>);

impl byroredux_core::ecs::Resource for ScriptRequestLog {}

const REQUEST_LOG_CAP: usize = 64;

/// M48 GUI-EVT-003 — the report line for a script-opened menu nothing presents: the game-facing name
/// the registry's per-game inventory gives it (by code, else by the script function) and its S4
/// state, with the fallback its effect used.
pub(crate) fn script_menu_report(world: &World, menu: &byroredux_scripting::obscript_more::MenuRequest) -> String {
    let named = world.try_resource::<byroredux_core::ecs::resources::MenuRegistry>().and_then(|registry| {
        menu.code
            .and_then(|code| registry.name_for_code(code))
            .or_else(|| menu.function.and_then(|function| registry.table().by_script_function(function)).map(|def| def.name.as_str()))
            .map(str::to_owned)
    });
    let name = named.unwrap_or_else(|| format!("({}: no menu in this game's inventory)", menu.menu));
    let code = menu.code.map(|code| format!(" code {code}")).unwrap_or_default();
    let from = menu.function.map(|function| format!(" from {function}")).unwrap_or_default();
    let fallback = menu.fallback.unwrap_or("recorded");
    format!("menu {name}{code} (S4, {fallback}){from} form {:08X}", menu.form)
}

/// Move the menus (the chargen screens, the casino games ...) scripts asked for into the log
/// (videos, `PlayBink`, are the app's movie player's: `video.rs`), and carry out `ExitGame` — "plays credits and returns the game to the main
/// menu"; there is no main menu, so the game ends through the orderly shutdown.
pub(crate) fn script_ui_request_system(world: &World, _dt: f32) {
    use byroredux_scripting::obscript_more::{ExitGameRequest, PendingMenus};
    let mut lines = Vec::new();
    let menus: Vec<_> = world.try_resource_mut::<PendingMenus>().map(|mut menus| std::mem::take(&mut menus.0)).unwrap_or_default();
    for menu in menus {
        // The character-creation screens have a page (`chargen.rs`), which publishes itself in the
        // registry under its game-facing name; a request whose effect already stood in for the
        // menu (`fallback`) is reported only.
        let chargen = menu.fallback.is_none().then(|| crate::chargen::ChargenScreen::for_request(menu.menu, menu.form)).flatten();
        // `ShowRecipeMenu <category>` from a bench's script opens the crafting page at that bench with that
        // category (CRFT-GATE-001); a request no bench in the loaded cells owns is reported only.
        if menu.menu == "recipes" && menu.fallback.is_none() {
            match crate::crafting::request_category(world, menu.form, menu.source) {
                Ok(()) => log::info!("script request: ShowRecipeMenu {:08X} opens the crafting page", menu.form),
                Err(reason) => lines.push(format!("{} ({reason})", script_menu_report(world, &menu))),
            }
            continue;
        }
        match chargen {
            Some(screen) => {
                // PRD Q4 — a race menu that takes the name (Skyrim, Oblivion) is the RaceSex
                // screen then the Name screen.
                let with_name = screen == crate::chargen::ChargenScreen::RaceSex
                    && world
                        .try_resource::<byroredux_core::ecs::resources::MenuRegistry>()
                        .is_some_and(|registry| crate::chargen::race_menu_has_name(registry.game()));
                if let Some(mut session) = world.try_resource_mut::<crate::chargen::ChargenSession>() {
                    session.request(screen);
                    if with_name {
                        session.request(crate::chargen::ChargenScreen::Name);
                    }
                }
                log::info!("script request: menu {} opens the character-creation page", menu.menu);
            }
            None => lines.push(script_menu_report(world, &menu)),
        }
    }
    if !lines.is_empty()
        && let Some(mut log) = world.try_resource_mut::<ScriptRequestLog>() {
            for line in lines {
                log::info!("script request: {line}");
                if log.0.len() >= REQUEST_LOG_CAP {
                    log.0.pop_front();
                }
                log.0.push_back(line);
            }
        }
    let exit = world.try_resource_mut::<ExitGameRequest>().is_some_and(|mut request| std::mem::take(&mut request.0));
    if exit {
        log::info!("ExitGame: ending the game through the orderly shutdown");
        if let Some(mut quit) = world.try_resource_mut::<crate::app_events::GracefulExitRequested>() {
            quit.0 = true;
        }
    }
}

// ── EssentialDeathReload ───────────────────────────────────────────────────────────────────────────

/// `EssentialDeathReload`: the death-reload — the message was shown when the command ran; the game goes
/// back to the last save, as it does when the player dies.
pub(crate) fn reload_system(world: &World, _dt: f32) {
    let message = match world.try_resource_mut::<ReloadRequest>() {
        Some(mut request) => request.0.take(),
        None => return,
    };
    if let Some(message) = message {
        match crate::save_io::queue_player_save_action(world, crate::save_io::PlayerSaveAction::Quickload) {
            Ok(()) => log::info!("EssentialDeathReload ({message:?}): loading the last save"),
            Err(why) => log::warn!("EssentialDeathReload ({message:?}): {why}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_core::math::Vec3;
    use byroredux_scripting::obscript_more::UseWeaponOptions;

    /// #6467 — a volley under way ends when its shooter is knocked down or fleeing (`AiSuspended`),
    /// held out by `SetActorsAI 0`, or unconscious; it neither turns the actor nor fires again. A
    /// standing shooter keeps its volley.
    #[test]
    fn an_incapacitated_shooter_does_not_keep_its_volley() {
        use byroredux_core::ecs::components::FormIdComponent;
        use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
        use byroredux_plugin::esm::records::{common::CommonItemFields, EsmIndex, ItemRecord};
        use byroredux_scripting::{ActorControlState, AiSuspended};

        const WEAPON: u32 = 0xA1;
        const TARGET: u32 = 0x0001_59E2;
        let mut world = World::new();
        world.register::<UseWeaponRun>();
        world.register::<UseWeaponRequest>();
        world.register::<FormIdComponent>();
        world.register::<GlobalTransform>();
        world.register::<Transform>();
        world.register::<AiSuspended>();
        world.register::<ActorControlState>();
        let mut index = EsmIndex::default();
        index.items.insert(
            WEAPON,
            ItemRecord {
                form_id: WEAPON,
                common: CommonItemFields::default(),
                kind: ItemKind::weapon_stub(3, 30).with_weapon_speed(1.0),
            },
        );
        world.insert_resource(crate::components::LoadedCellIndex(std::sync::Arc::new(index)));
        world.insert_resource(FormIdPool::new());
        let place = |world: &mut World, local: u32, at: Vec3| {
            let id = world.resource_mut::<FormIdPool>().intern(FormIdPair {
                plugin: PluginId::from_filename("FalloutNV.esm"),
                local: LocalFormId(local),
            });
            let entity = world.spawn();
            world.insert(entity, FormIdComponent(id));
            world.insert(entity, Transform::from_translation(at));
            world.insert(entity, GlobalTransform::new(at, Quat::IDENTITY, 1.0));
            entity
        };
        place(&mut world, TARGET, Vec3::new(10.0, 0.0, 0.0));
        let standing = place(&mut world, 0x101, Vec3::ZERO);
        let knocked_down = place(&mut world, 0x102, Vec3::ZERO);
        let unconscious = place(&mut world, 0x103, Vec3::ZERO);
        world.insert(knocked_down, AiSuspended);
        world.insert(unconscious, ActorControlState { unconscious: true, ..Default::default() });
        for actor in [standing, knocked_down, unconscious] {
            world.insert(actor, UseWeaponRequest { weapon: WEAPON, target: TARGET, shots: 5, harmless: false, options: Default::default() });
        }

        use_weapon_system(&world, 0.016);

        assert!(world.has::<UseWeaponRun>(standing), "a standing shooter keeps its volley");
        assert_ne!(world.get::<Transform>(standing).unwrap().rotation, Quat::IDENTITY, "and turns to the target");
        for (name, actor) in [("knocked down", knocked_down), ("unconscious", unconscious)] {
            assert!(!world.has::<UseWeaponRun>(actor), "{name}: the volley ends");
            assert_eq!(world.get::<Transform>(actor).unwrap().rotation, Quat::IDENTITY, "{name}: no turning to the target");
        }
    }

    /// A world for the UseWeapon package options: one melee weapon, a target at `target_at`, and an actor at
    /// the origin whose request carries `options` (`target` 0 asks to fire along the facing).
    fn volley_world(target_at: Vec3, target: u32, shots: u32, options: UseWeaponOptions) -> (World, EntityId) {
        use byroredux_core::ecs::components::FormIdComponent;
        use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
        use byroredux_plugin::esm::records::{common::CommonItemFields, EsmIndex, ItemRecord};

        const WEAPON: u32 = 0xA1;
        const TARGET: u32 = 0x0001_59E2;
        let mut world = World::new();
        world.register::<UseWeaponRun>();
        world.register::<UseWeaponRequest>();
        world.register::<FormIdComponent>();
        world.register::<GlobalTransform>();
        world.register::<Transform>();
        world.insert_resource(byroredux_scripting::PendingTrapHits::default());
        let mut index = EsmIndex::default();
        index.items.insert(
            WEAPON,
            ItemRecord { form_id: WEAPON, common: CommonItemFields::default(), kind: ItemKind::weapon_stub(3, 30).with_weapon_speed(1.0) },
        );
        world.insert_resource(crate::components::LoadedCellIndex(std::sync::Arc::new(index)));
        world.insert_resource(FormIdPool::new());
        let place = |world: &mut World, local: u32, at: Vec3| {
            let id = world.resource_mut::<FormIdPool>().intern(FormIdPair { plugin: PluginId::from_filename("FalloutNV.esm"), local: LocalFormId(local) });
            let entity = world.spawn();
            world.insert(entity, FormIdComponent(id));
            world.insert(entity, Transform::from_translation(at));
            world.insert(entity, GlobalTransform::new(at, Quat::IDENTITY, 1.0));
            entity
        };
        place(&mut world, TARGET, target_at);
        let actor = place(&mut world, 0x101, Vec3::ZERO);
        let target = if target == 0 { 0 } else { TARGET };
        world.insert(actor, UseWeaponRequest { weapon: WEAPON, target, shots, harmless: false, options });
        (world, actor)
    }

    fn hits(world: &World) -> usize {
        world.resource::<byroredux_scripting::PendingTrapHits>().0.len()
    }

    /// AIP-UW-005 -- after a full volley the actor waits the package's pause, not just the weapon's interval.
    #[test]
    fn a_full_volley_is_followed_by_the_packages_pause() {
        let near = Vec3::new(10.0, 0.0, 0.0);
        let paused = UseWeaponOptions { volley_shots: 2, pause_secs: 5.0, ..Default::default() };
        let (world, actor) = volley_world(near, 1, 6, paused);
        use_weapon_system(&world, 0.016);
        let first = *world.get::<UseWeaponRun>(actor).unwrap();
        assert_eq!(hits(&world), 1, "the first shot of the volley lands");
        assert!(first.cooldown < 5.0, "mid-volley the wait is the weapon's interval, got {}", first.cooldown);
        assert_eq!(first.volley_fired, 1);
        use_weapon_system(&world, first.cooldown + 0.01);
        let second = *world.get::<UseWeaponRun>(actor).unwrap();
        assert_eq!(hits(&world), 2);
        assert!(second.cooldown >= 5.0, "the volley is done: the pause applies, got {}", second.cooldown);
        assert_eq!(second.volley_fired, 0, "and the next volley starts counting afresh");

        // The same shots with no pause configured keep the weapon's interval throughout.
        let (world, actor) = volley_world(near, 1, 6, UseWeaponOptions { volley_shots: 2, ..Default::default() });
        use_weapon_system(&world, 0.016);
        let cooldown = world.get::<UseWeaponRun>(actor).unwrap().cooldown;
        use_weapon_system(&world, cooldown + 0.01);
        assert!(world.get::<UseWeaponRun>(actor).unwrap().cooldown < 5.0);
    }

    /// AIP-UW-006 -- the pause between volleys is the reload, so the actor holds its crouched reload pose through
    /// it and gets its own animation back before the next volley; without the flag its animation is untouched.
    #[test]
    fn crouch_to_reload_holds_the_pose_through_the_pause() {
        const IDLE: u32 = 7;
        const RELOAD: u32 = 21;
        // The fixture weapon's animation class is 0; the class → clip table is `load_sneak_reload_clips`' job.
        let clips = || crate::components::SneakReloadClips([(0u8, (RELOAD, 1.0))].into_iter().collect());
        let near = Vec3::new(10.0, 0.0, 0.0);
        let crouching = UseWeaponOptions { volley_shots: 2, pause_secs: 5.0, crouch_to_reload: true, ..Default::default() };
        let (mut world, actor) = volley_world(near, 1, 6, crouching);
        world.register::<AnimationPlayer>();
        world.insert_resource(clips());
        let mut idle = AnimationPlayer::new(IDLE);
        idle.local_time = 0.5;
        idle.speed = 1.25;
        world.insert(actor, idle);

        use_weapon_system(&world, 0.016);
        let run = *world.get::<UseWeaponRun>(actor).unwrap();
        assert_eq!(hits(&world), 1);
        assert_eq!(
            world.get::<AnimationPlayer>(actor).unwrap().clip_handle,
            IDLE,
            "mid-volley the actor's animation is its own"
        );
        use_weapon_system(&world, run.cooldown + 0.01);
        let run = *world.get::<UseWeaponRun>(actor).unwrap();
        assert_eq!(hits(&world), 2, "the volley is done");
        assert_eq!(
            world.get::<AnimationPlayer>(actor).unwrap().clip_handle,
            RELOAD,
            "the pause is the reload: the actor holds its crouched pose"
        );
        assert!(run.crouch.is_some(), "and remembers what to hand back");

        use_weapon_system(&world, run.cooldown + 0.01);
        // Copied out, not held: a live guard here would put `AnimationPlayer` ahead of the locks the next
        // `use_weapon_system` call takes, a lock-order cycle under `BYRO_LOCK_ORDER_CHECK`.
        let (clip, local_time, speed) =
            world.get::<AnimationPlayer>(actor).map(|back| (back.clip_handle, back.local_time, back.speed)).unwrap();
        assert_eq!(clip, IDLE, "the next volley has the actor's own animation back");
        assert_eq!((local_time, speed), (0.5, 1.25), "resumed where it left off");
        assert_eq!(hits(&world), 3, "and it fires");

        // Without the flag the same pause leaves the actor's animation alone.
        let plain = UseWeaponOptions { volley_shots: 1, pause_secs: 5.0, ..Default::default() };
        let (mut world, actor) = volley_world(near, 1, 6, plain);
        world.register::<AnimationPlayer>();
        world.insert_resource(clips());
        world.insert(actor, AnimationPlayer::new(IDLE));
        use_weapon_system(&world, 0.016);
        assert_eq!(hits(&world), 1);
        assert_eq!(
            world.get::<AnimationPlayer>(actor).unwrap().clip_handle,
            IDLE,
            "Crouch To Reload unauthored: no crouched pose"
        );
    }

    /// A shooter with `Crouch To Reload`, on its own idle, one volley into the pause.
    fn paused_crouching_shooter() -> (World, EntityId) {
        let crouching = UseWeaponOptions { volley_shots: 1, pause_secs: 5.0, crouch_to_reload: true, ..Default::default() };
        let (mut world, actor) = volley_world(Vec3::new(10.0, 0.0, 0.0), 1, 6, crouching);
        world.register::<AnimationPlayer>();
        world.insert_resource(crate::components::SneakReloadClips([(0u8, (21, 1.0))].into_iter().collect()));
        world.insert(actor, AnimationPlayer::new(7));
        use_weapon_system(&world, 0.016);
        assert_eq!(clip_of(&world, actor), 21, "the pause holds the crouched pose");
        (world, actor)
    }

    fn clip_of(world: &World, actor: EntityId) -> u32 {
        world.get::<AnimationPlayer>(actor).map(|player| player.clip_handle).unwrap()
    }

    /// #8109 -- a package handover in the pause stands the actor up with the run it drops.
    #[test]
    fn a_handover_in_the_reload_pause_hands_the_animation_back() {
        let (mut world, actor) = paused_crouching_shooter();
        world.register::<byroredux_core::ecs::components::UseWeaponPackageStarted>();
        world.insert(actor, byroredux_core::ecs::components::UseWeaponPackageStarted);
        crate::npc_spawn::ai_package::clear_ambient_behavior(&world, actor);
        assert!(!world.has::<UseWeaponRun>(actor));
        assert_eq!(clip_of(&world, actor), 7);
    }

    /// #8109 -- a new volley over a paused one, and a writer that borrows the player across the pause's end
    /// and hands the pose back, both keep the animation the actor is owed.
    #[test]
    fn a_reload_pose_record_survives_a_new_volley_and_a_borrowed_player() {
        let (mut world, actor) = paused_crouching_shooter();
        let request = world.get::<UseWeaponRun>(actor).unwrap().request;
        world.insert(actor, request);
        use_weapon_system(&world, 0.016);
        use_weapon_system(&world, 5.01);
        world.resource_mut::<byroredux_scripting::PendingTrapHits>().0.clear();
        let owed = world.get::<UseWeaponRun>(actor).unwrap().crouch.unwrap().previous.map(|(clip, ..)| clip);
        assert_eq!(owed, Some(7), "never the reload pose itself");

        // Another clip holds the player as the pause ends, then hands the reload pose back.
        let (mut world, actor) = paused_crouching_shooter();
        world.get_mut::<UseWeaponRun>(actor).unwrap().request.options.crouch_to_reload = false;
        world.get_mut::<AnimationPlayer>(actor).unwrap().clip_handle = 9;
        use_weapon_system(&world, 5.01);
        world.get_mut::<AnimationPlayer>(actor).unwrap().clip_handle = 21;
        use_weapon_system(&world, 5.01);
        assert_eq!(clip_of(&world, actor), 7, "the record outlived the borrow");
    }

    /// #7234 -- a script's UseWeapon strike carries the fired weapon's Resist Normal Weapons flag, as a wielded weapon's
    /// hit does; an ordinary weapon's strike does not.
    #[test]
    fn a_use_weapon_strike_carries_the_weapons_resistance_flag() {
        for silver in [false, true] {
            let near = Vec3::new(10.0, 0.0, 0.0);
            let (world, _) = volley_world(near, 1, 3, UseWeaponOptions::default());
            if silver {
                use byroredux_plugin::esm::records::{common::CommonItemFields, EsmIndex, ItemRecord};
                let mut kind = ItemKind::weapon_stub(3, 30).with_weapon_speed(1.0);
                if let ItemKind::Weapon { ignores_normal_resistance, .. } = &mut kind {
                    *ignores_normal_resistance = true;
                }
                let mut index = EsmIndex::default();
                index.items.insert(0xA1, ItemRecord { form_id: 0xA1, common: CommonItemFields::default(), kind });
                world.resource_mut::<crate::components::LoadedCellIndex>().0 = std::sync::Arc::new(index);
            }
            use_weapon_system(&world, 0.016);
            let pending = world.resource::<byroredux_scripting::PendingTrapHits>();
            assert_eq!(pending.0.len(), 1, "the strike lands");
            assert_eq!(pending.0[0].ignores_resistance, silver);
        }
    }

    /// AIP-UW-004 -- Always Hit lands the shot on a target out of the weapon's reach; without it the shot misses.
    #[test]
    fn always_hit_lands_on_a_target_out_of_reach() {
        let far = Vec3::new(5000.0, 0.0, 0.0);
        let (world, _) = volley_world(far, 1, 3, UseWeaponOptions::default());
        use_weapon_system(&world, 0.016);
        assert_eq!(hits(&world), 0, "a melee weapon cannot reach 5000 units");

        let (world, actor) = volley_world(far, 1, 3, UseWeaponOptions { always_hit: true, ..Default::default() });
        use_weapon_system(&world, 0.016);
        assert_eq!(hits(&world), 1, "Always Hit resolves as a hit on the package target");
        assert_eq!(world.get::<UseWeaponRun>(actor).unwrap().request.shots, 2);
    }

    /// AIP-UW-007 -- a request with no target fires along the facing: it runs, spends its shots, hits nothing and
    /// leaves the actor's facing alone.
    #[test]
    fn a_request_with_no_target_fires_along_the_actors_facing() {
        let (world, actor) = volley_world(Vec3::new(10.0, 0.0, 0.0), 0, 3, UseWeaponOptions::default());
        use_weapon_system(&world, 0.016);
        let run = *world.get::<UseWeaponRun>(actor).expect("the volley keeps running with no target");
        assert_eq!(run.request.shots, 2, "the shot was spent");
        assert_eq!(hits(&world), 0, "on nothing");
        assert_eq!(world.get::<Transform>(actor).unwrap().rotation, Quat::IDENTITY, "the actor does not turn");
    }

    /// AIP-UW-003 -- Hold Fire When Blocked waits, without spending shots or giving up, while a movable object
    /// is in the line of fire, and fires once it is gone. A fixed wall in the way does not hold fire.
    #[test]
    fn hold_fire_when_blocked_waits_for_a_movable_object_to_clear() {
        use byroredux_physics::PhysicsWorld;
        let near = Vec3::new(40.0, 0.0, 0.0);
        let options = UseWeaponOptions { hold_fire_when_blocked: true, ..Default::default() };
        let (mut world, actor) = volley_world(near, 1, 3, options);
        let centre = Vec3::Y * crate::npc_spawn::FALLBACK_ACTOR_CAPSULE_CENTRE_HEIGHT;
        let mut physics = PhysicsWorld::new();
        // A box between the shooter and the target, made movable (the bin crate cannot name rapier's builders).
        let crate_body = physics.spawn_fixed_cuboid(Vec3::new(4.0, 40.0, 40.0), centre + Vec3::new(20.0, 0.0, 0.0));
        physics.set_motion_type(crate_body, byroredux_core::ecs::components::MotionType::Dynamic, false);
        physics.update_query_pipeline();
        world.insert_resource(physics);

        for _ in 0..5 {
            use_weapon_system(&world, 1.0);
        }
        assert_eq!(hits(&world), 0, "a crate stands in the line of fire");
        let run = *world.get::<UseWeaponRun>(actor).expect("holding fire does not end the volley");
        assert_eq!(run.request.shots, 3, "and spends no shot");

        // The crate is gone.
        {
            let mut physics = world.resource_mut::<PhysicsWorld>();
            assert!(physics.remove_body(crate_body));
            physics.update_query_pipeline();
        }
        use_weapon_system(&world, 1.0);
        assert_eq!(hits(&world), 1, "the line is clear: the shot is taken");
    }

    /// #7013 — a ragdolled target is dynamic bodies on its bone entities, not on the target entity. Each
    /// is owner-marked to the target (#6255), and none of them is a movable object in the target's own line
    /// of fire: the shot is taken. The same body owned by nobody is a crate, and holds fire.
    #[test]
    fn a_ragdolled_targets_own_bodies_do_not_hold_fire() {
        use byroredux_core::ecs::components::FormIdComponent;
        use byroredux_physics::{ActorColliderOwner, PhysicsWorld, RapierHandles};
        let near = Vec3::new(40.0, 0.0, 0.0);
        let centre = Vec3::Y * crate::npc_spawn::FALLBACK_ACTOR_CAPSULE_CENTRE_HEIGHT;
        let run = |owned: bool| {
            let options = UseWeaponOptions { hold_fire_when_blocked: true, ..Default::default() };
            let (mut world, actor) = volley_world(near, 1, 3, options);
            let target = world
                .query::<FormIdComponent>()
                .unwrap()
                .iter()
                .map(|(entity, _)| entity)
                .find(|entity| *entity != actor)
                .unwrap();
            // A torso body across the target's sight point, a bone entity's, made dynamic like a ragdoll's.
            let mut physics = PhysicsWorld::new();
            let handles = physics.spawn_fixed_cuboid_handles(Vec3::new(10.0, 20.0, 10.0), near + centre);
            physics.set_motion_type(handles.body, byroredux_core::ecs::components::MotionType::Dynamic, false);
            physics.update_query_pipeline();
            world.insert_resource(physics);
            world.register::<RapierHandles>();
            world.register::<ActorColliderOwner>();
            let bone = world.spawn();
            world.insert(bone, handles);
            if owned {
                world.insert(bone, ActorColliderOwner(target));
            }
            use_weapon_system(&world, 1.0);
            hits(&world)
        };
        assert_eq!(run(false), 0, "fixture: an unowned dynamic body in the way holds fire");
        assert_eq!(run(true), 1, "the target's own ragdoll body does not block its own shot (#7013)");
    }

    #[test]
    fn facing_points_the_forward_axis_at_the_target() {
        for (dx, dz) in [(1.0f32, 0.0f32), (0.0, 1.0), (-3.0, 4.0), (0.0, -2.0)] {
            let forward = facing(dx, dz) * -Vec3::Z;
            let want = Vec3::new(dx, 0.0, dz).normalize();
            assert!((forward - want).length() < 1e-5, "({dx},{dz}) -> {forward:?}");
        }
    }

    /// #6269 — a reset drops the old stacks, so their pool entries go back to the pool with them.
    #[test]
    fn resetting_an_inventory_releases_the_dropped_stacks_instances() {
        use byroredux_core::ecs::components::ItemStack;
        use byroredux_core::ecs::resources::{ItemInstance, ItemInstancePool};
        let mut world = World::new();
        let mut pool = ItemInstancePool::new();
        let kept = pool.allocate(ItemInstance::default());
        world.insert_resource(pool);
        let container = world.spawn();
        let mut old = Inventory::new();
        let mut instanced = ItemStack::new(0x10, 1);
        instanced.instance = Some(kept);
        old.push(instanced);
        old.push(ItemStack::new(0x11, 3));
        world.insert(container, old);
        let mut fresh = Inventory::new();
        fresh.push(ItemStack::new(0x12, 1));

        let dropped = replace_inventory(&world, container, fresh);
        release_instances(&world, &dropped);

        assert_eq!(dropped, vec![kept]);
        assert_eq!(world.resource::<ItemInstancePool>().live_count(), 0);
        let now = world.get::<Inventory>(container).unwrap();
        assert_eq!(now.items.len(), 1);
        assert_eq!(now.items[0].base_form_id, 0x12);
    }

    /// #6226 / MUS-SCR — the scripted layer ends where a cell is left: both teardown choke points
    /// end it.
    #[test]
    fn leaving_a_cell_ends_the_scripted_music() {
        let source = include_str!("../cell_loader/transition.rs");
        for teardown in ["pub fn unload_current_interior(", "pub(crate) fn clear_current_exterior_identity("] {
            let body = source.split_once(teardown).and_then(|(_, rest)| rest.split_once("\n}\n")).map(|(body, _)| body).unwrap();
            assert!(body.contains("crate::music::end_script_layer(world)"), "{teardown} must end the scripted music");
        }
    }
}

#[cfg(test)]
mod script_menu_tests {
    use super::*;
    use byroredux_core::ecs::resources::menu_registry::{MenuGame, MenuRegistry};
    use byroredux_scripting::obscript_more::MenuRequest;

    /// M48 GUI-EVT-003 — a script-opened menu nothing presents is reported under the game-facing
    /// name the per-game inventory gives it: by code on a coded game, by script function on a
    /// name-addressed one, with the fallback its effect already used.
    #[test]
    fn script_opened_menus_report_their_game_facing_name() {
        let mut world = World::new();
        world.insert_resource(MenuRegistry::new(MenuGame::Fallout3NV));
        let roulette = MenuRequest::coded("roulette", Some(1082), 0x0001_2345);
        let line = script_menu_report(&world, &roulette);
        assert!(line.starts_with("menu ") && line.contains("code 1082 (S4, recorded)") && line.ends_with("form 00012345"), "{line}");
        assert!(!line.contains("roulette"), "the game's name, not the engine's label: {line}");
        let subtitles = MenuRequest::coded("dialog subtitles", None, 0);
        assert!(script_menu_report(&world, &subtitles).contains("(dialog subtitles: no menu in this game's inventory)"));

        // Fallout 4's appearance modes have no surface (GUI-PAGE-003): reported under the game's
        // race menu, with the reason.
        world.insert_resource(MenuRegistry::new(MenuGame::Fallout4));
        let appearance = MenuRequest {
            menu: "appearance",
            code: None,
            function: Some("ShowRaceMenu"),
            form: 3,
            fallback: Some("no appearance editor until the slider milestone (GUI-NG-005)"),
            source: 0,
        };
        assert_eq!(
            script_menu_report(&world, &appearance),
            "menu LooksMenu (S4, no appearance editor until the slider milestone (GUI-NG-005)) from ShowRaceMenu form 00000003"
        );
    }
}
