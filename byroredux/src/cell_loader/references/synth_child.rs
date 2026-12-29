//! Synthetic-child spawning for SCOL / PKIN-expanded REFRs, plus the
//! quest-reference identity + script-attach helpers shared with the main
//! reference loader.
//!
//! Split out of `references/mod.rs` (#2409 / TD1-006): `spawn_synth_child`
//! alone was 488 LOC at cognitive complexity 31/25, and the file had crossed
//! 2000 LOC. Contents moved verbatim — only the visibility of the four items
//! `mod.rs` still calls was widened, and `super::refr::` re-anchored a level
//! deeper.

use super::*;
use byroredux_core::form_id::FormId;
use byroredux_core::string::FixedString;
use byroredux_plugin::esm::cell::TextureSet;
use crate::cell_loader::load_order::LoadOrder;

fn quest_reference_form_id(world: &World, reference: u32, load_order: &LoadOrder) -> FormId {
    let plugin_name = plugin_for_form_id(reference, load_order).unwrap_or("Engine.esm");
    world.resource_mut::<FormIdPool>().intern(FormIdPair {
        plugin: PluginId::from_filename(plugin_name),
        local: LocalFormId(reference),
    })
}

fn water_current_volume_from_ref(
    placed_ref: &esm::cell::PlacedRef,
    position: Vec3,
    scale: f32,
) -> Option<WaterCurrentVolume> {
    let velocity = placed_ref.water_velocity?;
    let primitive = placed_ref.primitive?;
    let speed = velocity[0].hypot(velocity[1]);
    if !speed.is_finite() || speed <= 1.0e-5 || !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    let extents = [
        primitive.bounds[0].abs() * scale,
        primitive.bounds[2].abs() * scale,
        primitive.bounds[1].abs() * scale,
    ];
    if !extents
        .iter()
        .all(|extent| extent.is_finite() && *extent > 0.0)
    {
        return None;
    }
    Some(WaterCurrentVolume {
        volume: WaterVolume {
            min: [
                position.x - extents[0],
                position.y - extents[1],
                position.z - extents[2],
            ],
            max: [
                position.x + extents[0],
                position.y + extents[1],
                position.z + extents[2],
            ],
        },
        flow: WaterFlow::new([velocity[0], 0.0, -velocity[1]], speed),
    })
}

pub(super) fn stamp_quest_reference(
    world: &mut World,
    entity: EntityId,
    placed_ref: &esm::cell::PlacedRef,
    load_order: &LoadOrder,
) {
    let placement = quest_reference_form_id(world, placed_ref.form_id, load_order);
    world.insert(entity, FormIdComponent(placement));
    // #7317 — an NPC picked its first package inside its spawn job, before this stamp, so a Once Per Day
    // block it noted is keyed by the entity; move it onto the reference a stream respawn keeps.
    crate::npc_spawn::package_flags::adopt_entity_day_blocks(world, entity);
    // The pose it spawned at is the authored one (`MoveToMyEditorLocation`).
    if let Some(transform) = world.get::<byroredux_core::ecs::Transform>(entity).map(|t| *t) {
        world.insert(
            entity,
            byroredux_scripting::EditorLocation {
                translation: transform.translation,
                rotation: transform.rotation,
            },
        );
    }
    if let Some(ownership) = &placed_ref.ownership {
        world.insert(entity, byroredux_scripting::ExplicitOwner(ownership.owner_form_id));
    }
    if let Some(zone) = placed_ref.encounter_zone_form {
        world.insert(entity, byroredux_scripting::ExplicitEncounterZone(zone));
    }
    world.insert(
        entity,
        byroredux_scripting::SceneAliasCandidate {
            reference_form_id: placed_ref.form_id,
            base_form_id: placed_ref.base_form_id,
            linked_refs: placed_ref
                .linked_refs
                .iter()
                .map(|link| (link.keyword, link.target))
                .collect(),
            location_ref_types: placed_ref.location_ref_types.clone(),
        },
    );
    byroredux_scripting::mark_scene_actor_bindings_dirty(world);
    // M47.2 — scripted faction edits outlive the record-derived membership
    // the actor job just stamped.
    byroredux_scripting::reapply_scripted_faction_changes(world, entity, placed_ref.form_id);
    // NPC jobs finish their authored inventory before the caller stamps the
    // placed ACHR identity. Restore here, not inside the job (where only the
    // base NPC identity is known). CONT inventory attaches later and restores
    // at its own attach boundary instead.
    if world
        .get::<byroredux_core::ecs::components::Inventory>(entity)
        .is_some()
    {
        let (authored_position, authored_rotation) = world
            .get::<byroredux_core::ecs::Transform>(entity)
            .map(|transform| (transform.translation, transform.rotation))
            .unwrap_or_default();
        crate::cell_loader::stream_snapshot::restore_actor_snapshot(
            world,
            entity,
            placed_ref.form_id,
            authored_position,
            authored_rotation,
        );
        crate::cell_loader::reference_state::restore(world, entity);
    }
}

/// Spawn the identity-only entity for a REFR that produced no 3D, carrying a
/// transform so it stays a *rankable* alias candidate.
///
/// The transform is the load-bearing part, not decoration: `resolve_alias_
/// bindings` ranks distance-anchored aliases (`closest_to_alias`, or
/// `ALIAS_FLAG_CLOSEST` anchored on the player) with
/// `world.get::<GlobalTransform>(entity)?` *inside a `filter_map`*, so a
/// candidate without one is dropped from the `min_by` entirely rather than
/// merely ranked last. An alias whose only candidates are transform-less
/// stubs silently stays unfilled — no log line, no error.
///
/// `pub(crate)` since #2664: the worldspace persistent-cell loader
/// (`cell_loader::exterior`) has the same "logical actor identity, no 3D"
/// case for remote / spawn-less persistent `ACHR`s, and used to open-code a
/// copy of [`stamp_quest_reference`] that omitted the transform.
pub(crate) fn spawn_logical_quest_reference(
    world: &mut World,
    placed_ref: &esm::cell::PlacedRef,
    load_order: &LoadOrder,
    position: Vec3,
    rotation: Quat,
    scale: f32,
) -> EntityId {
    let entity = world.spawn();
    world.insert(entity, Transform::new(position, rotation, scale));
    world.insert(entity, GlobalTransform::new(position, rotation, scale));
    if let Some(current) = water_current_volume_from_ref(placed_ref, position, scale) {
        world.insert(entity, current);
    }
    stamp_quest_reference(world, entity, placed_ref, load_order);
    entity
}

