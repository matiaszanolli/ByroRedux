//! Per-REFR ECS component attach helpers — attach-points / child-attach
//! connections, trigger volumes, script fragments, and light flicker. Split
//! out of the original `cell_loader/references.rs` (#1877).

//! Per-cell reference loading: walk PlacedRefs, expand PKIN/SCOL
//! containers, parse NIFs/SPTs through the registry cache, and dispatch
//! to `spawn_placed_instances` for actual entity creation.
//!
//! The bulk of cell load time lives here — parsing NIFs (cache miss
//! path), expanding container placements, resolving base records,
//! and committing the per-cell NifImportRegistry deltas.

use byroredux_core::ecs::{LightFlicker, World};
use byroredux_core::math::{Quat, Vec3};
use byroredux_plugin::esm;

use crate::cell_loader::enabled::ScriptsAwaitingLoad;

/// Intern an [`ImportedAttachPoint`] list into the `AttachPoints` ECS
/// component (#985 / #1594). Attach-point names + parent-bone tags become
/// `FixedString` handles so the equip-time `AttachPoints::find` lookup is an
/// integer compare. Transforms arrive already Y-up from the extractor.
pub(crate) fn attach_points_component(
    imported: &[byroredux_nif::import::ImportedAttachPoint],
    pool: &mut byroredux_core::string::StringPool,
) -> byroredux_core::ecs::components::AttachPoints {
    use byroredux_core::ecs::components::{AttachPoint, AttachPoints};
    AttachPoints {
        points: imported
            .iter()
            .map(|p| AttachPoint {
                name: pool.intern(p.name.as_str()),
                // Empty `parent` → anchored on the host mesh root, not a bone.
                parent_bone: (!p.parent.is_empty()).then(|| pool.intern(p.parent.as_str())),
                translation: p.translation,
                rotation: p.rotation,
                scale: p.scale,
            })
            .collect(),
    }
}

/// Map an [`ImportedFurnitureMarker`] list into the `Furniture` ECS
/// component (M41.5 Phase B). Pure data — no string interning: offsets
/// arrive already Y-up from the extractor; heading is kept in Gamebryo
/// source space (see `FurnitureMarker` docs). Caller guarantees a
/// non-empty slice (a marker-less furniture attaches no component).
///
/// The sole translate-boundary site that resolves each marker's
/// [`FurnitureMarkerKind`] from the raw `AnimationType` (#2010 /
/// NIFAL-D4-01) — gameplay consumers (`systems::sandbox::is_sit_marker`)
/// read the already-resolved `kind` instead of re-deriving an era
/// discriminant from `heading_z_radians`'s presence.
pub(crate) fn furniture_component(
    imported: &[byroredux_nif::import::ImportedFurnitureMarker],
) -> byroredux_core::ecs::components::Furniture {
    use byroredux_core::ecs::components::{Furniture, FurnitureMarker, FurnitureMarkerKind};
    Furniture {
        markers: imported
            .iter()
            .map(|m| FurnitureMarker {
                local_offset: m.offset,
                heading_z_radians: m.heading_z_radians,
                animation_type: m.animation_type,
                kind: match m.animation_type {
                    2 => FurnitureMarkerKind::Sleep,
                    // AIP-SEAT-001: nif.xml documents 4 as the lean `AnimationType`, and the two vanilla lean
                    // markers (`railleanmarker.nif`, `wallleanmarker.nif`) author it; no vanilla marker
                    // authors 3 (census over Skyrim's Meshes0 / Meshes1 archives).
                    4 => FurnitureMarkerKind::Lean,
                    // AIP-SEAT-002: a legacy work station or child's place at a bar.
                    byroredux_nif::import::ANIMATION_TYPE_OTHER => FurnitureMarkerKind::Other,
                    // 1 = explicit Skyrim+ Sit (3 is undocumented and unused: the Sit default); 0 = a legacy (Oblivion/FO3/FNV)
                    // marker the importer read as a seat (beds arrive as 2, the wall lean as 4).
                    _ => FurnitureMarkerKind::Sit,
                },
            })
            .collect(),
    }
}

/// AIP-SEAT-007 — stamp the furniture positions a Fallout 4 / Starfield `FURN` record authors on its `SNAM`
/// (resolved to kinds by `EsmIndex::authored_furniture`). The record is the authority on these two games, so its
/// markers replace whatever the mesh's `BSFurnitureMarker` lifted into `stamp_attach_components` (19 Fallout 4
/// meshes carry one, every position with `AnimationType` 0); a base that authors none, or is no seat, bed or lean,
/// keeps the mesh's. A bed whose keywords name a mattress also gets its [`SleepSurface`](byroredux_core::ecs::components::SleepSurface).
pub(crate) fn stamp_authored_furniture(
    world: &mut World,
    entity: byroredux_core::ecs::storage::EntityId,
    base: u32,
    index: &esm::records::EsmIndex,
) {
    if let Some(furniture) = index.authored_furniture(base) {
        world.insert(entity, furniture);
    }
    // The bed's mattress, which picks the lying-down clip its sleepers play (`seat_clip`).
    if let Some(surface) = index.authored_sleep_surface(base) {
        world.insert(entity, surface);
    }
}

/// Intern an [`ImportedChildAttachConnections`] into the
/// `ChildAttachConnections` ECS component (#985 / #1594).
pub(crate) fn child_attach_connections_component(
    imported: &byroredux_nif::import::ImportedChildAttachConnections,
    pool: &mut byroredux_core::string::StringPool,
) -> byroredux_core::ecs::components::ChildAttachConnections {
    byroredux_core::ecs::components::ChildAttachConnections {
        connect_names: imported
            .point_names
            .iter()
            .map(|n| pool.intern(n.as_str()))
            .collect(),
        skinned: imported.skinned,
    }
}

/// M47.0 Phase 3b — attach script-state components to a freshly-spawned
/// REFR's placement root. Three-stage lookup:
///
/// 1. `EsmIndex::base_record_script(base_form_id)` → SCPT form_id (or
///    `None` if the base record has no script).
/// 2. `EsmIndex.scripts.get(&script_form_id)` → `ScriptRecord` (or
///    `None` if the cross-ref dangled — a real data issue, but
///    survivable; logged at debug).
/// 3. `ScriptRegistry.lookup(&script.editor_id)` → spawn fn (or
///    `None` if M47.0 doesn't yet ship a handler for this script —
///    by far the most common miss path, ~1 256 / 1 257 vanilla FO3
///    scripts unregistered as of Phase 2).
///
/// Fall-through on every `None` is silent — see Phase 2 contract: M47.0
/// only ships hand-translated equivalents for ~5 R5-prototype scripts;
/// every other SCPT in vanilla content correctly reaches a "no spawner
/// registered" leaf and contributes nothing observable.
///
/// The function takes `&mut World` because the spawner mutates it (each
/// spawner does `query_mut::<…>().insert(entity, …)`). The
/// `ScriptRegistry` resource borrow is scoped tightly so the spawner
/// can re-borrow World freely.
/// Build a world-space [`TriggerVolume`](byroredux_scripting::TriggerVolume)
/// from a REFR's `XPRM` primitive + placement. `None` for non-containment
/// shapes (line / portal / plane).
///
/// `XPRM` bounds are Bethesda **z-up half-extents** — the Creation Kit
/// Primitive convention, consistent with `bhkBoxShape::aabb_half_extents`
/// and the `XMBO` half-extent bound. Permute to engine y-up (the position
/// swap is `[x, z, -y]`; extents are magnitudes, so the sign drops) and
/// bake the REFR scale in, since the volume is stored in world space. For
/// a sphere, `bounds[0]` is the radius (carried in `half_extents.x`).
pub(super) fn trigger_volume_from_primitive(
    prim: &esm::cell::PrimitiveBounds,
    center: Vec3,
    rotation: Quat,
    scale: f32,
) -> Option<byroredux_scripting::TriggerVolume> {
    use byroredux_scripting::{TriggerShape, TriggerVolume};
    let shape = match prim.shape_type {
        1 => TriggerShape::Box,
        3 => TriggerShape::Sphere,
        _ => return None,
    };
    let half_extents = Vec3::new(
        prim.bounds[0].abs() * scale,
        prim.bounds[2].abs() * scale,
        prim.bounds[1].abs() * scale,
    );
    Some(TriggerVolume {
        center,
        half_extents,
        rotation,
        shape,
        // SCR-D6-NEW-02 / #1817 — `None`, not `false`. `false` is
        // indistinguishable from "known outside, primed" to
        // `trigger_detection_system`; a player who loads already
        // standing inside this volume would see a spurious
        // `OnTriggerEnterEvent` on frame 1. `None` lets the detection
        // system's first tick seed the real state silently instead.
        occupant_inside: None,
    })
}

