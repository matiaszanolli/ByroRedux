# Pipeline Overview: From CLI to Pixel

Every other doc in this directory covers one subsystem in isolation — the
NIF parser, the ECS, the renderer, NIFAL. None of them trace a single
request all the way through. This doc is the connective tissue: one
narrative following an interior cell load from the command line to a
presented frame, citing the real entry-point function at each handoff and
linking out to the subsystem doc that covers it in depth. It intentionally
does **not** re-explain those subsystems — read this first for the shape of
the pipeline, then drill into the linked doc for the stage you care about.

> **Currency note.** First verified against the tree 2026-07-15; source
> citations re-verified 2026-09-14 after the #2731 `main.rs` split
> (`app_events.rs` / `app_frame.rs`) and the 2026-09-09 `boot/` split left
> every line anchor pointing at the wrong code. Citations are now
> `file` + function rather than `file:line`, so they survive edits inside a
> file. Sections 1 and 7 were re-checked on 2026-12-14.

**Scope**: the interior-cell-load path (`--esm X.esm --cell Y --bsa Z`),
the most uniformly supported path across all seven games. Exterior-grid
streaming, loose-NIF loading, and the Cornell test harness share most of
stages 4 onward but branch earlier — noted inline where relevant.

## 1. CLI entry → scene dispatch

`fn main()` (`byroredux/src/main.rs`) is a thin shell: it routes the
`texture-upscale` subcommand to its own CLI and otherwise calls
`boot::run()`. The CLI/boot logic is in `byroredux/src/boot/`:
`pub(crate) fn run()` (`boot/mod.rs`) rewrites argv (`expand_boot_request`,
then `expand_game_profile_args`, both in `boot/cli.rs`), builds the
`winit::EventLoop`, constructs the `App`, and calls
`event_loop.run_app(&mut app)`. See [Game Loop](game-loop.md) for the full
startup sequence.