/// [`spawn_logical_quest_reference`] plus the script attach its callers kept
/// forgetting. Returns the new entity and whether anything attached.
///
/// #4112 / #4331 — there were two logical-actor-stub paths, both
/// identity-only: the persistent-worldspace loop in `cell_loader::exterior`
/// and `materialize_scene_actor_alias_stubs` in `asset_provider::script`.
/// Neither called an `attach_*` function anywhere, so the base record's
/// SCRI/VMAD and the placed ACHR's own VMAD were dropped for as long as the
/// actor was stub-only — which, for an actor whose home cell never streams
/// in, is its whole lifetime. Every `spawn_logical_quest_reference` caller in
/// this file already attached; only the two outside it did not. Pairing the
/// two calls in one function is what stops that from being per-call-site
/// discipline, which is what failed twice.
///
/// **Attach once per `reference_form_id`.** A REFR that already has a
/// candidate entity is skipped: two entities carrying the same reference's
/// scripts would run its behavior twice. `stamp_quest_reference` has just
/// registered *this* entity, so the check is for a second one.
///
/// Not closed by this: a stub created here, followed later by the home cell
/// streaming in for real, still ends with scripts on the stub *and* on the
/// real actor — the real-load path (`attach_quest_reference_script`) has no
/// reciprocal guard, and nothing reconciles or despawns a superseded stub
/// (`quest_alias.rs` only ranks stubs last). Closing that means stub/real
/// reconciliation, which is #2664's half of this shape, not this one.
pub(crate) fn spawn_logical_quest_reference_with_scripts(
    world: &mut World,
    placed_ref: &esm::cell::PlacedRef,
    load_order: &LoadOrder,
    record_index: &esm::records::EsmIndex,
    position: Vec3,
    rotation: Quat,
    scale: f32,
) -> (EntityId, bool) {
    let entity =
        spawn_logical_quest_reference(world, placed_ref, load_order, position, rotation, scale);

    let already_claimed = world
        .query::<byroredux_scripting::SceneAliasCandidate>()
        .map(|query| {
            query.iter().any(|(other, candidate)| {
                other != entity && candidate.reference_form_id == placed_ref.form_id
            })
        })
        .unwrap_or(false);
    if already_claimed {
        return (entity, false);
    }

    let attached = attach_script_for_refr(
        world,
        entity,
        placed_ref.base_form_id,
        record_index,
        placed_ref.script_instance.as_ref(),
        false,
    );
    (entity, attached)
}

/// #3016 — policy for every spawn branch that calls this: **always call it,
/// never gate the call itself on `is_primary_synth`.** `base_form_id` (i.e.
/// `child_form_id`) is the leaf base record for *this* synthetic child, so
/// its own SCRI/VMAD belongs to this child, not to the SCOL/PKIN's first
/// child alone — it must attach once per spawned entity, mirroring the fact
/// that each of these branches spawns a real, independent entity per child.
///
/// This is orthogonal to `refr_script_instance`: the *outer REFR's own*
/// VMAD (passed in here as `refr_script_instance`) is a property of the one
/// REFR being expanded, not of each child, so callers pre-gate it to `None`
/// past the first child via `refr_script_instance_for_synth_child` (#2026)
/// before it ever reaches this function — gating the call itself would
/// double-gate the outer-REFR half and additionally, wrongly, drop the
/// per-child base-record half.
pub(super) fn attach_quest_reference_script(
    world: &mut World,
    entity: EntityId,
    base_form_id: u32,
    record_index: &byroredux_plugin::esm::records::EsmIndex,
    refr_script_instance: Option<&esm::records::script_instance::ScriptInstanceData>,
    accum: &mut RefLoadAccum,
) {
    if attach_script_for_refr(
        world,
        entity,
        base_form_id,
        record_index,
        refr_script_instance,
        true,
    ) {
        accum.scripts_recognized += 1;
    }
}

/// [`attach_quest_reference_script`] for the entity
/// [`spawn_logical_quest_reference`] made: identity and scripts, no 3D, so no
/// `OnLoad` / `OnCellLoad` (#5997). Every spawn of a logical reference pairs
/// with this one, never the 3D variant.
pub(super) fn attach_identity_reference_script(
    world: &mut World,
    entity: EntityId,
    base_form_id: u32,
    record_index: &byroredux_plugin::esm::records::EsmIndex,
    refr_script_instance: Option<&esm::records::script_instance::ScriptInstanceData>,
    accum: &mut RefLoadAccum,
) {
    if attach_script_for_refr(
        world,
        entity,
        base_form_id,
        record_index,
        refr_script_instance,
        false,
    ) {
        accum.scripts_recognized += 1;
    }
}

/// `true` when a placement is an `fxlight*` light sprite that never loads its
/// NIF: the model name says "fxlight" and the base is not a baked beam card.
///
/// A baked beam card (`Effects\Ambient\FXLightBeam*`, `FXLightBeamSuperWide01`,
/// `FXLightBeamsVaultWidow*`, ...) is a plain STAT with no `LIGH` data, and the
/// beam converters (`crate::fog::*_beam_volume_from_mesh`, VLM-INT-006) can only
/// replace it with an analytic medium if its NIF is imported. The blanket
/// `fxlight` test used to return a logical synth child for these too, so the
/// converters never ran in the live engine: 14 `FXLightBeamSuperWide01`
/// placements in FNV `Vault11a` produced a bare placement root and no volume
/// (#6727). A beam card the converters decline is still dropped from the
/// raster by the `IsFxMesh` texture rule, so it costs an entity, not a draw.
///
/// The beam exemption is gated on `GameKind::Fallout3NV` and `Oblivion` (#6731, #6774): the converter
/// coverage was measured there only — FNV in VLM-INT-006, and FO3 (same game
/// kind, same `Fallout - Meshes.bsa` layout) at 22 of 22 shipped beam models.
/// Oblivion joined in #6774: its `Dungeons\Misc\FX\FXLightBeam*` models were run through the converter
/// chain on the real meshes (`baked_beam_converter_coverage`): 3 of the 5 `FXLightBeam*` models the gate
/// governs convert (the other 3 listed models are not `fxlight` names, so they never met the gate), and the
/// two that do not (`FXLightBeamDust01`, a mesh-less emitter NIF, and `FXLightBeamPink01`) are 89 of the
/// 1,259 placements, so 92.9 % of Oblivion's beam placements are claimed. Live, `WarehouseCaveGeneric`
/// (52 placements) boots with 66 `FogVolume` entities.
pub(super) fn is_fxlight_sprite_placement(
    model_lower: &str,
    has_light_data: bool,
    game: byroredux_plugin::esm::reader::GameKind,
) -> bool {
    if model_lower.contains("fxlightrays") {
        return true;
    }
    if !model_lower.contains("fxlight") {
        return false;
    }
    use byroredux_plugin::esm::reader::GameKind;
    let beam_converters_measured = matches!(game, GameKind::Fallout3NV | GameKind::Oblivion);
    has_light_data || !(beam_converters_measured && model_lower.contains("fxlightbeam"))
}

