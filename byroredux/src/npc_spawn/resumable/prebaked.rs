//! Pre-baked spawn arm (#5091 split of `resumable.rs`): the Skyrim+
//! state machine that composes authored face/body NIFs rather than
//! building a head through runtime FaceGen.
use super::*;

pub(super) struct PrebakedNpcState {
    pub(super) appearance: NpcLootAppearance,
    pub(super) placement_root: EntityId,
    pub(super) skel_root: Option<EntityId>,
    pub(super) skel_map: SkeletonMap,
    pub(super) skeleton_path: Option<String>,
    pub(super) facegen_path: Option<String>,
    pub(super) tint_path: Option<String>,
    pub(super) armor: Vec<SpawnArmor>,
    /// #3409 — biped bits an equipped item took from the FaceGen head, in
    /// `hide_skin_partitions` format. See `NpcEquipState::facegen_hidden_mask`.
    pub(super) facegen_hidden_mask: u32,
    pub(super) equipped_armor_count: u32,
    /// #4700 — [`RuntimeNpcState::combat_anim_draugr`]'s pre-baked twin,
    /// from the same `Use Traits`-resolved race.
    pub(super) combat_anim_draugr: bool,
    /// Player-body attach — same finalize-skip contract as the runtime twin.
    pub(super) player_body: bool,
    /// #5095 / #5408 — the head-part meshes (HDPT model paths) the fallback
    /// assembles via [`PrebakedPhase::HeadParts`] when the per-NPC FaceGen
    /// mesh is missing: the race's per-gender base head parts, minus each
    /// type the NPC's own `PNAM` list authors, then the NPC's parts, then each
    /// loaded part's `HNAM` extras depth-first (see
    /// [`prebaked_head_fallback_paths`]). Vanilla Skyrim ships no
    /// `facegeom\skyrim.esm\00000007.nif` for the player record, so the
    /// third-person player rendered headless — no head, eyes, hair or brows —
    /// through exactly this miss. The list is the Use-Traits terminal's (#6113).
    pub(super) head_fallback: Vec<HeadFallbackPart>,
    pub(super) phase: PrebakedPhase,
}

impl PrebakedNpcState {
    /// Missing per-NPC FaceGen is a visual degradation, not the end of the
    /// spawn job. #5095 / #5408 — the head degrades to the head-part
    /// fallback (race base parts + the NPC's own `PNAM` parts + extras) when
    /// that yields any (vanilla Skyrim's player is the canonical case: no
    /// player facegeom exists); only an NPC with neither race head parts nor
    /// a `PNAM` list continues headless. Armor, animation/ragdoll targeting, AI, and descendant
    /// tagging still have to finalize on the already-loaded skeleton.
    pub(super) fn skip_missing_facegen(&mut self) -> UnitOutcome {
        if self.head_fallback.is_empty() {
            self.phase = PrebakedPhase::Armor(0);
        } else {
            log::info!(
                "NPC pre-baked FaceGen miss — assembling the head from {} \
                 fallback head part(s) (race base parts + the NPC's PNAM) instead",
                self.head_fallback.len(),
            );
            self.phase = PrebakedPhase::HeadParts(0);
        }
        UnitOutcome::Continue
    }
}

/// One mesh of the [`PrebakedNpcState::head_fallback`] list (#5408): its
/// `HDPT.MODL` path, and whether the part is the `Face` type (`PNAM` 1) so
/// the P3 gate can require an actual face, not just any head part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HeadFallbackPart {
    pub(super) path: String,
    pub(super) is_face: bool,
    pub(super) speech: Option<HeadSpeech>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HeadSpeech {
    mesh_name: String,
    tri_path: String,
}

/// How [`HeadSpeech`] finds the face mesh in a head scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SpeechMesh {
    /// A baked FaceGen file holds every head part, each shape named after its `HDPT`.
    NamedAfterHdpt,
    /// A head part's own model holds that part alone, under the asset's shape name (vanilla
    /// `FemaleHeadNord` is the shape `FemaleHead`), so the sidecar's topology finds it (#7549).
    FittingTheSidecar,
}

