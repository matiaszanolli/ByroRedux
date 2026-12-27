---
description: "Deep audit of the ECS — storage backends, queries, world, systems, resources"
---

# ECS Audit

Read `_audit-common.md` and `_audit-severity.md` for shared protocol.

Scope: `crates/core/src/ecs/` (one file per concern: `storage.rs` traits, `packed.rs` / `sparse_set.rs`
backends, `world.rs`, `query.rs`, `resource.rs`, `scheduler.rs`, `access.rs`, `lock_tracker.rs`,
`systems.rs` transform propagation, `hierarchy.rs`), its `components/` + `resources/` trees, the
`crates/core/src/animation/` runtime (Dim 9), and scheduler *registration* in `byroredux/src/boot/schedule/`.
Owner map: _audit-owners.md. Gameplay-system logic (combat, inventory,
containers/loot, notifications) belongs to `/audit-gameplay`, AI-package and movement behaviour to `/audit-ai`; this audit keeps only ECS *shape* — storage
class, lifecycle, lock/access declaration.

Dimensions run in order of blast radius. Per-dimension `Paths:` / `First step:` let you skip a
dimension whose Paths have no commits since the last report
(`git log --since=<last-report-date> --format='%h %s' -- <Paths>`).

## Dimensions

### 1. Lock Ordering & Deadlock Machinery (HIGHEST blast radius)