/// #5740 — the ESM LIGH → `LightSource` translation the LIGH-only and
/// fxlight branches below shared verbatim: geometry via `translate_light`
/// (#2439 / NIFAL-D2-01), the per-game falloff / shadow canonicalizers
/// (#4514's lane), and the flicker attach. The NIFAL light boundary is
/// where a per-game change lands; with the build in one home, it is one
/// edit, not one per branch.
fn attach_esm_light(
    world: &mut World,
    entity: EntityId,
    ld: &byroredux_plugin::esm::cell::LightData,
    game: byroredux_plugin::esm::reader::GameKind,
    ref_pos: Vec3,
    ref_rot: Quat,
) {
    world.insert(entity, crate::light_translate::esm_light_source(ld, game, ref_rot));
    let animation_flags = crate::light_translate::canonical_light_animation_flags(game, ld.flags);
    attach_light_flicker_if_needed(world, entity, ld, ref_pos, ref_pos, animation_flags);
}

/// A synthetic child that draws nothing (no statics row, an editor marker, a disabled or
/// mesh-less light): it is still the outer REFR's logical reference — identity (#2026) and
/// the base record's scripts — and counts as one loaded entity. Callers gate it to the
/// primary synthetic child.
#[allow(clippy::too_many_arguments)]
fn spawn_logical_synth_child(
    accum: &mut RefLoadAccum,
    world: &mut World,
    placed_ref: &esm::cell::PlacedRef,
    load_order: &LoadOrder,
    ref_pos: Vec3,
    ref_rot: Quat,
    ref_scale: f32,
    child_form_id: u32,
    record_index: &byroredux_plugin::esm::records::EsmIndex,
    refr_script_instance: Option<&esm::records::script_instance::ScriptInstanceData>,
) {
    let entity = spawn_logical_quest_reference(world, placed_ref, load_order, ref_pos, ref_rot, ref_scale);
    attach_identity_reference_script(world, entity, child_form_id, record_index, refr_script_instance, accum);
    accum.entity_count += 1;
}

/// Realize a model-less trigger on its existing placement root after Enable().
/// The root carries the attached script and remains owned by the loaded cell.
pub(super) fn spawn_primitive_trigger(
    world: &mut World,
    placed_ref: &esm::cell::PlacedRef,
    load_order: &LoadOrder,
    pose: Transform,
    volume: Option<byroredux_scripting::TriggerVolume>,
) -> EntityId {
    use crate::cell_loader::enabled::take_realizing_root;
    use crate::components::PlacementContentWithheld;

    let placement = quest_reference_form_id(world, placed_ref.form_id, load_order);
    let root = take_realizing_root(world, placement).unwrap_or_else(|| {
        let root = world.spawn();
        world.insert(root, pose);
        world.insert(root, GlobalTransform::new(pose.translation, pose.rotation, pose.scale));
        stamp_quest_reference(world, root, placed_ref, load_order);
        root
    });
    if let Some(volume) = volume {
        world.remove::<PlacementContentWithheld>(root);
        world.insert(root, volume);
        if let Some(current) = water_current_volume_from_ref(placed_ref, pose.translation, pose.scale) {
            world.insert(root, current);
        }
    } else {
        world.insert(root, PlacementContentWithheld);
    }
    root
}

/// The script half of a light synthetic child that spawned its `LightSource` entity (#3016):
/// `stamp_quest_reference` (the outer-REFR identity, #2026) stays on the first synthetic
/// child, but the script attach is NOT gated — `child_form_id`'s own base-record SCRI/VMAD
/// belongs to *this* child, and every synthetic child spawns a real entity here.
/// `refr_script_instance` is already pre-gated to `None` past the first child by
/// `refr_script_instance_for_synth_child`, so the outer-REFR-VMAD half still binds once.
#[allow(clippy::too_many_arguments)]
fn finish_light_synth_child(
    accum: &mut RefLoadAccum,
    world: &mut World,
    entity: EntityId,
    placed_ref: &esm::cell::PlacedRef,
    load_order: &LoadOrder,
    is_primary_synth: bool,
    child_form_id: u32,
    record_index: &byroredux_plugin::esm::records::EsmIndex,
    refr_script_instance: Option<&esm::records::script_instance::ScriptInstanceData>,
) {
    if is_primary_synth {
        stamp_quest_reference(world, entity, placed_ref, load_order);
    }
    attach_quest_reference_script(world, entity, child_form_id, record_index, refr_script_instance, accum);
    accum.entity_count += 1;
}

/// Import a model whose cache key missed. `spt` is `Some` for a `.spt`
/// definition, with the generated variant it asks for and its cache key: the
/// variant a worker staged, one grown here, or the placeholder
/// (`import_spt_placement`). A model the archives do not hold is counted.
#[allow(clippy::too_many_arguments)] // The miss path's own context, split out of `spawn_synth_child` for its size pin.
fn import_uncached_model(
    world: &World,
    accum: &mut RefLoadAccum,
    tex_provider: &TextureProvider,
    mat_provider: Option<&mut MaterialProvider>,
    record_index: &esm::records::EsmIndex,
    child_form_id: u32,
    model_path: &str,
    spt: Option<(Option<super::tree_geometry::TreeGeometry>, &str)>,
) -> Option<Arc<CachedNifImport>> {
    if let Some((tree_geometry, cache_key)) = spt {
        return match super::tree_geometry::import_spt_placement(
            world,
            tex_provider,
            record_index.trees.get(&child_form_id),
            model_path,
            tree_geometry,
            cache_key,
        ) {
            Ok(cached) => cached,
            Err(super::tree_geometry::SptNotFound) => {
                note_model_not_found(accum, "SPT", model_path);
                None
            }
        };
    }
    let Some(d) = tex_provider.extract_mesh(model_path) else {
        note_model_not_found(accum, "NIF", model_path);
        return None;
    };
    let mut pool = world.resource_mut::<byroredux_core::string::StringPool>();
    parse_and_import_nif(
        &d,
        model_path,
        mat_provider,
        &mut pool,
        Some(tex_provider),
        // #4636 — dead-path probe; `tex_provider` is the same resolver this
        // branch hands the importer.
        &|p| tex_provider.has_texture(p),
        placement_replaces_model_root(record_index.game),
    )
}