`App` implements `winit::ApplicationHandler` in
`byroredux/src/app_events.rs` (split out of `main.rs` by #2731).
`resumed()` creates the window + `VulkanContext`, then calls
`self.setup_scene()` (`App::setup_scene`, `byroredux/src/main.rs`), forwarding
to `scene::setup_scene` (`byroredux/src/scene.rs`). That function is the
actual dispatch point: `--cornell` / `--cornell-sun` → the Cornell-box RT
reference scene (interior point-light vs exterior sun-only, `#1942`);
`--esm` → interior (`--cell`) or exterior (`--grid`); otherwise falls
through to loose-NIF loading (`load_nif_from_args`,
`byroredux/src/scene/nif_loader.rs`).

## 2. ESM cell lookup

Interior loading enters at `cell_loader::load_cell_with_masters`
(`byroredux/src/cell_loader/load.rs`), called from `scene::setup_scene`.

It parses the ESM(s) in load order via `parse_record_indexes_in_load_order`
(`byroredux/src/cell_loader/load_order.rs`), which reads each plugin's
TES4 header then calls `esm::records::parse_esm_with_load_order`
(`crates/plugin/src/esm/records/mod.rs`). That function dispatches
top-level GRUPs; on `b"CELL"` it calls the CELL-walker entry point,
`parse_cell_group` (`crates/plugin/src/esm/cell/walkers.rs`), which
populates `EsmIndex.cells`. Back in `load_cell_with_masters`, the
requested editor ID is looked up in that index.

See [ESM Records](esm-records.md) for the record layout this walk produces.

## 3. BSA/BA2 → NIF bytes

Placed references name mesh paths, not bytes. `TextureProvider`
(`byroredux/src/asset_provider/texture.rs` — despite the name, it owns
both texture and mesh archives) resolves them: `extract_mesh()`
(`texture.rs`) normalizes the path and loops the mesh archives calling
`Archive::extract()` (`byroredux/src/asset_provider/archive.rs`), which
dispatches to `byroredux_bsa::BsaArchive` or `Ba2Archive` depending on
which variant `Archive::open()` auto-detected from the file magic.
`TextureProvider` also implements `byroredux_nif::import::MeshResolver`
(`texture.rs`) — the trait object the NIF importer uses for
on-demand external-mesh lookups (attach points, `.egm` morphs).

See [Archives](archives.md) for the BSA/BA2 format details.

## 4. NIF parse

`byroredux_nif::parse_nif` (`crates/nif/src/lib.rs`) wraps
`parse_nif_with_options`, which runs exactly three phases:
`parse_header()` (header decode + endianness validation),
`dispatch_blocks()` (the ~254-arm block-type dispatch, per family in
`crates/nif/src/blocks/dispatch.rs`), and `finalize_scene()` (post-link scene
assembly, folding truncation/recovery telemetry into the returned
`NifScene`). See [NIF Parser](nif-parser.md).

## 5. NIF → `Imported*` → NIFAL `translate()`

The cell-load caller is `cell_loader::references::import::parse_and_import_nif`
(`byroredux/src/cell_loader/references/import.rs`), which: calls
`parse_nif`; does BSXFlags editor-marker filtering (game-era-gated); then
calls `byroredux_nif::import::import_nif_with_collision_and_resolver`
(`crates/nif/src/import/mod.rs`), returning raw `Imported*` structs
(`ImportedMesh`, `ImportedCollision`), plus separate calls for lights,
particle emitters, and embedded animations.

Note this is a **different** entry point than `import_nif_scene` /
`import_nif_scene_with_resolver` (`crates/nif/src/import/mod.rs`)
— those build a hierarchical `ImportedScene` and are used by the
loose-NIF path only. The cell-load path uses the flat variant.

Materials cross the canonical boundary in
`byroredux::material_translate::translate_material`
(`byroredux/src/material_translate/core.rs`) — this matches
[NIFAL](nifal.md)'s claim that materials are the converged reference
slice. `merge_external_material`
(`byroredux/src/asset_provider/material/merge.rs`, applied to each cached
import by `nif_import_registry::merge_external_materials`) runs first,
folding in FO4+ external BGSM/BGEM data. See [NIFAL](nifal.md) and
[Material Abstraction](material-abstraction.md).

## 6. Cell loading → ECS spawn

Back in `load_cell_with_masters`: FO4+ precombine spawn
(`precombined::spawn_precombined_meshes`), then `load_references(...)`
(`cell_loader/references/mod.rs`) walks placed REFRs/ACHRs, expands
PKIN/SCOL containers, calls `parse_and_import_nif` (cached per-NIF), and
dispatches to `spawn_placed_instances` (`byroredux/src/cell_loader/spawn.rs`)
— the function that actually calls `world.spawn()` and inserts components:
mesh entities (`spawn_mesh_instance`,
`byroredux/src/cell_loader/spawn/mesh_instance.rs`, whose
material-to-component sequence is the `spawn_mesh_entity` step it shares with
the loose-NIF path, `byroredux/src/scene/mesh_entity.rs` →
`Transform`/`GlobalTransform`/`MeshHandle`), light entities
(`spawn_nif_lights`), particle emitters (`spawn_particle_emitters`),
collision entities. Every entity spawned in the load gets `CellRoot`
stamped (`register_cell_root` / `stamp_cell_root_range`, `load.rs`) so cell
unload can find and despawn them.

See [ECS](ecs.md) for the component/storage model this populates into.

## 7. Per-frame scheduler tick

The `Scheduler` is built once, when `boot::run()` constructs the `App`:
`App::new` (`byroredux/src/main.rs`) calls `build_scheduler()`
([`byroredux/src/boot/schedule/mod.rs`](../../byroredux/src/boot/schedule/mod.rs)).
Registrations are split by stage under `byroredux/src/boot/schedule/`, listed
here in run order:

- **Early** (`early.rs`): the input snapshot, VATS, sneak stance, weather, script timers.
- **Update** (`update/mod.rs`, which calls its segment files in the order
  `interaction_and_crime.rs`, `combat.rs`, `quest_scene.rs`,
  `script_runtime.rs`, `player_animation.rs`): gameplay, scripting and
  animation.
- **PostUpdate** (`post_update.rs` and `post_update/`): transform propagation,
  particles, sandbox seating, world bounds.
- **PrePhysics** (`pre_physics.rs`): blocking colliders, the player controller,
  AI movement and walk animation, then combat feedback (after walk playback, so
  a same-frame stagger is not overwritten) and a second transform propagation
  for what the movers wrote.
- **Physics** (`physics.rs`): `physics_sync_system`.
- **Late** (`late.rs` and `late/`): camera follow and billboards, ragdoll and
  water, audio, extension and script dispatch, event cleanup.

The system-by-system table is in
[Game Loop](game-loop.md#the-system-schedule-m27-declared-access).

Driven from `App::about_to_wait` (`byroredux/src/app_events.rs`), which
calls `self.scheduler.run(&self.world, dt)` before rendering the frame. (A
priming zero-dt run also fires once in `resumed()`, after `setup_scene`.)
See [ECS](ecs.md) for the scheduler/stage model itself and
[Game Loop](game-loop.md) for the winit event wiring.

## 8. Render data collection

`App::render_one_frame` (`byroredux/src/app_frame.rs`) calls
`build_render_data(...)` (`byroredux/src/render/mod.rs`), which queries the ECS `World`
(meshes, lights, skinning, particles, water, camera, sky) and fills
scratch buffers persisted on `App` — `draw_commands`, `gpu_lights`,
`bone_world`, `material_table`, etc. — to avoid per-frame reallocation.
It returns a `RenderFrameView` (camera matrices, sky params, DOF params).
`render_one_frame` hands that plus the scratch buffers into
`ctx.draw_frame(FrameInputs { .. })`, also inside `render_one_frame`.

## 9. Scene buffer upload

`crates/renderer/src/vulkan/scene_buffer/upload.rs` exposes one method
per GPU resource category — `upload_lights`, `upload_camera`,
`upload_dalc`, `upload_bone_worlds`, `upload_pending_bind_inverses`,
`upload_instances`, `upload_materials`, `upload_indirect_draws`,
`upload_terrain_tiles`. All are called from inside `draw_frame` itself
(not from `main.rs`), before the geometry pass records. See
[Shader Pipeline](shader-pipeline.md) for the GPU-side struct layouts
these calls feed.

## 10. Vulkan `draw_frame` → present

`VulkanContext::draw_frame` (`crates/renderer/src/vulkan/context/draw.rs`):
fence wait → `acquire_next_image` → projection jitter computed (TAA's own
Halton sequence, or the phase/offset FSR queried from the SDK) → the
`upload_*` calls above → `record_geometry_pass(...)`
(`crates/renderer/src/vulkan/context/geometry_pass.rs` — PBR +
RT ray queries for shadows, reflections, and bounded material-aware
path-traced GI) →
`record_post_passes(...)`, which records, in fixed order per its own doc
comment: water-caustic barrier → SVGF temporal + à-trous denoise →
caustic splat → volumetrics → SSAO → scene composition (linear HDR out —
no tone map) → bloom (`bloom_apply.comp` adds the pyramid back in place
after composite, #2796) → exposure meter → TAA resolve (the TAA pipeline
is not created under `--upscaler fsr3`; FSR owns temporal reconstruction) →
frame upscale → presentation →
`queue_submit` → `queue_present`.

Everything up to and including scene composition runs at **render**
resolution; the upscale reconstructs to **output** resolution and
presentation (exposure + ACES|AgX → swapchain) runs there. Under
`--upscaler taa` the two extents are equal and the upscale slot records a
native blit, so the graph has one shape regardless of the selected
upscaler.

This matches [Vulkan Renderer](renderer.md)'s `draw_frame` walkthrough and
[Shader Pipeline](shader-pipeline.md)'s pass table; neither currently
names the `record_geometry_pass`/`record_post_passes` split (extracted
under #1748) as an anchor — this doc is the first to cite those two
function names directly.

## Related cross-cutting docs

This doc's interior-only scope skipped exterior grid loading/streaming,
the save/load system, and AI package execution — covered respectively by
[Exterior Grid Streaming](exterior-grid-streaming.md),
[Save/Load Round-Trip](save-load-roundtrip.md), and
[NPC Spawn → AI Packages](npc-spawn-ai-packages.md).
