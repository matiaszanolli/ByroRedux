//! Skyrim IDLE record → HKX clip installation.

use super::TextureProvider;
use crate::components::{IdleClipCatalog, SleepEnterClips};
use byroredux_core::animation::{
    AnimationClip, AnimationClipRegistry, CycleType, KeyType, RotationKey, ScaleKey,
    TransformChannel, TranslationKey,
};
use byroredux_core::ecs::World;
use byroredux_core::math::{Quat, Vec3};
use byroredux_core::string::StringPool;
use byroredux_hkx::{HkxAnimation, HkxSkeleton};
use byroredux_plugin::esm::reader::GameKind;
use byroredux_plugin::esm::records::EsmIndex;
use rustc_hash::FxHashMap;
use std::collections::HashSet;

const SKELETON_PATH: &str = r"meshes\actors\character\character assets\skeleton.hkx";

/// Where a humanoid rig and its standalone `.hkx` takes live: the skeleton every clip is bound against,
/// and the words diagnostics use for the game and for the archive to add when a take is missing.
struct CharacterRig {
    game: &'static str,
    archive: &'static str,
    skeleton: &'static str,
}

const SKYRIM_RIG: CharacterRig = CharacterRig {
    game: "Skyrim",
    archive: "Skyrim - Animations.bsa",
    skeleton: SKELETON_PATH,
};

const FALLOUT4_RIG: CharacterRig = CharacterRig {
    game: "Fallout 4",
    archive: "Fallout4 - Animations.ba2",
    skeleton: r"meshes\actors\character\characterassets\skeleton.hkx",
};
const ANIMATION_ROOT: &str = r"meshes\actors\character\animations";
/// M42.10 — the humanoid walk cycle `npc_walk_animation_system` swaps in
/// while a locomotion package moves an actor. Vanilla SSE ships no
/// weapon-sheathed locomotion as a standalone clip (that lives inside the
/// behavior project, which this engine deliberately doesn't execute), so
/// the one-hand stance cycle is the closest verified humanoid walk: legs
/// are stance-neutral, arms hold a loose sword pose. BSA scan 2026-09-18
/// (`Skyrim - Animations.bsa`): present; the plain `walkforward.hkx`
/// stems are creature-only (chicken, bear, canine, …).
const SKYRIM_WALK_PATH: &str = r"meshes\actors\character\animations\1hm_walkforward.hkx";

/// Decode and register the Skyrim IDLE clips the content can play: the cart
/// family MQ101 startup uses, every IDLE an installed fragment's `PlayIdle`
/// names, and every IDLE an actor's pending request is waiting on (M47.2).
///
/// This intentionally stops at what the content plays instead of eagerly
/// expanding all ~1,400 Skyrim IDLEs into frame keys. Repeated cell/runtime
/// installation is idempotent through `IdleClipCatalog`.
pub(crate) fn populate_idle_clip_runtime(
    world: &mut World,
    index: &EsmIndex,
    provider: &TextureProvider,
) -> usize {
    if index.game.has_kf_animations() {
        return populate_kf_idle_clips(world, index, provider);
    }
    if index.game != GameKind::Skyrim {
        return 0;
    }
    world.init_resource::<IdleClipCatalog>();
    let already_loaded: HashSet<u32> = world
        .resource::<IdleClipCatalog>()
        .handles
        .keys()
        .copied()
        .collect();
    // M47.2 — beyond MQ101's cart family: every IDLE an installed fragment's
    // `PlayIdle` names, and every IDLE an actor is still waiting on (a
    // request whose clip a previous cell load could not decode). Bounded by
    // what the content actually plays, not the ~1,400 IDLEs of the load order.
    let mut wanted = byroredux_scripting::fragment_idle_forms(world);
    if let Some(states) = world.query::<byroredux_scripting::ActorCinematicState>() {
        wanted.extend(states.iter().filter_map(|(_, state)| state.requested_idle_form_id));
    }
    let idles: Vec<_> = index
        .idle_animations
        .values()
        .filter(|idle| {
            !already_loaded.contains(&idle.form_id)
                && (wanted.contains(&idle.form_id)
                    || idle
                        .animation_event
                        .get(..8)
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("idlecart")))
        })
        .collect();
    if idles.is_empty() {
        return 0;
    }

    let Some(skeleton_bytes) = provider.extract_mesh(SKELETON_PATH) else {
        log::warn!(
            "Skyrim cart animation: '{SKELETON_PATH}' is missing; add Skyrim - Animations.bsa"
        );
        return 0;
    };
    let skeleton = match byroredux_hkx::decode_skeleton(&skeleton_bytes) {
        Ok(skeleton) => skeleton,
        Err(error) => {
            log::warn!("Skyrim cart animation: failed to decode skeleton HKX: {error}");
            return 0;
        }
    };

    let mut installed = 0;
    for idle in idles {
        let mut resolved_handle = None;
        let mut resolved_clip = None;
        for path in idle_animation_candidates(&idle.animation_event) {
            if let Some(handle) = world.resource::<AnimationClipRegistry>().get_by_path(&path) {
                resolved_handle = Some(handle);
                break;
            }
            let Some(bytes) = provider.extract_mesh(&path) else {
                continue;
            };
            match byroredux_hkx::decode_animation(&bytes) {
                Ok(animation) => {
                    resolved_clip = Some((path, animation));
                    break;
                }
                Err(error) => {
                    // #7130 — the clip is in the archive but does not decode: a
                    // defective file, not a missing one, so warn (once per path).
                    if super::report_once("idle-hkx-decode", &path) {
                        log::warn!(
                            "Skyrim IDLE {:08X} ({}): HKX '{}' is in the archive but does not decode: {error}",
                            idle.form_id,
                            idle.editor_id,
                            path,
                        );
                    }
                }
            }
        }
        if resolved_handle.is_none() && resolved_clip.is_none() {
            log::debug!(
                "Skyrim IDLE {:08X} ({}): no character animation HKX for event '{}'",
                idle.form_id,
                idle.editor_id,
                idle.animation_event,
            );
            continue;
        }

        let handle = if let Some(handle) = resolved_handle {
            handle
        } else {
            let (path, animation) = resolved_clip.expect("resolved clip checked above");
            let clip = {
                let mut pool = world.resource_mut::<StringPool>();
                convert_hkx_clip(
                    &path,
                    &idle.animation_event,
                    &skeleton,
                    &animation,
                    &mut pool,
                    false,
                    None,
                )
            };
            world
                .resource_mut::<AnimationClipRegistry>()
                .get_or_insert_by_path(path, || clip)
        };
        world
            .resource_mut::<IdleClipCatalog>()
            .handles
            .insert(idle.form_id, handle);
        installed += 1;
    }
    if installed > 0 {
        log::info!("Installed {installed} Skyrim IDLE HKX clips");
    }
    installed
}

/// Install the `.kf` clips of the IDLE records an actor is waiting on (Oblivion, FO3, FNV): an ObScript
/// `PlayIdle <idle>` writes the request, and an IDLE's `MODL` is the animation file under `meshes\`
/// (`Creatures\Dog\IdleAnims\specialidle_aroo.kf`). Bounded by what the content asks for, like the Skyrim
/// path; a request whose file is not archived stays pending and is retried on the next cell load.
pub(crate) fn populate_kf_idle_clips(world: &mut World, index: &EsmIndex, provider: &TextureProvider) -> usize {
    world.init_resource::<IdleClipCatalog>();
    let wanted: HashSet<u32> = match world.query::<byroredux_scripting::ActorCinematicState>() {
        Some(states) => states.iter().filter_map(|(_, state)| state.requested_idle_form_id).collect(),
        None => return 0,
    };
    let mut installed = 0;
    for form_id in wanted {
        {
            let catalog = world.resource::<IdleClipCatalog>();
            if catalog.handles.contains_key(&form_id) || catalog.unresolved.contains(&form_id) {
                continue;
            }
        }
        let resolved = index
            .idle_animations
            .get(&form_id)
            .filter(|idle| !idle.animation_path.is_empty())
            .and_then(|idle| {
                let path = super::canonical_mesh_key(&idle.animation_path);
                let handle = crate::npc_spawn::load_kf_clip_by_path(world, provider, &path);
                if handle.is_none() {
                    log::debug!("IDLE {form_id:08X} ({}): '{path}' is not an archived .kf", idle.editor_id);
                }
                let handle = handle?;
                // Fallout assigns each idle to an animation group section. Body-part and
                // Special Idle sections can retain the movement or idle sequence beneath them.
                let layered = index.game == GameKind::Fallout3NV
                    && matches!(idle.legacy_group_section, Some(2..=7 | 21));
                Some((handle, layered))
            });
        let mut catalog = world.resource_mut::<IdleClipCatalog>();
        match resolved {
            Some((handle, layered)) => {
                catalog.handles.insert(form_id, handle);
                if layered {
                    catalog.layered.insert(form_id);
                }
                installed += 1;
            }
            None => {
                catalog.unresolved.insert(form_id);
            }
        }
    }
    installed
}

/// Whether an actor waits on a `.kf` IDLE no clip is installed for yet — the cue for the app to resolve it
/// with an archive provider (`populate_kf_idle_clips`).
pub(crate) fn kf_idle_work_pending(world: &World, game: GameKind) -> bool {
    if !game.has_kf_animations() {
        return false;
    }
    // CONC-3 — the requested forms are copied out and the state guard dropped before the catalog is
    // read: `idle_clip_playback_system` takes `IdleClipCatalog` before `ActorCinematicState` (#4546).
    let requested: Vec<u32> = match world.query::<byroredux_scripting::ActorCinematicState>() {
        Some(states) => states.iter().filter_map(|(_, state)| state.requested_idle_form_id).collect(),
        None => return false,
    };
    if requested.is_empty() {
        return false;
    }
    let catalog = world.try_resource::<IdleClipCatalog>();
    requested
        .into_iter()
        .any(|form| catalog.as_ref().is_none_or(|catalog| !catalog.handles.contains_key(&form) && !catalog.unresolved.contains(&form)))
}