/// Count a model the archives do not hold, naming the first few for the cell's
/// end-of-load summary.
fn note_model_not_found(accum: &mut RefLoadAccum, kind: &str, model_path: &str) {
    log::debug!("{kind} not found in BSA: '{model_path}'");
    accum.nif_not_found += 1;
    if accum.nif_not_found_sample.len() < 5 {
        accum.nif_not_found_sample.push(model_path.to_owned());
    }
}

/// #8106 — resolve base-object MODS alternate-texture entries against
/// `index.texture_sets` so the TXST's texture slots can replace each named
/// shape's authored textures at the Material boundary. Returns `None` when
/// the base carries no MODS entries or none of their TXSTs are loaded.
fn resolve_mods_overrides(
    world: &World,
    index: &byroredux_plugin::esm::cell::EsmCellIndex,
    alternate_textures: &[byroredux_plugin::esm::cell::AlternateTexture],
) -> Option<Vec<(FixedString, TextureSet)>> {
    if alternate_textures.is_empty() {
        return None;
    }
    let mut pool = world.resource_mut::<byroredux_core::string::StringPool>();
    let mut resolved = Vec::with_capacity(alternate_textures.len());
    for alt in alternate_textures {
        let Some(txst) = index.texture_sets.get(&alt.txst_form_id) else {
            continue;
        };
        let name = pool.intern(alt.shape_name.as_str());
        resolved.push((name, txst.clone()));
    }
    drop(pool);
    if resolved.is_empty() {
        None
    } else {
        Some(resolved)
    }
}

