# ByroRedux Engine Documentation

This is the entry point for engine internals. If you came here from the
[README](../../README.md), it's the next layer down: how each subsystem is
built, where the code lives, and what guarantees it makes.

If you have not built or run the project yet, begin with
[Getting Started](../getting-started.md). This index assumes you already have
a working checkout and want to understand or change engine internals.

## Subsystems

| Doc | Crate(s) | What it covers |
|---|---|---|
| [Pipeline Overview](pipeline-overview.md) | all | Cross-cutting: one interior cell load traced end-to-end, CLI → parse → NIFAL → ECS spawn → scheduler → GPU upload → present |
| [Workspace Map](workspace-map.md) | all | File-level map of every crate and the binary; moved out of CLAUDE.md, read on demand |
| [Exterior Grid Streaming](exterior-grid-streaming.md) | byroredux, plugin, renderer | Cross-cutting: WRLD/LAND → terrain+REFRs, async pre-parse worker, multi-cell streaming, door-teleport cell swap |
| [Stream-Boundary State Continuity](stream-boundary-state-continuity.md) | byroredux, core | BUILT (2026-12-09). One design for two flagged gaps sharing every hard part: EX-14/15's persistent-CELL "reconcile instead of re-spawn" and EX-16's actor/package snapshot-restore across ordinary despawn/respawn. FormID-keyed state (never raw `EntityId`), traced against real `Seated`/`TravelState`/`AmbientPackageRuntime`. Design authority: `byroredux/src/cell_loader/stream_snapshot.rs` (1 389 lines) |
| [Save/Load Round-Trip](save-load-roundtrip.md) | save, byroredux | Cross-cutting: curated ECS snapshot, validation gates, atomic write + ring buffer, M45.1 live load-apply (FormId-keyed deltas + player-pose restore) |
| [NPC Spawn → AI Packages](npc-spawn-ai-packages.md) | byroredux, plugin, core | Cross-cutting: NPC_ spawn dispatch, PACK record parsing, package selection, and the currently runtime-backed procedures — honest about subsystem-blocked gaps. Documents the FO3/FNV flat-package path; see [PACKAL](packal.md) for the Skyrim+ tree/template path this doc predates. |
| [NAVM Pathfinding](navmesh-pathfinding.md) | byroredux, plugin, core | PARTIAL. Resident NAVM triangles, tile seams, and authored links feed locomotion waypoints. Full funnel string-pulling and door and cover triangle semantics remain open. |
| [Cross-Cell Actor Travel](cross-cell-travel.md) | byroredux, plugin, scripting | SHIPPED (2026-11-14). How an actor reaches a destination in another space ([PRD](../prd/cross-cell-actor-travel.md)): the `SpaceGraph` of load doors (navmesh door links as a filter), the saved relocation ledger and offscreen journeys, logical identities for unloaded persistent actors, scripted `MoveTo` / `MoveToPackageLocation` across spaces, followers through doors, and the Phase 0 census |
| [Music](music.md) | byroredux, audio, plugin, scripting | SHIPPED (2026-11-14). How the games' background music plays ([PRD](../prd/game-music.md)): one directive per layer (Hold, Sting, Script, Battle, Location) translated from each game's cell, worldspace, region, default-object and New Vegas audio-marker sources, shuffled playlists and crossfades, battle music and stings, `PlayMusic` / `StreamMusic`, the movie hold, `music.status`, and the Phase 0 verify items |
| [xWMA Decoding](xwma-decoding.md) | xwma, audio, byroredux | PARTIAL. In-process effects, voice, and streamed music decoding. Windows adjudication of short decodes and the remaining music stack work are open. [Phase 1 results](xwma-phase1-results.md). |
| [xWMA Audio Decoding — Phase 0 findings](xwma-phase0-findings.md) | xwma, audio | Findings collected 2026-11-24 for PRD §9 delivery sequence: RIFF form/chunk/tag verification, WMA v2 decoder candidates, FFmpeg `wmav2` oracle, palette separators, loop units, authored inputs, Starfield BA2 survey |
| [xWMA Audio Decoding — PRD](../prd/xwma-audio.md) | audio, byroredux | ACTIVE (2026-11-25). In-process effects and voice decoding, with live exterior and battle music verified in Skyrim SE and Fallout 4. The remaining music-stack behaviors are tracked in Phase 4. |
| [Sneak and Detection](sneak-detection.md) | core, byroredux, scripting, physics | BUILT (PRD SHIPPED 2026-11-19; designed 2026-11-15). How the stance, detection and its consumers work ([PRD](../prd/sneak-and-detection.md)): the sneak stance and its input, the per-game `StealthRules` row, the detection tick and its per-detector timers, the FO3 formula as `Fallout3.exe` computes it, levels and alert states, the actor-to-actor sight test, the CPU light level, consumer migration, sneak attacks per game, the indicator per HUD, and the Phase 0 settings census, vanilla references and verify items |
| [Video Playback](video-playback.md) | byroredux, video, audio, scripting | SHIPPED (2026-11-14). How the games' Bink movies play ([PRD](../prd/bink-video-playback.md)): the in-process Bink 1 / Bink 2 decoders, the full-screen player holding the game, the picture locked to the soundtrack's position, the mute and pause-music hold, `PlayBink` from ObScript and Papyrus (the Papyrus script frozen until the movie ends), start sequences from each game's INI and executable defaults, and the Phase 0 census and verify items |
| [Architecture Overview](architecture.md) | all | Design principles, workspace layout, crate dependency graph |
| [ECS](ecs.md) | core | Components, storage backends, queries, scheduler, resources |
| [Vulkan Renderer](renderer.md) | renderer | Init chain, RT pipeline, multi-light, BLAS/TLAS, swapchain |
| [Renderer Evaluation](renderer-evaluation.md) | renderer, byroredux | Deterministic Cornell convergence captures, denoiser A/B, performance metadata, and comparison workflow |
| [Shader Pipeline](shader-pipeline.md) | renderer | All shader files, G-buffer layout, GPU data types (`GpuCamera`/`GpuInstance`/`GpuMaterial`/`GpuLight`), descriptor sets, pass order, pipeline cache |
| [Shadow Pipeline Trade-offs](shadow-pipeline-tradeoffs.md) | renderer | Alpha-era constants (`W_CLAMP`, TAA γ, M=8, 24-bit seed) with invalidation conditions |
| [Penumbra-Aware Shadow Filter](penumbra-aware-shadow-filter.md) | renderer | IMPLEMENTED (2026-11-05, #6603). M-LIGHT RLT-SHD-003: shadow-filter reach sized per pixel from the traced blocker distance (Fernando 2005 PCSS estimate), screen-space blocker search, tier-shed iterations |
| [Path Tracing](path-tracing.md) | renderer, byroredux | PROPOSED (2026-11-02), exporter sections only: deterministic Cornell → Mitsuba 3 exporter (M51 PTR-VAL-004) and M-LIGHT's rung subsection (*k*<sub>exp</sub>, BSDF mapping, component recipes); M51 Phase 0 writes the rest |
| [FSR 3.1 Integration Plan](fsr3-upscaler-integration-plan.md) | renderer, fsr3-sys | Render/output extent split, temporal input contracts, mask policy, phase-by-phase execution record |
| [FSR 3.1 Troubleshooting](fsr3-troubleshooting.md) | renderer, fsr3-sys | Symptom→cause guide for the upscaler path: silent blit fallbacks, smearing, ghosting, FP16/FP32, bench gotchas |
| [Procedural Volumetric Fog](procedural-volumetric-fog.md) | renderer, plugin, nif | Froxel V-buffer, hybrid Z, temporal reprojection, TLAS/BLAS visibility, FSR masks, runtime knobs, and measurement table |
| [Original-engine fog captures](fnv-fog-capture-kit.md) | scripts, plugin | Capture plugin, steps and analyser that check VLM-HF-001's fog curve against Fallout: New Vegas itself (#7428); not yet run in the original game |
| [Fire/Smoke/Explosions Plan](fire-volumetrics-plan.md) | renderer, core | Six-phase quality and performance plan for the froxel combustion solver, corrected by the Phase 0 survey; tracking #6531 |
| [Fire/Smoke/Explosions Phase 0](fire-volumetrics-phase0.md) | renderer, core | Survey of the current pipeline (sim lives in the froxel grid), phase-by-phase what is already done, and the per-pass GPU baseline with reproducible capture script |
| [NIF Parser](nif-parser.md) | nif | Block-type dispatch (~254 arms, source of truth: `blocks/dispatch.rs`), version handling, robustness |
| [NIFAL — NIF Abstraction Layer](nifal.md) | nif, byroredux | `Imported*` → canonical ECS translation boundary; material, particle, collision, LOD slices |
| [EXAL — Exterior Abstraction Layer](exal.md) | byroredux, renderer | NIFAL mirror for outdoor rendering: terrain, sky, sun, weather, water, LOD |
| [EXAL — Ground Cover (procedural grass)](exal-groundcover.md) | byroredux, renderer | EXAL sub-doc. Deliberate divergence from the CE grass model: engine-authored density field + GPU scatter + vertex-shader blades; per-game `GRAS`/`LTEX` demoted to a palette hint |
| [EXAL — Terrain height maps](exal-terrain-height.md) | byroredux, terrain-height | EXAL sub-doc. Per-layer height maps for terrain layer blending: source tiers (authored / normals / brightness), the on-disk `terrain-height/` cache, `BYRO_CACHE_DIR`, `GENERATOR_VERSION` |
| [Terrain displacement near the camera (TSD-4 design note)](terrain-displacement.md) | renderer, byroredux | REVIEWED 2026-11-21 (#6198); spike #7150 go; stage 4.1 (#7152) shipped 2026-11-22; stage 4.2 (#7221, patches in the TLAS) built and measured, closed 2026-12-28 (noise measurement and RT screenshots: #8132): camera-following cell-contained terrain patches, compute-displaced from the TSD-3 blended height, BLAS refit; upward-only over the base mesh; cost estimates tagged derived / anchored / unmeasured + a go/no-go measurement spike |
| [EXAL — SpeedTree generator and rendering](exal-trees.md) | byroredux, spt, renderer | EXAL sub-doc, PROPOSED (rewritten 2026-11-28 for the [SpeedTree Geometry PRD](../prd/speedtree-geometry.md)). The generator is built (`crates/spt`) and the engine draws its trees behind `render.tree_geometry_preview`, off by default. `.spt` holds no geometry (#3808), so ByroRedux generates it: generator pipeline and what each setting must change, variants and off-thread loading, ray-traced cutouts and wind, LOD tiers, the resemblance tool, and the reasons for the PRD's approved limits. Trunk collision is in [PHYSAL §8](physal.md#8-trees) |
| [SpeedTree Geometry — PRD](../prd/speedtree-geometry.md) | spt, byroredux, renderer, physics | ACTIVE (2026-12-07). Generated 3D trunks, branches, fronds and foliage for every Oblivion / FO3 / FNV `.spt` tree, measured against the shipped whole-tree billboards |
| [PHYSAL — Physics Abstraction Layer](physal.md) | nif, physics, byroredux | Per-game Havok → one canonical articulated-physics spec → solver; ragdolls (Oblivion/FO3/FNV/Skyrim), double-ended (source game + backing solver) |
| [WATAL — Water Abstraction Layer](watal.md) | byroredux, renderer, physics | Per-game WATR/water → one canonical water state → render **and** solver; Skyrim-modelled, dumber games translate up; double-ended (render + physics); buoyancy/flow/swim/drown |
| [SKYAL — Sky Abstraction Layer](skyal.md) | renderer, byroredux | PARTIAL. Downstream of EXAL, so game-agnostic by construction. Shared `include/sky.glsl` + the measured bloom-overdrive fix are landed; sky cubemap bake (RT miss / reflections / ambient) and the volumetric cloud layer are specified, not built. Carries the deterministic sky-capture harness and its two traps (sRGB screenshots, stale `.spv` builds) |
| [Cloud Styles — PRD](../prd/cloud-styles.md) | renderer, byroredux | ACTIVE (2026-12-08; #7938). Credible, changing cloud shapes, with styles set by weather signals and a per-worldspace profile. |
| [CHARAL — Character Abstraction Layer](charal.md) | core, plugin, byroredux | Per-game character **ruleset** (attributes/skills/perks/leveling) → one canonical character state (`ActorValues` + `CharacterLevel` + `Perks` + `Background`); 3 families (Fallout SPECIAL+XP, TES skills→level, Starfield mix); translates *rules*, not just data |
| [Oblivion Actor Values — PRD](../prd/oblivion-actor-values.md) | plugin, core, scripting, byroredux | SHIPPED (2026-11-19; #7007). Oblivion's pre-`AVIF` actor values resolved and populated, so CHARAL's Oblivion ruleset, detection, sneak attacks, disposition and `GetAV` read real values (#6995) |
| [Oblivion Actor-Value Identity — PRD](../prd/oblivion-actor-value-identity.md) | plugin, core, scripting, save, byroredux | SHIPPED (2026-11-19; #7021). The engine identity, load-order slot and portable-save contract behind Oblivion Actor Values' Q1, and the execution sequence for that PRD's phases |
| [Oblivion skill-use leveling — PRD](../prd/oblivion-skill-use-leveling.md) | core, scripting, byroredux, save | SHIPPED (2026-11-22; #7047). Oblivion's classic level-up: skill use raises skills, skill rank-ups feed the attribute bonuses and the level, sleep applies it, and the level-up adds Health (#7044) |
| [Hand Equipment — PRD](../prd/hand-equipment.md) | plugin, core, scripting, byroredux | SHIPPED (2026-11-29; #7397). Skyrim hand occupancy, persistence, readers, and NPC dual-wield spawn loadouts. The PRD records slot, save, live block and oil-pool checks. |
| [Hand Equipment — design](hand-equipment.md) | plugin, core, scripting, byroredux | Skyrim's authored equip slots, canonical `EquipmentSlots` state, equip actions, hand readers and NPC loadout rules. |
| [Player spellcasting — PRD](../prd/player-spellcasting.md) | scripting, sdk, byroredux, core | SHIPPED (2026-11-22; #7077). The player readies and casts a spell on Oblivion (gate, Magicka and Fatigue cost, Self / Touch / Target delivery) and a cast with a valid target feeds the six magic schools; split out of the skill-use cast-action follow-up. |
| [Player archery — PRD](../prd/player-archery.md) | plugin, core, scripting, byroredux | SHIPPED (2026-11-22; #7055). The player's bow on Oblivion and Skyrim: equipped arrows, draw and release, a straight arrow first (ballistic a declared gap, a settings choice), damage as documented, and Oblivion's Marksman feed (#7055).
| [Portable Save References — PRD](../prd/portable-save-references.md) | core, scripting, save, byroredux | SUPERSEDED (2026-12-09). Replaced by Legacy Mod Compatibility's LMC-SAV-002 to -004; the remainder is #7951 to #7953 |
| [Portable save reference inventory](portable-save-reference-inventory.md) | core, scripting, save, byroredux | COMPLETE (2026-12-29; #7951). Field-by-field catalog of every registered column and serialized field, the six identity classes, the conversion rules and the registry/shape guard under LMC Phase 7 |
| [PACKAL — Package Abstraction Layer](packal.md) | plugin, scripting, byroredux | Unlike its `*AL` siblings, the parse-time fork is already unified (`PackRecord` carries both PACK shapes); the real gap is execution-time — Scene-driven package execution exists, ambient (non-Scene) execution didn't understand Skyrim+'s tree/template shape at all. Two slices shipped 2026-08-19: Sandbox (722 of 2,052 real `Skyrim.esm` NPCs resolve a radius, up from 0) and Patrol (514 more, 1,369 total now resolve some ambient behavior) — "Wander" was investigated as a third candidate and rejected: real content has no standalone Wander leaf (see packal.md §5). |
| [Archives (BSA + BA2 + CSG)](archives.md) | bsa | BSA v103/104/105, BA2 v1/2/3/7/8 GNRL + DX10, FO4 `.csg` precombined geometry |
| [Plugin Loading](plugin-loading.md) | plugin, core | ESM parser, Form ID system, load-order remap, conflict resolution; `PluginManifest` / `DataStore` / `DependencyResolver` (designed; no production caller, #5609) |
| [Built-in Fixes](builtin-fixes.md) | plugin, scripting, nif, byroredux | PROPOSED. Every script-extender and unofficial-patch fix for every supported game built into core: per-game fix catalog, cited and re-derived (never redistributed), guarded by vanilla preconditions, applied after official content so user plugins still win |
| [Legacy Mod Compatibility — PRD](../prd/legacy-mod-compatibility.md) | plugin, sdk, mod-runtime, scripting, ui, save, byroredux | ACTIVE (2026-11-03). The product contract over every mod mechanism of the six target games: a five-class disposition model (works / redundant / not applicable / port / unsupported) per mechanism per game, the "wrongs righted" register with the compat risk each removal creates, a candidate conformance corpus, metrics, phases, and the nine decisions it needs |
| [Distant LOD Completion — PRD](../prd/distant-lod-completion.md) | byroredux, renderer, nif | SHIPPED (2026-11-27; shipped 2026-11-19). M35 remainder, every phase issue closed (#6633): the coverage gate over every ring, Oblivion/FO3 distant trees, per-cell moat closure on Skyrim/FO4 objects and Skyrim trees, authored FO3/FNV lattices, reversed-Z; FO3 `.dtl` trees retired per cell and all tree moats counted (#7431) |
| [Texture Streaming — PRD](../prd/texture-streaming.md) | renderer, bsa, byroredux | ACTIVE (2026-12-08). M39: mip-chain-aware loading, on-demand high mips, VRAM budget with LRU eviction |
| [Memory Residency — PRD](../prd/memory-residency.md) | plugin, renderer, physics, core, byroredux | ACTIVE (2026-12-04). Host RAM of a loaded world on every title: whole-plugin record data, the host copy of GPU geometry, per-placement collision shapes, allocator retention and growth over a long session; per-scene budgets. |
| [Engine Worker Pool — PRD](../prd/worker-pool.md) | byroredux, core | SHIPPED (2026-12-07). One pool for the engine's background CPU work: a priority class on every job, thread and byte allocation per class, one apply contract on the owning thread, and telemetry; the Phase 4b mask derivation is its first client |
| [Engine Worker Pool — design](worker-pool.md) | byroredux | SHIPPED (2026-12-07), #7790. Scheduler over std threads: three classes, a reserved Visible worker, byte accounting, per-kind apply sites, blocking waits, the coordinator lane |
| [Engine background work — census](worker-pool-census.md) | byroredux, core, video, debug-server | COMPLETE (2026-12-06), #7790. Every pool and thread the engine builds, with apply points, panic and cancel behaviour; oversubscription and noise-floor measurements checked in |
| [Starfield Memory Efficiency — PRD](../prd/starfield-memory.md) | plugin, sfmaterial, physics, renderer, byroredux | SUPERSEDED (2026-12-03). Replaced by Memory Residency; kept for its Starfield measurements. |
| [Perk Entry Points — PRD](../prd/perk-entry-points.md) | plugin, core, byroredux | ACTIVE (2026-11-20). M24.2 remainder: decode residue, hook catalog, Quest/Ability bodies, perk gates, observability (Phases 1 and 2 shipped) |
| [Crafting Support — PRD](../prd/crafting-support.md) | plugin, scripting, core, native-ui, save, byroredux | ACTIVE (2026-12-05). Authored recipes, atomic inventory and equipment changes, mod conformance, and per-game station and research rollout. |
| [Item Wear and Field Repair — PRD](../prd/item-wear-field-repair.md) | plugin, scripting, core, byroredux | ACTIVE (2026-12-30). Weapons and armor lose condition with use/damage; the player repairs in the field when the Jury Rigging perk applies; entry points 48 and 68 compose. Tracking #8147. |
| [Ammunition Case Recovery — PRD](../prd/ammo-case-recovery.md) | plugin, scripting, core, byroredux | ACTIVE (2026-12-30). Firing may return a spent casing as an ammo item; entry point 57 composes the recovery chance. Tracking #8148. |
| [Enemy Health on the HUD — PRD](../prd/enemy-health-hud.md) | plugin, scripting, ui, core, byroredux | PROPOSED (2026-12-29). Targeting an actor shows its composed Health on the HUD; entry point 47 composes. Tracking #8149. |
| [Crafting](crafting.md) | plugin, scripting, core, native-ui, save, byroredux | DESIGN (Phase 0, 2026-11-30; #7655). The design of the [Crafting Support PRD](../prd/crafting-support.md): per-dialect ingest into one canonical recipe, station and session, load-order-keyed catalog, one atomic plan-preview-commit transaction, the equipment-modification contract, research, rewards and saved state |
| [Crafting corpus](crafting-corpus.md) | plugin, scripting, byroredux | PHASE 0 (2026-11-30; #7655). Measured census of every title's recipes and stations, the Fallout 3 workbench script, the per-title reward table and the verify register; reproduced by `scripts/crafting-census.py` |
| [AI Packages Completion — PRD](../prd/ai-packages-completion.md) | plugin, scripting, byroredux | ACTIVE (2026-12-07). M42 remainder: Find object types, UseWeapon classes, scheduling, package-driven door passage and FO4+ locomotion |
| [Door Runtime](door-runtime.md) | core, physics, scripting, byroredux, plugin | PARTIAL. Authored in-cell door motion, locks, sounds, and saved state are wired. Skyrim SE and Fallout 4 passed the sequence gate. The snap fallback and obstruction checks remain open. |
| [Door Runtime — PRD](../prd/door-runtime.md) | core, physics, scripting, byroredux, plugin | ACTIVE (2026-11-24). In-cell door open state, motion, collision, locks, sounds and saves; the prerequisite of NPC door passage (AIP-DOOR); decisions Q1-Q4 decided |
| [Cross-cell actor travel — PRD](../prd/cross-cell-actor-travel.md) | byroredux, scripting, save, plugin | SHIPPED (2026-11-14). An actor whose package or script destination lies in another cell gets there: through the load door while watched, offscreen while not, and stays there across loads and saves |
| [VATS and Action Points — PRD](../prd/vats.md) | core, byroredux, ui | ACTIVE (2026-12-06). #6350 remainder: VATS menu, limb damage, playback camera, FO4 slow-motion lane |
| [VATS limb captures](vats-limb-captures.md) | docs | Fill-in sheet for the VATS-LIMB-004/005/007 vanilla captures (#6646), with the body-part and weapon constants already read from the master. |
| [VATS runtime](vats.md) | core, byroredux, plugin, scripting, renderer | Mode and time ownership, targeting, AP reservations, limb damage, menu and playback. Includes the vanilla capture protocol and verification status. |
| [Sneak and Detection — PRD](../prd/sneak-and-detection.md) | core, scripting, physics, byroredux | SHIPPED (2026-11-19). The player's sneak stance, NPC detection of the player, the sneak-attack multiplier and the HUD detection indicator, and the conditions and perks that read them |
| [Game UI Integration — PRD](../prd/game-ui-integration.md) | ui, menuxml, byroredux | ACTIVE (2026-12-13). M48 for Oblivion, FO3, FNV, Skyrim and Fallout 4: menu surfaces, registry and stack, host behaviour, gfx stubs, fonts, HUD meters, race menu, Oblivion sleep/rest and level-up menus |
| [Bink video playback — PRD](../prd/bink-video-playback.md) | byroredux, video, bink2, binkaudio, audio, renderer | SHIPPED (2026-11-14). The games' own Bink movies (engine-started intros and logos, script `PlayBink` requests) play full-screen with sound and can be skipped |
| [Game Music — PRD](../prd/game-music.md) | plugin, audio, byroredux | SHIPPED (2026-11-14). Oblivion / FO3 / FNV music controller: location music per cell and region (RDMD/XCMT, MUSC folders, MSET/ALOC media sets), combat override, stings, movie pause; Skyrim/FO4 MUSC stack waits on a separate xWMA PRD |
| [Volumetric Lighting — PRD](../prd/volumetric-lighting.md) | renderer, plugin, byroredux | ACTIVE (2026-11-29). M55 remainder: region weather, the authored fog profile, exterior light shafts (incl. the owner-decided exterior haze floor), interior shaft coverage and aerial perspective |
| [Reference-Quality Post-Process — PRD](../prd/reference-post-process.md) | renderer | PROPOSED (2026-11-01). M58 remainder: bloom filter and placement vs the upscaler, DOF, motion blur, 3D LUT grading, authored IMGS/IMAD lens fields |
| [Material and Decal Layering — PRD](../prd/material-decal-layering.md) | renderer, nif, byroredux | PROPOSED (2026-11-05). M59: decal projection, micro-detail normals, anisotropic specular, RT decals in GI |
| [Starfield Material Maps — PRD](../prd/starfield-material-maps.md) | sfmaterial, nif, core, renderer, byroredux | SHIPPED (2026-12-07). Starfield opacity, roughness, metalness and ambient-occlusion data from the material database, on visible surfaces and traced hits. Tracking #7419 |
| [Wet Surface and Storm Accumulation — PRD](../prd/wet-surface-accumulation.md) | renderer, byroredux, plugin | PROPOSED (2026-11-05). M61: wet / snow / radstorm grime surface states driven by water contact and WTHR |
| [Subsurface Scattering — PRD](../prd/subsurface-scattering.md) | renderer, byroredux | PROPOSED (2026-11-01). M56: Burley SSS for skin and organics, eye cornea refraction |
| [Hair and Fur Shading — PRD](../prd/hair-shading.md) | renderer, nif, byroredux | ACTIVE (2026-12-05), #7773. M57: one hair system for every game: classify, derive the missing card inputs, fibre BSDF, solid core with soft fringe, fractional RT shadows |
| [Hair shading](hair-shading.md) | renderer, nif, byroredux | Phase 0 (#7774) closed: the design (PRD revisions 10 to 12 follow it), with the censuses, baselines and prototypes behind it. Phase 1 (#7775): the hair class and its debug views; shading unchanged |
| [Reference-Quality Lighting — PRD](../prd/reference-lighting.md) | renderer, byroredux | ACTIVE (2026-12-05). M-LIGHT: soft penumbras, contact shadows, per-frame sky IBL, multi-bounce GI, held to a converged Mitsuba 3 reference on Cornell rungs |
| [Radiance Cache and GI Coverage — PRD](../prd/radiance-cache-gi-coverage.md) | renderer, byroredux | ACTIVE (2026-11-19). Every on-screen surface gets traced GI at any distance: the hash-grid radiance cache replaces the footprint gate (reference-lighting RLT-GI-012), with a LOD scheme that does not cut GI by distance or grazing angle |
| [Realtime Radiance Cache — Design](radiance-cache.md) | renderer, byroredux | PROPOSED (drafted for Radiance Cache and GI Coverage PRD rev 18). The *how* for the realtime hash-grid radiance cache: layout, hash, level function, update and resolve passes, contract with `triangle.frag`'s path walk |
| [Path Tracing Reference Mode — PRD](../prd/path-tracing-reference-mode.md) | renderer | PROPOSED (2026-11-02). M51: full PT, ReSTIR-PT, SHARC radiance cache, screenshot/cinematic reference |
| [Neural Denoiser — PRD](../prd/neural-denoiser.md) | renderer | ACTIVE (2026-12-12). M54: small NN replacing the SVGF spatial filter, trained on engine captures |
| [Neural Denoiser — Design](neural-denoiser.md) | renderer | DRAFT (2026-12-23). M54 Phase 0 design: the first topology candidate (kernel prediction, 3 layers of 16 channels), the budget, the weights and capture formats, the timer bracket, history-age buckets. The complete pass was timed: in one fused dispatch KP-16 fits four of five scenes and misses Dugout Inn by 7–17 %, only smaller variants fit every scene, so the choice of candidate or Q4 is the owner's; Işık 2021 unread |
| [In-Engine World Editor — PRD](../prd/world-editor.md) | sdk, debug-protocol, debug-server, plugin, byroredux | PROPOSED (2026-11-01). M50: ECS-native cell editor with hot reload, undo, content-addressed plugin output |
| [P2P Co-op — PRD](../prd/p2p-coop.md) | core, save, byroredux | PROPOSED (2026-11-01). M60: deterministic replication for up to 4 players, host authority and migration, no server |
| [LLM Dialogue Plugin — PRD](../prd/llm-dialogue-plugin.md) | mod-runtime, scripting, sdk | PROPOSED (2026-11-01). M62: opt-in local LLM dialogue on DIAL/INFO, plugin space only, no network |
| [OpenXR VR — PRD](../prd/openxr-vr.md) | renderer, platform, byroredux | PROPOSED (2026-11-01). M63: stereo rendering and controller input through OpenXR |
| [Procedural Exterior Cells — PRD](../prd/procedural-exteriors.md) | byroredux, plugin, renderer | PROPOSED (2026-11-01). M64: exterior cells generated from heightmap, biome rules and noise |
| [Cross-Platform Builds — PRD](../prd/cross-platform-builds.md) | all | PROPOSED (2026-11-01). M70: Windows native and macOS via MoltenVK, three-platform CI |
| [Decentralized Mod Hosting — PRD](../prd/decentralized-mod-hosting.md) | plugin, mod-runtime | PROPOSED (2026-11-01). M72: content-addressed mod distribution resolved through the plugin DAG |
| [glTF and USD Asset Export — PRD](../prd/asset-export.md) | nif, bsa, byroredux | PROPOSED (2026-11-01). M80: round-trip vanilla meshes and materials to glTF/USD and back as a plugin |
| [Visual Scripting — PRD](../prd/visual-scripting.md) | scripting, sdk | PROPOSED (2026-11-01). M81: behavior-tree node graph over the M47.0 event hooks |
| [Asset Preprocessing Pipeline — PRD](../prd/asset-preprocessing.md) | bsa, renderer, byroredux | PROPOSED (2026-11-01). M82: one-shot bake of BSA/BA2 into a memory-mappable native bundle |
| [GPU-Driven Rendering — PRD](../prd/gpu-driven-rendering.md) | renderer | PROPOSED (2026-11-05). M52: mesh/task shaders, GPU culling, GPU-generated indirect draws |
| [Virtual Geometry — PRD](../prd/virtual-geometry.md) | renderer, nif | PROPOSED (2026-11-01). M53: cluster mesh format with simplification chain and GPU cluster selection |
| [MCM Host](mcm-host.md) | scripting, native-ui, save, byroredux | PARTIAL (LMC-UI-002). Slices 1–5 serve SkyUI, MCM Helper, and Fallout 4 MCM through the native host. New Vegas MCM remains open in slice 6. |
| [Extender Catalog and Version Probes](extender-catalog.md) | scripting, sdk, byroredux | BUILT (2026-11-24), LMC-SCR-004/005/010. The per-function SKSE64 / F4SE / NVSE-family / OBSE catalog with introduced-in versions and measured engine coverage, the eager preflight scan, and per-mod version-probe answers (`SKSE` / `F4SE` served at run time; ObScript probes wait on the NVSE byte forms) |
| [PapyrusUtil Host](json-util.md) | scripting, byroredux | BUILT (2026-11-24), LMC Q5. PapyrusUtil's `JsonUtil` (values, lists, paths) and `StorageUtil` (form-keyed values, saved; its `File*` functions) served by the engine's Papyrus VM in PapyrusUtil's own file format; writes confined to the profile's `moddata` directory over a mod's shipped files; bounded size. |
| [JContainers Host](jcontainers.md) | scripting, byroredux | BUILT (2026-11-24), LMC Q5. JContainers 4.3.4's `JValue` / `JArray` / `JMap` / `JFormMap` / `JIntMap` / `JDB` / `JFormDB` / `JAtomic` on a saved engine heap: owners and 10-second temporary ownership by mark and sweep, JSON in JContainers' format, paths; Lua not served. |
| [Sandboxed Linked Mods](sandboxed-linked-mods.md) | mod-runtime; plugin, scripting, core, save, ui (planned links) | Implemented isolated Component Model host foundation plus requirements for typed engine/mod links, C++ portability, ECS barriers, persistence, and high-count profiles |
| [ESM Records](esm-records.md) | plugin | Cell loading, items, NPCs, factions, leveled lists |
| [Asset Pipeline](asset-pipeline.md) | byroredux, nif, bsa | TextureProvider, mesh cache, NIF→ECS import, BGSM/BGEM material merge |
| [Animation](animation.md) | core, nif | Keyframe pipeline, controllers, blending stack, GPU skinning |
| [Cell-Placed Skinned Census](cell-skinned-census.md) | byroredux, nif | MEASURED (2026-12-05), #7536. Every skinned model each game's masters place through a cell, by what drives its bones; Phase 0 of the PRD below |
| [Cell-Placed Skinned Statics — PRD](../prd/cell-skinned-statics.md) | byroredux, nif | SHIPPED (2026-12-07), #7536. Cell-placed skinned references that a sequence or behavior graph drives get a `SkinnedMesh` and a bone palette instead of rendering frozen in bind pose |
| [Bone-Palette Packing — PRD](../prd/bone-palette-packing.md) | core, renderer, byroredux | SHIPPED (2026-12-01), #7672. #7535: size each skinned mesh's bone-palette span by the bones it binds instead of reserving 144 |
| [Bone-palette distribution](bone-palette-distribution.md) | nif, renderer | Bound bones per skinned mesh for every installed game, the chosen size classes, and the padding and capacity they predict (#7673) |
| [Natural character movement — PRD](../prd/character-movement.md) | byroredux, core, physics, nif, hkx | ACTIVE (2026-12-01). Walking, transitions, feet on stairs and slopes, short climbs and physical reactions, built from each game's own clips on top of the Rapier kinematic controller |
| [Character locomotion](locomotion.md) | byroredux, core, physics, nif, hkx | Locomotion sets, tick and pose ownership, per-need fallbacks, and the Phase 0 baseline |
| [Locomotion clip census](locomotion-census.md) | nif, hkx, bsa | Generated by the `locomotion_census` example: what each installed game ships to move its actors with, and what the engine can read of it (MOT-DX-005) |
| [Character movement baseline](locomotion-baseline.md) | nif, hkx, bsa | MEASURED (2026-12-02). Frame-counted player route measurements for all eight installed game lines, regenerated byte-for-byte at `ad9ebbd098eeb5bbcf37565e84c2bb1549de8143` |
| [Physics](physics.md) | physics | Rapier3D integration, NIF collision → ECS → stepper, player body |
| [Cell Lighting](lighting-from-cells.md) | byroredux | XCLL extraction, RT integration |
| [Physical Lighting Backbone](physical-lighting-backbone.md) | core, byroredux, renderer | Canonical units/emitters, explicit visibility layers, shared transport, adaptive ray allocation, temporal reconstruction, reference tests |
| [Material Abstraction](material-abstraction.md) | byroredux, nif | Per-game material translation to canonical `Material`; glass/PBR classify |
| [Per-game Translation Survey](per-game-translation-survey.md) | nif, byroredux | Game-specific quirks, shader variant coverage, known gaps per title |
| [UI System](ui.md) | ui | Scaleform/SWF via Ruffle, deferred texture upload |
| [Scripting](scripting.md) | scripting | ECS-native scripting (events, timers, condition evaluator, M47 arc) |
| [Papyrus Parser](papyrus-parser.md) | papyrus | `.psc` → AST parser (M30.2), language grammar |
| [Game Loop](game-loop.md) | byroredux | winit integration, frame loop, cell loading |
| [Coordinate System](coordinate-system.md) | nif, byroredux | Z-up→Y-up, CW rotations, transform composition |
| [String Interning](string-interning.md) | core | `FixedString`, `StringPool`, `Name` component |
| [C++ Interop](cxx-interop.md) | cxx-bridge | `cxx` crate bridge, FFI boundary |
| [Platform](platform.md) | platform | winit windowing, raw handles |
| [Launcher](launcher.md) | boot-request, game-detect, byro-launcher, core, bsa, plugin | PARTIAL. P1–P3 provide Steam install detection and validation, a separate `eframe`/glow launcher, `BootRequest` handoff, and shared settings with GPU preflight. Registry and GOG discovery, Continue and compatibility, and Mods remain open. |
| [Game Compatibility](game-compatibility.md) | all | Per-game parse rate matrix and known gaps |
| [FO4 CSG Format](fo4-csg-format.md) | bsa | `BSPackedGeomObject` TLV spec for FO4 precombined geometry |
| [Geometry Defect Triage](geometry-defect-triage-workflow.md) | nif, byroredux | Workflow for diagnosing and fixing mesh import artefacts |
| [Debug CLI](debug-cli.md) | debug-protocol, debug-server, byro-dbg | Live ECS inspection, Papyrus expression queries, screenshots |
| [Texture Upscale Workbench](../../tools/texture-upscale/README.md) | bsa, byro-texture-upscale | BSA/BA2 set discovery, external ESRGAN reference pass, semantic-map guided upscale |
| [Memory Budget](memory-budget.md) | renderer, bsa, byroredux | VRAM/RAM ceilings, SSBO sizes, LRU eviction thresholds, deferred-destroy queue |
| [Texture Streaming](texture-streaming.md) | renderer, bsa, byroredux | IMPLEMENTED through Phase 3, Phase 4 in progress (2026-11-04). M39: residency state machine, floor rule (256 px, measured), wanted-mip estimate, promotion queue, budget and eviction; BA2/BSA census and read-cost tables |
| [Testing](testing.md) | all | Unit + integration test inventory, how to run |
| [Dependencies](dependencies.md) | all | Workspace crates and per-crate deps |

## Designs, plans, fixtures and ruleset captures

Per-feature design records, frozen fixtures, execution plans and the
[CHARAL](charal.md) per-game data captures. Plans and status records are
dated snapshots; [ROADMAP.md](../../ROADMAP.md) is the live source of truth.
Product requirements (the promise a feature makes, reviewed before its
first implementation issue) live in [docs/prd/](../prd/README.md) and are
also rows in the subsystem table above.

| Doc | Crate(s) | What it covers |
|---|---|---|
| [Story Manager](story-manager.md) | plugin, scripting, byroredux | `SMBN`/`SMEN`/`SMQN` decode and event dispatch through the quest lifecycle (#5366, Phases 0–4) |
| [Dialogue Trees](dialogue-trees.md) | plugin, byroredux | Greeting, line-lifetime, force-greet and voice layers (#5367) |
| [Playable Vertical Slice](playable-vertical-slice.md) | all | P0–P5 phase record: what each phase of the playable slice proved |
| [P2 Combat Fixture](p2-combat-fixture.md) | byroredux | Frozen real-data actor/weapon target for the first combat loop |
| [P2 Combat Animation & Sound Fixture](p2-combat-anim-sound-fixture.md) | byroredux | Combat tail: animation and sound decode verdicts against the real archives |
| [P4 Quest Fixture](p4-quest-fixture.md) | byroredux, scripting | Skyrim MS01 "The Forsworn Conspiracy" as the authored-objective/dialogue fixture |
| [Near-Term Action Plan](near-term-action-plan.md) | all | 2026-09-20 priority spine and open-issue triage (historical snapshot) |
| [Exterior Readiness Plan](exterior-readiness-plan.md) | byroredux, renderer | Execution plan for a dependable cross-game open-world path |
| [RT Lighting & Material Recovery](rt-lighting-material-recovery.md) | renderer, byroredux | 2026-08 execution contract for ray-traced lighting and material correctness |
| [Interior Godrays Status](interior-godrays-status.md) | renderer, byroredux | Hand-off: time-of-day light shafts and sky apertures in interiors (in progress) |
| [Interior Shaft Openings](interior-shaft-openings.md) | renderer, byroredux | Inventory of interior shaft openings measured in the live engine, and where the census and the engine disagree (VLM-INT-001, partial) |
| [Dependency Update Follow-ups](dependency-update-followups-plan.md) | all | Follow-ups after the 2026-10 crate update (rapier 0.36, glam 0.33, egui 0.36, kira 0.12, wasmtime 49, Ruffle) |
| [M27 Phase 1 Survey](m27-phase1-survey.md) | core, byroredux | Per-system read/write/structural-mutation survey behind the scheduler access declarations |
| [M47.0 Event Hooks Design](m47-0-design.md) | scripting | Event-hooks runtime design, retained for architecture history |
| [M47.2 Scripting Runtime Design](m47-2-design.md) | scripting, papyrus | Full scripting runtime design (Tier 3) |
| [M47.2 Recognizer Scaling](m47-2-recognizer-scaling.md) | scripting | Recognizer-catalog corpus characterization and tiered design |
| [M47.3 Quest Alias Design](m47-3-quest-alias-design.md) | plugin, scripting | `ALST`/`ALLS` decode and the alias-fill runtime |
| [NIF → Engine Translation Layer](nif-engine-translation-layer.md) | nif, byroredux | Closed umbrella issue #1277: original problem statement and translation-boundary design |
| [Starfield ESM Roadmap](starfield-esm-roadmap.md) | plugin | Starfield ESM parser action plan |
| [Starfield ESM Phase 0 Baseline](starfield-esm-phase0-baseline.md) | plugin | Phase 0+1 measurement baseline for the Starfield ESM parser |
| [SDK v0.1 Development Plan](sdk-v0.1-development-plan.md) | sdk, mod-runtime | SDK and extension platform development plan |
| [SDK v0.1 Next Action Plan](sdk-v0.1-next-action-plan.md) | sdk, mod-runtime | SDK hand-off backlog |
| [CHARAL — FNV / FO3 Ruleset](charal-fnv-fo3-ruleset.md) | core | Skill-based Fallout `CharacterRuleset` data capture |
| [CHARAL — FO4 Ruleset](charal-fo4-ruleset.md) | core | Perk-only Fallout 4 `CharacterRuleset` data capture |
| [CHARAL — FO76 Ruleset](charal-fo76-ruleset.md) | core | Fallout 76 `CharacterRuleset` data capture |
| [CHARAL — Oblivion Ruleset](charal-oblivion-ruleset.md) | core | Oblivion gameplay-system formulas downstream of the core ruleset |
| [Oblivion skill use](skill-use.md) | core, scripting, byroredux | The original's skill-use model decoded from `Oblivion.exe` (cost, banking, rank-up, the `SKIL` amounts, the action census) and the emitter contract the engine's systems follow (#7049) |
| [CHARAL — Skyrim Ruleset](charal-skyrim-ruleset.md) | core | Skyrim `CharacterRuleset` gameplay-system formulas |
| [CHARAL — Starfield Ruleset](charal-starfield-ruleset.md) | core | Starfield `CharacterRuleset` data capture |

## Legacy reference

- [Papyrus API Reference](../legacy/papyrus-api-reference.md) — what the script runtime needs to mirror
- [Creation Engine UI](../legacy/creation-engine-ui.md) — Scaleform menu architecture

## Quick Reference

| What | Where |
|---|---|
| ECS types | `byroredux_core::ecs::*` |
| Math (`Vec3`, `Quat`, etc.) | `byroredux_core::math::*` |
| String interning | `byroredux_core::string::{StringPool, FixedString}` |
| Form IDs | `byroredux_core::form_id::{FormId, PluginId, FormIdPool}` |
| Animation | `byroredux_core::animation::*` (`AnimationClipRegistry`, `AnimationPlayer`) |
| Vulkan context | `byroredux_renderer::VulkanContext` |
| Mesh registry | `byroredux_renderer::mesh::MeshRegistry` |
| Texture registry | `byroredux_renderer::texture_registry::TextureRegistry` |
| NIF parsing | `byroredux_nif::parse_nif`, `byroredux_nif::import::*` |
| BSA reader | `byroredux_bsa::BsaArchive` |
| BA2 reader | `byroredux_bsa::Ba2Archive` |
| ESM cell index | `byroredux_plugin::esm::cell::parse_esm_cells` |
| ESM record index | `byroredux_plugin::esm::records::parse_esm` |
| Plugin manifests (designed; no production caller, #5609) | `byroredux_plugin::PluginManifest` |
| Sandboxed mod runtime | `byroredux_mod_runtime::{SandboxRuntime, SandboxConfig, Principal, CapabilitySet}` |
| Physics world | `byroredux_physics::PhysicsWorld` |
| Physics sync system | `byroredux_physics::physics_sync_system` |
| Window creation | `byroredux_platform::window::create_window` |
| C++ bridge | `byroredux_cxx_bridge::ffi::*` |
| Debug protocol | `byroredux_debug_protocol::{DebugRequest, DebugResponse}` |
| Debug server | `byroredux_debug_server::start()` |
| Debug CLI | `tools/byro-dbg` binary |
| Texture upscale workbench | `tools/texture-upscale` binary |

## Stats

Live counts (test totals, LOC, source files, parse-rate matrix,
bench-of-record) live in [ROADMAP.md → Project Stats](../../ROADMAP.md).
This doc deliberately does **not** mirror those numbers — every fact
should live in exactly one home, and ROADMAP is refreshed at every
session-close ritual.

For an at-the-keyboard live count:

```bash
cargo test --workspace --lib 2>&1 | grep "^test result:" | \
    awk '{s+=$4} END {print "tests:", s}'
find . -name "*.rs" -not -path "*/target/*" -not -path "*/tests/*" | \
    grep -v "/tests/" | xargs wc -l | tail -1
```

Per-game NIF parse-rate sweeps live in
[Game Compatibility](game-compatibility.md). ESM record categories
indexed are listed in [ESM Records](esm-records.md).

## Reading order

If you're new to the codebase, here's a sane reading path:

1. [Pipeline Overview](pipeline-overview.md) — the big picture first: one
   request traced end-to-end, with pointers into everything below
2. [Architecture Overview](architecture.md) — orient yourself in the workspace
3. [ECS](ecs.md) — the data model everything else hangs off
4. [Vulkan Renderer](renderer.md) — how frames get drawn
5. [NIF Parser](nif-parser.md) and [Archives](archives.md) — how raw bytes become geometry
6. [ESM Records](esm-records.md) — how raw bytes become world state
7. [Asset Pipeline](asset-pipeline.md) — how those two come together at cell load
8. [Game Loop](game-loop.md) — how the engine ties it all together at runtime

For a single-day onboarding, [Pipeline Overview](pipeline-overview.md) →
[Architecture](architecture.md) → [ECS](ecs.md) is enough to understand the
engine end-to-end.
