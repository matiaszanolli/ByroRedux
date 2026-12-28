//! The player's attack animation during VATS playback (VATS-PLAY-010).
//!
//! A FO3 / FNV weapon names its attack by its animation type (the clip prefix) and its `DNAM` "Attack
//! Animation" group, whose values are the GECK *AnimGroups* indices. The clip is
//! `meshes\characters\_male\<prefix><group>.kf`; melee groups ship only `_a` / `_b` variants, and `_a` is taken.
//! A record that names no group (`DEFAULT`) plays AttackRight: no source states what the original engine picks
//! for it, so that is this engine's choice (`docs/engine/vats.md`, VATS-PLAY-010).
//!
//! Playback lands one attack at a time (`systems::vats`); [`vats_attack_anim_system`] gives the player's body to
//! that attack's clip, gives it back when playback ends, and keeps the player's animation clock running while
//! the world is slowed or stopped.

use byroredux_core::animation::{AnimationClipRegistry, AnimationPlayer};
use byroredux_core::ecs::components::EquippedWeapon;
use byroredux_core::ecs::{EntityId, World};
use byroredux_plugin::esm::records::{ItemKind, WeaponAttack};

use crate::cell_loader::LoadedCellIndex;
use crate::components::{
    ActiveAttackTake, ActorTime, ActorTimeOverrides, VatsAttackClip, VatsAttackClips, VatsAttackTake,
    VatsClock, VatsMode, VatsState,
};
use crate::systems::PlayerEntity;

/// `wbWeaponAnimTypeEnum` hand-to-hand: also what an actor with no weapon attacks with.
const HAND_TO_HAND: u8 = 0;

/// The clip-name prefix of a weapon animation type (xEdit `wbWeaponAnimTypeEnum`). Every (type, group) pair a
/// vanilla FNV ranged or melee weapon authors resolves to a shipped clip under these. The crouched reload
/// clips reuse the same class prefixes (`npc_spawn::load_sneak_reload_clips`, AIP-UW-006).
pub(crate) fn attack_prefix(anim_type: u8) -> Option<&'static str> {
    Some(match anim_type {
        0 => "h2h",
        1 => "1hm",
        2 => "2hm",
        3 | 4 => "1hp",
        5 | 7 => "2hr",
        6 => "2ha",
        8 => "2hh",
        9 => "2hl",
        10 | 13 => "1gt",
        11 => "1lm",
        12 => "1md",
        _ => return None,
    })
}

/// The clip-name part of an attack animation group (xEdit `DNAM` "Attack Animation"; GECK *AnimGroups*).
fn attack_group(group: u8) -> Option<&'static str> {
    Some(match group {
        26 => "attackleft",
        // 32 is AttackRight, also what `DEFAULT` plays.
        32 | WeaponAttack::DEFAULT_ANIMATION => "attackright",
        38 => "attack3",
        44 => "attack4",
        50 => "attack5",
        56 => "attack6",
        62 => "attack7",
        68 => "attack8",
        74 => "attackloop",
        80 => "attackspin",
        86 => "attackspin2",
        102 => "placemine",
        108 => "placemine2",
        114 => "attackthrow",
        120 => "attackthrow2",
        126 => "attackthrow3",
        132 => "attackthrow4",
        138 => "attackthrow5",
        144 => "attack9",
        150 => "attackthrow6",
        156 => "attackthrow7",
        162 => "attackthrow8",
        _ => return None,
    })
}

/// The archive paths an attack's clip may be at, in preference order.
fn attack_clip_paths((anim_type, group): (u8, u8)) -> Vec<String> {
    let (Some(prefix), Some(group)) = (attack_prefix(anim_type), attack_group(group)) else {
        return Vec::new();
    };
    ["", "_a"]
        .iter()
        .map(|variant| format!(r"meshes\characters\_male\{prefix}{group}{variant}.kf"))
        .collect()
}

/// The (animation type, attack group) of the player's weapon; unarmed with none equipped. `None` when the
/// equipped weapon's record carries no decoded attack data.
fn player_attack_key(world: &World, player: EntityId) -> Option<(u8, u8)> {
    let Some(base) = world
        .get::<EquippedWeapon>(player)
        .map(|weapon| weapon.base_form_id)
    else {
        return Some((HAND_TO_HAND, WeaponAttack::DEFAULT_ANIMATION));
    };
    let index = world.try_resource::<LoadedCellIndex>()?;
    match &index.items.get(&base)?.kind {
        ItemKind::Weapon {
            anim_type,
            attack: Some(attack),
            ..
        } => Some((*anim_type, attack.animation)),
        _ => None,
    }
}