/// Dispatch one synthetic child placement (SCOL/PKIN-expanded or the lone
/// default) by record kind — NPC actor, invisible trigger volume, light-only
/// LIGH, marker/FX skip, or the main static-mesh spawn — accumulating its
/// telemetry into `accum`. Split verbatim out of [`load_references`] (#2058);
/// each former `continue` (skip this child) is now an early `return`.
#[allow(clippy::too_many_arguments)] // One synthesized child: the cell's accumulator, world, GPU context, providers and the placement data are distinct borrows of the load.
pub(super) fn spawn_synth_child(
    accum: &mut RefLoadAccum,
    world: &mut World,
    ctx: &mut VulkanContext,
    cell: &CellLoadCtx,
    // #973 / FO4-D4-NEW-08-followup — `mut` so the NIF-import parse below
    // and the later `spawn_placed_instances` call can each take their own
    // `.as_deref_mut()` reborrow instead of one consuming the other's.
    mut mat_provider: Option<&mut MaterialProvider>,
    placed_ref: &esm::cell::PlacedRef,
    refr_overlay: &Option<super::super::refr::RefrTextureOverlay>,
    child_form_id: u32,
    ref_pos: Vec3,
    ref_rot: Quat,
    ref_scale: f32,
    refr_script_instance: Option<&esm::records::script_instance::ScriptInstanceData>,
    is_primary_synth: bool,
    // #4327 — the REFR's recorded `Disable()`, checked once per REFR by the
    // caller. The branches below that never reach `spawn_placed_instances`
    // (trigger volume, LIGH-only, fxlight) honor it here.
    placement_disabled: bool,
) {
    let &CellLoadCtx {
        index,
        record_index,
        game,
        tex_provider,
        load_order,
        interior,
    } = cell;
    // M47.2 — invisible trigger volume. A REFR carrying an `XPRM`
    // box/sphere primitive and an attached script is a Bethesda
    // trigger box: no MODL, so the statics path below would skip
    // it (empty / missing mesh). Spawn a transform-only entity,
    // attach its world-space `TriggerVolume`, and run the script
    // attach so the recognizer's `OnTriggerEnter → SetStage`
    // advance lands. `trigger_detection_system` then fires
    // `OnTriggerEnterEvent` when the player crosses in. Gated on
    // *no renderable mesh* so a visible scripted activator (lever
    // with MODL + primitive) still spawns through the normal path
    // — only genuinely invisible triggers take this branch.
    let has_mesh = index
        .statics
        .get(&child_form_id)
        .is_some_and(|s| !s.model_path.is_empty());
    let has_script = record_index.base_record_script(child_form_id).is_some()
                || record_index
                    .base_record_script_instance(child_form_id)
                    .is_some()
                // #1737 — a model-less REFR can be a trigger volume scripted
                // purely by its OWN VMAD (no base-record script at all).
                // #2026 — gated on `refr_script_instance`, not the raw
                // `placed_ref.script_instance`, so only the first
                // synthetic child of a SCOL/PKIN expansion qualifies on
                // this basis.
                || refr_script_instance.is_some();
    // #3015 — the whole branch is gated on `is_primary_synth`.
    // `placed_ref.primitive` (the `XPRM`
    // this volume is built from) is a field on the outer REFR itself —
    // authored once, like `teleport`/`lock` (#3098) — not per synthetic
    // child. Composing it with a non-primary child's own transform would
    // manufacture a trigger volume that was never authored, at a
    // position nothing placed it at, and inflate `accum.trigger_volumes`
    // once per child instead of once per REFR. A non-primary child whose
    // own base record independently carries a script still gets it
    // attached — just through whichever ordinary per-child branch below
    // actually matches its own record kind (LIGH / static mesh / etc.,
    // #3016), not through this REFR-level trigger path.
    if trigger_volume_should_spawn_for_synth_child(is_primary_synth, has_mesh, has_script)
        && let Some(prim) = placed_ref.primitive.as_ref()
        && let Some(volume) = trigger_volume_from_primitive(prim, ref_pos, ref_rot, ref_scale)
    {
        // #4326 — a disabled trigger retains its identity and scripts, and
        // withholds the volume until the resident enable pass fills its root.
        let entity = spawn_primitive_trigger(
            world,
            placed_ref,
            load_order,
            Transform::new(ref_pos, ref_rot, ref_scale),
            (!placement_disabled).then_some(volume),
        );
        if !placement_disabled {
            accum.trigger_volumes += 1;
        }
        if attach_script_for_refr(
            world,
            entity,
            child_form_id,
            record_index,
            refr_script_instance,
            !placement_disabled,
        ) {
            accum.scripts_recognized += 1;
        }
        accum.bounds_min = accum.bounds_min.min(ref_pos);
        accum.bounds_max = accum.bounds_max.max(ref_pos);
        accum.entity_count += 1;
        return;
    }

    let stat = match index.statics.get(&child_form_id) {
        Some(s) => {
            accum.stat_hit += 1;
            s
        }
        None => {
            accum.stat_miss += 1;
            // Collect a bounded sample so the summary line can
            // surface actual FormIDs without pulling down a
            // full RUST_LOG=debug run. Linear dedup is fine
            // for 20 entries. See #386.
            if accum.stat_miss_sample.len() < 20 && !accum.stat_miss_sample.contains(&child_form_id)
            {
                accum.stat_miss_sample.push(child_form_id);
            }
            log::debug!("REFR base {:08X} not in statics table", child_form_id);
            if is_primary_synth {
                spawn_logical_synth_child(
                    accum, world, placed_ref, load_order, ref_pos, ref_rot, ref_scale, child_form_id,
                    record_index, refr_script_instance,
                );
                accum.bounds_min = accum.bounds_min.min(ref_pos);
                accum.bounds_max = accum.bounds_max.max(ref_pos);
            }
            return;
        }
    };

    // Update bounds from the (possibly SCOL-composed) placement.
    accum.bounds_min = accum.bounds_min.min(ref_pos);
    accum.bounds_max = accum.bounds_max.max(ref_pos);

    // Spawn light-only entities (LIGH with no mesh).
    if stat.model_path.is_empty() {
        // #4327 — a `Disable()`d light spawns no `LightSource`; the logical
        // branch below keeps its identity and scripts.
        if let Some(ld) = stat.light_data.as_ref().filter(|_| !placement_disabled) {
            let entity = world.spawn();
            world.insert(entity, Transform::new(ref_pos, ref_rot, ref_scale));
            world.insert(entity, GlobalTransform::new(ref_pos, ref_rot, ref_scale));
            attach_esm_light(world, entity, ld, game, ref_pos, ref_rot);
            // #3016 — identity on the primary child only, the base record's scripts on
            // every child, matching the trigger-volume / main-static-mesh / actor
            // branches below and in `mod.rs` (see `finish_light_synth_child`).
            finish_light_synth_child(
                accum, world, entity, placed_ref, load_order, is_primary_synth, child_form_id,
                record_index, refr_script_instance,
            );
        } else if is_primary_synth {
            spawn_logical_synth_child(
                accum, world, placed_ref, load_order, ref_pos, ref_rot, ref_scale, child_form_id,
                record_index, refr_script_instance,
            );
        }
        return;
    }

    // Skip non-renderable meshes: editor markers, effect
    // sprites, fog. Still spawn the ESM light entity if this
    // LIGH record carries one — the effect mesh is visual-only
    // but the point light is real.
    let model_lower = stat.model_path.to_ascii_lowercase();

    // Extract the filename (after the last \ or /) for prefix matching.
    let filename = model_lower
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(&model_lower);

    if filename.starts_with("marker")
        || filename.starts_with("xmarker")
        || filename.starts_with("defaultsetmarker")
        || filename.starts_with("doormarker")
        || filename.starts_with("northmarker")
        || filename.starts_with("prisonmarker")
        || filename.starts_with("travelmarker")
        || filename.starts_with("roommarker")
        || filename.starts_with("vatsmarker")
    {
        if is_primary_synth {
            spawn_logical_synth_child(
                accum, world, placed_ref, load_order, ref_pos, ref_rot, ref_scale, child_form_id,
                record_index, refr_script_instance,
            );
        }
        return;
    }

    if is_fxlight_sprite_placement(&model_lower, stat.light_data.is_some(), game) {
        if let Some(ld) = stat.light_data.as_ref().filter(|_| !placement_disabled) {
            let entity = world.spawn();
            world.insert(entity, Transform::from_translation(ref_pos));
            world.insert(entity, GlobalTransform::new(ref_pos, Quat::IDENTITY, 1.0));
            // #2439 / NIFAL-D2-01 — `attach_esm_light` uses the REFR's OWN
            // authored `ref_rot`, not the `Quat::IDENTITY` this fxlight
            // sprite entity's own transform carries above — the light's
            // cone direction follows the authored placement rotation
            // regardless of how the visual effect sprite is oriented.
            attach_esm_light(world, entity, ld, game, ref_pos, ref_rot);
            // #3016 — same split as the LIGH-only branch above.
            finish_light_synth_child(
                accum, world, entity, placed_ref, load_order, is_primary_synth, child_form_id,
                record_index, refr_script_instance,
            );
        } else if is_primary_synth {
            spawn_logical_synth_child(
                accum, world, placed_ref, load_order, ref_pos, ref_rot, ref_scale, child_form_id,
                record_index, refr_script_instance,
            );
        }
        return;
    }

    // Pre-Skyrim TREE records point MODL at a `.spt` SpeedTree binary, and
    // those live outside the `meshes\` root — see `resolve_spt_model_path`.
    // Every other model reference gets the generic `meshes\` composition.
    let is_spt = model_lower.ends_with(".spt");
    // #5523 — a SCOL whose authored `MODL` is in no archive but whose
    // derived `scol\<owner>\cm<id>.nif` is (114 DLCRobot SCOLs author
    // dev-plugin paths) draws the derived combined mesh. Both this and the
    // expansion gate read `scol_cm_path`, so a SCOL that gets here with no
    // resolvable CM was already expanded and keeps its authored path.
    let model_src: std::borrow::Cow<'_, str> = if index.scols.contains_key(&child_form_id) {
        match super::super::refr::scol_cm_path(child_form_id, index, load_order, &|p| {
            tex_provider.has_mesh(p)
        }) {
            Some(path) => std::borrow::Cow::Owned(path),
            None => std::borrow::Cow::Borrowed(stat.model_path.as_str()),
        }
    } else {
        std::borrow::Cow::Borrowed(stat.model_path.as_str())
    };
    let model_path = if is_spt {
        super::import::resolve_spt_model_path(&model_src, |p| tex_provider.has_mesh_exact(p))
    } else {
        crate::asset_provider::normalize_mesh_path(&model_src).into_owned()
    };

    // Fetch parsed+imported NIF from the process-lifetime
    // registry, or load+parse once. Three-tier lookup (#523):
    //   1. `pending_new` — this call's own parses, zero lock
    //      cost.
    //   2. Registry read-lock — a shared borrow that doesn't
    //      serialise against concurrent readers.
    //   3. Parse outside any lock, insert into `pending_new`;
    //      the merge into the registry happens in a single
    //      write lock after the loop.
    //
    // Previously this block took `resource_mut` (write lock)
    // on every iteration even on the hit path; see #523 / #381
    // for the wider cache history.
    //
    // #3038 — the registry key MUST come from `canonical_model_path_key`,
    // not a bare `.to_ascii_lowercase()` of the (already meshes\-prefixed)
    // `model_path` above. The exterior-streaming loader (`streaming/`)
    // builds the same key from the same `canonical_model_path_key` call
    // against the raw `stat.model_path`; two independent inline
    // normalisations (this one used to prefix before lowercasing, the
    // streaming one didn't) produced two keys for one asset. `streaming/`
    // never builds a key for `.spt` paths (#3735 — it skips them entirely
    // and leaves the whole resolution to this loader), so the `.spt`
    // suffix below cannot desync against that sibling.
    //
    // #3750 — `.spt` imports bake per-TREE-record metadata (ICON / OBND /
    // MODB / BNAM, see `parse_and_import_spt`) into the cached
    // `CachedNifImport`, unlike NIFs where the parse depends only on the
    // file. Keying purely on model path collapsed every TREE record that
    // shares one `.spt` onto whichever record was imported first. Suffix
    // the key with the TREE form id for the `.spt` branch only — NIFs keep
    // sharing one entry per unique path, `.spt` gets one per (path, record).
    //
    // TREE Phase 2 piece 5 — with the generated-geometry preview on, a `.spt`
    // placement grows one of its record's seeds, and the key carries the seed
    // so each variant has its own entry and its own mesh handles (TREE-GEN-021).
    let tree_geometry = if is_spt {
        super::tree_geometry::requested(world, record_index.trees.get(&child_form_id), placed_ref.form_id)
    } else {
        None
    };
    let cache_key = if let Some(geometry) = tree_geometry {
        super::super::nif_import_registry::spt_geometry_cache_key(&stat.model_path, child_form_id, geometry.seed)
    } else if is_spt {
        super::super::nif_import_registry::spt_cache_key(&stat.model_path, child_form_id)
    } else {
        canonical_model_path_key(&model_src)
    };
    let cached = if let Some(entry) = accum.pending_new.get(&cache_key).cloned() {
        accum.this_call_hits += 1;
        entry
    } else {
        let reg_entry = {
            let reg = world.resource::<NifImportRegistry>();
            reg.get(&cache_key).cloned()
        };
        match reg_entry {
            Some(entry) => {
                accum.this_call_hits += 1;
                // Mark for LRU touch at the end-of-load batched
                // commit so frequently-revisited meshes don't
                // get evicted under `BYRO_NIF_CACHE_MAX`. The
                // batched flush keeps the read path on a shared
                // lock — preserves the #523 invariant.
                accum.pending_hits.insert(cache_key.clone());
                entry
            }
            None => {
                // Slow-path: parse outside any registry borrow.
                // Take the StringPool write lock only for the
                // parse + intern + BGSM merge — the read lock
                // on `NifImportRegistry` was released at the
                // close of the `reg_entry` scope above, so the
                // two locks never overlap. See #609.
                //
                // SpeedTree extension switch (Phase 1.5).
                // Pre-Skyrim TREE records point MODL at a
                // `.spt` SpeedTree binary instead of a NIF —
                // dispatch to the SPT crate's parser/importer
                // when we see that extension. The TREE record
                // (carrying ICON / OBND / etc.) is looked up
                // from `record_index.trees` keyed by the same
                // form id the cell loader resolved against
                // `index.statics`. See SpeedTree plan 1.5.
                // `is_spt` was decided with `model_path` above, because the
                // `.spt` route needs its own archive-path resolution (#3735).
                // `.spt` uses the exact key `resolve_spt_model_path` picked;
                // `extract_mesh`'s `meshes\` rooting would undo it (#3735).
                let parsed = import_uncached_model(
                    world,
                    accum,
                    tex_provider,
                    mat_provider.as_deref_mut(),
                    record_index,
                    child_form_id,
                    &model_path,
                    is_spt.then_some((tree_geometry, cache_key.as_str())),
                );
                accum.this_call_misses += 1;
                // #544 — register the embedded animation clip
                // exactly once per parsed NIF, before stashing
                // into `pending_new`. Subsequent REFRs of this
                // model reach the handle through the per-call
                // shadow (`pending_clip_handles`) or, on later
                // cell loads, through `NifImportRegistry::
                // clip_handle_for` after the end-of-load
                // commit. The conversion runs at most once per
                // unique model across the process — matches
                // the loose-NIF path's one-clip-per-NIF
                // invariant from #261.
                if let Some(ref cached) = parsed
                    && let Some(nif_clip) = cached.embedded_clip.as_ref() {
                        let handle = {
                            let mut pool =
                                world.resource_mut::<byroredux_core::string::StringPool>();
                            let clip = crate::anim_convert::convert_nif_clip(nif_clip, &mut pool);
                            drop(pool);
                            let mut clip_reg = world
                                .resource_mut::<byroredux_core::animation::AnimationClipRegistry>(
                            );
                            clip_reg.add(clip)
                        };
                        accum.pending_clip_handles.insert(cache_key.clone(), handle);
                    }
                accum.pending_new.insert(cache_key.clone(), parsed.clone());
                parsed
            }
        }
    };
    let Some(cached) = cached else {
        if is_primary_synth {
            spawn_logical_synth_child(
                accum, world, placed_ref, load_order, ref_pos, ref_rot, ref_scale, child_form_id,
                record_index, refr_script_instance,
            );
        }
        return;
    };

    // TREE-GEN-032 — a generated variant with no room draws its placeholder.
    let (cache_key, cached) = super::tree_geometry::placeholder_if_no_room(
        world,
        &mut ctx.mesh_registry,
        accum,
        tex_provider,
        record_index.trees.get(&child_form_id),
        &stat.model_path,
        &model_path,
        child_form_id,
        cache_key,
        cached,
    );

    // #544 — embedded animation-clip handle for this REFR's
    // model. Three-tier lookup mirrors the cache:
    //   1. `pending_clip_handles` — registered earlier in this
    //      call's slow path.
    //   2. `NifImportRegistry::clip_handle_for` — registered
    //      by an earlier cell load. Read-only / shared lock.
    //   3. `None` — the cached NIF authored no controllers.
    // Subsequent REFRs of the same model in this same load
    // hit case (1) and never touch the registry write path.
    let clip_handle = accum
        .pending_clip_handles
        .get(&cache_key)
        .copied()
        .or_else(|| {
            world
                .resource::<NifImportRegistry>()
                .clip_handle_for(&cache_key)
        });

    // #1212 / D1-NEW-01 — build the placement FormIdPair so the
    // spawn site can attach a `FormIdComponent` on the placement
    // root. Plugin lookup uses `placed_ref.form_id` against the
    // load-order map (master + DLC + mod chain post-#445 remap).
    // Unresolved plugin → "Engine.esm" placeholder so the
    // intern still succeeds; the placement form-id itself is
    // the unique key callers consume via `find_by_form_id`.
    let placement_pair = {
        let plugin_name =
            plugin_for_form_id(placed_ref.form_id, load_order).unwrap_or("Engine.esm");
        FormIdPair {
            plugin: PluginId::from_filename(plugin_name),
            local: LocalFormId(placed_ref.form_id),
        }
    };
    // #2439 (NIFAL-D2-01) — geometry half of the same translation
    // boundary the animation/shadow flags below already route through.
    let light_geometry = stat
        .light_data
        .as_ref()
        .map(|ld| crate::light_translate::translate_light(ld, game, ref_rot))
        .unwrap_or_default();
    // #8106 — resolve base-object MODS alternate-texture entries against
    // `index.texture_sets` so the TXST's texture slots can replace each
    // named shape's authored textures at the Material boundary.
    let mods_overrides = resolve_mods_overrides(world, index, &stat.alternate_textures);
    let mods_overrides_ref = mods_overrides.as_deref();
    let (placement_root, count, spawn_stats) = spawn_placed_instances(
        world,
        ctx,
        &cached,
        tex_provider,
        ref_pos,
        ref_rot,
        ref_scale,
        stat.light_data.as_ref(),
        stat.light_data
            .as_ref()
            .map(|ld| crate::light_translate::canonical_light_animation_flags(game, ld.flags))
            .unwrap_or(0),
        stat.light_data
            .as_ref()
            .map(|ld| crate::light_translate::canonical_light_shadow_flags(game, ld.flags, ld.starfield_light_type))
            .unwrap_or(0),
        light_geometry.kind,
        light_geometry.direction,
        light_geometry.outer_angle,
        // REN-D10-2026-09-20-01 (#4514) — the falloff lane resolves through
        // the same per-layout canonicalizer the LIGH-only and fxlight spawn
        // branches above call directly; without it the meshed-lamp ESM
        // fallback below the spawn site reads the pre-Skyrim 0.0 sentinel
        // as k=1.0 instead of k=2.0.
        stat.light_data
            .as_ref()
            .map(|ld| crate::light_translate::canonical_light_falloff_exponent(game, ld.falloff_exponent))
            .unwrap_or(1.0),
        refr_overlay.as_ref(),
        mods_overrides_ref,
        clip_handle,
        stat.record_type.render_layer(),
        Some(cache_key.as_str()),
        is_primary_synth.then_some(placement_pair),
        is_primary_synth.then_some(placed_ref.teleport).flatten(),
        // #3098 — same primary-synth gating as `teleport` above: XLOC is
        // REFR-level data, not per-synthetic-child, so only the first
        // SCOL/PKIN-expansion child carries it.
        //
        // #8144 — on Fallout 3 / New Vegas a terminal's lock is its `TERM`
        // record's `DNAM` hack difficulty (the placed reference authors no
        // XLOC on any shipped terminal), so a terminal placement takes its
        // lock from the base record when the REFR carries none.
        is_primary_synth
            .then(|| {
                placed_ref.lock.or_else(|| {
                    record_index
                        .terminals
                        .get(&child_form_id)
                        .and_then(|term| crate::lockpick::terminal_lock(term, game))
                })
            })
            .flatten(),
        mat_provider,
        interior,
        placement_disabled,
    );
    if !placement_disabled {
        crate::crime::stamp_sleep_furniture(world, placement_root, child_form_id, record_index);
        stamp_authored_furniture(world, placement_root, child_form_id, record_index);
    }
    accum.entity_count += count;
    // Skyrim's placed river/stream sections are activators whose `WNAM`
    // names the WATR they render and behave as — the NIF only supplies the
    // surface geometry and optical gates. The REFR's `XWCU` current is
    // REFR-level data, so only the primary synthetic child carries it.
    if let Some(water_form) = record_index
        .activators
        .get(&child_form_id)
        .map(|acti| acti.water_type_form)
        .filter(|form| *form != 0)
    {
        super::super::water::apply_placed_water_type(
            world,
            ctx,
            tex_provider,
            &record_index.waters,
            placement_root,
            water_form,
            is_primary_synth
                .then_some(placed_ref.water_velocity)
                .flatten(),
            record_index.game,
        );
    }
    accum.packed_collision_fallbacks += spawn_stats.packed_collision_fallbacks;
    accum.unresolved_packed_collision += spawn_stats.unresolved_packed_collision;
    accum.blas_requested += spawn_stats.blas_requested;
    accum.blas_built += spawn_stats.blas_built;
    if is_primary_synth {
        stamp_quest_reference(world, placement_root, placed_ref, load_order);
        // M66 — an in-cell door (no teleport) gets its open state and motion before any saved state is restored over it.
        if let Some(door) = stat.door.filter(|_| placed_ref.teleport.is_none()) {
            crate::systems::door::attach_door(world, placement_root, child_form_id, door, record_index.game, placed_ref.open_by_default);
        }
        if let Some(current) = water_current_volume_from_ref(placed_ref, ref_pos, ref_scale) {
            world.insert(placement_root, current);
        }
        // P3 — `XOWN` is REFR-level data like `teleport`/`lock` above, so
        // only the primary synthetic child carries it. The minimal theft
        // rule in `inventory::foreign_owner` reads this stamp.
        if let Some(ownership) = placed_ref.ownership.as_ref() {
            world.insert(
                placement_root,
                byroredux_core::ecs::components::Owned {
                    owner_form_id: ownership.owner_form_id,
                    faction_rank: ownership.faction_rank,
                    global_var_form_id: ownership.global_var_form_id,
                },
            );
        }
        // #4706 — `XCNT` is REFR-level too: the placed stack `pickup_loot`
        // grants whole.
        if let Some(count) = placed_ref.item_count {
            world.insert(placement_root, crate::inventory::PlacedItemCount(count));
        }
        // P3 pickup tombstones — plain item placements have no other restore
        // boundary (NPCs restore inside `stamp_quest_reference`, CONT
        // inventories at their own attach step just below), so consume a
        // parked `picked_up` row here. Gated off CONT bases and
        // inventory-bearing entities: a looted container's row must stay
        // parked until `attach_container_inventory` restores it, and NPC
        // rows are restored with their authored inventory already attached.
        if !record_index.containers.contains_key(&child_form_id)
            && world
                .get::<byroredux_core::ecs::components::Inventory>(placement_root)
                .is_none()
        {
            crate::cell_loader::reference_state::restore(world, placement_root);
        }
    }

    // #1889 / EXAL §5.2 — materialise the base record's
    // Visible-When-Distant flag onto the placement root.
    stamp_visible_when_distant(world, placement_root, stat.visible_when_distant);

    // #1359 / D6-06a — CONT REFRs already spawn a mesh via the
    // `statics` lookup above; attach the typed record's inventory
    // contents so the data layer is no longer absent.
    if attach_container_inventory(world, placement_root, child_form_id, record_index) {
        accum.containers_attached += 1;
    }

    // M47.0 Phase 3b — attach script state to the placement
    // root. `child_form_id` is the leaf base record (SCOL /
    // PKIN children each get their own; non-expanded REFRs
    // pass placed_ref.base_form_id verbatim). Index → SCPT →
    // editor_id → ScriptRegistry → spawner; misses fall
    // through silently per Phase 2's "unregistered scripts are
    // common" contract. See docs/engine/m47-0-design.md.
    // #2026 — `refr_script_instance` (the outer REFR's own VMAD,
    // gated to the first synthetic child only) replaces the raw
    // `placed_ref.script_instance` here.
    // #3016 — the call itself is deliberately NOT gated on
    // `is_primary_synth`: see `attach_quest_reference_script`'s doc
    // comment for the shared policy.
    if attach_script_for_refr(
        world,
        placement_root,
        child_form_id,
        record_index,
        refr_script_instance,
        // A `Disable()`d placement keeps identity and scripts but has no 3D, so
        // its `OnLoad` waits for the enable edge (#5997, #7465).
        !placement_disabled,
    ) {
        accum.scripts_recognized += 1;
    }

    // Oblivion trigger zones and Skyrim oil pools author their volume as a model phantom.
    // Use it when the placement has a trigger handler and no explicit trigger volume.
    if !placement_disabled
        && let Some(bounds) = cached.phantom_bounds
        && let Some(volume) = trigger_volume_from_phantom(bounds, ref_pos, ref_rot, ref_scale)
        && super::attach::attach_model_trigger(world, placement_root, placed_ref.form_id, volume)
    {
        accum.trigger_volumes += 1;
    }
}