Paths: `crates/core/src/ecs/{world,lock_tracker,query,resource}.rs`
First step: `cargo test -p byroredux-core lock_tracker` then `BYRO_LOCK_ORDER_CHECK=1 cargo test -p byroredux-core`
AND `BYRO_LOCK_ORDER_CHECK=1 cargo test -p byroredux-scripting` AND `BYRO_LOCK_ORDER_CHECK=1 cargo test -p byroredux --bin byroredux`
(the pinned toolchain, 1.100.0 since 3c9949ec9 — `rustup which --toolchain 1.100.0 cargo` when a distro cargo shadows the shims; the MSRV floor is 1.97, wasmtime 51, since `2c67d2e88`) — or read the last main run's `cargo test (lock-order detector enabled)`
step conclusion, in the `Test + lock-order detector` job, via `gh run view <id> --json jobs`. **Never skip this step on a delta-scoped run**, even when
this dimension's Paths are unchanged: the process-wide graph is built by every *caller*, and the cycles live in
the binary's graph, not core's — core stayed green through the whole 2026-09-22..28 red streak (#4985, #4982).
A `&mut World` function still records edges the detector cannot tell apart from `&World` ones, so hoisting
several read guards into one block for speed (#4616) reddens the lane. The `-p byroredux` lane went red again
on three production inversions — a gather taking `GlobalTransform` before `Transform` (every mover takes
`Transform` first), a hair head-mount holding `MeshHandle` + `Children` across a `Parent` walk, a seated
restore holding `Furniture` across a `GlobalTransform` read — and was re-greened by #5535 `1cb12fb3d`; a new
multi-storage gather is the regression shape. It recurred within two days: #5713's `cfabdfd6a` called
`collect_subtree` (takes `Children`) while a `MeshHandle` guard was alive in `common_shape_rotation`, re-recording
the `MeshHandle → Children` edge #5535 removed; #5954 `7a4f6c1a2` gathers first, then filters. Test bodies feed the
same graph: #5032 `3bc60e0be` made `cinematic_trio_survives_save_load_round_trip` (`save_io/round_trip_tests.rs`)
and `quest_alias_collection_fill_type_still_declines_not_binds` (`crates/scripting/src/scene/quest_alias_tests.rs`)
drop their first guard before the second acquisition — a test that holds a `ComponentRef`/`ResourceRead` across
another acquisition records a back edge exactly like production code. Core's own `world_tests.rs` did it twice more: #6808 `b88ff14da`
(`resource_2_mut_both_writable` held `ResA`/`ResB` in code order after the TypeId-sorted `resource_2_mut`) and #6809 `80b2a7d56` (the
plain-order query tests held the shared `Health`/`Position` pair that `query_2_mut` users take sorted; they now use private
`PlainA`/`PlainB` fixtures) — the order flips with the build's dependency set, so these reddened only some lanes, ~1 in 100 runs. Nothing may hold a shared fixture pair in plain order.
The lane went red again from `98aa53db9` (the door-fade test) until its fix `4c1d54cc0`: `live_body` / `live_forms`
(`byroredux/src/cell_loader/relocated.rs`) held the `FormIdPool` resource while acquiring the `FormIdComponent` query,
closing a `FormIdComponent → FormIdPool → FormIdComponent` cycle through `fade_in` under `BYRO_LOCK_ORDER_CHECK=1`.
The process-wide order is **`FormIdComponent` before `FormIdPool`** (core's `FormIdPool::entity_with_local`, the save
driver and registry, condition evaluation all keep it); a new site taking the pool first is the regression, and the
lane's red-to-green history is the reason this step is never skipped. The ECS concurrency audit of 2026-11-15 (the first since 08-12)
found five more cycles, all on the main thread (exclusive systems, app / render code), so none could deadlock but each panics the
detector on a real world, and the lane never saw them because no fixture registered both sides: an `eat_sleep` gather taking
`GlobalTransform` before `WalkSpeed`, `submersion_system` keeping a `WaterBedField` guard across the `WaterVolume` write,
`kf_idle_work_pending` holding `ActorCinematicState` while reading `IdleClipCatalog`, the SDK capture taking `Inventory` before
`InventoryCatalog`, and the cell-unload walk taking `AnimatedTextureFlip` after the material / terrain-tile storages — fixed in
`dfcbcafd5` (fixtures `submersion_with_a_bed_field_takes_its_locks_in_one_order`,
`the_diner_gather_takes_walk_speed_before_global_transform`). Exclusive code needs the same order discipline as parallel code.
Two more landed after: #7063 `4cad5d974` (`reset_health`, `crates/scripting/src/obscript_actor_values.rs`, held the `ActorValueNames` guard across `clear_actor_value_damage`, which locks `ActorValues` — every other site takes `ActorValues` first; the names guard now drops at the end of the block that resolves the owned vitals Vec, found only by the full `-p byroredux-scripting` lane) and the M66 door prompt, `populate_candidates` (`byroredux/src/interaction.rs`) nesting `Door` reads inside a `TwoStateActivator` iteration while the motion system takes the pair in `TypeId` order (`4288659fa`, pinned by `door_prompts_and_motion_share_the_lock_order`: snapshot the activators first, then read `Door`).

The directions those cycles settled are now one table, `docs/engine/ecs.md` § Lock-ordering policy → **Settled pairs** (#7365 `86fa4449e`): `InventoryCatalog` → `Inventory`, `WalkSpeed` → `GlobalTransform`, `CreatureActor` → `Furniture` / `Seated` / `GlobalTransform`, `RapierHandles` → `WaterContact` → `ActorVitals`, `ActorValues` → `ActorValueNames`, `FormIdComponent` → `FormIdPool`, `QuestStageState` → the resources the VM's natives read (`QuestOwnScripts`, `QuestScriptInstances`, `PackageRegistry`, `TriggerOccupancyState`; #7471 `b7822141e`),
`FormIdComponent` / `FormIdPool` → `CellRoot` (#7469 `8b25bada8`), `WeatherDataRes` → `CellLightingRes` / `SkyParamsRes`, with `SkyParamsRes` / `CellLightingRes` never held together (#7473 `4ec9346b2`, found by reading the code), each with its site. `Inventory` / `EquipmentSlots` has no fixed direction and is never overlapped by hand: writers take it through
`query_2_mut_mut` (`TypeId` order), a reader copies from one and drops it first (#7468 `5f5dbc586`; it recurred in `weight_of_equipped`, `6b689accf`). The three `BYRO_LOCK_ORDER_CHECK` lanes are what pin a pair, so check a new multi-storage gather against the table first and add a row when a cycle fix settles a new direction.
The same 2026-11-28 batch also closed a same-thread re-acquire that panicked in release too (`hit_event_system` held `EquippedWeapon` across `OnHit` delivery, #7467 `2b6b5daf7`: copy what a script handler needs before delivering to it), a `StringPool` → `Name` → `Children` walk inverted against the
`Children` → `Name` → pool order (#7470 `624bcbb92`), and overlapping guards in the diagnostic commands and the loading-stage walk (#7474 `33d70b125`, #7475 `978fc7dee`).

The lane's latest red batches: `d6e2f30e5` (13 failing tests; none could deadlock live) — presentation sampling takes
`Ragdoll`, `Transform`, `Parent`, `GlobalTransform` in that order, `Parent` before `Children`, the replay capsule sample
`CharacterController` before `Transform`, character spawn `Transform` before `DoorTeleport`, the door fade reads
`CrossSpaceHop` before its `AnimatedAlpha` write, and `cinematic_horse_route_system` clones `PackageTargetRegistry`
rather than hold it over component locks — and `7fdf24a16` (a crafting bench measurement holding `CraftingSession`
while taking `CraftingBook`). Two more Children-walk inversions closed 2026-12-09: #7806 `4b0ed76d5` (`SpeechTarget::bind` held `Name` and the `StringPool` while `collect_subtree` took `Children`, the reverse of the subtree name map's order; aborted a debug build with the detector in an ordinary actor cell; the placed-water walk in `cell_loader/water.rs` had the same shape) and #7945 `520133db8` (`retry_cinematic_readoption` collected under its `Transform` / `CellRoot` / `Parent` guards; tidying only, no cycle was reachable). #7817's `capture_spawned_item_instances` (`byroredux/src/save_io/live_load.rs`) took `Inventory` before `ItemInstancePool`, the save path's reverse, and closed a cycle in its own test under `BYRO_LOCK_ORDER_CHECK=1` until `4c085efa7` took the pool first.

A wrong lock order is HIGH. This dimension owns the *machinery*; system-level cycles, canonical-order
adherence and CI detector coverage are `/audit-concurrency` Dim 3 and Dim 5.

- **Reentrancy**: the thread-local check (write on a type already held, read while holding write)
  panics in debug AND release. The global ABBA graph is debug-only and opt-in via
  `BYRO_LOCK_ORDER_CHECK=1` (#313). Every `query` / `query_mut` / `resource` / `resource_mut` site in
  `world.rs` must arm a `TrackedRead` / `TrackedWrite` scope, defuse it only AFTER the real lock is
  taken, and untrack in `Drop`.
- **TypeId-sorted pairs**: `query_2_mut`, `query_2_mut_mut`, `resource_2_mut`, `try_resource_2_mut`,
  and the read-only `try_resource_2` (#6101 `824c620a5`) acquire in `TypeId` order AND arm tracker scopes in
  the same order (arming in parameter order re-opens #313 — a caller spelling `<B, A>` then looks like ABBA).
  Each `assert_ne!`s `A == B`; a silent self-deadlock is the regression. `try_resource_2_mut` and
  `try_resource_2` check BOTH existences before taking EITHER lock (#465). Two nested single `try_resource`
  reads of a pair that some other site takes through a `*_2` helper are the #6101 shape: `TypeId`s move with the
  unified feature set, so the inversion reddens only the build configuration that hashes the pair the other way
  (it surfaced in the multi-crate `-p byroredux-core -p byroredux-physics -p byroredux-scripting --lib` lane);
  pinned by `try_resource_2_does_not_deadlock_against_resource_2_mut` (`crates/core/src/ecs/world_tests.rs`).
- **Tracker internals** (each pinned by tests in `lock_tracker.rs` — read them, do not re-derive):
  `record_and_check` runs BEFORE the incoming `LockState` row is inserted, on the fresh-acquire AND
  recursive-read paths (#2384/#3696; `is_clean()` true after a caught ABBA panic); `GRAPH` lock
  poison is recovered with `unwrap_or_else(|poison| poison.into_inner())`, never `.expect` (#2385 —
  an `.expect` blinds the detector after its first correct catch); a recursive read is a deduplicated
  `log::warn!`, not a reject (#2386/#3249: `recursive_read_warns_once_and_continues`), and it names the *user's*
  call site because `Location::caller()` is captured in `track_read` itself, outside the `LOCKS.with` closure
  (#6502 `2f82711c9`, `recursive_read_warning_names_the_users_call_site`); the warning prints the second read's stack when
  `RUST_BACKTRACE` is set, which names the first guard's holder, and a per-thread counter
  (`recursive_read_warnings_on_this_thread`, `pub`, #6615 `6af13ef37`) lets a test in another crate assert a path takes no
  nested read (`select_info` held `QuestStageState` across `evaluate()`, which re-reads it); `CommandRegistry` is the one
  type whose read re-entry is contractual (`help` under a dispatch) and is skipped by `recursive_read_is_permitted` so it
  does not spend the type-per-thread warning budget (#6617 `bcab15f47`,
  `the_command_registry_may_be_re_read_without_a_warning`; a write still panics); the `held_others`
  snapshot is gated on `cfg(debug_assertions)` AND `global_order::is_enabled()` (#823/#3680) so a
  detector-off debug build allocates nothing.
- **Poison**: every acquisition resolves `PoisonError` through `storage_lock_poisoned` /
  `storage_lock_poisoned_erased` / `resource_lock_poisoned` (`world.rs`) — re-panic loud with the type
  name. `despawn` uses the erased variant fed by the `type_names` side-table (#466); dropping either
  loses the type name in every panic.

### 2. Storage Correctness & Change Tracking

Paths: `crates/core/src/ecs/{packed,sparse_set,storage}.rs`, `crates/core/src/ecs/components/{transform,global_transform,hierarchy,scene_flags,world_bound}.rs`
First step: `grep -rn 'type Storage = PackedStorage' crates byroredux --include='*.rs' | grep -v test`

- **PackedStorage census**: production users are exactly `Transform`, `GlobalTransform`, `WorldBound`,
  `SceneFlags` (plus test-only types in `packed.rs` / `scheduler.rs` / `world_tests.rs`). Any other `PackedStorage` component is a finding unless it is read every frame by
  renderer/physics/animation. Everything sparse (actors, markers, events) is `SparseSetStorage`.
- **SparseSetStorage**: swap-remove repoints the sparse slot of the entity moved into the gap;
  removing the last element takes the no-swap path; re-insert overwrites in place (`swap_remove`,
  `remove_last`, `overwrite`). The sparse index is `SparsePages` (`sparse_set.rs`, #7718 `a3dd81d12`): a
  `u32` slot with an `EMPTY` sentinel, 1 024 ids a page, allocated on first insert. `remove` keeps the page
  (per-frame churn must not allocate); besides `clear_erased`, only `release_unused_index` (via
  `World::shrink_storages`, at load boundaries) frees pages, and it frees by the page's `live` count, so a slot
  write that does not maintain the count drops a live entry at the next release (`swap_remove_across_pages_repoints_the_moved_entry`,
  `release_preserves_live_entries_and_their_dense_indices`, `load_unload_cycle_does_not_accumulate_pages`).
  `DynStorage::heap_bytes` (memory report, `World::storage_heap_bytes`) skips a write-locked storage
  instead of waiting. `World::has_any_component` (`DynStorage::contains_erased`, #7770) also only `try_read`s, and
  counts a write-locked storage as holding the entity; it is the extension save pass's liveness test, walks every
  storage (not for per-frame use), and cannot tell a despawned entity from one never given a component.
- **PackedStorage**: `binary_search` keeps the sorted-by-entity invariant on insert/remove;
  `insert_bulk` is append + one sort and the result stays sorted AND deduplicated (#467);
  `World::insert_batch` still fires the per-item `entity < next_entity` `debug_assert`.
- **Change tracking** (`Component::TRACK_CHANGES`, default `false`): ON for SIXTEEN
  components (`rg -c 'const TRACK_CHANGES: bool = true' crates byroredux`, minus the one `packed.rs` test type) —
  `Transform`, `GlobalTransform`, `Parent`, `Children`, plus `LocalBound`
  (since ad012f9d6), `Material` and `ParticleEmitter` (both since 1d56758ba /
  #3836), `CollisionShape` (`crates/core/src/ecs/components/collision.rs`) + `RapierHandles`
  (`crates/physics`), both since 88c23887b, `RigidBodyData` (same file, #5943 `44f3a4f35`),
  `FormIdComponent`, `PhysicsSourceForm` and `PapyrusReferenceScripts` (#6312 `9290248d6`) and `AnimationPlayer`,
  `AnimationTarget` and `ArchetypeIdle` (#6334 `86ac93e0c`). The sparse ones get only a `structural_generation` bump and no dirty set — #3836's `SceneEffectSoftCache`,
  the incremental world-bound propagation, `physics_sync_system`'s unregistered-shape absence
  cache (`sync.rs`), `trap_contact_system`'s trap → scripted-owner map (`TrapOwnerCache`,
  `byroredux/src/systems/trap_hits.rs`, rebuilt only when the six storages it derives from change membership) and
  `archetype_idle_system`'s settled-pass gate (`byroredux/src/systems/archetype_idle.rs`; its key carries `ArchetypeIdleClips::generation`, so a lazily built clip that lands or fails reopens the pass, and an actor whose entry is `NotBuilt` waits instead of joining `unmatched`, #7720 `3c9951abe`) and
  `FormIdPool::entity_with_local` (`crates/core/src/form_id.rs`, #6338 `ab3a604bf`: the local → entity index the
  Flee / UseWeapon package systems resolve a target through per actor per frame, keyed on `FormIdComponent`'s
  generation + the pool length, behind a leaf `Mutex`; a duplicate id keeps the first entity in storage order,
  `entity_with_local_reuses_its_build_until_the_membership_moves`) consume them. The generation moves on insert (overwrite included) and
  remove, never on `get_mut` — a cache keyed on a field (the trap list on `havok_layer`) goes stale if that
  field is ever edited in place.
  `PackedStorage` keeps a dirty set (may hold duplicates —
  consumers tolerate that); `SparseSetStorage::structural_generation` bumps on insert/remove.
  `drain_dirty_into` preserves capacity (#1371); `take_dirty` hands it away. The `GlobalTransform`
  dirty set has ONE destructive drainer (`make_world_bound_propagation_system`,
  `byroredux/src/systems/bounds.rs`) — a second `take_dirty` / `drain_dirty_into` consumer steals its
  work; other systems must use `get_mut` only where marking dirty is intended (billboards call this
  out). A mutation path that forgets `mark_dirty` silently breaks Dim 6's fast path.
- **Erased removal (per cell unload)**: `clear_erased` releases capacity; `remove_entities_erased`
  early-outs on an empty victim set and, in `PackedStorage`, compacts in place with zero allocations
  (`remove_entities_erased_does_not_reallocate`, #3689) while keeping sort order + dirty marks (#2396).
  A regression is a per-streaming-cycle cost.
- **Wide array components**: serde derives arrays only up to 32 elements, so `EquipmentSlots::occupants`
  (`[Option<InventoryIndex>; MAX_BIPED_SLOTS]`, 64 since #6778 `9405138e9`) serializes through `occupants_serde` as a sequence of
  exactly 64 — a shorter array is an error, not padded; any further widening must keep that adapter and bump the save
  format (`/audit-save` Dim 2). Equip/unequip walk `occupants.iter_mut().enumerate()` against `u64` masks.
- `EntityId` is monotonic and never recycled (`World::spawn` `checked_add` panic #36; `despawn`
  reclaims nothing, #372/#3375). Do not describe it as generational or "fix" it by reuse (dangling
  `Parent` refs go silent). The "generation-keyed" index of #6338 keys on a *storage's* `structural_generation`,
  not on an entity generation.

### 3. Query Borrow Safety & the ECS `unsafe`

Paths: `crates/core/src/ecs/query.rs`, `.github/workflows/ci.yml` (job `ecs-query-miri`)
First step: `grep -n 'unsafe' crates/core/src/ecs/query.rs` (expect exactly 4 derefs)

- The only `unsafe` in `ecs/` is the four cached-pointer derefs in `query.rs` (`QueryRead::storage`,
  `QueryWrite::storage` / `storage_mut`, `ComponentRef::Deref`; #1367). Each needs a SAFETY comment
  tying the pointer to the live guard field; the `#[allow(dead_code)] guard` must not drop early;
  `&mut *self.storage` stays gated by `&mut self`. A new unsafe block without a comment is MEDIUM.
- `World::get` returns `ComponentRef` (owns its guard), never a raw pointer to dropped storage (the
  unsound #35 pattern = CRITICAL UAF if it returns).
- Guard: CI job `ecs-query-miri` runs `cargo miri test -p byroredux-core --lib ecs::world::tests`
  skipping only `resource_visible_to_system_via_scheduler` (crossbeam-epoch TLS vs Miri); the one other exception,
  the #6101 lock-order stress test, carries `#[cfg_attr(miri, ignore)]` in `world_tests.rs` instead of a `--skip`
  (#6234 `5dc642ee7`). Confirm the skip list and that `cfg_attr(miri, ignore)` set have not widened and that any new cached-pointer site has a test under `ecs::world::tests`.
- `query` / `query_mut` return `None` for never-created storage (no lazy creation); `register::<T>()`
  guarantees success before first insert.
- `HierarchyTraversalGuard` (`crates/core/src/ecs/hierarchy.rs`) bounds every parent/children walk to
  `entities + child refs + 1` steps; transform propagation and bounds use it. A new hierarchy walk
  without it, or without a visited set, is an unbounded-loop hazard on a cyclic `Parent` graph.
  The shared guarded collector `collect_subtree` (same file; visited set + `HierarchyTraversalGuard` budget,
  `collect_subtree_terminates_on_a_cycle`) landed with #5513 `9da80470d`: `retry_cinematic_readoption`,
  `loading_screen.rs`, `cinematic_retained_entities` / the unload purge (`cell_loader/unload.rs`),
  `release_finished_tethers` and `subtree_entities_under` all route through it, and #5713 `cfabdfd6a` moved the
  last five hand-rolled whole-subtree walks onto it (`player_owned_entities` in `cell_loader/unload.rs`,
  `player_body.rs`'s descendant walk, `subtree_has_skinned_mesh` + `common_shape_rotation` in
  `npc_spawn/resumable/runtime.rs`, the water-plane scan in `cell_loader/water.rs`). A walk that needs sibling order
  or first-match uses `collect_subtree_breadth_first` (same file; #7477 `47768e77a`, replacing the scripting crate's
  hand-written `named_descendant` walk and its silent 4096-visit limit). `no_production_code_hand_rolls_a_children_walk`
  (`byroredux/src/workspace_hygiene_tests.rs`, #6577; since #7477 under any binding name) fails an
  `.extend(<binding>.0.iter()…)` worklist push outside its counted allowlist (`hierarchy.rs`, `ragdoll.rs`,
  `ragdoll_pose.rs`). It matches that one spelling only, so a walk that pushes children another way (propagation in
  `systems.rs`, `systems/bounds.rs`, the subtree name map in `anim_convert.rs`) is still checked by hand for a visited
  set + budget. Call the collector *before* taking any other storage guard (#5954 above; #7806 / #7945 are the same rule).

### 4. Resources & World-Level State

Paths: `crates/core/src/ecs/{resource.rs,resources/,game_profiles.rs,debug_load.rs,metrics.rs}`, `world.rs` resource half (`resources/mod.rs` kept under the 2000-production-line cap by #7918 `ca274bf3f`: the diagnostic stats moved to `resources/telemetry.rs` and the screenshot / depth capture bridges to `resources/capture.rs`, re-exported, so a path or `git log` for either must name the new file)
First step: `git log --since=<last-report-date> --format='%h %s' -- crates/core/src/ecs/resources`

- `resource()` / `resource_mut()` panic with the type name when never inserted; `try_*` return `None`.
  `ResourceRead` / `ResourceWrite` downcast per `Deref` (not cached — not the #1367 hot path);
  `insert_resource` returns the prior value; `remove_resource` resolves poison; `init_resource::<R>()`
  inserts `R::default()` only when absent, leaving an existing (e.g. save-restored) value untouched (#5806
  `d0572ed94` — it replaced the hand-spelled `try_resource`/`insert_resource` idiom in scripting's `register`;
  #6136 `10360816e` moved it below `insert_resource`, which it had split from its doc block, and pinned both with
  `init_resource_inserts_the_default_only_when_absent` / `insert_resource_keeps_its_own_doc` in `world_tests.rs`;
  #6366 `f6c7c534e` converted the last five hand-spelled copies, and `no_source_spells_insert_default_if_absent_by_hand`
  in `byroredux/src/workspace_hygiene_tests.rs` scans the bin and every crate so a fourth spelling fails the build — a
  site inserting a *configured* value, such as `TerrainHeightService`, is legitimately different).
  `World::resource_count()` (#6706 `70e58334f`) exists so `register_installs_the_same_resource_set` can pin the
  scripting crate's `register` to the exact resource count it produced before it became a flat list of per-subsystem `install`
  calls (138 then, 162 at 2026-12-09 — the assert moves with every subsystem that adds a resource; read the live value); a resource dropped from an `install` shows up there, not as a missing-resource panic at first use.
- **Read accessors, one spelling each**: the bin reads the player entity only through `PlayerEntity::get(world)`
  (`byroredux/src/systems/character.rs`, #6362 `67722b6e4` — it replaced 66 hand-spelled reads, and
  `no_source_hand_spells_the_player_entity_read` keeps it so). It is deliberately NOT synchronised with the scripting
  crate's `PapyrusPlayerEntity::get`, which differs in FlyCam, so a flow crossing the crate boundary reads the pair
  knowingly. Doc blocks spliced onto the wrong item (the shape that split `insert_resource`'s doc) are scanned
  workspace-wide by `no_doc_block_is_spliced_onto_the_wrong_item` (`core::source_scan::spliced_doc_blocks`, #6373
  `546f5e2d4`); it only catches a doc that leads with a sibling's name.
- **Resource vs. component choice**: mode flags and singleton state are `Resource`s (`HardcoreMode`,
  `SelectedRef`, the `*Bridge`/`*Telemetry` structs); per-actor state is a `SparseSetStorage`
  component (`ActorVitals`, `TimedRestorations`). A new per-entity fact modelled as a global map keyed
  by `EntityId` is the drift (it defeats `despawn` cleanup and save capture). Every new `Resource` /
  `Component` is also subject to the save registry gate
  (`every_component_or_resource_impl_is_saved_or_explicitly_allowlisted`, `byroredux/src/save_io/`,
  `/audit-save`) and the debug-server registry (core components by `every_inspectable_component_is_registered`; a saved
  component in `crates/scripting` / `crates/physics` is registered or excused with a reason by
  `every_saved_scripting_and_physics_component_is_registered_or_excused`, #7183 `27d9d768e`).
- `SkinSlotPool` (`resources/skin_slot_pool.rs`): every collection is `FxHashMap`/`FxHashSet`
  (`_audit-common.md` hot-path hashing rule); `pose_dirty`, `drain_pending` and the per-slot
  `slot_bound_bones` table (#7675 `79d729d78`) are the renderer hand-off. Overflow/retry semantics are `/audit-safety` Dim 7.
- `OwnershipTracker` / `ReclaimPolicy` (`resources/ownership.rs`): the EX-08 soak-gate accounting.
  Check each owner class's policy is honest — `Monotonic` only for identity watermarks (entity ids,
  mesh/texture slot-vector lengths), `Exact` for anything that must return to baseline after unload,
  `Bounded` for documented caches, `Occupancy` only for series that legitimately move with the camera (the two ground-cover
  classes, `texture_resident_bytes` — M39 streaming promotes and evicts with what is wanted; a strictly increasing
  series must also rise past `OCCUPANCY_GROWTH_TOLERANCE_PERMILLE` of its first sample, #6058 `adaa7a263`;
  `geometry_pool_bytes` and `upload_queue_bytes`, `0def84e78`, are Occupancy too, and so is `collider_bytes`, the host bytes of the collision shapes the Rapier colliders hold with a shared `Arc` buffer counted once, MRS-COL-003 `70251a454`; `handle_slot_table_bytes`, the two tables indexed by mesh handle, is `Monotonic` because handles are never reused, MRS-GRW-004 — 34 classes at 2026-12-09, `classes_cover_every_field`). A leaking class reclassified `Bounded`/`Monotonic`/`Occupancy` to turn the gate
  green is the finding.
- `WorkerPool` (`byroredux/src/worker_pool/`, a never-saved resource): a job is a `Send + 'static` closure with its
  input moved in, so it cannot borrow the `World`; `PoolHandle::apply` hands results to the thread that owns the
  target state, and `engine_pool()` (a `OnceLock` handle) serves the one submit site with no world in reach. Threads,
  budgets and shutdown are `/audit-concurrency` Dim 7.
- `MenuRegistry` (`resources/menu_registry/`, M48 #6653 `3ef0a2cb2`) is the one list of open menus that menu mode, pause and the input owner read; surfaces report into it and the app republishes it every frame, so it is presentation state, `NOT_SAVED_BY_DESIGN`. `NativeMenu` gained `SleepWait` and `LevelUp` (`250a5ba67`, the Oblivion bed and level-up menus) and `Book` (`aba7148b2`); a variant missing from `NativeMenu::from_page`'s list cannot be named by an `S3:<page>` target (`Loading` and `Hud` are not in it). `MenuSurface::Absent` carries no fallback kind: the registry holds one only for a recorded `ui.open` (#7521 `b7c546717`).
- `DeltaTime` is stamped by the main loop only: once per frame (`byroredux/src/app_events.rs`), or, under the
  opt-in fixed simulation (`byroredux/src/fixed_simulation.rs`, `BYROREDUX_FIXED_SIMULATION=1` or
  `--replay-manifest`), `STEP_SECONDS` per tick. A system that writes it or `TotalTime` is a finding.

### 5. System & Scheduler Wiring, Declared Access

Paths: `crates/core/src/ecs/{scheduler,access,system}.rs`, `byroredux/src/boot/schedule/` (78 files), `byroredux/src/boot/registries.rs`, `byroredux/src/scheduler_access_tests.rs`, `byroredux/src/fixed_simulation.rs`
First step: `cargo test -p byroredux -- system_access_declaration_tests scheduler_access` then `rg -n '^\s*scheduler\.add_to\(' byroredux/src/boot/schedule/` (must be empty)

Under the fixed simulation (`run_gameplay_scheduler`, `1164ffd16`) one rendered frame runs the whole schedule 0 to
`MAX_CATCH_UP_STEPS` (5) times at 60 Hz, stopping if a menu or VATS opens mid-batch (a zero-`dt` frame still runs it
once) — check any per-frame assumption (input edges, once-per-frame counters, one-frame markers) against that.

Stages: `Early → Update → PostUpdate → PrePhysics → Physics → Late` (`Stage`, discriminants 0..=5, ordered by
`BTreeMap`; `PrePhysics` arrived with `8f082597c`); "exclusive" is a *phase inside every stage* (`StageData.exclusive`, serial after that
stage's parallel batch), not a stage. Registered per stage in `register_{early,update,post_update,pre_physics,physics,late}_systems`; the Update one is an
orchestrator (`boot/schedule/update/mod.rs`) over five ordered segment functions in the same directory
(`register_interaction_and_crime`, `register_combat`, `register_quest_story_scene_and_packages`,
`register_script_runtime`, `register_player_and_animation`; #6359 `4ab5766e3`) — registration order is the producer →
consumer contract, so a new system joins the segment whose slot it fills, and the per-function size pins in
`per_frame_driver_functions_stay_within_their_size_pins` (`scheduler_access_tests.rs`) catch a segment regrowing.
Since #6703 `22e0f71fc` / #6704 `49aa54e36` (umbrella #5802, closed 2026-11-07 with the hub split finished by #6705/#6706/#6707) the segment functions, `register_post_update_systems`
and `register_late_systems` are flat lists of calls into one file per subsystem (`update/<domain>/*.rs`, `post_update/*.rs`,
`late/*.rs`; the pins are now 6..=16 lines, 16 for Late), each a contiguous run of the old sequence, and `boot::SOURCES`
(`boot/mod.rs`) `include_str!`s every one with a `PER_FILE_WITNESS` so the text-scan guards still read every row — **a new
subsystem file missing from `SOURCES` is invisible to those guards**, so confirm each file under `boot/schedule/` is listed.
Orders that used to be file position are named constraints: `Scheduler::run_before` / `run_after` + `resolve_order`
(`crates/core/src/ecs/scheduler.rs`, #6702 `065aac9c4`; applied per stage phase, stable, so a constraint-free schedule is
unchanged; an unknown name, a stage-forbidden constraint or a cycle is an error that leaves the schedule untouched, and
`run` fails fast on one). Audit a new constraint for the by-name coupling it adds (a renamed system now errors in `resolve_order`, not silently). Latest: #7280 `e2a4c54cc` orders `water_audio_system` after the water-interaction system (a throwaway `make_water_interaction_system()` instance names the factory's closure type), and #7321 `af9c6f55d` pins `door_motion_system` before `two_state_activator_system` plus the four new `ActivateEvent` consumers (`door_motion_system`, `player_seat_system`, `bed_use_system`, `jail_bed_system`) after the activation flush. `Access::with(fn(Access) -> Access)` (#6701 `c22a9d410`) lets a subsystem export its own declaration
(`crime_faction_access`, `crime_gold_access`, `ownership_access` on the dialogue row); the acquisition scan follows a
function passed to `.with` into the delegate files (`declaration_with_delegates`, `byroredux/src/acquisition_scan.rs`), so
moving a claim into a delegate must not drop it from the scan's reach. The perk entry-point composition and the fragment report are the shared
examples (#6962 `365f6fa3e`: `perk_entry_composition_access` / `perk_fragment_report_access` in `crates/scripting/src/perk_entry_points.rs`, called through `.with` by the combat input, NPC combat AI, combat damage, VATS scan and activate rows instead of nine hand-copied blocks).

- **The `Access` model**: `Access::new().reads::<T>().writes::<U>().reads_resource::<R>()…`;
  declared / declared-empty / undeclared (`None`). `AccessConflict` has exactly `None`,
  `Unknown { left_undeclared, right_undeclared }`, `Conflict { pairs }` (no `Parallel` variant);
  `analyze_pair` returns `Unknown` when either side is undeclared. Closures/bare fns cannot override
  `System::access`, so they declare at registration via `add_to_with_access` /
  `add_exclusive_with_access`. Pins: `undeclared_closure_pairs_show_as_unknown`,
  `exclusive_systems_are_listed_but_not_paired`, `all_five_stages_run_in_order` — which still registers only the
  five older stages, so it does not pin where `PrePhysics` sorts. A stateful closure takes a stable schedule name through
  `NamedSystem` (`crates/core/src/ecs/system.rs`).
- **`Stage::PrePhysics`** (`boot/schedule/pre_physics.rs`, MOT-SIM-007): all exclusive — the blocking-collider push,
  `player_controller_system`, then (unless `BYRO_NO_AI_LOCOMOTION`) the package movers, eat/sleep, gait, walk animation,
  transition and graph locomotion, then combat feedback and a second transform propagation
  (`pre_physics_transform_propagation_system`, last). Regression guards for the move's fallout, all fixed: input is
  refreshed by `refresh_action_state_system`, the first `Early` exclusive, and the controller only reads `ActionState`
  (#8041 `6f3d5cff2`, `input_snapshot_refreshes_in_early_before_every_action_consumer`); movers' writes are propagated
  in the same frame (#8042 `ea7b259dc`, `the_second_propagation_runs_after_every_prephysics_mover`); combat feedback
  registers after walk animation (#8043 `3b37cac28`, `combat_feedback_registers_after_walk_animation`); the collider push
  moves the bodies now (`pose_blocking_colliders`) and `push_kinematic` restores them before the step (#8044
  `65c937919`); gait reads units per second and releases its guards before writing (#8039 `c477172c2`); the duplicate
  `ai_locomotion_enabled` and stale stage comments are gone (#8050 `2b1f025fe`).
- **Guard (mechanical declaration completeness)**:
  `byroredux/src/boot/schedule/mod.rs::system_access_declaration_tests` —
  `every_parallel_system_declares_everything_it_acquires` scans each parallel system's body (same-file
  callees to depth 3, plus the explicit cross-file hops in `PARALLEL_SYSTEMS`) and fails if an acquired
  type is missing from its `Access`; `the_parallel_system_table_covers_every_parallel_registration`
  fails when an `add_to_with_access` lands outside the table; some declared exclusives have a
  `<system>_declares_everything_it_acquires` test: 22 of them (plus `npc_dialogue_selection_declares_everything_the_spoken_fragment_path_acquires` and `extension_custom_event_dispatch_declares_its_snapshot_queues_and_commands`) against 63 `add_exclusive_with_access` registrations at 2026-12-26, so most exclusive rows have no scan (the `PrePhysics` movers are plain `add_exclusive`); recount with `rg -c 'fn \w+_declares_everything_it_acquires' byroredux/src/boot/schedule/mod.rs` (two of the matches are the shared helper and the parallel-system scan) and `rg -c 'add_exclusive_with_access\(' byroredux/src/boot/schedule`, and never copy either number. The scan's source blobs must reach every file of a split module: `FRAGMENT_EFFECTS_SRC` had omitted 8 of the 19 files under `fragment/effects/`, and `fragment_effects_src_covers_every_effect_file` / `condition_src_covers_every_condition_file` now walk the two directories (#7478; #7479 / #7480 added the combat rows' missing cross-file hops and the extension custom-event row, which had declared only `ExtensionHostSlot`; all `1223ccccb`). A new hand-listed `include_str!` blob over another directory has no such walk. The rows that gained scans, each after its declaration had drifted: #7318 `40b2cda36` added the
  cross-file hops of `interaction_system` (`supports_rest` / `player_in_jail`) and `combat_damage_system` (the kill branch: `raise_kill_story_event`, `note_death`,
  `mod_misc_stat`, challenges); #7319 `623fccb8c` six exclusives — `detection_tick_system`, `sneak_stance_system`, `player_cast_system`,
  `player_bow_system`, `player_seat_system`, `combat_input_system` — whose rows had under-declared what their cross-file callees take, so the
  `sys.accesses` report read safer than the bodies; #7311 `2d62dccad` listed `papyrus_activations` (`events.rs`) as a `papyrus_provider_system` hop for its `NativeActivation` read; #7345 `7e9f6cb9c` the Oblivion skill-use exclusives (`stance_use_system` after #7281's movement gate took `PlayerMode` / `Dead` / `PlayerControlState` / `ActorControlState` / `VatsState`, `skill_use_system`, `oblivion_level_system`); #7362 `d1a8560f1` the two script XP systems (`scripted_experience_system` / `scripted_skill_system`: `grant_experience` reads `UiLabels` and reaches the notice queue, the level-up sting and the `LEVL` story event), `reconcile_pending_dead_actors_system` and the faction-hostility tick (`make_faction_hostility_system`); #7337 `382a5720e` listed `player_may_activate` / `player_may_fight` (`systems/character.rs`) as hops of the rows that now gate on a script's `DisablePlayerControls`; the
  older ones are (`npc_combat_ai_system`, `container_loot_system` — #6546 `5129240c4`, `papyrus_provider_system`, `legacy_obscript_load_order_system`,
  `equipment_appearance_system` — its mid-life gear-import hop into `npc_spawn/loot_appearance.rs`, #5069
  `9355fcb5c` — and `npc_dialogue_selection_system` — #5307, plus its `play_line_voice` / `raise_hello_story_event`
  cross-file hops since #5414 `9d8fd4cc9` and the cross-crate `evaluate_function` condition-evaluator hop since
  #5649 `197a9e245`, which added 18 acquisitions to its row), `footstep_system`'s `PhysicsWorld` /
  `RapierHandles` reads (`footstep_declares_its_physics_reads`, #5556 `ac710964e`), and
  `cross_file_hops_and_get_forms_reach_their_acquisitions` pins that the table's cross-file hops and the
  `get` forms actually surface types (#4994). The scan also counts a `PlayerEntity::get(` call as a read of
  `PlayerEntity` (#6362: the accessor lives in another file, so the turbofish scan would otherwise go blind to
  every player read).
  Sibling gates in `scheduler_access_tests.rs`: `scheduler_access_invariants_hold_on_the_real_schedule`
  (non-vacuous floors: ≥8 parallel systems, ≥6 analysed pairs, then 0 undeclared / 0 conflicts / 0
  unknown), `contract_bearing_exclusives_declare_their_access`, `p2_gameplay_exclusives_declare_non_empty_access`,
  `late_telemetry_declarations_read_all_their_resources`. Boot enforces the same three counts as
  RELEASE `assert_eq!`s in `install_runtime_registries` (#1394/#1602/#2690) — not `debug_assert!`, not a
  log line. Confirm the guards are live: `rg -n '#\[ignore' byroredux/src/scheduler_access_tests.rs byroredux/src/boot/schedule/mod.rs` returns nothing, and `PARALLEL_SYSTEMS.len()` equals the
  `add_to_with_access(` count (8 at 2026-12-26).
  `player_controller_system` left the parallel table for `PrePhysics`; its surface is `PLAYER_CONTROLLER_SURFACE`, checked
  by `player_controller_system_declares_everything_it_acquires`. Its cross-file hops include `raise_kill_story_event` (the drowning death's
  `StoryEvent` write + cell-context reads, #5641 `17a84f442`) and the scripting crate's `note_death`
  (`KillRecords` write plus its `SceneAliasCandidate` / `CreatureActor` / `FormIdComponent` / `FormIdPool` /
  `PapyrusPlayerEntity` reads, #6217 `ef48dbd03`) and `limbs::locomotion_mult` / `crippled_legs` (the crippled-leg speed multiplier's `LimbEffects` + `ActorValues` reads, CONC-6 `dfcbcafd5`), and the fall / jump skill-use hops (`on_jump` / `on_fall` in `skill_use_emit.rs` → scripting's `queue_skill_use`, a `CharacterRuleset` read and `PendingSkillUse` write; `fall_landing` → `detection::actor_value`, `ActorValueNames` then `ActorValues`; #7363 `8c00c34d2` — the row's declarations were already right, nothing held them, and the cross-file pin now names `PendingSkillUse` write and `ActorValueNames` read). Since #5647 `eca0c4709` `raise_kill_story_event` ends in the
  scripting crate's `story_manager::raise_story_event`, whose collision path writes the `PendingScriptStoryEvents`
  resource — a cross-crate, non-turbofish hop. #6447 `1ebb38bce` closed the gap this left: the row now declares that
  write and `raise_story_event` is a listed `PARALLEL_SYSTEMS` hop (red without it, per the commit). The same shape —
  a producer reached only through a cross-crate call with no turbofish — stays a by-hand check for any other row.
  **What the guard cannot see** (audit these by hand for every parallel system and any exclusive being
  promoted to parallel): it matches only single-type turbofish `query` / `query_mut` / `resource` /
  `resource_mut` (+ `try_`), `.get` / `.get_mut` / `.has` (#4994) and the generic
  `remove_component` / `insert_component` helpers (#4821) — NOT `query_2_mut::<A, B>`, `resource_2_mut`,
  or types inferred without a turbofish (`world.get(e)` into a typed binding); it does not follow hops into
  a different file unless listed in the table; closures and macro bodies are opaque.
  (#4573 closed the mode/substring/comment blind spots: read-vs-write IS compared, names match
  whole declared types, and `//` lines in the registration block no longer satisfy the scan. The
  forms gap above remains.) A same-session precedent: an
  undeclared same-frame `GlobalTransform` write added to `fly_camera_system` made the boot
  `known_conflict_count() == 0` proof unsound until the registration declared it (commit ac1d44f5c).
- **Exclusive declarations are optional**: most `add_exclusive` registrations are undeclared by design
  (`undeclared_exclusive_count()` non-zero); the analyzer never pairs exclusives. Flag only a *parallel*
  system that lost its declaration, or an exclusive that a test above says must declare. Enumerate live
  counts with `rg -c` on the four `add_*` forms; never quote an undated total.
- **Panic policy is fail-fast** (#1412): do not report a missing `catch_unwind`. `Scheduler::run` takes
  `&mut self` and `Scheduler` is deliberately not a `Resource` (re-entry impossible, #868). The one other
  entry point is `Scheduler::run_exclusive_named` (#5141, `00115f7a5`): the engine's paused frame path runs
  exactly `debug_drain_system` through it (its name is a shared constant asserted against the live schedule, #5292 `8a9989070`) while the pause menu gates `run` (pinned by
  `run_exclusive_named_runs_only_the_named_system`). It bypasses stage order and per-system timing, so any
  new caller must name a system with no same-frame producer/consumer dependency.
  `add_*` warns on duplicate names; `try_add_*` returns `Err(name)` across the flat name space (#312). One engine
  system function runs twice on purpose, before and after the ObScript quest ticks (`f7da2b3d6`, pinned by
  `stage_results_run_before_and_after_the_quest_ticks`); the first pass is registered under its own name,
  `obscript_stage_results_before_quest_ticks` (#7558). No two systems may share a name
  (`no_system_name_is_registered_twice`).
- Cross-stage sequencing (a consumer in an earlier stage than its producer) is invisible to the
  analyzer — see `/audit-concurrency` Dim 4 for the pinned cases and the by-hand rule. The same blind spot
  covers same-stage order against a one-frame marker: `HitEvent` producers (melee, NPC strike, force-greet,
  `Weapon.Fire` projectile flight, the VM's `ProcessTrapHit` flush inside the reference/alias script systems)
  must register before the consumers — `combat_damage_system`, `hit_event_system`,
  `reference_script_hit_system` (#5991), the ObScript `obscript_hit_system` (split out of
  `obscript_object_system`, #6293 `6208348f7`) and `provocation_system` (#7678, which must also follow
  `combat_damage_system`: `provocation_follows_the_damage_pass_and_precedes_the_hit_cleanup`) — or `event_cleanup_system`
  drains the hit unseen — dart-trap and projectile damage never landed until `ee6468fd1`, now pinned by
  `hit_event_consumers_run_after_every_producer` (`mine_system`, #6580/#6540, is a producer). VATS hits come from
  `vats_playback_system` (Early exclusive, registered after `vats_mode_system`; the two are the `VatsState` writers
  since #6647 — `vats_confirm`, from the VATS menu or `vats.confirm`, only starts playback), so they reach the same
  frame's consumers. `hit_event_consumers_run_after_every_producer` and
  `provocation_follows_the_damage_pass_and_precedes_the_hit_cleanup` name `vats_playback_system` as a producer
  (#7735, c7b8eb627). The debug-drain guard is `console_raised_activations_are_queued_after_the_frame_cleanup`
  (#7320): the drain no longer raises hits, only the `ActivateEvent` from `script.activate`.
  `player_controller_system`'s VATS movement gate now reads this frame's mode (`vats_mode_system` is `Early`, the
  controller `PrePhysics`); `vats_mode_is_written_after_the_early_movement_gate_and_before_its_action_consumers`
  (#6812 `f6a991435`, its name predates the move) pins writer-before-controller. Since #6684 `2a02c5446` the
  schedule-order guards (`boot/schedule/mod.rs`) read the **built** schedule (`build_scheduler()` + `access_report()` through the
  `schedule_order` helper, exact system names, panic on a missing name; two parallel systems in one stage count as
  unordered) rather than where registration text sits in `SOURCES`; the kill-switch and timing pins stay text scans because
  they cover environment-gated branches, and the movers need `BYRO_NO_AI_LOCOMOTION` unset
  (`walk_animation_registers_after_every_mover`, by the registered names `*_system`; `sandbox_seat_system`, #7703, is in
  `PostUpdate`; the kill-switch scan reads the blocks in `pre_physics.rs` and `post_update/ambient_ai.rs`). A new producer outside that
  list needs a name in the test. Equipment events: spoken fragments can `EquipItem` during Late, so dialogue registers
  with the script hosts (`register_script_hosts_and_dialogue`, #7481 `0b08b706b`, pinned by
  `dialogue_equipment_events_reach_consumers_before_cleanup`). `obscript_item_system` registers right after it, ahead
  of `papyrus_provider_system`, `equipment_appearance_system` and the extension adapter, because item scripts append
  to the item and equipment batches while it runs (#7732 `4bd5c124d`, `item_script_equipment_events_reach_every_reader`);
  it takes further rounds over what its own blocks add, capped at `ITEM_EVENT_ROUNDS`.
  `extension_equipment_dispatch_system` keeps explicit `run_after` edges behind it and ahead of `event_cleanup_system`
  (#7653 `3690bdb73`). A new reader of either batch registered before the item system misses what item scripts append.

### 6. Hot-Path Performance Invariants (regression guards)

Paths: `crates/core/src/ecs/systems.rs`, `byroredux/src/systems/{animation,audio,bounds}.rs`, `byroredux/src/components/audio.rs`
First step: `cargo test -p byroredux-core ecs::systems`

- **Transform propagation fast path** (#825/#1371, `make_transform_propagation_system`): the cached
  `roots` set is keyed on `(Transform::len(), Parent len-or-0, next_entity_id())` plus the `Parent` /
  `Children` `structural_generation()` values and the drained `Transform` dirty set; the BFS is skipped
  when nothing changed. Uses `drain_dirty_into`, not `take_dirty`. A path that stops bumping
  `structural_generation` / `mark_dirty` yields a wrong `GlobalTransform` — a correctness bug, escalate.
- **PostUpdate/Late ordering contract** (comments in `boot/schedule/post_update/`): transform
  propagation, then bound propagation (drains the `GlobalTransform` dirty set), and no `Stage::Late`
  system may write `GlobalTransform` on a `LocalBound`-bearing entity (its `WorldBound` lags a frame;
  billboards are the one accepted exception). A new Late `GlobalTransform` writer must make that call.
  Same rule for `Transform` writers feeding propagation: `player_body_facing_system` moved Late → Update
  (#4995, `player_body_facing_runs_in_update_before_propagation`). **A mover writes `Transform`, never
  `GlobalTransform` alone, on a propagation root** — the next propagation rebuilds the global from the unmoved
  local and erases the step (#5373 `f0c683ef1`: the force-greet and eat/sleep walk arms turned in place
  forever; pinned per system by `forcegreet_walk_survives_transform_propagation` /
  `eat_walk_survives_transform_propagation`). Nothing mechanical guards a new mover — check it by hand.
  Since `8f082597c` the controller and movers write `Transform` in `PrePhysics`, after `PostUpdate`'s propagation; a
  second `make_transform_propagation_system()` instance, registered last in `PrePhysics` with its own change-detection
  state, composes those writes in the same frame (#8042 `ea7b259dc`,
  `a_second_instance_propagates_a_write_made_after_the_first_pass_in_the_same_frame`). `WorldBound`s still fold in
  `PostUpdate` and trail the moved bodies by a frame.
- **Animation scratch** (`byroredux/src/systems/animation.rs`): the `NameIndex.map` refill is in place
  (`clear` + reserve + reinsert; a fresh map costs a ~3 ms stream-in spike, #824); `SubtreeCache` clears
  only when the `Name` count changes (#278); `events` / `seen_labels` scratch is hoisted and
  `clone`d not `mem::take`n (#828). Lock order inside channel apply is content-determined
  (#2399) — do not reintroduce a macro that hides the acquisition order.
- **`FootstepScratch`** (`byroredux/src/components/audio.rs`; `components.rs` is now a thin re-export over per-domain files, #5467 `6ef8976f2`): `mem::take` + restore so `Vec` capacity
  survives; a per-frame `Vec::new` regresses (#932). Placement (Late exclusive after
  `camera_follow_system`) is pinned by `footstep_runs_after_camera_follow_in_late`. Without a `PhysicsWorld` the
  surface list is one `None` per trigger, so each stride still plays the default sound (#5714 `77eea4311`; an empty
  list used to truncate the one-shot loop), pinned by `stride_threshold_fires_one_default_footstep_without_physics_world`.

### 7. Component Lifecycles (load/unload, transient, idempotency)

Paths: `byroredux/src/{streaming,npc_spawn}*`, `byroredux/src/cell_loader/{unload,load,exterior,enabled}.rs`, `byroredux/src/{mcm_files,held_torch}.rs`, `byroredux/src/systems/cinematic.rs`, `crates/core/src/ecs/components/`, `crates/scripting/src/{events,timer,cleanup}.rs`, `crates/core/src/animation/registry.rs`
First step: `cargo test -p byroredux --bin byroredux -- rapier_release persistent_cell_stamp_tests detach_tests cinematic_retention_tests` (pinned 1.100.0 toolchain) then read `git log --since=<last-report-date> -- crates/core/src/ecs/components`

- **Cell load/unload symmetry** (`streaming/`, `cell_loader/unload.rs`): every component/resource row a
  cell load attaches is removed on unload (no orphan `CharacterController`, `LightFlicker`,
  `RapierHandles`, animation players, `SeatReservations` claims whose furniture or claimant is gone).
  Spawn dispatch is idempotent — one REFR FormId never spawns twice. A reference disabled at load keeps a bare
  `PlacementContentWithheld` root that the enable edge fills once (`cell_loader/enabled.rs`; actors too, and its
  already-attached scripts get only the load event, via `ScriptsAwaitingLoad`; #7465 `5bde9f0db` / `6d634071b`).
  Installers that run on every cell load must keep live session state: `install_json_util` replaces `JsonUtilStore`
  only for another profile directory (#7472 `490636c3d`, `a_cell_load_keeps_the_json_util_files_a_script_has_changed`)
  and `mcm_files::install` leaves the helper store and `McmHost` alone while profile and load order are unchanged
  (#7476 `89d32b948`, `a_cell_load_keeps_registered_mcm_hotkeys_and_the_open_page`). A derived entity must retire with
  its owner: `HeldTorchLight` sits on the light entity and names its holder, so a despawned or stowed holder's light is
  despawned (#7482 `e89a2c799`).
- **`CellRoot` stamp discipline** (`stamp_cell_root_range`, `cell_loader/load.rs`): every resumable applier
  stamps only the `[first, last)` range captured inside its own `advance`; a cursor that spans frames claims
  whatever spawned in between. #5483 `5a68e983e`: the persistent-CELL job seeded once and gave the camera,
  player rig and foreground cell to the persistent root — it now reseeds per advance (`begin_advance`,
  `entities_spawned_between_advances_are_not_claimed`). Defence in depth: `unload_cell_inner` refuses any
  victim in `player_owned_entities` (`PlayerEntity`, `ActiveCamera`, the `PlayerBodyRootEntity` subtree),
  stripping the stray `CellRoot` with a warn — that warn is always a producer bug.
- **Cinematic re-adoption** (`retry_cinematic_readoption`): only parentless released-convoy members queue on
  `CinematicReAdoption`; a root's adoption stamps its whole `Children` subtree with the same `CellRoot`
  (#5384 `faf8e5682`, `parented_subtree_rides_the_roots_adoption`), and the player subtree is never queued or
  adopted (#5379 `203be9ed4`, `player_rider_is_never_queued_or_cell_adopted`). The session-replace purge
  (`purge_cinematic_retention_state(world, ctx)`) collects each pending root's `Children` closure (minus the
  player rig) and releases it through `release_entities`, so no subtree orphans and GPU/Rapier handles go with
  it (#5490 `99cd9fd6c`).
- **Detach pass**: `detach_victims_from_surviving_parents` reads every victim's `Parent` under one guard
  (dropped before the `Children` write) and tests membership by binary search over a sorted slice (#5418
  `9bbe9304e`, source-pinned by `detach_victims_takes_one_parent_guard_for_the_whole_sweep`); a per-victim
  `world.get::<Parent>` is the regression.
- **Behavior components stay sparse**: every AI-procedure `*Behavior` / `*State` / terminal marker is
  `SparseSetStorage`. The roster is pinned in the debug registry by
  `roster_tests::every_ai_procedure_behavior_component_is_registered`
  (`crates/debug-server/src/registration.rs`, #4063); teardown completeness
  (`clear_ambient_behavior`, `npc_spawn/ai_package.rs`) and behavior semantics are `/audit-ai`.
- **Transient markers** (two-pattern contract, #2672, `crates/scripting/src/cleanup.rs` `contract_tests`):
  Pattern A markers with no single owning consumer (`ActivateEvent`, `HitEvent`, `SplashEvent`, `RippleEvent`,
  `TimerExpired`, `AnimationTextKeyEvents`, the `*Batch` / command markers, …) are removed by
  `event_cleanup_system` (Late exclusive, registered after every consumer — pinned by
  `transient_cleanup_is_the_last_late_exclusive`; a second cleanup site would double-free); Pattern B markers
  (`StoryEvent`, the scene-package batches, `ReleasePackageHold` — #7243 `aa15ee950`, the one-shot
  `EvaluatePackage` raises beside `EvaluatePackageRequest`; `ambient_ai_package_system` takes it before any early
  return, so no pass strands it; `EvaluatePackageRequest` itself has two consumers since #7291 `6fc191177`: the ambient pass reads it
  and records the actors in the unsaved `AmbientPackageRequestsSeen`, and `scene_package_system` drains only those, so a request raised
  between the two waits one frame instead of being drained unseen — pinned by `an_evaluate_package_raised_after_the_ambient_pass_reaches_the_next_one`, …) drain in their one consumer and must not also be listed in
  the cleanup (the table in `cleanup.rs` names each owner). The cleanup system also resets the Papyrus `VmFrameBudget` (#5763). Late readers
  now include `equipment_appearance_system` and `npc_dialogue_selection_system`. `timer_tick_system` never accumulates negative time.
  `StoryEvent` is one slot per entity; since #5647 `eca0c4709` every engine producer (CLOC, AHEL, KILL) raises it
  through `scripting::story_manager::raise_story_event` — the first event on an entity takes the marker, a second for
  the same entity queues on `PendingScriptStoryEvents`, which the dispatcher drains in the same pass (the marker guard
  is released before the queue is taken, so the two never nest; pinned by
  `two_events_on_one_entity_in_a_frame_both_dispatch`). A producer inserting the marker directly is the regression.
- **`AnimationClipRegistry`** (`animation/registry.rs`): interns by ASCII-lowercased path (#790) so
  streaming does not grow it; `release()` clears a slot but never returns it — no free list, by design
  (#2689), because a released handle may still sit on an `AnimationPlayer` / `AnimationLayer`. Every
  evict/reload strands one empty stub (`stub_slot_count()`, visible not closed). Do not propose a
  free list without addressing that aliasing hazard.
- **No animation controller layer**: `AnimationStack` is the whole sequencing surface; audit its
  lifecycle (no dangling clip refs after unload) rather than looking for a controller above it.
- **Retained `EntityId` fields** (never recycled, so a stale id is a failed lookup, not aliasing): new
  per-actor carriers `NpcSkeletonBones` (bone-name → entity map, retained on living actors and mirrored onto
  the process-lifetime player capsule for mid-life gear import), `AmbientEngagement.target`,
  `PlayerBodyRootEntity`. Check every consumer tolerates a despawned target, and that a cell unload which
  despawns a skeleton also drops or invalidates the map holding it.
- **Emitters**: `apply_emitter_params` (`byroredux/src/systems/particle.rs`) fills `ParticleEmitter`
  from `ImportedEmitterParams`; size is `initial_radius × base_scale.unwrap_or(1.0)` and colour is not
  clobbered (`apply_emitter_params_size_defaults_base_scale_to_one`,
  `apply_emitter_params_overrides_kinematics_and_size_not_color`). Mapping correctness is `/audit-nifal`.
- **Physics/audio handle lifetimes**: Rapier release on unload is `/audit-safety` Dim 3; kira
  spatial sub-track handles drop before the listener; `OneShotSound` markers are pruned once kira
  reports `Stopped` (`/audit-audio`).

### 8. NIFAL Canonical Material in the Component Layer

Paths: `crates/core/src/ecs/components/material.rs`, `byroredux/src/material_translate/`
First step: `cargo test -p byroredux-core resolve_pbr`

`Material` is the landing zone of the NIFAL boundary (upstream is `/audit-nifal`).

- **Plain-`f32` contract**: `metalness` / `roughness` are resolved `f32`, not `Option<f32>` (a regression
  re-introduces per-draw classification — HIGH).
- **Single mutation site**: `material_translate/core.rs::translate_material` is the sole `ImportedMesh →
  Material` boundary; `Material::resolve_pbr` is the only fill-the-gap helper (shared
  `classify_pbr_keyword`, fills only the unset slot). No per-draw `classify_pbr` fallback survives in
  `byroredux/src/render/static_meshes.rs`.
- Pinned by `resolve_pbr_is_idempotent`, `resolve_pbr_preserves_upstream_translator_values`,
  `resolve_pbr_fills_only_missing_slot`, `resolve_pbr_clamps_authored_out_of_range`; clobbering authored
  scalars or breaking idempotency is a finding.
- `Material::hair` (`HairClass`, `crates/core/src/ecs/components/hair.rs`, #7775) is set by `translate_material`
  from the imported source's `hair_class`; the only other writer is the `mat.set … hair` console toggle. Saved with `Material` (v158, #7775 `654b75a9c`).
- Other producers (Starfield CDB via `crates/sfmaterial/`) go through `translate_material` /
  `resolve_pbr`; `crates/debug-ui/` must not register or mutate gameplay components.

### 9. Animation Runtime (`crates/core/src/animation/`)

Paths: `crates/core/src/animation/`, `byroredux/src/systems/animation.rs`, `byroredux/src/anim_convert.rs`
First step: `cargo test -p byroredux-core --features inspect animation`

Import is `/audit-nif`, the NIF→clip boundary is `/audit-nifal` Dim 7; this dimension owns sampling,
blending, root-motion split and text-key dispatch, driven by an ECS system.

- **Clip-handle validity**: `AnimationPlayer.clip_handle` / `AnimationLayer` index the registry; a stale
  handle after unload is a no-op, never a panic or OOB read. Same for `NamedSequences`
  (`animation/named_sequences.rs`, M47.3 `f3380f6c8`): a placed object's sequence-name → clip-handle table,
  shared via `Arc` across every placement of the model and re-stamped at spawn (unsaved), read by ObScript
  `PlayGroup` / `IsAnimPlaying`. A model with sequences but no playable Idle/SpecialIdle gets a *stopped* `AnimationPlayer` parked on
  the first listed sequence at spawn (#6610 `873fe3bcb`) so `PlayGroup` has a player to retarget — check that a stopped
  player never advances or emits root motion (it is still sampled, so the model holds that sequence's first frame, #6543). `NamedSequences::spawn_handle(loops)`
  starts `Idle` only when its clip loops (the legacy object-load rule; a clamped `Idle` is refused and `SpecialIdle` still starts whatever its cycle).
- **Time advance**: `advance_time` (`player.rs`) / `advance_stack` (`stack.rs`) handle `dt == 0`,
  negative/NaN `dt` and a zero-length clip without divide-by-zero or an endless loop; `CycleType` is
  applied per clip. Both the player and stack paths take a per-entity `dt` from `ActorTimeOverrides` (VATS playback,
  rewritten every frame, unsaved); the table is copied out so no guard is held across the channel locks.
- **Blend weights**: `AnimationLayer::effective_weight`, `play`, `cleanup_finished`, with the live ramp
  written by `advance_stack` (`weight = blend_in_target * progress` every tick, #3701). Blend timers
  tick ahead of the `playing` gate so a paused blend-out layer still retires (#3702,
  `advance_stack_ticks_blend_out_on_a_paused_layer_so_it_can_be_retired`). Check that
  `cleanup_finished` never removes a layer still contributing weight and that `play` per tick with a
  nonzero blend time cannot grow the stack unboundedly.
- **`sample_blended_transform`** is the per-bone-per-frame hot path: no allocation, single-layer
  short-circuit bit-identical to the general path (#3706,
  `single_layer_short_circuit_matches_two_pass_output`). Cost belongs to `/audit-performance`.
- **Layer masks**: `AnimationLayer::bone_weights` + `AnimationStack::bone_index` (runtime-only, `serde(skip)`,
  rebuilt by the owning behavior graph) scale a layer per bone through `bone_layer_weight`; `None` is the
  unmasked path, and a bone the mask does not index counts in full. All three weight sites in
  `sample_blended_transform` (single-layer short-circuit included) must go through it
  (`bone_weights_mask_a_layer_per_bone`).
- **Root motion**: `split_root_motion` applies once per tick and is drained — an undrained
  `RootMotionDelta` integrates every frame. A blended stack's per-tick accumulation-root delta is the
  weight-averaged `sampled_root_motion_delta` across every layer whose clip carries that root, not the
  heaviest layer's alone, and each layer is weighed with `bone_layer_weight` on the accumulation root's channel
  (mask and `clip.weight` included — both the root pick and the average; a masked-off layer used to contribute at
  full weight, #6235 `8c5a718e3`; `animation_stack_root_motion_is_the_weighted_mix_of_its_layers`). Havok
  (FO4) clips also carry `root_yaw` keys, written per tick into the `RootMotionYaw` component beside
  `RootMotionDelta` (the stack's layer-weighted mix; unsaved; #6241 `051179b7b`).
- **Settled accumulation root** (#7444, `14274c2a1` / `b081d3c02`; `docs/engine/animation.md`): the system writes only
  the channels a clip keys, so on a root marked `SettledAccumRoot` (`byroredux/src/ragdoll_pose.rs`) a clip that keys no
  turn rests it at identity — player and stack paths both, including a stack where no layer has a channel for the root.
  Unmarked rigs keep their node's turn (a placed model's root rotation is its pose). `settled_accum_root` queries the
  marker *before* the `Transform` lock, and the animation row declares that read. `settle_accumulation_roots`
  (`npc_spawn/resumable/mod.rs`) marks at actor-skeleton spawn and before a loose-file `--kf` plays; `AccumRootBind`
  keeps the moved bind turn for `XRGD` corpse poses; both components are unsaved and re-derived on spawn. Pinned by
  `a_kf_rigs_facing_does_not_depend_on_which_clips_played_before`,
  `an_unsettled_root_keeps_its_rotation_under_a_clip_that_keys_none` and
  `both_kf_skeleton_routes_settle_the_accumulation_root_first` (the settle's name match is lowercased and bypasses the
  case-mismatch reporter, #7466 `04cb836a6`). A *placed* model's accumulation root (cell-skinned node tree) carries
  `PosedAccumRoot` instead (`byroredux/src/cell_loader/graph_nodes.rs`, #7741 `456c9647a`): its translation is part of
  the pose, so the player path zeroes an unkeyed one only under a clip that keys the `NonAccum` child's translation
  (`a_placed_accumulation_root_keeps_its_pose_under_a_clip_that_leaves_its_child_alone`). Follow-ups: #7455 is fixed at the import boundary (every unkeyed
  translation / rotation / scale component of a `NiTransformInterpolator` takes its stored pose, `aea9a2eea`, replacing
  the `NonAccum`-only rotation special case; the importer is `/audit-nif`), and #7456 (`5f8de22bd`) layers clamped
  body-part / Special Idle Fallout `PlayIdle` requests over the actor's still-advancing base clip, which supplies the
  unkeyed bones and returns at its playhead (`docs/engine/animation.md`); `7cf4e0079` gates the walk clips and graph
  locomotion on active cinematic pose ownership, so a finished `PlayIdle`'s request history no longer parks a moving
  actor. #7457 is still open. #7458 was closed on 2026-12-12 (`1859d9ada`) by recording the two heading candidates
  for FO3 / FNV corpse poses in the `AccumRootBind` doc and tests; the heading is still unverified against the original.
- **`AnimationClip::derived_motion`** (`Option<DerivedMotionRecord>`, `animation/types.rs`, the MOT-DATA record of the character-movement work): a required field of every `AnimationClip` literal, so a new one must set it. Nothing computes one — no producer sets anything but `None` (the field's doc says so). `byroredux/src/systems/{gait,transition}.rs` are now declared and registered in `PrePhysics`, but nothing inserts `LocomotionSet` (`resolve_locomotion_set` has no caller), so both are inert. Treat a clip with `Some(..)` or a `LocomotionSet` producer as new, unreviewed surface.
- **Clip sinks**: the loose-NIF, KF and cell-REFR spawn sites attach a clip's non-transform channels and read
  its start phase through `anim_convert::attach_clip_sinks` / `clip_start_phase` (#5590 `d58e7dbad`, pinned by
  a source-scan test) — a hand-rolled fourth copy is the drift.
- **Text keys**: `visit_stack_text_events` (`stack.rs`) emits each key exactly once across a loop
  wrap and still emits when one large `dt` spans several key times.
- **Interpolation** (`interpolation.rs`): `find_key_pair` at t < first / t > last key; quaternion
  shortest-path (missing dot-sign flip = bone spinning the long way). B-splines occur on FNV/FO3 too.

## Process

1. Scope: run each dimension's `First step:`; skim dimensions whose Paths are unchanged.
2. `cargo test -p byroredux-core --features inspect` and `cargo test -p byroredux` (counts live in
   ROADMAP.md; do not pin a number). Every `-p byroredux` invocation here needs the pinned-toolchain recipe in CLAUDE.md (#4466; the pin is
   1.100.0 since `3c9949ec9`, use `rustup which --toolchain 1.100.0 cargo`); the default toolchain gives no feedback.
3. Save the report to `docs/audits/AUDIT_ECS_<TODAY>.md`.
