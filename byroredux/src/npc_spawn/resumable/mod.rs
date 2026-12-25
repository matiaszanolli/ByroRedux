//! Cooperative NPC assembly.
//!
//! A placed actor is a bundle of independently loadable NIFs.  Keeping that
//! bundle inside one REFR-sized operation made a single runtime-FaceGen actor
//! the largest remaining EXAL apply outlier.  This module makes one top-level
//! actor part (skeleton, body piece, head part, or armor piece) the cooperative
//! work unit while preserving the synchronous public spawn functions through
//! an unlimited-budget driver.

use super::loot_appearance::{NpcLootAppearance, RestorePart};
use super::*;
use crate::cell_loader::FrameTimeBudget;
use byroredux_core::ecs::components::collision::CollisionShape;
use byroredux_plugin::esm::records::actor::head_part;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

type SkeletonMap = HashMap<Arc<str>, EntityId>;

#[derive(Debug)]
pub(crate) struct NpcSpawnResult {
    pub(crate) root: Option<EntityId>,
    /// Time spent actively advancing this actor.  Inter-frame time while a
    /// streaming job is parked is deliberately excluded.
    pub(crate) work_wall: Duration,
}

#[derive(Debug)]
pub(crate) enum NpcSpawnProgress {
    Pending,
    Complete(NpcSpawnResult),
}

/// Owned continuation for one placed NPC.
///
/// Record data is cloned once when the REFR begins so the continuation does
/// not borrow the cell index across frames.  Entity IDs and the shared
/// skeleton map are retained between individual NIF spawns.
pub(crate) struct NpcSpawnJob {
    npc: NpcRecord,
    race: Option<RaceRecord>,
    game: GameKind,
    ref_pos: Vec3,
    ref_rot: Quat,
    ref_scale: f32,
    state: NpcSpawnState,
    work_wall: Duration,
    /// P3 player-body attach: the job assembles the *player's* visual body
    /// off `NPC_ 0x7`. The player entity already carries its identity
    /// (FormID sentinel, ActorValues, Inventory/EquipmentSlots, scene-alias
    /// candidate), so the placement root gets no identity stamps, no AI
    /// package, no loot-appearance state, and no bone colliders or ragdoll
    /// template — the player's physics presence stays the Character-mode
    /// capsule, and interaction/combat rays keep excluding exactly one body.
    /// See `crate::player_body`.
    player_body: bool,
}

// Runtime/Prebaked carry their whole scratch state by value; boxing them
// would add an indirection to every spawn-phase advance for no memory win
// (one spawner instance per in-flight NPC).
#[allow(clippy::large_enum_variant)]
enum NpcSpawnState {
    BeginRuntime,
    BeginPrebaked { plugin_name: String },
    Runtime(Box<RuntimeNpcState>),
    Prebaked(PrebakedNpcState),
    Done,
}

// #5091 — the two spawn arms are separate state machines and now live
// in their own files; this module keeps the job driver, the shared
// placement / parenting helpers, and the tests.
mod prebaked;
mod runtime;

use prebaked::{PrebakedNpcState, PrebakedPhase, advance_prebaked_unit, prepare_prebaked_state};
use runtime::{RuntimeNpcState, RuntimePhase, advance_runtime_unit, prepare_runtime_state};


enum UnitOutcome {
    Continue,
    Complete(Option<EntityId>),
}

impl NpcSpawnJob {
    /// Begin a kf-era spawn (Oblivion / FO3 / FNV) — M41.0 Phase 1b.
    /// `advance` walks skeleton + body + head-part + armor NIFs one at a
    /// time under a caller-supplied [`crate::cell_loader::FrameTimeBudget`],
    /// yielding [`NpcSpawnProgress::Pending`] when the budget runs out and
    /// [`NpcSpawnProgress::Complete`] with the placement-root `EntityId`
    /// once the whole actor is assembled. An unlimited budget drives it to
    /// completion in one call — the shape a synchronous caller wants;
    /// exterior streaming instead retains the job across frames and resumes
    /// it with a fresh per-frame budget.
    ///
    /// `CellRoot` ownership stays outside this API: synchronous callers
    /// stamp the final entity range themselves, while EXAL stamps every
    /// yielded range before returning to the render loop.
    pub(crate) fn runtime(
        npc: &NpcRecord,
        race: Option<&RaceRecord>,
        game: GameKind,
        ref_pos: Vec3,
        ref_rot: Quat,
        ref_scale: f32,
    ) -> Self {
        Self {
            npc: npc.clone(),
            race: race.cloned(),
            game,
            ref_pos,
            ref_rot,
            ref_scale,
            state: NpcSpawnState::BeginRuntime,
            work_wall: Duration::ZERO,
            player_body: false,
        }
    }

    /// Mark this job as assembling the player's body (`crate::player_body`).
    /// Same phase machine, stripped of everything that would duplicate the
    /// player entity's already-stamped state or add physics presence beside
    /// the Character-mode capsule.
    pub(crate) fn into_player_body(mut self) -> Self {
        self.player_body = true;
        self
    }

    /// Begin a pre-baked-FaceGen spawn (Skyrim / FO4 / FO76 / Starfield) —
    /// M41.0 Phase 4. Same [`Self::advance`] budget/yield contract as
    /// [`Self::runtime`].
    ///
    /// Pre-baked path: `meshes\actors\character\facegendata\facegeom\
    /// <plugin>\<formid:08x>.nif` carries the per-NPC **head only**
    /// (matching Bethesda's FaceGen SDK head-only bake convention — a real
    /// vanilla FaceGeom NIF has no torso/limb geometry; see #2093 /
    /// SKY-D3-NEW-01) — no FaceGen morph evaluator (the SDK pre-applies the
    /// slider table before shipping). Body coverage comes from
    /// `RACE.WNAM`'s default skin ARMO (equipped as the lowest-priority
    /// layer in [`super::build_npc_equip_state`]) plus whatever OTFT/CNTO
    /// armor resolves on top of it. Skeleton load + skinning resolution
    /// stays identical to the kf-era path; the head NIF replaces the
    /// race-default head only.
    ///
    /// Skyrim+ vanilla ships zero `.kf` files. Pre-baked-track NPCs expose
    /// their skeleton root as a Havok animation target; supported IDLE
    /// events are resolved from `.hkx` by the archive-backed runtime.
    ///
    /// `plugin_name` is the plugin that owns the **face**: the `<plugin>`
    /// segment above belongs to the "Use Traits" terminal `npc` inherits its
    /// race, gender and face from (the shell itself when it inherits none),
    /// and the `<formid>` is that terminal's (#6113).
    pub(crate) fn prebaked(
        npc: &NpcRecord,
        game: GameKind,
        plugin_name: &str,
        ref_pos: Vec3,
        ref_rot: Quat,
        ref_scale: f32,
    ) -> Self {
        Self {
            npc: npc.clone(),
            race: None,
            game,
            ref_pos,
            ref_rot,
            ref_scale,
            state: NpcSpawnState::BeginPrebaked {
                plugin_name: plugin_name.to_owned(),
            },
            work_wall: Duration::ZERO,
            player_body: false,
        }
    }

    /// Advance through as many actor parts as the caller's frame budget admits.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn advance(
        &mut self,
        world: &mut World,
        ctx: &mut VulkanContext,
        tex_provider: &TextureProvider,
        mut mat_provider: Option<&mut MaterialProvider>,
        idle_pool: &[u32],
        index: &EsmIndex,
        budget: &mut FrameTimeBudget,
    ) -> NpcSpawnProgress {
        let call_t0 = Instant::now();
        loop {
            if budget.should_yield() {
                self.work_wall += call_t0.elapsed();
                log::debug!(
                    "EXAL NPC {:08X}: yielding before {} ({:.1}ms active work total)",
                    self.npc.form_id,
                    self.state.unit_name(),
                    self.work_wall.as_secs_f64() * 1000.0,
                );
                return NpcSpawnProgress::Pending;
            }

            let unit_name = self.state.unit_name();
            let unit_t0 = Instant::now();
            let outcome = match &mut self.state {
                NpcSpawnState::BeginRuntime => {
                    if !self.game.has_runtime_facegen_recipe() {
                        UnitOutcome::Complete(None)
                    } else {
                        self.state = NpcSpawnState::Runtime(Box::new(prepare_runtime_state(
                            world,
                            &self.npc,
                            self.race.as_ref(),
                            self.game,
                            self.ref_pos,
                            self.ref_rot,
                            self.ref_scale,
                            index,
                            self.player_body,
                        )));
                        UnitOutcome::Continue
                    }
                }
                NpcSpawnState::BeginPrebaked { plugin_name } => {
                    if !self.game.uses_prebaked_facegen() {
                        UnitOutcome::Complete(None)
                    } else {
                        self.state = NpcSpawnState::Prebaked(prepare_prebaked_state(
                            world,
                            &self.npc,
                            self.game,
                            plugin_name,
                            self.ref_pos,
                            self.ref_rot,
                            self.ref_scale,
                            index,
                            self.player_body,
                        ));
                        UnitOutcome::Continue
                    }
                }
                NpcSpawnState::Runtime(state) => advance_runtime_unit(
                    state,
                    world,
                    ctx,
                    &self.npc,
                    tex_provider,
                    mat_provider.as_deref_mut(),
                    idle_pool,
                    index,
                ),
                NpcSpawnState::Prebaked(state) => advance_prebaked_unit(
                    state,
                    world,
                    ctx,
                    &self.npc,
                    tex_provider,
                    mat_provider.as_deref_mut(),
                    index,
                ),
                NpcSpawnState::Done => {
                    unreachable!("a completed NPC continuation cannot be advanced again")
                }
            };
            log::debug!(
                "EXAL NPC {:08X}: completed {} unit in {:.1}ms",
                self.npc.form_id,
                unit_name,
                unit_t0.elapsed().as_secs_f64() * 1000.0,
            );
            budget.complete_unit();

            if let UnitOutcome::Complete(root) = outcome {
                self.state = NpcSpawnState::Done;
                self.work_wall += call_t0.elapsed();
                return NpcSpawnProgress::Complete(NpcSpawnResult {
                    root,
                    work_wall: self.work_wall,
                });
            }
        }
    }
}

impl NpcSpawnState {
    fn unit_name(&self) -> &'static str {
        match self {
            Self::BeginRuntime | Self::BeginPrebaked { .. } => "placement setup",
            Self::Runtime(state) => match state.phase {
                RuntimePhase::Skeleton => "skeleton",
                RuntimePhase::Body(_) => "body part",
                RuntimePhase::Head => "head",
                RuntimePhase::Hair => "hair",
                RuntimePhase::Brow => "brow",
                RuntimePhase::Eye(_) => "eye",
                RuntimePhase::HeadSubPart(_) => "head sub-part",
                RuntimePhase::Armor(_) => "armor",
                RuntimePhase::Finalize => "finalization",
            },
            Self::Prebaked(state) => match state.phase {
                PrebakedPhase::Skeleton => "skeleton",
                PrebakedPhase::Facegen => "pre-baked FaceGen",
                PrebakedPhase::HeadParts(_) => "head-part fallback",
                PrebakedPhase::Armor(_) => "armor",
                PrebakedPhase::Finalize => "finalization",
            },
            Self::Done => "completed actor",
        }
    }
}


/// P2 combat tail — the race editor id is the family discriminator
/// (`DraugrRace…`); humans never match, so only draugr get combat takes.
/// Case-insensitive because editor ids are authoring text. Shared by both
/// spawn paths (#4700): Draugr are Skyrim-only, so the pre-baked path is
/// the one that actually meets them.
fn is_draugr_race(race: Option<&RaceRecord>) -> bool {
    race.is_some_and(|race| race.editor_id.to_ascii_lowercase().contains("draugr"))
}



/// Apply an equip-time biped mask before the scene builder uploads meshes.
/// Unsupported geometry paths simply report no triangle/body-part association
/// and remain unchanged, preserving a safe visual fallback for formats that
/// carry no classic dismember or FO4-family sub-index segmentation metadata.
fn hide_skin_partitions(scene: &mut byroredux_nif::import::ImportedScene, hidden_biped_mask: u32) {
    let removed: usize = scene
        .meshes
        .iter_mut()
        .map(|mesh| mesh.hide_skin_partitions(hidden_biped_mask))
        .sum();
    if removed > 0 {
        log::debug!(
            "NPC skin equip mask {hidden_biped_mask:#010X}: hid {removed} displaced triangle(s)"
        );
    }
}