/// The mesh that took the speech targets, by its shape name, for binding after the spawn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SpeechTarget(Option<std::sync::Arc<str>>);

impl HeadSpeech {
    fn install(
        &self,
        scene: &mut byroredux_nif::import::ImportedScene,
        assets: &TextureProvider,
        finding: SpeechMesh,
    ) -> Option<SpeechTarget> {
        let tri = assets.extract_mesh(&self.tri_path)
            .and_then(|bytes| crate::systems::dialogue_face::read_speech_tri(&self.tri_path, &bytes));
        self.install_into(&mut scene.meshes, tri, finding)
    }

    pub(super) fn install_into(
        &self,
        meshes: &mut [byroredux_nif::import::ImportedMesh],
        mut tri: Option<byroredux_facegen::tri::TriSpeech>,
        finding: SpeechMesh,
    ) -> Option<SpeechTarget> {
        meshes
            .iter_mut()
            .filter(|mesh| {
                finding == SpeechMesh::FittingTheSidecar
                    || mesh.name.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(&self.mesh_name))
            })
            // A mesh the sidecar does not fit leaves `tri` for the next one.
            .find_map(|mesh| {
                crate::systems::dialogue_face::install_skyrim_targets(mesh, &mut tri)
                    .then(|| SpeechTarget(mesh.name.clone()))
            })
    }
}

impl SpeechTarget {
    fn bind(&self, world: &mut World, ctx: &VulkanContext, root: EntityId, speaker: EntityId) {
        let mesh = self.mesh_in(world, root, |entity| {
            ctx.skin.morph_slots.get(&entity).is_some_and(|slot| {
                slot.target_count() as usize == byroredux_facegen::lip::PHONEMES.len()
            })
        });
        if let Some(mesh) = mesh {
            crate::systems::dialogue_face::bind(world, mesh, speaker);
        }
    }

    /// The mesh under `root` that this names, among those `has_targets` accepts.
    /// The subtree is collected before `Name` and the pool are taken: `Children`
    /// comes first in the order the subtree name map records (#7806, #7470).
    fn mesh_in(
        &self,
        world: &World,
        root: EntityId,
        has_targets: impl Fn(EntityId) -> bool,
    ) -> Option<EntityId> {
        let subtree = byroredux_core::ecs::collect_subtree(world, root);
        let names = world.query::<Name>()?;
        let pool = world.resource::<StringPool>();
        subtree.into_iter().find(|&entity| {
            has_targets(entity)
                && self.0.as_deref().is_none_or(|expected| {
                    names.get(entity).and_then(|name| pool.resolve(name.0))
                        .is_some_and(|name| name.eq_ignore_ascii_case(expected))
                })
        })
    }
}

/// `HDPT.PNAM` part type 1.
const HEAD_PART_TYPE_FACE: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PrebakedPhase {
    Skeleton,
    Facegen,
    /// #5095 / #5408 — the head-part fallback (race base parts + the NPC's
    /// own parts + extras) for a missing per-NPC FaceGen mesh; index into [`PrebakedNpcState::head_fallback`]. Transitions to
    /// `Armor(0)` when the list is exhausted, exactly where the Facegen
    /// phase's success path goes.
    HeadParts(usize),
    Armor(usize),
    Finalize,
}


