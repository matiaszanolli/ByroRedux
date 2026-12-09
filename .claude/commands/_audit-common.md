# Shared Audit Protocol — ByroRedux

Referenced by every audit skill. Not a slash command (leading `_`). Keep this file lean: it is loaded on every audit run.

## Layout, ownership, references

- **Tree**: `docs/engine/workspace-map.md` is the authoritative file-level tree; it is not in context, so read the part you need. Never trust a hand-typed tree in a skill — `ls` / `git ls-files` it.
- **Who owns what**: `.claude/commands/_audit-owners.md` (path → owner audit → risk floor). One table; `/audit-incremental` routes from it and `_audit-validate.sh` flags unowned code. Do not restate ownership inside a skill.
- **Layout traps** (each has made an audit stale): thin-dispatch **file + directory pairs** exist — check both: `byroredux/src/{scene,cell_loader,systems,save_io,components}.rs` beside `{…}/` (`systems.rs` is a bare re-export; the bulk is the dir), `byroredux/src/npc_spawn/seam_blend.rs` + `seam_blend/`, `crates/renderer/src/mesh.rs` + `mesh/`, `crates/scripting/src/{fragment,scene}.rs` + dirs (inside `fragment/`, `effects.rs` keeps `apply_effect`/`apply_effects` while adbd468e2 (#5468) moved the resolvers, deferred queue and per-family appliers into `effects/`), `crates/plugin/src/esm/records/misc.rs` + `misc/`, `crates/scripting/src/mcm.rs` + `mcm/` and `mcm/helper.rs` + `helper/` (the MCM host model; `mcm/` also holds the engine's `.psc` base scripts, ce0f153ce, e6b3615ad); **split hubs** (a small `.rs` hub over the bulk in its directory; ef3dafe38 #5800, c0de708ae #5801, 83fce5388 + d7c47d741 #5804, d7c47d741 #5585/#5805): `crates/scripting/src/{fragment/vm,translate/effects,condition}.rs` beside `vm/`, `effects/`, `condition/`, `byroredux/src/save_io.rs` beside `save_io/`, `byroredux/src/cell_loader/exterior.rs` beside `exterior/` (the `apply_job`, `persistent` and `worldspace` jobs live in the dir, 1d383cc5a #6271), `crates/plugin/src/esm/cell/mod.rs` beside `lighting.rs`/`walkers.rs`/…, `byroredux/src/detection.rs` (24-line hub) beside `detection/` (`tick`, `sight`, `light`, `indicator`; M65), and `crates/plugin/src/esm/records/misc/world/` (11a20095b, #6947: the old single *misc/world.rs* is a directory, one child per record family: `activator_terminal`, `keyword`, `lighting`, `navigation`, `region`, over `mod.rs`). **A path-scoped `git log` / `grep` on a hub file sees only the hub** (it silently returned 0 commits where the directory had 24) — scope to the `<stem>/` directory and cite the child file that owns the symbol; `crates/renderer/src/vulkan/{volumetrics,sky_cube}.rs` beside `{…}/` (the dir holds only sub-parts; the `.rs` stays the bulk). `acceleration/`, `scene_buffer/` and `byroredux/src/env_translate/` (the old single *env_translate.rs*; `mod.rs` plus `climate`, `fallback`, `lod`, `region_weather`, `sky_weather`, `tod`, `water`) are genuine splits behind a thin `mod.rs`; `context/`, `boot/`, `render/` are splits whose `mod.rs` still carries real logic, so read both. `crates/nif/src/blocks/shader/` is a directory. `byroredux/src/{app_events,crafting,input_actions}.rs` carry real logic beside a directory (`app_events/` holds the bench summary, frame captures and telemetry mirrors, `crafting/` the shared transaction plus the `modify`, `schematics`, `sourcing` and `report` parts, `input_actions/` the movement replay); `byroredux/src/menu_stack.rs` carries real logic (the M48 menu stack); its `menu_stack/` holds only `tests.rs`. `byroredux/src/{app_frame,app_step,barter,menuxml_loading}.rs` carry real logic beside a directory too (the ground-cover preparation and the HUD / Scaleform overlay tick moved to `app_frame/groundcover.rs` and `app_frame/ui_overlay.rs`, aecabc5f4, #7917; the exterior streaming step's pool admission and boundary dispatch moved to `app_step/streaming.rs`, 6ba6f8194; the trade cart and the Fallout trade rules to `barter/`; the loading spinner to `menuxml_loading/`), `crates/core/src/ecs/resources/mod.rs` keeps the core resources beside `telemetry.rs` (the diagnostic stats) and `capture.rs` (the screenshot and depth capture bridges, ca274bf3f, #7918), and `byroredux/src/interaction.rs` re-exports `byroredux/src/input_actions.rs`, which owns actions, bindings and `ActionState` (a906dbdea, #7489). `crates/core/src/stealth.rs` sits beside `stealth/` (one file per game's formula, M65). `crates/scripting/src/obscript_schematics.rs` carries real logic beside `obscript_schematics/` (`takeover.rs`). Two renderer files share the stem *radiance_cache*: `crates/renderer/src/radiance_cache.rs` is the CPU mirror of the GLSL hash grid, `crates/renderer/src/vulkan/radiance_cache.rs` the pipelines. `ImportedMaterial` is nested at `ImportedMesh.material`, not flat fields. `crates/cxx-bridge` (26-line `lib.rs` + a 9-line C++ stub) and `crates/platform` (60 LOC) are placeholders — the live native FFI is `crates/fsr3-sys`, `crates/xwma` (a C shim over a statically built FFmpeg `wmav2`, fetched by its `build.rs`; 04c6eef82) + Ruffle/wgpu.
- **Reference docs** (code-verified; cite, don't paraphrase). Renderer: `docs/engine/{renderer,shader-pipeline,memory-budget,shadow-pipeline-tradeoffs,rt-lighting-material-recovery,physical-lighting-backbone,fsr3-upscaler-integration-plan,radiance-cache,hair-shading}.md`. Abstraction layers: `nifal.md`, `exal.md` (+`exal-groundcover.md`, `exal-trees.md`, `exal-terrain-height.md`, `terrain-displacement.md` whose §7.1 is the as-built), `skyal.md`, `watal.md`, `physal.md`, `charal.md` (+six `charal-*-ruleset.md`), `packal.md`. Data: `plugin-loading.md`, `esm-records.md`, `nif-parser.md`, `archives.md`, `fo4-csg-format.md`, and outside `docs/engine/`, `docs/clean-room-decoders.md` (the Bink decoders' rules and provenance) and `docs/clean-room-pex.md` (the `.pex` decompiler's). Runtime traces: `pipeline-overview.md`, `game-loop.md`, `exterior-grid-streaming.md`, `stream-boundary-state-continuity.md`, `save-load-roundtrip.md`, `npc-spawn-ai-packages.md`, `navmesh-pathfinding.md`, `cross-cell-travel.md`, `music.md`, `video-playback.md`, `worker-pool.md`, `texture-streaming.md`, `playable-vertical-slice.md` (+ fixtures `p2-combat-anim-sound-fixture.md`, `p4-quest-fixture.md`). Other: `ecs.md`, `animation.md`, `physics.md`, `scripting.md`, `papyrus-parser.md`, `ui.md`, `launcher.md`, `debug-cli.md`, `testing.md`, `builtin-fixes.md`, `sandboxed-linked-mods.md`, `sneak-detection.md` (M65), `skill-use.md` (Oblivion skill-use leveling), `door-runtime.md`, `crafting.md`, `vats.md`, `locomotion.md`, `mcm-host.md` (Mod Configuration Menu host; check its status lines against code), `extender-catalog.md`; full list `docs/engine/index.md`; status floor `docs/feature-matrix.md` (re-check rows against code). Per-game survey: `per-game-translation-survey.md`, `game-compatibility.md`.
- **Shared vocabulary pin** (restored 2026-09-20 after the a43b19603 slim-down dropped it; the count is load-bearing — `material_translate`'s `documented_texture_role_list_matches_the_struct` audits this file, #3904/#3465): `MaterialTextureSet<T>` (`crates/nif/src/import/types/material.rs`) replaces per-game texture slot numbers with 26 named roles (source-agnostic) + `decals: [T; 4]`. NiTexturingProperty / BSShaderTextureSet / BGSM / BGEM / BSEffectShaderProperty all populate the SAME roles — game-specific slot numbers must not survive past the NIF import boundary.

## Game Data Locations

```
Oblivion:   /mnt/data/SteamLibrary/steamapps/common/Oblivion/Data/
Fallout 3:  /mnt/data/SteamLibrary/steamapps/common/Fallout 3 goty/Data/
Fallout NV: /mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data/
Skyrim LE:  /home/matias/Games/skyrim-original/drive_c/Program Files (x86)/The Elder Scrolls V Skyrim/Data/
            (2011 release, Wine prefix; BSA v104 zlib, HEDR 0.94 / form v40 — not SE's v105 LZ4 / 1.71 / v44;
            tests read it via BYROREDUX_SKYRIMLE_DATA, falling back to this prefix — crates/nif/tests/common/mod.rs;
            the plugin crate's skyrim_le_data_dir (crates/plugin/src/esm/test_paths.rs) falls back instead to a
            .../steamapps/common/Skyrim/Data path that does not exist here, so plugin tests need the variable set)
Skyrim SE:  /mnt/data/SteamLibrary/steamapps/common/Skyrim Special Edition/Data/
Fallout 4:  /mnt/data/SteamLibrary/steamapps/common/Fallout 4/Data/
Fallout 76: /mnt/data/SteamLibrary/steamapps/common/Fallout76/Data/
Starfield:  /mnt/data/SteamLibrary/steamapps/common/Starfield/Data/
```

Severity scale: `.claude/commands/_audit-severity.md`.

## Methodology

- Be skeptical; assume bugs exist even where code "looks fine". Re-read the code path for every claim. After a finding, try to disprove it; keep only what survives.
- Prefer concrete evidence (call sites, data flow, configs) over assumption. Grep before Read; paginate (≤1500 lines/Read); write findings incrementally; finish one dimension before the next.
- Rust: read the SAFETY comment around every `unsafe`; trace lifetimes through borrows; check `Send + Sync` on Component/Resource types; verify destroy-before-parent for Vulkan objects; check TypeId-sorted lock acquisition for multi-component queries; cite the Khronos spec for Vulkan behaviour.
- Source-scan guards (#4604/#4842/#5164): a test that greps source for a needle must scan `source_scan::production_text`, not a whole-file `include_str!` — the test's own literals otherwise satisfy it, and the guard is vacuous. The shared public helper is `crates/core/src/source_scan.rs`: `production_text` (loud when the file has no test module), `production_text_or_whole` (a list of files, some without tests), `strip_test_modules` (interleaved test modules / item-level scans), `count_identifier` (69fd54fb2); the cut needle is `\n#[cfg(test)]\nmod `, never a bare `find("#[cfg(test)]")` (it also truncates at a `#[cfg(test)] fn`/`use`). `no_source_scan_cuts_with_the_weak_cfg_test_needle` (`byroredux/src/workspace_hygiene_tests.rs`) fails on a new weak cut outside an explicit allowlist (334458b3f, #5469), the bare `split_once("#[cfg(test)]")` spelling included since 8bd4f3b8b (#5824 migrated the 18 survivors that spelling had hidden); `crates/renderer/src/source_scan.rs` and `crates/physics/src/source_scan.rs` are older crate-private copies.
- Hot-path hashing (#2923): the per-frame render/skinning path is `FxHashMap`/`FxHashSet` end-to-end (`SkinSlotPool`, its `pose_dirty` set, `FrameInputs.pose_dirty`, `skin_offsets` in `byroredux/src/render/`); a reintroduced std `HashMap`/`HashSet` there is the regression (guards: the type ascriptions `hot_path_maps_are_fx_hashed` in `crates/renderer/src/vulkan/context/mod.rs` (fixed in d84a67cd9, #6687: the renderer's last replaceable source scans became type checks) and `skin_offsets_is_fx_hashed` in `byroredux/src/render/skin_offsets_hasher_tests.rs` (f5210e6e6, one pass of the binary-crate source-scan triage, #6686, closed by 0f4254eb6); `skin_slot_pool_maps_are_not_siphash` in `crates/core/src/ecs/resources/skin_slot_pool.rs`). Hot-path rule only — std hashing in load-time/parser/DoS-facing code is fine.

## Delta-first scoping (default for every audit)

1. Find the last report for this audit type: `ls docs/audits/AUDIT_<TYPE>_*.md | sort | tail -1` → date **D** (and its recorded HEAD).
2. Each dimension carries `Paths:` and `First step:` lines. Run `git log --since=D --format='%h %s' -- <Paths>` per dimension. A dimension with **no commits** since D gets one line ("unchanged since D — guard spot-checked") plus its `First step:`; spend the budget on changed dimensions.
3. `--full` (or an explicit `--focus <dimensions>`) overrides. A first-ever run is always full.
4. Re-verify a prior finding only via `/audit-regression`; here, dedup against it (below).
5. **Every dimension agent gets an explicit `model`**: an Agent call without one inherits the session
   model, and an untyped launch is `general-purpose`. `model: "sonnet"` for a dimension with commits
   since D (it traces new code and judges it); `model: "haiku"` for an unchanged one (it runs its
   `First step:` and checks the named symbols still exist). A specialist agent from `.claude/agents/`
   keeps the model its own file pins.

## Path-Reference Convention

Backticked file/dir paths and snake_case symbols in any skill (including this file) assert "exists right now". `.claude/commands/_audit-validate.sh` fails on stale paths and on backticked symbols found in no tracked source file (7f1e0db7a, #6381: the symbol corpus covers Rust, shaders, `scripts/*`, native sources, `.tsv` and `Cargo.lock`, never the validator itself; in the audit skills and shared files every part of a backticked `A::b` path must also appear on a non-comment code line or as a file stem, cefeae46b, #7515, so a deleted name that survives only in a comment fails; `bench_*` names are no longer skipped, 44911e4b1, #7514; the same bare-name check over `docs/engine` is advisory only and skips the data-name reference docs listed in `_audit-validate-symbol-exempt.txt`), and prints an advisory for a cited `#N` that GitHub reports CLOSED beside a "known open / still open" cue (1f6594b18, #6383; needs `gh`, `SKIP_ISSUE_STATE_CHECK=1` silences it). Historical, deleted or planned things go in *italics* or plain text; memory-slug names are italic, never backticked. Run the script before committing any skill edit; clear the advisory list rather than scrolling past it (it is what caught `GpuMaterial` documented at the wrong size).

**Never write an instruction to not look.** A skill may record a dated "known-open — do NOT re-litigate" fact pointing at the owning doc/issue (a rotting fact is checkable and correctable). It must never tell an auditor to "confirm absence rather than report it" — that becomes a blindfold over the newest, least-reviewed code and no gate can catch it (#3199).

## Deduplication (MANDATORY)

1. `gh issue list --repo matiaszanolli/ByroRedux --limit 400 --json number,title,state,labels > /tmp/audit/issues.json` — **open issues only** (`gh` defaults to `--state open`).
2. Search the finding's keywords in those titles, in `docs/audits/`, and in closed issues: `gh issue list --repo matiaszanolli/ByroRedux --state closed --search "<keywords>" --json number,title`.
3. OPEN → "Existing: #NNN", skip. CLOSED → verify the fix is in place; if regressed, "Regression of #NNN". No match → NEW.
4. **Reports dated before 2026-06-07 predate `/audit-publish`: an absent issue is NOT evidence the finding is open** (26 of 131 pre-cutoff CRITICAL/HIGH findings have no issue; a 3-of-3 spot check found all silently fixed). Verify such findings against the code and say which you checked.

## Base Per-Finding Format

```
### <ID>: <Short Title>
- **Severity**: CRITICAL | HIGH | MEDIUM | LOW
- **Dimension**: <audit area>
- **Location**: `<file-path>:<line-range>`
- **Status**: NEW | Existing: #NNN | Regression of #NNN
- **Description**: what is wrong and why
- **Evidence**: code snippet or exact call path
- **Impact**: what breaks, when, blast radius
- **Related**: findings / issues
- **Suggested Fix**: 1-3 sentences
```

Deep audits add fields (Trigger Conditions, Flow, Changed File …) — see each skill.

## Issue Labels

Only labels that exist (`gh label list --repo matiaszanolli/ByroRedux`); `/audit-publish` never creates labels. One **severity**, one **type**, ≥1 **domain**, **game** only when title-specific.
- Severity: `critical` `high` `medium` `low` `info`. Type: `bug` `enhancement` `documentation`.
- Domain: `ecs` `renderer` `vulkan` `pipeline` `shaders` `memory` `sync` `concurrency` `cxx` `nif` `nif-parser` `nifal` `import-pipeline` `esm-plugin` `animation` `physics` `character` `water` `terrain-exterior` `speedtree` `audio` `ui` `save-load` `scripting` `gameplay` `ai` `combat` `dialogue` `inventory` `quests` `legacy-compat` `performance` `safety` `dependencies` `tech-debt` `doc-rot` `test-gap` `info`.
- Game: `game:fnv` `game:fo3` `game:fo4` `game:fo76` `game:skyrim` `game:oblivion` `game:starfield`.
- `sync` = GPU (semaphores/fences/barriers/queues); `concurrency` = CPU (ECS locks, scheduler access, `RwLock`, races).
- No label of their own — map to the closest and flag it in the publish summary: BSA/BA2/CSG readers, FaceGen → `import-pipeline`; platform, debug-server/`byro-dbg`, SDK, launcher, audit infrastructure (`.claude/commands/`) → `tech-debt`. There is no `bsa` / `platform` / `debug-ui` / `maintenance` label.

## Report Finalization

1. Save to `docs/audits/AUDIT_<TYPE>_<YYYY-MM-DD>.md`. Open with: `**HEAD**: <short sha> · **Baseline**: <previous report or "none"> · **Audited**: <dims> · **Unchanged since baseline (skimmed)**: <dims>` so the next run can delta-scope.
2. Do NOT create GitHub issues. Tell the user: `/audit-publish docs/audits/AUDIT_<TYPE>_<date>.md`.