/// M42.10 — decode the humanoid walk cycle into the `SkyrimWalkClip`
/// resource, once per cell load where the archive provider is in hand
/// (same shape as [`populate_idle_clip_runtime`], which the caller runs
/// beside this). The clip loops; its `NPC COM [COM ]` trajectory is bound
/// as the accumulation root so the per-cycle forward drift becomes a
/// `RootMotionDelta` (which ambient locomotion currently discards — it
/// moves the actor root itself at `LOCOMOTION_WALK_SPEED`) instead of
/// lurching the skeleton forward and snapping back every loop.
///
/// Idempotent: a registry hit for [`SKYRIM_WALK_PATH`] short-circuits the
/// decode. Returns the installed handle, or `None` when the game isn't
/// Skyrim, the archives are absent, or decode fails (diagnostics at
/// `warn` — a missing walk clip is a silent capability downgrade, not a
/// cell-load failure).
pub(crate) fn populate_skyrim_walk_clip(world: &mut World, index: &EsmIndex, provider: &TextureProvider) -> Option<u32> {
    if index.game != GameKind::Skyrim {
        return None;
    }
    let handle = load_skyrim_locomotion_clip(world, provider, SKYRIM_WALK_PATH, "walkforward")?;
    world.insert_resource(crate::components::SkyrimWalkClip(Some(handle)));
    Some(handle)
}

/// Decode one looping Skyrim humanoid locomotion take (`path`, event name `name`) against the character
/// skeleton, with `NPC COM [COM ]` bound as the accumulation root (#4563), into the clip registry. Path-keyed
/// and idempotent; `None` (diagnosed at `warn`) when the archive or decode fails. The walk cycle and M65's
/// sneak walk (SNK-STN-008) share it.
pub(crate) fn load_skyrim_locomotion_clip(
    world: &mut World,
    provider: &TextureProvider,
    path: &str,
    name: &str,
) -> Option<u32> {
    load_character_clip(world, provider, &SKYRIM_RIG, path, name, false, Some("NPC COM [COM ]"))
}

/// The Skyrim humanoid sit-**enter** clip (AIP-SIT-002): `chair_leftenter.hkx`, which the Sandbox seat
/// procedure parks on its final frame. `NPC COM` drops from 69.08 to 39.00 over 1.77 s, and 39.00 is the seated
/// height of the `chair_idlebasevar2.hkx` loop (38.97), so the last frame is the grounded seated pose and
/// the behaviour graph's furniture state is not needed (archive scan 2026-11-19, `Skyrim - Animations.bsa`).
/// Skyrim ships `female\` twins; the male clip serves both genders, as the FO3/FNV and Oblivion `_male`
/// clips do. A one-shot (`CycleType::Clamp`, so holding it at `local_time = duration` does not wrap to the
/// standing pose) with no accumulation root: the COM drop is the pose, not root motion to be split out.
const SKYRIM_SIT_ENTER_PATH: &str = r"meshes\actors\character\animations\male\chair_leftenter.hkx";

/// Install the Skyrim sit-enter clip and return `(handle, duration)` for the `SandboxSitClip` resource.
/// `None` when the game isn't Skyrim, the archives are absent, or decode fails.
pub(crate) fn load_skyrim_sit_clip(world: &mut World, provider: &TextureProvider) -> Option<(u32, f32)> {
    let handle = load_character_clip(world, provider, &SKYRIM_RIG, SKYRIM_SIT_ENTER_PATH, "chair_leftenter", true, None)?;
    let duration = world.resource::<AnimationClipRegistry>().get(handle).map(|clip| clip.duration)?;
    Some((handle, duration))
}

/// The Fallout 4 humanoid sit-**enter** clip (AIP-SIT-002): `chair\neutral\enterfromstand.hkx`, the neutral
/// chair take of the `AnimFurnChairSitAnims` subgraph the human race's Furniture role names, which the seat
/// procedure parks on its final frame like Skyrim's. Archive and decode check (2026-12-22,
/// `Fallout4 - Animations.ba2`): 3.50 s, 95 tracks over the 95-bone `characterassets\skeleton.hkx`; `NPC COM`
/// drops 69.08 -> 36.26, and the last frame matches the first frame of the seated idle `posea_idle1.hkx` to
/// within 2 degrees on every bone. The three walk-in takes (`frontenterfromwalk`, `leftenterfromwalk`,
/// `rearenterfromwalk`) end at COM 36.26, 36.18 and 36.26, so the seated pose does not depend on the
/// approach; `enterfromstand` is the one that starts where a placed actor already stands. The male take
/// serves both genders (a `female\` twin exists), as in Skyrim. A one-shot, like Skyrim's.
///
/// Unlike Skyrim's, the clip carries a Havok reference frame: the 53-unit step and half turn of the
/// entry ride on the `Root` bone, which [`convert_hkx_clip`] binds as the accumulation root. The held
/// frame's sample strips that horizontal travel out of the pose and the parked player's delta is zero, so
/// the actor stays on the marker the seat system snapped it to instead of standing 53 units past it.
const FALLOUT4_SIT_ENTER_PATH: &str = r"meshes\actors\character\animations\furniture\chair\neutral\enterfromstand.hkx";

/// Install the Fallout 4 sit-enter clip and return `(handle, duration)` for the `SandboxSitClip` resource.
/// `None` when the archive is absent or decode fails.
pub(crate) fn load_fallout4_sit_clip(world: &mut World, provider: &TextureProvider) -> Option<(u32, f32)> {
    let handle = load_character_clip(world, provider, &FALLOUT4_RIG, FALLOUT4_SIT_ENTER_PATH, "enterfromstand", true, None)?;
    let duration = world.resource::<AnimationClipRegistry>().get(handle).map(|clip| clip.duration)?;
    Some((handle, duration))
}

/// The Fallout 4 humanoid lying-down **enter** clip for a raised bed (AIP-SIT-002): `sleepbed\neutral\
/// rightenterfromstand.hkx`, the neutral take of the `AnimFurnBedAnims` subgraph the human race's Furniture
/// role names. Archive and decode check (2026-12-23, `Fallout4 - Animations.ba2`): 8.33 s, 95 tracks over the
/// 95-bone `characterassets\skeleton.hkx`; `NPC COM` drops 69.08 -> 52.49, the lying height of the loop
/// `posea_idle1.hkx` (52.49), and on the 73 body bones the last frame matches that loop's first frame to within
/// 0.06 degrees. The left take ends in the same pose (within 4 degrees), so the side is only where the actor
/// starts: the held frame carries neither it nor the step onto the mattress (the clip's Havok reference frame,
/// stripped as the sit clip's is), and the actor stays on the marker the seat system snapped it to. A one-shot.
const FALLOUT4_SLEEPBED_ENTER_PATH: &str =
    r"meshes\actors\character\animations\furniture\sleepbed\neutral\rightenterfromstand.hkx";

/// The Fallout 4 lying-down enter clip for a floor mattress: `floorbed\neutral\leftenterfromstand.hkx` (the
/// `AnimFurnFloorBedAnims` subgraph). 9.50 s; `NPC COM` drops 69.08 -> 18.96, the height of `posea_idle1.hkx`
/// (18.96), and the body bones of the last frame match that loop's first frame to within 0.06 degrees. The
/// right take is the one that differs (up to 5 degrees, in the fingers), which is why the left one is held.
const FALLOUT4_FLOORBED_ENTER_PATH: &str =
    r"meshes\actors\character\animations\furniture\floorbed\neutral\leftenterfromstand.hkx";

/// Install the Fallout 4 lying-down enter clips for the `SleepEnterClips` resource. A clip that is missing
/// or does not decode leaves its surface `None` (diagnosed at `warn`), and its sleepers keep the sit pose.
pub(crate) fn load_fallout4_sleep_clips(world: &mut World, provider: &TextureProvider) -> SleepEnterClips {
    let mut install = |path: &str, name: &str| {
        let handle = load_character_clip(world, provider, &FALLOUT4_RIG, path, name, true, None)?;
        let duration = world.resource::<AnimationClipRegistry>().get(handle).map(|clip| clip.duration)?;
        Some((handle, duration))
    };
    SleepEnterClips {
        bed: install(FALLOUT4_SLEEPBED_ENTER_PATH, "sleepbed_enterfromstand"),
        floor: install(FALLOUT4_FLOORBED_ENTER_PATH, "floorbed_enterfromstand"),
    }
}

/// Decode one humanoid take at `path` against `rig`'s skeleton into the clip registry:
/// `one_shot` holds the last pose instead of looping, `accum_root` names the bone whose travel becomes root
/// motion (see [`convert_hkx_clip`]). Path-keyed and idempotent; `None` (diagnosed at `warn`) when the skeleton,
/// the archive entry or the decode fails.
fn load_character_clip(
    world: &mut World,
    provider: &TextureProvider,
    rig: &CharacterRig,
    path: &str,
    name: &str,
    one_shot: bool,
    accum_root: Option<&str>,
) -> Option<u32> {
    if let Some(handle) = world.try_resource::<AnimationClipRegistry>()?.get_by_path(path) {
        return Some(handle);
    }
    let skeleton_bytes = provider.extract_mesh(rig.skeleton)?;
    let skeleton = match byroredux_hkx::decode_skeleton(&skeleton_bytes) {
        Ok(skeleton) => skeleton,
        Err(error) => {
            log::warn!("{} character clip: failed to decode skeleton HKX: {error}", rig.game);
            return None;
        }
    };
    let Some(anim_bytes) = provider.extract_mesh(path) else {
        log::warn!("{} character clip: '{path}' is missing; add {}", rig.game, rig.archive);
        return None;
    };
    let animation = match byroredux_hkx::decode_animation(&anim_bytes) {
        Ok(animation) => animation,
        Err(error) => {
            log::warn!("{} character clip: HKX '{path}' is not usable: {error}", rig.game);
            return None;
        }
    };
    let clip = {
        let mut pool = world.resource_mut::<StringPool>();
        // `name` is not an `idlecart*` event, so no completion events are synthesized.
        convert_hkx_clip(path, name, &skeleton, &animation, &mut pool, one_shot, accum_root)
    };
    let handle = world
        .resource_mut::<AnimationClipRegistry>()
        .get_or_insert_by_path(path.to_owned(), || clip);
    log::info!("{} character clip installed from '{path}' → handle {handle}", rig.game);
    Some(handle)
}

