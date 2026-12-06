//! Deferred appearance restoration for the current corpse take-all action.
//! Skeletons, physics and gameplay state stay in place. New body parts remain
//! hidden until the whole replacement is ready; superseded meshes are retained
//! until normal cell teardown, which owns their GPU/skin-slot lifetimes.

use super::*;
use byroredux_core::ecs::components::collision::CollisionShape;
use byroredux_core::ecs::components::Dead;
use byroredux_core::ecs::{CellRoot, Component, MeshHandle, SparseSetStorage};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub(super) struct RestorePart {
    pub path: String,
    pub tint: Option<String>,
    /// The race body-section `ICON` the part takes as its base texture at
    /// spawn (Oblivion, #5487). The restore re-import applies the same one
    /// through [`set_body_base_color`], so a restored torso keeps the race's
    /// skin rather than the NIF's Imperial default (#6128).
    pub body_texture: Option<String>,
}

impl RestorePart {
    pub(super) fn body(path: &str) -> Self {
        Self {
            path: path.to_owned(),
            tint: None,
            body_texture: None,
        }
    }

    /// A body piece with the race skin its spawn-time import was given.
    pub(super) fn body_with_texture(path: &str, body_texture: Option<String>) -> Self {
        Self {
            body_texture,
            ..Self::body(path)
        }
    }
}

/// The imported-tier override a body piece takes from its race at spawn —
/// applied to the piece's **skin meshes only** (#6090). The one definition
/// both the spawn (`resumable/runtime.rs`) and the restore re-import call
/// (#6128), so the two cannot drift apart.
///
/// #6090 — FO3/FNV body NIFs are multi-mesh: beside the skin they carry
/// the underwear meshes (`textures\armor\underwear\…`) and the gore
/// caps (`textures\gore\…`). Repainting every mesh turned a Ghoul's
/// race skin onto his underwear.
///
/// #6477 — Oblivion's bodies are multi-mesh too: `upperbody` / `lowerbody`
/// carry a second sub-mesh (`underwear.dds`, `groinmale.dds`) authored in the
/// *same* `textures\characters\` folder as the skin, and the RACE body-section
/// ICON runs have no underwear entry, so vanilla keeps the Imperial underwear
/// for every race.
///
/// Both are decided at the import boundary: [`ImportedMaterial::character_skin`]
/// is `textures\characters\…` minus the underwear / groin covers, computed
/// from the authored path while it is in hand (#6476) — so this hook needs
/// no string-pool snapshot and does not depend on which earlier pass
/// interned the NIF's paths.
///
/// [`ImportedMaterial::character_skin`]: byroredux_nif::import::ImportedMaterial::character_skin
pub(super) fn set_body_base_color(
    scene: &mut byroredux_nif::import::ImportedScene,
    texture: byroredux_core::string::FixedString,
) {
    for mesh in scene.meshes.iter_mut().filter(|mesh| mesh.material.character_skin) {
        override_base_color(mesh, texture);
    }
}

/// Replace a mesh's authored base colour with `texture` and say so: the
/// provenance label reads `runtime-override`, not the NIF's texture set the
/// path no longer came from (#6131). The single place the NPC spawn hooks
/// (body, head, eyes, restore) swap a base texture on the imported tier.
pub(super) fn override_base_color(
    mesh: &mut byroredux_nif::import::ImportedMesh,
    texture: byroredux_core::string::FixedString,
) {
    mesh.material.textures.base_color = Some(texture);
    mesh.material.texture_sources.base_color =
        byroredux_nif::import::ImportedTextureSource::RuntimeOverride;
}

/// The meshes of `scene` whose base-colour texture is named but resolves to no
/// file (#7780).
///
/// Oblivion's hair NIFs carry stand-in textures: four Orc hairs name
/// `textures\grey.dds` and three Khajiit manes `grey_mane.dds`, files no
/// archive holds, while the HAIR record's `ICON` names the texture those
/// meshes' UVs were authored against. Only a mesh whose own texture is
/// absent is listed: where the NIF's texture exists, the record's does not
/// replace it, because Fallout 3 and New Vegas hair records name textures
/// that fit their meshes no better than the NIF's own (a `HairBalding`
/// vertex lands on an opaque texel 31% of the time in the record's texture
/// against 51% in the NIF's).
pub(super) fn unresolved_base_color_meshes(
    scene: &byroredux_nif::import::ImportedScene,
    pool: &byroredux_core::string::StringPool,
    has_texture: impl Fn(&str) -> bool,
) -> Vec<usize> {
    scene
        .meshes
        .iter()
        .enumerate()
        .filter(|(_, mesh)| {
            mesh.material
                .textures
                .base_color
                .and_then(|key| pool.resolve(key))
                .is_some_and(|path| !path.is_empty() && !has_texture(path))
        })
        .map(|(index, _)| index)
        .collect()
}

/// What a restored hand's wrist cut blends against (#6320). The spawn pass
/// blended the hands against the outfit they were worn with; once it is
/// taken, the neighbours are the body pieces worn since spawn plus the ones
/// the restore brings back, so the restore builds its own context. It keeps
/// the spawn's bone binds: they were read before any animation attached, and
/// a posed corpse cannot give them back.
pub(super) struct RestoreSeams {
    bone_binds: HashMap<String, byroredux_core::math::Mat4>,
    /// Body pieces worn since spawn, with their spawn-time race textures.
    worn_body: Vec<(String, Option<String>)>,
    /// Built on the first restored hand, shared by the second.
    context: Option<Arc<super::seam_blend::SeamContext>>,
}

impl RestoreSeams {
    pub(super) fn new(
        spawn: &super::seam_blend::SeamContext,
        worn_body: Vec<(String, Option<String>)>,
    ) -> Self {
        Self {
            bone_binds: spawn.bone_binds.clone(),
            worn_body,
            context: None,
        }
    }
}

#[derive(Default)]
pub(crate) struct NpcLootAppearance {
    pub(super) skeleton: HashMap<Arc<str>, EntityId>,
    pub(super) parts: Vec<RestorePart>,
    /// Set when a restored part is a hand and the actor was spawned with seam
    /// blending (FO3 / FNV / Oblivion runtime assembly).
    pub(super) seams: Option<RestoreSeams>,
    pub(super) original_roots: Vec<EntityId>,
    staged_roots: Vec<EntityId>,
    next_part: usize,
    finished: bool,
    failed: bool,
}

impl Component for NpcLootAppearance {
    type Storage = SparseSetStorage<Self>;
}

// #6714 — the marker lives in `components::visibility` so the render collector reads it from the lowest layer.
pub(crate) use crate::components::NpcAppearanceHidden;

pub(super) fn install(
    world: &mut World,
    actor: EntityId,
    mut appearance: NpcLootAppearance,
    skeleton: &HashMap<Arc<str>, EntityId>,
) {
    if appearance.original_roots.is_empty() {
        return;
    }
    appearance.skeleton.clone_from(skeleton);
    world.insert(actor, appearance);
}

fn fully_looted(world: &World, actor: EntityId) -> bool {
    if world.get::<Dead>(actor).is_none() {
        return false;
    }
    let empty = world
        .get::<Inventory>(actor)
        .is_some_and(|inventory| inventory.items.iter().all(|item| item.count == 0));
    let unequipped = world
        .get::<EquipmentSlots>(actor)
        .is_some_and(|slots| slots.equipped_indices().next().is_none());
    empty && unequipped && world.get::<EquippedWeapon>(actor).is_none()
}

fn next_actor(world: &World) -> Option<EntityId> {
    // Release the appearance query before inspecting gameplay components.
    let candidates: Vec<_> = world
        .query::<NpcLootAppearance>()?
        .iter()
        .filter(|(_, a)| !a.finished && !a.failed)
        .map(|(actor, _)| actor)
        .collect();
    candidates
        .into_iter()
        .find(|&actor| fully_looted(world, actor) && world.get::<CellRoot>(actor).is_some())
}

pub(crate) fn status(world: &World, actor: EntityId) -> String {
    let eligible = fully_looted(world, actor);
    let cell = world.get::<CellRoot>(actor).map(|cell| cell.0);
    let Some(a) = world.get::<NpcLootAppearance>(actor) else {
        return format!(
            "npc.appearance: actor={actor} recipe=none eligible={eligible} cell={cell:?}"
        );
    };
    format!("npc.appearance: actor={actor} eligible={eligible} cell={cell:?} bones={} parts={}/{} original_roots={} staged_roots={} finished={} failed={} next={:?}",
        a.skeleton.len(), a.next_part, a.parts.len(), a.original_roots.len(),
        a.staged_roots.len(), a.finished, a.failed,
        a.parts.get(a.next_part).map(|part| part.path.as_str()))
}

/// Every entity at or under `root`, cycle-safe, `root` itself included.
/// The full-subtree shape #5028 needs: releasing an imported gear root must
/// despawn its nodes as well as its mesh entities. #5513 — delegates to the
/// shared guarded collector (visited set + traversal budget).
pub(crate) fn subtree_entities_under(world: &World, root: EntityId) -> Vec<EntityId> {
    byroredux_core::ecs::collect_subtree(world, root)
}

/// Mesh entities at or under `root`, cycle-safe. `NpcAppearanceHidden` is
/// consumed by the render passes per mesh entity, so hiding a root means
/// marking every mesh in its subtree.
pub(crate) fn mesh_entities_under(world: &World, root: EntityId) -> Vec<EntityId> {
    subtree_entities_under(world, root)
        .into_iter()
        .filter(|entity| world.get::<MeshHandle>(*entity).is_some())
        .collect()
}

/// Collision entities standing in for `root`'s placement: ECS entities
/// tagged [`PhysicsSourceForm`] with the placement's form id, one per collider
/// a compound bhk shape spawned (#1698). Those are deliberately NOT
/// descendants of the root — their transforms are world-composed, and
/// `Parent`-ing them would double-transform under propagation — which is
/// exactly why the `PickedUp` subtree marker cannot reach them and a taken
/// item's colliders must be swept separately (#4818). The packed-Havok proxy
/// and behaviour-graph node colliders ARE parented, so a despawning caller
/// must detach the result from its surviving parents first (#6132).
pub(crate) fn collision_entities_of(world: &World, root: EntityId) -> Vec<EntityId> {
    use byroredux_core::ecs::components::{FormIdComponent, PhysicsSourceForm};

    let Some(root_form) = world.get::<FormIdComponent>(root).map(|form| form.0) else {
        return Vec::new();
    };
    let Some(forms) = world.query::<PhysicsSourceForm>() else {
        return Vec::new();
    };
    forms
        .iter()
        .filter(|(_, form)| form.0 == root_form)
        .map(|(entity, _)| entity)
        .collect()
}

/// #4818 — remove the taken item's bodies from the [`PhysicsWorld`] so a
/// picked-up placement stops blocking line of sight and shoving neighbours
/// around. Runs from `&World`: the write is interior-mutability resource
/// access, taken strictly after the component read guards above are
/// dropped (the `release_victim_rapier_bodies` two-phase pattern).
///
/// Collision entities whose bodies were never registered (spawned this
/// frame, physics not yet ticked) carry no [`RapierHandles`] and are left
/// for the caller that owns `&mut World` — the tombstone-restore path
/// despawns them outright; the live pickup path never sees one, because
/// selection itself proves the collider was registered (the activation ray
/// hit it).
///
/// Returns the number of bodies removed.
pub(crate) fn remove_collision_bodies(world: &World, root: EntityId) -> usize {
    use byroredux_physics::{PhysicsWorld, RapierHandles};

    let entities = collision_entities_of(world, root);
    if entities.is_empty() {
        return 0;
    }
    let handles_q = world.query::<RapierHandles>();
    let bodies: Vec<_> = entities
        .iter()
        .filter_map(|entity| handles_q.as_ref().and_then(|q| q.get(*entity)).copied())
        .collect();
    drop(handles_q);
    let Some(mut physics) = world.try_resource_mut::<PhysicsWorld>() else {
        return 0;
    };
    bodies
        .iter()
        .filter(|handles| physics.remove_body(handles.body))
        .count()
}