/// #3015 — whether `spawn_synth_child`'s invisible-trigger branch should
/// spawn a `TriggerVolume` for this synthetic child. Extracted so the
/// gating decision is unit-testable without the full Vulkan spawn path
/// (mirrors [`stamp_visible_when_distant`] just below).
///
/// `is_primary_synth` gates the whole branch, not just the identity stamp
/// it contains: the volume is built from `placed_ref.primitive` (the
/// outer REFR's own `XPRM`), authored once per REFR like `teleport`/
/// `lock` (#3098), never per synthetic child. A non-primary child can
/// still independently satisfy `has_mesh`/`has_script` from its OWN base
/// record, but that must not manufacture a second, differently-placed
/// copy of a trigger volume that was authored exactly once.
pub(super) fn trigger_volume_should_spawn_for_synth_child(
    is_primary_synth: bool,
    has_mesh: bool,
    has_script: bool,
) -> bool {
    is_primary_synth && !has_mesh && has_script
}

/// #1889 / EXAL §5.2 — materialise the base record's Visible-When-Distant flag
/// onto the placement root. This is the per-record signal a full-model LOD cull
/// reads; see the [`VisibleWhenDistant`] doc comment for why it has no
/// render-time consumer under the current conservative streaming-ring rule (the
/// ring already guarantees a full model and its LOD proxy never coexist, #1866).
///
/// Extracted from the spawn loop (#1890) so the flag→marker plumbing is
/// unit-testable without the full Vulkan spawn path; the record→flag half is
/// pinned in `crates/plugin/src/esm/cell/tests/addn_stat.rs`.
pub(super) fn stamp_visible_when_distant(
    world: &mut World,
    placement_root: EntityId,
    visible_when_distant: bool,
) {
    if visible_when_distant {
        world.insert(placement_root, VisibleWhenDistant);
    }
}

/// #2026 / SCR-D7-NEW2-01 — the outer REFR's own VMAD is a property of
/// that single REFR, not of each synthetic child a SCOL/PKIN expansion
/// fans it out into. Only the first synthetic child (`synth_idx == 0`)
/// gets it; the rest get `None`, so a VMAD-scripted SCOL/PKIN's behavior
/// (including the `OnCellLoadEvent` that follows a successful attach)
/// instantiates once per REFR, not once per decorative piece.
///
/// Extracted from the spawn loop so the gating is unit-testable without
/// the full Vulkan spawn path — mirrors `stamp_visible_when_distant`
/// just above.
pub(super) fn refr_script_instance_for_synth_child(
    synth_idx: usize,
    script_instance: Option<&esm::records::script_instance::ScriptInstanceData>,
) -> Option<&esm::records::script_instance::ScriptInstanceData> {
    if synth_idx == 0 {
        script_instance
    } else {
        None
    }
}