/// Build a world-space [`TriggerVolume`](byroredux_scripting::TriggerVolume) from the box a trigger
/// zone's model authors as a Havok phantom (`collision::extract_phantom_bounds`: `(min, max)` in
/// NIF-root engine Y-up space), placed at `position` with `rotation` and `scale`. This is how Oblivion
/// authors its trigger zones (`meshes\Dungeons\Misc\Triggers\TrigZone*.NIF`: a
/// `bhkSimpleShapePhantom` over a `bhkBoxShape`, with no `XPRM` on the reference). The box is
/// oriented with the placement, centred on its own centre. `None` for a non-finite or empty box.
pub(super) fn trigger_volume_from_phantom(
    (min, max): ([f32; 3], [f32; 3]),
    position: Vec3,
    rotation: Quat,
    scale: f32,
) -> Option<byroredux_scripting::TriggerVolume> {
    let (min, max) = (Vec3::from_array(min), Vec3::from_array(max));
    let half_extents = (max - min) * 0.5 * scale.abs();
    if !(min.is_finite() && max.is_finite()) || half_extents.min_element() <= 0.0 {
        return None;
    }
    let centre = position + rotation * ((min + max) * 0.5 * scale);
    Some(byroredux_scripting::TriggerVolume {
        center: centre,
        half_extents,
        rotation,
        shape: byroredux_scripting::TriggerShape::Box,
        // Seeded by the first detection tick, as for an `XPRM` volume (#1817).
        occupant_inside: None,
    })
}

pub(super) fn attach_model_trigger(
    world: &mut World,
    entity: byroredux_core::ecs::EntityId,
    reference: u32,
    volume: byroredux_scripting::TriggerVolume,
) -> bool {
    use byroredux_scripting::{ModelPhantomTrigger, PapyrusReferenceScripts, TriggerVolume};

    if world.has::<TriggerVolume>(entity) {
        return false;
    }
    if !byroredux_scripting::obscript_objects::has_trigger_block(world, entity)
        && !world.get::<PapyrusReferenceScripts>(entity).is_some_and(|scripts| scripts.handles("OnTriggerEnter"))
    {
        return false;
    }
    log::debug!(
        "model trigger {entity} on ref {reference:08X} at {:?}, half-extents {:?}",
        volume.center, volume.half_extents,
    );
    world.insert(entity, volume);
    world.insert(entity, ModelPhantomTrigger);
    true
}

/// Returns `true` when canonical behavior attached (either per-game arm
/// recognized the script) — the cell loader counts these for its summary.
///
/// `has_3d` is whether the entity stands for a reference that spawned real 3D
/// into the loaded cell. Papyrus `OnLoad` / `OnCellLoad` are sent only then, so
/// an identity-only entity (a `placement_disabled` body, a logical-actor or
/// scene stub whose home cell is not loaded, a marker or missing-mesh
/// fallback) gets [`OnInitEvent`](byroredux_scripting::OnInitEvent) alone and
/// its `OnInit` still runs; the `OnCellLoadEvent` follows when its real 3D
/// spawns (#5997).
pub(super) fn attach_script_for_refr(
    world: &mut byroredux_core::ecs::world::World,
    entity: byroredux_core::ecs::EntityId,
    base_form_id: u32,
    index: &esm::records::EsmIndex,
    refr_script_instance: Option<&esm::records::script_instance::ScriptInstanceData>,
    has_3d: bool,
) -> bool {
    // #7465 — a root the enable edge is filling attached its scripts when it
    // loaded disabled. Attaching again would give it a second copy of every VM
    // and provider handler and reset recognized behaviour; all it is owed is the
    // load event.
    if crate::cell_loader::enabled::is_realizing_root(world, entity) {
        if has_3d && world.remove::<ScriptsAwaitingLoad>(entity).is_some() {
            send_cell_load_event(world, entity);
        }
        return false;
    }
    // Two mutually-exclusive per-game attach paths converge here. A
    // record carries either a pre-Skyrim `SCRI` → SCPT (Obscript, the
    // M47.0 registry path) or a Skyrim+ `VMAD` inline Papyrus block (the
    // M47.2 decompile path), never both in vanilla content. Run both —
    // each no-ops for the wrong era — and emit one `OnCellLoadEvent` if
    // either attached canonical behavior. `refr_script_instance` carries
    // the placed reference's OWN VMAD (#1737), attached additively with
    // the base record's by `attach_vmad_scripts`.
    let mut attached = attach_scpt_script(world, entity, base_form_id, index);
    attached |= attach_vmad_scripts(world, entity, base_form_id, index, refr_script_instance);

    if attached {
        // #6071 — the state an earlier visit left, over the authored
        // defaults both arms just stamped, before the `OnLoad` below runs.
        crate::cell_loader::reference_state::restore_script_state(world, entity);
        // M47.0 Phase 5 — emit OnCellLoadEvent on the freshly-attached
        // entity so the script's first-tick init hook fires on the same
        // frame the cell loads. Mirrors Papyrus `OnLoad` semantics. The
        // marker is drained by `event_cleanup_system` at end-of-frame,
        // so each script sees exactly one OnCellLoad per cell entry.
        if has_3d {
            send_cell_load_event(world, entity);
        } else {
            if let Some(mut q) = world.query_mut::<byroredux_scripting::OnInitEvent>() {
                q.insert(entity, byroredux_scripting::OnInitEvent);
            }
            world.insert(entity, ScriptsAwaitingLoad);
        }
    }
    attached
}

fn send_cell_load_event(world: &mut byroredux_core::ecs::world::World, entity: byroredux_core::ecs::EntityId) {
    if let Some(mut q) = world.query_mut::<byroredux_scripting::OnCellLoadEvent>() {
        q.insert(entity, byroredux_scripting::OnCellLoadEvent);
    }
}

/// #1359 / D6-06a — attach an `Inventory` ECS component to a CONT-based
/// REFR from its typed [`ContainerRecord`](esm::records::ContainerRecord).
/// Container REFRs already spawn a visual mesh via the `statics` lookup
/// (CONT is dual-dispatched into both `index.cells.statics` and
/// `index.containers` at parse time); this closes the gap where the
/// typed record's inventory contents were parsed but never consumed,
/// leaving containers empty in the ECS. Returns `true` when a
/// `ContainerRecord` was found and attached (regardless of whether its
/// `contents` list was empty — an intentionally-empty container is
/// still a container).
///
/// Scope: this wires the DATA layer only. Interaction (loot prompt,
/// opening a container, `open_sound` playback) is a separate
/// interaction-layer milestone — see the issue for the full context.
pub(crate) fn attach_container_inventory(
    world: &mut byroredux_core::ecs::world::World,
    entity: byroredux_core::ecs::EntityId,
    base_form_id: u32,
    index: &esm::records::EsmIndex,
) -> bool {
    let Some(inventory) = authored_container_inventory(world, base_form_id, index) else {
        return false;
    };
    world.insert(entity, inventory);
    crate::cell_loader::reference_state::restore(world, entity);
    true
}

/// What a `CONT` record authors for a container: its `CNTO` list, leveled entries drawn at the
/// player's level (one while no player exists yet). `None` when `base_form_id` is no container. Used
/// when a container's reference loads and when a script resets its inventory.
pub(crate) fn authored_container_inventory(
    world: &byroredux_core::ecs::world::World,
    base_form_id: u32,
    index: &esm::records::EsmIndex,
) -> Option<byroredux_core::ecs::components::Inventory> {
    use byroredux_core::ecs::components::{Inventory, ItemStack};

    let cont = index.containers.get(&base_form_id)?;
    let mut inventory = Inventory::new();
    // Initial loading can precede player spawn. Level one is the bootstrap
    // policy until a live player level exists; subsequent cell loads use it.
    let player = crate::components::PlayerEntity::get(world);
    let level = player
        .and_then(|entity| world.get::<byroredux_core::character::CharacterLevel>(entity))
        .map_or(1, |level| level.level.max(1));
    let mut resolved = Vec::new();
    for entry in &cont.contents {
        // Negative parsed counts are remove-from-inventory deltas, not
        // live state — clamp at runtime per `ItemStack::count` docs
        // (matches the same normalization `npc_spawn/equip.rs` applies to
        // NPC/actor inventories built from the same CNTO entry shape).
        let runtime_count = entry.count.max(0) as u32;
        if runtime_count == 0 {
            continue;
        }
        resolved.clear();
        byroredux_plugin::equip::expand_conditioned_loot(
            entry.item_form_id,
            runtime_count,
            level,
            index,
            entry.condition,
            &|global| byroredux_scripting::globals::live_value(world, global),
            &mut resolved,
        );
        for (form_id, count, condition) in resolved.drain(..) {
            let mut stack = ItemStack::new(form_id, count);
            if let Some(condition) = condition && crate::inventory::conditioned_item(index, form_id) {
                crate::inventory::apply_fallout_condition(world, &mut stack, condition);
            }
            inventory.push(stack);
        }
    }
    Some(inventory)
}