fn set_hidden(world: &mut World, root: EntityId, hidden: bool) {
    for entity in mesh_entities_under(world, root) {
        if hidden {
            world.insert(entity, NpcAppearanceHidden);
        } else {
            world.remove::<NpcAppearanceHidden>(entity);
        }
    }
}

/// P3 live re-equip reconcile: hide/reveal a living actor's gear meshes when
/// an [`EquipmentEventBatch`] names the item they were spawned from.
///
/// Spawn-time armor roots already carry `NpcEquipmentPart` ownership
/// (actor + inventory row + FormID), so an unequip of that row maps straight
/// onto the meshes to hide — and re-equipping the same item reveals exactly
/// what the earlier unequip hid. This is the mesh half of "wire equip/
/// unequip through the mesh attachment pipeline" for every actor whose
/// meshes exist.
///
/// **Newly acquired gear** (an item the actor did not spawn wearing) has no
/// root to reveal, so the system ends by handing it to
/// [`queue_midlife_imports`], which queues a [`PendingGearImport`] that
/// [`GearImportLoader`] drains into an imported, attached worn mesh.
///
/// One half remains deliberately out of scope: **covered skin re-exposure**
/// (removing a chest piece should unmask the torso skin) needs
/// biped-coverage composition; the full-strip corpse path owns that today.
///
/// Dead actors are skipped: death reconciliation owns their appearance
/// lifecycle (it hides originals permanently and stages a restored body), so
/// a scripted equip event on a corpse must not resurrect gear over it.
pub(crate) fn equipment_appearance_system(world: &World, _dt: f32) {
    let Some(events) = world.query::<byroredux_scripting::EquipmentEventBatch>() else {
        return;
    };
    let changes: Vec<(EntityId, Vec<byroredux_scripting::EquipmentChange>)> = events
        .iter()
        .map(|(wearer, batch)| (wearer, batch.0.clone()))
        .collect();
    drop(events);
    // #5028 — the item-transfer half runs even on frames with no equip
    // events: an item can leave the inventory (drop, sell, destroy) without
    // any equip/unequip transition alongside.
    if changes.is_empty() {
        queue_gear_releases(world);
        return;
    }
    // A world with no part carriers at all (nothing spawned wearing gear)
    // still reaches the mid-life queue below.
    let gear_roots: Vec<(EntityId, EntityId, u32)> = world
        .query::<NpcEquipmentPart>()
        .map(|parts| {
            parts
                .iter()
                .filter(|(_, part)| !part.intrinsic_skin)
                .map(|(root, part)| (part.actor, root, part.form_id))
                .collect()
        })
        .unwrap_or_default();
    // An empty root table skips only the hide/reveal half — a wearer with
    // no spawn-time gear at all equipping their first item is exactly the
    // mid-life import case.
    if !gear_roots.is_empty() {
        // Expand to (root, hide) actions and pre-walk the meshes so no
        // storage guard spans another query.
        let mut actions: Vec<(EntityId, bool)> = Vec::new();
        for (wearer, batch) in &changes {
            if world.get::<Dead>(*wearer).is_some() {
                continue;
            }
            for change in batch {
                for &(owner, root, form_id) in &gear_roots {
                    if owner == *wearer && form_id == change.item_form_id {
                        actions.push((root, !change.equipped));
                    }
                }
            }
        }
        if !actions.is_empty() {
            let walks: Vec<(Vec<EntityId>, bool)> = actions
                .iter()
                .map(|&(root, hide)| (mesh_entities_under(world, root), hide))
                .collect();
            let Some(mut hidden) = world.query_mut::<NpcAppearanceHidden>() else {
                return;
            };
            for (entities, hide) in walks {
                for entity in entities {
                    if hide {
                        hidden.insert(entity, NpcAppearanceHidden);
                    } else {
                        hidden.remove(entity);
                    }
                }
            }
        }
    }
    queue_midlife_imports(world, &changes, &gear_roots);
    queue_gear_releases(world);
}

/// #5028 — queue release of worn gear whose item left the inventory
/// entirely (an `ItemTransfer` with `added == false`). #5863 — the path is
/// live: `remove_items` (a barter sale, `GetCaps`' caps spend, a player
/// `RemoveItem`, `DropObject`) emits `added == false` for the player, and
/// `transfer_loot` emits it on the *source* (it refuses `player == source`).
/// `pickup_loot` emits only `added: true`. The only cellless wearer in
/// practice is the player, whose gear hangs off the body root.
/// The wearer's live `Inventory` is consulted anyway so a partial
/// move cannot release gear that is still held — and a zeroed row does
/// not count as held, because rows are zeroed in place, never removed.
/// Only wearers with **no** `CellRoot` qualify:
/// NPC mid-life imports are stamped into their cell's release range and
/// leave through cell teardown, while the player's gear hangs off the body
/// root with no range — pre-fix it stayed resident (geometry, BLAS, texture
/// refcounts) until shutdown. Dead wearers stay skipped: death
/// reconciliation owns their appearance. The drain side — despawn + GPU
/// release through the cell-teardown path — lives in
/// [`GearImportLoader::step_releases`].
fn queue_gear_releases(world: &World) {
    let Some(events) = world.query::<byroredux_scripting::ItemEventBatch>() else {
        return;
    };
    let leaves: Vec<(EntityId, Vec<u32>)> = events
        .iter()
        .map(|(wearer, batch)| {
            (
                wearer,
                batch
                    .0
                    .iter()
                    .filter(|transfer| !transfer.added)
                    .map(|transfer| transfer.item_form_id)
                    .collect::<Vec<_>>(),
            )
        })
        .filter(|(_, forms)| !forms.is_empty())
        .collect();
    drop(events);
    if leaves.is_empty() {
        return;
    }
    // (actor, root, form id) for every non-intrinsic gear root — the same
    // filter the hide/reveal half uses, so intrinsic skin can never be
    // released by an inventory event.
    let part_rows: Vec<(EntityId, EntityId, u32)> = world
        .query::<NpcEquipmentPart>()
        .map(|parts| {
            parts
                .iter()
                .filter(|(_, part)| !part.intrinsic_skin)
                .map(|(root, part)| (part.actor, root, part.form_id))
                .collect()
        })
        .unwrap_or_default();
    if part_rows.is_empty() {
        return;
    }
    // Interior-mutability insert (the caller is a `&World` Late system), and
    // only after every read guard above has dropped.
    let Some(mut releases) = world.query_mut::<crate::npc_spawn::PendingGearRelease>() else {
        return;
    };
    for (wearer, left_forms) in leaves {
        if world.get::<Dead>(wearer).is_some() {
            continue;
        }
        if world.get::<CellRoot>(wearer).is_some() {
            continue;
        }
        let Some(inventory) = world.get::<Inventory>(wearer) else {
            continue;
        };
        let to_release: Vec<u32> = left_forms
            .into_iter()
            .filter(|form_id| {
                // Still-held items (a future partial move, or a second stack
                // row of the same base form) must keep their meshes. A
                // zeroed row of the same base is NOT still held: rows are
                // zeroed in place, never removed, so presence alone would
                // block a legitimate release forever (#5268 — same
                // count > 0 convention `reconcile_worn_gear` applies).
                inventory
                    .items
                    .iter()
                    .all(|stack| !(stack.base_form_id == *form_id && stack.count > 0))
                    && part_rows
                        .iter()
                        .any(|&(actor, _, part_form)| actor == wearer && part_form == *form_id)
            })
            .collect();
        if to_release.is_empty() {
            continue;
        }
        log::info!(
            "mid-life gear: item(s) left the inventory — queueing release of \
             {} worn form(s) on {wearer}",
            to_release.len(),
        );
        if let Some(pending) = releases.get_mut(wearer) {
            pending.form_ids.extend(to_release);
        } else {
            releases.insert(
                wearer,
                crate::npc_spawn::PendingGearRelease {
                    form_ids: to_release,
                },
            );
        }
    }
}

/// P3 mid-life gear import — queue the worn-mesh NIF import for an equip of
/// an item the wearer never spawned wearing (no `NpcEquipmentPart` root
/// matches the form id). Resolution mirrors the spawn path exactly: the
/// retained [`ActorBodyClass`] (gender + race) against
/// `resolve_armor_meshes`, so a Skyrim ARMO picks the same race-matching
/// ARMAs and a legacy ARMO picks the same gendered `MODL`/`MOD3`. Dead
/// wearers stay skipped (death reconciliation owns corpse appearance), and
/// a wearer already pending one import is not re-queued.
///
/// #5266 — the per-wearer pick happens AFTER resolution: a wearer's
/// requests are kept in encounter order and the first form that resolves
/// to a worn mesh wins the single pending slot. Pre-fix the FIRST request
/// won outright and only resolved later, so a form that resolves to
/// nothing (a WEAP — weapons get no mid-life mesh import — or a meshless
/// ARMO) consumed the slot and was discarded, stranding every servable
/// form behind it with nothing to retry the batch.
fn queue_midlife_imports(
    world: &World,
    changes: &[(EntityId, Vec<byroredux_scripting::EquipmentChange>)],
    gear_roots: &[(EntityId, EntityId, u32)],
) {
    // Every equipped root-less form per wearer, in encounter order and
    // deduped — the resolve loop below picks one per wearer.
    //
    // #5031 — a batch is a transition LOG, not a set: it is folded in order
    // so an unequip cancels a queued equip of the same form (`[equip A,
    // equip B displacing A]` imports B, never the now-unequipped A). The
    // forms the pick leaves behind are not lost: the import's completion
    // re-runs [`reconcile_worn_gear`], which re-derives the still-missing
    // forms from the wearer's slots.
    let mut requests: Vec<(EntityId, Vec<u32>)> = Vec::new();
    for (wearer, batch) in changes {
        if world.get::<Dead>(*wearer).is_some() {
            continue;
        }
        let mut forms: Vec<u32> = Vec::new();
        for change in batch {
            if !change.equipped {
                forms.retain(|form_id| *form_id != change.item_form_id);
                continue;
            }
            let has_root = gear_roots.iter().any(|&(owner, _, form_id)| {
                owner == *wearer && form_id == change.item_form_id
            });
            if has_root || forms.contains(&change.item_form_id) {
                continue;
            }
            forms.push(change.item_form_id);
        }
        if forms.is_empty() {
            continue;
        }
        match requests.iter_mut().find(|(w, _)| w == wearer) {
            Some((_, queued)) => queued.extend(forms),
            None => requests.push((*wearer, forms)),
        }
    }
    if requests.is_empty() {
        return;
    }
    let Some(index_resource) = world.try_resource::<crate::cell_loader::LoadedCellIndex>()
    else {
        return;
    };
    let index = index_resource.0.clone();
    drop(index_resource);
    let mut inserts: Vec<(EntityId, PendingGearImport)> = Vec::new();
    for (wearer, forms) in requests {
        if world.get::<PendingGearImport>(wearer).is_some() {
            continue;
        }
        let Some(class) = world.get::<ActorBodyClass>(wearer).map(|c| *c) else {
            continue;
        };
        let picked = forms.into_iter().find_map(|form_id| {
            let item = index.items.get(&form_id)?;
            let paths: Vec<String> = byroredux_plugin::equip::resolve_armor_meshes(
                item,
                class.gender,
                class.race_form_id,
                &index,
                index.game,
            )
            .into_iter()
            .map(str::to_owned)
            .collect();
            if paths.is_empty() {
                log::debug!(
                    "mid-life gear: no worn mesh resolved for {form_id:08X} — nothing to import"
                );
                return None;
            }
            Some(PendingGearImport { form_id, paths })
        });
        if let Some(import) = picked {
            inserts.push((wearer, import));
        }
    }
    if inserts.is_empty() {
        return;
    }
    // Interior-mutability insert (the caller is a `&World` Late system), and
    // only after every read guard above has dropped.
    if let Some(mut pending) = world.query_mut::<PendingGearImport>() {
        for (wearer, import) in inserts {
            log::info!(
                "mid-life gear: queueing import of {:08X} ({} mesh{}) on {wearer}",
                import.form_id,
                import.paths.len(),
                if import.paths.len() == 1 { "" } else { "es" },
            );
            pending.insert(wearer, import);
        }
    }
}

