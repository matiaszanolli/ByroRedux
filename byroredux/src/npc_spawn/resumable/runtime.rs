//! Runtime-FaceGen spawn arm (#5091 split of `resumable.rs`): the
//! skeleton → body → head-parts → armor state machine for games without
//! pre-baked character meshes, its head/hair/morph assembly, and the
//! creature shortcut that reuses the same machine.
use super::*;
use super::super::loot_appearance::NpcLootAppearance;

pub(super) struct RuntimeNpcState {
    pub(super) appearance: NpcLootAppearance,
    pub(super) placement_root: EntityId,
    pub(super) skel_root: Option<EntityId>,
    pub(super) skel_map: SkeletonMap,
    /// Skeleton NIF for this actor. Per-game canonical path for `NPC_`;
    /// the record's own MODL for `CREA`, whose skeleton is per-creature
    /// (#2567). A field rather than a `humanoid_skeleton_path(game)` call in
    /// the Skeleton phase precisely so the two can differ.
    pub(super) skeleton_path: String,
    /// Actor-specific idle clip candidates, first that loads wins, when the
    /// actor doesn't animate off the shared per-cell humanoid idle pool.
    /// Non-empty for creatures — a rat's skeleton shares no bone names with
    /// the humanoid rig, so the pooled clip drives nothing (#2567). Several
    /// because the file name varies per game and per directory (#6078).
    pub(super) idle_kf_paths: Vec<String>,
    /// M42.10 — the creature's own walk-forward clip candidates, beside its
    /// skeleton (same per-directory convention as `idle_kf_paths`). Empty
    /// for humanoids, which resolve the shared per-cell clip by path at
    /// finalize.
    pub(super) walk_kf_paths: Vec<String>,
    /// M42.11 — body class for the gendered humanoid walk-clip lookup at
    /// finalize (`humanoid_walk_kf_path`). Creatures carry their resolved
    /// ACBS gender (unused by the per-directory creature path).
    pub(super) gender: Gender,
    pub(super) is_child: bool,
    pub(super) body_paths: Vec<String>,
    /// #5487 — RACE body-section `ICON` skin per entry of `body_paths`
    /// (parallel, `None` = keep the NIF's own texture). Oblivion authors
    /// per-race/per-gender body skins there; the NIFs all ship the
    /// Imperial skin, so without the override every beast and mer torso
    /// renders human and the neck seam blends against the wrong tone.
    pub(super) body_textures: Vec<Option<String>>,
    pub(super) head_path: Option<String>,
    pub(super) speech_morphs: bool,
    /// The race / gender head `ICON` (e.g. FO3 `Characters\Female\HeadHuman.dds`),
    /// replacing the head NIF's own (male default) base texture.
    pub(super) head_texture: Option<String>,
    pub(super) hair_path: Option<String>,
    /// The HAIR record's `ICON`, applied to a hair mesh whose own texture is
    /// absent from the archives (#7780).
    pub(super) hair_texture: Option<String>,
    /// Per-NPC HCLR colour in the renderer's normalized RGB convention.
    /// Classic hair textures are palettes rather than a final actor colour.
    pub(super) hair_tint: Option<[f32; 3]>,
    /// Oblivion, Fallout 3 and New Vegas loose head parts (hair, brows,
    /// eyes, mouth) are authored around the head pivot at the origin and
    /// mount below the shared head bone.
    pub(super) head_parts_use_head_bone_mount: bool,
    /// Fallout 3 / New Vegas hair is lit by the `HairTint` lighting-shader
    /// variants, whose vertex colour is a tint mask rather than a colour
    /// (see [`fallout_hair_tint_factor`]). This only selects the family whose
    /// hair carries the mask (Oblivion multiplies its diffuse instead); which
    /// *meshes* of the hair NIF carry it is what each authored, via
    /// `ImportedMaterial::fallout_hair` (#6130).
    pub(super) hair_uses_fallout_tint_mask: bool,
    pub(super) brow_path: Option<String>,
    pub(super) eye_paths: Vec<String>,
    /// Mouth / teeth / tongue (and, on Oblivion, ears) — the head
    /// sub-meshes that are *not* eyes, so they take no eye texture
    /// override. #3420.
    pub(super) head_sub_paths: Vec<String>,
    pub(super) eye_texture_override: Option<String>,
    pub(super) inventory: Option<Inventory>,
    pub(super) conditions: Vec<(byroredux_core::ecs::components::InventoryIndex, f32)>,
    pub(super) equipment_slots: Option<EquipmentSlots>,
    pub(super) equipped_weapon: Option<EquippedWeapon>,
    pub(super) armor: Vec<SpawnArmor>,
    pub(super) equipped_armor_count: u32,
    /// Blend the head / hand cuts into the neighbouring skin at spawn
    /// (Oblivion / FO3 / FNV runtime-assembled actors — see `seam_blend`).
    pub(super) blend_skin_seams: bool,
    /// Built once after the skeleton phase when `blend_skin_seams`.
    pub(super) seam_context: Option<std::sync::Arc<super::seam_blend::SeamContext>>,
    pub(super) phase: RuntimePhase,
    /// P2 combat tail — this actor's race resolves to the Draugr family,
    /// so finalize inserts `DraugrCombatAnim` and the combat-feedback
    /// system plays the attack/hit/death takes on it
    /// (`docs/engine/p2-combat-anim-sound-fixture.md`). Keyed on the
    /// RACE editor id (`DraugrRace*`), the same discriminator the body
    /// meshes follow; humans never set it.
    pub(super) combat_anim_draugr: bool,
    /// Player-body attach (`NpcSpawnJob::player_body`) — carried so the
    /// finalize unit can skip the player entity's already-owned state.
    pub(super) player_body: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RuntimePhase {
    Skeleton,
    Body(usize),
    Head,
    Hair,
    Brow,
    Eye(usize),
    HeadSubPart(usize),
    Armor(usize),
    Finalize,
}

/// Every RACE head-part mesh matching one of `roles`, in role order,
/// filtered to the section this actor's gender may wear.
///
/// The `section.is_none_or(...)` rule is the one the eye selector has
/// used since #3037: an untagged entry is shared (that is how Oblivion
/// authors its whole head section), a tagged one only applies to its
/// own gender. Roles a game does not author simply contribute nothing.
pub(super) fn head_part_paths(
    race: &RaceRecord,
    game: GameKind,
    roles: &[head_part::Role],
    want_gender_tag: u8,
) -> Vec<String> {
    head_part_entries(&race.head_parts, game, roles, want_gender_tag)
}

/// The race / gender base texture (`ICON`) for head-part `role`.
pub(super) fn head_part_texture(
    race: &RaceRecord,
    game: GameKind,
    role: head_part::Role,
    want_gender_tag: u8,
) -> Option<String> {
    head_part_entries(&race.head_part_textures, game, &[role], want_gender_tag)
        .into_iter()
        .next()
}

/// Select the RACE body-section `ICON` for one Oblivion mesh slot. Untagged
/// entries are shared; a gender-tagged entry applies only to that gender.
fn race_body_texture(
    race: Option<&RaceRecord>,
    icon_idx: u32,
    want_gender_tag: u8,
) -> Option<String> {
    race.and_then(|race| {
        race.body_part_textures
            .iter()
            .find(|(idx, texture, section)| {
                *idx == icon_idx
                    && !texture.is_empty()
                    && section.is_none_or(|tag| tag == want_gender_tag)
            })
            .map(|(_, texture, _)| texture.clone())
    })
    .filter(|texture| !texture.is_empty())
}

/// A body piece the restore path re-imports, carrying the race skin the
/// spawn-time import of the same mesh was given (#6128): the same
/// `humanoid_body_path_icon_index` -> `race_body_texture` lookup the spawn
/// uses, so the two cannot disagree.
fn restore_body_part(
    game: GameKind,
    race: Option<&RaceRecord>,
    want_gender_tag: u8,
    path: &str,
) -> RestorePart {
    let texture = crate::npc_spawn::humanoid_body_path_icon_index(game, path)
        .and_then(|icon_idx| race_body_texture(race, icon_idx, want_gender_tag));
    RestorePart::body_with_texture(path, texture)
}

/// Shared filter behind [`head_part_paths`] / [`head_part_texture`]: the
/// entries of an `(INDX, path, gender section)` list matching `roles`, in
/// role order.
pub(super) fn head_part_entries(
    entries: &[(u32, String, Option<u8>)],
    game: GameKind,
    roles: &[head_part::Role],
    want_gender_tag: u8,
) -> Vec<String> {
    roles
        .iter()
        .filter_map(|role| head_part::index_of(game, *role))
        .flat_map(|want_idx| {
            entries
                .iter()
                .filter(move |(part_idx, path, section)| {
                    *part_idx == want_idx
                        && !path.is_empty()
                        && section.is_none_or(|tag| tag == want_gender_tag)
                })
                .map(|(_, path, _)| path.clone())
        })
        .collect()
}

/// The single RACE head-part mesh for `role`, for this actor's gender.
pub(super) fn head_part_path(
    race: &RaceRecord,
    game: GameKind,
    role: head_part::Role,
    want_gender_tag: u8,
) -> Option<String> {
    head_part_paths(race, game, &[role], want_gender_tag)
        .into_iter()
        .next()
}

#[allow(clippy::too_many_arguments)] // Per-actor prepare inputs: the NPC and race records, game, index and placement transform are independent of one another.
pub(super) fn prepare_runtime_state(
    world: &mut World,
    npc: &NpcRecord,
    race: Option<&RaceRecord>,
    game: GameKind,
    ref_pos: Vec3,
    ref_rot: Quat,
    ref_scale: f32,
    index: &EsmIndex,
    player_body: bool,
) -> RuntimeNpcState {
    let (placement_root, resolved) =
        spawn_placement_root(world, npc, ref_pos, ref_rot, ref_scale, index, player_body);
    log::info!(
        "NPC {:08X} ({}) spawning at world [{:.0},{:.0},{:.0}] scale={:.2}",
        npc.form_id,
        npc.editor_id,
        ref_pos.x,
        ref_pos.y,
        ref_pos.z,
        ref_scale,
    );

    // #2567 (OBL-D3-01) — creatures reuse this whole state machine (skeleton
    // → parts → armor → finalize) but fill it from a different source. Their
    // MODL *is* the skeleton and their meshes come from NIFZ beside it, so
    // none of the humanoid recipe below (canonical body paths, RACE head,
    // hair / brow / eye head-parts) applies: a `CREA` references no RACE at
    // all — Oblivion's `CREA` `RNAM` is a 1-byte attack reach, not a FormID.
    // Return early with the creature shape rather than threading `if
    // is_creature` through every lookup.
    if npc.is_creature {
        return prepare_creature_state(world, npc, game, index, placement_root, &resolved);
    }

    // #6080 (CHAR-SD-01) — the Female flag is a Use-Traits field, so a
    // template-inheriting shell takes the gender of the terminal beside the
    // race, as the pre-baked arm and `npc_skeleton_path` already do.
    let gender = Gender::from_acbs_flags(resolved.r#traits.acbs_flags);
    // P3 mid-life gear import — the body class the gear-mesh resolution
    // below uses, retained so a mid-life equip resolves the same meshes.
    world.insert(
        placement_root,
        crate::npc_spawn::ActorBodyClass {
            gender,
            race_form_id: resolved.r#traits.race_form_id,
        },
    );
    // #4092 (D5-01) — the "Use Traits" terminal off the spawn boundary's
    // one resolution (#4457), the same source `stamp_character_components`'s
    // `Background` uses.
    let equip = build_npc_equip_state(&resolved, index, game, gender);
    let is_child = crate::npc_spawn::is_child_race(game, race.map(|race| race.race_flags));
    let want_gender_tag = match gender {
        Gender::Male => 0,
        Gender::Female => 1,
    };
    let mut appearance = NpcLootAppearance::default();
    appearance.parts = equip
        .restore_skin_paths
        .iter()
        .map(|path| restore_body_part(game, race, want_gender_tag, path))
        .collect();
    // #5487 — pair each mesh with the race's body-section ICON skin for
    // its slot (Oblivion only; FO3/FNV body skins ride the head table).
    // #5753 — an Oblivion race that authors a tail (Argonian, Khajiit) gets it as a
    // fifth body piece, skinned from the same body-section ICON run (index 4) and
    // covered by armor's Tail slot like the other pieces.
    let mut body_mesh_paths: Vec<String> = humanoid_body_paths(game, gender, is_child)
        .iter()
        .map(|path| (*path).to_owned())
        .collect();
    body_mesh_paths.extend(crate::npc_spawn::oblivion_race_tail_path(game, race, gender));
    let (body_paths, body_textures): (Vec<String>, Vec<Option<String>>) =
        body_mesh_paths
            .into_iter()
            .map(|path| {
                let texture = crate::npc_spawn::humanoid_body_path_icon_index(game, &path)
                    .and_then(|icon_idx| race_body_texture(race, icon_idx, want_gender_tag));
                (path, texture)
            })
            .filter(|(path, texture)| {
                let body_piece_mask = humanoid_body_path_biped_mask(game, path);
                let covered = if path.ends_with("upperbody.nif") {
                    equip.main_body_covered(game)
                } else {
                    equip.covers_biped_mask(body_piece_mask)
                };
                let keep = !covered;
                if !keep {
                    appearance.parts.push(RestorePart::body_with_texture(path, texture.clone()));
                    log::info!(
                        "NPC {:08X} ({}): equipped armor covers body mask {body_piece_mask:#06X} — skipping {}",
                        npc.form_id,
                        npc.editor_id,
                        path,
                    );
                }
                keep
            })
            .unzip();

    // #3418 — the head is the `head_part::Role::Head` entry of the RACE
    // head section, picked for this actor's gender. It used to be
    // `body_models.first()`, an append-ordered list of *every* `MODL`
    // in the record: on FNV that is always the male head, because the
    // record opens `NAM0` → `MNAM` → `INDX 0` → `MODL`. All 22 vanilla
    // FNV races author a distinct female head in the `FNAM` half, so
    // every one of the 987 female NPCs got the male base mesh — and
    // then had its female-authored FGGS/FGGA morph deltas applied to
    // it. `body_models.first()` stays as the fallback for records with
    // no head-part table (Skyrim+, or a malformed head section).
    let head_path = race
        .and_then(|race| {
            head_part_path(race, game, head_part::Role::Head, want_gender_tag)
                .or_else(|| race.body_models.first().cloned())
        })
        .map(|path| normalize_mesh_path(&path).into_owned());
    let head_texture = race
        .and_then(|race| head_part_texture(race, game, head_part::Role::Head, want_gender_tag))
        .filter(|path| !path.is_empty());
    if head_path.is_none() {
        log::debug!(
            "NPC {:08X} ({}): race {:08X} has no head MODL — skipping head mesh",
            npc.form_id,
            npc.editor_id,
            resolved.r#traits.race_form_id,
        );
    }

    let recipe = npc.runtime_facegen.as_ref();
    let hair_path = recipe
        .and_then(|recipe| recipe.hair_form_id)
        .and_then(|form_id| index.hair.get(&form_id))
        .map(|hair| hair.model_path.clone())
        .filter(|path| !path.is_empty());
    let hair_texture = recipe
        .and_then(|recipe| recipe.hair_form_id)
        .and_then(|form_id| index.hair.get(&form_id))
        .map(|hair| hair.icon_path.clone())
        .filter(|path| !path.is_empty());
    let hair_tint = recipe
        .and_then(|recipe| recipe.hair_color_rgb)
        .map(|color| color.map(|channel| channel as f32 / 255.0));
    let brow_path = recipe
        .and_then(|recipe| recipe.eyebrow_form_id)
        .and_then(|form_id| index.head_parts.get(&form_id))
        .map(|part| part.model_path.clone())
        .filter(|path| !path.is_empty());
    let eye_texture_override = recipe
        .and_then(|recipe| recipe.eyes_form_id)
        .and_then(|form_id| index.eyes.get(&form_id))
        .map(|eyes| eyes.icon_path.clone())
        .filter(|path| !path.is_empty());
    // The eye indices are per-game: 6/7 on FO3 / FNV but 7/8 on
    // Oblivion, where hard-coding the Fallout pair selected the tongue
    // and the left eye — and then painted the eye texture over both
    // (#3420).
    let eye_paths = if recipe.is_some() {
        race.map(|race| {
            head_part_paths(
                race,
                game,
                &[head_part::Role::LeftEye, head_part::Role::RightEye],
                want_gender_tag,
            )
        })
        .unwrap_or_default()
    } else {
        Vec::new()
    };
    // #3420 — mouth, both teeth rows and the tongue are separate NIFs
    // in every Oblivion / FO3 / FNV race; the head mesh models the lips
    // but not the oral cavity, so without these the jaw opens onto a
    // hole. Ears are a mesh on Oblivion and an `ICON`-only slot on
    // FNV, and their gender split is by index rather than by section,
    // so they are resolved separately.
    let head_sub_paths = if recipe.is_some() {
        race.map(|race| {
            let ear_role = match gender {
                Gender::Male => head_part::Role::EarMale,
                Gender::Female => head_part::Role::EarFemale,
            };
            let mut roles = head_part::ORAL_ROLES.to_vec();
            roles.push(ear_role);
            head_part_paths(race, game, &roles, want_gender_tag)
        })
        .unwrap_or_default()
    } else {
        Vec::new()
    };

    let armor = SpawnArmor::collect(placement_root, equip.armor_to_spawn);

    RuntimeNpcState {
        appearance,
        placement_root,
        skel_root: None,
        skel_map: HashMap::new(),
        gender,
        is_child,
        // #5753 — a race that authors a tail binds to the beast rig.
        skeleton_path: crate::npc_spawn::humanoid_actor_skeleton_path(game, race, gender)
            .unwrap_or_default(),
        idle_kf_paths: Vec::new(),
        walk_kf_paths: Vec::new(),
        body_paths,
        body_textures,
        head_path,
        speech_morphs: game == GameKind::Fallout3NV,
        head_texture,
        hair_path,
        hair_texture,
        hair_tint,
        head_parts_use_head_bone_mount: head_parts_use_head_bone_mount(game),
        hair_uses_fallout_tint_mask: matches!(game, GameKind::Fallout3NV),
        brow_path,
        eye_paths,
        head_sub_paths,
        eye_texture_override,
        inventory: Some(equip.inventory),
        conditions: equip.conditions,
        equipment_slots: Some(equip.equipment_slots),
        equipped_weapon: equip.equipped_weapon,
        armor,
        equipped_armor_count: 0,
        blend_skin_seams: matches!(game, GameKind::Oblivion | GameKind::Fallout3NV),
        seam_context: None,
        combat_anim_draugr: is_draugr_race(race),
        player_body,
        phase: RuntimePhase::Skeleton,
    }
}

#[cfg(test)]
mod subtree_walk_tests {
    use super::subtree_has_skinned_mesh;
    use byroredux_core::ecs::{Children, SkinnedMesh, World};

    fn world() -> World {
        let mut world = World::new();
        world.register::<Children>();
        world.register::<SkinnedMesh>();
        world
    }

    /// #6103 - the answer is unchanged by taking the guard after the walk, and a
    /// cyclic `Children` edge terminates (the collector's visited set).
    #[test]
    fn finds_a_skinned_descendant_and_survives_a_cycle() {
        let mut world = world();
        let (root, mid, leaf) = (world.spawn(), world.spawn(), world.spawn());
        world.insert(root, Children(vec![mid]));
        world.insert(mid, Children(vec![leaf, root]));
        assert!(!subtree_has_skinned_mesh(&world, root), "no skinned mesh yet");
        world.insert(leaf, SkinnedMesh::new_with_global(None, Vec::new(), Vec::new(), byroredux_core::math::Mat4::IDENTITY));
        assert!(subtree_has_skinned_mesh(&world, root));
        assert!(!subtree_has_skinned_mesh(&world, world.next_entity_id()), "an entity outside the subtree");
    }

    /// #6103 - `Children` is acquired (inside `collect_subtree`) before the
    /// `SkinnedMesh` guard, the canonical order. A fixture without the storage
    /// records no edge at all (`query` returns `None`), so the order is pinned
    /// on the source: the collection must precede the query.
    #[test]
    fn the_walk_collects_before_it_takes_the_skinned_mesh_guard() {
        let source = byroredux_core::source_scan::strip_test_modules(include_str!("runtime.rs"));
        let body = source
            .split_once("fn subtree_has_skinned_mesh(")
            .and_then(|(_, rest)| rest.split_once("\n}\n"))
            .map(|(body, _)| body)
            .expect("subtree_has_skinned_mesh must exist");
        let collect = body.find("collect_subtree(").expect("the walk goes through collect_subtree");
        let guard = body.find("query::<byroredux_core::ecs::SkinnedMesh>").expect("the SkinnedMesh probe");
        assert!(collect < guard, "collect_subtree must run before the SkinnedMesh guard is taken (#6103)");
    }
}

#[cfg(test)]
mod body_skin_tests {
    use super::race_body_texture;
    use byroredux_plugin::esm::records::RaceRecord;

    #[test]
    fn race_body_skin_selects_gendered_and_shared_icons() {
        let race = RaceRecord {
            body_part_textures: vec![
                (0, "male.dds".to_string(), Some(0)),
                (0, "female.dds".to_string(), Some(1)),
                (1, "shared.dds".to_string(), None),
                (2, "other-male.dds".to_string(), Some(0)),
                (2, String::new(), Some(1)),
            ],
            ..RaceRecord::default()
        };

        assert_eq!(race_body_texture(Some(&race), 0, 0).as_deref(), Some("male.dds"));
        assert_eq!(
            race_body_texture(Some(&race), 0, 1).as_deref(),
            Some("female.dds")
        );
        assert_eq!(
            race_body_texture(Some(&race), 1, 0).as_deref(),
            Some("shared.dds")
        );
        assert_eq!(
            race_body_texture(Some(&race), 1, 1).as_deref(),
            Some("shared.dds")
        );
        assert_eq!(race_body_texture(Some(&race), 2, 1), None);
        assert_eq!(race_body_texture(None, 0, 0), None);
    }

    /// #6128 — a body piece registered for the take-all restore carries the race
    /// skin its spawn-time import had; before this, `RestorePart` held a path
    /// alone and the re-import fell back to the NIF's Imperial default.
    #[test]
    fn a_restored_oblivion_body_part_keeps_the_race_skin() {
        use super::restore_body_part;
        use byroredux_plugin::esm::reader::GameKind;
        let race = RaceRecord {
            body_part_textures: vec![
                (0, "dunmer-upper.dds".to_string(), Some(0)),
                (1, "dunmer-leg.dds".to_string(), None),
                (2, "dunmer-hand.dds".to_string(), None),
            ],
            ..RaceRecord::default()
        };
        let part = |path: &str| restore_body_part(GameKind::Oblivion, Some(&race), 0, path);
        assert_eq!(part("characters/_male/upperbody.nif").body_texture.as_deref(), Some("dunmer-upper.dds"));
        assert_eq!(part("characters/_male/lowerbody.nif").body_texture.as_deref(), Some("dunmer-leg.dds"));
        assert_eq!(part("characters/_male/hand.nif").body_texture.as_deref(), Some("dunmer-hand.dds"));
        assert_eq!(part("characters/_male/foot.nif").body_texture, None, "the race lists no foot skin");
        assert_eq!(part("armor/iron/cuirass.nif").body_texture, None, "not a loose body piece");
        // FO3 / FNV take the race's upper-body skin too (#6090); a piece the
        // race's three-slot run has no entry for keeps its NIF-authored skin.
        let fnv = restore_body_part(GameKind::Fallout3NV, Some(&race), 0, "characters/_male/upperbody.nif");
        assert_eq!(fnv.body_texture.as_deref(), Some("dunmer-upper.dds"));
        let fnv_head = restore_body_part(GameKind::Fallout3NV, Some(&race), 0, "characters/headhuman.nif");
        assert_eq!(fnv_head.body_texture, None);
    }
}

/// The `CREA` counterpart of [`prepare_runtime_state`]'s humanoid recipe
/// (#2567). Everything a creature needs is authored in one directory keyed
/// off its MODL — skeleton, `NIFZ` part meshes, and its idle clip — so this is a
/// path derivation plus the shared inventory build, and the same
/// [`RuntimePhase`] machine runs it from there.
///
/// Head / hair / brow / eye stay `None`: those are head-*part* records
/// reached through RACE, and a creature has no RACE. Its face, where it has
/// one, is simply another `NIFZ` entry (`Head.NIF` beside `Rat.NIF`).
pub(super) fn prepare_creature_state(
    world: &mut World,
    npc: &NpcRecord,
    game: GameKind,
    index: &EsmIndex,
    placement_root: EntityId,
    resolved: &byroredux_plugin::equip::ResolvedNpc<'_>,
) -> RuntimeNpcState {
    // #6075 — the model comes from the "Use Model/Animation" terminal: FNV's
    // spawner shells author no `MODL` and take the leveled pick's.
    let model = resolved.model;
    let (skeleton_path, dir) = creature_skeleton_and_dir(&model.model_path).unwrap_or_default();
    let body_paths = creature_body_paths(&dir, &model.body_part_models);
    if skeleton_path.is_empty() {
        log::debug!(
            "Creature {:08X} ({}): no MODL on its model terminal {:08X} — cannot locate a \
             skeleton, spawning nothing",
            npc.form_id,
            npc.editor_id,
            model.form_id,
        );
    } else if body_paths.is_empty() {
        // The skeleton NIF carries no geometry of its own, so a creature
        // with no NIFZ is invisible. Worth a line: it means either an
        // unparsed sub-record or genuinely mesh-less content.
        log::debug!(
            "Creature {:08X} ({}): skeleton '{}' has no NIFZ body parts — no visible mesh",
            npc.form_id,
            npc.editor_id,
            skeleton_path,
        );
    }
    let (idle_kf_paths, walk_kf_paths) = if dir.is_empty() {
        (Vec::new(), Vec::new())
    } else {
        (creature_idle_kf_paths(game, &dir), creature_walk_kf_paths(game, &dir))
    };

    let gender = Gender::from_acbs_flags(resolved.r#traits.acbs_flags);
    // #4092 (D5-01) — the "Use Traits" terminal off the spawn boundary's
    // one resolution, handed in by `prepare_runtime_state` (#4457); a
    // no-op for creatures in practice (`CREA` references no `RACE`) but
    // keeps this call site correct without an is_creature special case.
    let equip = build_npc_equip_state(resolved, index, game, gender);
    let armor = SpawnArmor::collect(placement_root, equip.armor_to_spawn);

    // #5495 — the actor-kind marker the M42 seat gates read. The first fix
    // added the gates and the component but no production stamper, so every
    // creature still ran the humanoid seating path.
    world.insert(placement_root, byroredux_core::ecs::components::CreatureActor);
    RuntimeNpcState {
        appearance: NpcLootAppearance::default(),
        placement_root,
        skel_root: None,
        skel_map: HashMap::new(),
        skeleton_path,
        idle_kf_paths,
        walk_kf_paths,
        gender,
        // Creatures have no child race split (the FO3/FNV RACE flag gate is
        // humanoid-only; `is_child` is computed against the resolved race).
        is_child: false,
        // Creatures take no body-section ICON override; compute before
        // the `body_paths` move below.
        body_textures: vec![None; body_paths.len()],
        body_paths,
        head_path: None,
        speech_morphs: false,
        head_texture: None,
        hair_path: None,
        hair_texture: None,
        hair_tint: None,
        head_parts_use_head_bone_mount: false,
        hair_uses_fallout_tint_mask: false,
        brow_path: None,
        eye_paths: Vec::new(),
        head_sub_paths: Vec::new(),
        eye_texture_override: None,
        inventory: Some(equip.inventory),
        conditions: equip.conditions,
        equipment_slots: Some(equip.equipment_slots),
        equipped_weapon: equip.equipped_weapon,
        armor,
        equipped_armor_count: 0,
        blend_skin_seams: false,
        seam_context: None,
        // CREA creatures don't use the humanoid Draugr clip family.
        combat_anim_draugr: false,
        // A creature cannot be the player's body (NPC_ 0x7 is never CREA).
        player_body: false,
        phase: RuntimePhase::Skeleton,
    }
}

#[allow(clippy::too_many_arguments)] // Resumable step: the actor's state, world, GPU context, providers and idle inputs are separate caller-owned borrows.
pub(super) fn advance_runtime_unit(
    state: &mut RuntimeNpcState,
    world: &mut World,
    ctx: &mut VulkanContext,
    npc: &NpcRecord,
    // #2567 — the skeleton path is `RuntimeNpcState::skeleton_path`, resolved
    // at prepare time so a creature carries its own.
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
    idle_pool: &[u32],
    index: &EsmIndex,
) -> UnitOutcome {
    match state.phase {
        RuntimePhase::Skeleton => advance_skeleton(state, world, ctx, npc, tex_provider, mat_provider),
        RuntimePhase::Body(index) => advance_body(state, world, ctx, npc, tex_provider, mat_provider, index),
        RuntimePhase::Head => advance_head(state, world, ctx, npc, tex_provider, mat_provider),
        RuntimePhase::Hair => advance_hair(state, world, ctx, npc, tex_provider, mat_provider),
        RuntimePhase::Brow => advance_brow(state, world, ctx, npc, tex_provider, mat_provider),
        RuntimePhase::Eye(index) => advance_eye(state, world, ctx, npc, tex_provider, mat_provider, index),
        RuntimePhase::HeadSubPart(index) => advance_head_sub_part(state, world, ctx, npc, tex_provider, mat_provider, index),
        RuntimePhase::Armor(index) => advance_armor(state, world, ctx, npc, tex_provider, mat_provider, index),
        RuntimePhase::Finalize => advance_finalize(state, world, npc, tex_provider, idle_pool, index),
    }
}

/// The `RuntimePhase::Skeleton` step of [`advance_runtime_unit`] (#6950).
fn advance_skeleton(
    state: &mut RuntimeNpcState,
    world: &mut World,
    ctx: &mut VulkanContext,
    npc: &NpcRecord,
    tex_provider: &TextureProvider,
    mut mat_provider: Option<&mut MaterialProvider>,
) -> UnitOutcome {
        // #2567 — was `humanoid_skeleton_path(game)`; now whatever the
        // prepare step resolved, so a creature loads its own per-species
        // skeleton instead of the humanoid rig.
        if state.skeleton_path.is_empty() {
            // #6075 — nothing to build a body on. The placement root
            // carries `ActorValues` / `FactionRanks` / an attack, so left
            // behind it was a body-less phantom for AI and combat scans;
            // finalize (AI, disposition, tagging) never runs for it.
            // A reused root is the reference itself (it has its identity
            // before the job; a fresh one gets it after): it stays, withheld.
            if world.has::<byroredux_core::ecs::components::FormIdComponent>(state.placement_root) {
                world.insert(state.placement_root, crate::components::PlacementContentWithheld);
            } else {
                world.despawn(state.placement_root);
            }
            return UnitOutcome::Complete(None);
        }
        let skel_path = state.skeleton_path.clone();
        let skel_path = skel_path.as_str();
        let SkeletonUnit::Loaded { root: skel_root, skel_map } = spawn_skeleton_unit(
            world,
            ctx,
            tex_provider,
            mat_provider.as_deref_mut(),
            npc,
            skel_path,
            state.placement_root,
            state.player_body,
        ) else {
            return UnitOutcome::Complete(Some(state.placement_root));
        };
        state.skel_root = skel_root;
        state.skel_map = skel_map;
        if state.blend_skin_seams && state.skel_root.is_some() {
            let context = build_seam_context(state, world, tex_provider, mat_provider);
            // #6320 — a covered hand the corpse restore re-imports later
            // blends on these binds, against the skin worn by then.
            let restores_a_hand = state
                .appearance
                .parts
                .iter()
                .any(|part| super::seam_blend::is_hand_part(&part.path));
            if restores_a_hand {
                let worn_body = state
                    .body_paths
                    .iter()
                    .cloned()
                    .zip(state.body_textures.iter().cloned())
                    .collect();
                state.appearance.seams = Some(super::super::loot_appearance::RestoreSeams::new(&context, worn_body));
            }
            state.seam_context = Some(std::sync::Arc::new(context));
        }
        state.phase = RuntimePhase::Body(0);
        UnitOutcome::Continue
}

/// The `RuntimePhase::Body(index)` step of [`advance_runtime_unit`] (#6950).
fn advance_body(
    state: &mut RuntimeNpcState,
    world: &mut World,
    ctx: &mut VulkanContext,
    npc: &NpcRecord,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
    index: usize,
) -> UnitOutcome {
        let Some(body_path) = state.body_paths.get(index) else {
            state.phase = RuntimePhase::Head;
            return UnitOutcome::Continue;
        };
        // #5487 — the race's body-section ICON replaces the
        // NIF's own (Imperial-default) base texture. Hands
        // additionally carry the wrist cut; they are the only
        // body part blended on a private copy of the cached
        // import. The torso and legs stay shared and untouched
        // apart from the texture swap, which happens at spawn
        // time, not in the shared cache.
        let body_texture = state.body_textures.get(index).cloned().flatten();
        let body_texture_id = body_texture.as_ref().map(|texture| {
            let mut pool = world.resource_mut::<StringPool>();
            pool.intern(texture)
        });
        let hand_seams = state
            .seam_context
            .clone()
            .filter(|_| super::seam_blend::is_hand_part(body_path));
        let mut tone_sampler = super::seam_blend::ToneSampler::new(world, tex_provider);
        let mut blend_hand = |scene: &mut byroredux_nif::import::ImportedScene| {
            if let Some(texture) = body_texture_id {
                super::super::loot_appearance::set_body_base_color(scene, texture);
            }
            let Some(context) = hand_seams.as_deref() else {
                return;
            };
            let stats = super::seam_blend::blend_hand_scene_seams(
                scene,
                body_path,
                body_texture.as_deref(),
                context,
                &mut |texture, uv| tone_sampler.sample(texture, uv),
            );
            log::debug!(
                "NPC {:08X}: '{}' seam blend matched {} edge vertices, toned {}",
                npc.form_id,
                body_path,
                stats.matched_vertices,
                stats.toned_vertices,
            );
        };
        let pre_spawn: Option<
            &mut dyn FnMut(&mut byroredux_nif::import::ImportedScene),
        > = if body_texture.is_some()
            || (state.seam_context.is_some() && super::seam_blend::is_hand_part(body_path))
        {
            Some(&mut blend_hand)
        } else {
            None
        };
        // #6124 — torso, legs and feet are shared across NPCs:
        // the bytes are read only on an import-cache miss.
        match load_nif_extracting_with_skeleton(
            world,
            ctx,
            body_path,
            tex_provider,
            mat_provider,
            Some(&state.skel_map),
            None,
            pre_spawn,
        ) {
            Some((_, body_root, _)) => {
                if let Some(root) = body_root {
                    parent_part(world, state.placement_root, root);
                }
            }
            None => log::debug!(
                "NPC {:08X} ({}): body '{}' not in archives — skipping body mesh",
                npc.form_id,
                npc.editor_id,
                body_path,
            ),
        }
        let next = index + 1;
        state.phase = if next < state.body_paths.len() {
            RuntimePhase::Body(next)
        } else {
            RuntimePhase::Head
        };
        UnitOutcome::Continue
}

/// The `RuntimePhase::Head` step of [`advance_runtime_unit`] (#6950).
fn advance_head(
    state: &mut RuntimeNpcState,
    world: &mut World,
    ctx: &mut VulkanContext,
    npc: &NpcRecord,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
) -> UnitOutcome {
        if let Some(head_path) = state.head_path.as_deref() {
            spawn_runtime_head(
                state,
                world,
                ctx,
                npc,
                head_path,
                tex_provider,
                mat_provider,
            );
        }
        state.phase = RuntimePhase::Hair;
        UnitOutcome::Continue
}

/// The `RuntimePhase::Hair` step of [`advance_runtime_unit`] (#6950).
fn advance_hair(
    state: &mut RuntimeNpcState,
    world: &mut World,
    ctx: &mut VulkanContext,
    npc: &NpcRecord,
    tex_provider: &TextureProvider,
    mut mat_provider: Option<&mut MaterialProvider>,
) -> UnitOutcome {
        if state.skel_root.is_some()
            && let Some(path) = state.hair_path.as_deref() {
                let tint = state.hair_tint;
                let fallout_mask = state.hair_uses_fallout_tint_mask;
                // #7780 — a hair mesh whose own texture is in no archive takes
                // the record's `ICON`. The scene read here is the one the spawn
                // below reuses from the import cache.
                let record_texture = state
                    .hair_texture
                    .as_deref()
                    .filter(|icon| tex_provider.has_texture(icon));
                let unresolved: Vec<usize> = record_texture
                    .and_then(|_| {
                        crate::scene::peek_or_parse_scene(
                            world,
                            path,
                            tex_provider,
                            mat_provider.as_deref_mut(),
                        )
                    })
                    .map(|scene| {
                        let pool = world.resource::<StringPool>();
                        super::super::loot_appearance::unresolved_base_color_meshes(
                            &scene,
                            &pool,
                            |texture| tex_provider.has_texture(texture),
                        )
                    })
                    .unwrap_or_default();
                let record_texture = record_texture
                    .filter(|_| !unresolved.is_empty())
                    .map(|icon| world.resource_mut::<StringPool>().intern(icon));
                let mut apply_hair_tint = |scene: &mut byroredux_nif::import::ImportedScene| {
                    if let Some(texture) = record_texture {
                        for &index in &unresolved {
                            if let Some(mesh) = scene.meshes.get_mut(index) {
                                super::super::loot_appearance::override_base_color(mesh, texture);
                            }
                        }
                    }
                    if fallout_mask {
                        bake_fallout_hair_tint(&mut scene.meshes, tint);
                    } else if let Some(tint) = tint {
                        for mesh in &mut scene.meshes {
                            for (channel, tint_channel) in
                                mesh.material.diffuse_color.iter_mut().zip(tint)
                            {
                                *channel *= tint_channel;
                            }
                        }
                    }
                };
                spawn_shared_skeleton_part(
                    state,
                    world,
                    ctx,
                    npc,
                    path,
                    "hair",
                    tex_provider,
                    mat_provider,
                    (fallout_mask || tint.is_some() || record_texture.is_some())
                        .then_some(&mut apply_hair_tint),
                );
            }
        state.phase = RuntimePhase::Brow;
        UnitOutcome::Continue
}

/// The `RuntimePhase::Brow` step of [`advance_runtime_unit`] (#6950).
fn advance_brow(
    state: &mut RuntimeNpcState,
    world: &mut World,
    ctx: &mut VulkanContext,
    npc: &NpcRecord,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
) -> UnitOutcome {
        if state.skel_root.is_some()
            && let Some(path) = state.brow_path.as_deref() {
                spawn_shared_skeleton_part(
                    state,
                    world,
                    ctx,
                    npc,
                    path,
                    "eyebrow HDPT",
                    tex_provider,
                    mat_provider,
                    None,
                );
            }
        state.phase = RuntimePhase::Eye(0);
        UnitOutcome::Continue
}

/// The `RuntimePhase::Eye(index)` step of [`advance_runtime_unit`] (#6950).
fn advance_eye(
    state: &mut RuntimeNpcState,
    world: &mut World,
    ctx: &mut VulkanContext,
    npc: &NpcRecord,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
    index: usize,
) -> UnitOutcome {
        let Some(path) = state.eye_paths.get(index).cloned() else {
            state.phase = RuntimePhase::HeadSubPart(0);
            return UnitOutcome::Continue;
        };
        if state.skel_root.is_some() {
            let interned_override = state.eye_texture_override.as_ref().map(|texture| {
                let mut pool = world.resource_mut::<StringPool>();
                pool.intern(texture)
            });
            let mut hook = |scene: &mut byroredux_nif::import::ImportedScene| {
                let Some(texture) = interned_override else {
                    return;
                };
                for mesh in &mut scene.meshes {
                    super::super::loot_appearance::override_base_color(mesh, texture);
                }
            };
            let pre_spawn: Option<&mut dyn FnMut(&mut byroredux_nif::import::ImportedScene)> =
                if interned_override.is_some() {
                    Some(&mut hook)
                } else {
                    None
                };
            spawn_shared_skeleton_part(
                state,
                world,
                ctx,
                npc,
                &path,
                "eye mesh",
                tex_provider,
                mat_provider,
                pre_spawn,
            );
        }
        let next = index + 1;
        state.phase = if next < state.eye_paths.len() {
            RuntimePhase::Eye(next)
        } else {
            RuntimePhase::HeadSubPart(0)
        };
        UnitOutcome::Continue
}

/// The `RuntimePhase::HeadSubPart(index)` step of [`advance_runtime_unit`] (#6950).
fn advance_head_sub_part(
    state: &mut RuntimeNpcState,
    world: &mut World,
    ctx: &mut VulkanContext,
    npc: &NpcRecord,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
    index: usize,
) -> UnitOutcome {
        let Some(path) = state.head_sub_paths.get(index).cloned() else {
            state.phase = RuntimePhase::Armor(0);
            return UnitOutcome::Continue;
        };
        if state.skel_root.is_some() {
            spawn_shared_skeleton_part(
                state,
                world,
                ctx,
                npc,
                &path,
                "head sub-part",
                tex_provider,
                mat_provider,
                None,
            );
        }
        let next = index + 1;
        state.phase = if next < state.head_sub_paths.len() {
            RuntimePhase::HeadSubPart(next)
        } else {
            RuntimePhase::Armor(0)
        };
        UnitOutcome::Continue
}

/// The `RuntimePhase::Armor(index)` step of [`advance_runtime_unit`] (#6950).
fn advance_armor(
    state: &mut RuntimeNpcState,
    world: &mut World,
    ctx: &mut VulkanContext,
    npc: &NpcRecord,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
    index: usize,
) -> UnitOutcome {
        let Some(armor) = state.armor.get(index) else {
            state.phase = RuntimePhase::Finalize;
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
            RuntimePhase::Armor(next)
        } else {
            RuntimePhase::Finalize
        };
        UnitOutcome::Continue
}

/// The `RuntimePhase::Finalize` step of [`advance_runtime_unit`] (#6950).
fn advance_finalize(
    state: &mut RuntimeNpcState,
    world: &mut World,
    npc: &NpcRecord,
    tex_provider: &TextureProvider,
    idle_pool: &[u32],
    index: &EsmIndex,
) -> UnitOutcome {
        if state.equipped_armor_count > 0 {
            log::info!(
                "NPC {:08X} ({}): equipped {} armor mesh(es) from {} inventory entries",
                npc.form_id,
                npc.editor_id,
                state.equipped_armor_count,
                state.inventory.as_ref().map_or(0, Inventory::len),
            );
        }
        // Player bodies keep the player entity's own inventory state
        // (see `prepare_prebaked_state`'s mirrored note): only the mesh
        // assembly and `NpcEquipmentPart` ownership stamps are wanted.
        if !state.player_body {
            let inventory = crate::inventory::materialize_fallout_conditions(
                world,
                state.inventory.take().unwrap_or_default(),
                std::mem::take(&mut state.conditions),
            );
            crate::inventory::insert_built_inventory(world, state.placement_root, inventory);
            let equipment_slots = state.equipment_slots.take().unwrap_or_default();
            world.insert(state.placement_root, equipment_slots);
            if let Some(weapon) = state.equipped_weapon.take() {
                world.insert(state.placement_root, weapon);
            }
        }
        if let Some(skeleton) = state.skel_root {
            // The shared per-actor attach (AnimationTarget, bone map,
            // Draugr marker) — #5794; see `attach_skeleton_runtime`.
            // The Draugr marker is inserted only with a skeleton —
            // without one there is nothing for a take to animate
            // (`docs/engine/p2-combat-anim-sound-fixture.md`).
            super::attach_skeleton_runtime(
                world,
                state.placement_root,
                skeleton,
                &state.skel_map,
                state.combat_anim_draugr && !state.player_body,
            );
            // #2567 — a creature animates off its own `idle.kf`, beside
            // its skeleton. The shared per-cell pool holds the humanoid
            // clip, whose bone names a creature rig doesn't have, so
            // falling back to it would play nothing. Load-on-finalize
            // (rather than at prepare) because this is where the
            // `TextureProvider` is in hand.
            let idle_handle = if state.player_body {
                // The job attaches no idle pool for the player body —
                // `player_body::attach_player_locomotion_animation`
                // resolves the idle itself (and first-person keeps the
                // body's meshes hidden either way).
                None
            } else if !state.idle_kf_paths.is_empty() {
                let handle = state
                    .idle_kf_paths
                    .iter()
                    .find_map(|path| load_kf_clip_by_path(world, tex_provider, path));
                if handle.is_none() {
                    log::debug!(
                        "Creature {:08X} ({}): no idle clip at {:?} — spawning unanimated",
                        npc.form_id,
                        npc.editor_id,
                        state.idle_kf_paths,
                    );
                }
                handle
            } else {
                pick_idle_handle(idle_pool, npc.form_id)
            };
            if let Some(handle) = idle_handle {
                let player = crate::npc_spawn::desynced_idle_player(world, handle, npc.form_id, skeleton);
                world.insert(state.placement_root, player);
                world.insert(
                    state.placement_root,
                    crate::npc_spawn::SpawnIdle { clip: handle, desync_key: npc.form_id },
                );
            }
        }
        // M42.10/M42.11 — resolve the walk clip: creatures use their
        // own directory clip, KF-game humanoids the per-body-class clip
        // (`load_references` already registered every variant — a path
        // lookup, no I/O), and Skyrim+ the decoded HKX walk staged into
        // `SkyrimWalkClip` by `populate_skyrim_walk_clip`. Playback is
        // left to `npc_walk_animation_system`, which swaps it in only
        // while the actor is actually moving. The clip's authored
        // stride (accum-root travel per loop) becomes the actor's
        // `WalkSpeed`, so the step length matches the animation.
        let walk_handle = if state.player_body {
            // No `WalkAnimation`/`WalkSpeed` from the job: the capsule
            // controller drives movement, and the walk system watches
            // the entity it is attached to — which must be the capsule,
            // not this body root. `player_body::` attaches both beside
            // the assembled root after the job completes.
            None
        } else if !state.walk_kf_paths.is_empty() {
            state
                .walk_kf_paths
                .iter()
                .find_map(|path| load_kf_clip_by_path(world, tex_provider, path))
        } else if index.game.has_kf_animations() {
            crate::npc_spawn::humanoid_walk_kf_path(index.game, state.gender, state.is_child)
                .and_then(|path| world.resource::<AnimationClipRegistry>().get_by_path(path))
        } else {
            world
                .try_resource::<crate::components::SkyrimWalkClip>()
                .and_then(|r| r.0)
        };
        if let Some(handle) = walk_handle {
            super::attach_walk_animation(world, state.placement_root, handle);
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

pub(super) fn spawn_runtime_head(
    state: &RuntimeNpcState,
    world: &mut World,
    ctx: &mut VulkanContext,
    npc: &NpcRecord,
    head_path: &str,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
) {
    let mut speech = state.speech_morphs
        .then(|| facegen_sidecar_path(head_path, "tri"))
        .flatten()
        .and_then(|path| tex_provider.extract_mesh(&path).map(|bytes| (path, bytes)))
        .and_then(|(path, bytes)| crate::systems::dialogue_face::read_speech_tri(&path, &bytes));
    let mut speech_bound = false;
    let recipe = npc.runtime_facegen.as_ref();
    let egm_bytes = recipe
        .and_then(|_| facegen_sidecar_path(head_path, "egm"))
        .and_then(|path| tex_provider.extract_mesh(&path));
    let mut egm_file =
        egm_bytes
            .as_ref()
            .and_then(|bytes| match byroredux_facegen::EgmFile::parse(bytes) {
                Ok(egm) => Some(egm),
                Err(error) => {
                    // #7130 — the sidecar was found, so the data is defective, not
                    // absent: the head spawns unmorphed. Warn, once per head mesh.
                    if crate::asset_provider::report_once("egm-parse", head_path) {
                        log::warn!(
                            "NPC {:08X}: head '{}' has an EGM that does not parse ({}); \
                             heads using it spawn without FaceGen morphs",
                            npc.form_id,
                            head_path,
                            error,
                        );
                    }
                    None
                }
            });
    // The EGM deltas are in Gamebyro's Z-up frame, but the importer converts
    // every NiTriShape vertex to Y-up (`zup_point_to_yup`) before this hook
    // sees it. Adding them raw applied forward/back deltas as up/down — most
    // visibly across the nose, the most heavily morphed region.
    if let Some(egm) = egm_file.as_mut() {
        yup_egm_morphs(&mut egm.fggs_morphs);
        yup_egm_morphs(&mut egm.fgga_morphs);
    }
    let mut hook_state = match (recipe, egm_file.as_ref()) {
        (Some(recipe), Some(egm)) => Some((egm, recipe.fggs, recipe.fgga, npc.form_id)),
        _ => None,
    };
    // The race / gender head texture replaces the head NIF's own base
    // texture, which is the male default: FO3 / FNV female heads otherwise
    // rendered with male skin against a female body, the worst of the neck
    // seams.
    let head_texture = state.head_texture.as_ref().map(|texture| {
        let mut pool = world.resource_mut::<StringPool>();
        pool.intern(texture)
    });
    // Seam blending runs after the morph, on the head as it will render.
    let seam_context = state.seam_context.clone();
    let own_head_texture = state.head_texture.clone();
    let mut tone_sampler = super::seam_blend::ToneSampler::new(world, tex_provider);
    let has_hook = speech.is_some() || hook_state.is_some() || head_texture.is_some() || seam_context.is_some();
    let mut hook = |scene: &mut byroredux_nif::import::ImportedScene| {
        if let Some(texture) = head_texture {
            for mesh in &mut scene.meshes {
                super::super::loot_appearance::override_base_color(mesh, texture);
            }
        }
        apply_head_morphs(scene, hook_state.take());
        for mesh in &mut scene.meshes {
            if crate::systems::dialogue_face::install_targets(mesh, &mut speech) {
                speech_bound = true;
                break;
            }
        }
        if let Some(context) = seam_context.as_deref() {
            for mesh in &mut scene.meshes {
                let stats = super::seam_blend::blend_part_seams(
                    mesh,
                    head_path,
                    own_head_texture.as_deref(),
                    context,
                    &mut |texture, uv| tone_sampler.sample(texture, uv),
                );
                log::debug!(
                    "NPC {:08X}: head seam blend matched {} edge vertices, toned {}",
                    npc.form_id,
                    stats.matched_vertices,
                    stats.toned_vertices,
                );
            }
        }
    };
    let pre_spawn: Option<&mut dyn FnMut(&mut byroredux_nif::import::ImportedScene)> =
        if has_hook { Some(&mut hook) } else { None };
    // #6124 — the race head NIF is shared (the morphs and seams are hooks on a
    // private copy of the cached scene), so its bytes are read only on a miss.
    let Some((_, root, _)) = load_nif_extracting_with_skeleton(
        world,
        ctx,
        head_path,
        tex_provider,
        mat_provider,
        Some(&state.skel_map),
        None,
        pre_spawn,
    ) else {
        log::debug!(
            "NPC {:08X} ({}): head '{}' not in archives — skipping head mesh",
            npc.form_id,
            npc.editor_id,
            head_path,
        );
        return;
    };
    if let Some(root) = root {
        parent_part(world, state.placement_root, root);
        // The race head carries the face the FaceGen morphs shape.
        world.insert(root, crate::npc_spawn::HeadPartRoot { is_face: true });
        if speech_bound {
            for mesh in byroredux_core::ecs::hierarchy::collect_subtree(world, root) {
                if ctx.skin.morph_slots.get(&mesh).is_some_and(|slot| {
                    slot.target_count() as usize == byroredux_facegen::lip::PHONEMES.len()
                }) {
                    crate::systems::dialogue_face::bind(world, mesh, state.placement_root);
                }
            }
        }
    }
}

/// Apply the NPC's FaceGen FGGS / FGGA morphs to every head mesh.
pub(super) fn apply_head_morphs(
    scene: &mut byroredux_nif::import::ImportedScene,
    morphs: Option<(
        &byroredux_facegen::EgmFile,
        [f32; 50],
        [f32; 30],
        u32,
    )>,
) {
    let Some((egm, fggs, fgga, form_id)) = morphs else {
        return;
    };
    let mut deformed_meshes = 0;
    for mesh in &mut scene.meshes {
        if mesh.positions.is_empty() {
            continue;
        }
        let after_sym = byroredux_facegen::apply_morphs(&mesh.positions, &egm.fggs_morphs, &fggs);
        mesh.positions = byroredux_facegen::apply_morphs(&after_sym, &egm.fgga_morphs, &fgga);
        deformed_meshes += 1;
    }
    log::debug!(
            "M41.0 Phase 3b/3c: NPC {:08X} applied FGGS+FGGA morphs to {} head mesh(es) \
             (EGM {} verts × {} sym + {} asym; best-effort prefix until Phase 3b.x parses .tri remap)",
            form_id,
            deformed_meshes,
            egm.num_vertices,
            egm.fggs_morphs.len(),
            egm.fgga_morphs.len(),
        );
}


/// Resolve the shared humanoid head node used by the classic runtime-hair
/// assets. `Bip01 Head` is the vanilla FO3/FNV spelling; the alternate name
/// keeps the mount compatible with later Creation skeleton conventions.
pub(super) fn shared_head_mount(
    skeleton: &std::collections::HashMap<std::sync::Arc<str>, EntityId>,
) -> Option<EntityId> {
    ["Bip01 Head", "NPC Head [Head]"]
        .into_iter()
        .find_map(|name| crate::name_lookup::get_case_insensitive(skeleton, name).copied())
}

#[allow(clippy::too_many_arguments)] // One skeleton-sharing part: the actor's state, world, GPU context, record, path, label, providers and pre-spawn hook are independent inputs.
pub(super) fn spawn_shared_skeleton_part(
    state: &RuntimeNpcState,
    world: &mut World,
    ctx: &mut VulkanContext,
    npc: &NpcRecord,
    path: &str,
    label: &str,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
    pre_spawn: Option<&mut dyn FnMut(&mut byroredux_nif::import::ImportedScene)>,
) {
    // #6124 — hair, eyes, brows, teeth are shared across NPCs: the bytes are
    // read only on an import-cache miss.
    let Some((_, root, _)) = load_nif_extracting_with_skeleton(
        world,
        ctx,
        path,
        tex_provider,
        mat_provider,
        Some(&state.skel_map),
        None,
        pre_spawn,
    ) else {
        log::debug!(
            "NPC {:08X} ({}): {} '{}' not in archives — skipping",
            npc.form_id,
            npc.editor_id,
            label,
            path,
        );
        return;
    };
    if let Some(root) = root {
        // Oblivion / Fallout 3 / New Vegas head parts — hair, brows, eyes,
        // mouth, teeth, tongue — are unskinned meshes whose vertices sit around
        // the head pivot in the *actor's* axes (measured, FNV:
        // `hairmessy02.nif` X/Z ±8, Y 0..16; `eyelefthuman.nif` 6-8 above the
        // pivot, in front. Oblivion with Shivering Isles and Knights: 94 of 95
        // head-part NIFs are unskinned within Y -30..40 of the origin, the
        // other `imperial\female\hair01.nif`, while the head bone is at 112).
        // They mount beneath the shared head bone, which supplies the head
        // position and follows head animation. Skinned parts (body, head) stay
        // on the placement root: their palettes already resolve against the
        // shared skeleton.
        let head = (state.head_parts_use_head_bone_mount
            && HEAD_MOUNTED_PART_LABELS.contains(&label)
            && !subtree_has_skinned_mesh(world, root))
        .then(|| shared_head_mount(&state.skel_map))
        .flatten();
        match head {
            Some(head) => {
                // `Bip01 Head`'s bind basis is rotated 90° (its local X points
                // up). Eye / mouth / teeth roots author the inverse of that
                // basis themselves; male hair and brow roots are identity;
                // female / child / ghoul hair authors a 180° root and the
                // same 180° on every shape (net identity, #5157). The vertices
                // are in the actor's axes in all of them, so the root is set
                // to the inverse head bind rotation (plus the inverse of any
                // shape rotation that cancels against the authored root),
                // which keeps every part in the actor's axes at bind pose
                // while still inheriting head animation.
                if let Some(bind) = bind_transform_relative_to(world, head, state.placement_root) {
                    align_part_root_to_actor_axes(world, root, bind);
                }
                parent_part(world, head, root);
            }
            None => parent_part(world, state.placement_root, root),
        }
    }
}

/// Resolve everything the head / hand seam passes need while the world is
/// still reachable: the skeleton's bind transforms (relative to the
/// placement root, read before any animation attaches) and the skin meshes
/// of every body and armour NIF this actor will wear, with their resolved
/// diffuse textures. Neighbour scenes come from the shared import cache, or
/// a fully material-resolved cache fill, so spawn order —
/// the outfit loads after the head — does not matter.
pub(super) fn build_seam_context(
    state: &RuntimeNpcState,
    world: &mut World,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
) -> super::seam_blend::SeamContext {
    let mut context = super::seam_blend::SeamContext::default();
    for (name, &bone) in &state.skel_map {
        if let Some(bind) = bind_transform_relative_to(world, bone, state.placement_root) {
            context.bone_binds.insert(
                name.to_ascii_lowercase(),
                byroredux_core::math::Mat4::from_scale_rotation_translation(
                    Vec3::splat(bind.scale),
                    bind.rotation,
                    bind.translation,
                ),
            );
        }
    }
    // #5487 — body meshes enter with the race's body-section ICON as
    // their spawn-time base texture, so the neighbour lookup must see
    // that skin, not the NIF's own Imperial default (the head seam's
    // tone ratio is computed against these textures).
    let owned = state
        .body_paths
        .iter()
        .zip(state.body_textures.iter())
        .map(|(path, texture)| (path.to_owned(), texture.clone()));
    let sources = owned
        .chain(state.armor.iter().map(|armor| {
            (armor.model_path.to_owned(), None::<String>)
        }));
    context.add_skin_neighbors(world, tex_provider, mat_provider, sources);
    log::debug!(
        "seam context: {} of {} skeleton bones bound, {} skin neighbour mesh(es): {:?}",
        context.bone_binds.len(),
        state.skel_map.len(),
        context.neighbors.len(),
        context
            .neighbors
            .iter()
            .map(|n| (
                n.source.rsplit('\\').next().unwrap_or(""),
                n.positions.len()
            ))
            .collect::<Vec<_>>(),
    );
    context
}

/// `spawn_shared_skeleton_part` labels for the unskinned runtime-FaceGen head parts
/// that mount beneath the shared head bone.
const HEAD_MOUNTED_PART_LABELS: [&str; 4] = ["hair", "eyebrow HDPT", "eye mesh", "head sub-part"];

/// Whether any entity in `root`'s subtree carries a skinned mesh.
pub(super) fn subtree_has_skinned_mesh(world: &World, root: EntityId) -> bool {
    // #5713 — the shared cycle-safe collector, then one SkinnedMesh
    // probe per entity (the subtree is an NPC part hierarchy, small).
    //
    // #6103 — collect FIRST, then take the `SkinnedMesh` guard: the collector
    // acquires `Children`, and the canonical order (`ecs.md` "Canonical
    // acquisition order", and `systems/bounds.rs`) is Children -> SkinnedMesh.
    // Holding `SkinnedMesh` across the walk recorded the reverse edge.
    let subtree = byroredux_core::ecs::collect_subtree(world, root);
    let Some(skinned) = world.query::<byroredux_core::ecs::SkinnedMesh>() else {
        return false;
    };
    subtree.into_iter().any(|entity| skinned.get(entity).is_some())
}

/// `entity`'s bind-pose transform expressed in `ancestor`'s space, composed
/// from the local `Transform`s along the `Parent` chain. `None` if `ancestor`
/// is not reached or a link has no `Transform`. Read during spawn, before the
/// actor's animation player attaches, so the locals are still the skeleton
/// NIF's rest pose.
pub(super) fn bind_transform_relative_to(
    world: &World,
    entity: EntityId,
    ancestor: EntityId,
) -> Option<Transform> {
    let transforms = world.query::<Transform>()?;
    let parents = world.query::<Parent>()?;
    let mut guard =
        byroredux_core::ecs::HierarchyTraversalGuard::new(world.next_entity_id() as usize, 0);
    let mut relative = *transforms.get(entity)?;
    let mut cursor = parents.get(entity)?.0;
    while cursor != ancestor {
        if !guard.step() {
            return None;
        }
        let parent = transforms.get(cursor)?;
        relative = Transform::new(
            parent.translation + parent.rotation * (relative.translation * parent.scale),
            parent.rotation * relative.rotation,
            parent.scale * relative.scale,
        );
        cursor = parents.get(cursor)?.0;
    }
    Some(relative)
}

/// Rotation (relative to `part_root`) that every renderable shape in its
/// subtree authors, or `None` when there is no shape below the root or the
/// shapes disagree.
fn common_shape_rotation(world: &World, part_root: EntityId) -> Option<Quat> {
    // #5535 — gather the subtree's shapes first and drop the hierarchy
    // guards before composing bind transforms. `bind_transform_relative_to`
    // takes `Transform` → `Parent`; composing inside the walk held
    // `MeshHandle` + `Children` across it, recording `MeshHandle` →
    // `Children` (the reverse of `tag_descendants_as_actor`'s `Children` →
    // `MeshHandle`) and `Children` → `Parent` (the reverse of the
    // ragdoll / bounds / cinematic `Parent` → `Children` walks): two
    // lock-order cycles under `BYRO_LOCK_ORDER_CHECK=1`. The walk order and
    // the first-disagreement early-out are unchanged.
    // #5713 — the shared cycle-safe collector (its Children guard is
    // dropped on return, before `bind_transform_relative_to` composes
    // Transform → Parent below). The walk order and the
    // first-disagreement early-out in the composition loop are unchanged.
    // #5954 — collect the subtree *before* taking the `MeshHandle` read
    // guard: `collect_subtree` acquires `Children` internally, so calling it
    // with `meshes` alive recorded `MeshHandle` → `Children`, the edge #5535
    // removed.
    let subtree = byroredux_core::ecs::collect_subtree(world, part_root);
    let shapes = {
        let meshes = world.query::<byroredux_core::ecs::MeshHandle>()?;
        subtree
            .into_iter()
            .filter(|entity| meshes.get(*entity).is_some())
            .collect::<Vec<_>>()
    };
    let mut common: Option<Quat> = None;
    for entity in shapes {
        let rotation = bind_transform_relative_to(world, entity, part_root)?.rotation;
        match common {
            Some(first) if first.angle_between(rotation) > SHAPE_ROTATION_EPSILON => {
                return None;
            }
            Some(_) => {}
            None => common = Some(rotation),
        }
    }
    common
}

/// Angular tolerance (radians, ≈0.06°) for treating two authored rotations
/// as equal when deciding whether a part's shape rotation cancels its root's.
const SHAPE_ROTATION_EPSILON: f32 = 1.0e-3;

/// Set `part_root`'s rotation to the inverse of `bind`'s and divide out its
/// scale, so a part authored in the placement root's axes and parented under
/// a bone whose bind transform is `bind` keeps those axes at bind pose. The
/// authored root rotation is replaced, not composed: on FO3 / FNV head parts
/// it is either identity (male hair, brows) or already this same inverse
/// (eyes, mouth, teeth), so composing would double-cancel the latter. The
/// authored translation is kept as an offset in the placement root's axes.
///
/// One more authoring shape needs the shapes' own rotation: 36 of the 67
/// FNV hair NIFs (female, child, ghoul) author a 180° root and the same 180°
/// on every shape, so root × shape is identity and the vertices are in the
/// actor's axes. Replacing the root alone would leave the shapes' 180° in
/// place and swap up with forward (#5157). When the shapes share one rotation
/// that cancels the authored root's, it is divided out too. A shape rotation
/// that does NOT cancel the root (an intentional tilt) is left untouched.
pub(super) fn align_part_root_to_actor_axes(world: &mut World, part_root: EntityId, bind: Transform) {
    let inverse_rotation = bind.rotation.inverse();
    let inverse_scale = if bind.scale.abs() > f32::EPSILON {
        1.0 / bind.scale
    } else {
        1.0
    };
    let cancelled_shape = world
        .get::<Transform>(part_root)
        .map(|root| root.rotation)
        .zip(common_shape_rotation(world, part_root))
        .and_then(|(root, shape)| {
            let is_identity = |q: Quat| q.angle_between(Quat::IDENTITY) <= SHAPE_ROTATION_EPSILON;
            (!is_identity(shape) && is_identity(root * shape)).then_some(shape)
        });
    let root_rotation = cancelled_shape.map_or(inverse_rotation, |shape| inverse_rotation * shape.inverse());
    if let Some(mut transforms) = world.query_mut::<Transform>()
        && let Some(local) = transforms.get_mut(part_root) {
            *local = Transform::new(
                inverse_rotation * (local.translation * inverse_scale),
                root_rotation,
                inverse_scale * local.scale,
            );
        }
}

/// The FO3 / FNV `HairTint` lighting-shader tint factor for one vertex.
///
/// Decoded from the shipped pixel shaders (`shaderpackage003.sdp`
/// `SM3002.pso` and its `HairTint` siblings, identical in both games):
///
/// ```text
/// add r1.xyz, r0.x(-0.5), c2(HairTint)   ; HairTint - 0.5
/// mad r1.xyz, v0.y, r1, 0.5              ; lerp(0.5, HairTint, vertexColor.g)
/// add r1.xyz, r1, r1                     ; x2
/// mul r1.xyz, r1, layered_diffuse
/// ```
///
/// So the vertex colour's green channel masks the tint, 0.5 is neutral and
/// the result is an x2 overlay — the other vertex-colour channels are not a
/// colour at all (the vanilla hair meshes author R 0.3-0.55, G = B = 1).
pub(super) fn fallout_hair_tint_factor(hair_tint: [f32; 3], mask: f32) -> [f32; 3] {
    hair_tint.map(|channel| 2.0 * (0.5 + mask * (channel - 0.5)))
}

/// Replace each Fallout hair mesh's vertex colours (a tint mask the lit
/// path would otherwise multiply into the albedo, turning hair teal) with
/// the per-vertex [`fallout_hair_tint_factor`], which the lit path's
/// `albedo *= vertexColor` then applies exactly. A mesh without vertex
/// colours reads as an all-white mask, as a missing colour stream does in
/// Gamebryo. Without an authored HCLR the tint is the neutral 0.5 — an
/// engine choice, not a measured FO3 default — which leaves the texture as
/// authored.
///
/// Only meshes whose shader authors the `Hair` bit (`ImportedMaterial::
/// fallout_hair`, #6130) carry such a mask: the glasses, eyepatch and
/// powdered wigs that share the hair folder do not, and keep their colours.
pub(super) fn bake_fallout_hair_tint(
    meshes: &mut [byroredux_nif::import::ImportedMesh],
    hair_tint: Option<[f32; 3]>,
) {
    let tint = hair_tint.unwrap_or([0.5; 3]);
    for mesh in meshes.iter_mut().filter(|mesh| mesh.material.fallout_hair) {
        if mesh.colors.len() != mesh.positions.len() {
            mesh.colors = vec![[1.0; 4]; mesh.positions.len()];
        }
        for color in &mut mesh.colors {
            let [r, g, b] = fallout_hair_tint_factor(tint, color[1]);
            *color = [r, g, b, color[3]];
        }
    }
}

/// Convert parsed EGM morphs from Gamebyro's Z-up frame into the importer's
/// Y-up vertex frame, with the same mapping the NIF importer applies to the
/// base vertices they deform.
pub(super) fn yup_egm_morphs(morphs: &mut [byroredux_facegen::EgmMorph]) {
    for morph in morphs {
        for delta in &mut morph.deltas {
            *delta = byroredux_core::math::coord::zup_to_yup_pos(*delta);
        }
    }
}

pub(super) fn head_parts_use_head_bone_mount(game: GameKind) -> bool {
    matches!(game, GameKind::Oblivion | GameKind::Fallout3NV)
}