/// The compiled-ObScript dialect a game's scripts parse under — `None` for
/// every game whose bytecode this codebase cannot yet decode (FO3, FO4+).
///
/// #4448 — this is one of two documented consumers that use
/// `CharacterRulesProfile` as a **game-identity oracle**: the script dialect
/// is scripting-layer data, not character-ruleset data, but the profile is
/// the codebase's only FO3-vs-FNV discriminator (both share
/// `GameKind::Fallout3NV` — that is exactly why the profile exists). The
/// profile documents this double duty on itself; `obscript_dialect_for` and
/// its pinning test keep the selection explicit so a future profile
/// restructure flips a test, not the scripting layer silently. The second
/// consumer is `consumables.rs`'s CTDA fn-586 whitelist
/// (`fn586_condition_gate_is_profile_scoped_not_game_scoped`).
pub(crate) fn obscript_dialect_for(
    game: byroredux_plugin::esm::reader::GameKind,
    profile: byroredux_core::character::CharacterRulesProfile,
) -> Option<byroredux_scripting::ObscriptDialect> {
    byroredux_scripting::ObscriptDialect::of_game(game, profile)
}

/// FO3 / FNV / Oblivion path: resolve the base record's `SCRI` form id,
/// translate the conservative engine-native ObScript subset, then optionally
/// layer an existing hand-written M47.0 spawner on top. Returns `true` when
/// either path attached behavior.
fn attach_scpt_script(
    world: &mut byroredux_core::ecs::world::World,
    entity: byroredux_core::ecs::EntityId,
    base_form_id: u32,
    index: &esm::records::EsmIndex,
) -> bool {
    let Some(script_form_id) = index.base_record_script(base_form_id) else {
        return false;
    };
    let Some(script) = index.scripts.get(&script_form_id) else {
        // SCPT cross-ref dangled. Pre-#443 the SCPT records weren't
        // parsed at all; post-#443 the index is populated, so a miss
        // here is genuinely a broken plugin / parser bug rather than
        // a missing-consumer story.
        log::debug!(
            "M47.0: SCRI {script_form_id:08X} on base {base_form_id:08X} not in index.scripts (dangling cross-ref)",
        );
        return false;
    };
    let dialect = obscript_dialect_for(index.game, index.character_rules);
    let source = script.source.as_deref();
    let report = source
        .map(|source| {
            byroredux_scripting::compatibility::analyze_obscript_compatibility(
                &script.editor_id,
                source,
            )
        })
        .or_else(|| {
            let dialect = dialect?;
            Some(
                byroredux_scripting::compatibility::analyze_obscript_bytecode_compatibility(
                    &script.editor_id,
                    &script.compiled,
                    dialect,
                ),
            )
        });
    if let Some(report) = report {
        let fingerprint =
            byroredux_scripting::compatibility::legacy_script_fingerprint(&script.compiled)
                ^ source.map_or(0, |source| {
                    byroredux_scripting::compatibility::legacy_script_fingerprint(source.as_bytes())
                        .rotate_left(1)
                });
        byroredux_scripting::compatibility::record_compatibility_report(
            world,
            fingerprint,
            Some(report),
        );
    }
    // The static load-order translation and the M47.3 bytecode runtime are
    // independent attachments; both are always tried (`|`, not `||`).
    let translated =
        byroredux_scripting::attach_legacy_obscript_program(world, entity, script, dialect)
            | byroredux_scripting::obscript_objects::attach_object_script(
                world,
                entity,
                script_form_id,
            );
    // Scope the registry borrow tightly — the spawn fn that comes back
    // is a function pointer (Copy), so we can drop the borrow before
    // invoking the spawner with `&mut World`.
    let spawn_fn = {
        let Some(registry) = world.try_resource::<byroredux_scripting::ScriptRegistry>() else {
            // Engine init didn't insert the registry — a programming
            // error. Log loudly the first time per process so the
            // misconfiguration surfaces during cell load instead of
            // silently disabling every script in the engine.
            log::error!(
                "M47.0: ScriptRegistry resource missing — \
                 byroredux_scripting::register and ScriptRegistry init \
                 must run before cell load. Script attach disabled."
            );
            return translated;
        };
        registry.lookup(&script.editor_id)
    };
    let Some(spawn_fn) = spawn_fn else {
        // Most common miss path: a real SCPT with no Phase-2 handler.
        // log::trace! so it's available with `--RUST_LOG=trace` for
        // debugging without polluting INFO/DEBUG-level logs (a 1 200-
        // REFR cell load would emit ~1 200 misses).
        log::trace!(
            "M47.0: no spawner registered for SCPT editor_id '{}' (form {:08X})",
            script.editor_id,
            script_form_id,
        );
        return translated;
    };
    spawn_fn(world, entity);
    log::debug!(
        "M47.0: attached script '{}' (SCPT {:08X}) to entity {entity:?} via base {base_form_id:08X}",
        script.editor_id,
        script_form_id,
    );
    true
}

#[cfg(test)]
mod scpt_compatibility_tests {
    use super::*;
    use byroredux_core::character::CharacterRulesProfile;
    use byroredux_plugin::esm::records::{ActiRecord, EsmIndex, ScriptLocalVar, ScriptRecord};
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_scripting::{CompatibilityDisposition, CompatibilityRegistry};

    /// #4448 — the dialect pick is the profile-as-oracle consumer, pinned:
    /// Oblivion → Obse; FNV (profile) → Xnvse; FO3 (same
    /// `GameKind::Fallout3NV`, different profile) → None. The two Fallout
    /// legs prove the discriminator is the profile row, not the broad game
    /// kind, so a profile restructure that stops distinguishing them fails
    /// here instead of silently changing the scripting layer.
    #[test]
    fn obscript_dialect_follows_the_profile_not_the_game_kind() {
        assert_eq!(
            obscript_dialect_for(GameKind::Oblivion, CharacterRulesProfile::OBLIVION),
            Some(byroredux_scripting::ObscriptDialect::Obse)
        );
        assert_eq!(
            obscript_dialect_for(
                GameKind::Fallout3NV,
                CharacterRulesProfile::FALLOUT_NEW_VEGAS
            ),
            Some(byroredux_scripting::ObscriptDialect::Xnvse)
        );
        assert_eq!(
            obscript_dialect_for(GameKind::Fallout3NV, CharacterRulesProfile::FALLOUT3),
            None,
            "FO3 has no compiled-bytecode dialect yet — a future arm here is \
             a deliberate /audit-scripting decision"
        );
        // Non-Fallout kinds never get a Fallout dialect, whatever profile.
        assert_eq!(
            obscript_dialect_for(GameKind::Skyrim, CharacterRulesProfile::SKYRIM),
            None
        );
    }

    #[test]
    fn scpt_source_records_xnvse_probe_before_runtime_attachment() {
        const BASE_FORM_ID: u32 = 0x0100_0001;
        const SCRIPT_FORM_ID: u32 = 0x0100_0002;

        let mut index = EsmIndex::default();
        index.activators.insert(
            BASE_FORM_ID,
            ActiRecord {
                form_id: BASE_FORM_ID,
                script_form_id: SCRIPT_FORM_ID,
                ..Default::default()
            },
        );
        index.scripts.insert(
            SCRIPT_FORM_ID,
            ScriptRecord {
                form_id: SCRIPT_FORM_ID,
                editor_id: "VersionGate".to_owned(),
                source: Some("if GetNVSEVersion >= 6\r\nendif\r\n".to_owned()),
                compiled: vec![0x01, 0x02, 0x03],
                ..Default::default()
            },
        );

        let mut world = World::new();
        world.insert_resource(CompatibilityRegistry::default());
        let entity = world.spawn();

        assert!(!attach_scpt_script(
            &mut world,
            entity,
            BASE_FORM_ID,
            &index
        ));
        let registry = world.resource::<CompatibilityRegistry>();
        assert_eq!(registry.script_count(), 1);
        let summary = registry.summary();
        assert_eq!(summary.len(), 1);
        assert_eq!(summary[0].provider, "xnvse");
        assert_eq!(summary[0].function, "getnvseversion");
        assert_eq!(
            summary[0].compatibility.disposition,
            CompatibilityDisposition::Mapped
        );
        assert_eq!(
            summary[0].compatibility.service,
            Some(byroredux_sdk::service::CONTEXT_SERVICE)
        );
    }

    #[test]
    fn pure_load_order_handler_attaches_without_a_hand_written_spawner() {
        const BASE_FORM_ID: u32 = 0x0100_0003;
        const SCRIPT_FORM_ID: u32 = 0x0100_0004;
        let mut index = EsmIndex::default();
        index.activators.insert(
            BASE_FORM_ID,
            ActiRecord {
                form_id: BASE_FORM_ID,
                script_form_id: SCRIPT_FORM_ID,
                ..Default::default()
            },
        );
        index.scripts.insert(
            SCRIPT_FORM_ID,
            ScriptRecord {
                form_id: SCRIPT_FORM_ID,
                editor_id: "NativeLoadOrderGate".to_owned(),
                source: Some(
                    "begin OnLoad\nset modIndex to GetModIndex \"Companion.esp\"\nend\n".to_owned(),
                ),
                locals: vec![ScriptLocalVar {
                    index: 0,
                    var_type: 2,
                    name: "modIndex".to_owned(),
                }],
                ..Default::default()
            },
        );

        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        let entity = world.spawn();
        assert!(attach_scpt_script(&mut world, entity, BASE_FORM_ID, &index));
        assert!(world.has::<byroredux_scripting::LegacyObscriptProgram>(entity));
        assert!(world.has::<byroredux_scripting::ScriptVariables>(entity));
    }