#[allow(clippy::too_many_arguments)] // Per-actor prepare inputs: the NPC record, plugin, index and placement transform are independent of one another.
pub(super) fn prepare_prebaked_state(
    world: &mut World,
    npc: &NpcRecord,
    game: GameKind,
    plugin_name: &str,
    ref_pos: Vec3,
    ref_rot: Quat,
    ref_scale: f32,
    index: &EsmIndex,
    player_body: bool,
) -> PrebakedNpcState {
    let (placement_root, resolved) =
        spawn_placement_root(world, npc, ref_pos, ref_rot, ref_scale, index, player_body);
    // #4092 (D5-01) — the "Use Traits" terminal off the spawn boundary's
    // one resolution (#4457).
    let traits = resolved.r#traits;
    let gender = Gender::from_acbs_flags(traits.acbs_flags);
    // P3 mid-life gear import — the body class the gear-mesh resolution
    // below uses, retained so a mid-life equip resolves the same meshes.
    world.insert(
        placement_root,
        crate::npc_spawn::ActorBodyClass {
            gender,
            race_form_id: traits.race_form_id,
        },
    );
    let skeleton_path = npc_skeleton_path(game, traits, index);
    let equip = build_npc_equip_state(&resolved, index, game, gender);
    let facegen_hidden_mask = equip.facegen_hidden_mask;
    let mut appearance = NpcLootAppearance::default();
    appearance.parts = equip
        .restore_skin_paths
        .iter()
        .map(|path| RestorePart::body(path))
        .collect();
    let armor = SpawnArmor::collect(placement_root, equip.armor_to_spawn);
    // The player body does not insert these: the player entity already owns
    // its Inventory/EquipmentSlots/EquippedWeapon (stamped from the same
    // resolved `NPC_ 0x7` by `inventory::attach_to_player`), and its equip
    // indices reference the shared `ItemInstancePool` handles — overwriting
    // them with a second resolution's rows would orphan the player's real
    // instances.
    if !player_body {
        let inventory = crate::inventory::materialize_fallout_conditions(world, equip.inventory, equip.conditions);
        crate::inventory::insert_built_inventory(world, placement_root, inventory);
        world.insert(placement_root, equip.equipment_slots);
        if let Some(weapon) = equip.equipped_weapon {
            world.insert(placement_root, weapon);
        }
    }

    PrebakedNpcState {
        skeleton_path,
        appearance,
        placement_root,
        skel_root: None,
        skel_map: HashMap::new(),
        // #6113 — the face is a Use-Traits field (the CK bakes facegeom for the
        // record that owns the face, not for an inheriting shell: 2,051 of
        // Skyrim.esm's 2,053 Use-Traits records ship none), so the facegeom /
        // facetint ids come from the terminal, and `plugin_name` is the
        // terminal's owner - the caller resolves it from the same chain.
        facegen_path: prebaked_facegen_nif_path(plugin_name, traits.form_id),
        // #6099 — Skyrim-only; see `prebaked_tint_path_for`.
        tint_path: prebaked_tint_path_for(game, plugin_name, traits.form_id),
        armor,
        facegen_hidden_mask,
        equipped_armor_count: 0,
        combat_anim_draugr: is_draugr_race(index.races.get(&traits.race_form_id)),
        player_body,
        // The PNAM head-part list is the terminal's too: the shell's own is
        // ignored by the game for an actor that uses its template's traits.
        head_fallback: prebaked_head_fallback_paths(traits, traits.race_form_id, gender, index),
        phase: PrebakedPhase::Skeleton,
    }
}