// ── P2 combat tail — the Draugr combat clip family ──────────────────────
// Asset paths pinned by `docs/engine/p2-combat-anim-sound-fixture.md`
// (decode-verified 2026-09-21 against `Skyrim - Animations.bsa`): every
// clip carries 84 tracks against the 84-bone `skeletonf` rig, so
// `convert_hkx_clip`'s pairing applies unchanged. All three takes are
// ONE-SHOT: the walk installer keeps its clip looping, this one requests
// the boundary's `one_shot` policy (`CycleType::Clamp`, #4563) so the
// sampler holds the final pose instead of cycling back into the strike.

const DRAUGR_SKELETON_PATH: &str = r"meshes\actors\draugr\character assets\skeletonf.hkx";
const DRAUGR_ATTACK_PATH: &str = r"meshes\actors\draugr\animations\2hmattackforwardb.hkx";
const DRAUGR_HIT_PATH: &str = r"meshes\actors\draugr\animations\mtstaggermedium.hkx";
const DRAUGR_DEATH_PATH: &str = r"meshes\actors\draugr\animations\special_deathbackward.hkx";

/// P2 combat tail — decode the Draugr combat takes (attack / hit / death)
/// into the `AnimationClipRegistry` and publish the handle set as a
/// [`crate::components::DraugrCombatClips`] resource, once per world
/// beside [`populate_skyrim_walk_clip`] (same idempotence, same game gate,
/// same "absent is a silent downgrade" contract). `hit` is the medium
/// stagger the gate uses as its hit reaction; the death take is the
/// backward special death. Returns the installed clip count (0 when the
/// resource already exists, the game isn't Skyrim, or any asset is
/// missing/undecodable — partial installs do not half-populate the
/// resource, because a death take without its attack sibling is a worse
/// inconsistency than no combat takes at all).
pub(crate) fn populate_draugr_combat_clips(
    world: &mut World,
    index: &EsmIndex,
    provider: &TextureProvider,
) -> usize {
    if index.game != GameKind::Skyrim {
        return 0;
    }
    if world.try_resource::<crate::components::DraugrCombatClips>().is_some() {
        return 0;
    }
    let Some(handle) = world
        .resource::<AnimationClipRegistry>()
        .get_by_path(DRAUGR_ATTACK_PATH)
    else {
        let Some(skeleton_bytes) = provider.extract_mesh(DRAUGR_SKELETON_PATH) else {
            log::warn!(
                "Draugr combat clips: '{DRAUGR_SKELETON_PATH}' is missing; \
                 add Skyrim - Animations.bsa"
            );
            return 0;
        };
        let skeleton = match byroredux_hkx::decode_skeleton(&skeleton_bytes) {
            Ok(skeleton) => skeleton,
            Err(error) => {
                log::warn!("Draugr combat clips: failed to decode rig HKX: {error}");
                return 0;
            }
        };
        let decode_one = |path: &'static str,
                              event: &'static str,
                              world: &mut World|
         -> Option<(u32, f32)> {
            if let Some(handle) = world.resource::<AnimationClipRegistry>().get_by_path(path) {
                let secs = world
                    .resource::<AnimationClipRegistry>()
                    .get(handle)
                    .map(|clip| clip.duration)
                    .unwrap_or(0.0);
                return Some((handle, secs));
            }
            let bytes = provider.extract_mesh(path)?;
            let animation = match byroredux_hkx::decode_animation(&bytes) {
                Ok(animation) => animation,
                Err(error) => {
                    log::warn!("Draugr combat clips: HKX '{path}' is not usable: {error}");
                    return None;
                }
            };
            let clip = {
                let mut pool = world.resource_mut::<StringPool>();
                // One-shot take — the boundary applies the Clamp (#4563),
                // no post-conversion override.
                convert_hkx_clip(path, event, &skeleton, &animation, &mut pool, true, None)
            };
            let secs = clip.duration;
            let handle = world
                .resource_mut::<AnimationClipRegistry>()
                .get_or_insert_by_path(path.to_owned(), || clip);
            Some((handle, secs))
        };
        let Some((attack, attack_secs)) = decode_one(DRAUGR_ATTACK_PATH, "attackforward", world)
        else {
            return 0;
        };
        let Some((hit, hit_secs)) = decode_one(DRAUGR_HIT_PATH, "stagger", world) else {
            return 0;
        };
        let Some((death, _)) = decode_one(DRAUGR_DEATH_PATH, "death", world) else {
            return 0;
        };
        world.insert_resource(crate::components::DraugrCombatClips {
            attack,
            hit,
            death,
            attack_secs,
            hit_secs,
        });
        log::info!(
            "Draugr combat clips installed: attack={attack} hit={hit} death={death}"
        );
        return 3;
    };
    // The attack path is already registered but the resource is gone
    // (world_setup rerun after a teardown): rebuild the resource from the
    // registry without re-decoding.
    let (Some(hit), Some(death)) = (
        world
            .resource::<AnimationClipRegistry>()
            .get_by_path(DRAUGR_HIT_PATH),
        world
            .resource::<AnimationClipRegistry>()
            .get_by_path(DRAUGR_DEATH_PATH),
    ) else {
        return 0;
    };
    let hit_secs = world
        .resource::<AnimationClipRegistry>()
        .get(hit)
        .map(|clip| clip.duration)
        .unwrap_or(0.0);
    let attack_secs = world
        .resource::<AnimationClipRegistry>()
        .get(handle)
        .map(|clip| clip.duration)
        .unwrap_or(0.0);
    world.insert_resource(crate::components::DraugrCombatClips {
        attack: handle,
        hit,
        death,
        attack_secs,
        hit_secs,
    });
    3
}

fn idle_animation_candidates(event: &str) -> Vec<String> {    let event = event.trim_matches('\0').trim();
    let stem = event
        .get(..4)
        .filter(|prefix| prefix.eq_ignore_ascii_case("idle"))
        .map_or(event, |_| &event[4..])
        .to_ascii_lowercase();
    if stem.is_empty() {
        return Vec::new();
    }

    let mut stems = vec![stem.clone()];
    // `IdleCartDriverSway` is authored as `CartDriverIdleSway.hkx` while
    // prisoner sway events map directly. Keep both deterministic candidates.
    if let Some(prefix) = stem.strip_suffix("sway") {
        stems.push(format!("{prefix}idlesway"));
    }
    if !stem.ends_with("idle") {
        stems.push(format!("{stem}idle"));
    }
    stems.dedup();
    stems
        .into_iter()
        .map(|stem| format!(r"{ANIMATION_ROOT}\{stem}.hkx"))
        .collect()
}

/// The extracted-motion position of a clip's reference frame at `time`, in engine space.
/// The samples are spread evenly over the frame's duration. The frame's yaw is carried
/// separately, by [`reference_frame_yaw_keys`].
fn reference_frame_position(frame: &byroredux_hkx::ReferenceFrame, time: f32) -> Vec3 {
    let last = frame.samples.len() - 1;
    let at = if frame.duration > 0.0 { (time / frame.duration).clamp(0.0, 1.0) * last as f32 } else { 0.0 };
    let (low, high) = (at.floor() as usize, (at.ceil() as usize).min(last));
    let (a, b) = (frame.samples[low.min(last)], frame.samples[high]);
    let t = at - at.floor();
    let lerp = |index: usize| a[index] + (b[index] - a[index]) * t;
    Vec3::from_array(byroredux_core::math::coord::zup_to_yup_pos([lerp(0), lerp(1), lerp(2)]))
}

/// The turn a clip's reference frame extracts, as `AnimationClip::root_yaw` keys: radians
/// about the renderer's up axis, unwrapped, at the frame's evenly spread sample times.
///
/// #6241 — the yaw is the clip's turn, not a duplicate of the pose: Fallout 4's
/// `turninplaceright90.hkx` runs its frame's yaw 0 -> -pi/2 while the `Root` and `COM`
/// tracks' rotations stay constant and the travel stays under 5e-5. A Havok Z-up yaw about
/// +Z maps to the same angle about the renderer's +Y under `zup_to_yup_pos`.
fn reference_frame_yaw_keys(frame: &byroredux_hkx::ReferenceFrame) -> Vec<(f32, f32)> {
    let last = frame.samples.len().saturating_sub(1);
    let mut keys = Vec::with_capacity(frame.samples.len());
    // Whole revolutions added so far: a step past +-pi between neighbouring samples is
    // the seam, not a near-full turn, and the authored value is kept exactly otherwise.
    let mut revolutions = 0.0f32;
    let mut previous: Option<f32> = None;
    for (index, sample) in frame.samples.iter().enumerate() {
        let yaw = sample[3];
        if !yaw.is_finite() {
            return Vec::new();
        }
        if let Some(before) = previous {
            let step = yaw - before;
            if step > std::f32::consts::PI {
                revolutions -= std::f32::consts::TAU;
            } else if step < -std::f32::consts::PI {
                revolutions += std::f32::consts::TAU;
            }
        }
        previous = Some(yaw);
        let time = if last > 0 { frame.duration * index as f32 / last as f32 } else { 0.0 };
        keys.push((time, yaw + revolutions));
    }
    keys
}