    /// M47.3 — an `SCRI` object script with bytecode attaches as an executable
    /// instance (the runtime that runs its `GameMode` / `OnLoad` / `OnDeath`
    /// blocks), counts as attached so the reference gets its `OnCellLoadEvent`, and
    /// leaves a script the table does not hold alone.
    #[test]
    fn an_object_script_with_bytecode_attaches_as_an_executable_instance() {
        use byroredux_plugin::esm::records::ScriptType;
        const BASE_FORM_ID: u32 = 0x0100_0021;
        const SCRIPT_FORM_ID: u32 = 0x0100_0022;

        let mut index = EsmIndex::default();
        index.activators.insert(
            BASE_FORM_ID,
            ActiRecord { form_id: BASE_FORM_ID, script_form_id: SCRIPT_FORM_ID, ..Default::default() },
        );
        // `ScriptName`, then `Begin GameMode` .. `End`.
        let compiled = vec![
            0x1d, 0x00, 0x00, 0x00, //
            0x10, 0x00, 0x06, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, //
            0x11, 0x00, 0x00, 0x00,
        ];
        index.scripts.insert(
            SCRIPT_FORM_ID,
            ScriptRecord {
                form_id: SCRIPT_FORM_ID,
                editor_id: "ObjectGameMode".to_owned(),
                script_type: ScriptType::Object,
                compiled,
                ..Default::default()
            },
        );

        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.insert_resource(byroredux_scripting::ScriptRegistry::new());
        let entity = world.spawn();
        assert!(!attach_scpt_script(&mut world, entity, BASE_FORM_ID, &index), "no table yet");
        byroredux_scripting::obscript_objects::install_object_scripts(&mut world, &index.scripts);
        assert!(attach_scpt_script(&mut world, entity, BASE_FORM_ID, &index));
        assert_eq!(
            world.get::<byroredux_scripting::obscript_objects::ObScriptInstance>(entity).map(|i| i.script),
            Some(SCRIPT_FORM_ID)
        );
        assert!(world.has::<byroredux_scripting::ScriptVariables>(entity));
    }