/// #5034 — post-load worn-gear reconcile. The event-driven
/// [`equipment_appearance_system`] only acts on `EquipmentEventBatch`
/// transitions, and a load emits none: the player's body root survives the
/// reload carrying the pre-load session's hide markers, and a respawned NPC
/// has `reference_state::restore` overlay the parked `EquipmentSlots` over
/// roots the record outfit just spawned. Both leave third-person gear
/// disagreeing with the restored slots while combat, `GetEquipped` and the
/// save itself agree.
///
/// Diffs the wearer's live non-intrinsic gear roots against the restored
/// `EquipmentSlots` (biped slots — weapons get no mid-life mesh import,
/// see the `equipped_forms` note below) and produces the same three
/// outcomes the
/// event path would, computed from state instead of transitions: reveal a
/// root whose form is equipped but hidden, hide a root whose form is no
/// longer equipped but visible, and queue a [`PendingGearImport`] for an
/// equipped form with no root at all. Dead wearers stay skipped (death
/// reconciliation owns corpse appearance), and the reveal half only lifts
/// `NpcAppearanceHidden` — which composes with the separate
/// `HiddenFirstPerson` view marker — so a load in first person cannot
/// un-hide the body. Called once per restored wearer; an import finishes
/// across frames in [`GearImportLoader::step_imports`], which chains this
/// reconcile again on completion so a wearer restored with several
/// root-less equipped forms imports them one per frame, the same cadence
/// the runtime event path gives a multi-equip burst.
pub(crate) fn reconcile_worn_gear(world: &World, wearer: EntityId) {
    reconcile_worn_gear_excluding(world, wearer, &[]);
}

/// The forms `wearer` is wearing right now: every occupied biped slot
/// resolved through the live inventory, a zero-count row not worn, in slot
/// order and deduped. `None` when the wearer carries no `EquipmentSlots` or
/// no `Inventory` — the slots cannot say what is worn, which is not the
/// same as "nothing is worn".
fn equipped_forms(world: &World, wearer: EntityId) -> Option<Vec<u32>> {
    // #7468 — copy the occupied rows and drop `EquipmentSlots` before taking `Inventory`: the pair is taken through
    // `query_2_mut_mut`, in `TypeId` order, so no read may overlap the two by hand.
    let occupied: Vec<_> = world
        .get::<EquipmentSlots>(wearer)?
        .occupants
        .iter()
        .filter_map(|slot| *slot)
        .collect();
    let inventory = world.get::<Inventory>(wearer)?;
    let mut forms: Vec<u32> = Vec::new();
    for stack in occupied.into_iter().filter_map(|index| inventory.get(index)) {
        if stack.count > 0 && !forms.contains(&stack.base_form_id) {
            forms.push(stack.base_form_id);
        }
    }
    Some(forms)
}

/// [`reconcile_worn_gear`] with the forms whose import already failed held out
/// of the import half. Without the exclusion the reconcile would re-queue the
/// same dead end every frame; with it, the forms *behind* the failures still get
/// their turn (#5031).
///
/// `failed_forms` is the wearer's **whole** failed set, not just the latest
/// failure (#5721): with two failing forms A and B, excluding only the one that
/// just failed re-queued the other, and the two alternated one attempt per frame
/// for as long as the wearer held both. [`GearImportLoader`] owns that set.
fn reconcile_worn_gear_excluding(world: &World, wearer: EntityId, failed_forms: &[u32]) {
    if world.get::<Dead>(wearer).is_some() {
        return;
    }
    // Equipped form ids: every occupied biped slot, resolved through the
    // wearer's live inventory — a zero-count row is not worn. Collected in
    // slot order (deduped), so the import half's `missing` list is
    // deterministic — pre-#5266 this was a `HashSet`, and which form the
    // one-slot import queue picked varied from run to run. The weapon slot
    // is deliberately NOT part of this set: no spawn arm and no mid-life
    // path ever gives a weapon a mesh (`NpcEquipmentPart` roots come only
    // from `armor_to_spawn` and the armor import), so the wielded form sat
    // in `missing` on every call and — winning the old first-request-wins
    // queue — starved real armor imports of the single slot forever.
    // Nothing equipped means no reconcile: a stripped actor keeps
    // exactly the bare-skin look it was saved with.
    let equipped_forms: Vec<u32> = equipped_forms(world, wearer).unwrap_or_default();
    let roots: Vec<(EntityId, u32)> = world
        .query::<NpcEquipmentPart>()
        .map(|parts| {
            parts
                .iter()
                .filter(|(_, part)| part.actor == wearer && !part.intrinsic_skin)
                .map(|(root, part)| (root, part.form_id))
                .collect()
        })
        .unwrap_or_default();
    // Hide/reveal half — only where visibility disagrees with the slots.
    // The event path always stamps a whole root's subtree uniformly, so
    // "any mesh unhidden" is the root's visibility. Walks are collected
    // before the marker write for the same guard hygiene the event path
    // uses (the write goes through interior mutability, the caller being
    // a `&World`).
    let mut walks: Vec<(Vec<EntityId>, bool)> = Vec::new();
    for (root, form_id) in &roots {
        let expected_visible = equipped_forms.contains(form_id);
        let meshes = mesh_entities_under(world, *root);
        let hidden = meshes
            .iter()
            .all(|&entity| world.get::<NpcAppearanceHidden>(entity).is_some());
        if expected_visible && hidden {
            walks.push((meshes, false));
        } else if !expected_visible && !hidden {
            walks.push((meshes, true));
        }
    }
    if !walks.is_empty() {
        let Some(mut markers) = world.query_mut::<NpcAppearanceHidden>() else {
            return;
        };
        for (entities, hide) in walks {
            for entity in entities {
                if hide {
                    markers.insert(entity, NpcAppearanceHidden);
                } else {
                    markers.remove(entity);
                }
            }
        }
    }
    // Import half — equipped forms with no root. The change list is
    // synthesized in memory, never planted as an `EquipmentEventBatch`:
    // consumers treat that marker as a runtime transition, and a load is
    // not one.
    let missing: Vec<byroredux_scripting::EquipmentChange> = equipped_forms
        .iter()
        .filter(|form_id| !roots.iter().any(|&(_, form)| form == **form_id))
        .filter(|form_id| !failed_forms.contains(form_id))
        .map(|&form_id| byroredux_scripting::EquipmentChange {
            item_form_id: form_id,
            equipped: true,
        })
        .collect();
    if missing.is_empty() {
        return;
    }
    let root_triples: Vec<(EntityId, EntityId, u32)> = roots
        .into_iter()
        .map(|(root, form_id)| (wearer, root, form_id))
        .collect();
    queue_midlife_imports(world, &[(wearer, missing)], &root_triples);
}

fn finish(world: &mut World, actor: EntityId) {
    if !fully_looted(world, actor) {
        return;
    }
    let Some(appearance) = world.get_mut::<NpcLootAppearance>(actor) else {
        return;
    };
    if appearance.finished || appearance.failed || appearance.next_part != appearance.parts.len() {
        return;
    }
    let old = appearance.original_roots.clone();
    let new = appearance.staged_roots.clone();
    appearance.finished = true;
    for root in old {
        set_hidden(world, root, true);
    }
    for root in new {
        set_hidden(world, root, false);
    }
    log::info!("npc.loot-appearance: restored body and hid worn gear actor={actor}");
}

/// Shared main-thread archive providers for the appearance loaders (#5061).
///
/// [`LootAppearanceLoader`] and [`GearImportLoader`] each used to lazily
/// open their own `build_texture_provider` / `build_material_provider` pair:
/// the first mid-life equip re-opened every mesh and texture archive (headers
/// and file tables) on the main thread during gameplay, and the session kept
/// a second and third resident copy of those tables plus a second BGSM cache.
/// One instance is owned by `App` and lent to both loaders' `step`s — they
/// run back-to-back on the main thread (`app_events.rs`), so a plain shared
/// borrow needs no resource registration and no world-guard juggling with
/// `load_nif_bytes_with_skeleton`'s `&mut World`.
#[derive(Default)]
pub(crate) struct AppearanceProviders {
    providers: Option<(Vec<String>, TextureProvider, MaterialProvider)>,
}

impl AppearanceProviders {
    /// Texture + material providers for the current args, opening the
    /// archives on first use and reusing them for every later call with the
    /// same args (the args cannot change mid-process; the key re-check keeps
    /// the loaders' old per-step validation for free).
    fn for_args(&mut self, args: &[String]) -> (&TextureProvider, &mut MaterialProvider) {
        if self
            .providers
            .as_ref()
            .is_none_or(|(key, _, _)| key.as_slice() != args)
        {
            self.providers = Some((
                args.to_vec(),
                crate::asset_provider::build_texture_provider(args),
                crate::asset_provider::build_material_provider(args),
            ));
        }
        let (_, textures, materials) = self.providers.as_mut().unwrap();
        (textures, materials)
    }
}

/// Main-thread archive providers are opened lazily and reused across actors.
#[derive(Default)]
pub(crate) struct LootAppearanceLoader {}

impl LootAppearanceLoader {
    /// At most one NIF per frame, after the scheduler and save/cell drains.
    pub(crate) fn step(
        &mut self,
        world: &mut World,
        ctx: &mut VulkanContext,
        providers: &mut AppearanceProviders,
    ) {
        let Some(actor) = next_actor(world) else {
            return;
        };
        let (part, skeleton) = {
            let appearance = world.get::<NpcLootAppearance>(actor).unwrap();
            (
                appearance.parts.get(appearance.next_part).cloned(),
                appearance.skeleton.clone(),
            )
        };
        let Some(part) = part else {
            // NIF imports queue DDS data; the frame renderer does not drain
            // it. This loader owns its batch just like the cell/loose loaders.
            if ctx.texture_registry.pending_dds_upload_count() != 0 {
                let Some(allocator) = ctx.allocator.as_ref() else {
                    world.get_mut::<NpcLootAppearance>(actor).unwrap().failed = true;
                    log::warn!(
                        "npc.loot-appearance: no texture allocator; retaining outfit actor={actor}"
                    );
                    return;
                };
                if let Err(error) = ctx.texture_registry.flush_pending_uploads(
                    &ctx.device,
                    allocator,
                    &ctx.graphics_queue,
                    ctx.transfer_pool,
                    &ctx.transfer_fence,
                ) {
                    world.get_mut::<NpcLootAppearance>(actor).unwrap().failed = true;
                    log::warn!("npc.loot-appearance: texture upload failed; retaining outfit actor={actor}: {error:#}");
                    return;
                }
            }
            if !ctx.mesh_registry.is_geometry_dirty()
                && ctx.texture_registry.pending_dds_upload_count() == 0
            {
                finish(world, actor);
            }
            return;
        };
        // A cell-owned actor is required: every newly created entity must be
        // registered for the ordinary unload path, even after partial failure.
        let Some(cell) = world.get::<CellRoot>(actor).map(|cell| cell.0) else {
            return;
        };
        if skeleton.is_empty() {
            world.get_mut::<NpcLootAppearance>(actor).unwrap().failed = true;
            log::warn!("npc.loot-appearance: missing skeleton map; retaining outfit actor={actor}");
            return;
        }
        let args = crate::cli_args::effective_args();
        let (textures, materials) = providers.for_args(&args);
        let Some(bytes) = textures.extract_mesh(&part.path) else {
            world.get_mut::<NpcLootAppearance>(actor).unwrap().failed = true;
            log::warn!(
                "npc.loot-appearance: missing {}; retaining outfit actor={actor}",
                part.path
            );
            return;
        };
        // #6320 — a restored hand gets the wrist-cut blend its spawn-time
        // import had, against the skin the actor wears now.
        let hand_seams = if super::seam_blend::is_hand_part(&part.path) {
            restore_seam_context(world, actor, textures, materials)
        } else {
            None
        };
        let mut tone_sampler = super::seam_blend::ToneSampler::new(world, textures);
        let first = world.next_entity_id();
        // #6128 — the restored piece gets the skin its spawn-time import had.
        let body_texture = part
            .body_texture
            .as_deref()
            .map(|texture| world.resource_mut::<StringPool>().intern(texture));
        let mut restore_hook = |scene: &mut byroredux_nif::import::ImportedScene| {
            if let Some(texture) = body_texture {
                set_body_base_color(scene, texture);
            }
            if let Some(context) = hand_seams.as_deref() {
                let stats = super::seam_blend::blend_hand_scene_seams(
                    scene,
                    &part.path,
                    part.body_texture.as_deref(),
                    context,
                    &mut |texture, uv| tone_sampler.sample(texture, uv),
                );
                log::debug!(
                    "npc.loot-appearance: actor={actor} '{}' seam blend matched {} edge vertices, toned {}",
                    part.path,
                    stats.matched_vertices,
                    stats.toned_vertices,
                );
            }
        };
        let pre_spawn: Option<&mut dyn FnMut(&mut byroredux_nif::import::ImportedScene)> =
            (body_texture.is_some() || hand_seams.is_some())
                .then_some(&mut restore_hook as &mut dyn FnMut(&mut _));
        let (meshes, root, _) = load_nif_bytes_with_skeleton(
            world,
            ctx,
            &bytes,
            &part.path,
            textures,
            Some(materials),
            Some(&skeleton),
            part.tint.as_deref(),
            pre_spawn,
        );
        let last = world.next_entity_id();
        crate::cell_loader::stamp_cell_root_range(world, cell, first, last);
        // A failed import may have created partial entities. Hide the entire
        // range, not just a returned root, until cell teardown can release it.
        for entity in first..last {
            if world.get::<MeshHandle>(entity).is_some() {
                world.insert(entity, NpcAppearanceHidden);
            }
        }
        if let Some(root) = root {
            super::resumable::parent_part(world, actor, root);
            let appearance = world.get_mut::<NpcLootAppearance>(actor).unwrap();
            appearance.staged_roots.push(root);
            if meshes > 0 {
                appearance.next_part += 1;
                return;
            }
        }
        world.get_mut::<NpcLootAppearance>(actor).unwrap().failed = true;
        log::warn!(
            "npc.loot-appearance: body import failed {}; retaining outfit actor={actor}",
            part.path
        );
    }
}