/// #5095 / #5408 — the head-part meshes (`HDPT.MODL` paths) a facegeom-less
/// NPC's head is assembled from, for a missing per-NPC FaceGen mesh.
///
/// The set is the race's per-gender base head parts (`RACE` Head Data →
/// `HEAD`, the CK "Base Head Parts": Face, Eyes, Hair, Facial Hair,
/// Eyebrows, plus the Misc mouth), with each type the NPC's own `PNAM` list
/// authors replacing the race's part of that type (the CK Character Gen
/// Parts tab edits the base parts per type; the vanilla player authors one
/// hair while `NordRace` carries a hair too, so both cannot load). The NPC's
/// parts follow the race's, then each loaded part's `HNAM` extra parts
/// (hair → hairline) are appended depth-first, deduplicated — which also
/// breaks any extra-part cycle.
///
/// The per-type rule is read from those two sources, not from engine code
/// (SKSE `TESNPC::GetCurrentHeadPartByType` is not available here): for a
/// type the NPC does not author it is the race's part under either reading,
/// and a Misc/Scar part the NPC authors replaces the race's Misc part under
/// this reading only.
///
/// Unresolvable FormIDs and path-less records are skipped: a half list beats
/// none, and the alternative (a wrong-form collision) is exactly what the
/// load order's remap already prevents. Pure so a unit test can pin the
/// ordering and the skip rules without a GPU.
pub(super) fn prebaked_head_fallback_paths(
    npc: &NpcRecord,
    race_form_id: u32,
    gender: Gender,
    index: &EsmIndex,
) -> Vec<HeadFallbackPart> {
    let npc_parts: &[u32] = npc
        .face_morphs
        .as_ref()
        .map_or(&[], |face| face.head_parts.as_slice());
    let authored_types: Vec<u32> = npc_parts
        .iter()
        .filter_map(|form| index.head_parts.get(form)?.part_type)
        .collect();
    let section = match gender {
        Gender::Male => 0u8,
        Gender::Female => 1u8,
    };
    let race_parts = index
        .races
        .get(&race_form_id)
        .into_iter()
        .flat_map(|race| {
            race.base_head_parts
                .iter()
                .filter(move |(gender_section, _)| gender_section.is_none_or(|g| g == section))
                .map(|&(_, form)| form)
        })
        .filter(|form| {
            // A race part the NPC overrides by type is dropped; an
            // unresolvable one is skipped below with every other dangling
            // reference.
            index
                .head_parts
                .get(form)
                .and_then(|hdpt| hdpt.part_type)
                .is_none_or(|part_type| !authored_types.contains(&part_type))
        });

    let mut seen = std::collections::HashSet::new();
    let mut paths = Vec::new();
    let mut stack: Vec<u32> = Vec::new();
    for root in race_parts.chain(npc_parts.iter().copied()) {
        stack.push(root);
        while let Some(form) = stack.pop() {
            if !seen.insert(form) {
                continue;
            }
            let Some(hdpt) = index.head_parts.get(&form) else {
                continue;
            };
            if !hdpt.model_path.is_empty() {
                let is_face = hdpt.part_type == Some(HEAD_PART_TYPE_FACE);
                let speech = hdpt.animation_tri.as_ref()
                    .filter(|_| index.game == GameKind::Skyrim && is_face && !hdpt.editor_id.is_empty())
                    .map(|path| HeadSpeech { mesh_name: hdpt.editor_id.clone(), tri_path: path.clone() });
                paths.push(HeadFallbackPart {
                    path: hdpt.model_path.clone(),
                    is_face,
                    speech,
                });
            }
            // Reversed so the first authored extra pops first.
            stack.extend(hdpt.extra_parts.iter().rev().copied());
        }
    }
    paths
}