/// #4563 — the one decision point for canonical clip fields on the HKX
/// path. Caller-declared policy rides in as arguments (`one_shot`,
/// `accum_root`) instead of install sites mutating the converted clip
/// afterwards; everything downstream of the signature is decided here, so
/// the COM lookup cannot drift between the walk installer and the
/// cart-exit branch, and a future `AnimationClip` policy change has a
/// single site to check.
///
/// * `one_shot` — force [`CycleType::Clamp`] regardless of completion
///   events (combat takes play once and hold their final pose).
/// * `accum_root` — bind this bone (case-insensitive, e.g.
///   `NPC COM [COM ]`) as the accumulation root; `None` keeps the
///   boundary default of binding COM only for cart-exit completion
///   events. A name the rig doesn't have warns and binds nothing.
pub(super) fn convert_hkx_clip(
    path: &str,
    idle_event: &str,
    skeleton: &HkxSkeleton,
    animation: &HkxAnimation,
    pool: &mut StringPool,
    one_shot: bool,
    accum_root: Option<&str>,
) -> AnimationClip {
    // #5662 — tracks the decoder dropped for a non-finite translation/scale
    // scalar (vanilla: NaN bounds on a prop-attachment bone). Their bones
    // keep the bind pose; say which, with the path the decoder never sees.
    if !animation.dropped_bones.is_empty() {
        let names: Vec<&str> = animation
            .dropped_bones
            .iter()
            .map(|&bone| {
                skeleton
                    .bones
                    .get(bone as usize)
                    .map_or("<out of range>", |b| b.name.as_str())
            })
            .collect();
        log::warn!(
            "HKX '{path}' (event '{idle_event}'): {} track(s) dropped at decode for a \
             non-finite translation/scale value — bone(s) {:?} {names:?} keep their bind pose",
            animation.dropped_bones.len(),
            animation.dropped_bones,
        );
    }
    // #5894 — a reference frame the clip carries but the decoder could not use: without this
    // the clip plays in place exactly like one that never had a frame, and nothing names it.
    if let Some(reason) = animation.reference_frame_dropped {
        log::warn!(
            "HKX '{path}' (event '{idle_event}'): reference-frame root motion not read, {reason} \
             - the clip plays in place",
        );
    }
    // #5897 - the binding marks the clip additive: its tracks are deltas to lay over another
    // pose. Fallout 4's first-person weapon clips and a few others are. The engine has no
    // additive layering for Havok clips, so this converts them as the absolute pose it can
    // play - wrong, which is better said than silent.
    if animation.additive {
        log::warn!(
            "HKX '{path}' (event '{idle_event}'): an additive clip is played as an absolute pose; \
             additive layering of Havok clips is not implemented",
        );
    }
    let mut channels =
        FxHashMap::with_capacity_and_hasher(animation.tracks.len(), Default::default());
    for (track_index, samples) in animation.tracks.iter().enumerate() {
        let Some(&bone_index) = animation.track_to_bone.get(track_index) else {
            // `decode_spline_animation` always produces `track_to_bone.len()
            // == tracks.len()`; this is defensive, not a reachable vanilla
            // path. Logged at debug rather than warn for that reason.
            log::debug!(
                "HKX '{path}' (event '{idle_event}'): track {track_index} has no \
                 track_to_bone entry — dropped",
            );
            continue;
        };
        // #3013 — an out-of-range `track_to_bone` entry (a bone index the
        // decoded skeleton doesn't have) used to `continue` silently here,
        // dropping the whole track with no diagnostic. This is where
        // animation and skeleton are actually bound together — the `hkx`
        // crate decodes each packfile independently and never sees the
        // other, so it has no skeleton to validate against; here both are
        // in hand, so a mismatch is loud instead of a bone that quietly
        // never animates.
        let Some(bone) = skeleton.bones.get(bone_index as usize) else {
            log::warn!(
                "HKX '{path}' (event '{idle_event}'): track {track_index} binds bone \
                 index {bone_index}, but skeleton '{}' only has {} bones — track dropped",
                skeleton.name,
                skeleton.bones.len(),
            );
            continue;
        };
        let mut translation_keys = Vec::with_capacity(samples.len());
        let mut rotation_keys = Vec::with_capacity(samples.len());
        let mut scale_keys = Vec::with_capacity(samples.len());
        for (frame, sample) in samples.iter().enumerate() {
            let time = (frame as f32 * animation.frame_duration).min(animation.duration);
            let mut translation = byroredux_core::math::coord::zup_to_yup_pos(sample.translation);
            // Fallout 4 authors locomotion in place and keeps the travel in the clip's
            // reference frame: it rides on the root bone, where the accumulation root
            // splits it back out into root motion.
            if let (Some(frame), true) = (&animation.reference_frame, bone.parent_index < 0) {
                let travel = reference_frame_position(frame, time);
                translation = [translation[0] + travel.x, translation[1] + travel.y, translation[2] + travel.z];
            }
            let rotation = byroredux_core::math::coord::zup_to_yup_quat_wxyz([
                sample.rotation[3],
                sample.rotation[0],
                sample.rotation[1],
                sample.rotation[2],
            ]);
            let scale = (sample.scale[0] + sample.scale[1] + sample.scale[2]) / 3.0;
            translation_keys.push(TranslationKey {
                time,
                value: Vec3::from_array(translation),
                forward: Vec3::ZERO,
                backward: Vec3::ZERO,
                tbc: None,
            });
            rotation_keys.push(RotationKey {
                time,
                value: Quat::from_array(rotation),
                tbc: None,
            });
            scale_keys.push(ScaleKey {
                time,
                value: scale,
                forward: 0.0,
                backward: 0.0,
                tbc: None,
            });
        }
        channels.insert(
            pool.intern(&bone.name),
            TransformChannel {
                translation_keys,
                translation_type: KeyType::Linear,
                rotation_keys,
                rotation_type: KeyType::Linear,
                scale_keys,
                scale_type: KeyType::Linear,
                priority: 0,
            },
        );
    }

    let completion_events = behavior_completion_events(idle_event);
    let reference_root = animation
        .reference_frame
        .as_ref()
        .and_then(|_| skeleton.bones.iter().find(|bone| bone.parent_index < 0))
        .map(|bone| pool.intern(&bone.name));
    let accum_root_name = if let Some(requested) = accum_root {
        let bound = skeleton
            .bones
            .iter()
            .find(|bone| bone.name.eq_ignore_ascii_case(requested))
            .map(|bone| pool.intern(&bone.name));
        if bound.is_none() {
            log::warn!(
                "HKX '{path}' (event '{idle_event}'): requested accum root \
                 '{requested}' is not a bone of skeleton '{}' — no root-motion \
                 accumulation binds",
                skeleton.name,
            );
        }
        bound
    } else if reference_root.is_some() {
        reference_root
    } else if completion_events.is_empty() {
        None
    } else {
        skeleton
            .bones
            .iter()
            .find(|bone| bone.name.eq_ignore_ascii_case("NPC COM [COM ]"))
            .map(|bone| pool.intern(&bone.name))
    };
    let mut authored_labels: Vec<_> = animation
        .annotations
        .iter()
        .map(|annotation| annotation.text.as_str())
        .collect();
    let mut text_keys: Vec<_> = animation
        .annotations
        .iter()
        .map(|annotation| (annotation.time, pool.intern(&annotation.text)))
        .collect();
    for event in completion_events {
        if !authored_labels
            .iter()
            .any(|label| label.eq_ignore_ascii_case(event))
        {
            text_keys.push((animation.duration, pool.intern(event)));
            authored_labels.push(event);
        }
    }
    text_keys.sort_by(|left, right| left.0.total_cmp(&right.0));

    AnimationClip {
        name: path.to_owned(),
        duration: animation.duration,
        cycle_type: if one_shot || !completion_events.is_empty() {
            CycleType::Clamp
        } else {
            CycleType::Loop
        },
        frequency: 1.0,
        // No phase in this source: these clips are built from behaviour-graph
        // idle data, not a `NiControllerSequence`, so there is no authored
        // start offset to carry (#3345).
        phase: 0.0,
        weight: 1.0,
        accum_root_name,
        channels,
        float_channels: Vec::new(),
        color_channels: Vec::new(),
        bool_channels: Vec::new(),
        texture_flip_channels: Vec::new(),
        text_keys,
        root_yaw: animation.reference_frame.as_ref().map(reference_frame_yaw_keys).unwrap_or_default(),
        derived_motion: None,
    }
}