    #[test]
    fn source_less_fnv_scpt_records_compiled_xnvse_probe() {
        const BASE_FORM_ID: u32 = 0x0100_0011;
        const SCRIPT_FORM_ID: u32 = 0x0100_0012;

        let expression = [b'X', 0x00, 0x14, 0x00, 0x00];
        let mut compiled = vec![0x16, 0x00, 0x09, 0x00, 0x00, 0x00, 0x05, 0x00];
        compiled.extend_from_slice(&expression);

        let mut index = EsmIndex {
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        index.activators.insert(
            BASE_FORM_ID,
            ActiRecord {
                form_id: BASE_FORM_ID,
                script_form_id: SCRIPT_FORM_ID,
                ..Default::default()
            },
        );
        index.scripts.insert(
            SCRIPT_FORM_ID,
            ScriptRecord {
                form_id: SCRIPT_FORM_ID,
                editor_id: "CompiledVersionGate".to_owned(),
                source: None,
                compiled,
                ..Default::default()
            },
        );

        let mut world = World::new();
        world.insert_resource(CompatibilityRegistry::default());
        let entity = world.spawn();
        assert!(!attach_scpt_script(
            &mut world,
            entity,
            BASE_FORM_ID,
            &index
        ));

        let registry = world.resource::<CompatibilityRegistry>();
        assert_eq!(registry.script_count(), 1);
        let summary = registry.summary();
        assert_eq!(summary.len(), 1);
        assert_eq!(summary[0].provider, "xnvse");
        assert_eq!(summary[0].function, "getnvseversion");
    }

    #[test]
    fn source_less_fnv_pure_load_order_handler_attaches_natively() {
        const BASE_FORM_ID: u32 = 0x0100_0021;
        const SCRIPT_FORM_ID: u32 = 0x0100_0022;

        let plugin = "Companion.esp";
        let mut arguments = 1u16.to_le_bytes().to_vec();
        arguments.extend_from_slice(&(plugin.len() as u16).to_le_bytes());
        arguments.extend_from_slice(plugin.as_bytes());
        let mut expression = vec![b'X', 0xaf, 0x14];
        expression.extend_from_slice(&(arguments.len() as u16).to_le_bytes());
        expression.extend_from_slice(&arguments);
        let mut set_payload = vec![b's', 1, 0];
        set_payload.extend_from_slice(&(expression.len() as u16).to_le_bytes());
        set_payload.extend_from_slice(&expression);
        let mut compiled = vec![0x10, 0, 6, 0, 21, 0, 0, 0, 0, 0];
        compiled.extend_from_slice(&[0x15, 0]);
        compiled.extend_from_slice(&(set_payload.len() as u16).to_le_bytes());
        compiled.extend_from_slice(&set_payload);
        compiled.extend_from_slice(&[0x11, 0, 0, 0]);

        let mut index = EsmIndex {
            character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
            ..Default::default()
        };
        index.activators.insert(
            BASE_FORM_ID,
            ActiRecord {
                form_id: BASE_FORM_ID,
                script_form_id: SCRIPT_FORM_ID,
                ..Default::default()
            },
        );
        index.scripts.insert(
            SCRIPT_FORM_ID,
            ScriptRecord {
                form_id: SCRIPT_FORM_ID,
                editor_id: "CompiledNativeLoadOrderGate".to_owned(),
                source: None,
                compiled,
                locals: vec![ScriptLocalVar {
                    index: 1,
                    var_type: 2,
                    name: "modIndex".to_owned(),
                }],
                ..Default::default()
            },
        );

        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        let entity = world.spawn();
        assert!(attach_scpt_script(&mut world, entity, BASE_FORM_ID, &index));
        assert!(world.has::<byroredux_scripting::LegacyObscriptProgram>(entity));
    }

    #[test]
    fn source_less_fo3_scpt_does_not_apply_xnvse_opcode_table() {
        const BASE_FORM_ID: u32 = 0x0100_0021;
        const SCRIPT_FORM_ID: u32 = 0x0100_0022;

        let mut index = EsmIndex {
            character_rules: CharacterRulesProfile::FALLOUT3,
            ..Default::default()
        };
        index.activators.insert(
            BASE_FORM_ID,
            ActiRecord {
                form_id: BASE_FORM_ID,
                script_form_id: SCRIPT_FORM_ID,
                ..Default::default()
            },
        );
        index.scripts.insert(
            SCRIPT_FORM_ID,
            ScriptRecord {
                form_id: SCRIPT_FORM_ID,
                editor_id: "Fo3UnknownOpcode".to_owned(),
                source: None,
                compiled: vec![0x00, 0x14, 0x00, 0x00],
                ..Default::default()
            },
        );

        let mut world = World::new();
        world.insert_resource(CompatibilityRegistry::default());
        let entity = world.spawn();
        assert!(!attach_scpt_script(
            &mut world,
            entity,
            BASE_FORM_ID,
            &index
        ));
        assert_eq!(world.resource::<CompatibilityRegistry>().script_count(), 0);
    }

    #[test]
    #[ignore = "requires installed Fallout New Vegas and Oblivion masters"]
    fn installed_legacy_masters_have_structurally_valid_scda() {
        let fixtures = [
            (
                "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data/FalloutNV.esm",
                byroredux_scripting::ObscriptDialect::Xnvse,
            ),
            (
                "/mnt/data/SteamLibrary/steamapps/common/Oblivion/Data/Oblivion.esm",
                byroredux_scripting::ObscriptDialect::Obse,
            ),
        ];
        for (path, dialect) in fixtures {
            let data = std::fs::read(path).expect("installed legacy master");
            let index = esm::parse_esm(&data).expect("parse legacy master");
            let compiled_scripts: Vec<_> = index
                .scripts
                .values()
                .filter(|script| !script.compiled.is_empty())
                .collect();
            assert!(
                !compiled_scripts.is_empty(),
                "{path} has no compiled SCPT data"
            );
            let malformed: Vec<_> = compiled_scripts
                .iter()
                .filter_map(|script| {
                    let decoded =
                        byroredux_scripting::decode_extender_calls(&script.compiled, dialect);
                    (!decoded.diagnostics.is_empty())
                        .then_some((&script.editor_id, decoded.diagnostics))
                })
                .collect();
            assert!(
                malformed.is_empty(),
                "{path} contained malformed SCDA: {malformed:?}"
            );
            for script in compiled_scripts {
                // The pure-handler lowerer must remain total over hostile or
                // merely unsupported real bytecode. Vanilla masters contain
                // no supported extender assignments, so a clean decline is
                // the expected result throughout this installed corpus.
                assert!(
                    byroredux_scripting::compile_legacy_obscript_bytecode_program(script, dialect)
                        .is_none(),
                    "{path} unexpectedly lowered vanilla script {}",
                    script.editor_id
                );
            }
        }
    }
}

/// Skyrim+ path: for each script named in the record's `VMAD`, fetch its
/// compiled `.pex` from the script archive, decompile it, and run it
/// through the recognizer chain
/// ([`byroredux_scripting::translate_pex`]). A recognized script inserts
/// its canonical ECS behavior; an unrecognized or missing one is a
/// silent miss. Returns `true` when at least one script was recognized.
///
/// Two VMAD sources are processed **additively** (SCR-D7-01 / #1737):
/// `refr_script_instance` is the placed reference's OWN `VMAD` (Skyrim+
/// objectReference override scripts — a uniquely-scripted lever / quest
/// item / activator), and the base record's `VMAD` is looked up from
/// `index`. Both are attached, mirroring Bethesda's additive
/// objectReference semantics; on a name collision the REFR's script wins
/// (it is processed first and the base copy is skipped), so a placement
/// can override a base script's binding without dropping the rest.
///
/// `owning_quest` is `None` here: base-record-attached scripts (lever,
/// door, trap activators; scripted containers / NPCs) bind their quest
/// through a VMAD `Quest` property, not an alias. Alias-attached scripts
/// (which need the owning quest id) flow through the quest-alias attach
/// path, not this one.
pub(super) fn attach_vmad_scripts(
    world: &mut byroredux_core::ecs::world::World,
    entity: byroredux_core::ecs::EntityId,
    base_form_id: u32,
    index: &esm::records::EsmIndex,
    refr_script_instance: Option<&esm::records::script_instance::ScriptInstanceData>,
) -> bool {
    // Fast-out before any per-REFR work when no `--scripts-bsa` was
    // supplied (the common case for mesh-only / FO3-FNV launches): no
    // archive means every `.pex` lookup would miss anyway.
    let have_archive = world
        .try_resource::<crate::asset_provider::ScriptProvider>()
        .is_some_and(|p| !p.is_empty());
    if !have_archive {
        return false;
    }
    let base_script_instance = index.base_record_script_instance(base_form_id);
    let template_script_instance = use_script_template_instance(index, base_form_id);
    // Nothing to attach if neither the REFR, its base record nor (#4137) the
    // base's Use-Script template carries a VMAD. Pre-#1737 this returned on
    // the base lookup alone, so a REFR with its own override VMAD over a
    // script-less base attached nothing.
    if base_script_instance.is_none() && refr_script_instance.is_none() && template_script_instance.is_none() {
        return false;
    }
    let game = index.game;
    let mut any = false;
    let scripts = dedup_vmad_scripts(refr_script_instance, base_script_instance, template_script_instance);
    for (script_instance, script) in scripts {
        // #5999 — extraction, parse, preflight and decompile are per SCRIPT,
        // not per reference: the cache holds the decompiled AST and only the
        // per-reference lowering / recognition below repeats.
        let Some(resolved) = crate::asset_provider::decompiled_pex(world, &script.name) else {
            log::trace!(
                "M47.2: .pex '{}' not in script archive (base {base_form_id:08X})",
                script.name,
            );
            continue;
        };
        // `script_instance` borrows `index` / the placed ref (not
        // `world`), so it stays valid across the `&mut World` spawn.
        // #3939 — `servable_catalog`, not `catalog`: lowering a provider
        // program against aliases no live callback can serve produces a
        // handler that is attached and then never dispatched. Sibling of the
        // quest/scene fragment seams in `asset_provider/script.rs`, where the
        // same inconsistency is worse (a dropped barrier strands its tail
        // mid-fragment).
        let providers = world
            .try_resource::<byroredux_scripting::PapyrusProviderRuntime>()
            .map(|runtime| runtime.servable_catalog())
            .unwrap_or_default();
        let translation = byroredux_scripting::translate_decompiled_with_providers(
            &resolved.decompiled,
            game,
            Some(&script_instance),
            None,
            &providers,
        );
        if let Some(error) = translation.provider_error {
            log::warn!(
                "M47.2: rejected provider handler in .pex '{}' on base {base_form_id:08X}: {error:?}",
                script.name,
            );
        }
        let provider_attached = translation.provider_program.is_some();
        if let Some(program) = translation.provider_program {
            log::debug!(
                "M47.2: attached engine-native provider calls from .pex '{}' on base {base_form_id:08X} → entity {entity:?}",
                script.name,
            );
            byroredux_scripting::attach_owned_papyrus_provider_program(
                world,
                entity,
                program,
                resolved.principal.clone(),
            );
            any = true;
        }
        match translation.recognized {
            Some(recognized) => {
                log::debug!(
                    "M47.2: recognized '{}' from .pex '{}' on base {base_form_id:08X} → entity {entity:?}",
                    recognized.archetype,
                    script.name,
                );
                (recognized.spawn)(world, entity);
                any = true;
            }
            // No recognizer models it: the Papyrus VM runs it, when it can
            // run every event handler the script has.
            None if !provider_attached
                && crate::asset_provider::attach_vm_reference_script(world, entity, &script) =>
            {
                log::debug!(
                    "M47.2: the Papyrus VM runs .pex '{}' on base {base_form_id:08X} → entity {entity:?}",
                    script.name,
                );
                any = true;
            }
            None => {
                log::trace!(
                    "M47.2: .pex '{}' decompiled but unrecognized (base {base_form_id:08X})",
                    script.name,
                );
            }
        }
    }
    any
}

/// #4137 — the `VMAD` of the Use-Script template an actor of `base_form_id`
/// runs beside its own: the base's [`scripts_terminal`] when the base is a
/// Skyrim `NPC_` that sets "Use Script" and the chain ends on another record.
/// Skyrim only: the rule (own scripts plus the template's) is measured from
/// Skyrim SE saves; FO4's per-flag templates and the FO3 / FNV single `SCRI`
/// are not measured, so they keep the actor's own scripts alone.
///
/// [`scripts_terminal`]: byroredux_plugin::equip::scripts_terminal
pub(super) fn use_script_template_instance(
    index: &esm::records::EsmIndex,
    base_form_id: u32,
) -> Option<&esm::records::script_instance::ScriptInstanceData> {
    if index.game != esm::reader::GameKind::Skyrim {
        return None;
    }
    let shell = index.npcs.get(&base_form_id)?;
    if shell.template_flags & byroredux_plugin::equip::TEMPLATE_FLAG_USE_SCRIPT == 0 {
        return None;
    }
    let terminal = byroredux_plugin::equip::scripts_terminal(shell, index);
    (terminal.form_id != shell.form_id).then_some(terminal.script_instance.as_ref()).flatten()
}

/// Case-insensitively deduplicate the REFR-own, base-record and (#4137)
/// Use-Script template VMAD script lists, in that order, so the REFR's
/// copy wins over the base's and the base's over the template's (Papyrus identifiers
/// are case-insensitive — as honored everywhere else in this codebase:
/// `eq_ignore_ascii_case` name comparisons, the `.pex` path normaliser,
/// `translate/tables.rs` — so the dedup key is lowercased rather than the
/// raw byte string, #1769 / D7-NEW-01). Each surviving [`ScriptInstance`]
/// is paired with its owning [`ScriptInstanceData`] (needed downstream for
/// VMAD property resolution).
pub(super) fn dedup_vmad_scripts(
    refr_script_instance: Option<&esm::records::script_instance::ScriptInstanceData>,
    base_script_instance: Option<&esm::records::script_instance::ScriptInstanceData>,
    template_script_instance: Option<&esm::records::script_instance::ScriptInstanceData>,
) -> Vec<(
    esm::records::script_instance::ScriptInstanceData,
    esm::records::script_instance::ScriptInstance,
)> {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (is_refr, script_instance) in
        [(true, refr_script_instance), (false, base_script_instance), (false, template_script_instance)]
            .into_iter()
        .filter_map(|(is_refr, instance)| Some((is_refr, instance?)))
    {
        for script in &script_instance.scripts {
            if !seen.insert(script.name.to_ascii_lowercase()) {
                continue;
            }
            // A script the reference lists keeps its own property values and
            // inherits the rest from the base record's copy of it: a reference's
            // VMAD names only what it edits (Skyrim.esm's `DartTrap` ports list the
            // script with no properties, the weapons and sound sit on the base).
            let mut merged = script.clone();
            if is_refr {
                // The copy it edits: the base record's, else (#4137) the template's.
                let base_copy = base_script_instance
                    .into_iter()
                    .chain(template_script_instance)
                    .flat_map(|base| base.scripts.iter())
                    .find(|candidate| candidate.name.eq_ignore_ascii_case(&script.name));
                for property in base_copy.into_iter().flat_map(|base| base.properties.iter()) {
                    if !merged.properties.iter().any(|own| own.name.eq_ignore_ascii_case(&property.name)) {
                        merged.properties.push(property.clone());
                    }
                }
            }
            let mut data = script_instance.clone();
            if let Some(slot) = data.scripts.iter_mut().find(|candidate| candidate.name == script.name) {
                *slot = merged.clone();
            }
            out.push((data, merged));
        }
    }
    out
}

/// Phase 17 — attach a [`LightFlicker`] component when the light's
/// FNAM flags request flicker / pulse animation. No-op for static
/// lights (the common case for sun proxies, exterior fill, mage
/// spells), so the per-frame `animate_lights_system` iterates only
/// the candle / torch / chandelier slice via sparse-set membership.
///
/// `base_translation` is the entity's **local** translation — captured
/// from `ref_pos` only where the flickered entity is an unparented root
/// (the `synth_child.rs` callers); `mesh_instance.rs` passes the light
/// child's own `Transform` (c1a99c25e). The animator restores this
/// un-jittered local position each frame and the movement amplitude
/// doesn't accumulate.
///
/// Seeds `phase_offset_secs` — and through it the flicker noise
/// (`light_anim::flicker_intensity`) — from `seed_position`, the light's
/// world-space position, so a room full of identical candles doesn't
/// flicker in lockstep. The seed is a property of the placed light, not of
/// spawn order: it used to be the `EntityId`, so any entity spawned earlier
/// in boot (#6657's scratch weapon subject) re-seeded every flickering light
/// and moved every lit scene's image (#7091, M-LIGHT A11).
pub(crate) fn attach_light_flicker_if_needed(
    world: &mut World,
    entity: byroredux_core::ecs::EntityId,
    ld: &byroredux_plugin::esm::cell::LightData,
    base_translation: byroredux_core::math::Vec3,
    seed_position: byroredux_core::math::Vec3,
    animation_flags: u32,
) {
    if animation_flags == 0 {
        return;
    }
    // Pre-Skyrim (Oblivion/FO3/FNV) LIGH DATA is a distinct 32-byte
    // layout that authors no flicker parameters at all (#2478 /
    // REN-D22-03) — `period_secs`/`intensity_amplitude` read as 0.0
    // for those records. Fall back to Skyrim's vanilla candle FNAM
    // defaults (0.5 s period, ±25% intensity swing — see
    // `light_anim::FLICKER_INTENSITY_DAMPING`'s doc) so an authored
    // Flicker/Pulse *bit* still visibly animates on those games
    // instead of attaching a `LightFlicker` that can never produce
    // any modulation.
    let period_secs = if ld.period_secs > 0.0 {
        ld.period_secs
    } else {
        0.5
    };
    let intensity_amplitude = if ld.intensity_amplitude > 0.0 {
        ld.intensity_amplitude
    } else {
        0.25
    };
    // Position-derived phase offset in [0, period). The wrap-around
    // is automatic because the animator computes `phase = (t +
    // phase_offset) / period` mod 1. Cheap, deterministic, no RNG.
    let phase_offset_secs =
        (light_position_seed(seed_position) as f32 / u32::MAX as f32) * period_secs;
    world.insert(
        entity,
        LightFlicker {
            animation_flags,
            period_secs,
            intensity_amplitude,
            movement_amplitude: ld.movement_amplitude,
            base_translation: [base_translation.x, base_translation.y, base_translation.z],
            phase_offset_secs,
        },
    );
}

/// A well-mixed `u32` from a light's world-space position: the per-light
/// animation seed. Bit-exact positions give the same seed on every run and
/// after any change to how many entities spawn first; two lights share a
/// seed only if they share a position.
fn light_position_seed(position: byroredux_core::math::Vec3) -> u32 {
    let mut h = position.x.to_bits();
    h = h.wrapping_mul(0x9E37_79B1) ^ position.y.to_bits();
    h = h.wrapping_mul(0x85EB_CA77) ^ position.z.to_bits();
    // murmur3 finaliser
    h ^= h >> 16;
    h = h.wrapping_mul(0x85EB_CA6B);
    h ^= h >> 13;
    h = h.wrapping_mul(0xC2B2_AE35);
    h ^ (h >> 16)
}

#[cfg(test)]
mod light_position_seed_tests {
    use super::light_position_seed;
    use byroredux_core::math::Vec3;