pub(super) fn advance_prebaked_unit(
    state: &mut PrebakedNpcState,
    world: &mut World,
    ctx: &mut VulkanContext,
    npc: &NpcRecord,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
    index: &EsmIndex,
) -> UnitOutcome {
    match state.phase {
        PrebakedPhase::Skeleton => {
            let Some(skel_path) = state.skeleton_path.as_deref() else {
                return UnitOutcome::Complete(None);
            };
            let SkeletonUnit::Loaded { root: skel_root, skel_map } = spawn_skeleton_unit(
                world,
                ctx,
                tex_provider,
                mat_provider,
                npc,
                skel_path,
                state.placement_root,
                state.player_body,
            ) else {
                return UnitOutcome::Complete(Some(state.placement_root));
            };
            state.skel_root = skel_root;
            state.skel_map = skel_map;
            state.phase = PrebakedPhase::Facegen;
            UnitOutcome::Continue
        }
        PrebakedPhase::Facegen => {
            let Some(facegen_path) = state.facegen_path.as_deref() else {
                log::debug!(
                    "NPC {:08X}: empty plugin name in load order; skipping pre-baked FaceGen",
                    npc.form_id,
                );
                return state.skip_missing_facegen();
            };
            let Some(data) = tex_provider.extract_mesh(facegen_path) else {
                log::debug!(
                    "NPC {:08X} ({}): pre-baked FaceGen '{}' not in archives — \
                     NPC visible as skeleton-only (no per-NPC mesh)",
                    npc.form_id,
                    npc.editor_id,
                    facegen_path,
                );
                return state.skip_missing_facegen();
            };
            let tint_path = state
                .tint_path
                .as_deref()
                .filter(|path| tex_provider.extract(path).is_some());
            // #3409 — the head is a multi-region mesh source exactly like the
            // race skin (partitions 130 head+beard / 131 hair / 143 ears /
            // 132 neck), so it needs the SAME pre-spawn hook the armour phase
            // below uses. Passing `None` here is why hair rendered through
            // every helmet: the mask, the biped→partition mapping and the
            // hook all existed and all worked; nothing wired them together.
            let hidden_biped_mask = state.facegen_hidden_mask;
            let speech = state.head_fallback.iter().find_map(|part| part.speech.as_ref());
            let mut installed_speech = None;
            let mut prepare_head = |scene: &mut byroredux_nif::import::ImportedScene| {
                installed_speech = speech
                    .and_then(|speech| speech.install(scene, tex_provider, SpeechMesh::NamedAfterHdpt));
                if hidden_biped_mask != 0 {
                    hide_skin_partitions(scene, hidden_biped_mask);
                }
            };
            let pre_spawn: Option<&mut dyn FnMut(&mut byroredux_nif::import::ImportedScene)> =
                (hidden_biped_mask != 0 || speech.is_some()).then_some(&mut prepare_head);
            let (_, root, _) = load_nif_bytes_with_skeleton(
                world,
                ctx,
                &data,
                facegen_path,
                tex_provider,
                mat_provider,
                Some(&state.skel_map),
                tint_path,
                pre_spawn,
            );
            if let Some(root) = root {
                parent_part(world, state.placement_root, root);
                if let Some(speech) = installed_speech {
                    speech.bind(world, ctx, root, state.placement_root);
                }
                if hidden_biped_mask != 0 {
                    state.appearance.original_roots.push(root);
                    state.appearance.parts.push(RestorePart {
                        path: facegen_path.to_owned(),
                        tint: tint_path.map(str::to_owned),
                        body_texture: None,
                    });
                }
            }
            state.phase = PrebakedPhase::Armor(0);
            UnitOutcome::Continue
        }
        PrebakedPhase::HeadParts(index) => {
            // #5095 — a facegeom-less NPC's head, assembled from its own
            // PNAM head-part list. Loaded like the Facegen mesh it stands
            // in for (same skeleton map, same #3409 hidden-partition
            // handling for a helmet that displaces the head), parented to
            // the placement root, and registered as a restorable part so
            // re-equip swaps restore it the way they restore the facegen.
            let Some(fallback_part) = state.head_fallback.get(index) else {
                state.phase = PrebakedPhase::Armor(0);
                return UnitOutcome::Continue;
            };
            let part_path = fallback_part.path.as_str();
            let is_face = fallback_part.is_face;
            let hidden_biped_mask = state.facegen_hidden_mask;
            // #7549 — the face part takes its speech targets here, as the baked head does.
            let speech = fallback_part.speech.as_ref();
            let mut installed_speech = None;
            let mut prepare_part = |scene: &mut byroredux_nif::import::ImportedScene| {
                installed_speech = speech
                    .and_then(|speech| speech.install(scene, tex_provider, SpeechMesh::FittingTheSidecar));
                if hidden_biped_mask != 0 {
                    hide_skin_partitions(scene, hidden_biped_mask);
                }
            };
            let pre_spawn: Option<
                &mut dyn FnMut(&mut byroredux_nif::import::ImportedScene),
            > = (hidden_biped_mask != 0 || speech.is_some()).then_some(&mut prepare_part);
            // #6124 — the PNAM fallback head parts are shared across
            // NPCs: the bytes are read only on an import-cache miss.
            let loaded = load_nif_extracting_with_skeleton(
                world,
                ctx,
                part_path,
                tex_provider,
                mat_provider,
                Some(&state.skel_map),
                None,
                pre_spawn,
            );
            match loaded {
                Some((_, root, _)) => {
                    if let Some(root) = root {
                        parent_part(world, state.placement_root, root);
                        if let Some(speech) = installed_speech {
                            speech.bind(world, ctx, root, state.placement_root);
                        }
                        // #5095 — mark the fallback head so player.body can
                        // count it (the P3 head gate).
                        world.insert(root, crate::npc_spawn::HeadPartRoot { is_face });
                        if hidden_biped_mask != 0 {
                            state.appearance.original_roots.push(root);
                            state.appearance.parts.push(RestorePart {
                                path: part_path.to_owned(),
                                tint: None,
                                body_texture: None,
                            });
                        }
                    }
                }
                None => log::debug!(
                    "NPC {:08X} ({}): head-part mesh '{}' not in archives",
                    npc.form_id,
                    npc.editor_id,
                    part_path,
                ),
            }
            let next = index + 1;
            state.phase = if next < state.head_fallback.len() {
                PrebakedPhase::HeadParts(next)
            } else {
                PrebakedPhase::Armor(0)
            };
            UnitOutcome::Continue
        }
        PrebakedPhase::Armor(index) => {
            let Some(armor) = state.armor.get(index) else {
                state.phase = PrebakedPhase::Finalize;
                return UnitOutcome::Continue;
            };
            super::spawn_armor_or_log(
                world,
                ctx,
                tex_provider,
                mat_provider,
                npc,
                &state.skel_map,
                &mut state.appearance,
                &mut state.equipped_armor_count,
                armor,
            );
            let next = index + 1;
            state.phase = if next < state.armor.len() {
                PrebakedPhase::Armor(next)
            } else {
                PrebakedPhase::Finalize
            };
            UnitOutcome::Continue
        }
        PrebakedPhase::Finalize => finalize_prebaked(state, world, npc, index),
    }
}