/// The seam context a restored hand blends against (#6320): the spawn's bone
/// binds, and as neighbours the body pieces worn since spawn plus every piece
/// the restore brings back (whatever order they load in). Built once per
/// actor; `None` when the actor was not spawned with seam blending.
fn restore_seam_context(
    world: &mut World,
    actor: EntityId,
    textures: &TextureProvider,
    materials: &mut MaterialProvider,
) -> Option<Arc<super::seam_blend::SeamContext>> {
    let (bone_binds, sources) = {
        let appearance = world.get::<NpcLootAppearance>(actor)?;
        let seams = appearance.seams.as_ref()?;
        if let Some(context) = &seams.context {
            return Some(context.clone());
        }
        let restored = appearance
            .parts
            .iter()
            .map(|part| (part.path.clone(), part.body_texture.clone()));
        (
            seams.bone_binds.clone(),
            seams.worn_body.iter().cloned().chain(restored).collect::<Vec<_>>(),
        )
    };
    let mut context = super::seam_blend::SeamContext {
        bone_binds,
        ..Default::default()
    };
    context.add_skin_neighbors(world, textures, Some(materials), sources);
    let context = Arc::new(context);
    if let Some(seams) = world
        .get_mut::<NpcLootAppearance>(actor)
        .and_then(|appearance| appearance.seams.as_mut())
    {
        seams.context = Some(context.clone());
    }
    Some(context)
}

/// The player's body root when `wearer` is the player, `None` for any other
/// wearer. Mid-life player gear parents under the body root — not the
/// capsule — so it turns with the body's facing yaw and `set_player_view`'s
/// `HiddenFirstPerson` restamp (which walks the body root's subtree) covers
/// it exactly like spawn-time gear.
fn player_gear_parent(world: &World, wearer: EntityId) -> Option<EntityId> {
    let player = crate::systems::PlayerEntity::get(world)?;
    (player == wearer).then_some(())?;
    world
        .try_resource::<crate::player_body::PlayerBodyRootEntity>()
        .and_then(|attached| attached.0)
}

/// P3 mid-life gear import — drains [`PendingGearImport`] at one NIF per
/// frame, mirroring [`LootAppearanceLoader`]'s DDS-flush posture and drawing
/// from the same shared [`AppearanceProviders`] (#5061). The difference is
/// the reveal: these meshes are worn *now*, so a
/// successful import attaches immediately (no staged-hidden wait) — the only
/// hiding is the player's view gate, via the same `HiddenFirstPerson` marker
/// `set_player_view` restamps. Cell-owned wearers (NPCs) stamp the import
/// into their cell's release range; the player has no `CellRoot` — their
/// gear outlives cells exactly like the body it hangs from.
#[derive(Default)]
pub(crate) struct GearImportLoader {
    /// #5721 — per wearer, the equipped forms whose mid-life import already
    /// failed (the mesh is missing from every loaded archive, or the NIF did not
    /// import). The reconcile chain holds all of them out, so a dead end is
    /// tried once instead of being re-queued behind the next failure. Runtime
    /// scratch like the queue it guards: never serialised, and rebuilt empty on
    /// load.
    failed_forms: std::collections::HashMap<EntityId, Vec<u32>>,
}

impl GearImportLoader {
    /// Record that `form_id`'s import just failed on `wearer` and return the
    /// wearer's whole failed set to hold out of the next reconcile.
    ///
    /// The set is pruned to forms still worn before it is returned: an item that
    /// was unequipped is no longer a dead end that needs holding out, and a
    /// wearer whose slots cannot be read (despawned, or a bare actor) drops its
    /// entry entirely. A fresh equip event queues its import directly rather than
    /// through the reconcile, so a re-equipped item is attempted again even if it
    /// failed earlier.
    fn hold_out(&mut self, world: &World, wearer: EntityId, form_id: u32) -> Vec<u32> {
        let entry = self.failed_forms.entry(wearer).or_default();
        if !entry.contains(&form_id) {
            entry.push(form_id);
        }
        self.failed_set(world, wearer)
    }

    /// The wearer's failed set, pruned to the forms still worn (see
    /// [`Self::hold_out`]). Empty when nothing has failed.
    fn failed_set(&mut self, world: &World, wearer: EntityId) -> Vec<u32> {
        match equipped_forms(world, wearer) {
            Some(worn) => {
                let Some(entry) = self.failed_forms.get_mut(&wearer) else {
                    return Vec::new();
                };
                entry.retain(|form| worn.contains(form));
                if entry.is_empty() {
                    self.failed_forms.remove(&wearer);
                    return Vec::new();
                }
                entry.clone()
            }
            None => {
                self.failed_forms.remove(&wearer);
                Vec::new()
            }
        }
    }

    /// Drop the failed sets of wearers whose slots can no longer be read (#6446).
    ///
    /// [`Self::failed_set`] only prunes the wearer it is asked about, and entity
    /// ids are never recycled, so an NPC that streams out with a still-worn
    /// failed piece would otherwise keep its entry until process exit. This runs
    /// once per [`Self::step`] over the (small, usually empty) map, one wearer's
    /// storage reads at a time.
    fn prune_unreadable_wearers(&mut self, world: &World) {
        if self.failed_forms.is_empty() {
            return;
        }
        self.failed_forms.retain(|&wearer, _| equipped_forms(world, wearer).is_some());
    }

    pub(crate) fn step(
        &mut self,
        world: &mut World,
        ctx: &mut VulkanContext,
        providers: &mut AppearanceProviders,
    ) {
        self.prune_unreadable_wearers(world);
        self.step_releases(world, ctx);
        self.step_imports(world, ctx, providers);
    }

    /// #5028 — drain [`PendingGearRelease`]: despawn each released form's
    /// gear subtree through `cell_loader::unload::release_entities`, the
    /// same GPU-handle + despawn path cell teardown uses, so an item that
    /// left the inventory frees its geometry / BLAS / texture refcounts
    /// instead of staying hidden-resident until shutdown.
    fn step_releases(&mut self, world: &mut World, ctx: &mut VulkanContext) {
        let pending: Vec<(EntityId, Vec<u32>)> = world
            .query::<crate::npc_spawn::PendingGearRelease>()
            .map(|query| {
                query
                    .iter()
                    .map(|(wearer, release)| (wearer, release.form_ids.clone()))
                    .collect()
            })
            .unwrap_or_default();
        for (wearer, form_ids) in pending {
            world.remove::<crate::npc_spawn::PendingGearRelease>(wearer);
            let released_forms = form_ids.len();
            for form_id in form_ids {
                let roots: Vec<EntityId> = world
                    .query::<NpcEquipmentPart>()
                    .map(|parts| {
                        parts
                            .iter()
                            .filter(|&(root, part)| {
                                part.actor == wearer
                                    && part.form_id == form_id
                                    && !part.intrinsic_skin
                                    // Only un-stamped roots belong to this
                                    // path; a cell-stamped root (an NPC's)
                                    // releases with its cell range.
                                    && world.get::<CellRoot>(root).is_none()
                            })
                            .map(|(root, _)| root)
                            .collect()
                    })
                    .unwrap_or_default();
                for root in roots {
                    let victims = subtree_entities_under(world, root);
                    crate::cell_loader::unload::release_entities(world, ctx, &victims, "gear release");
                }
            }
            log::info!(
                "mid-life gear: released worn meshes of {} form(s) from {wearer}",
                released_forms,
            );
        }
    }