/// #4457 — the population boundary. Resolves every TPLT template category
/// ONCE (`ResolvedNpc::resolve`) and hands the result to each stamp, so a
/// stamp cannot read the shell's raw fields by accident and a new consumer
/// must go through the resolved type. Returns the placement root with the
/// resolved records so the caller's equip/AI work reuses the same view.
///
/// `player_body` roots get transform + name only: every identity stamp
/// below already has its player-entity counterpart (stamped by
/// `inventory::attach_to_player` from the same `NPC_ 0x7` record), and a
/// second actor carrying `ActorValues`/`FactionRanks` beside the player
/// would be a phantom target for AI and combat scans.
fn spawn_placement_root<'a>(
    world: &mut World,
    npc: &'a NpcRecord,
    ref_pos: Vec3,
    ref_rot: Quat,
    ref_scale: f32,
    index: &'a EsmIndex,
    player_body: bool,
) -> (EntityId, byroredux_plugin::equip::ResolvedNpc<'a>) {
    // #7465 — an actor a script enabled in a loaded cell is built into the
    // entity it already has, which its scripts, their variables and the
    // aliases bound to it know.
    let placement_root = match crate::cell_loader::enabled::take_actor_root(world) {
        Some(root) => {
            world.remove::<crate::components::PlacementContentWithheld>(root);
            root
        }
        None => world.spawn(),
    };
    world.insert(placement_root, Transform::new(ref_pos, ref_rot, ref_scale));
    world.insert(
        placement_root,
        GlobalTransform::new(ref_pos, ref_rot, ref_scale),
    );
    if !npc.editor_id.is_empty() {
        let symbol = {
            let mut pool = world.resource_mut::<StringPool>();
            pool.intern(&npc.editor_id)
        };
        world.insert(placement_root, Name(symbol));
    }
    // #7193 — the player's level at spawn: an Oblivion actor's leveled gear and spells resolve against it.
    let resolved = byroredux_plugin::equip::ResolvedNpc::resolve(npc, index)
        .with_player_level(crate::npc_spawn::stamps::player_level_for_spawn(world, index));
    // #8108 — for the readers that only know this actor's base form.
    if let Some(pick) = npc.leveled_pick {
        world.insert(placement_root, byroredux_scripting::GeneratedActor { pick, traits: resolved.r#traits.form_id });
    }
    if player_body {
        return (placement_root, resolved);
    }
    // Skyrim and later put creatures in NPC_ and identify them on their race.
    // Keep the NPC_ body recipe, but apply the actor-kind gate for furniture.
    if index.races.get(&resolved.r#traits.race_form_id).is_some_and(|race| race.keywords.iter().any(|id| {
        index.keywords.get(id).is_some_and(|keyword| {
            keyword.editor_id.eq_ignore_ascii_case("ActorTypeCreature")
                || keyword.editor_id.eq_ignore_ascii_case("ActorTypeAnimal")
        })
    })) {
        world.insert(placement_root, byroredux_core::ecs::components::CreatureActor);
    }

    // #5391 — the authored placement, kept fixed for "near editor
    // location" packages however far later packages walk the actor.
    world.insert(
        placement_root,
        byroredux_core::ecs::components::EditorPlacement {
            translation: ref_pos,
        },
    );
    stamp_faction_ranks(world, placement_root, &resolved);
    // #4817 — `CombatDisposition` is NOT stamped here: this root is live for
    // every frame the job yields, before its body loads and before the
    // caller restores a parked `Dead`. It lands in `arm_combat_disposition`
    // at finalize instead.
    stamp_actor_values(world, placement_root, &resolved, index);
    stamp_spell_list(world, placement_root, &resolved, index);
    stamp_creature_attack(world, placement_root, &resolved);
    stamp_character_components(world, placement_root, &resolved, index);
    // M47.2 — Essential / Protected, from the "Use Base Data" terminal; the
    // race (for an authored recovery time, #6259) from the "Use Traits" one.
    let race = index.races.get(&resolved.r#traits.race_form_id);
    if let Some(protection) =
        byroredux_scripting::ActorProtection::from_record(resolved.base_data, race)
    {
        world.insert(placement_root, protection);
    }
    (placement_root, resolved)
}

/// One armor mesh queued for the Armor phase — shared by the runtime and
/// pre-baked state machines (#5312), which used to carry two field-identical
/// structs built by three copies of the same `map`.
pub(super) struct SpawnArmor {
    pub(super) model_path: String,
    /// The form the mesh resolved from, after leveled-list expansion.
    pub(super) resolved_fid: u32,
    /// The form the OTFT/CNTO entry named before expansion — the
    /// provenance a miss log needs to point at the authoring row.
    pub(super) source_fid: u32,
    pub(super) hidden_biped_mask: u32,
    pub(super) ownership: NpcEquipmentPart,
}

impl SpawnArmor {
    /// Convert the equip resolution's armor list into Armor-phase units for
    /// the actor rooted at `placement_root`.
    pub(super) fn collect(
        placement_root: EntityId,
        armor_to_spawn: Vec<ResolvedArmor<'_>>,
    ) -> Vec<Self> {
        armor_to_spawn
            .into_iter()
            .map(|armor| Self {
                ownership: NpcEquipmentPart {
                    actor: placement_root,
                    form_id: armor.form_id,
                    intrinsic_skin: armor.intrinsic_skin,
                    hidden_biped_mask: armor.hidden_biped_mask,
                },
                model_path: armor.model_path.to_owned(),
                resolved_fid: armor.form_id,
                source_fid: armor.source_form_id,
                hidden_biped_mask: armor.hidden_biped_mask,
            })
            .collect()
    }
}

/// The Armor phase's per-piece unit, shared by both arms (#5312): extract
/// the model, load it onto the actor's skeleton with the displaced-skin
/// partitions hidden, parent it as an equipment part, and track it for the
/// loot-appearance restore. Returns whether the model was found in the
/// archives; a miss is logged by the caller, which owns the actor identity
/// for the message.
#[allow(clippy::too_many_arguments)] // the pieces of one spawn unit; a struct would just re-name them
fn spawn_armor_unit(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
    skel_map: &SkeletonMap,
    appearance: &mut NpcLootAppearance,
    equipped_armor_count: &mut u32,
    armor: &SpawnArmor,
) -> bool {
    let hidden_biped_mask = armor.hidden_biped_mask;
    let mut hide_displaced_skin = |scene: &mut byroredux_nif::import::ImportedScene| {
        hide_skin_partitions(scene, hidden_biped_mask);
    };
    let pre_spawn: Option<&mut dyn FnMut(&mut byroredux_nif::import::ImportedScene)> =
        (hidden_biped_mask != 0).then_some(&mut hide_displaced_skin);
    // #6124 — the bytes are read only if the import cache lacks this armour.
    let Some((_, root, _)) = load_nif_extracting_with_skeleton(
        world,
        ctx,
        &armor.model_path,
        tex_provider,
        mat_provider,
        Some(skel_map),
        None,
        pre_spawn,
    ) else {
        return false;
    };
    if let Some(root) = root {
        parent_equipment_part(world, root, armor.ownership);
        if !armor.ownership.intrinsic_skin || armor.hidden_biped_mask != 0 {
            appearance.original_roots.push(root);
        }
        *equipped_armor_count += 1;
    }
    true
}

/// What [`spawn_skeleton_unit`] found.
enum SkeletonUnit {
    /// The skeleton NIF is not in the archives; the caller completes the
    /// spawn with the placement root alone (equip state retained).
    Missing,
    Loaded {
        root: Option<EntityId>,
        skel_map: SkeletonMap,
    },
}

/// The Skeleton phase's shared core (#5312): extract → load → parent under
/// the placement root → install the fallback ragdoll template. Player
/// bodies get no bone colliders: the bone bodies are separate Rapier bodies
/// mapped to the actor through `ActorColliderOwner`, and every
/// interaction/occlusion/combat ray excludes exactly one body — the
/// player's capsule. Keyframed bone bodies beside it would intercept those
/// rays and make the player target/occlude against itself. The post-spawn
/// pass in `crate::player_body` strips any bhk-derived collision components
/// the skeleton import created.
#[allow(clippy::too_many_arguments)] // the pieces of one spawn unit; a struct would just re-name them
fn spawn_skeleton_unit(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
    npc: &NpcRecord,
    skel_path: &str,
    placement_root: EntityId,
    player_body: bool,
) -> SkeletonUnit {
    // #6124 — every NPC after the first finds the skeleton in the import cache.
    let Some((_, root, skel_map)) = load_nif_extracting_with_skeleton(
        world,
        ctx,
        skel_path,
        tex_provider,
        mat_provider,
        None,
        None,
        None,
    ) else {
        log::warn!(
            "NPC {:08X} ({}): skeleton '{}' not found in archives — skipping mesh spawn \
             (equip state retained)",
            npc.form_id,
            npc.editor_id,
            skel_path,
        );
        return SkeletonUnit::Missing;
    };
    settle_accumulation_roots(world, &skel_map);
    let fallback_collider = if player_body {
        None
    } else {
        keyframe_live_ragdoll_bones(world, placement_root, &skel_map)
    };
    if let Some(root) = root {
        parent_skeleton(world, placement_root, root);
        if let Some(collider) = fallback_collider {
            // #6070 — a skeleton that authors its own articulation (FO4's
            // `bhkRagdollSystem` blob) already carries a decoded template;
            // the one-body corpse stand-in is for skeletons with none.
            if world.get::<crate::ragdoll::RagdollTemplate>(root).is_none() {
                install_fallback_ragdoll_template(world, root, collider);
            }
        }
    } else {
        log::debug!(
            "NPC {:08X}: skeleton '{}' produced no root entity",
            npc.form_id,
            skel_path,
        );
    }
    SkeletonUnit::Loaded { root, skel_map }
}

/// Start each accumulation root at identity, as Gamebryo does for a character whose motion it
/// accumulates: "The transform on the found root is pushed to its non-accum child node when
/// bMoveAccumTransformToChild is true. This adjustment ensures the initial transform on the
/// accumulation root is identity" (Gamebryo 3.2 SDK, `NiControllerManager`; true by default).
/// The root is a node with a child named after it plus " NonAccum".
///
/// Clips are authored against that arrangement. FO3/FNV idle has no track for the root, so a
/// root left at its bind pose added its quarter turn to the clip's, and the body stood sideways
/// until another clip happened to key the root (#7444). At rest no bone moves in the world.
fn settle_accumulation_roots(world: &mut World, skel_map: &SkeletonMap) {
    // Names match ignoring case, as `Name`s do: a spawn's map keeps the authored case, a
    // subtree's comes lowercased from the `StringPool`. Neither differs from another file's,
    // which is what `name_lookup`'s fallback reports (#2458), so the match is made here (#7466).
    let by_name: HashMap<String, EntityId> =
        skel_map.iter().map(|(name, &entity)| (name.to_ascii_lowercase(), entity)).collect();
    let pairs: Vec<(EntityId, EntityId)> = by_name
        .iter()
        .filter_map(|(name, &root)| {
            let child = *by_name.get(&format!("{name} nonaccum"))?;
            (world.get::<Parent>(child).map(|parent| parent.0) == Some(root)).then_some((root, child))
        })
        .collect();
    for (root, child) in pairs {
        let (Some(of_root), Some(of_child)) =
            (world.get::<Transform>(root).map(|t| *t), world.get::<Transform>(child).map(|t| *t))
        else {
            continue;
        };
        world.insert(root, crate::ragdoll_pose::SettledAccumRoot);
        // Nothing to move, and no turn to record, when the root already is at identity.
        if of_root.translation == Vec3::ZERO && of_root.rotation == Quat::IDENTITY && of_root.scale == 1.0 {
            continue;
        }
        let (translation, rotation, scale) = GlobalTransform::compose_trs(
            of_root.translation,
            of_root.rotation,
            of_root.scale,
            of_child.translation,
            of_child.rotation,
            of_child.scale,
        );
        if let Some(mut transforms) = world.query_mut::<Transform>() {
            if let Some(local) = transforms.get_mut(child) {
                *local = Transform::new(translation, rotation, scale);
            }
            if let Some(local) = transforms.get_mut(root) {
                *local = Transform::IDENTITY;
            }
        }
        world.insert(child, crate::ragdoll_pose::AccumRootBind(of_root.rotation));
    }
}

/// [`settle_accumulation_roots`] for a loaded subtree that came with no skeleton name map: the
/// loose-file viewer's, before it plays a `.kf` on it.
pub(crate) fn settle_loaded_subtree(world: &mut World, root: EntityId) {
    let names = crate::anim_convert::build_subtree_name_map(world, root);
    let skel_map: SkeletonMap = {
        let pool = world.resource::<byroredux_core::string::StringPool>();
        names
            .iter()
            .filter_map(|(&symbol, &entity)| pool.resolve(symbol).map(|name| (Arc::from(name), entity)))
            .collect()
    };
    settle_accumulation_roots(world, &skel_map);
}

fn parent_equipment_part(world: &mut World, part_root: EntityId, ownership: NpcEquipmentPart) {
    parent_part(world, ownership.actor, part_root);
    world.insert(part_root, ownership);
}

/// Attach a worn or body part to `placement_root` as a visual-only subtree (#7815).
///
/// A part's NIF can author a Dynamic `bhkRigidBody` on its own root — a shield's worn model is
/// also the world object — and the import turns it into a `CollisionShape` + `RigidBodyData`. Left
/// on, the next physics tick registers a free body whose pose is written back over the part's
/// local `Transform`, so the part stays where the actor first stood. A worn part never owns
/// physics, so every attach path strips it here, the part root included. The skeleton is the
/// exception ([`parent_skeleton`]): its bones carry the ragdoll bodies.
pub(super) fn parent_part(world: &mut World, placement_root: EntityId, part_root: EntityId) {
    strip_part_collision(world, part_root);
    parent_skeleton(world, placement_root, part_root);
}

/// Remove the collision components the NIF import created on `part_root` and everything below it.
fn strip_part_collision(world: &mut World, part_root: EntityId) {
    for entity in byroredux_core::ecs::collect_subtree(world, part_root) {
        world.remove::<CollisionShape>(entity);
        world.remove::<RigidBodyData>(entity);
    }
}

/// [`parent_part`] without the collision strip, for the skeleton, whose bones keep their bodies.
pub(super) fn parent_skeleton(world: &mut World, placement_root: EntityId, part_root: EntityId) {
    world.insert(part_root, Parent(placement_root));
    add_child(world, placement_root, part_root);
    // A yielded actor can render for several frames before finalization.
    // Keep each newly attached mesh on the actor layer immediately rather
    // than exposing an Architecture-layer transient. Tag from `part_root`,
    // not `placement_root` (#2276 / PERF-D7-02): every previously attached
    // part was already tagged by its own `parent_part` call, so re-walking
    // the whole growing subtree from the actor root on each of the ~11-16
    // attaches per NPC just re-tags entities that are already correct.
    // `part_root`'s own subtree (just loaded this tick, never tagged) is
    // the only part that's actually new.
    tag_descendants_as_actor(world, part_root);
}

// ── #5794 — the shared finalize tail ─────────────────────────────────
//
// Both resumable paths (runtime mesh, pre-baked) ended in hand-copied
// tails, and the copies drifted in history: the Draugr combat marker
// landed on the runtime arm only (ec3a18d2f) and the pre-baked path
// "stayed silent on Skyrim, the only game with Draugr" until #4700
// caught it up two days later. Every per-actor component below is now
// attached in exactly one place; the arms keep only what is genuinely
// path-specific (idle/walk clip selection, inventory slots).

/// The skeleton attach every finalize tail performs: animation targeting,
/// the retained bone map for mid-life gear imports (P3), and the Draugr
/// combat-clip family marker (#4700). `draugr` already carries the
/// player-body exclusion — pass `combat_anim_draugr && !player_body`.
pub(super) fn attach_skeleton_runtime(
    world: &mut World,
    placement_root: EntityId,
    skeleton_root: EntityId,
    skel_map: &SkeletonMap,
    draugr: bool,
) {
    world.insert(
        placement_root,
        crate::components::AnimationTarget {
            skeleton_root,
            consumed_idle_serial: 0,
        },
    );
    world.insert(
        placement_root,
        crate::npc_spawn::NpcSkeletonBones(skel_map.clone()),
    );
    if draugr {
        world.insert(placement_root, crate::components::DraugrCombatAnim::default());
    }
}

/// The walk pair (`WalkAnimation` + `WalkSpeed`) both tails attach for a
/// resolved walk clip: the authored-stride speed and the spawn position
/// the walk system diffs against.
pub(super) fn attach_walk_animation(world: &mut World, placement_root: EntityId, handle: u32) {
    let walk_speed = crate::npc_spawn::walk_speed_for(world, handle);
    let last_pos = world
        .query::<Transform>()
        .and_then(|q| q.get(placement_root).map(|t| t.translation))
        .unwrap_or_default();
    world.insert(
        placement_root,
        crate::components::WalkAnimation {
            walk_handle: handle,
            walking: false,
            last_pos,
            captured: None,
            transition_secs: 0.0,
        },
    );
    world.insert(placement_root, crate::components::WalkSpeed(walk_speed));
}

/// The actor finish: AI package behavior + combat disposition (skipped
/// for player bodies), actor tagging, and the loot-appearance restore.
pub(super) fn finish_actor(
    world: &mut World,
    npc: &NpcRecord,
    index: &EsmIndex,
    placement_root: EntityId,
    player_body: bool,
    appearance: &mut NpcLootAppearance,
    skel_map: &SkeletonMap,
) {
    if !player_body {
        let resolved = byroredux_plugin::equip::ResolvedNpc::resolve(npc, index);
        super::ai_package::apply_ai_package_behavior(world, placement_root, &resolved, index);
        super::arm_combat_disposition(world, placement_root, &resolved);
    }
    // Eviction state restores in stamp_quest_reference after the caller
    // assigns the placed ACHR identity.
    super::tag_descendants_as_actor(world, placement_root);
    if !player_body {
        super::loot_appearance::install(
            world,
            placement_root,
            std::mem::take(appearance),
            skel_map,
        );
    }
}

/// One armor-phase step shared by both resumable paths: spawn the queued
/// unit or log the archive miss. The enum-specific phase transition stays
/// in the caller (`PrebakedPhase::Armor` / `RuntimePhase::Armor`).
// The argument list mirrors `spawn_armor_unit` plus the logging identity
// (npc); folding them into a struct would split one armor step across two
// shapes for the two call sites (#5794).
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_armor_or_log(
    world: &mut World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
    npc: &NpcRecord,
    skel_map: &SkeletonMap,
    appearance: &mut NpcLootAppearance,
    equipped_armor_count: &mut u32,
    armor: &SpawnArmor,
) {
    if !spawn_armor_unit(
        world,
        ctx,
        tex_provider,
        mat_provider,
        skel_map,
        appearance,
        equipped_armor_count,
        armor,
    ) {
        log::debug!(
            "NPC {:08X} ({}): armor {:08X} (from CNTO {:08X}) \
             model '{}' not in archives",
            npc.form_id,
            npc.editor_id,
            armor.resolved_fid,
            armor.source_fid,
            armor.model_path,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::prebaked::*;
    use super::runtime::*;
    use super::*;

    #[test]
    fn shared_head_mount_resolves_classic_head_case_insensitively() {
        let mut world = World::new();
        let head = world.spawn();
        let skeleton =
            std::collections::HashMap::from([(std::sync::Arc::<str>::from("bIp01 hEaD"), head)]);
        assert_eq!(shared_head_mount(&skeleton), Some(head));
    }

    /// Regression: FO3/FNV hair was parented under `Bip01 Head` with the
    /// bone's full bind basis, which the vanilla skeleton rotates 90° about
    /// the vertical axis (measured on FO3 `skeleton.nif`: head at Y 112.8,
    /// 90° about +Y in engine space). Hair meshes are authored in the
    /// actor's axes around the head pivot, so the hair rendered rotated 90°
    /// and dropped onto the neck. The mount must cancel the bind rotation.
    #[test]
    fn head_mounted_hair_keeps_actor_axes_at_the_head_pivot() {
        use byroredux_core::ecs::{Children, GlobalTransform};
        use byroredux_core::math::{Quat, Vec3};
        let mut world = World::new();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<Parent>();
        world.register::<Children>();

        let placement = world.spawn();
        let placement_rotation = Quat::from_rotation_y(0.6);
        world.insert(
            placement,
            Transform::new(Vec3::new(500.0, 20.0, -300.0), placement_rotation, 1.0),
        );
        let spine = world.spawn();
        world.insert(
            spine,
            Transform::new(Vec3::new(0.0, 90.0, 0.0), Quat::from_rotation_z(0.4), 1.0),
        );
        world.insert(spine, Parent(placement));
        add_child(&mut world, placement, spine);
        let head = world.spawn();
        world.insert(
            head,
            Transform::new(
                Vec3::new(0.0, 22.8, 0.0),
                Quat::from_rotation_z(-0.4) * Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
                1.0,
            ),
        );
        world.insert(head, Parent(spine));
        add_child(&mut world, spine, head);
        let hair = world.spawn();
        world.insert(hair, Transform::IDENTITY);

        let bind =
            bind_transform_relative_to(&world, head, placement).expect("head reaches placement");
        align_part_root_to_actor_axes(&mut world, hair, bind);
        world.insert(hair, Parent(head));
        add_child(&mut world, head, hair);
        for entity in [placement, spine, head, hair] {
            world.insert(entity, GlobalTransform::IDENTITY);
        }
        byroredux_core::ecs::make_transform_propagation_system()(&world, 0.0);

        let placement_global = *world.get::<GlobalTransform>(placement).unwrap();
        let head_global = *world.get::<GlobalTransform>(head).unwrap();
        let hair_global = *world.get::<GlobalTransform>(hair).unwrap();
        assert!(
            hair_global
                .rotation
                .angle_between(placement_global.rotation)
                < 1.0e-4,
            "hair must keep the actor's axes, not the head bone's rotated basis"
        );
        assert!((hair_global.translation - head_global.translation).length() < 1.0e-3);
        // Without the counter-rotation the hair inherits the 90° bind basis.
        assert!(
            head_global
                .rotation
                .angle_between(placement_global.rotation)
                > 1.0
        );

        // Eyes / mouth / teeth author the inverse head basis on their own
        // root. Replacing (not composing) keeps them in the actor's axes too.
        let eye = world.spawn();
        world.insert(
            eye,
            Transform::new(Vec3::ZERO, bind.rotation.inverse(), 1.0),
        );
        world.insert(eye, GlobalTransform::IDENTITY);
        align_part_root_to_actor_axes(&mut world, eye, bind);
        world.insert(eye, Parent(head));
        add_child(&mut world, head, eye);
        byroredux_core::ecs::make_transform_propagation_system()(&world, 0.0);
        let eye_global = *world.get::<GlobalTransform>(eye).unwrap();
        assert!(
            eye_global.rotation.angle_between(placement_global.rotation) < 1.0e-4,
            "a root that already cancels the head basis must not be cancelled twice"
        );
    }

    /// Mount a one-shape part (root authoring `root_rotation`, shape
    /// authoring `shape_rotation`) under the head bone of a rotated actor the
    /// way `spawn_shared_skeleton_part` does, and return the shape's world
    /// rotation next to the actor's.
    fn mounted_shape_rotation(
        root_rotation: byroredux_core::math::Quat,
        shape_rotation: byroredux_core::math::Quat,
    ) -> (byroredux_core::math::Quat, byroredux_core::math::Quat) {
        use byroredux_core::ecs::{Children, GlobalTransform, MeshHandle};
        use byroredux_core::math::{Quat, Vec3};
        let mut world = World::new();
        world.register::<Transform>();
        world.register::<GlobalTransform>();
        world.register::<Parent>();
        world.register::<Children>();
        world.register::<MeshHandle>();

        let placement = world.spawn();
        world.insert(
            placement,
            Transform::new(Vec3::new(500.0, 20.0, -300.0), Quat::from_rotation_y(0.6), 1.0),
        );
        let head = world.spawn();
        world.insert(
            head,
            Transform::new(
                Vec3::new(0.0, 112.8, 0.0),
                Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
                1.0,
            ),
        );
        world.insert(head, Parent(placement));
        add_child(&mut world, placement, head);

        let part_root = world.spawn();
        world.insert(part_root, Transform::new(Vec3::ZERO, root_rotation, 1.0));
        let shape = world.spawn();
        world.insert(shape, Transform::new(Vec3::ZERO, shape_rotation, 1.0));
        world.insert(shape, MeshHandle(1));
        world.insert(shape, Parent(part_root));
        add_child(&mut world, part_root, shape);

        let bind =
            bind_transform_relative_to(&world, head, placement).expect("head reaches placement");
        align_part_root_to_actor_axes(&mut world, part_root, bind);
        world.insert(part_root, Parent(head));
        add_child(&mut world, head, part_root);
        for entity in [placement, head, part_root, shape] {
            world.insert(entity, GlobalTransform::IDENTITY);
        }
        byroredux_core::ecs::make_transform_propagation_system()(&world, 0.0);
        let shape_rotation = world.get::<GlobalTransform>(shape).unwrap().rotation;
        let actor_rotation = world.get::<GlobalTransform>(placement).unwrap().rotation;
        (shape_rotation, actor_rotation)
    }

    /// Regression (#5157): 36 of the 67 FNV hair NIFs (female, child, ghoul)
    /// author a 180° root and the same 180° on every shape — root × shape is
    /// identity and the vertices are already in the actor's axes (measured:
    /// `hairbun.nif` Y -0.4..14.9, like male `hairmessy02.nif`). Replacing the
    /// root alone left the shapes' 180° in place, which swaps up and forward:
    /// the hair floated in front of the face.
    #[test]
    fn female_hair_with_cancelling_root_and_shape_rotations_keeps_actor_axes() {
        use byroredux_core::math::{Quat, Vec3};
        // The authored rotation, as imported (Y-up): 180° about (0, 1, -1).
        let flip = Quat::from_axis_angle(Vec3::new(0.0, 1.0, -1.0).normalize(), std::f32::consts::PI);
        let (shape, actor) = mounted_shape_rotation(flip, flip);
        assert!(
            shape.angle_between(actor) < 1.0e-3,
            "a 180° root with a 180° shape is net identity and must stay in the actor's axes"
        );
    }

    /// The male-hair authoring (identity root, identity shape) is unchanged.
    #[test]
    fn male_hair_with_identity_root_and_shape_keeps_actor_axes() {
        use byroredux_core::math::Quat;
        let (shape, actor) = mounted_shape_rotation(Quat::IDENTITY, Quat::IDENTITY);
        assert!(shape.angle_between(actor) < 1.0e-3);
    }

    /// A shape rotation that does not cancel the root's is an intentional
    /// tilt, not the female-hair authoring: it must survive the mount.
    #[test]
    fn an_intentional_shape_tilt_survives_the_head_mount() {
        use byroredux_core::math::Quat;
        let tilt = Quat::from_rotation_x(0.5);
        let (shape, actor) = mounted_shape_rotation(Quat::IDENTITY, tilt);
        assert!(
            shape.angle_between(actor * tilt) < 1.0e-3,
            "an authored tilt under an identity root must not be divided out"
        );
    }

    /// Regression: FO3 / FNV female heads rendered with the head NIF's male
    /// default skin against a female body. The race `ICON` for the head role
    /// is selected per gender; Oblivion's untagged entry serves both.
    #[test]
    fn head_texture_follows_the_race_icon_for_the_actors_gender() {
        let fallout = RaceRecord {
            head_part_textures: vec![
                (0, "Characters\\Male\\HeadHuman.dds".into(), Some(0)),
                (1, "Characters\\Head\\EarsHuman.dds".into(), Some(0)),
                (0, "Characters\\Female\\HeadHuman.dds".into(), Some(1)),
            ],
            ..Default::default()
        };
        let head = |race: &RaceRecord, game, tag| {
            head_part_texture(race, game, head_part::Role::Head, tag)
        };
        assert_eq!(
            head(&fallout, GameKind::Fallout3NV, 1).as_deref(),
            Some("Characters\\Female\\HeadHuman.dds")
        );
        assert_eq!(
            head(&fallout, GameKind::Fallout3NV, 0).as_deref(),
            Some("Characters\\Male\\HeadHuman.dds")
        );
        let oblivion = RaceRecord {
            head_part_textures: vec![(0, "Characters\\Imperial\\HeadHuman.dds".into(), None)],
            ..Default::default()
        };
        for tag in [0, 1] {
            assert_eq!(
                head(&oblivion, GameKind::Oblivion, tag).as_deref(),
                Some("Characters\\Imperial\\HeadHuman.dds")
            );
        }
    }

    /// The FO3 / FNV `HairTint` shader formula (`2 * lerp(0.5, tint, mask)`).
    #[test]
    fn fallout_hair_tint_is_a_masked_x2_overlay_around_neutral_grey() {
        // Neutral HairTint leaves the texture as authored.
        assert_eq!(fallout_hair_tint_factor([0.5; 3], 1.0), [1.0; 3]);
        // A masked-out vertex ignores the tint entirely.
        assert_eq!(fallout_hair_tint_factor([0.9, 0.1, 0.3], 0.0), [1.0; 3]);
        // MegatonMoriartysCustomer01's HCLR (7, 6, 5): twice the plain
        // multiply the old path applied.
        let tint = [7.0 / 255.0, 6.0 / 255.0, 5.0 / 255.0];
        let factor = fallout_hair_tint_factor(tint, 1.0);
        for (f, t) in factor.iter().zip(tint) {
            assert!((f - 2.0 * t).abs() < 1.0e-6);
        }
    }

    /// Regression: FO3 hair rendered teal. Its vertex colours are a tint mask
    /// (measured on `hairmessy02.nif`: R 0.30-0.55, G = B = 1), which the lit
    /// path multiplied into the albedo as a colour. The bake replaces them
    /// with the shader's per-vertex tint factor, which is grey for a grey
    /// HCLR regardless of the mask's other channels.
    #[test]
    fn fallout_hair_bake_replaces_the_mask_colours_with_the_tint_factor() {
        use byroredux_nif::import::ImportedMesh;
        let mesh = |positions: usize, colors: Vec<[f32; 4]>| {
            ImportedMesh::from_geometry(
                vec![[0.0; 3]; positions],
                colors,
                Vec::new(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            )
        };
        let mut meshes = vec![
            mesh(2, vec![[0.3, 1.0, 1.0, 1.0], [0.55, 1.0, 1.0, 0.5]]),
            mesh(3, Vec::new()),
        ];
        // The shader authors the `Hair` bit on both (#6130).
        for mesh in &mut meshes {
            mesh.material.fallout_hair = true;
        }
        bake_fallout_hair_tint(&mut meshes, Some([0.25; 3]));
        assert_eq!(
            meshes[0].colors,
            vec![[0.5, 0.5, 0.5, 1.0], [0.5, 0.5, 0.5, 0.5]]
        );
        assert_eq!(meshes[1].colors, vec![[0.5, 0.5, 0.5, 1.0]; 3]);

        let mut neutral = vec![mesh(1, vec![[0.3, 1.0, 1.0, 1.0]])];
        neutral[0].material.fallout_hair = true;
        bake_fallout_hair_tint(&mut neutral, None);
        assert_eq!(neutral[0].colors, vec![[1.0, 1.0, 1.0, 1.0]]);
    }

    /// #6130 — the mask is baked into meshes that author the `Hair` bit, not
    /// into every mesh of a hair NIF: glasses and powdered wigs live in the
    /// same folder (18 of 105 in vanilla FO3 / FNV) and author none.
    #[test]
    fn fallout_hair_bake_leaves_meshes_without_the_hair_bit_alone() {
        use byroredux_nif::import::ImportedMesh;
        let colours = vec![[0.3, 0.9, 0.2, 1.0]];
        let mut meshes = vec![
            ImportedMesh::from_geometry(vec![[0.0; 3]], colours.clone(), Vec::new(), Vec::new(), Vec::new(), Vec::new()),
            ImportedMesh::from_geometry(vec![[0.0; 3]], colours.clone(), Vec::new(), Vec::new(), Vec::new(), Vec::new()),
        ];
        meshes[0].material.fallout_hair = true;
        bake_fallout_hair_tint(&mut meshes, Some([0.25; 3]));
        assert_ne!(meshes[0].colors, colours, "the hair mesh is baked");
        assert_eq!(meshes[1].colors, colours, "the glasses keep their own colours");
    }

    /// Regression: FaceGen noses rendered broken. EGM deltas are Z-up (as
    /// authored), the importer's head vertices are Y-up, and the deltas were
    /// added raw — so a Gamebyro up/down delta moved vertices forward/back and
    /// vice versa. They must go through the importer's own mapping first.
    #[test]
    fn egm_deltas_are_applied_in_the_imported_vertex_frame() {
        use byroredux_core::math::coord::zup_to_yup_pos;
        let morph = |delta: [f32; 3]| byroredux_facegen::EgmMorph {
            scale: 1.0,
            deltas: vec![delta],
        };
        // A vertex imported from Gamebyro (1, 2, 3).
        let base = [zup_to_yup_pos([1.0, 2.0, 3.0])];
        for delta in [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [0.5, -0.25, 2.0]] {
            let mut morphs = [morph(delta)];
            let allocation = morphs[0].deltas.as_ptr();
            yup_egm_morphs(&mut morphs);
            assert_eq!(allocation, morphs[0].deltas.as_ptr());
            let got = byroredux_facegen::apply_morphs(&base, &morphs, &[1.0])[0];
            // Same result as morphing in Gamebyro space, then importing.
            let want = zup_to_yup_pos([1.0 + delta[0], 2.0 + delta[1], 3.0 + delta[2]]);
            for (g, w) in got.iter().zip(want) {
                assert!(
                    (g - w).abs() < 1.0e-6,
                    "delta {delta:?}: {got:?} vs {want:?}"
                );
            }
        }
        // Gamebyro up (+Z) is engine up (+Y).
        let mut morphs = [morph([0.0, 0.0, 1.0])];
        yup_egm_morphs(&mut morphs);
        let up = byroredux_facegen::apply_morphs(&base, &morphs, &[1.0])[0];
        assert!(up[1] > base[0][1]);
    }

    #[test]
    fn runtime_facegen_head_parts_mount_on_the_head_bone() {
        // Oblivion's loose head parts sit around a zero pivot like FO3 / FNV's: on the placement
        // root they render between the actor's feet.
        assert!(head_parts_use_head_bone_mount(GameKind::Fallout3NV));
        assert!(head_parts_use_head_bone_mount(GameKind::Oblivion));
        assert!(!head_parts_use_head_bone_mount(GameKind::Skyrim));
    }

    #[test]
    fn prebaked_skeleton_uses_inherited_race_and_gender() {
        let mut index = EsmIndex {
            game: GameKind::Skyrim,
            ..Default::default()
        };
        index.races.insert(
            2,
            RaceRecord {
                skeleton_models: ["male.nif".into(), "female.nif".into()],
                ..Default::default()
            },
        );
        index.npcs.insert(
            3,
            NpcRecord {
                form_id: 3,
                race_form_id: 2,
                acbs_flags: 1,
                ..Default::default()
            },
        );
        let shell = NpcRecord {
            form_id: 4,
            race_form_id: 99,
            acbs_flags: 0,
            template_form_id: 3,
            template_flags: byroredux_plugin::equip::TEMPLATE_FLAG_USE_TRAITS,
            ..Default::default()
        };
        let mut world = World::new();
        let state = prepare_prebaked_state(
            &mut world,
            &shell,
            GameKind::Skyrim,
            "Skyrim.esm",
            Vec3::ZERO,
            Quat::IDENTITY,
            1.0,
            &index,
            false,
        );
        assert_eq!(state.skeleton_path.as_deref(), Some(r"meshes\female.nif"));
    }

    /// #7465 — the build of an actor a script enabled fills the root the
    /// reference already has; every other build spawns its own.
    #[test]
    fn an_enabled_actor_is_built_into_its_waiting_root() {
        use crate::cell_loader::enabled::{hand_root_to_actor_build, spawn_withheld_actor, RealizingPlacementRoots};
        use byroredux_core::ecs::components::FormIdComponent;
        const ACHR: u32 = 0x0014_0CAE;
        let index = EsmIndex { game: GameKind::Skyrim, ..Default::default() };
        let npc = NpcRecord { form_id: 4, ..Default::default() };
        let mut world = World::new();
        world.insert_resource(byroredux_core::form_id::FormIdPool::new());
        let placed = byroredux_plugin::esm::cell::PlacedRef::at(ACHR, 4, [0.0; 3], [0.0; 3]);
        let root = spawn_withheld_actor(&mut world, &placed, &Default::default(), Vec3::ZERO, Quat::IDENTITY, 1.0);
        let fid = world.get::<FormIdComponent>(root).expect("the reference identity").0;
        world.insert_resource(RealizingPlacementRoots::new([(fid, root)]));
        hand_root_to_actor_build(&world, ACHR);

        let build = |world: &mut World, at: Vec3| {
            prepare_prebaked_state(world, &npc, GameKind::Skyrim, "Skyrim.esm", at, Quat::IDENTITY, 1.0, &index, false)
                .placement_root
        };
        let placed_at = Vec3::new(4.0, 5.0, 6.0);
        assert_eq!(build(&mut world, placed_at), root);
        assert!(!world.has::<crate::components::PlacementContentWithheld>(root), "interaction may offer it now");
        assert_eq!(world.get::<FormIdComponent>(root).map(|id| id.0), Some(fid), "the identity scripts hold");
        assert_eq!(world.get::<Transform>(root).map(|t| t.translation), Some(placed_at));
        assert_ne!(build(&mut world, placed_at), root, "the next build spawns its own");
    }

    /// #7824 — the items a script added to an actor while it was still disabled are on it after its build:
    /// the authored inventory and the equipped weapon's row are intact, and the world still validates.
    #[test]
    fn an_enabled_actors_build_keeps_the_items_a_script_added_while_it_was_disabled() {
        use crate::cell_loader::enabled::{hand_root_to_actor_build, spawn_withheld_actor, RealizingPlacementRoots};
        use byroredux_core::ecs::components::{EquippedWeapon, FormIdComponent, ItemStack};
        use byroredux_plugin::esm::records::{common::CommonItemFields, ItemKind, ItemRecord, NpcInventoryEntry};
        const ACHR: u32 = 0x0014_0CAE;
        const SWORD: u32 = 0x0001_CB64;
        const KEY: u32 = 0x0002_BEEF;
        let mut index = EsmIndex { game: GameKind::Skyrim, ..Default::default() };
        index.items.insert(SWORD, ItemRecord { form_id: SWORD, common: CommonItemFields::default(), kind: ItemKind::weapon_stub(9, 0) });
        let npc = NpcRecord {
            form_id: 4,
            inventory: vec![NpcInventoryEntry { item_form_id: SWORD, count: 1, condition: None }],
            ..Default::default()
        };
        let mut world = World::new();
        world.insert_resource(byroredux_core::form_id::FormIdPool::new());
        let placed = byroredux_plugin::esm::cell::PlacedRef::at(ACHR, 4, [0.0; 3], [0.0; 3]);
        let root = spawn_withheld_actor(&mut world, &placed, &Default::default(), Vec3::ZERO, Quat::IDENTITY, 1.0);
        // What `AddItem` does to a root with no inventory: a bare one holding only the added stack.
        let mut scripted = Inventory::new();
        scripted.add(ItemStack::new(KEY, 2));
        world.insert(root, scripted);
        let fid = world.get::<FormIdComponent>(root).expect("the reference identity").0;
        world.insert_resource(RealizingPlacementRoots::new([(fid, root)]));
        hand_root_to_actor_build(&world, ACHR);

        let built = prepare_prebaked_state(&mut world, &npc, GameKind::Skyrim, "Skyrim.esm", Vec3::ZERO, Quat::IDENTITY, 1.0, &index, false)
            .placement_root;
        assert_eq!(built, root);
        let inventory = world.get::<Inventory>(root).expect("the built inventory");
        assert_eq!(inventory.count_of(KEY), 2, "the script's items");
        assert_eq!(inventory.count_of(SWORD), 1, "the authored items");
        let wielded = world.get::<EquippedWeapon>(root).expect("the authored weapon is wielded").inventory_index;
        assert_eq!(inventory.get(wielded).map(|stack| stack.base_form_id), Some(SWORD), "its row did not move");
        drop(inventory);
        let issues = byroredux_save::validate::validate_world(&world);
        assert!(issues.is_empty(), "{issues:?}");
    }

    /// #6113 - the facegeom / facetint ids and the PNAM head-part list belong to
    /// the "Use Traits" terminal, not the placed shell: the CK bakes facegeom for
    /// the record that owns the face, and the shell's own PNAM list is ignored by
    /// the game for an actor that uses its template's traits.
    #[test]
    fn prebaked_face_inputs_come_from_the_use_traits_terminal() {
        use byroredux_plugin::esm::records::{HdptRecord, NpcFaceMorphs, RaceRecord as Race};
        let mut index = EsmIndex { game: GameKind::Skyrim, ..Default::default() };
        index.races.insert(2, Race::default());
        let head = |form_id: u32, path: &str| HdptRecord {
            form_id,
            model_path: path.into(),
            part_type: Some(1),
            ..Default::default()
        };
        index.head_parts.insert(0xA1, head(0xA1, r"meshes\terminal_face.nif"));
        index.head_parts.insert(0xB1, head(0xB1, r"meshes\shell_face.nif"));
        let face = |part: u32| NpcFaceMorphs { head_parts: vec![part], ..Default::default() };
        // The terminal authors the face (and would ship facegeom 0x3); the shell
        // is a bandit-style record that uses its traits and lists its own PNAM.
        index.npcs.insert(
            3,
            NpcRecord { form_id: 3, race_form_id: 2, face_morphs: Some(face(0xA1)), ..Default::default() },
        );
        let shell = NpcRecord {
            form_id: 4,
            race_form_id: 2,
            template_form_id: 3,
            template_flags: byroredux_plugin::equip::TEMPLATE_FLAG_USE_TRAITS,
            face_morphs: Some(face(0xB1)),
            ..Default::default()
        };
        let mut world = World::new();
        let state = prepare_prebaked_state(
            &mut world, &shell, GameKind::Skyrim, "Skyrim.esm", Vec3::ZERO, Quat::IDENTITY, 1.0, &index, false,
        );
        assert_eq!(
            state.facegen_path.as_deref(),
            Some(r"meshes\actors\character\facegendata\facegeom\skyrim.esm\00000003.nif"),
            "the terminal's facegeom, not the shell's 00000004"
        );
        assert_eq!(
            state.tint_path.as_deref(),
            Some(r"textures\actors\character\facegendata\facetint\skyrim.esm\00000003.dds")
        );
        let paths: Vec<&str> = state.head_fallback.iter().map(|part| part.path.as_str()).collect();
        assert_eq!(paths, [r"meshes\terminal_face.nif"], "the terminal's PNAM list only");

        // A shell that uses no template is its own terminal.
        let own = NpcRecord { template_flags: 0, ..shell.clone() };
        let state = prepare_prebaked_state(
            &mut world, &own, GameKind::Skyrim, "Skyrim.esm", Vec3::ZERO, Quat::IDENTITY, 1.0, &index, false,
        );
        assert!(state.facegen_path.as_deref().is_some_and(|path| path.ends_with("00000004.nif")));
    }

    /// #6070 — the one-body corpse stand-in must not overwrite a template the
    /// skeleton import already produced (FO4's decoded `bhkRagdollSystem`
    /// articulation): the decoded 18-body ragdoll was silently replaced by a
    /// single capsule on every FO4 actor.
    #[test]
    fn the_stand_in_ragdoll_template_never_replaces_a_decoded_one() {
        // Production text only: this module's own needles below would otherwise
        // satisfy the scan whether or not the production code still exists (#6327).
        let source = byroredux_core::source_scan::production_text(include_str!("mod.rs"));
        let start = source
            .find("fn spawn_skeleton_unit(")
            .expect("the skeleton unit must exist");
        let body = &source[start..];
        let call = "install_fallback_ragdoll_template(world, root, collider)";
        let guard = "world.get::<crate::ragdoll::RagdollTemplate>(root).is_none()";
        let install = body.find(call).expect("the stand-in template install must exist");
        let guard_at = body
            .find(guard)
            .expect("the install must be guarded by the absence of a decoded template (#6070)");
        assert!(guard_at < install, "the guard precedes the install");
        // The guard must wrap the call, not merely precede it: only the `) {`
        // that closes the `if` condition may sit between them.
        let between: String = body[guard_at + guard.len()..install]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        assert_eq!(between, "{", "the install is the guarded block's body");
    }

    /// #6080 (CHAR-SD-01) — the Female flag is a Use-Traits field. A female
    /// shell over a male Use-Traits template must spawn male on both the
    /// runtime-FaceGen arm (Oblivion / FO3 / FNV) and the pre-baked arm.
    #[test]
    fn female_shell_over_male_use_traits_template_spawns_male_on_both_arms() {
        use crate::npc_spawn::{ActorBodyClass, Gender};

        let mut index = EsmIndex {
            game: GameKind::Fallout3NV,
            ..Default::default()
        };
        index.npcs.insert(
            3,
            NpcRecord {
                form_id: 3,
                race_form_id: 2,
                acbs_flags: 0, // male template
                ..Default::default()
            },
        );
        let shell = NpcRecord {
            form_id: 4,
            race_form_id: 99,
            acbs_flags: 1, // female shell
            template_form_id: 3,
            template_flags: byroredux_plugin::equip::TEMPLATE_FLAG_USE_TRAITS,
            ..Default::default()
        };
        let body_class = |world: &World, root| {
            let q = world
                .query::<ActorBodyClass>()
                .expect("ActorBodyClass registered");
            let class = *q.get(root).expect("spawn stamps ActorBodyClass");
            (class.gender, class.race_form_id)
        };

        let mut world = World::new();
        let runtime = prepare_runtime_state(
            &mut world,
            &shell,
            None,
            GameKind::Fallout3NV,
            Vec3::ZERO,
            Quat::IDENTITY,
            1.0,
            &index,
            false,
        );
        assert_eq!(
            body_class(&world, runtime.placement_root),
            (Gender::Male, 2),
            "runtime arm must take gender and race from the Use-Traits terminal"
        );

        let mut world = World::new();
        let prebaked = prepare_prebaked_state(
            &mut world,
            &shell,
            GameKind::Skyrim,
            "Skyrim.esm",
            Vec3::ZERO,
            Quat::IDENTITY,
            1.0,
            &index,
            false,
        );
        assert_eq!(
            body_class(&world, prebaked.placement_root),
            (Gender::Male, 2),
            "pre-baked arm must agree with the runtime arm"
        );
    }

    /// #5495 — the first fix gated the seat systems on `CreatureActor` but
    /// nothing stamped it outside tests. The production spawn path must.
    #[test]
    fn creature_spawn_stamps_creature_actor_and_a_humanoid_does_not() {
        use byroredux_core::ecs::components::CreatureActor;

        let index = EsmIndex {
            game: GameKind::Fallout3NV,
            ..Default::default()
        };
        let spawn = |is_creature: bool| {
            let mut world = World::new();
            let npc = NpcRecord {
                form_id: 5,
                is_creature,
                ..Default::default()
            };
            let state = prepare_runtime_state(
                &mut world,
                &npc,
                None,
                GameKind::Fallout3NV,
                Vec3::ZERO,
                Quat::IDENTITY,
                1.0,
                &index,
                false,
            );
            world.has::<CreatureActor>(state.placement_root)
        };
        assert!(spawn(true), "a CREA spawn must carry CreatureActor");
        assert!(!spawn(false), "an NPC_ spawn must not");
    }

    #[test]
    fn a_creature_race_stamps_a_skyrim_npc_spawn() {
        use byroredux_core::ecs::components::CreatureActor;
        use byroredux_plugin::esm::records::KywdRecord;
        let mut index = EsmIndex { game: GameKind::Skyrim, ..Default::default() };
        index.keywords.insert(1, KywdRecord { form_id: 1, editor_id: "ActorTypeCreature".into(), attraction_rule: 0 });
        index.races.insert(2, RaceRecord { form_id: 2, keywords: vec![1], ..Default::default() });
        let mut world = World::new();
        let npc = NpcRecord { race_form_id: 2, ..Default::default() };
        let creature = prepare_prebaked_state(&mut world, &npc, GameKind::Skyrim, "Skyrim.esm",
            Vec3::ZERO, Quat::IDENTITY, 1.0, &index, false).placement_root;
        assert!(world.has::<CreatureActor>(creature));
        let humanoid = NpcRecord::default();
        let humanoid = prepare_prebaked_state(&mut world, &humanoid, GameKind::Skyrim, "Skyrim.esm",
            Vec3::ZERO, Quat::IDENTITY, 1.0, &index, false).placement_root;
        assert!(!world.has::<CreatureActor>(humanoid));
    }

    /// #7815 — a worn part's NIF can author a Dynamic `bhkRigidBody` on its root (a shield's
    /// model is also the world object). Attached to an NPC it must carry no physics, at the part
    /// root or below it, or the body stays where the actor first stood. The skeleton keeps its
    /// bones' bodies.
    #[test]
    fn a_worn_part_loses_its_authored_collision_and_the_skeleton_keeps_its_own() {
        use byroredux_core::ecs::components::MotionType;
        use byroredux_core::ecs::components::collision::{CollisionShape, RigidBodyData};

        let dynamic_body = |world: &mut World, entity: EntityId| {
            world.insert(entity, CollisionShape::Ball { radius: 1.0 });
            world.insert(
                entity,
                RigidBodyData { motion_type: MotionType::Dynamic, mass: 12.0, ..Default::default() },
            );
        };
        let has_physics = |world: &World, entity: EntityId| {
            world.get::<CollisionShape>(entity).is_some() || world.get::<RigidBodyData>(entity).is_some()
        };

        let mut world = World::new();
        let actor = world.spawn();

        let shield = world.spawn();
        let strap = world.spawn();
        add_child(&mut world, shield, strap);
        dynamic_body(&mut world, shield);
        dynamic_body(&mut world, strap);
        parent_equipment_part(
            &mut world,
            shield,
            NpcEquipmentPart { actor, form_id: 0x1234, intrinsic_skin: false, hidden_biped_mask: 0 },
        );
        assert!(!has_physics(&world, shield), "the part root carries no body");
        assert!(!has_physics(&world, strap), "nor does anything under it");
        assert_eq!(world.get::<Parent>(shield).map(|parent| parent.0), Some(actor));

        let skeleton = world.spawn();
        dynamic_body(&mut world, skeleton);
        parent_skeleton(&mut world, actor, skeleton);
        assert!(has_physics(&world, skeleton), "the skeleton attach is exempt");
    }

    #[test]
    fn equipment_parts_keep_shared_item_ownership_without_tagging_body() {
        let mut world = World::new();
        let actor = world.spawn();
        let body = world.spawn();
        parent_part(&mut world, actor, body);
        let gear = NpcEquipmentPart {
            actor,
            form_id: 0x1234,
            intrinsic_skin: false,
            hidden_biped_mask: 0,
        };
        let torso = world.spawn();
        let hands = world.spawn();
        parent_equipment_part(&mut world, torso, gear);
        parent_equipment_part(&mut world, hands, gear);
        let skin = world.spawn();
        let skin_owner = NpcEquipmentPart {
            form_id: 0x5678,
            intrinsic_skin: true,
            hidden_biped_mask: 4,
            ..gear
        };
        parent_equipment_part(&mut world, skin, skin_owner);
        let ownership = world.query::<NpcEquipmentPart>().unwrap();
        assert_eq!(ownership.get(torso), Some(&gear));
        assert_eq!(ownership.get(hands), Some(&gear));
        assert_eq!(ownership.get(skin), Some(&skin_owner));
        assert!(ownership.get(body).is_none());
        assert!(ownership.get(actor).is_none());
        let parents = world.query::<Parent>().unwrap();
        for part in [body, torso, hands, skin] {
            assert_eq!(parents.get(part).unwrap().0, actor);
        }
    }

    /// The `CaucasianOldAged` (`000987DF`) head section, as parsed from
    /// `FalloutNV.esm`: every role authored twice, once per gender.
    fn fnv_race() -> RaceRecord {
        RaceRecord {
            form_id: 0x000987DF,
            editor_id: "CaucasianOldAged".to_string(),
            head_parts: vec![
                (0, r"Characters\Head\HeadOld.NIF".into(), Some(0)),
                (2, r"Characters\Head\MouthHuman.NIF".into(), Some(0)),
                (3, r"Characters\Head\TeethLowerHuman.NIF".into(), Some(0)),
                (4, r"Characters\Head\TeethUpperHuman.NIF".into(), Some(0)),
                (5, r"Characters\Head\TongueHuman.NIF".into(), Some(0)),
                (6, r"Characters\Head\EyeLeftHuman.NIF".into(), Some(0)),
                (7, r"Characters\Head\EyeRightHuman.NIF".into(), Some(0)),
                (0, r"Characters\Head\HeadOldFemale.NIF".into(), Some(1)),
                (2, r"Characters\Head\MouthHuman.NIF".into(), Some(1)),
                (6, r"Characters\Head\EyeLeftHumanFemale.NIF".into(), Some(1)),
                (
                    7,
                    r"Characters\Head\EyeRightHumanFemale.NIF".into(),
                    Some(1),
                ),
            ],
            // The flat list the head used to be read from: male head first.
            body_models: vec![
                r"Characters\Head\HeadOld.NIF".into(),
                r"Characters\Head\HeadOldFemale.NIF".into(),
            ],
            ..RaceRecord::default()
        }
    }

    /// #3418 (FNV-2026-08-27-D4-02) — the head used to be
    /// `body_models.first()`, which is the male head on all 22 vanilla
    /// FNV races. Every female NPC then had its female-authored FGGS /
    /// FGGA morph deltas applied to the male base mesh.
    #[test]
    fn fnv_head_is_selected_per_gender() {
        let race = fnv_race();
        assert_eq!(
            head_part_path(&race, GameKind::Fallout3NV, head_part::Role::Head, 0).as_deref(),
            Some(r"Characters\Head\HeadOld.NIF"),
        );
        assert_eq!(
            head_part_path(&race, GameKind::Fallout3NV, head_part::Role::Head, 1).as_deref(),
            Some(r"Characters\Head\HeadOldFemale.NIF"),
            "the female head is authored and tagged — pre-#3418 it was never read",
        );
    }

    /// A race with no head-part table at all (Skyrim+, or a malformed
    /// head section) must keep falling back to `body_models.first()`.
    #[test]
    fn head_falls_back_to_body_models_without_a_head_part_table() {
        let race = RaceRecord {
            body_models: vec!["fallback.nif".into()],
            ..RaceRecord::default()
        };
        assert_eq!(
            head_part_path(&race, GameKind::Skyrim, head_part::Role::Head, 1),
            None,
            "Skyrim authors no RACE head-part table",
        );
        assert_eq!(
            race.body_models.first().map(String::as_str),
            Some("fallback.nif")
        );
    }

    /// #3420 — the head sub-parts the spawner mounts beside the eyes.
    /// Pre-fix mouth / teeth / tongue were parsed, indexed and dropped,
    /// leaving every FNV NPC with a hole behind the lips.
    #[test]
    fn fnv_head_sub_parts_cover_the_oral_cavity() {
        let race = fnv_race();
        let male = head_part_paths(&race, GameKind::Fallout3NV, &head_part::ORAL_ROLES, 0);
        assert_eq!(
            male,
            vec![
                r"Characters\Head\MouthHuman.NIF".to_string(),
                r"Characters\Head\TeethLowerHuman.NIF".to_string(),
                r"Characters\Head\TeethUpperHuman.NIF".to_string(),
                r"Characters\Head\TongueHuman.NIF".to_string(),
            ],
        );
        // The female section of this fixture authors only the mouth —
        // an actor never picks up the other gender's meshes.
        assert_eq!(
            head_part_paths(&race, GameKind::Fallout3NV, &head_part::ORAL_ROLES, 1),
            vec![r"Characters\Head\MouthHuman.NIF".to_string()],
        );
    }

    /// #3420's Oblivion arm. Its nine-slot table puts the eyes at 7 / 8,
    /// so the hard-coded Fallout pair (6 / 7) selected the *tongue* and
    /// the left eye — and the spawner then painted the actor's eye
    /// texture over both. Oblivion's head section is ungendered, so
    /// every entry is `None`-tagged and applies to either gender.
    #[test]
    fn oblivion_eye_roles_skip_the_tongue() {
        let race = RaceRecord {
            head_parts: vec![
                (0, r"Characters\Imperial\HeadHuman.nif".into(), None),
                (1, r"Characters\Imperial\EarsHuman.nif".into(), None),
                (2, r"Characters\Imperial\EarsHuman.nif".into(), None),
                (3, r"Characters\Imperial\MouthHuman.nif".into(), None),
                (4, r"Characters\Imperial\TeethLowerHuman.nif".into(), None),
                (5, r"Characters\Imperial\TeethUpperHuman.nif".into(), None),
                (6, r"Characters\Imperial\TongueHuman.nif".into(), None),
                (7, r"Characters\Imperial\EyeLeftHuman.nif".into(), None),
                (8, r"Characters\Imperial\EyeRightHuman.nif".into(), None),
            ],
            ..RaceRecord::default()
        };
        let eyes = head_part_paths(
            &race,
            GameKind::Oblivion,
            &[head_part::Role::LeftEye, head_part::Role::RightEye],
            1,
        );
        assert_eq!(
            eyes,
            vec![
                r"Characters\Imperial\EyeLeftHuman.nif".to_string(),
                r"Characters\Imperial\EyeRightHuman.nif".to_string(),
            ],
        );
        assert!(
            !eyes.iter().any(|path| path.contains("Tongue")),
            "the tongue is index 6 on Oblivion, not an eye",
        );
        assert_eq!(
            head_part_path(&race, GameKind::Oblivion, head_part::Role::EarFemale, 1).as_deref(),
            Some(r"Characters\Imperial\EarsHuman.nif"),
        );
    }

    #[test]
    fn constructors_do_not_mutate_world_before_budget_admits_first_unit() {
        let npc = NpcRecord {
            form_id: 0x1234,
            ..NpcRecord::default()
        };
        let runtime = NpcSpawnJob::runtime(
            &npc,
            None,
            GameKind::Fallout3NV,
            Vec3::ZERO,
            Quat::IDENTITY,
            1.0,
        );
        assert!(matches!(runtime.state, NpcSpawnState::BeginRuntime));

        let prebaked = NpcSpawnJob::prebaked(
            &npc,
            GameKind::Skyrim,
            "skyrim.esm",
            Vec3::ZERO,
            Quat::IDENTITY,
            1.0,
        );
        assert!(matches!(
            prebaked.state,
            NpcSpawnState::BeginPrebaked { .. }
        ));
    }

    #[test]
    fn runtime_phases_are_one_top_level_asset_at_a_time() {
        assert_ne!(RuntimePhase::Skeleton, RuntimePhase::Body(0));
        assert_ne!(RuntimePhase::Body(0), RuntimePhase::Body(1));
        assert_ne!(RuntimePhase::Head, RuntimePhase::Hair);
        assert_ne!(RuntimePhase::Eye(0), RuntimePhase::Eye(1));
        assert_ne!(RuntimePhase::Armor(0), RuntimePhase::Armor(1));
    }

    /// #4700 — a Skyrim Draugr spawned through the pre-baked path (the
    /// only path Skyrim actors take) must carry `DraugrCombatAnim`, derived
    /// from its `Use Traits`-resolved race exactly as the runtime path
    /// derives it; a human spawned the same way must not.
    #[test]
    fn prebaked_draugr_spawn_carries_the_combat_anim_marker() {
        let mut index = EsmIndex::default();
        for (form_id, editor_id) in [(0x2, "DraugrRace"), (0x5, "NordRace")] {
            index.races.insert(
                form_id,
                RaceRecord {
                    editor_id: editor_id.into(),
                    skeleton_models: ["male.nif".into(), "female.nif".into()],
                    ..Default::default()
                },
            );
        }
        for (race_form_id, expect_marker) in [(0x2, true), (0x5, false)] {
            let npc = NpcRecord {
                form_id: 0x383F7,
                race_form_id,
                ..Default::default()
            };
            let mut world = World::new();
            let mut state = prepare_prebaked_state(
                &mut world,
                &npc,
                GameKind::Skyrim,
                "Skyrim.esm",
                Vec3::ZERO,
                Quat::IDENTITY,
                1.0,
                &index,
                false,
            );
            // The skeleton phase's product; the GPU units in between add
            // meshes, not the marker.
            state.skel_root = Some(world.spawn());
            assert!(matches!(
                finalize_prebaked(&mut state, &mut world, &npc, &index),
                UnitOutcome::Complete(Some(root)) if root == state.placement_root
            ));
            assert_eq!(
                world
                    .get::<crate::components::DraugrCombatAnim>(state.placement_root)
                    .is_some(),
                expect_marker,
                "race {race_form_id:#x}"
            );
            assert!(world.has::<crate::components::AnimationTarget>(state.placement_root));
        }
    }

    /// #4817 — a resumable job's placement root is live for every frame the
    /// job yields. It must not carry `CombatDisposition` (the hostility
    /// perceiver gate) until finalize, which runs in the same synchronous
    /// step as the caller's parked-`Dead` restore.
    #[test]
    fn combat_disposition_is_armed_at_finalize_not_at_prepare() {
        use byroredux_plugin::esm::records::{ActorAiData, Aggression, Confidence};
        let npc = NpcRecord {
            form_id: 0x383F7,
            ai_data: Some(ActorAiData {
                aggression: Aggression::VeryAggressive,
                confidence: Confidence::Average,
                responsibility: None,
                attack_radius: None,
            }),
            ..Default::default()
        };
        let index = EsmIndex::default();
        let mut world = World::new();
        let mut state = prepare_prebaked_state(
            &mut world,
            &npc,
            GameKind::Skyrim,
            "Skyrim.esm",
            Vec3::ZERO,
            Quat::IDENTITY,
            1.0,
            &index,
            false,
        );
        assert!(
            world
                .get::<crate::systems::CombatDisposition>(state.placement_root)
                .is_none(),
            "a mid-job root must not be a hostility perceiver"
        );
        state.skel_root = Some(world.spawn());
        assert!(matches!(
            finalize_prebaked(&mut state, &mut world, &npc, &index),
            UnitOutcome::Complete(Some(_))
        ));
        assert!(world
            .get::<crate::systems::CombatDisposition>(state.placement_root)
            .is_some());
    }

    /// #4822 — an actor with no own or racial `SPLO` still gets a
    /// `SpellList`, so a quest's `AddSpell` has somewhere to land.
    #[test]
    fn spell_less_actor_gets_an_empty_spell_list_that_add_spell_can_use() {
        let npc = NpcRecord {
            form_id: 0x383F7,
            ..Default::default()
        };
        let index = EsmIndex::default();
        let mut world = World::new();
        let root = prepare_prebaked_state(
            &mut world,
            &npc,
            GameKind::Skyrim,
            "Skyrim.esm",
            Vec3::ZERO,
            Quat::IDENTITY,
            1.0,
            &index,
            false,
        )
        .placement_root;
        assert_eq!(
            world.get::<byroredux_scripting::SpellList>(root).map(|l| l.0.clone()),
            Some(Vec::new())
        );
        assert!(byroredux_scripting::add_spell(&world, root, 0xABCD));
        assert_eq!(
            world.get::<byroredux_scripting::SpellList>(root).unwrap().0,
            vec![0xABCD]
        );
    }

    #[test]
    fn missing_prebaked_facegen_continues_to_armor_and_finalization() {
        let mut world = World::new();
        let placement_root = world.spawn();
        let mut state = PrebakedNpcState {
            skeleton_path: humanoid_skeleton_path(GameKind::Skyrim).map(str::to_owned),
            appearance: NpcLootAppearance::default(),
            placement_root,
            skel_root: Some(world.spawn()),
            skel_map: HashMap::new(),
            facegen_path: None,
            tint_path: None,
            armor: Vec::new(),
            facegen_hidden_mask: 0,
            equipped_armor_count: 0,
            combat_anim_draugr: false,
            player_body: false,
            head_fallback: Vec::new(),
            phase: PrebakedPhase::Facegen,
        };

        assert!(matches!(
            state.skip_missing_facegen(),
            UnitOutcome::Continue
        ));
        assert_eq!(state.phase, PrebakedPhase::Armor(0));
        assert_eq!(state.placement_root, placement_root);
        assert!(state.skel_root.is_some());
    }

    /// #5095 — vanilla Skyrim ships no facegeom for the player record, so
    /// the pre-baked miss is the player's *normal* path, and it used to
    /// jump straight to armor: a headless third-person body. The miss now
    /// routes through the head-part fallback (the race's base parts plus the
    /// NPC's own `PNAM` parts, #5408) when it yields any, and only an NPC
    /// with neither source stays headless.
    #[test]
    fn missing_prebaked_facegen_falls_back_to_authored_head_parts() {
        let mut world = World::new();
        let mut state = PrebakedNpcState {
            skeleton_path: None,
            appearance: NpcLootAppearance::default(),
            placement_root: world.spawn(),
            skel_root: None,
            skel_map: HashMap::new(),
            facegen_path: None,
            tint_path: None,
            armor: Vec::new(),
            facegen_hidden_mask: 0,
            equipped_armor_count: 0,
            combat_anim_draugr: false,
            player_body: true,
            head_fallback: vec![
                HeadFallbackPart {
                    path: "actors\\character\\character assets\\malehead.nif".into(),
                    is_face: true,
                    speech: None,
                },
                HeadFallbackPart {
                    path: "actors\\character\\character assets\\eyes.nif".into(),
                    is_face: false,
                    speech: None,
                },
            ],
            phase: PrebakedPhase::Facegen,
        };

        state.skip_missing_facegen();
        assert_eq!(
            state.phase,
            PrebakedPhase::HeadParts(0),
            "the miss enters the head-part fallback, not armor"
        );
    }

    /// #5095 — the fallback source itself: the NPC's `PNAM` head-part list
    /// resolved through `HDPT.MODL`, authored order kept, unresolvable
    /// FormIDs and path-less records skipped (the race's base parts that
    /// precede it are #5408's, pinned below).
    #[test]
    fn prebaked_head_fallback_paths_follow_pnam_order_and_skip_unresolvable() {
        use byroredux_plugin::esm::records::HdptRecord;

        let hdpt = |form_id: u32, model: &str| HdptRecord {
            form_id,
            editor_id: String::new(),
            full_name: String::new(),
            model_path: model.to_owned(),
            ..Default::default()
        };
        let mut index = EsmIndex::default();
        index.head_parts.insert(0xAA00_0001, hdpt(0xAA00_0001, "malehead.nif"));
        index.head_parts.insert(0xAA00_0002, hdpt(0xAA00_0002, ""));
        // 0xAA00_0003 deliberately absent — a dangling PNAM reference.

        let npc_with_parts = NpcRecord {
            form_id: 7,
            face_morphs: Some(byroredux_plugin::esm::records::NpcFaceMorphs {
                head_parts: vec![0xAA00_0001, 0xAA00_0003, 0xAA00_0002],
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            prebaked_head_fallback_paths(&npc_with_parts, 0, Gender::Male, &index),
            vec![HeadFallbackPart { path: "malehead.nif".to_owned(), is_face: false, speech: None }],
            "authored order, dangling refs and path-less HDPTs skipped"
        );

        let npc_without = NpcRecord::default();
        assert!(prebaked_head_fallback_paths(&npc_without, 0, Gender::Male, &index).is_empty());
    }

    /// #5408 — the fallback is the race's per-gender base head parts with
    /// each type the NPC authors replaced by the NPC's own part, then the
    /// loaded parts' `HNAM` extras (cycle-safe). Shaped after the vanilla
    /// player: `NordRace` carries a face, mouth and hair; the player's PNAM
    /// authors only a hair (whose extra is a hairline).
    #[test]
    fn prebaked_head_fallback_merges_race_base_parts_with_the_npcs_own() {
        use byroredux_plugin::esm::records::{HdptRecord, RaceRecord};

        const RACE: u32 = 0x13746;
        const HAIR_TYPE: u32 = 3;
        let paths = |parts: Vec<HeadFallbackPart>| -> Vec<String> {
            parts.into_iter().map(|part| part.path).collect()
        };
        let hdpt = |model: &str, part_type: u32, extras: &[u32]| HdptRecord {
            model_path: model.to_owned(),
            part_type: Some(part_type),
            extra_parts: extras.to_vec(),
            ..Default::default()
        };
        let mut index = EsmIndex::default();
        index.head_parts.insert(0x10, hdpt("malehead.nif", 1, &[]));
        index.head_parts.insert(0x11, hdpt("malemouth.nif", 0, &[]));
        index.head_parts.insert(0x12, hdpt("racehair.nif", HAIR_TYPE, &[0x20]));
        index.head_parts.insert(0x13, hdpt("femalehead.nif", 1, &[]));
        // The NPC's own hair, with a hairline extra that loops back to it.
        index.head_parts.insert(0x30, hdpt("npchair.nif", HAIR_TYPE, &[0x31]));
        index.head_parts.insert(0x31, hdpt("hairline.nif", 0, &[0x30]));
        index.head_parts.insert(0x20, hdpt("racehairline.nif", 0, &[]));
        index.races.insert(
            RACE,
            RaceRecord {
                form_id: RACE,
                base_head_parts: vec![
                    (Some(0), 0x10),
                    (Some(0), 0x11),
                    (Some(0), 0x12),
                    (Some(1), 0x13),
                ],
                ..Default::default()
            },
        );
        let player = NpcRecord {
            form_id: 7,
            face_morphs: Some(byroredux_plugin::esm::records::NpcFaceMorphs {
                head_parts: vec![0x30],
                ..Default::default()
            }),
            ..Default::default()
        };

        assert_eq!(
            paths(prebaked_head_fallback_paths(&player, RACE, Gender::Male, &index)),
            vec![
                "malehead.nif".to_owned(),
                "malemouth.nif".to_owned(),
                "npchair.nif".to_owned(),
                "hairline.nif".to_owned(),
            ],
            "face + mouth from the race, the NPC's hair replaces the race's \
             (and its extra with it), the extra loads once despite the cycle"
        );
        assert_eq!(
            paths(prebaked_head_fallback_paths(&NpcRecord::default(), RACE, Gender::Male, &index)),
            vec![
                "malehead.nif".to_owned(),
                "malemouth.nif".to_owned(),
                "racehair.nif".to_owned(),
                "racehairline.nif".to_owned(),
            ],
            "an NPC with no PNAM gets the whole race base set, extras expanded"
        );
        let female = prebaked_head_fallback_paths(&NpcRecord::default(), RACE, Gender::Female, &index);
        assert_eq!(paths(female.clone()), vec!["femalehead.nif".to_owned()], "the female section only");
        assert!(female[0].is_face, "a Face-type (PNAM 1) part is flagged for the P3 gate");
    }

    /// Regression for #2276 (PERF-D7-02): `parent_part` used to re-walk
    /// the whole `placement_root` subtree on every attach, so a bug
    /// anywhere else that left an already-attached sibling untagged
    /// would get silently "fixed" by the next unrelated attach — masking
    /// the real bug and doing wasted, ever-growing work per call. It must
    /// now scope the walk to `part_root`, touching only the subtree that
    /// was just attached.
    #[test]
    fn parent_part_only_tags_the_newly_attached_subtree() {
        use byroredux_core::ecs::components::RenderLayer;
        use byroredux_core::ecs::MeshHandle;

        let mut world = World::new();
        let placement_root = world.spawn();

        // A sibling already hanging off `placement_root` that was never
        // tagged. Pre-fix, `parent_part`'s full-tree walk from
        // `placement_root` would tag this as a side effect of attaching
        // the unrelated part below.
        let stale_sibling = world.spawn();
        world.insert(stale_sibling, MeshHandle(1));
        add_child(&mut world, placement_root, stale_sibling);

        // The part being attached this call, with its own descendant.
        let part_root = world.spawn();
        let part_child = world.spawn();
        world.insert(part_root, MeshHandle(2));
        world.insert(part_child, MeshHandle(3));
        add_child(&mut world, part_root, part_child);

        parent_part(&mut world, placement_root, part_root);

        let layer_q = world.query::<RenderLayer>().unwrap();
        assert_eq!(
            layer_q.get(part_root).copied(),
            Some(RenderLayer::Actor),
            "the newly attached part root must be tagged"
        );
        assert_eq!(
            layer_q.get(part_child).copied(),
            Some(RenderLayer::Actor),
            "the newly attached part's own descendants must be tagged"
        );
        assert!(
            layer_q.get(stale_sibling).is_none(),
            "parent_part must scope tagging to the newly attached subtree, \
             not re-walk placement_root's whole tree (#2276)"
        );
    }

    /// P3 player body — the placement root assembled for the player's body
    /// carries transform + name only. Every identity stamp has its
    /// player-entity counterpart already (`inventory::attach_to_player`
    /// resolves the same `NPC_ 0x7`), and a second actor carrying
    /// `ActorValues`/`FactionRanks` beside the player would be a phantom
    /// target for AI and combat scans. The control arm pins that the
    /// ordinary NPC path still stamps the same record.
    #[test]
    fn player_body_placement_root_carries_no_identity_stamps() {
        let npc = NpcRecord {
            form_id: 0x7,
            editor_id: "Player".into(),
            ..NpcRecord::default()
        };
        let mut index = EsmIndex::default();
        index.npcs.insert(0x7, npc.clone());

        let mut world = World::new();
        world.insert_resource(StringPool::default());
        let player_root = prepare_prebaked_state(
            &mut world,
            &npc,
            GameKind::Skyrim,
            "skyrim.esm",
            Vec3::ZERO,
            Quat::IDENTITY,
            1.0,
            &index,
            true,
        )
        .placement_root;
        assert!(
            world.get::<byroredux_core::ecs::components::actor_values::ActorValues>(player_root)
                .is_none(),
            "the player body root must not become a second actor with ActorValues"
        );
        assert!(world.get::<FactionRanks>(player_root).is_none());
        assert!(
            world.get::<Inventory>(player_root).is_none(),
            "the player entity owns the real inventory; a second resolution's \
             rows on the body root would orphan its equip indices"
        );

        let mut world = World::new();
        world.insert_resource(StringPool::default());
        let npc_root = prepare_prebaked_state(
            &mut world,
            &npc,
            GameKind::Skyrim,
            "skyrim.esm",
            Vec3::ZERO,
            Quat::IDENTITY,
            1.0,
            &index,
            false,
        )
        .placement_root;
        assert!(
            world.get::<Inventory>(npc_root).is_some(),
            "control: the prebaked prepare inserts the NPC's own inventory \
             (ActorValues are conditional on authored stats, absent in this \
             empty index)"
        );
    }

    /// P3 player body — the finalize unit keeps the player entity's own
    /// state out of the body root (no inventory/equipment copies, no AI
    /// package, no loot-appearance state) while still landing the
    /// `AnimationTarget` the future third-person animation pass will
    /// consume. The control arm pins the ordinary NPC finalize contract on
    /// the same state.
    #[test]
    fn player_body_finalize_keeps_player_state_out_of_the_body_root() {
        let npc = NpcRecord {
            form_id: 0x7,
            ..NpcRecord::default()
        };
        let index = EsmIndex::default();

        let mut world = World::new();
        let placement_root = world.spawn();
        let mut state = PrebakedNpcState {
            skeleton_path: None,
            appearance: NpcLootAppearance::default(),
            placement_root,
            skel_root: Some(world.spawn()),
            skel_map: HashMap::new(),
            facegen_path: None,
            tint_path: None,
            armor: Vec::new(),
            facegen_hidden_mask: 0,
            equipped_armor_count: 0,
            combat_anim_draugr: false,
            player_body: true,
            head_fallback: Vec::new(),
            phase: PrebakedPhase::Finalize,
        };
        // The armor phases push worn roots into `original_roots` during a
        // real spawn; give the appearance one so the player arm's skip is
        // attributable to the player flag rather than install()'s own
        // empty-appearance early-return (which the control arm exercises).
        state.appearance.original_roots.push(world.spawn());
        assert!(matches!(
            finalize_prebaked(&mut state, &mut world, &npc, &index),
            UnitOutcome::Complete(Some(root)) if root == placement_root
        ));
        assert!(
            world.get::<Inventory>(placement_root).is_none(),
            "the prebaked finalize never inserts inventory (that is prepare's \
             job) — the player-body gate is the loot/AI/walk skips below"
        );
        assert!(
            world
                .get::<super::loot_appearance::NpcLootAppearance>(placement_root)
                .is_none(),
            "the player is not a loot source; no appearance-restoration state"
        );
        assert!(
            world
                .get::<crate::components::AnimationTarget>(placement_root)
                .is_some(),
            "the skeleton target is the future third-person animation hook"
        );

        // Control: the same finalize still fully finalizes an ordinary NPC.
        let mut world = World::new();
        let placement_root = world.spawn();
        let mut state = PrebakedNpcState {
            player_body: false,
            placement_root,
            skel_root: Some(world.spawn()),
            ..state
        };
        assert!(matches!(
            finalize_prebaked(&mut state, &mut world, &npc, &index),
            UnitOutcome::Complete(Some(root)) if root == placement_root
        ));
        assert!(
            world
                .get::<super::loot_appearance::NpcLootAppearance>(placement_root)
                .is_some(),
            "control: the ordinary NPC finalize installs loot-appearance state"
        );
    }

    /// The FO3/FNV humanoid's root pair as `skeleton.nif` binds it: the accumulation root holds
    /// the hip height and the quarter turn, its `NonAccum` child nothing.
    fn kf_rig() -> (World, EntityId, EntityId, EntityId, SkeletonMap) {
        use byroredux_core::animation::AnimationClipRegistry;
        use byroredux_core::ecs::components::Name;
        use byroredux_core::string::StringPool;
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.insert_resource(StringPool::new());
        world.insert_resource(crate::components::NameIndex::new());
        world.insert_resource(crate::components::SubtreeCache::new());
        world.insert_resource(AnimationClipRegistry::new());
        let (skeleton, root, child) = (world.spawn(), world.spawn(), world.spawn());
        let mut map = SkeletonMap::new();
        for (entity, name, parent, local) in [
            (skeleton, "Scene Root", None, Transform::IDENTITY),
            (root, "Bip01", Some(skeleton), Transform::new(Vec3::new(0.0, 67.8, -0.6), bind_turn(), 1.0)),
            (child, "Bip01 NonAccum", Some(root), Transform::IDENTITY),
        ] {
            let symbol = world.resource_mut::<StringPool>().intern(name);
            world.insert(entity, Name(symbol));
            world.insert(entity, local);
            if let Some(parent) = parent {
                world.insert(entity, Parent(parent));
                add_child(&mut world, parent, entity);
            }
            map.insert(Arc::from(name), entity);
        }
        (world, skeleton, root, child, map)
    }

    fn bind_turn() -> Quat {
        Quat::from_rotation_y(std::f32::consts::FRAC_PI_2)
    }

    /// The pair's combined pose under the skeleton root.
    fn child_in_skeleton(world: &World, root: EntityId, child: EntityId) -> (Vec3, Quat) {
        let (of_root, of_child) =
            (*world.get::<Transform>(root).unwrap(), *world.get::<Transform>(child).unwrap());
        let (translation, rotation, _) = GlobalTransform::compose_trs(
            of_root.translation,
            of_root.rotation,
            of_root.scale,
            of_child.translation,
            of_child.rotation,
            of_child.scale,
        );
        (translation, rotation)
    }

    #[test]
    fn settling_the_accumulation_root_moves_nothing_at_rest() {
        let (mut world, _, root, child, map) = kf_rig();
        let before = child_in_skeleton(&world, root, child);
        settle_accumulation_roots(&mut world, &map);
        let local = *world.get::<Transform>(root).unwrap();
        assert!(local.translation == Vec3::ZERO && local.rotation == Quat::IDENTITY, "{local:?}");
        let after = child_in_skeleton(&world, root, child);
        assert!(after.0.abs_diff_eq(before.0, 1e-4) && after.1.angle_between(before.1) < 1e-3);
        // A corpse pose composes the moved turn back, so it lands where it did under the bind.
        let authored = Quat::from_rotation_x(0.7);
        let bind = world.get::<crate::ragdoll_pose::AccumRootBind>(child).map(|b| *b);
        let posed = crate::ragdoll_pose::authored_root_rotation(bind, authored);
        assert!(posed.angle_between(bind_turn() * authored) < 1e-3);
        // Settling twice must not forget the turn it moved.
        settle_accumulation_roots(&mut world, &map);
        let kept = world.get::<crate::ragdoll_pose::AccumRootBind>(child).unwrap().0;
        assert!(kept.angle_between(bind_turn()) < 1e-3);
    }

    /// #7444 — which way a KF body faces must not depend on which clips played before. The clips
    /// are shaped as import hands them over: idle with no root track (FO3/FNV `mtidle`), a walk
    /// whose root track is travel only (every walk, once an unchanging root turn is dropped),
    /// each keying the quarter turn on the `NonAccum` child.
    #[test]
    fn a_kf_rigs_facing_does_not_depend_on_which_clips_played_before() {
        use byroredux_core::animation::{
            AnimationClip, AnimationClipRegistry, AnimationLayer, AnimationPlayer, AnimationStack,
            CycleType, KeyType, RotationKey, TransformChannel, TranslationKey,
        };
        use byroredux_core::string::StringPool;
        let channel = |height: Option<f32>, turned: bool| TransformChannel {
            translation_keys: height
                .map(|y| TranslationKey {
                    time: 0.0,
                    value: Vec3::new(0.0, y, 0.0),
                    forward: Vec3::ZERO,
                    backward: Vec3::ZERO,
                    tbc: None,
                })
                .into_iter()
                .collect(),
            translation_type: KeyType::Linear,
            rotation_keys: turned
                .then(|| RotationKey { time: 0.0, value: bind_turn(), tbc: None })
                .into_iter()
                .collect(),
            rotation_type: KeyType::Linear,
            scale_keys: Vec::new(),
            scale_type: KeyType::Linear,
            priority: 0,
        };
        // `devour` turns the root as it plays, as Dead Money's spinebreaker clip does; the clip
        // after it keys nothing for the root. Each order runs through a player and through a stack.
        let orders = [
            ["idle", "walk", "idle"],
            ["walk", "idle", "walk"],
            ["crouch", "idle", "crouch"],
            ["idle", "devour", "idle"],
            ["walk", "devour", "crouch"],
        ];
        for (order, blended) in orders.iter().flat_map(|&order| [(order, false), (order, true)]) {
            let (mut world, skeleton, root, child, map) = kf_rig();
            settle_accumulation_roots(&mut world, &map);
            let driver = world.spawn();
            // The system leaves early, before the stack pass, in a world that never had a player.
            world.register::<AnimationPlayer>();
            for name in order {
                let handle = {
                    let mut pool = world.resource_mut::<StringPool>();
                    let mut channels = rustc_hash::FxHashMap::default();
                    let height = if name == "crouch" { 25.0 } else { 66.3 };
                    channels.insert(pool.intern("Bip01 NonAccum"), channel(Some(height), true));
                    if name == "walk" {
                        channels.insert(pool.intern("Bip01"), channel(Some(0.0), false));
                    }
                    if name == "devour" {
                        let mut turning = channel(None, false);
                        turning.rotation_keys = [(0.0, Quat::IDENTITY), (1.0, bind_turn())]
                            .map(|(time, value)| RotationKey { time, value, tbc: None })
                            .into();
                        channels.insert(pool.intern("Bip01"), turning);
                    }
                    let clip = AnimationClip {
                        name: name.into(),
                        duration: 1.0,
                        cycle_type: CycleType::Loop,
                        frequency: 1.0,
                        phase: 0.0,
                        weight: 1.0,
                        accum_root_name: Some(pool.intern("Bip01")),
                        channels,
                        float_channels: Vec::new(),
                        color_channels: Vec::new(),
                        bool_channels: Vec::new(),
                        texture_flip_channels: Vec::new(),
                        text_keys: Vec::new(),
                        root_yaw: Vec::new(),
                        derived_motion: None,
                    };
                    drop(pool);
                    world.resource_mut::<AnimationClipRegistry>().add(clip)
                };
                if blended {
                    let mut stack = AnimationStack::new();
                    stack.root_entity = Some(skeleton);
                    stack.layers.push(AnimationLayer::new(handle));
                    world.insert(driver, stack);
                } else {
                    world.insert(driver, AnimationPlayer::new(handle).with_root(skeleton));
                }
                crate::systems::animation_system(&world, 0.1);
                let (at, turn) = child_in_skeleton(&world, root, child);
                if name == "devour" {
                    // A root turn that changes is the clip's own and is played.
                    let of_root = world.get::<Transform>(root).unwrap().rotation;
                    assert!(of_root.angle_between(Quat::IDENTITY) > 0.05, "{order:?} {blended}");
                    continue;
                }
                assert!(
                    turn.angle_between(bind_turn()) < 1e-3,
                    "{order:?} blended={blended}: after {name} the body has turned {:.0} degrees off its bind",
                    turn.angle_between(bind_turn()).to_degrees()
                );
                let expected = if name == "crouch" { 25.0 } else { 66.3 };
                assert!((at.y - expected).abs() < 1e-3, "{order:?}: {name} hip height {}", at.y);
            }
        }
    }

    /// A rig nothing settled keeps the turn its node holds when a clip keys none: a placed
    /// model's root is its pose, not an accumulation (#7444).
    #[test]
    fn an_unsettled_root_keeps_its_rotation_under_a_clip_that_keys_none() {
        use byroredux_core::animation::{AnimationClip, AnimationClipRegistry, AnimationPlayer, CycleType};
        use byroredux_core::string::StringPool;
        let (mut world, skeleton, root, _, _) = kf_rig();
        let clip = {
            let mut pool = world.resource_mut::<StringPool>();
            AnimationClip {
                name: "rootless".into(),
                duration: 1.0,
                cycle_type: CycleType::Loop,
                frequency: 1.0,
                phase: 0.0,
                weight: 1.0,
                accum_root_name: Some(pool.intern("Bip01")),
                channels: Default::default(),
                float_channels: Vec::new(),
                color_channels: Vec::new(),
                bool_channels: Vec::new(),
                texture_flip_channels: Vec::new(),
                text_keys: Vec::new(),
                root_yaw: Vec::new(),
                derived_motion: None,
            }
        };
        let handle = world.resource_mut::<AnimationClipRegistry>().add(clip);
        let driver = world.spawn();
        world.insert(driver, AnimationPlayer::new(handle).with_root(skeleton));
        crate::systems::animation_system(&world, 0.1);
        let turn = world.get::<Transform>(root).unwrap().rotation;
        assert!(turn.angle_between(bind_turn()) < 1e-3, "{turn:?}");
    }

    /// #7466 — a subtree's name map is lowercased and a spawn's keeps the authored case.
    /// Both settle, and neither reports a case mismatch between files (#2458).
    #[test]
    fn settling_reports_no_case_mismatch_with_either_name_map() {
        let reported = || crate::name_lookup::FALLBACKS_ON_THIS_THREAD.with(std::cell::Cell::get);
        let before = reported();

        let (mut world, skeleton, root, _, _) = kf_rig();
        settle_loaded_subtree(&mut world, skeleton);
        assert!(world.has::<crate::ragdoll_pose::SettledAccumRoot>(root), "the lowercased map");

        let (mut world, _, root, _, map) = kf_rig();
        assert!(map.contains_key("Bip01 NonAccum"), "the authored-case map");
        settle_accumulation_roots(&mut world, &map);
        assert!(world.has::<crate::ragdoll_pose::SettledAccumRoot>(root));

        assert_eq!(reported(), before);
        // The count does move for a lookup that needs the fallback.
        assert!(crate::name_lookup::get_case_insensitive(&map, "bip01 nonaccum").is_some());
        assert_eq!(reported(), before + 1);
    }

    /// The loose-file viewer has no skeleton name map; it settles from the loaded subtree.
    #[test]
    fn a_loaded_subtree_is_settled_like_a_spawned_skeleton() {
        let (mut world, skeleton, root, child, _) = kf_rig();
        let before = child_in_skeleton(&world, root, child);
        settle_loaded_subtree(&mut world, skeleton);
        let local = *world.get::<Transform>(root).unwrap();
        assert!(local.translation == Vec3::ZERO && local.rotation == Quat::IDENTITY, "{local:?}");
        assert!(world.has::<crate::ragdoll_pose::SettledAccumRoot>(root));
        let after = child_in_skeleton(&world, root, child);
        assert!(after.0.abs_diff_eq(before.0, 1e-4) && after.1.angle_between(before.1) < 1e-3);
    }

    /// #7444 — both places that give a `.kf` clip a skeleton need a GPU to run, so the calls are
    /// pinned in source: spawn settles before anything reads the bones, and the viewer settles
    /// before it starts playback.
    #[test]
    fn both_kf_skeleton_routes_settle_the_accumulation_root_first() {
        let order_in = |source: &str, function: &str, call: &str, later: &str| {
            let source = byroredux_core::source_scan::production_text(source);
            let body = &source[source.find(function).unwrap_or_else(|| panic!("{function}"))..];
            let call_at = body.find(call).unwrap_or_else(|| panic!("{function} lost `{call}`"));
            let later_at = body.find(later).unwrap_or_else(|| panic!("{function} lost `{later}`"));
            assert!(call_at < later_at, "{function}: `{call}` must precede `{later}`");
        };
        order_in(
            include_str!("mod.rs"),
            "fn spawn_skeleton_unit(",
            "settle_accumulation_roots(world, &skel_map);",
            "keyframe_live_ragdoll_bones(world",
        );
        order_in(
            include_str!("../../scene.rs"),
            "fn start_cli_animation(",
            "crate::npc_spawn::settle_loaded_subtree(world, root);",
            "AnimationPlayer::new(",
        );
    }
}