    #[test]
    fn seed_depends_on_position_only() {
        let a = Vec3::new(1024.0, -96.5, 12.25);
        assert_eq!(light_position_seed(a), light_position_seed(a));
        // Neighbouring candles (one unit apart on any axis) get distinct seeds.
        for d in [Vec3::X, Vec3::Y, Vec3::Z] {
            assert_ne!(light_position_seed(a), light_position_seed(a + d));
        }
    }
}

#[cfg(test)]
mod dedup_vmad_scripts_tests {
    use super::*;

    fn instance(scripts: &[&str]) -> esm::records::script_instance::ScriptInstanceData {
        esm::records::script_instance::ScriptInstanceData {
            version: 5,
            object_format: 2,
            scripts: scripts
                .iter()
                .map(|name| esm::records::script_instance::ScriptInstance {
                    name: name.to_string(),
                    status: 0,
                    properties: Vec::new(),
                })
                .collect(),
        }
    }

    /// #1769 / D7-NEW-01 — Papyrus identifiers are case-insensitive, so a
    /// REFR VMAD naming `MyScript` and the base record naming `myscript`
    /// are the *same* script; the base copy must be skipped (REFR wins),
    /// not attached a second time under the old case-sensitive `HashSet<&str>`.
    #[test]
    fn refr_and_base_names_differing_only_by_case_collapse_to_one_attach() {
        let refr = instance(&["MyScript"]);
        let base = instance(&["myscript"]);

        let out = dedup_vmad_scripts(Some(&refr), Some(&base), None);

        assert_eq!(
            out.len(),
            1,
            "case-insensitive collision must yield exactly one attach"
        );
        assert_eq!(
            out[0].1.name, "MyScript",
            "the REFR-own copy must win the collision"
        );
    }

    /// A reference that lists a script with fewer properties than the base record's
    /// copy keeps its own values and inherits the rest (`DartTrap` ports).
    #[test]
    fn a_reference_inherits_the_base_copys_properties_it_does_not_set() {
        use esm::records::script_instance::{PropertyValue, ScriptProperty};
        let property = |name: &str, value: i32| ScriptProperty {
            name: name.into(),
            status: 1,
            value: PropertyValue::Int32(value),
        };
        let mut refr = instance(&["DartTrap"]);
        refr.scripts[0].properties = vec![property("NumShots", 3)];
        let mut base = instance(&["DartTrap"]);
        base.scripts[0].properties = vec![property("numshots", 20), property("LvlThreshold1", 10)];

        let out = dedup_vmad_scripts(Some(&refr), Some(&base), None);

        assert_eq!(out.len(), 1);
        let names: Vec<_> = out[0].1.properties.iter().map(|p| (p.name.as_str(), &p.value)).collect();
        assert_eq!(names.len(), 2, "NumShots once (the reference's), LvlThreshold1 inherited");
        assert!(matches!(out[0].1.properties[0].value, PropertyValue::Int32(3)), "the reference wins");
        assert_eq!(out[0].0.scripts[0].properties.len(), 2, "the data the VM resolves from carries the merge");
    }

    /// Distinct names (even case-insensitively) both survive, REFR-first.
    #[test]
    fn distinct_names_from_both_sources_all_survive() {
        let refr = instance(&["RefrOnlyScript"]);
        let base = instance(&["BaseOnlyScript"]);

        let out = dedup_vmad_scripts(Some(&refr), Some(&base), None);

        assert_eq!(out.len(), 2);
        assert_eq!(out[0].1.name, "RefrOnlyScript");
        assert_eq!(out[1].1.name, "BaseOnlyScript");
    }

    /// #4137 — an actor with "Use Script" runs its own scripts and its template's (measured from Skyrim SE saves:
    /// MQ304Alduin runs its own `fxalduinscript` and its template's dragon scripts). A name both carry attaches
    /// once, the actor's own copy; a reference editing a script only the template carries inherits the template
    /// copy's other properties.
    #[test]
    fn use_script_attaches_the_actors_own_scripts_and_its_templates() {
        use esm::records::script_instance::{PropertyValue, ScriptProperty};
        let own = instance(&["FXAlduinScript", "SharedScript"]);
        let mut template = instance(&["DragonActorScript", "sharedscript", "MGRitual05DragonScript"]);
        template.scripts[0].properties =
            vec![ScriptProperty { name: "Speed".into(), status: 1, value: PropertyValue::Int32(4) }];
        let mut refr = instance(&["dragonactorscript"]);
        refr.scripts[0].properties =
            vec![ScriptProperty { name: "Health".into(), status: 1, value: PropertyValue::Int32(9) }];

        let out = dedup_vmad_scripts(Some(&refr), Some(&own), Some(&template));

        let names: Vec<&str> = out.iter().map(|(_, script)| script.name.as_str()).collect();
        assert_eq!(names, ["dragonactorscript", "FXAlduinScript", "SharedScript", "MGRitual05DragonScript"]);
        let edited = &out[0].1.properties;
        assert_eq!(edited.len(), 2, "the reference's Health plus the template copy's Speed");
    }
}

#[cfg(test)]
mod use_script_template_tests {
    use super::*;
    use byroredux_plugin::equip::TEMPLATE_FLAG_USE_SCRIPT;
    use esm::records::actor::NpcRecord;
    use esm::records::script_instance::{ScriptInstance, ScriptInstanceData};

    const SHELL: u32 = 0x0004_E9BC;
    const TEMPLATE: u32 = 0x0001_0101;