/// The attack key that still needs its clip looked up: only while a VATS mode is up, so the clip is resident by
/// the time a queue is confirmed. Playback holds its next attack while there is one, so the first attack does
/// not land without its animation.
pub(crate) fn pending_attack_clip(world: &World) -> Option<(u8, u8)> {
    if world.try_resource::<VatsState>()?.mode == VatsMode::None {
        return None;
    }
    let key = player_attack_key(world, PlayerEntity::get(world)?)?;
    (!world
        .try_resource::<VatsAttackClips>()?
        .0
        .contains_key(&key))
    .then_some(key)
}

/// Look `key`'s clip up through `load` (path to clip-registry handle) and record the outcome, found or not.
pub(crate) fn load_attack_clip(
    world: &mut World,
    key: (u8, u8),
    mut load: impl FnMut(&mut World, &str) -> Option<u32>,
) {
    let found = attack_clip_paths(key).into_iter().find_map(|path| {
        let handle = load(world, &path)?;
        let name = path
            .rsplit('\\')
            .next()
            .unwrap_or(&path)
            .trim_end_matches(".kf")
            .to_string();
        Some(VatsAttackClip { handle, name })
    });
    if found.is_none() {
        log::warn!(
            "VATS: no attack animation for weapon animation type {} group {}",
            key.0,
            key.1
        );
    }
    world.resource_mut::<VatsAttackClips>().0.insert(key, found);
}

/// The clip the player's next attack plays, with its playback speed and the animation seconds it lasts.
fn attack_clip(world: &World, player: EntityId) -> Option<(VatsAttackClip, f32, f32)> {
    let key = player_attack_key(world, player)?;
    let clip = world
        .try_resource::<VatsAttackClips>()?
        .0
        .get(&key)?
        .clone()?;
    let speed = attack_speed(world, player);
    let registry = world.try_resource::<AnimationClipRegistry>()?;
    let data = registry.get(clip.handle)?;
    let rate = speed * data.frequency;
    let seconds = if rate > 0.0 {
        data.duration / rate
    } else {
        data.duration
    };
    Some((clip, speed, seconds.max(0.0)))
}

/// `DNAM` "Animation Multiplier" times "Animation Attack Multiplier" (GECK *Weapons*: the first speeds up the
/// firing animation, the second the attack animation alone); `1` unarmed or where either is not authored.
fn attack_speed(world: &World, player: EntityId) -> f32 {
    let Some(base) = world
        .get::<EquippedWeapon>(player)
        .map(|weapon| weapon.base_form_id)
    else {
        return 1.0;
    };
    let Some(index) = world.try_resource::<LoadedCellIndex>() else {
        return 1.0;
    };
    let speed = match index.items.get(&base).map(|item| &item.kind) {
        Some(ItemKind::Weapon {
            attack: Some(attack),
            ..
        }) => attack.animation_mult * attack.attack_mult,
        _ => 1.0,
    };
    drop(index);
    // FNV *Modify Attack Speed* speeds the queued attack's animation too.
    let speed = speed * byroredux_scripting::perk_entry_points::compose_attack_speed_mult(world, player);
    if speed.is_finite() && speed > 0.0 {
        speed
    } else {
        1.0
    }
}

/// The seconds of player animation time the attack landing now lasts: an automatic weapon's burst time
/// (VATS-PLAY-008, its attack clip looping through it), else the clip's length, `0` with no clip.
pub(crate) fn attack_slot_secs(world: &World, player: EntityId) -> f32 {
    if let Some((_, seconds)) = crate::systems::vats::attack_burst(world, player) {
        return seconds;
    }
    attack_clip(world, player).map_or(0.0, |(_, _, seconds)| seconds)
}

/// The name of the attack clip the player's body is playing right now (`vats.status`).
pub(crate) fn playing_attack(world: &World) -> Option<String> {
    let handle = world.try_resource::<VatsAttackTake>()?.0?.handle;
    let player = PlayerEntity::get(world)?;
    if world.get::<AnimationPlayer>(player)?.clip_handle != handle {
        return None;
    }
    let clips = world.try_resource::<VatsAttackClips>()?;
    clips
        .0
        .values()
        .flatten()
        .find(|clip| clip.handle == handle)
        .map(|clip| clip.name.clone())
}