/// The pre-baked path's finalize unit: animation targeting, the Draugr
/// combat marker, AI, actor tagging and loot appearance on the assembled
/// skeleton. Split from [`advance_prebaked_unit`] because it needs no GPU
/// context, so a test can drive it through the real spawn state (#4700).
pub(super) fn finalize_prebaked(
    state: &mut PrebakedNpcState,
    world: &mut World,
    npc: &NpcRecord,
    index: &EsmIndex,
) -> UnitOutcome {
    if state.equipped_armor_count > 0 {
        log::info!(
            "NPC {:08X} ({}): equipped {} armor mesh(es) on pre-baked path \
             ({} armor candidates queued)",
            npc.form_id,
            npc.editor_id,
            state.equipped_armor_count,
            state.armor.len(),
        );
    }
    if let Some(skeleton_root) = state.skel_root {
        super::attach_skeleton_runtime(
            world,
            state.placement_root,
            skeleton_root,
            &state.skel_map,
            state.combat_anim_draugr && !state.player_body,
        );
        // M42.10/M42.11 — prebaked-path actors (Skyrim+) resolve
        // the same decoded HKX walk clip the runtime path uses,
        // with the same authored-stride speed derivation. The player
        // body takes neither from the job — `player_body::` attaches
        // its walk/idle playback beside the assembled root.
        if !state.player_body
            && let Some(handle) = world
                .try_resource::<crate::components::SkyrimWalkClip>()
                .and_then(|r| r.0)
            {
                super::attach_walk_animation(world, state.placement_root, handle);
            }
    }
    super::finish_actor(
        world,
        npc,
        index,
        state.placement_root,
        state.player_body,
        &mut state.appearance,
        &state.skel_map,
    );
    UnitOutcome::Complete(Some(state.placement_root))
}