    fn step_imports(
        &mut self,
        world: &mut World,
        ctx: &mut VulkanContext,
        providers: &mut AppearanceProviders,
    ) {
        let Some((wearer, import)) = world.query::<PendingGearImport>().and_then(|query| {
            query
                .iter()
                .next()
                .map(|(wearer, import)| (wearer, import.clone()))
        }) else {
            return;
        };
        if world.get::<Dead>(wearer).is_some() {
            // Died mid-import: death reconciliation owns the appearance now.
            world.remove::<PendingGearImport>(wearer);
            return;
        }
        // #5031 — the request is a snapshot of the equip, and the slots can
        // move on before (or between the paths of) a multi-ARMA drain: the
        // item was unequipped, or displaced by another. Re-check the live
        // slots before every path so an unequipped item never gets a worn
        // mesh attached; whatever is worn now and still root-less is
        // re-derived by the reconcile. A wearer whose slots cannot be read
        // keeps the request as queued.
        if equipped_forms(world, wearer).is_some_and(|forms| !forms.contains(&import.form_id)) {
            world.remove::<PendingGearImport>(wearer);
            log::debug!(
                "mid-life gear: {:08X} no longer equipped on {wearer}; dropping its import",
                import.form_id,
            );
            let failed = self.failed_set(world, wearer);
            reconcile_worn_gear_excluding(world, wearer, &failed);
            return;
        }
        let Some(bones) = world
            .get::<NpcSkeletonBones>(wearer)
            .map(|bones| bones.0.clone())
        else {
            world.remove::<PendingGearImport>(wearer);
            log::warn!("mid-life gear: no retained skeleton map on {wearer}; skipping import");
            return;
        };
        let Some(path) = import.paths.first().cloned() else {
            world.remove::<PendingGearImport>(wearer);
            return;
        };
        let args = crate::cli_args::effective_args();
        let (textures, materials) = providers.for_args(&args);
        let Some(bytes) = textures.extract_mesh(&path) else {
            world.remove::<PendingGearImport>(wearer);
            log::warn!("mid-life gear: missing {path}; item {wearer} wears no mesh for it");
            let failed = self.hold_out(world, wearer, import.form_id);
            reconcile_worn_gear_excluding(world, wearer, &failed);
            return;
        };
        let first = world.next_entity_id();
        let (meshes, root, _) = load_nif_bytes_with_skeleton(
            world,
            ctx,
            &bytes,
            &path,
            textures,
            Some(materials),
            Some(&bones),
            None,
            None,
        );
        let last = world.next_entity_id();
        let Some(root) = root.filter(|_| meshes > 0) else {
            // A failed import may leave partial entities — hide the whole
            // range so nothing draws unparented (same posture as the corpse
            // loader); cell teardown releases them. A wearer with no cell
            // (the player) has no teardown to lean on, so #5028 releases the
            // partial range immediately instead of parking hidden entities
            // nothing can reach later.
            match world.get::<CellRoot>(wearer).map(|cell| cell.0) {
                Some(cell) => {
                    crate::cell_loader::stamp_cell_root_range(world, cell, first, last);
                    for entity in first..last {
                        if world.get::<MeshHandle>(entity).is_some() {
                            world.insert(entity, NpcAppearanceHidden);
                        }
                    }
                }
                None => {
                    let victims: Vec<EntityId> = (first..last).collect();
                    crate::cell_loader::unload::release_entities(world, ctx, &victims, "gear release");
                }
            }
            world.remove::<PendingGearImport>(wearer);
            log::warn!("mid-life gear: import failed {path}; item stays meshless");
            // Chained with the failed form excluded (#5031): a plain re-run
            // would re-queue this same dead end every frame, but the forms
            // behind it must not stall on it.
            let failed = self.hold_out(world, wearer, import.form_id);
            reconcile_worn_gear_excluding(world, wearer, &failed);
            return;
        };

        // Visual-only for the player: strip any bhk-derived collision the
        // import created, exactly like the body attach does.
        let parent_target = player_gear_parent(world, wearer);
        if parent_target.is_some() {
            for entity in first..last {
                world.remove::<CollisionShape>(entity);
                world.remove::<RigidBodyData>(entity);
            }
        }
        super::resumable::parent_part(world, parent_target.unwrap_or(wearer), root);
        if let Some(cell) = world.get::<CellRoot>(wearer).map(|cell| cell.0) {
            crate::cell_loader::stamp_cell_root_range(world, cell, first, last);
        }
        world.insert(
            root,
            NpcEquipmentPart {
                actor: wearer,
                form_id: import.form_id,
                intrinsic_skin: false,
                hidden_biped_mask: 0,
            },
        );

        // The player's view gate: in first person the new meshes start
        // hidden under the same marker `set_player_view` owns, so the next
        // toggle reveals them with the rest of the body. NPCs (and the
        // third-person player) wear the import immediately.
        let first_person = parent_target.is_some()
            && world
                .try_resource::<crate::player_body::PlayerCameraView>()
                .map(|view| *view == crate::player_body::PlayerCameraView::FirstPerson)
                .unwrap_or(true);
        if first_person {
            for entity in first..last {
                if world.get::<MeshHandle>(entity).is_some() {
                    world.insert(entity, crate::player_body::HiddenFirstPerson);
                }
            }
        }

        let mut remaining = import.paths;
        remaining.remove(0);
        if remaining.is_empty() {
            world.remove::<PendingGearImport>(wearer);
        } else {
            if let Some(pending) = world.get_mut::<PendingGearImport>(wearer) {
                pending.paths = remaining;
            }
            return;
        }
        // NIF imports queue DDS data; flush the batch once the last path is
        // in, so the new mesh has its textures the frame it first draws.
        if ctx.texture_registry.pending_dds_upload_count() != 0
            && let Some(allocator) = ctx.allocator.as_ref()
                && let Err(error) = ctx.texture_registry.flush_pending_uploads(
                    &ctx.device,
                    allocator,
                    &ctx.graphics_queue,
                    ctx.transfer_pool,
                    &ctx.transfer_fence,
                ) {
                    log::warn!("mid-life gear: texture upload failed: {error:#}");
                }
        log::info!("mid-life gear: imported {path} for {wearer} (form {:08X})", import.form_id);
        // #5034 — a load can restore several equipped forms that have no
        // root, but the pending slot takes one import at a time. Re-running
        // the reconcile now (root exists, slots unchanged) queues the next
        // root-less form for the following frame — the same one-per-frame
        // cadence a multi-equip burst gets from the runtime event path. The
        // failed set still applies (#5721): without it each success re-queued
        // every earlier dead end for one more attempt.
        let failed = self.failed_set(world, wearer);
        reconcile_worn_gear_excluding(world, wearer, &failed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #6320 — a restored hand blends against what the actor wears once its
    /// outfit is taken: the body pieces worn since spawn plus the restored
    /// ones, on the spawn's bone binds. The context is built once per actor.
    #[test]
    fn restored_hands_blend_against_the_worn_and_restored_skin() {
        use crate::scene_import_cache::SceneImportCache;
        use byroredux_core::math::Mat4;
        use byroredux_nif::import::{ImportedBone, ImportedMesh, ImportedScene, ImportedSkin};

        fn skin_scene(texture: byroredux_core::string::FixedString) -> Arc<ImportedScene> {
            let mut mesh = ImportedMesh::from_geometry(
                vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                Vec::new(),
                vec![[0.0, 0.0, 1.0]; 3],
                Vec::new(),
                vec![[0.5, 0.5]; 3],
                vec![0, 1, 2],
            );
            mesh.material.textures.base_color = Some(texture);
            mesh.skin = Some(ImportedSkin {
                bones: vec![ImportedBone {
                    name: "Bip01".into(),
                    bind_inverse: Mat4::IDENTITY.to_cols_array_2d(),
                    bounding_sphere: [0.0; 4],
                }],
                vertex_bone_indices: vec![[0; 4]; 3],
                vertex_bone_weights: vec![[1.0, 0.0, 0.0, 0.0]; 3],
                ..Default::default()
            });
            Arc::new(ImportedScene {
                nodes: Vec::new(),
                meshes: vec![mesh],
                particle_emitters: Vec::new(), bsx_flags: None, bs_bound: None,
                phantom_bounds: None, attach_points: None, child_attach_connections: None,
                furniture_markers: Vec::new(), embedded_clip: None, ragdoll: None, lights: Vec::new(),
            })
        }

        let mut world = World::new();
        world.register::<NpcLootAppearance>();
        world.insert_resource(StringPool::new());
        world.insert_resource(SceneImportCache::new());
        let skin = world.resource_mut::<StringPool>().intern("textures\\characters\\male\\upperbody.dds");
        for path in ["legs.nif", "upperbody.nif", "lefthand.nif"] {
            world.resource_mut::<SceneImportCache>().insert(path.into(), Some(skin_scene(skin)));
        }
        let spawn = super::super::seam_blend::SeamContext {
            bone_binds: HashMap::from([("bip01".to_string(), Mat4::IDENTITY)]),
            ..Default::default()
        };
        let actor = world.spawn();
        world.insert(
            actor,
            NpcLootAppearance {
                parts: vec![RestorePart::body("upperbody.nif"), RestorePart::body("lefthand.nif")],
                seams: Some(RestoreSeams::new(&spawn, vec![("legs.nif".to_string(), None)])),
                ..Default::default()
            },
        );

        let textures = TextureProvider::new();
        let mut materials = MaterialProvider::new();
        let context = restore_seam_context(&mut world, actor, &textures, &mut materials).expect("seam context");
        let mut sources: Vec<&str> = context.neighbors.iter().map(|n| n.source.as_str()).collect();
        sources.sort();
        assert_eq!(sources, ["lefthand.nif", "legs.nif", "upperbody.nif"]);
        let again = restore_seam_context(&mut world, actor, &textures, &mut materials).unwrap();
        assert!(Arc::ptr_eq(&context, &again), "built once, shared by the second hand");

        // An actor spawned without seam blending gets no restore blend.
        let plain = world.spawn();
        world.insert(plain, NpcLootAppearance::default());
        assert!(restore_seam_context(&mut world, plain, &textures, &mut materials).is_none());
    }

    /// #6131 — a race / head / eye texture the NPC hooks put on a mesh reads as
    /// `runtime-override` in `tex.*` / `mat.dump`, not as the NIF's own slot;
    /// the label survives the conversion the mesh spawn applies.
    #[test]
    fn an_npc_texture_override_is_labelled_a_runtime_override() {
        use crate::components::MaterialTextureSource;
        use byroredux_nif::import::{ImportedMesh, ImportedTextureSource};

        let mut mesh = ImportedMesh::from_geometry(
            vec![[0.0; 3]], Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(),
        );
        let mut pool = byroredux_core::string::StringPool::new();
        let authored = pool.intern("textures/characters/imperial/upperbody.dds");
        mesh.material.textures.base_color = Some(authored);
        assert_eq!(mesh.material.texture_sources.base_color, ImportedTextureSource::NifTextureSet);

        let race_skin = pool.intern("textures/characters/dunmer/upperbody.dds");
        override_base_color(&mut mesh, race_skin);
        assert_eq!(mesh.material.textures.base_color, Some(race_skin));
        assert_eq!(mesh.material.texture_sources.base_color, ImportedTextureSource::RuntimeOverride);
        assert_eq!(
            MaterialTextureSource::from(mesh.material.texture_sources.base_color),
            MaterialTextureSource::RuntimeOverride,
        );
        // Only the overridden role: the normal map keeps whatever it had.
        assert_eq!(mesh.material.texture_sources.normal, ImportedTextureSource::NifTextureSet);
    }

    /// #6090 / #6477 — the race skin lands on the SKIN meshes only. FO3's
    /// `upperbody.nif` carries the underwear (`armor\underwear\`), the gore
    /// caps (`gore\`) and the skin (`characters\…`) side by side; Oblivion's
    /// carries its underwear / groin cover in the skin's own folder. The
    /// import boundary flags the skin ([`ImportedMaterial::character_skin`]);
    /// the hook paints exactly the flagged meshes, whatever the pool holds.
    #[test]
    fn race_skin_overrides_only_the_skin_meshes() {
        use byroredux_nif::import::ImportedMesh;

        let make = |path: &str, pool: &mut byroredux_core::string::StringPool| {
            let mut mesh =
                ImportedMesh::from_geometry(vec![[0.0; 3]], Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
            mesh.material.textures.base_color = Some(pool.intern(path));
            mesh.material.character_skin = byroredux_nif::import::is_character_skin_texture(path);
            mesh
        };
        let mut pool = byroredux_core::string::StringPool::new();
        let authored = [
            "textures\\armor\\underwear\\underwearm.dds",
            "textures\\gore\\meatcapgore01.dds",
            "textures\\characters\\male\\upperbodymale.dds",
            "textures\\characters\\imperial\\female\\underwear.dds",
            "textures\\characters\\imperial\\male\\groinmale.dds",
        ];
        let mut scene = byroredux_nif::import::ImportedScene {
            nodes: Vec::new(),
            meshes: authored.iter().map(|path| make(path, &mut pool)).collect(),
            particle_emitters: Vec::new(), bsx_flags: None, bs_bound: None,
            phantom_bounds: None, attach_points: None, child_attach_connections: None,
            furniture_markers: Vec::new(), embedded_clip: None, ragdoll: None, lights: Vec::new(),
        };
        let race_skin = pool.intern("textures\\characters\\ghoul\\upperbodymale.dds");
        super::set_body_base_color(&mut scene, race_skin);
        for (i, path) in authored.iter().enumerate() {
            let expect = if i == 2 { race_skin } else { pool.intern(path) };
            assert_eq!(scene.meshes[i].material.textures.base_color, Some(expect), "{path}");
        }
    }

    /// #7780 — a hair mesh whose own texture is absent from the archives is
    /// listed for the record's `ICON`; one whose texture exists, and one with
    /// no base texture, are not.
    #[test]
    fn only_a_hair_mesh_with_an_absent_texture_is_listed_for_the_record_texture() {
        use byroredux_nif::import::ImportedMesh;
        let mut pool = byroredux_core::string::StringPool::new();
        let mut make = |path: Option<&str>| {
            let mut mesh = ImportedMesh::from_geometry(
                vec![[0.0; 3]], Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(),
            );
            mesh.material.textures.base_color = path.map(|p| pool.intern(p));
            mesh
        };
        let meshes = vec![
            make(Some("textures\\grey.dds")),
            make(Some("textures\\characters\\hair\\grey.dds")),
            make(None),
            make(Some("")),
            make(Some("textures\\characters\\hair\\grey_mane.dds")),
        ];
        let scene = byroredux_nif::import::ImportedScene {
            nodes: Vec::new(),
            meshes,
            particle_emitters: Vec::new(), bsx_flags: None, bs_bound: None,
            phantom_bounds: None, attach_points: None, child_attach_connections: None,
            furniture_markers: Vec::new(), embedded_clip: None, ragdoll: None, lights: Vec::new(),
        };
        let held = ["textures\\characters\\hair\\grey.dds"];
        let listed = super::unresolved_base_color_meshes(&scene, &pool, |p| held.contains(&p));
        assert_eq!(listed, vec![0, 4]);
    }

    fn fixture() -> (World, EntityId, EntityId, EntityId, EntityId) {
        let mut world = World::new();
        world.register::<NpcAppearanceHidden>();
        let actor = world.spawn();
        let skeleton = world.spawn();
        let old = world.spawn();
        let new = world.spawn();
        for entity in [skeleton, old, new] {
            super::super::resumable::parent_part(&mut world, actor, entity);
            world.insert(entity, MeshHandle(entity));
        }
        world.insert(actor, Dead);
        world.insert(actor, CellRoot(actor));
        world.insert(actor, Inventory::new());
        world.insert(actor, EquipmentSlots::new());
        world.insert(
            actor,
            NpcLootAppearance {
                parts: vec![RestorePart::body("body.nif")],
                original_roots: vec![old],
                staged_roots: vec![new],
                next_part: 1,
                ..Default::default()
            },
        );
        set_hidden(&mut world, new, true);
        (world, actor, skeleton, old, new)
    }

    #[test]
    fn completed_replacement_switches_meshes_once_without_touching_skeleton() {
        let (mut world, actor, skeleton, old, new) = fixture();
        assert_eq!(next_actor(&world), Some(actor));
        finish(&mut world, actor);
        assert!(world.get::<NpcAppearanceHidden>(old).is_some());
        assert!(world.get::<NpcAppearanceHidden>(new).is_none());
        assert!(world.get::<NpcAppearanceHidden>(skeleton).is_none());
        assert_eq!(world.get::<Parent>(new).unwrap().0, actor);
        assert!(world.get::<Dead>(actor).is_some());
        assert!(next_actor(&world).is_none());
        finish(&mut world, actor);
        assert!(world.get::<NpcAppearanceHidden>(old).is_some());
    }

    #[test]
    fn incomplete_or_failed_body_never_hides_original_outfit() {
        let (mut world, actor, _, old, new) = fixture();
        world.get_mut::<NpcLootAppearance>(actor).unwrap().next_part = 0;
        finish(&mut world, actor);
        assert!(world.get::<NpcAppearanceHidden>(old).is_none());
        assert!(world.get::<NpcAppearanceHidden>(new).is_some());
        let appearance = world.get_mut::<NpcLootAppearance>(actor).unwrap();
        appearance.next_part = 1;
        appearance.failed = true;
        finish(&mut world, actor);
        assert!(world.get::<NpcAppearanceHidden>(old).is_none());
        assert!(next_actor(&world).is_none());
    }

    #[test]
    fn living_actors_remaining_items_and_stale_equipment_are_not_stripped() {
        let (mut world, actor, _, old, _) = fixture();
        world.remove::<Dead>(actor);
        assert!(next_actor(&world).is_none());
        world.insert(actor, Dead);
        world
            .get_mut::<Inventory>(actor)
            .unwrap()
            .push(ItemStack::new(7, 1));
        assert!(next_actor(&world).is_none());
        world.get_mut::<Inventory>(actor).unwrap().items.clear();
        world
            .get_mut::<EquipmentSlots>(actor)
            .unwrap()
            .equip(4, InventoryIndex(0));
        finish(&mut world, actor);
        assert!(next_actor(&world).is_none());
        assert!(world.get::<NpcAppearanceHidden>(old).is_none());
    }

    #[test]
    fn visibility_walk_reaches_nested_meshes_but_not_unrelated_body_parts() {
        let (mut world, actor, skeleton, old, _) = fixture();
        let child = world.spawn();
        world.insert(child, MeshHandle(99));
        add_child(&mut world, old, child);
        // A malformed child cycle must not hang the reconciliation step.
        add_child(&mut world, child, old);
        finish(&mut world, actor);
        assert!(world.get::<NpcAppearanceHidden>(child).is_some());
        assert!(world.get::<NpcAppearanceHidden>(skeleton).is_none());
        assert!(world.get::<NpcAppearanceHidden>(actor).is_none());
    }

    // ── P3 live re-equip reconcile ─────────────────────────────────────

    use byroredux_scripting::{EquipmentChange, EquipmentEventBatch};

    /// A living actor with two gear roots (FormIDs 0xAAA, 0xBBB) and one
    /// intrinsic-skin root, all carrying `NpcEquipmentPart` ownership the
    /// spawn paths stamp.
    fn equip_fixture() -> (World, EntityId, EntityId, EntityId, EntityId) {
        let mut world = World::new();
        world.register::<NpcAppearanceHidden>();
        world.register::<NpcEquipmentPart>();
        world.register::<EquipmentEventBatch>();
        let actor = world.spawn();
        let gear_a = world.spawn();
        let gear_b = world.spawn();
        let skin = world.spawn();
        for (root, form_id, intrinsic) in [
            (gear_a, 0xAAAu32, false),
            (gear_b, 0xBBB, false),
            (skin, 0xAAA, true),
        ] {
            world.insert(root, MeshHandle(root));
            world.insert(
                root,
                NpcEquipmentPart {
                    actor,
                    form_id,
                    intrinsic_skin: intrinsic,
                    hidden_biped_mask: 0,
                },
            );
        }
        (world, actor, gear_a, gear_b, skin)
    }

    #[test]
    fn unequip_hides_only_the_named_gear_roots() {
        let (mut world, actor, gear_a, gear_b, skin) = equip_fixture();
        world.insert(
            actor,
            EquipmentEventBatch(vec![EquipmentChange {
                item_form_id: 0xAAA,
                equipped: false,
            }]),
        );
        equipment_appearance_system(&world, 0.0);
        assert!(
            world.get::<NpcAppearanceHidden>(gear_a).is_some(),
            "the unequipped item's meshes must hide"
        );
        assert!(world.get::<NpcAppearanceHidden>(gear_b).is_none());
        assert!(
            world.get::<NpcAppearanceHidden>(skin).is_none(),
            "race skin is a body layer, not gear"
        );
    }

    #[test]
    fn re_equipping_reveals_what_the_unequip_hid() {
        let (mut world, actor, gear_a, _, _) = equip_fixture();
        world.insert(
            actor,
            EquipmentEventBatch(vec![EquipmentChange {
                item_form_id: 0xAAA,
                equipped: false,
            }]),
        );
        equipment_appearance_system(&world, 0.0);
        world.insert(
            actor,
            EquipmentEventBatch(vec![EquipmentChange {
                item_form_id: 0xAAA,
                equipped: true,
            }]),
        );
        equipment_appearance_system(&world, 0.0);
        assert!(
            world.get::<NpcAppearanceHidden>(gear_a).is_none(),
            "re-equipping the same item reveals its spawn-time meshes"
        );
    }

    #[test]
    fn dead_wearers_and_unknown_items_are_untouched() {
        let (mut world, actor, gear_a, _, _) = equip_fixture();
        world.insert(actor, Dead);
        world.insert(
            actor,
            EquipmentEventBatch(vec![EquipmentChange {
                item_form_id: 0xAAA,
                equipped: false,
            }]),
        );
        equipment_appearance_system(&world, 0.0);
        assert!(
            world.get::<NpcAppearanceHidden>(gear_a).is_none(),
            "death reconciliation owns dead actors' appearance"
        );

        let (mut world, actor, gear_a, _, _) = equip_fixture();
        world.insert(
            actor,
            EquipmentEventBatch(vec![EquipmentChange {
                item_form_id: 0xCCC,
                equipped: false,
            }]),
        );
        equipment_appearance_system(&world, 0.0);
        assert!(world.get::<NpcAppearanceHidden>(gear_a).is_none());
    }

    // ── P3 mid-life gear import ──

    /// An FNV-shaped ARMO: the worn mesh lives on `common.model_path`
    /// (the legacy branch of `resolve_armor_meshes`, no ARMA dispatch).
    fn legacy_armor(form_id: u32, model_path: &str) -> byroredux_plugin::esm::records::ItemRecord {
        use byroredux_plugin::esm::records::common::CommonItemFields;
        use byroredux_plugin::esm::records::{ItemKind, ItemRecord};
        ItemRecord {
            form_id,
            common: CommonItemFields {
                model_path: model_path.to_string(),
                ..Default::default()
            },
            kind: ItemKind::Armor {
                female_model_path: String::new(),
                biped_flags: 0x4,
                dt: 0.0,
                dr: 0,
                health: 0,
                armor_rating_x100: 0,
                equip_type: 0,
                armor_type: None,
                armatures: Vec::new(),
            },
        }
    }

    fn install_index(world: &mut World, form_id: u32, model_path: &str) {
        let mut index = byroredux_plugin::esm::records::EsmIndex {
            game: byroredux_plugin::esm::reader::GameKind::Fallout3NV,
            ..Default::default()
        };
        index
            .items
            .insert(form_id, legacy_armor(form_id, model_path));
        world.insert_resource(crate::cell_loader::LoadedCellIndex(Arc::new(index)));
    }

    #[test]
    fn equipped_item_without_a_root_queues_a_midlife_import() {
        use super::super::{ActorBodyClass, PendingGearImport};
        use byroredux_plugin::equip::Gender;

        let mut world = World::new();
        world.register::<EquipmentEventBatch>();
        world.register::<PendingGearImport>();
        world.register::<super::super::ActorBodyClass>();
        let wearer = world.spawn();
        world.insert(
            wearer,
            ActorBodyClass {
                gender: Gender::Male,
                race_form_id: 0xD7,
            },
        );
        world.insert(
            wearer,
            EquipmentEventBatch(vec![EquipmentChange {
                item_form_id: 0xABC,
                equipped: true,
            }]),
        );
        install_index(&mut world, 0xABC, r"meshes\armor\cuirass.nif");

        equipment_appearance_system(&world, 1.0 / 60.0);

        let pending = world
            .get::<PendingGearImport>(wearer)
            .expect("an equip with no spawn-time root must queue its import");
        assert_eq!(pending.form_id, 0xABC);
        assert_eq!(pending.paths, vec![r"meshes\armor\cuirass.nif"]);
    }

    /// #5034 — the load reconcile produces the event path's three outcomes
    /// from state alone: reveal an equipped-but-hidden root, hide an
    /// unequipped-but-visible root, queue an import for an equipped form
    /// with no root — with no `EquipmentEventBatch` in the world.
    #[test]
    fn load_reconcile_diffs_roots_against_restored_slots() {
        use super::super::{ActorBodyClass, PendingGearImport};
        use byroredux_plugin::equip::Gender;

        let mut world = World::new();
        world.register::<NpcAppearanceHidden>();
        world.register::<PendingGearImport>();
        world.register::<super::super::ActorBodyClass>();
        world.register::<EquipmentEventBatch>();
        let wearer = world.spawn();
        world.insert(
            wearer,
            Inventory {
                items: vec![ItemStack::new(0xAAA, 1), ItemStack::new(0xCCC, 1)],
            },
        );
        let mut slots = EquipmentSlots::new();
        slots.equip(0b1, InventoryIndex(0));
        // #5266 — the weapon slot is not part of the reconcile's equipped
        // set (weapons never get a mid-life mesh import), so the import
        // half's root-less form rides a biped slot. The real-weapon stall
        // this test used to paper over is pinned separately, in
        // `load_reconcile_with_a_real_weapon_queues_armor_in_slot_order`.
        slots.equip(0b100, InventoryIndex(1));
        world.insert(wearer, slots);
        world.insert(
            wearer,
            ActorBodyClass {
                gender: Gender::Male,
                race_form_id: 0xD7,
            },
        );
        // 0xCCC (the hand-slot row) has no root: the reconcile must queue
        // its worn-mesh import, which needs an index entry to resolve a
        // mesh from.
        install_index(&mut world, 0xCCC, r"meshes\armor\gauntlet.nif");

        let mesh_under = |world: &mut World, root: EntityId, form_id: u32| {
            let mesh = world.spawn();
            super::super::resumable::parent_part(world, root, mesh);
            world.insert(mesh, MeshHandle(mesh));
            world.insert(
                root,
                NpcEquipmentPart {
                    actor: wearer,
                    form_id,
                    intrinsic_skin: false,
                    hidden_biped_mask: 0,
                },
            );
            mesh
        };

        // Equipped armor whose meshes the pre-load session hid (a saved
        // unequip-then-re-equip, or a boot --load body): must be revealed.
        let equipped_root = world.spawn();
        let equipped_mesh = mesh_under(&mut world, equipped_root, 0xAAA);
        world.insert(equipped_mesh, NpcAppearanceHidden);
        // A root for a form the restored slots no longer equip: must be
        // hidden.
        let unequipped_root = world.spawn();
        let unequipped_mesh = mesh_under(&mut world, unequipped_root, 0xBBB);

        reconcile_worn_gear(&world, wearer);

        assert!(
            world.get::<NpcAppearanceHidden>(equipped_mesh).is_none(),
            "a root whose form is equipped must be revealed"
        );
        assert!(
            world.get::<NpcAppearanceHidden>(unequipped_mesh).is_some(),
            "a root whose form is no longer equipped must be hidden"
        );
        let pending = world
            .get::<PendingGearImport>(wearer)
            .expect("an equipped form with no root must queue its import");
        assert_eq!(pending.form_id, 0xCCC);
        assert_eq!(pending.paths, vec![r"meshes\armor\gauntlet.nif"]);
        // No synthetic batch leaked into the world for other consumers.
        assert!(world.query::<EquipmentEventBatch>().unwrap().iter().next().is_none());
    }

    /// #5266 — a WEAP record the way the ESM parser builds one: NOT an
    /// `ItemKind::Armor`, so `resolve_armor_meshes` returns no paths for it.
    fn legacy_weapon(form_id: u32) -> byroredux_plugin::esm::records::ItemRecord {
        use byroredux_plugin::esm::records::common::CommonItemFields;
        use byroredux_plugin::esm::records::{ItemKind, ItemRecord};
        ItemRecord {
            form_id,
            common: CommonItemFields::default(),
            kind: ItemKind::weapon_stub(12, 0),
        }
    }

    fn install_items(world: &mut World, items: Vec<byroredux_plugin::esm::records::ItemRecord>) {
        let mut index = byroredux_plugin::esm::records::EsmIndex {
            game: byroredux_plugin::esm::reader::GameKind::Fallout3NV,
            ..Default::default()
        };
        for item in items {
            index.items.insert(item.form_id, item);
        }
        world.insert_resource(crate::cell_loader::LoadedCellIndex(Arc::new(index)));
    }

    /// #5266 (GAME-D1-2026-10-05-01) — a loaded player with a REAL WEAP in
    /// the weapon slot plus two root-less armors must deterministically
    /// queue the first armor in slot order. Pre-fix the weapon form sat in
    /// `missing` on every call (weapons never get a mid-life mesh import),
    /// `missing` came out of a `HashSet`, and the one-request queue let the
    /// weapon win the slot and resolve to nothing — nothing imported, the
    /// success-chained reconcile never ran, and the third-person gear
    /// varied from run to run.
    #[test]
    fn load_reconcile_with_a_real_weapon_queues_armor_in_slot_order() {
        use super::super::{ActorBodyClass, PendingGearImport};
        use byroredux_plugin::equip::Gender;

        let mut world = World::new();
        world.register::<NpcAppearanceHidden>();
        world.register::<PendingGearImport>();
        world.register::<super::super::ActorBodyClass>();
        world.register::<EquipmentEventBatch>();
        let wearer = world.spawn();
        world.insert(
            wearer,
            Inventory {
                items: vec![
                    ItemStack::new(0xAAA, 1), // cuirass, no root
                    ItemStack::new(0xBBB, 1), // helmet, no root
                    ItemStack::new(0xDDD, 1), // the wielded pistol
                ],
            },
        );
        let mut slots = EquipmentSlots::new();
        slots.equip(0b1, InventoryIndex(0));
        slots.equip(0b100, InventoryIndex(1));
        slots.equip_weapon(InventoryIndex(2));
        world.insert(wearer, slots);
        world.insert(
            wearer,
            ActorBodyClass {
                gender: Gender::Male,
                race_form_id: 0xD7,
            },
        );
        install_items(
            &mut world,
            vec![
                legacy_armor(0xAAA, r"meshes\armor\cuirass.nif"),
                legacy_armor(0xBBB, r"meshes\armor\helmet.nif"),
                legacy_weapon(0xDDD),
            ],
        );

        reconcile_worn_gear(&world, wearer);

        let pending = world
            .get::<PendingGearImport>(wearer)
            .expect("the first root-less armor must queue its import");
        assert_eq!(
            pending.form_id, 0xAAA,
            "slot order decides: the cuirass before the helmet, never the weapon"
        );
        assert_eq!(pending.paths, vec![r"meshes\armor\cuirass.nif"]);
    }

    /// #5266 — the same stall on the runtime event path: an equip burst
    /// whose weapon change precedes an armor change must still queue the
    /// armor. Pre-fix the first-request-wins pick chose the WEAP, whose
    /// resolve is empty, and the batch was discarded with nothing queued
    /// and no chained reconcile to retry it.
    #[test]
    fn an_equip_burst_with_a_weapon_change_still_queues_the_armor() {
        use super::super::{ActorBodyClass, PendingGearImport};
        use byroredux_plugin::equip::Gender;

        let mut world = World::new();
        world.register::<EquipmentEventBatch>();
        world.register::<PendingGearImport>();
        world.register::<super::super::ActorBodyClass>();
        let wearer = world.spawn();
        world.insert(
            wearer,
            ActorBodyClass {
                gender: Gender::Male,
                race_form_id: 0xD7,
            },
        );
        install_items(
            &mut world,
            vec![legacy_armor(0xABC, r"meshes\armor\cuirass.nif"), legacy_weapon(0xDDD)],
        );
        world.insert(
            wearer,
            EquipmentEventBatch(vec![
                EquipmentChange {
                    item_form_id: 0xDDD,
                    equipped: true,
                },
                EquipmentChange {
                    item_form_id: 0xABC,
                    equipped: true,
                },
            ]),
        );

        equipment_appearance_system(&world, 1.0 / 60.0);

        let pending = world
            .get::<PendingGearImport>(wearer)
            .expect("the armor behind a weapon change must still queue");
        assert_eq!(pending.form_id, 0xABC);
        assert_eq!(pending.paths, vec![r"meshes\armor\cuirass.nif"]);
    }

    /// A wearer holding `forms` (one stack each) with the armor `forms`
    /// equipped into distinct biped bits, no roots, and every form indexed
    /// as a legacy armor.
    fn wearer_with_slots(forms: &[u32]) -> (World, EntityId) {
        use super::super::{ActorBodyClass, PendingGearImport};
        use byroredux_plugin::equip::Gender;

        let mut world = World::new();
        world.register::<NpcAppearanceHidden>();
        world.register::<PendingGearImport>();
        world.register::<super::super::ActorBodyClass>();
        world.register::<EquipmentEventBatch>();
        let wearer = world.spawn();
        world.insert(
            wearer,
            Inventory {
                items: forms.iter().map(|&form| ItemStack::new(form, 1)).collect(),
            },
        );
        let mut slots = EquipmentSlots::new();
        for (index, _) in forms.iter().enumerate() {
            slots.equip(1 << index, InventoryIndex(index as u32));
        }
        world.insert(wearer, slots);
        world.insert(
            wearer,
            ActorBodyClass {
                gender: Gender::Male,
                race_form_id: 0xD7,
            },
        );
        install_items(
            &mut world,
            forms
                .iter()
                .map(|&form| legacy_armor(form, &format!(r"meshes\armor\{form:x}.nif")))
                .collect(),
        );
        (world, wearer)
    }

    /// #5031 — a batch is a transition log: `[equip A, equip B, unequip A]`
    /// (B displaced A) imports B. Pre-fix the unequipped A won the slot as
    /// the first root-less equip and was drawn while B was dropped.
    #[test]
    fn an_unequip_in_the_batch_cancels_the_queued_equip() {
        use super::super::PendingGearImport;

        let (mut world, wearer) = wearer_with_slots(&[0xBBB]);
        // A (0xAAA) was equipped then displaced; only B is still worn.
        world.insert(
            wearer,
            EquipmentEventBatch(vec![
                EquipmentChange { item_form_id: 0xAAA, equipped: true },
                EquipmentChange { item_form_id: 0xBBB, equipped: true },
                EquipmentChange { item_form_id: 0xAAA, equipped: false },
            ]),
        );
        // 0xAAA must resolve too, or the test would pass for the wrong reason.
        install_items(
            &mut world,
            vec![
                legacy_armor(0xAAA, r"meshes\armor\a.nif"),
                legacy_armor(0xBBB, r"meshes\armor\b.nif"),
            ],
        );

        equipment_appearance_system(&world, 1.0 / 60.0);

        let pending = world
            .get::<PendingGearImport>(wearer)
            .expect("the still-worn B must queue");
        assert_eq!(pending.form_id, 0xBBB);
    }

    /// #5031 — a two-item batch keeps one request per wearer, but the second
    /// item is not lost: once the first import completes (its root exists),
    /// the chained reconcile queues the item the batch left behind.
    #[test]
    fn the_second_item_of_a_batch_follows_once_the_first_import_completes() {
        use super::super::PendingGearImport;

        let (mut world, wearer) = wearer_with_slots(&[0xAAA, 0xBBB]);
        world.insert(
            wearer,
            EquipmentEventBatch(vec![
                EquipmentChange { item_form_id: 0xAAA, equipped: true },
                EquipmentChange { item_form_id: 0xBBB, equipped: true },
            ]),
        );
        equipment_appearance_system(&world, 1.0 / 60.0);
        assert_eq!(world.get::<PendingGearImport>(wearer).unwrap().form_id, 0xAAA);

        // The loader finished A: the pending request is gone, A has a root.
        world.remove::<PendingGearImport>(wearer);
        let root = world.spawn();
        world.insert(
            root,
            NpcEquipmentPart {
                actor: wearer,
                form_id: 0xAAA,
                intrinsic_skin: false,
                hidden_biped_mask: 0,
            },
        );
        reconcile_worn_gear(&world, wearer);
        assert_eq!(
            world.get::<PendingGearImport>(wearer).unwrap().form_id,
            0xBBB,
            "the item the batch left behind must queue next"
        );
    }

    /// #5031 — a form whose import failed at the file level is held out of
    /// the chained reconcile, so the forms behind it are not stalled and the
    /// dead end is not re-queued every frame.
    #[test]
    fn a_failed_import_does_not_stall_the_forms_behind_it() {
        use super::super::PendingGearImport;

        let (world, wearer) = wearer_with_slots(&[0xAAA, 0xBBB]);

        reconcile_worn_gear_excluding(&world, wearer, &[0xAAA]);
        assert_eq!(world.get::<PendingGearImport>(wearer).unwrap().form_id, 0xBBB);

        // With only the failed form left, nothing queues.
        let (world, wearer) = wearer_with_slots(&[0xAAA]);
        reconcile_worn_gear_excluding(&world, wearer, &[0xAAA]);
        assert!(world.get::<PendingGearImport>(wearer).is_none());
    }

    /// #5721 — two forms that both fail must not ping-pong. Excluding only the
    /// latest failure re-queued the earlier one, so A, B, A, B… ran one attempt
    /// per frame for as long as the wearer held both. Drives the loader's own
    /// bookkeeping through the same sequence `step_imports` runs: fail, chain,
    /// fail, chain — and asserts the queue empties.
    #[test]
    fn two_failing_forms_empty_the_queue_instead_of_alternating() {
        use super::super::PendingGearImport;

        let (mut world, wearer) = wearer_with_slots(&[0xAAA, 0xBBB]);
        let mut loader = GearImportLoader::default();

        // The reconcile queues the first root-less form.
        reconcile_worn_gear(&world, wearer);
        assert_eq!(world.get::<PendingGearImport>(wearer).unwrap().form_id, 0xAAA);

        // A fails: the request is removed and the chain holds A out → B queues.
        world.remove::<PendingGearImport>(wearer);
        let failed = loader.hold_out(&world, wearer, 0xAAA);
        reconcile_worn_gear_excluding(&world, wearer, &failed);
        assert_eq!(world.get::<PendingGearImport>(wearer).unwrap().form_id, 0xBBB);

        // B fails: the chain must hold out BOTH, so nothing re-queues.
        world.remove::<PendingGearImport>(wearer);
        let failed = loader.hold_out(&world, wearer, 0xBBB);
        assert_eq!(failed, vec![0xAAA, 0xBBB]);
        reconcile_worn_gear_excluding(&world, wearer, &failed);
        assert!(
            world.get::<PendingGearImport>(wearer).is_none(),
            "the earlier failure re-entered the queue: the cycle has no terminus"
        );

        // Later chains (a success elsewhere, an unequip re-check) keep honouring it.
        let again = loader.failed_set(&world, wearer);
        reconcile_worn_gear_excluding(&world, wearer, &again);
        assert!(world.get::<PendingGearImport>(wearer).is_none());
    }

    /// #5721 — the failed set follows the slots: an unequipped form leaves it
    /// (it is no longer a dead end to hold out), and a wearer whose slots cannot
    /// be read drops the entry rather than leaking it.
    #[test]
    fn the_failed_set_is_pruned_to_forms_still_worn() {
        let (mut world, wearer) = wearer_with_slots(&[0xAAA, 0xBBB]);
        let mut loader = GearImportLoader::default();
        loader.hold_out(&world, wearer, 0xAAA);
        assert_eq!(loader.hold_out(&world, wearer, 0xBBB), vec![0xAAA, 0xBBB]);

        // Slot 1 holds the first form (as in `equipped_forms_reads_live_slots…`).
        world.get_mut::<EquipmentSlots>(wearer).unwrap().unequip(1);
        assert_eq!(loader.failed_set(&world, wearer), vec![0xBBB]);

        let bare = world.spawn();
        assert!(loader.hold_out(&world, bare, 0xCCC).is_empty());
        assert!(!loader.failed_forms.contains_key(&bare), "an unreadable wearer keeps no entry");
    }

    /// #6446 — a wearer that streams out (despawns) with a failed piece still
    /// worn must not keep its entry for the session: the per-step prune drops it
    /// without the wearer ever hitting another failed import.
    #[test]
    fn a_despawned_wearers_failed_set_is_reclaimed() {
        let (mut world, wearer) = wearer_with_slots(&[0xAAA, 0xBBB]);
        let (_, survivor) = {
            let survivor = world.spawn();
            let slots = world.get::<EquipmentSlots>(wearer).unwrap().clone();
            let inventory = world.get::<Inventory>(wearer).unwrap().clone();
            world.insert(survivor, slots);
            world.insert(survivor, inventory);
            ((), survivor)
        };
        let mut loader = GearImportLoader::default();
        loader.hold_out(&world, wearer, 0xAAA);
        loader.hold_out(&world, survivor, 0xBBB);
        assert_eq!(loader.failed_forms.len(), 2);

        // Nothing changed: both wearers are still readable, both entries stay.
        loader.prune_unreadable_wearers(&world);
        assert_eq!(loader.failed_forms.len(), 2);

        world.despawn(wearer);
        loader.prune_unreadable_wearers(&world);
        assert!(!loader.failed_forms.contains_key(&wearer), "a despawned wearer leaked its entry");
        assert!(loader.failed_forms.contains_key(&survivor), "a live wearer lost its entry");
    }

    /// #5031 — the loader's mid-drain re-check reads the live slots:
    /// `equipped_forms` names what is worn now, and is `None` (not "nothing
    /// worn") for a wearer whose slots cannot be read.
    #[test]
    fn equipped_forms_reads_live_slots_and_distinguishes_unreadable() {
        let (mut world, wearer) = wearer_with_slots(&[0xAAA, 0xBBB]);
        // #7468 — this pair is taken through `query_2_mut_mut`, in `TypeId` order. Recording this build's order
        // first makes the lock-order detector fail the gather if it nests the two the other way.
        drop(world.query_2_mut_mut::<Inventory, EquipmentSlots>());
        assert_eq!(equipped_forms(&world, wearer), Some(vec![0xAAA, 0xBBB]));

        world.get_mut::<EquipmentSlots>(wearer).unwrap().unequip(1);
        assert_eq!(equipped_forms(&world, wearer), Some(vec![0xBBB]));

        let bare = world.spawn();
        assert_eq!(equipped_forms(&world, bare), None);
    }

    #[test]
    fn unequip_rooted_and_dead_wearers_never_queue() {
        use super::super::{ActorBodyClass, PendingGearImport};
        use byroredux_plugin::equip::Gender;

        let mut world = World::new();
        world.register::<EquipmentEventBatch>();
        world.register::<PendingGearImport>();
        world.register::<super::super::ActorBodyClass>();
        let wearer = world.spawn();
        world.insert(
            wearer,
            ActorBodyClass {
                gender: Gender::Male,
                race_form_id: 0xD7,
            },
        );
        install_index(&mut world, 0xABC, r"meshes\armor\cuirass.nif");
        // A spawned root for the same form: the reveal path owns this equip.
        let root = world.spawn();
        world.insert(
            root,
            NpcEquipmentPart {
                actor: wearer,
                form_id: 0xABC,
                intrinsic_skin: false,
                hidden_biped_mask: 0,
            },
        );
        world.insert(
            wearer,
            EquipmentEventBatch(vec![EquipmentChange {
                item_form_id: 0xABC,
                equipped: true,
            }]),
        );
        equipment_appearance_system(&world, 1.0 / 60.0);
        assert!(world.get::<PendingGearImport>(wearer).is_none());

        // A dead wearer queues nothing (death reconciliation owns appearance).
        let mut world = World::new();
        world.register::<EquipmentEventBatch>();
        world.register::<PendingGearImport>();
        world.register::<super::super::ActorBodyClass>();
        world.register::<Dead>();
        let corpse = world.spawn();
        world.insert(corpse, Dead);
        world.insert(
            corpse,
            ActorBodyClass {
                gender: Gender::Male,
                race_form_id: 0xD7,
            },
        );
        install_index(&mut world, 0xABC, r"meshes\armor\cuirass.nif");
        world.insert(
            corpse,
            EquipmentEventBatch(vec![EquipmentChange {
                item_form_id: 0xABC,
                equipped: true,
            }]),
        );
        equipment_appearance_system(&world, 1.0 / 60.0);
        assert!(world.get::<PendingGearImport>(corpse).is_none());
    }

}

#[cfg(test)]
mod shared_providers_tests {
    use super::*;

    /// #5061 — the two appearance loaders must draw from ONE provider set:
    /// a second call with the same args returns the same, already-opened
    /// providers instead of rebuilding (the old per-loader `providers` fields
    /// re-opened every archive on the first mid-life equip and kept a resident
    /// copy of the archive tables + BGSM cache per loader).
    #[test]
    fn appearance_providers_are_built_once_and_shared() {
        let mut providers = AppearanceProviders::default();
        let args = vec!["byroredux".to_string()];

        let (textures, _) = providers.for_args(&args);
        let first = textures as *const TextureProvider;
        let (textures, _) = providers.for_args(&args);
        assert!(
            std::ptr::eq(first, textures),
            "same args must reuse the opened providers, not rebuild them"
        );
    }
}

// ── #5028 — gear release on leaves-inventory ─────────────────────────
#[cfg(test)]
mod gear_release_tests {
    use super::*;
    use byroredux_scripting::{EquipmentEventBatch, ItemEventBatch, ItemTransfer};

    /// A cellless wearer (the player's shape) with one imported gear root
    /// (0xAAA) and one intrinsic skin root, an inventory that no longer
    /// holds 0xAAA, and a leaves-transfer for it.
    fn release_fixture() -> (World, EntityId, EntityId, EntityId) {
        let mut world = World::new();
        world.register::<NpcAppearanceHidden>();
        world.register::<NpcEquipmentPart>();
        world.register::<EquipmentEventBatch>();
        world.register::<ItemEventBatch>();
        world.register::<crate::npc_spawn::PendingGearRelease>();
        let actor = world.spawn();
        let gear = world.spawn();
        let skin = world.spawn();
        for (root, form_id, intrinsic) in [(gear, 0xAAAu32, false), (skin, 0xAAA, true)] {
            world.insert(root, MeshHandle(root));
            world.insert(
                root,
                NpcEquipmentPart {
                    actor,
                    form_id,
                    intrinsic_skin: intrinsic,
                    hidden_biped_mask: 0,
                },
            );
        }
        world.insert(actor, Inventory::new());
        world.insert(
            actor,
            ItemEventBatch(vec![ItemTransfer {
                item_form_id: 0xAAA,
                count: 1,
                added: false,
                stolen: false,
            }]),
        );
        (world, actor, gear, skin)
    }

    #[test]
    fn leaving_the_inventory_queues_release_for_cellless_wearers() {
        let (world, actor, _, _) = release_fixture();
        equipment_appearance_system(&world, 0.0);
        let pending = world
            .get::<crate::npc_spawn::PendingGearRelease>(actor)
            .expect("the left item's gear root must queue for release");
        assert_eq!(pending.form_ids, vec![0xAAA]);
    }

    #[test]
    fn cell_owned_wearers_still_release_through_their_cell_range() {
        let (mut world, actor, _, _) = release_fixture();
        world.insert(actor, CellRoot(actor));
        equipment_appearance_system(&world, 0.0);
        assert!(
            world
                .get::<crate::npc_spawn::PendingGearRelease>(actor)
                .is_none(),
            "a cell-stamped wearer's gear leaves with its cell's range"
        );
    }

    #[test]
    fn still_held_or_dead_wearers_keep_their_meshes() {
        let (mut world, actor, _, _) = release_fixture();
        world
            .get_mut::<Inventory>(actor)
            .unwrap()
            .push(ItemStack::new(0xAAA, 1));
        equipment_appearance_system(&world, 0.0);
        assert!(world.get::<crate::npc_spawn::PendingGearRelease>(actor).is_none());

        let (mut world, actor, _, _) = release_fixture();
        world.insert(actor, Dead);
        equipment_appearance_system(&world, 0.0);
        assert!(
            world.get::<crate::npc_spawn::PendingGearRelease>(actor).is_none(),
            "death reconciliation owns a dead wearer's appearance"
        );
    }

    /// #5268 — a zeroed same-base row (the zero-in-place convention) must
    /// not read as "still held": only a row with `count > 0` blocks the
    /// release, else a `Stack` transfer's zeroed source row would keep the
    /// wearer's mesh resident forever.
    #[test]
    fn a_zeroed_same_base_row_does_not_count_as_still_held() {
        let (mut world, actor, _, _) = release_fixture();
        world
            .get_mut::<Inventory>(actor)
            .unwrap()
            .push(ItemStack::new(0xAAA, 0));
        equipment_appearance_system(&world, 0.0);
        let pending = world
            .get::<crate::npc_spawn::PendingGearRelease>(actor)
            .expect("a zeroed row is not still held — release must queue");
        assert_eq!(pending.form_ids, vec![0xAAA]);
    }

    /// The release target is the FULL subtree (nodes and meshes), not just
    /// the mesh entities — despawning only meshes would strand the gear's
    /// intermediate NiNodes under the body root forever.
    #[test]
    fn release_victims_span_the_whole_gear_subtree() {
        let (mut world, _actor, gear, _) = release_fixture();
        let node = world.spawn();
        let leaf = world.spawn();
        world.insert(leaf, MeshHandle(leaf));
        add_child(&mut world, gear, node);
        add_child(&mut world, node, leaf);
        // A malformed cycle must not hang the walk.
        add_child(&mut world, leaf, gear);

        let victims = subtree_entities_under(&world, gear);
        for expected in [gear, node, leaf] {
            assert!(
                victims.contains(&expected),
                "subtree walk must reach {expected} (got {victims:?})"
            );
        }
    }
}