/// Skyrim's cart completion notifications are behavior-graph events rather
/// than annotations embedded in the individual spline clip. Preserve that
/// authored boundary while the runtime deliberately avoids executing the
/// full Havok behavior VM.
fn behavior_completion_events(idle_event: &str) -> &'static [&'static str] {
    let event = idle_event.trim_matches('\0').trim();
    if event
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("idlecart"))
        && event
            .get(event.len().saturating_sub(4)..)
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case("exit"))
    {
        &["ExitCartEnd", "IdleFurnitureExit"]
    } else {
        &[]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset_provider::build_texture_provider;

    #[test]
    #[ignore = "needs Fallout 3 GOTY game data on disk"]
    fn fallout_weapon_idle_installs_an_archived_partial_clip_as_an_overlay() {
        let data = byroredux_plugin::esm::test_paths::fo3_data_dir();
        let base = data.join("Fallout3.esm");
        let zeta = data.join("Zeta.esm");
        let archive = data.join("Fallout - Meshes.bsa");
        if !base.is_file() || !zeta.is_file() || !archive.is_file() {
            byroredux_plugin::esm::test_paths::require_or_skip("Fallout 3 GOTY game data");
            return;
        }
        let (mut index, _) = crate::cell_loader::parse_record_indexes_in_load_order(&[
            base.to_str().unwrap(), zeta.to_str().unwrap(),
        ]).unwrap();
        assert_eq!(index.game, GameKind::Fallout3NV);
        let idle = index.idle_animations.values()
            .find(|idle| idle.editor_id == "DLC051stPersonPlayerProbeScene")
            .expect("Zeta's authored probe idle");
        assert_eq!(idle.legacy_group_section, Some(7));
        // This fixture models a mod's Weapon-section PlayIdle with a shipped KF.
        // The Zeta record above links a multi-sequence KF whose first clip keys NonAccum.
        let form_id = 0x0200_0800;
        let existing = index.idle_animations.insert(form_id, byroredux_plugin::esm::records::IdleRecord {
            form_id,
            animation_path: r"Characters\_Male\2haholster.kf".into(),
            legacy_group_section: Some(4),
            ..Default::default()
        });
        assert!(existing.is_none());
        let provider = build_texture_provider(&[
            "--bsa".to_owned(), archive.to_string_lossy().into_owned(),
        ]);
        let mut world = World::new();
        world.insert_resource(StringPool::new());
        world.insert_resource(AnimationClipRegistry::new());
        let actor = world.spawn();
        world.insert(actor, byroredux_scripting::ActorCinematicState {
            requested_idle_form_id: Some(form_id), ..Default::default()
        });
        assert_eq!(populate_kf_idle_clips(&mut world, &index, &provider), 1);
        let handle = {
            let catalog = world.resource::<IdleClipCatalog>();
            assert!(catalog.layered.contains(&form_id));
            catalog.handles[&form_id]
        };
        let registry = world.resource::<AnimationClipRegistry>();
        let clip = registry.get(handle).unwrap();
        let pool = world.resource::<StringPool>();
        assert_eq!(clip.cycle_type, CycleType::Clamp);
        assert_eq!(clip.name, "Holster");
        assert_eq!(clip.accum_root_name.and_then(|name| pool.resolve(name)), Some("bip01"));
        assert!(!clip.channels.keys().filter_map(|&name| pool.resolve(name))
            .any(|name| name.eq_ignore_ascii_case("Bip01 NonAccum")));
    }

    /// `Skyrim.esm` + `Skyrim - Animations.bsa` of the Skyrim SE install, or `None` (after
    /// `require_or_skip`, so the strict lane fails rather than reporting `ok`) when absent.
    fn skyrim_se_animation_fixture() -> Option<(std::path::PathBuf, std::path::PathBuf)> {
        let data_dir = byroredux_plugin::esm::test_paths::skyrim_se_data_dir();
        let esm_path = data_dir.join("Skyrim.esm");
        let animations_path = data_dir.join("Skyrim - Animations.bsa");
        if !esm_path.is_file() || !animations_path.is_file() {
            byroredux_plugin::esm::test_paths::require_or_skip(
                "Skyrim SE Skyrim.esm + Skyrim - Animations.bsa",
            );
            return None;
        }
        Some((esm_path, animations_path))
    }

    /// #6241 — real data: Fallout 4's `turninplaceright90.hkx` keeps its `Root` / `COM`
    /// rotations constant and turns only in its reference frame; the converted clip
    /// must carry that quarter turn right as `root_yaw`, on the accumulation root.
    #[test]
    #[ignore = "needs Fallout 4 game data on disk"]
    fn fallout_4_turn_in_place_clip_carries_its_turn_as_root_yaw() {
        let data = byroredux_plugin::esm::test_paths::fo4_data_dir();
        let Ok(archive) = byroredux_bsa::Ba2Archive::open(data.join("Fallout4 - Animations.ba2")) else {
            byroredux_plugin::esm::test_paths::require_or_skip("Fallout4 - Animations.ba2");
            return;
        };
        let read = |path: &str| archive.extract(path).unwrap_or_else(|error| panic!("{path}: {error}"));
        let skeleton = byroredux_hkx::decode_skeleton(&read(r"meshes\actors\character\characterassets\skeleton.hkx")).unwrap();
        let path = r"meshes\actors\character\animations\mt\neutral\turninplaceright90.hkx";
        let animation = byroredux_hkx::decode_animation(&read(path)).unwrap();
        let mut pool = StringPool::new();
        let clip = convert_hkx_clip(path, "", &skeleton, &animation, &mut pool, false, None);
        assert!(clip.accum_root_name.is_some(), "the reference root accumulates");
        let (start, end) = (clip.root_yaw_at(0.0).unwrap(), clip.root_yaw_at(clip.duration).unwrap());
        assert!(((end - start) + std::f32::consts::FRAC_PI_2).abs() < 1e-3, "a quarter turn right: {start} -> {end}");
    }

    /// #6241 — the reference frame's yaw becomes `root_yaw` keys at the frame's sample
    /// times, unwrapped across the +-pi seam so a turn through it does not spin back a
    /// whole revolution; a non-finite yaw carries no turn at all.
    #[test]
    fn reference_frame_yaw_becomes_unwrapped_root_yaw_keys() {
        use std::f32::consts::PI;
        let frame = |yaws: &[f32]| byroredux_hkx::ReferenceFrame {
            duration: 1.0,
            samples: yaws.iter().map(|&yaw| [0.0, 0.0, 0.0, yaw]).collect(),
        };
        let right90 = reference_frame_yaw_keys(&frame(&[0.0, -PI / 4.0, -PI / 2.0]));
        assert_eq!(right90, [(0.0, 0.0), (0.5, -PI / 4.0), (1.0, -PI / 2.0)]);
        let seam = reference_frame_yaw_keys(&frame(&[3.0, -3.0]));
        assert!((seam[1].1 - (2.0 * PI - 3.0)).abs() < 1e-5, "crossing +pi keeps turning the same way: {seam:?}");
        assert!(reference_frame_yaw_keys(&frame(&[0.0, f32::NAN])).is_empty());
    }

    #[test]
    fn idle_event_candidates_cover_direct_and_driver_aliases() {
        assert_eq!(
            idle_animation_candidates("IdleCartPrisonerASway")[0],
            r"meshes\actors\character\animations\cartprisonerasway.hkx"
        );
        assert!(idle_animation_candidates("IdleCartDriverSway")
            .contains(&r"meshes\actors\character\animations\cartdriveridlesway.hkx".to_owned()));
        assert_eq!(
            idle_animation_candidates("IdleCartPrisonerCIdle")[0],
            r"meshes\actors\character\animations\cartprisonercidle.hkx"
        );
        assert_eq!(
            idle_animation_candidates("IdleCartPrisonerAExit")[0],
            r"meshes\actors\character\animations\cartprisoneraexit.hkx"
        );
        assert_eq!(
            behavior_completion_events("IdleCartPrisonerAExit"),
            &["ExitCartEnd", "IdleFurnitureExit"]
        );
        assert!(behavior_completion_events("IdleCartPrisonerASway").is_empty());
    }

    /// Fallout 4 locomotion clips are authored in place; their travel is the reference
    /// frame. It rides on the root bone and the root is bound as the accumulation root, so
    /// the clip yields root motion (Z-up +Y forward is engine -Z) and the pose stays in place.
    #[test]
    fn a_reference_frame_becomes_root_bone_travel_and_the_accumulation_root() {
        use byroredux_hkx::{HkxAnnotation, HkxBone, HkxTransform, ReferenceFrame};

        let skeleton = HkxSkeleton {
            name: "Rig".to_string(),
            bones: vec![
                HkxBone { name: "Root".to_string(), parent_index: -1, reference_pose: HkxTransform::IDENTITY },
                HkxBone { name: "COM".to_string(), parent_index: 0, reference_pose: HkxTransform::IDENTITY },
            ],
        };
        let frames = vec![HkxTransform::IDENTITY; 3];
        let animation = HkxAnimation {
            duration: 1.0,
            num_frames: 3,
            frame_duration: 0.5,
            tracks: vec![frames.clone(), frames],
            track_to_bone: vec![0, 1],
            annotations: Vec::<HkxAnnotation>::new(),
            dropped_bones: Vec::new(),
            reference_frame_dropped: None,
            additive: false,
            reference_frame: Some(ReferenceFrame {
                duration: 1.0,
                samples: vec![[0.0, 0.0, 0.0, 0.0], [0.0, 50.0, 0.0, 0.0], [0.0, 100.0, 0.0, 0.0]],
            }),
        };
        let mut pool = StringPool::new();
        let clip = convert_hkx_clip("walk.hkx", "walk", &skeleton, &animation, &mut pool, false, None);
        let root = pool.intern("Root");
        assert_eq!(clip.accum_root_name, Some(root));
        let travel = &clip.channels[&root].translation_keys;
        assert_eq!(travel.last().unwrap().value, Vec3::new(0.0, 0.0, -100.0), "100 units forward, -Z in engine space");
        assert_eq!(travel[1].value, Vec3::new(0.0, 0.0, -50.0), "evenly sampled");
        let com = &clip.channels[&pool.intern("COM")].translation_keys;
        assert!(com.iter().all(|key| key.value == Vec3::ZERO), "only the root carries the travel");
    }

    /// #3013 — a `track_to_bone` entry naming a bone index the decoded
    /// skeleton doesn't have must drop only that track, not panic and not
    /// silently disappear (the drop itself is still asserted here; the
    /// accompanying `log::warn!` is a diagnostic, not a return value, so
    /// it isn't captured by this test). A sibling in-range track on the
    /// same clip must still convert normally, proving the out-of-range
    /// entry doesn't poison the whole clip.
    #[test]
    fn convert_hkx_clip_drops_only_the_out_of_range_bound_track() {
        use byroredux_hkx::{HkxAnnotation, HkxBone, HkxTransform};

        let skeleton = HkxSkeleton {
            name: "TestSkeleton".to_string(),
            bones: vec![HkxBone {
                name: "NPC Root [Root]".to_string(),
                parent_index: -1,
                reference_pose: HkxTransform::IDENTITY,
            }],
        };
        let sample = vec![HkxTransform::IDENTITY];
        let animation = HkxAnimation {
            duration: 1.0,
            num_frames: 1,
            frame_duration: 1.0,
            // Track 0 binds bone 0 (valid); track 1 binds bone 5, but the
            // skeleton above has only one bone (index 0) — out of range.
            tracks: vec![sample.clone(), sample],
            track_to_bone: vec![0, 5],
            annotations: Vec::<HkxAnnotation>::new(),
            dropped_bones: Vec::new(),
            reference_frame_dropped: None,
            additive: false,
            reference_frame: None,
        };

        let mut pool = StringPool::new();
        let clip = convert_hkx_clip("test.hkx", "IdleTest", &skeleton, &animation, &mut pool, false, None);

        assert_eq!(
            clip.channels.len(),
            1,
            "only the in-range track (bone 0) should convert; the \
             out-of-range track (bone 5) must be dropped, not panic and \
             not silently produce a channel for a bone that doesn't exist",
        );
    }

    /// #5894 — a reference frame the decoder refused is reported (a `log::warn!`, not a return
    /// value, so only the behaviour is pinned here): the clip converts as one without a frame,
    /// with no accumulation root, rather than failing or inventing motion.
    #[test]
    fn a_refused_reference_frame_converts_as_a_clip_that_plays_in_place() {
        use byroredux_hkx::{HkxBone, HkxTransform};

        let skeleton = HkxSkeleton {
            name: "TestSkeleton".to_string(),
            bones: vec![HkxBone {
                name: "NPC Root [Root]".to_string(),
                parent_index: -1,
                reference_pose: HkxTransform::IDENTITY,
            }],
        };
        let animation = HkxAnimation {
            duration: 1.0,
            num_frames: 1,
            frame_duration: 1.0,
            tracks: vec![vec![HkxTransform::IDENTITY]],
            track_to_bone: vec![0],
            annotations: Vec::new(),
            dropped_bones: Vec::new(),
            reference_frame: None,
            reference_frame_dropped: Some("it holds a non-finite sample"),
            additive: false,
        };
        let mut pool = StringPool::new();
        let clip = convert_hkx_clip("test.hkx", "IdleTest", &skeleton, &animation, &mut pool, false, None);
        assert_eq!(clip.channels.len(), 1);
        assert!(clip.accum_root_name.is_none());
    }

    /// NIFAL canonical-boundary completeness harness for the **HKX half**
    /// of the Animation category (#4167).
    ///
    /// `convert_hkx_clip` and `anim_convert::convert_nif_clip` produce the
    /// same canonical `AnimationClip` from two unrelated sources, so a
    /// dropped field here is the same defect class with none of the same
    /// coverage. The sibling harness lives in
    /// `anim_convert::canonical_animation_completeness_harness`; this one
    /// covers what is structurally different about the Havok path: the
    /// per-sample Z-up→Y-up conversions, the `(w,x,y,z)`→glam quaternion
    /// reorder, the three-axis scale average, the frame-index→time
    /// derivation, and the annotation→text-key mapping.
    ///
    /// Distinctive, asymmetric values throughout: an identity transform or
    /// a uniform scale would let a transposed axis or a dropped component
    /// pass unnoticed.
    #[test]
    fn every_hkx_sample_field_survives_convert_hkx_clip() {
        use byroredux_hkx::{HkxAnnotation, HkxBone, HkxTransform};

        let skeleton = HkxSkeleton {
            name: "TestSkeleton".to_string(),
            bones: vec![HkxBone {
                name: "NPC Spine [Spn0]".to_string(),
                parent_index: -1,
                reference_pose: HkxTransform::IDENTITY,
            }],
        };
        // Asymmetric translation, a rotation that is not identity, and a
        // non-uniform scale whose mean is an exact binary fraction AND
        // differs from every component (#4405: [1,2,3] averaged to 2 ==
        // scale[1], so dropping the average passed).
        let sample = HkxTransform {
            translation: [1.0, 2.0, 3.0],
            // HKX stores (x, y, z, w); the converter must read [3] as w.
            rotation: [0.0, 0.6, 0.0, 0.8],
            scale: [1.0, 2.0, 6.0],
        };
        let animation = HkxAnimation {
            duration: 2.0,
            num_frames: 2,
            frame_duration: 0.5,
            tracks: vec![vec![HkxTransform::IDENTITY, sample]],
            track_to_bone: vec![0],
            annotations: vec![HkxAnnotation {
                track_name: "NPC Spine [Spn0]".to_string(),
                time: 0.25,
                text: "sound: footstep".to_string(),
            }],
            dropped_bones: Vec::new(),
            reference_frame_dropped: None,
            additive: false,
            reference_frame: None,
        };

        let mut pool = StringPool::new();
        let clip = convert_hkx_clip(
            "anims\\test.hkx",
            "IdleTest",
            &skeleton,
            &animation,
            &mut pool,
            false,
            None,
        );

        assert_eq!(
            clip.name, "anims\\test.hkx",
            "the source path IS the clip name"
        );
        assert_eq!(clip.duration, 2.0);
        assert_eq!(clip.frequency, 1.0);
        assert_eq!(clip.weight, 1.0);
        // A non-cart idle has no behaviour completion events, so it loops.
        assert_eq!(clip.cycle_type, CycleType::Loop);
        assert_eq!(clip.accum_root_name, None);

        let ch = clip
            .channels
            .get(&pool.intern("NPC Spine [Spn0]"))
            .expect("the in-range track must convert, keyed by its bone name");
        assert_eq!(ch.priority, 0);
        assert_eq!(ch.translation_type, KeyType::Linear);
        assert_eq!(ch.rotation_type, KeyType::Linear);
        assert_eq!(ch.scale_type, KeyType::Linear);
        assert_eq!(ch.translation_keys.len(), 2);

        // Frame index × frame_duration, clamped to the clip duration.
        assert_eq!(ch.translation_keys[0].time, 0.0);
        assert_eq!(ch.translation_keys[1].time, 0.5);

        // Z-up → Y-up on the sampled translation, not a raw copy.
        let expected_pos = byroredux_core::math::coord::zup_to_yup_pos([1.0, 2.0, 3.0]);
        assert_eq!(ch.translation_keys[1].value, Vec3::from_array(expected_pos));
        assert_ne!(
            ch.translation_keys[1].value,
            Vec3::new(1.0, 2.0, 3.0),
            "fixture sanity: the conversion must actually move the axes"
        );
        // HKX authors no tangents/TBC; the canonical key must say so rather
        // than carrying uninitialised values.
        assert_eq!(ch.translation_keys[1].forward, Vec3::ZERO);
        assert_eq!(ch.translation_keys[1].backward, Vec3::ZERO);
        assert_eq!(ch.translation_keys[1].tbc, None);

        // (x,y,z,w) → (w,x,y,z) → Z-up→Y-up. A transposed component here is
        // the classic silent quaternion bug.
        let expected_rot = byroredux_core::math::coord::zup_to_yup_quat_wxyz([0.8, 0.0, 0.6, 0.0]);
        assert_eq!(ch.rotation_keys[1].value, Quat::from_array(expected_rot));
        assert_eq!(ch.rotation_keys[1].tbc, None);

        // Three-axis scale collapsed to its mean: (1+2+6)/3 == 3 — equal to
        // no component, so a dropped average that forwards scale[1] (2.0)
        // or scale[2] (6.0) fails (#4405).
        assert_eq!(ch.scale_keys[1].value, 3.0);
        assert_eq!(ch.scale_keys[1].forward, 0.0);
        assert_eq!(ch.scale_keys[1].backward, 0.0);

        // Annotations become text keys at their authored time.
        assert_eq!(clip.text_keys.len(), 1);
        assert_eq!(clip.text_keys[0].0, 0.25);
        assert_eq!(pool.resolve(clip.text_keys[0].1), Some("sound: footstep"));

        // The four channel collections this source never populates must
        // stay empty rather than being filled with placeholder entries.
        assert!(clip.float_channels.is_empty());
        assert!(clip.color_channels.is_empty());
        assert!(clip.bool_channels.is_empty());
        assert!(clip.texture_flip_channels.is_empty());
    }

    /// #4167 — the cart-exit branch is the one place this boundary
    /// synthesizes canonical data that has no counterpart in the source
    /// (behaviour-graph completion events Havok keeps outside the clip), so
    /// it gets its own pin: a silent loss here strands the cart-exit idle.
    #[test]
    fn cart_exit_idles_gain_completion_events_and_clamp() {
        use byroredux_hkx::{HkxAnnotation, HkxBone, HkxTransform};

        let skeleton = HkxSkeleton {
            name: "TestSkeleton".to_string(),
            bones: vec![HkxBone {
                name: "NPC COM [COM ]".to_string(),
                parent_index: -1,
                reference_pose: HkxTransform::IDENTITY,
            }],
        };
        let animation = HkxAnimation {
            duration: 3.0,
            num_frames: 1,
            frame_duration: 1.0,
            tracks: vec![vec![HkxTransform::IDENTITY]],
            track_to_bone: vec![0],
            annotations: Vec::<HkxAnnotation>::new(),
            dropped_bones: Vec::new(),
            reference_frame_dropped: None,
            additive: false,
            reference_frame: None,
        };

        let mut pool = StringPool::new();
        let clip = convert_hkx_clip(
            "anims\\cart.hkx",
            "IdleCartPrisonerExit",
            &skeleton,
            &animation,
            &mut pool,
            false,
            None,
        );

        assert_eq!(
            clip.cycle_type,
            CycleType::Clamp,
            "a clip with a completion event must not loop past it"
        );
        assert_eq!(
            clip.accum_root_name,
            Some(pool.intern("NPC COM [COM ]")),
            "root motion accumulates on COM for cart idles"
        );
        let labels: Vec<_> = clip
            .text_keys
            .iter()
            .filter_map(|(_, sym)| pool.resolve(*sym))
            .collect();
        for expected in ["exitcartend", "idlefurnitureexit"] {
            assert!(
                labels.contains(&expected),
                "synthesized completion event {expected} missing from {labels:?}"
            );
        }
        assert!(
            clip.text_keys.iter().all(|(t, _)| *t == 3.0),
            "synthesized events fire at the clip end"
        );
    }

    /// #4563 — cycle type and accum-root binding are decided *inside* the
    /// boundary from the caller-declared policy (`one_shot`, `accum_root`).
    /// The walk installer used to re-implement the COM lookup on the
    /// converted clip and the combat installer used to force `Clamp`
    /// afterwards; this pin keeps those overrides on the boundary's
    /// arguments so install sites cannot drift apart.
    #[test]
    fn hkx_clip_policy_arguments_decide_cycle_and_accum_root_inside_the_boundary() {
        use byroredux_hkx::{HkxBone, HkxTransform};

        let skeleton = HkxSkeleton {
            name: "TestSkeleton".to_string(),
            bones: vec![
                HkxBone {
                    name: "NPC Root [Root]".to_string(),
                    parent_index: -1,
                    reference_pose: HkxTransform::IDENTITY,
                },
                HkxBone {
                    name: "NPC COM [COM ]".to_string(),
                    parent_index: 0,
                    reference_pose: HkxTransform::IDENTITY,
                },
            ],
        };
        let animation = HkxAnimation {
            duration: 1.0,
            num_frames: 1,
            frame_duration: 1.0,
            tracks: vec![vec![HkxTransform::IDENTITY]],
            track_to_bone: vec![0],
            annotations: Vec::new(),
            dropped_bones: Vec::new(),
            reference_frame_dropped: None,
            additive: false,
            reference_frame: None,
        };
        let mut pool = StringPool::new();

        // `one_shot` forces Clamp even with no completion events — the
        // combat-take contract.
        let clip = convert_hkx_clip(
            "a.hkx",
            "attackforward",
            &skeleton,
            &animation,
            &mut pool,
            true,
            None,
        );
        assert_eq!(clip.cycle_type, CycleType::Clamp);
        assert_eq!(clip.accum_root_name, None);

        // Default policy keeps the Loop a non-cart event always had.
        let clip = convert_hkx_clip(
            "a.hkx",
            "attackforward",
            &skeleton,
            &animation,
            &mut pool,
            false,
            None,
        );
        assert_eq!(clip.cycle_type, CycleType::Loop);

        // The accum-root request binds inside the boundary —
        // case-insensitively, the same lookup the cart-exit branch uses.
        let clip = convert_hkx_clip(
            "a.hkx",
            "walkforward",
            &skeleton,
            &animation,
            &mut pool,
            false,
            Some("npc com [com ]"),
        );
        assert_eq!(
            clip.accum_root_name,
            Some(pool.intern("NPC COM [COM ]")),
            "the walk installer's COM binding must come from the boundary"
        );
        assert_eq!(
            clip.cycle_type,
            CycleType::Loop,
            "an accum-root request must not silently change cycle policy"
        );

        // A requested bone the rig doesn't have binds nothing (warned).
        let clip = convert_hkx_clip(
            "a.hkx",
            "walkforward",
            &skeleton,
            &animation,
            &mut pool,
            false,
            Some("NPC NOT [NOT ]"),
        );
        assert_eq!(clip.accum_root_name, None);
    }

    /// Opt-in: parses the whole of `Skyrim.esm` and decodes real HKX out of
    /// `Skyrim - Animations.bsa`, which costs ~1 GB resident — by far the
    /// heaviest single test in the workspace, and enough to dominate the
    /// peak of an entire `cargo test` run once libtest schedules a few of
    /// them concurrently. `#[ignore]`-gated to match the convention every
    /// other real-data test in the tree already follows
    /// (`crates/plugin/tests/parse_real_esm.rs`,
    /// `crates/scripting/tests/pex_recognize_e2e.rs`, the `#3361` /`#3408`
    /// equip guards); this one predated it. Run with:
    ///
    ///   cargo test -p byroredux --bin byroredux skyrim_cart_idle -- --ignored
    #[test]
    #[ignore = "needs Skyrim SE game data on disk; ~1 GB resident"]
    fn skyrim_cart_idle_catalog_installs_real_assets_when_available() {
        let Some((esm_path, animations_path)) = skyrim_se_animation_fixture() else {
            return;
        };

        let index = byroredux_plugin::esm::parse_esm(&std::fs::read(esm_path).unwrap()).unwrap();
        let provider = build_texture_provider(&[
            "--bsa".to_owned(),
            animations_path.to_string_lossy().into_owned(),
        ]);
        let mut world = World::new();
        world.insert_resource(StringPool::new());
        world.insert_resource(AnimationClipRegistry::new());
        world.insert_resource(IdleClipCatalog::default());

        let installed = populate_idle_clip_runtime(&mut world, &index, &provider);
        assert!(
            installed >= 8,
            "only {installed} Skyrim cart IDLEs installed"
        );
        let catalog = world.resource::<IdleClipCatalog>();
        for form_id in [
            0x000B_8C4F,
            0x000B_8C50,
            0x000B_8C51,
            0x000B_8C52,
            0x0010_6AE3,
            0x0010_6AE4,
            0x0010_6AE5,
            0x0010_6AE6,
        ] {
            assert!(
                catalog.handles.contains_key(&form_id),
                "IDLE {form_id:08X} did not resolve to a decoded HKX"
            );
        }

        let registry = world.resource::<AnimationClipRegistry>();
        let pool = world.resource::<StringPool>();
        for event_name in [
            "IdleCartDriverExit",
            "IdleCartPrisonerAExit",
            "IdleCartPrisonerBExit",
            "IdleCartPrisonerCExit",
            "IdleCartPrisonerDExit",
        ] {
            let idle = index
                .idle_animations
                .values()
                .find(|idle| idle.animation_event.eq_ignore_ascii_case(event_name))
                .unwrap_or_else(|| panic!("Skyrim.esm is missing IDLE event {event_name}"));
            let handle = catalog
                .handles
                .get(&idle.form_id)
                .unwrap_or_else(|| panic!("IDLE {} did not install", idle.editor_id));
            let clip = registry.get(*handle).unwrap();
            assert_eq!(clip.cycle_type, CycleType::Clamp, "{event_name}");
            assert_eq!(
                clip.accum_root_name.and_then(|name| pool.resolve(name)),
                Some("npc com [com ]"),
                "{event_name} did not bind Skyrim's COM trajectory"
            );
            for completion in ["ExitCartEnd", "IdleFurnitureExit"] {
                let &(time, _) = clip
                    .text_keys
                    .iter()
                    .find(|(_, label)| {
                        pool.resolve(*label)
                            .is_some_and(|label| label.eq_ignore_ascii_case(completion))
                    })
                    .unwrap_or_else(|| panic!("{event_name} is missing {completion}"));
                assert!((time - clip.duration).abs() < 1e-6, "{event_name}");
            }
        }
    }

    /// M47.2 — an IDLE outside the cart family installs once an actor's
    /// pending `PlayIdle` request names it: the next cell load decodes it, and
    /// the playback system can then consume the request. Picks the first
    /// non-cart IDLE whose HKX is in the archive.
    #[test]
    #[ignore = "needs Skyrim SE game data on disk; ~1 GB resident"]
    fn a_pending_idle_request_installs_its_clip() {
        let Some((esm_path, animations_path)) = skyrim_se_animation_fixture() else {
            return;
        };
        let index = byroredux_plugin::esm::parse_esm(&std::fs::read(esm_path).unwrap()).unwrap();
        let provider = build_texture_provider(&[
            "--bsa".to_owned(),
            animations_path.to_string_lossy().into_owned(),
        ]);
        let mut idles: Vec<_> = index
            .idle_animations
            .values()
            .filter(|idle| {
                !idle
                    .animation_event
                    .get(..8)
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case("idlecart"))
            })
            .collect();
        idles.sort_by_key(|idle| idle.form_id);
        let wanted = idles
            .into_iter()
            .find(|idle| {
                idle_animation_candidates(&idle.animation_event)
                    .iter()
                    .any(|path| provider.extract_mesh(path).is_some())
            })
            .expect("Skyrim ships non-cart IDLE clips");

        let mut world = World::new();
        world.insert_resource(StringPool::new());
        world.insert_resource(AnimationClipRegistry::new());
        world.insert_resource(IdleClipCatalog::default());
        world.register::<byroredux_scripting::ActorCinematicState>();
        populate_idle_clip_runtime(&mut world, &index, &provider);
        assert!(
            !world.resource::<IdleClipCatalog>().handles.contains_key(&wanted.form_id),
            "nothing requested it yet"
        );
        let actor = world.spawn();
        world.insert(
            actor,
            byroredux_scripting::ActorCinematicState {
                requested_idle_form_id: Some(wanted.form_id),
                ..Default::default()
            },
        );
        populate_idle_clip_runtime(&mut world, &index, &provider);
        assert!(
            world.resource::<IdleClipCatalog>().handles.contains_key(&wanted.form_id),
            "IDLE {} ({:08X}) did not install for its pending request",
            wanted.editor_id,
            wanted.form_id
        );
    }

    /// P2 combat tail — the Draugr combat family decodes against the real
    /// animations archive and installs as three one-shot (Clamp) clips.
    /// Opt-in like the cart sibling: needs `Skyrim - Animations.bsa` on
    /// disk (`docs/engine/p2-combat-anim-sound-fixture.md` pins the paths
    /// and the decode evidence).
    #[test]
    #[ignore = "needs Skyrim SE game data on disk; ~1 GB resident"]
    fn draugr_combat_clips_install_real_assets_when_available() {
        let Some((esm_path, animations_path)) = skyrim_se_animation_fixture() else {
            return;
        };

        let index = byroredux_plugin::esm::parse_esm(&std::fs::read(esm_path).unwrap()).unwrap();
        let provider = build_texture_provider(&[
            "--bsa".to_owned(),
            animations_path.to_string_lossy().into_owned(),
        ]);
        let mut world = World::new();
        world.insert_resource(StringPool::new());
        world.insert_resource(AnimationClipRegistry::new());

        assert_eq!(
            populate_draugr_combat_clips(&mut world, &index, &provider),
            3,
            "attack + hit + death must all install"
        );
        let clips = *world
            .try_resource::<crate::components::DraugrCombatClips>()
            .expect("the resource must exist after a successful install");
        assert_ne!(clips.attack, clips.hit);
        assert_ne!(clips.hit, clips.death);
        assert!(clips.hit_secs > 1.0, "stagger is a multi-second take");
        assert!(clips.attack_secs > 1.0, "attack is a multi-second take");

        // Idempotence: a second population is a no-op.
        assert_eq!(
            populate_draugr_combat_clips(&mut world, &index, &provider),
            0,
            "re-population must short-circuit on the existing resource"
        );

        // Every combat take is Clamp — one-shot, never cycles.
        let registry = world.resource::<AnimationClipRegistry>();
        for handle in [clips.attack, clips.hit, clips.death] {
            let clip = registry.get(handle).unwrap();
            assert_eq!(clip.cycle_type, CycleType::Clamp, "handle {handle}");
        }
    }

    /// AIP-SIT-002 — the real `chair_leftenter.hkx` installs as a one-shot with the seated-height COM on
    /// its final frame, and no accumulation root (the drop is the pose).
    #[test]
    #[ignore = "needs Skyrim SE game data on disk"]
    fn skyrim_sit_enter_clip_installs_as_a_one_shot_that_ends_seated() {
        let Some((_, animations_path)) = skyrim_se_animation_fixture() else {
            return;
        };
        let provider = build_texture_provider(&[
            "--bsa".to_owned(),
            animations_path.to_string_lossy().into_owned(),
        ]);
        let mut world = World::new();
        world.insert_resource(StringPool::new());
        world.insert_resource(AnimationClipRegistry::new());

        let (handle, duration) = load_skyrim_sit_clip(&mut world, &provider).expect("the clip installs");
        assert!((duration - 1.77).abs() < 0.05, "scan: 1.77 s, got {duration}");
        let again = load_skyrim_sit_clip(&mut world, &provider).unwrap();
        assert_eq!(again.0, handle, "path-keyed and idempotent");

        let registry = world.resource::<AnimationClipRegistry>();
        let clip = registry.get(handle).unwrap();
        assert_eq!(clip.cycle_type, CycleType::Clamp);
        assert!(clip.accum_root_name.is_none());
        let pool = world.resource::<StringPool>();
        let com = clip
            .channels
            .iter()
            .find(|(name, _)| pool.resolve(**name).is_some_and(|n| n.eq_ignore_ascii_case("NPC COM [COM ]")))
            .map(|(_, channel)| channel)
            .expect("the clip drives NPC COM");
        // Z-up 39.00 (the seated height of chair_idlebasevar2) is Y-up `y` after the axis swap.
        let last = com.translation_keys.last().unwrap();
        assert!((last.value.y - 39.0).abs() < 0.5, "final COM height {:?}", last.value);
    }

    /// AIP-SIT-002 — the real FO4 `chair\neutral\enterfromstand.hkx` installs as a one-shot with the
    /// seated-height COM on its final frame, and binds the `Root` bone that carries its extracted step
    /// as the accumulation root so the parked frame stays on the marker.
    #[test]
    #[ignore = "needs Fallout 4 game data on disk"]
    fn fallout_4_sit_enter_clip_installs_as_a_one_shot_that_ends_seated() {
        let animations_path = byroredux_plugin::esm::test_paths::fo4_data_dir().join("Fallout4 - Animations.ba2");
        if !animations_path.is_file() {
            byroredux_plugin::esm::test_paths::require_or_skip("Fallout4 - Animations.ba2");
            return;
        }
        let provider = build_texture_provider(&["--bsa".to_owned(), animations_path.to_string_lossy().into_owned()]);
        let mut world = World::new();
        world.insert_resource(StringPool::new());
        world.insert_resource(AnimationClipRegistry::new());

        let (handle, duration) = load_fallout4_sit_clip(&mut world, &provider).expect("the clip installs");
        assert!((duration - 3.5).abs() < 0.05, "archive scan: 3.50 s, got {duration}");
        let again = load_fallout4_sit_clip(&mut world, &provider).unwrap();
        assert_eq!(again.0, handle, "path-keyed and idempotent");

        let registry = world.resource::<AnimationClipRegistry>();
        let clip = registry.get(handle).unwrap();
        assert_eq!(clip.cycle_type, CycleType::Clamp);
        let pool = world.resource::<StringPool>();
        let named = |name: &str| clip.channels.iter().find(|(key, _)| pool.resolve(**key).is_some_and(|n| n.eq_ignore_ascii_case(name))).map(|(_, channel)| channel);
        assert_eq!(
            clip.accum_root_name.and_then(|name| pool.resolve(name)).map(str::to_ascii_lowercase).as_deref(),
            Some("root"),
            "the reference frame's travel rides on the root bone, which accumulates it"
        );
        // The step the entry takes is the reference frame's 53.1 units forward (Havok +Y), on the root bone.
        let root = named("Root").expect("the clip drives Root");
        let travel = root.translation_keys.last().unwrap().value;
        assert!((Vec3::new(travel.x, 0.0, travel.z).length() - 53.14).abs() < 0.2, "root travel {travel:?}");
        // Z-up 36.26 (the seated height of the `posea_idle1` loop) is Y-up `y` after the axis swap.
        let com = named("COM").expect("the clip drives COM");
        let last = com.translation_keys.last().unwrap();
        assert!((last.value.y - 36.26).abs() < 0.1, "final COM height {:?}", last.value);
    }

    /// AIP-SIT-002 — the real FO4 bed takes install as one-shots that end lying: COM at the lying idles'
    /// heights (52.49 on a bed, 18.96 on a floor mattress), the reference frame's step onto the mattress
    /// riding the accumulated `Root` bone, so the held frame stays on the marker.
    #[test]
    #[ignore = "needs Fallout 4 game data on disk"]
    fn fallout_4_bed_enter_clips_install_as_one_shots_that_end_lying() {
        let animations_path = byroredux_plugin::esm::test_paths::fo4_data_dir().join("Fallout4 - Animations.ba2");
        if !animations_path.is_file() {
            byroredux_plugin::esm::test_paths::require_or_skip("Fallout4 - Animations.ba2");
            return;
        }
        let provider = build_texture_provider(&["--bsa".to_owned(), animations_path.to_string_lossy().into_owned()]);
        let mut world = World::new();
        world.insert_resource(StringPool::new());
        world.insert_resource(AnimationClipRegistry::new());

        let clips = load_fallout4_sleep_clips(&mut world, &provider);
        let again = load_fallout4_sleep_clips(&mut world, &provider);
        assert_eq!((clips.bed, clips.floor), (again.bed, again.floor), "path-keyed and idempotent");
        let (bed, bed_duration) = clips.bed.expect("the bed take installs");
        let (floor, floor_duration) = clips.floor.expect("the floor take installs");
        assert_ne!(bed, floor);
        assert!((bed_duration - 8.33).abs() < 0.05, "archive scan: 8.33 s, got {bed_duration}");
        assert!((floor_duration - 9.5).abs() < 0.05, "archive scan: 9.50 s, got {floor_duration}");

        let registry = world.resource::<AnimationClipRegistry>();
        let pool = world.resource::<StringPool>();
        // (handle, final COM height, horizontal Root travel) — Z-up 52.49 / 18.96 are Y-up `y` after the swap;
        // the travel is the extracted motion's last sample (12.34, 77.91) and (12.31, 65.20).
        for (handle, lying_height, travel_length) in [(bed, 52.49, 78.88), (floor, 18.96, 66.35)] {
            let clip = registry.get(handle).unwrap();
            assert_eq!(clip.cycle_type, CycleType::Clamp, "handle {handle}");
            let named = |name: &str| {
                clip.channels
                    .iter()
                    .find(|(key, _)| pool.resolve(**key).is_some_and(|n| n.eq_ignore_ascii_case(name)))
                    .map(|(_, channel)| channel)
            };
            assert_eq!(
                clip.accum_root_name.and_then(|name| pool.resolve(name)).map(str::to_ascii_lowercase).as_deref(),
                Some("root"),
                "handle {handle}: the step onto the mattress rides on the root bone"
            );
            let travel = named("Root").expect("the clip drives Root").translation_keys.last().unwrap().value;
            assert!((Vec3::new(travel.x, 0.0, travel.z).length() - travel_length).abs() < 0.5, "handle {handle}: root travel {travel:?}");
            let last = named("COM").expect("the clip drives COM").translation_keys.last().unwrap();
            assert!((last.value.y - lying_height).abs() < 0.1, "handle {handle}: final COM height {:?}", last.value);
        }
    }
}