/// Give the player's body to each landed attack's clip, and give it back when playback ends; and run the
/// player's and the attacked target's animation at the shot's own multipliers (VATS-PLAY-005). Runs after
/// `vats_playback_system`.
pub(crate) fn vats_attack_anim_system(world: &World, _dt: f32) {
    // (index of the attack being played, the player's rate, the target and its rate), rates per clock second,
    // then the shot's (player, target) rates relative to the world's
    let playing = world.try_resource::<VatsState>().and_then(|vats| {
        let playback = vats
            .playback
            .as_ref()
            .filter(|_| vats.mode == VatsMode::Playback)?;
        Some((
            playback.next,
            playback.player_rate(),
            playback.target_clock(),
            vats.actor_time_scales(),
        ))
    });
    let player = PlayerEntity::get(world);
    let clock_dt = world
        .try_resource::<VatsClock>()
        .map_or(0.0, |clock| clock.0);
    if let Some(mut overrides) = world.try_resource_mut::<ActorTimeOverrides>() {
        overrides.0.clear();
        if let (Some((_, rate, target, (player_scale, target_scale))), Some(player)) = (playing, player) {
            overrides.0.push(ActorTime { entity: player, animation_dt: clock_dt * rate, scale: player_scale });
            if let Some((target, rate)) = target.filter(|&(target, _)| target != player) {
                overrides.0.push(ActorTime { entity: target, animation_dt: clock_dt * rate, scale: target_scale });
            }
        }
    }
    let Some(player) = player else {
        return;
    };
    let current = world
        .try_resource::<VatsAttackTake>()
        .and_then(|take| take.0);
    match playing {
        Some((attack, ..)) if attack > 0 => {
            if current.is_some_and(|take| take.attack == attack) {
                return;
            }
            let Some((clip, speed, _)) = attack_clip(world, player) else {
                return;
            };
            // The state to restore is the one from before the first attack, not the previous attack's take.
            let snapshot = match current {
                Some(take) => take.snapshot,
                None => crate::systems::combat_anim::read_player_snapshot(world, player),
            };
            let root = crate::systems::combat_anim::read_skeleton_root(world, player);
            if let Some(mut players) = world.query_mut::<AnimationPlayer>() {
                crate::systems::combat_anim::install_take(
                    &mut players,
                    player,
                    clip.handle,
                    speed,
                    root,
                );
            }
            if let Some(mut take) = world.try_resource_mut::<VatsAttackTake>() {
                take.0 = Some(ActiveAttackTake {
                    attack,
                    handle: clip.handle,
                    snapshot,
                });
            }
        }
        // Playback has not landed its first attack yet.
        Some(_) => {}
        None => {
            let Some(take) = current else {
                return;
            };
            if let Some(mut players) = world.query_mut::<AnimationPlayer>() {
                // Only a body still on the take's clip is handed back: a death or another owner keeps its own.
                if players
                    .get(player)
                    .is_some_and(|animation| animation.clip_handle == take.handle)
                {
                    crate::systems::combat_anim::restore_take(&mut players, player, take.snapshot);
                }
            }
            if let Some(mut slot) = world.try_resource_mut::<VatsAttackTake>() {
                slot.0 = None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GECK *AnimGroups* `AttackRight`.
    const ATTACK_RIGHT: u8 = 32;

    /// The clip a weapon names: its animation type picks the prefix, its `DNAM` group the rest.
    #[test]
    fn a_weapon_names_its_attack_clip() {
        let first = |key| attack_clip_paths(key).first().cloned().unwrap_or_default();
        // 10mm pistol (type 3), AttackRight.
        assert_eq!(
            first((3, ATTACK_RIGHT)),
            r"meshes\characters\_male\1hpattackright.kf"
        );
        // Hunting rifle (type 5), Attack3; the Minigun (type 8), AttackSpin.
        assert_eq!(first((5, 38)), r"meshes\characters\_male\2hrattack3.kf");
        assert_eq!(first((8, 80)), r"meshes\characters\_male\2hhattackspin.kf");
        // A melee DEFAULT: AttackRight, whose only shipped form is the `_a` variant.
        assert_eq!(
            attack_clip_paths((1, WeaponAttack::DEFAULT_ANIMATION)),
            [
                r"meshes\characters\_male\1hmattackright.kf",
                r"meshes\characters\_male\1hmattackright_a.kf"
            ]
        );
        assert!(attack_clip_paths((99, ATTACK_RIGHT)).is_empty());
        assert!(attack_clip_paths((3, 200)).is_empty());
    }

    /// A world mid-playback: an unarmed player on an idle clip, and a 0.5 s attack clip already looked up.
    fn playback_world() -> (World, EntityId, u32, u32) {
        let mut world = World::new();
        world.register::<AnimationPlayer>();
        world.register::<EquippedWeapon>();
        world.register::<crate::components::AnimationTarget>();
        let player = world.spawn();
        let mut registry = AnimationClipRegistry::new();
        let idle = registry.add(clip(2.0));
        let attack = registry.add(clip(0.5));
        world.insert_resource(registry);
        let mut idle_player = AnimationPlayer::new(idle).with_root(player);
        idle_player.local_time = 1.25;
        world.insert(player, idle_player);
        world.insert_resource(PlayerEntity(Some(player)));
        let mut clips = VatsAttackClips::default();
        clips.0.insert(
            (HAND_TO_HAND, WeaponAttack::DEFAULT_ANIMATION),
            Some(VatsAttackClip {
                handle: attack,
                name: "h2hattackright_a".into(),
            }),
        );
        world.insert_resource(clips);
        world.insert_resource(VatsAttackTake::default());
        world.insert_resource(ActorTimeOverrides::default());
        world.insert_resource(VatsClock(0.1));
        let mut vats = VatsState {
            mode: VatsMode::Playback,
            playback: Some(Default::default()),
            ..Default::default()
        };
        vats.playback.as_mut().expect("just set").next = 1;
        world.insert_resource(vats);
        (world, player, idle, attack)
    }

    fn clip(duration: f32) -> byroredux_core::animation::AnimationClip {
        byroredux_core::animation::AnimationClip {
            name: String::new(),
            duration,
            cycle_type: byroredux_core::animation::CycleType::Clamp,
            frequency: 1.0,
            weight: 1.0,
            accum_root_name: None,
            channels: Default::default(),
            float_channels: Vec::new(),
            color_channels: Vec::new(),
            bool_channels: Vec::new(),
            texture_flip_channels: Vec::new(),
            text_keys: Vec::new(),
            phase: 0.0,
            root_yaw: Vec::new(),
            derived_motion: None,
        }
    }

    /// VATS-PLAY-010 - the player's body takes the attack's clip while it plays, on its own clock, and gets its
    /// earlier state back when playback ends.
    #[test]
    fn playback_takes_the_players_body_and_gives_it_back() {
        let (world, player, idle, attack) = playback_world();
        let animation = |world: &World| {
            let player = world
                .get::<AnimationPlayer>(player)
                .expect("player animation");
            (player.clip_handle, player.local_time)
        };
        assert_eq!(attack_slot_secs(&world, player), 0.5);
        vats_attack_anim_system(&world, 0.0);
        assert_eq!(animation(&world), (attack, 0.0));
        assert_eq!(playing_attack(&world).as_deref(), Some("h2hattackright_a"));
        // The world dt is 0 here: only the override moves the player.
        assert_eq!(
            world.resource::<ActorTimeOverrides>().0,
            [ActorTime { entity: player, animation_dt: 0.1, scale: 1.0 }]
        );

        // The next attack restarts the clip, and the state restored later is still the pre-playback one.
        world
            .query_mut::<AnimationPlayer>()
            .unwrap()
            .get_mut(player)
            .unwrap()
            .local_time = 0.4;
        world
            .resource_mut::<VatsState>()
            .playback
            .as_mut()
            .unwrap()
            .next = 2;
        vats_attack_anim_system(&world, 0.0);
        assert_eq!(animation(&world), (attack, 0.0));

        world.resource_mut::<VatsState>().exit_all();
        vats_attack_anim_system(&world, 0.0);
        assert_eq!(animation(&world), (idle, 1.25));
        assert!(world.resource::<VatsAttackTake>().0.is_none());
        assert!(world.resource::<ActorTimeOverrides>().0.is_empty());
        assert_eq!(playing_attack(&world), None);
    }

    /// A clip not looked up yet holds playback; one looked up and absent does not.
    #[test]
    fn a_clip_is_pending_until_it_has_been_looked_up() {
        let (mut world, _, _, _) = playback_world();
        let key = (HAND_TO_HAND, WeaponAttack::DEFAULT_ANIMATION);
        assert_eq!(pending_attack_clip(&world), None);
        world.resource_mut::<VatsAttackClips>().0.clear();
        assert_eq!(pending_attack_clip(&world), Some(key));
        let mut tried = Vec::new();
        load_attack_clip(&mut world, key, |_, path| {
            tried.push(path.to_string());
            None
        });
        assert_eq!(tried, attack_clip_paths(key));
        assert_eq!(pending_attack_clip(&world), None);
        let player = PlayerEntity::get(&world).expect("player");
        assert_eq!(attack_slot_secs(&world, player), 0.0);
    }

    /// VATS-PLAY-005 - the attacked target moves at the shot's Global x Target multipliers; with no shot it is
    /// left on the (stopped) world clock.
    #[test]
    fn the_target_follows_the_shots_target_multiplier() {
        use crate::components::{VatsCamera, VatsShot, VatsTargetPart};
        let (mut world, player, _, _) = playback_world();
        let target = world.spawn();
        {
            let mut vats = world.resource_mut::<VatsState>();
            let playback = vats.playback.as_mut().expect("playing");
            playback.attacks = vec![VatsTargetPart {
                entity: target,
                part_index: 0,
                part_name: "Torso".into(),
                hit_chance: 50.0,
                ap_cost: 17.0,
                damage_mult: 1.0,
                body_location: None,
                limb_actor_value: 255,
                anchor: None,
            }];
            playback.next = 1;
        }
        vats_attack_anim_system(&world, 0.0);
        assert_eq!(
            world.resource::<ActorTimeOverrides>().0,
            [ActorTime { entity: player, animation_dt: 0.1, scale: 1.0 }]
        );
        assert_eq!(crate::components::actor_time_scale(&world, target), 1.0);
        let shot = VatsShot {
            form_id: 1,
            global_mult: 0.25,
            player_mult: 4.0,
            target_mult: 2.0,
            max_time: 0.0,
            view: None,
        };
        world
            .resource_mut::<VatsState>()
            .playback
            .as_mut()
            .expect("playing")
            .camera = VatsCamera {
            path: Some(1),
            shots: vec![shot],
            ..Default::default()
        };
        vats_attack_anim_system(&world, 0.0);
        assert_eq!(
            world.resource::<ActorTimeOverrides>().0,
            [
                ActorTime { entity: player, animation_dt: 0.1, scale: 4.0 },
                ActorTime { entity: target, animation_dt: 0.05, scale: 2.0 },
            ]
        );
        // The movers and the walk cycle step the target at the shot's Target multiplier on top of the world's.
        assert_eq!(crate::components::actor_time_scale(&world, target), 2.0);
        assert_eq!(crate::limbs::locomotion_mult(&world, target), 2.0);
        assert_eq!(crate::limbs::locomotion_mult(&world, player), 4.0);
    }

    /// With the world stopped (`dt` 0), the animation system still advances the player by its own clock, and
    /// nobody else.
    #[test]
    fn the_player_animates_while_the_world_is_stopped() {
        let (mut world, player, idle, _) = playback_world();
        byroredux_scripting::register(&mut world);
        world.insert_resource(byroredux_core::string::StringPool::new());
        world.insert_resource(crate::components::NameIndex::new());
        world.insert_resource(crate::components::SubtreeCache::new());
        // The system returns early in a world that has never named anything.
        world.register::<byroredux_core::ecs::Name>();
        world.register::<byroredux_core::ecs::Transform>();
        let bystander = world.spawn();
        world.insert(bystander, AnimationPlayer::new(idle));
        vats_attack_anim_system(&world, 0.0);
        crate::systems::animation_system(&world, 0.0);
        let time = |entity| {
            world
                .get::<AnimationPlayer>(entity)
                .expect("player")
                .local_time
        };
        assert!((time(player) - 0.1).abs() < 1e-6, "{}", time(player));
        assert_eq!(time(bystander), 0.0);
    }

    /// The player's clock rate follows the active shot's Global x Player multipliers; with no shot, or one that
    /// would stop the player, the attack plays in real time and the sequence still ends.
    #[test]
    fn the_players_attack_never_stalls() {
        use crate::components::{VatsCamera, VatsPlayback, VatsShot};
        let rate = |global_mult, player_mult| {
            let shot = VatsShot {
                form_id: 1,
                global_mult,
                player_mult,
                target_mult: 1.0,
                max_time: 0.0,
                view: None,
            };
            let camera = VatsCamera {
                path: Some(1),
                shots: vec![shot],
                ..Default::default()
            };
            VatsPlayback {
                camera,
                ..Default::default()
            }
            .player_rate()
        };
        assert_eq!(rate(0.25, 2.0), 0.5);
        assert_eq!(rate(0.0, 4.0), 1.0);
        assert_eq!(VatsPlayback::default().player_rate(), 1.0);
    }
}