#[cfg(test)]
mod speech_tests {
    use super::*;
    use byroredux_facegen::tri::TriSpeech;
    use byroredux_nif::import::{ImportedMesh, ImportedSkin};

    fn skinned(name: &str, vertices: usize) -> ImportedMesh {
        let indices = (0..vertices as u32).collect();
        let mut mesh = ImportedMesh::from_geometry(
            vec![[0.0; 3]; vertices], Vec::new(), Vec::new(), Vec::new(), Vec::new(), indices,
        );
        mesh.name = Some(name.into());
        mesh.skin = Some(ImportedSkin {
            bones: Vec::new(),
            skeleton_root: None,
            vertex_bone_indices: Vec::new(),
            vertex_bone_weights: Vec::new(),
            global_skin_transform: [[0.0; 4]; 4],
            body_part_flags: Vec::new(),
            triangle_body_parts: Vec::new(),
        });
        mesh
    }

    fn sidecar() -> TriSpeech {
        TriSpeech {
            vertex_count: 6,
            indices: (0..6).collect(),
            deltas: std::array::from_fn(|_| vec![[0.0; 3]; 6]),
        }
    }

    /// #7549 — a head part's own model names its shape after the asset, not the `HDPT` (vanilla
    /// `FemaleHeadNord` is `FemaleHead`), so the fallback finds the face by the sidecar's topology. A baked
    /// FaceGen file holds many shapes and keeps finding the face by name.
    #[test]
    fn a_standalone_face_part_takes_speech_targets_whatever_its_shape_name() {
        let speech = HeadSpeech { mesh_name: "FemaleHeadNord".to_owned(), tri_path: "femalehead.tri".to_owned() };

        let mut part = [skinned("Brows", 3), skinned("FemaleHead", 6)];
        assert_eq!(
            speech.install_into(&mut part, Some(sidecar()), SpeechMesh::NamedAfterHdpt),
            None,
            "no shape carries the HDPT's name"
        );
        assert_eq!(
            speech.install_into(&mut part, Some(sidecar()), SpeechMesh::FittingTheSidecar),
            Some(SpeechTarget(Some("FemaleHead".into()))),
        );
        assert!(part[0].morph_targets.is_none(), "a shape the sidecar does not fit is left alone");
        assert_eq!(part[1].morph_targets.as_ref().map(Vec::len), Some(byroredux_facegen::lip::PHONEMES.len()));

        // The baked file: another shape of the same topology comes first; the name picks the face.
        let mut baked = [skinned("Twin", 6), skinned("femaleheadnord", 6)];
        assert_eq!(
            speech.install_into(&mut baked, Some(sidecar()), SpeechMesh::NamedAfterHdpt),
            Some(SpeechTarget(Some("femaleheadnord".into()))),
        );
        assert!(baked[0].morph_targets.is_none());
    }

    /// #7806 — the speech mesh is looked up in the lock order the subtree name map records
    /// (`Children`, then `Name`). With `BYRO_LOCK_ORDER_CHECK=1` the reverse aborts here.
    #[test]
    fn the_speech_mesh_is_found_in_the_name_map_lock_order() {
        let mut world = World::new();
        let mut pool = StringPool::new();
        let (root, brows, face) = (world.spawn(), world.spawn(), world.spawn());
        world.insert(brows, Name(pool.intern("Brows")));
        world.insert(face, Name(pool.intern("FemaleHead")));
        world.insert(root, byroredux_core::ecs::Children(vec![brows, face]));
        world.insert_resource(pool);
        crate::anim_convert::build_subtree_name_map(&world, root);

        let named = SpeechTarget(Some("femalehead".into()));
        assert_eq!(named.mesh_in(&world, root, |_| true), Some(face));
        assert_eq!(named.mesh_in(&world, root, |entity| entity != face), None);
        assert_eq!(SpeechTarget(None).mesh_in(&world, root, |entity| entity == brows), Some(brows));
    }
}