    fn scripts(name: &str) -> Option<ScriptInstanceData> {
        Some(ScriptInstanceData {
            version: 5,
            object_format: 2,
            scripts: vec![ScriptInstance { name: name.into(), status: 0, properties: Vec::new() }],
        })
    }

    fn index(game: esm::reader::GameKind, flags: u16) -> esm::records::EsmIndex {
        let mut index = esm::records::EsmIndex { game, ..Default::default() };
        index.npcs.insert(
            SHELL,
            NpcRecord {
                form_id: SHELL,
                template_form_id: TEMPLATE,
                template_flags: flags,
                script_instance: scripts("FXAlduinScript"),
                ..Default::default()
            },
        );
        index.npcs.insert(TEMPLATE, NpcRecord { form_id: TEMPLATE, script_instance: scripts("DragonActorScript"), ..Default::default() });
        index
    }

    /// #4137 — a Skyrim `NPC_` with "Use Script" brings its template's `VMAD`; without the flag, off Skyrim, or for
    /// a template that is not an actor record there is none, and the actor runs its own scripts alone.
    #[test]
    fn only_a_skyrim_use_script_actor_brings_its_templates_scripts() {
        let skyrim = esm::reader::GameKind::Skyrim;
        let with = index(skyrim, TEMPLATE_FLAG_USE_SCRIPT);
        let names = |found: Option<&ScriptInstanceData>| found.map(|data| data.scripts[0].name.clone());
        assert_eq!(names(use_script_template_instance(&with, SHELL)), Some("DragonActorScript".into()));
        assert_eq!(names(use_script_template_instance(&index(skyrim, 0), SHELL)), None, "no Use Script");
        assert_eq!(
            names(use_script_template_instance(&index(esm::reader::GameKind::Fallout3NV, TEMPLATE_FLAG_USE_SCRIPT), SHELL)),
            None,
            "unmeasured off Skyrim"
        );
        assert_eq!(names(use_script_template_instance(&with, TEMPLATE)), None, "an untemplated actor");
        let mut dangling = index(skyrim, TEMPLATE_FLAG_USE_SCRIPT);
        dangling.npcs.remove(&TEMPLATE);
        assert_eq!(names(use_script_template_instance(&dangling, SHELL)), None, "a template that resolves to the shell");
    }

    /// #4137 — the actors the Skyrim SE save decode measured, on the real master: each Use-Script actor whose
    /// template carries scripts brings them (the Whiterun carriage driver's `CarriageDriverScript`, MQ304Alduin's
    /// dragon scripts beside its own `FXAlduinScript`); MG03Caller's template carries none, so the Caller runs its own
    /// `dunFellglowBossBattle` alone.
    #[test]
    #[ignore = "needs Skyrim.esm on disk"]
    fn the_save_measured_use_script_actors_bring_their_templates_scripts() {
        let path = byroredux_plugin::esm::test_paths::skyrim_se_data_dir().join("Skyrim.esm");
        let Ok(bytes) = std::fs::read(&path) else {
            byroredux_plugin::esm::test_paths::require_or_skip("Skyrim.esm");
            return;
        };
        let index = esm::parse_esm(&bytes).expect("parse Skyrim.esm");
        let base = |editor_id: &str| *index.npcs.iter().find(|(_, npc)| npc.editor_id == editor_id).expect(editor_id).0;
        let template_scripts = |editor_id: &str| -> Vec<String> {
            use_script_template_instance(&index, base(editor_id))
                .map(|data| data.scripts.iter().map(|script| script.name.to_ascii_lowercase()).collect())
                .unwrap_or_default()
        };
        assert_eq!(template_scripts("CarriageDriverWhiterun"), ["carriagedriverscript"]);
        let mut alduin = template_scripts("MQ304Alduin");
        alduin.sort();
        assert_eq!(alduin, ["dragonactorscript", "mgritual05dragonscript"]);
        assert!(template_scripts("MG03Caller").is_empty());
        let own = index.base_record_script_instance(base("MG03Caller")).expect("the Caller's own VMAD");
        assert!(own.scripts.iter().any(|script| script.name.eq_ignore_ascii_case("dunFellglowBossBattle")));
    }
}

#[cfg(test)]
mod furniture_component_tests {
    use super::*;
    use byroredux_core::ecs::components::FurnitureMarkerKind;
    use byroredux_nif::import::ImportedFurnitureMarker;

    fn imported(heading: Option<f32>, anim: u16) -> ImportedFurnitureMarker {
        ImportedFurnitureMarker {
            offset: [0.0, 0.0, 0.0],
            heading_z_radians: heading,
            animation_type: anim,
        }
    }

    /// Regression for #2010 / NIFAL-D4-01 — `furniture_component` is the
    /// single translate boundary that resolves each marker's
    /// `FurnitureMarkerKind` from the raw `AnimationType`, so gameplay
    /// consumers never need to re-derive it from `heading_z_radians`.
    #[test]
    fn resolves_kind_from_animation_type_at_the_boundary() {
        let furn = furniture_component(&[
            imported(Some(0.0), 1), // Skyrim+ sit
            imported(Some(0.0), 2), // Skyrim+ sleep
            imported(Some(0.0), 4), // Skyrim+ lean (`railleanmarker.nif`)
            imported(None, 0),      // legacy — no AnimationType, v0 default
            imported(Some(0.0), 3), // undocumented and unused in vanilla: the Sit default
            imported(None, byroredux_nif::import::ANIMATION_TYPE_OTHER), // legacy work station
        ]);
        assert_eq!(furn.markers[5].kind, FurnitureMarkerKind::Other);
        assert!(!crate::systems::sandbox::is_sit_marker(&furn.markers[5]), "AIP-SEAT-002: nobody sits at a work station");
        assert_eq!(furn.markers[0].kind, FurnitureMarkerKind::Sit);
        assert_eq!(furn.markers[1].kind, FurnitureMarkerKind::Sleep);
        assert_eq!(furn.markers[2].kind, FurnitureMarkerKind::Lean);
        assert_eq!(furn.markers[4].kind, FurnitureMarkerKind::Sit, "AnimationType 3 is not Lean (AIP-SEAT-001)");
        assert_eq!(
            furn.markers[3].kind,
            FurnitureMarkerKind::Sit,
            "legacy markers with no AnimationType default to Sit (v0)"
        );
    }

    const CHAIR: u32 = 0x100;
    const WORKBENCH: u32 = 0x101;
    const CHAIR_KEYWORD: u32 = 0x200;
    const BENCH_KEYWORD: u32 = 0x201;

    /// A Fallout 4 index with a chair (one `SNAM` marker, the `AnimFurnChairSitAnims` keyword) and a work
    /// station (two markers, no seat keyword), as `parse_furniture_markers` decodes them.
    fn authored_index() -> byroredux_plugin::esm::records::EsmIndex {
        use byroredux_plugin::esm::records::{EsmIndex, FurnitureMarkerParams, FurnitureMarkers, KywdRecord};
        let marker = |x: f32| FurnitureMarkerParams {
            offset: [x, 0.0, 0.0],
            rotation_z: 1.5,
            keyword: 0,
            entry_types: Some(0xFF),
            exit_types: None,
        };
        let mut index = EsmIndex::default();
        index.furniture_markers.insert(CHAIR, FurnitureMarkers { sleep_furniture: false, markers: vec![marker(-2.0)] });
        index
            .furniture_markers
            .insert(WORKBENCH, FurnitureMarkers { sleep_furniture: false, markers: vec![marker(0.0), marker(5.0)] });
        index.placed_object_keywords.insert(CHAIR, vec![CHAIR_KEYWORD]);
        index.placed_object_keywords.insert(WORKBENCH, vec![BENCH_KEYWORD]);
        for (form_id, editor_id) in [(CHAIR_KEYWORD, "AnimFurnChairSitAnims"), (BENCH_KEYWORD, "AnimFurnWorkbenchArmorA")] {
            index.keywords.insert(form_id, KywdRecord { form_id, editor_id: editor_id.into(), ..Default::default() });
        }
        index
    }

    /// AIP-SEAT-007 — a Fallout 4 chair's `SNAM` marker becomes the placed reference's `Furniture`, in place
    /// of the mesh's; the player's Sit prompt reads it (`player_seat::is_seat`).
    #[test]
    fn a_furn_record_authors_the_seat_a_reference_carries() {
        let mut world = byroredux_core::ecs::World::new();
        let chair = world.spawn();
        // The mesh's block, lifted by `stamp_attach_components`: AnimationType 0 → a Sit at the origin.
        world.insert(chair, furniture_component(&[imported(Some(0.0), 0)]));
        stamp_authored_furniture(&mut world, chair, CHAIR, &authored_index());
        let furniture = world.get::<byroredux_core::ecs::components::Furniture>(chair).expect("furniture");
        assert_eq!(furniture.markers.len(), 1);
        assert_eq!(furniture.markers[0].local_offset[0], -2.0, "the record's offset, not the mesh's origin");
        assert_eq!(furniture.markers[0].heading_z_radians, Some(1.5));
        assert!(crate::player_seat::is_seat(&world, chair));
    }

    /// A Fallout 4 index with a raised bed, a floor mattress and a cryo pod (flagged a bed, naming neither
    /// mattress), each one `SNAM` marker.
    fn bed_index() -> byroredux_plugin::esm::records::EsmIndex {
        use byroredux_plugin::esm::records::{EsmIndex, FurnitureMarkerParams, FurnitureMarkers, KywdRecord};
        let marker =
            FurnitureMarkerParams { offset: [0.0; 3], rotation_z: 1.6, keyword: 0, entry_types: Some(0xFF), exit_types: None };
        let mut index = EsmIndex::default();
        for (base, keyword, editor_id) in [
            (0x300, 0x400, "AnimFurnBedAnims"),
            (0x301, 0x401, "AnimFurnFloorBedAnims"),
            (0x302, 0x402, "AnimFurnCryoPodFurniture"),
        ] {
            index.furniture_markers.insert(base, FurnitureMarkers { sleep_furniture: true, markers: vec![marker] });
            index.placed_object_keywords.insert(base, vec![keyword]);
            index.keywords.insert(keyword, KywdRecord { form_id: keyword, editor_id: editor_id.into(), ..Default::default() });
        }
        index
    }

    /// AIP-SIT-002 — a bed's mattress keyword is stamped beside its markers, which is what picks the lying-down
    /// clip its sleeper holds; a bed that names neither mattress keeps its markers and carries no surface.
    #[test]
    fn a_bed_record_stamps_the_mattress_its_keywords_name() {
        use byroredux_core::ecs::components::{Furniture, FurnitureMarkerKind, SleepSurface};
        let index = bed_index();
        let mut world = byroredux_core::ecs::World::new();
        let stamped: Vec<_> = [0x300, 0x301, 0x302]
            .into_iter()
            .map(|base| {
                let entity = world.spawn();
                stamp_authored_furniture(&mut world, entity, base, &index);
                entity
            })
            .collect();
        assert_eq!(world.get::<SleepSurface>(stamped[0]).map(|surface| *surface), Some(SleepSurface::Bed));
        assert_eq!(world.get::<SleepSurface>(stamped[1]).map(|surface| *surface), Some(SleepSurface::Floor));
        assert!(world.get::<SleepSurface>(stamped[2]).is_none(), "a cryo pod names no mattress");
        for bed in stamped {
            let furniture = world.get::<Furniture>(bed).expect("every bed keeps its markers");
            assert_eq!(furniture.markers[0].kind, FurnitureMarkerKind::Sleep);
        }
    }

    /// A work station is no seat: its record's markers attach nothing, and a base without a `FURN` entry
    /// (every Skyrim and older reference) keeps the mesh's markers untouched.
    #[test]
    fn a_work_station_and_an_unauthored_base_keep_what_the_mesh_carried() {
        let mut world = byroredux_core::ecs::World::new();
        let bench = world.spawn();
        stamp_authored_furniture(&mut world, bench, WORKBENCH, &authored_index());
        assert!(world.get::<byroredux_core::ecs::components::Furniture>(bench).is_none(), "no seat, no component");

        let meshed = world.spawn();
        world.insert(meshed, furniture_component(&[imported(Some(0.5), 1)]));
        stamp_authored_furniture(&mut world, meshed, 0x999, &authored_index());
        let furniture = world.get::<byroredux_core::ecs::components::Furniture>(meshed).expect("the mesh's markers");
        assert_eq!(furniture.markers[0].heading_z_radians, Some(0.5));
    }
}

#[cfg(test)]
mod container_inventory_tests {
    use super::*;
    use byroredux_core::ecs::components::Inventory;
    use byroredux_plugin::esm::records::{ContainerRecord, EsmIndex, InventoryEntry};

    fn container_with_contents(form_id: u32, entries: &[(u32, i32)]) -> ContainerRecord {
        ContainerRecord {
            form_id,
            editor_id: String::new(),
            full_name: String::new(),
            model_path: String::new(),
            weight: 0.0,
            flags: 0,
            open_sound: 0,
            close_sound: 0,
            script_form_id: 0,
            script_instance: None,
            contents: entries
                .iter()
                .map(|&(item_form_id, count)| InventoryEntry {
                    item_form_id,
                    count,
                    condition: None,
                })
                .collect(),
        }
    }

    #[test]
    fn container_attach_restores_evicted_empty_inventory() {
        use byroredux_core::ecs::components::FormIdComponent;
        use byroredux_core::form_id::{FormIdPool, FormIdPair, PluginId, LocalFormId};
        use crate::cell_loader::reference_state::{capture, PersistentReferenceStates};
        let mut index = EsmIndex::default();
        index.containers.insert(1, container_with_contents(1, &[(0xAAAA, 5)]));
        let mut world = World::new();
        world.insert_resource(FormIdPool::new());
        world.insert_resource(PersistentReferenceStates::default());
        let id = world.resource_mut::<FormIdPool>().intern(FormIdPair {
            plugin: PluginId::from_filename("Skyrim.esm"), local: LocalFormId(0x1234),
        });
        let first = world.spawn();
        world.insert(first, FormIdComponent(id));
        world.insert(first, Inventory::new());
        capture(&mut world, &[first]);
        world.despawn(first);
        let next = world.spawn();
        world.insert(next, FormIdComponent(id));
        assert!(attach_container_inventory(&mut world, next, 1, &index));
        assert!(world.get::<Inventory>(next).unwrap().is_empty());
    }

    #[test]
    fn attaches_inventory_from_container_record() {
        let mut index = EsmIndex::default();
        index.containers.insert(
            0x1234,
            container_with_contents(0x1234, &[(0xAAAA, 5), (0xBBBB, 1)]),
        );

        let mut world = World::new();
        let entity = world.spawn();

        assert!(attach_container_inventory(
            &mut world, entity, 0x1234, &index
        ));

        let inv = world.get::<Inventory>(entity).expect("Inventory attached");
        assert_eq!(inv.items.len(), 2);
        assert_eq!(inv.items[0].base_form_id, 0xAAAA);
        assert_eq!(inv.items[0].count, 5);
        assert_eq!(inv.items[1].base_form_id, 0xBBBB);
        assert_eq!(inv.items[1].count, 1);
    }

    /// Negative CNTO counts are remove-from-inventory deltas on disk, never
    /// live state — they must be dropped, not underflow into a huge `u32`.
    #[test]
    fn negative_counts_are_dropped() {
        let mut index = EsmIndex::default();
        index
            .containers
            .insert(0x1, container_with_contents(0x1, &[(0x10, -3), (0x20, 2)]));

        let mut world = World::new();
        let entity = world.spawn();
        attach_container_inventory(&mut world, entity, 0x1, &index);

        let inv = world.get::<Inventory>(entity).expect("Inventory attached");
        assert_eq!(inv.items.len(), 1);
        assert_eq!(inv.items[0].base_form_id, 0x20);
    }

    #[test]
    fn empty_container_still_attaches() {
        let mut index = EsmIndex::default();
        index
            .containers
            .insert(0x1, container_with_contents(0x1, &[]));

        let mut world = World::new();
        let entity = world.spawn();

        assert!(attach_container_inventory(&mut world, entity, 0x1, &index));
        assert!(world
            .get::<Inventory>(entity)
            .expect("Inventory attached")
            .is_empty());
    }

    #[test]
    fn container_loot_resolves_lists_using_live_player_level() {
        use byroredux_core::character::CharacterLevel;
        use byroredux_plugin::esm::records::container::{LeveledEntry, LeveledList};

        let mut index = EsmIndex::default();
        index
            .containers
            .insert(1, container_with_contents(1, &[(2, 3)]));
        index.leveled_items.insert(
            2,
            LeveledList {
                creature_template: None,
                marker_script: None,
                form_id: 2,
                editor_id: String::new(),
                chance_none: 0,
                chance_none_global: None,
                flags: 0,
                entries: vec![
                    LeveledEntry {
                        level: 1,
                        form_id: 10,
                        count: 2,
                        condition: None,
                    },
                    LeveledEntry {
                        level: 5,
                        form_id: 20,
                        count: 4,
                        condition: None,
                    },
                ],
            },
        );
        let mut world = World::new();
        let first = world.spawn();
        attach_container_inventory(&mut world, first, 1, &index);
        {
            let inv = world.get::<Inventory>(first).unwrap();
            assert_eq!((inv.items[0].base_form_id, inv.items[0].count), (10, 6));
        }
        let player = world.spawn();
        world.insert(player, CharacterLevel { level: 5, xp: 0 });
        world.insert_resource(crate::components::PlayerEntity(Some(player)));
        let next = world.spawn();
        attach_container_inventory(&mut world, next, 1, &index);
        let inv = world.get::<Inventory>(next).unwrap();
        assert_eq!(inv.items.len(), 1);
        assert_eq!((inv.items[0].base_form_id, inv.items[0].count), (20, 12));
    }

    #[test]
    fn non_container_base_form_returns_false_and_attaches_nothing() {
        let index = EsmIndex::default();
        let mut world = World::new();
        let entity = world.spawn();

        assert!(!attach_container_inventory(
            &mut world, entity, 0xFFFF, &index
        ));
        assert!(world.get::<Inventory>(entity).is_none());
    }
}
