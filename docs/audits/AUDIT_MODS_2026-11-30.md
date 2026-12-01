# Mod Support Audit — 2026-11-30

**HEAD**: 12831ea37 · **Baseline**: none (first mods audit) · **Audited**: Dimensions 1-5 · **Unchanged since baseline (skimmed)**: none

## Executive Summary

**63 findings: 0 CRITICAL, 4 HIGH, 44 MEDIUM, 15 LOW.** None duplicates a filed defect (checked against open and closed issues and `docs/audits/`). Several concern claims about work the phase issues #6669-#6676 still list as unbuilt; the finding there is the claim, not the missing work.

| Dimension | HIGH | MEDIUM | LOW | Total |
|---|---|---|---|---|
| 1. Mod profile | 2 | 6 | 5 | 13 |
| 2. Preflight and catalog | 0 | 18 | 3 | 21 |
| 3. Handoffs | 1 | 7 | 0 | 8 |
| 4. Corpus and gates | 0 | 9 | 4 | 13 |
| 5. Native extension host | 1 | 4 | 3 | 8 |

**Does a real mod load and work, start to finish?** Not shown. The one corpus mod tried, Campfire, loads and survives save, reload and removal from its boot state, fails the preflight rule, and has no acceptance scenario, so nothing here shows it working in play.

The HIGH findings:

1. **MODS-D5-01** — once a reference carrying native-extension state leaves the world, every later save is refused. Reproduced.
2. **MODS-D3-01** — JSON a mod ships never reaches JsonUtil or JContainers. Reproduced.
3. **MODS-D1-01** — a higher mod root that replaces only a plugin stops the original mod's archive from opening. Reproduced.
4. **MODS-D1-02** — under `--game skyrim_se`, an enabled Creation Club plugin's archive is never opened for scripts. Partly reproduced.

Themes among the MEDIUMs:

- **The preflight cannot yet be trusted as a verdict.** It takes call verdicts from the sandbox SDK's catalog rather than from the VMs that run legacy scripts (MODS-D2-01), drops calls no table names and still reports that every item is classified (MODS-D2-02), and can name a disabled root as a winner (MODS-D3-07). Several catalog rows claim services or replacements that do not exist (MODS-D2-11 to -16).
- **The conformance gate measures less than §7.3 asks.** Rules 1, 2 and 4 each pass things the PRD says should be checked (MODS-D4-01 to -03). One smoke gate can kill an unrelated process that holds its debug port (MODS-D4-07); check the port before running it.
- **Native extensions are not isolated from each other.** Queue limits and write batches are shared by every package (MODS-D5-02 to -04).

## What ran

| Evidence | Result |
|---|---|
| Baseline tests at 12831ea37 | `byroredux` filter 105 passed, 2 ignored; `byroredux-plugin` filter 30 passed; `byroredux-mod-runtime` 80 passed |
| Catalog checker, its self-test, conformance self-test | passed |
| `docs/smoke-tests/lmc-activation.sh` (FNV data, headless) | all legs passed |
| `lmc-conformance.py --headless`, real mod `sky-campfire` | activate pass (`Campfire.esm`); preflight **fail** (1 unclassified: `Interface/campfire/logo.dds`, a settings-menu image); scenario **missing** (none written); save pass (save, reload, load without the mod: 98 saved `campfire.esm` forms read as absent) |
| `--preflight`, real mod McmRecorder (not in the corpus) | "every item is classified"; coverage D1 42, D4 263, D5 11 |
| Generated-plugin engine runs | slot ceiling, disabled-root winner, archive pairing across roots |
| Two temporary tests in an isolated copy | MODS-D5-01 and MODS-D3-01 both reproduced; neither test is committed |

- **Campfire's save pass covers boot state only.** No scenario ran before the save (MODS-D4-02).
- **Real mods:** Dimensions 2 and 4 have real-mod evidence from the runs above, and one Dimension 3 seam (JContainers verdicts, filed under MODS-D2-01). The dimension agents themselves read code, tests and installed archive listings; Dimension 3's used the two mods to ground what mods ship. Dimension 5 ran against no real native package: none exists here. The two mods' files were unchanged afterwards (checksum of paths, sizes and times).
- **Not run:** `lmc-fold-conformance.sh` (`/audit-esm`'s) and `lmc-profile-change-save.sh` (see MODS-D4-07). No mod was played.
- **Tree state:** other sessions committed and edited this checkout during the run. No commit after 12831ea37 and up to the end of the run touched an audited path. The release engine was built from the live checkout while uncommitted renderer and terrain edits were appearing, so some may be in that binary; none is in the mod-loading code.
- **Unverified findings:** a finding whose Verification line says it was not independently checked rests on one agent's reading. Confirm it before fixing.

## Mechanism Matrix

### Traced with a real mod or a live run

| Mechanism | Game | Catalog | Where it breaks, or what proves it works |
|---|---|---|---|
| R1 plugin records | Skyrim SE | D1 | Works to activation and save: `Campfire.esm` loads and its saved forms are reported on removal |
| A2 paired archives | FNV, Skyrim SE | D1 | Works for one root (activation gate); breaks across roots (MODS-D1-01) and under the Skyrim profile (MODS-D1-02) |
| A10 / LMC-ID-011 mod roots | FNV | D1 | Gate passes; the conflict list ignores a disabled root (MODS-D3-07) |
| S4 extender calls | Skyrim SE | D1 / D5 | Preflight's two verdicts disagree (MODS-D2-01) |
| S5 JContainers | Skyrim SE | D4 | Calls the VM lists are reported `Unsupported` (MODS-D2-01); shipped JSON is unreadable (MODS-D3-01) |
| T3 slot ceiling | FNV | see MODS-D2-16 | Fails at the 253rd full plugin |

### All catalog rows, as traced by Dimension 2 (static)

"Traced" means a consumer was found in production code. It does not mean a mod was run. No mod was run.

##### D1 rows (all 36)

| Mechanism | Games (catalog D1) | Result |
|---|---|---|
| R1 new records | all | Fold consumes the activated order (traced). Preflight counts unloaded plugins D1 (D2-06). Ceiling D2-16 |
| R2 overrides | all | Fold plus `list_merge` traced at entry points; reason stale (D2-24). Field merge not re-verified (`/audit-esm`) |
| R3 deletions | all | `prune_deleted_records` and cell tombstones in `merge_placed_references` found. REFR/UDR semantics `verify` still open; not run per game |
| R4 injected | all | Only shallow: relies on FormID remap and #6670's checked LMC-REC-005. **Not independently traced**. #7329 open |
| R5 cell/worldspace | all | `merge_cell_override`, `inherit_partial_forms` found; per-field correctness not checked |
| R6 navmesh | all | `merge_navmeshes` into `spawn_navmesh_tiles` traced |
| R7 strings | sky, fo4, sf | Read beside the plugin or in its directory's archives. **Breaks** across mod roots (D2-17) |
| R8 header versions | all | **Not traced** beyond the fold's profile-game override (LMC-REC-009 warning) |
| R9 light/medium | sky, fo4, sf | `allocate_global_slot` traced; space limits 4096 / 256. Masking of out-of-space ids logs |
| R10 GMST | all | **Not re-traced**; relies on #6670's checked LMC-SET-002 and the PRD measurement |
| A1 loose files | all | `LooseDir` plus `mod_roots` traced for 12 roots. **Breaks** for `trees/` (D2-18) and `strings/` (D2-17). Preflight D2-05, D2-08 |
| A2 paired archives | all | `pair_archives` and `with_paired_archives` traced. Skyrim `- Textures` not paired (catalog `verify`). Preflight D2-06, D2-07 |
| A3 archive lists | all | **No consumer** (D2-11) |
| A5 DDS | all | `dds.rs` decoder with an explicit error for unsupported FourCC. ATI1/BC4U/BC5U legacy FourCCs are not in `map_fourcc`; LMC-AST-007 unchecked. Mod corpus not verified. facemods: D2-20 |
| A6 NIF/KF | all | **Not traced** (parser corpus is `/audit-nif`; LMC-AST-008 unchecked). Starfield `.mesh` unclassified |
| A7 sound/voice/lip | all | Layered sound provider; WAV/Ogg/MP3/FUZ per the code and docs, live gates for fo3, fnv, sky lip. **Breaks** on starfield (D2-21). Oblivion/FO4 voice not traced |
| A7.xwma.music | sky (fo4 D5) | Backed by the verified corpus mod's scenario; gate not run by me |
| A8 SpeedTree | obl, fo3, fnv | **Breaks** (D2-18) |
| A9 FaceGen | all | Prebaked facegeom path (Skyrim and later) and FGGS/EGM runtime traced. **`.egt` breaks** (D2-20). Starfield facegen and loose override not traced |
| A10.assets LOD | sky, fo4 | `.bto`/`.btr`, `.btt`/`.lst`, `lodsettings` readers exist. DynDOLOD dynamic-LOD data has no consumer (D2-23); misattribution (D2-09) |
| S1 Papyrus | sky, fo4, sf | Sky/FO4 provider and VM traced. Starfield: PEX parser and VMAD v6 decode exist; **VM execution on Starfield not traced**. Pattern D2-09 |
| S2 SCPT | obl, fo3, fnv | ObScript VM traced (ROADMAP 93-96% of call lines). Attribution of declined commands to the mod not checked. S3 never reported (D2-02) |
| S4.covered | all | **Breaks** (D2-01). fo3 and starfield have no extender catalog family at all |
| S7 VMAD/fragments | sky, fo4, sf | VMAD and fragment decode traced; Sky/FO4 attach relied on. Starfield execution not traced |
| N6 behaviour outputs | sky, fo4 | **Breaks** on skyrim (D2-12); fo4 unverified |
| U1 Scaleform | sky, fo4, sf | Sky/FO4 layered movie load (#7336). **Breaks** on starfield and unopened menus (D2-19) |
| U3 MenuXml | obl, fo3, fnv | Layered loader for the listed documents; other files unread (D2-19) |
| U4 translations | sky, fo4 (sf D5) | Verified in code: `set_translation_plugins(load_order)` into `merged_translation_table` over layered sources |
| U5 fonts | all | Sky `fontconfig` font library and fixed-name `.fnt` loading traced. FO4 partial, starfield none (D2-19). New `.fnt` names via INI `[Fonts]` are not read (fixed `font_paths`). Oblivion pattern D2-09 |
| U6 book PNG | sky | `book_menu.rs` `image_path` plus the verified corpus mod |
| T2.plugin | all | As R1, within the slot ceiling |
| T3.plugin | all | Loads as a plugin; "no ceiling" is false (D2-16) |
| T4.data | fo4 | Absent or undrawn bake falls back to REFRs (`effective_absorbed_refs`): verified in code |
| T7.registered | all | **No consumer** (D2-23) |
| T10.outputs | all | `load_order_import.rs` (core and binary) present, reached by `--import-load-order`; behaviour is Dimension 1's |
| T12 total conversions | all | **Never attempted** (D2-23) |

##### D2, D3, D4, D5 rows

| Mechanism | Disposition | Result |
|---|---|---|
| R11 SEQ | D2 | Claim holds: SGE quests start from QUST flags (`quest_stages.rs:1193`). No "ignored" note (D2-10) |
| A4 invalidation | D2 | Flag unread. Redirection BSA reported A2 D1 (D2-06). No note |
| A7.xwma | D5 | Conservative; not a false claim |
| A10.occlusion-dll, A11, S8, T2.necessity, T4.necessity, T5, T6, T11.* | D2/D3 | DLLs and cache files never loaded and INIs unread. T4.necessity false (D2-22), T2 reason stale (D2-24) |
| N1.binary, N3, N5, T9, T10.vfs | D3 | Nothing loaded. Game-dir gaps D2-25 |
| N1.facilities, N2, T1, T3.necessity | D2 | False (D2-15, D2-16) |
| S3, S6, N9, S4.uncovered, T7.other, A7.xwma (fo4/sky), A7.xwma.music (fo4) | D5 | Conservative as dispositions. S3 never emitted and unknown calls silent (D2-02). T7.other has no note or tracker |
| S5, U2 | D4 | Partly false (D2-14); call lines D2-01 |
| N4 | D4 | "Supported by source port to the SDK": the guide and worked port are unbuilt (#6675), and the report names no guide (D2-10). No separate finding |
| N7, N8, T8 | D4 | No code (D2-13) |
| U4 (starfield) | D5 | Honest |

### Handoffs, as traced by Dimension 3 (static)

| Mechanism (catalog) | Game | Break, or what proves it works |
|---|---|---|
| Activated order -> readers (R1-R5) | all | Works: `activate_plugin_args` rewrites `--master`/`--esm`; the only production `env::args()` readers are boot, the `effective_args` fallback and the importer; cell, save-load, headless and HUD readers use effective args |
| Localised strings (R7) | Sky/FO4/SF | BREAK D3-03; same-directory loose and paired-archive tables work |
| GMST (R10) | Obl/FO3/FNV | BREAK D3-08 (one spot check); the PRD's 240-read measurement not re-run |
| Loose textures/meshes (A1) | all | Works: `build_texture_provider` pushes loose tiers over both pools in root order |
| Paired archives (A2) | all | Works at the seam: flags appended per provider (`paired_archives_feed_every_provider...`); UI takes `--bsa`/`--textures-bsa` |
| FaceGen (A9) | Sky/FO4 | Works: path owner via `plugin_for_form_id` over load-order slots, bytes via mesh/texture pools |
| SpeedTree (A8), Oblivion DistantLOD | Obl/FO3/FNV | BREAK D3-02 (loose); archived copies resolve |
| LOD assets (A10) | Sky/FO4 | Read through the mesh/texture pools; `lodsettings` loose root present |
| Sound/voice/lip, xWMA (A7*) | all | Works: loose pool before archives; voice plugin name via `GlobalFormIdResolver` + `LoadedPluginSet` (ESL slots included) |
| Papyrus loose/archived (S1/S2) | Sky/FO4/SF | Works: loose roots highest first, paired spliced ahead in reverse |
| Extender calls (S4) | Sky/FO4/FNV/Obl | BREAK D3-05, D3-06 |
| Diagnostics (S4.uncovered) | Papyrus | BREAK D3-09 |
| JsonUtil/JContainers shipped files (S5/T8) | Sky | BREAK D3-01; profile-copy half works |
| MCM Helper / FO4 MCM files (U2) | Sky/FO4 | File seam works: `mcm` loose root, disabled roots excluded, player values per `<base master>/<profile-name>`, reinstall keeps state (#7476). Not run live; registration -> page -> value only read at the install seam |
| Scaleform movies, fonts, translations (U1/U4/U5) | Sky/FO4 | Works: `LayeredSources::interface` for HUD, `ui.open`, native `$` text; translation plugin list = full activated order (`load_order.rs:964`) |
| MenuXml menus/fonts/HUD art (U3/U5) | Obl/FO3/FNV | Works: `HudAssets::layered`; Oblivion fonts via `fonts` root, FO3/FNV via texture sources |
| Book PNGs (U6) | Sky | Works: `LayeredSources` over `textures\` with both archive flags |
| Movies, default INI | all | BREAK D3-04 |
| Disabled roots (LMC-ID-011) | all | Runtime works (loose omitted from `--loose-root`, plugins not paired); preflight BREAK D3-07 |
| Game INI keys (T5-T7) | all | Preflight never reports a mod INI key as honoured (T7.registered has no `ini_keys`); see Routed |

## Host Matrix

| property | verdict | evidence |
|---|---|---|
| One delivery path | VERIFIED | All eight families call `ExtensionHost::deliver` (activate, cell-load, equipment, input, custom, hit, update, session). The events-subscribe + `Active` gate is only there; input adds a second capability inside its `select`. Entries that run guest code outside `deliver`: `invoke_script_function` (status check; grant by route registration and again in `on_script_function`; `enter_guest` + `apply_delivery_result`), `invoke_console_command` (status check; same grant shape; both used), `install_package` → `initialize` (fresh instance; no `enter_guest`, so principal storage is not loaded into it, which is empty at boot anyway; seeds and commits legacy containers; host commands are refused because `accepting_commands` is false), `shutdown_all` → `shutdown` (status check; no snapshot load; legacy-container writes made there are discarded). Non-guest service calls (`invoke_papyrus_provider` engine aliases, StorageUtil, JContainers, ModEvent, `enqueue_published_event`, entity resolver) never enter a guest. Source-shape guards match the code. |
| Every family reaches its guest before cleanup | VERIFIED except MODS-D5-08 | All adapters are Late exclusives before `event_cleanup_system` (pinned by `extension_event_adapters_run_before_transient_cleanup`, `transient_cleanup_is_the_last_late_exclusive`). Late dialogue equips run before the equipment adapter. Fragment `Activate()` is queued to `PendingFragmentActivations` and flushed in the next Update, so it is not produced after the activation adapter. Markers inserted between frames (streaming cell loads) are delivered next frame. Filters (input action, session phase, custom channel, cadence) are applied in `select`, before entry. |
| Trap commits nothing | VERIFIED | `ModInstance::enter` clears `pending_commands`, stops accepting and quarantines; `quarantine` does the same for script-result violations; `apply_delivery_result` returns on `Err` before staging, so the instance's mutated legacy-container snapshot and storage overlay are dropped and the next entry reloads committed state. Only `Active` instances are entered. A trapping package does not block another. |
| Two-stage commit, first stage | VERIFIED atomic per delivery; DRIFTED on isolation | State, storage, containers, subscriptions and events are staged and swapped together. But the caps it checks are global (MODS-D5-02). |
| Two-stage commit, world stage | DRIFTED | MODS-D5-03 (four world groups), MODS-D5-04 (settings). Lethal actor-value writes do reach `Dead` + reconciliation + essential bleedout + KILL story event (`commit_actor_value_deaths`). `ActorValues::restore/set_base/set_override` all create the entry the following `expect` reads, including with aliases (no panic found). |
| Save refusal | DRIFTED | Refusal works for a live form-less entity and does not consume a quicksave slot; it also refuses rows of unloaded form-backed references (MODS-D5-01). |
| Preflight before teardown | VERIFIED (strictness: MODS-D5-07) | `live_load.rs` calls `preflight_extension_state` before any ledger restore or reload; it runs the same `validate_saved_state` as restore. Restore binds one entity per distinct form, so no failure that passes preflight and fails restore was found. |
| Absent-package rows kept verbatim | VERIFIED for component rows, principal storage, legacy containers; minor drift | `legacy_mod_event_builders` of an inactive principal are dropped by restore (no retained list). These are in-progress SKSE handles, so no finding. `preflight_extension_state`/`restore_extension_state` with no host check only rows and storage, not containers (practically unreachable: host is None only if `ExtensionHost::new` fails). |
| Handles die with the world | VERIFIED for live load; DRIFTED for cell unload | `world_generation_invalidates_old_entity_handles` exercises the `cfg(test)` method; the production bump is in `restore_saved_state` (generation 2 asserted by the round-trip test). Cell transitions bump nothing (MODS-D5-01). |
| All-or-nothing load, explicit grants | VERIFIED | `load_requested_extensions` stages host and settings registry and swaps only after every package installs; `install_package` stages schemas, storage, containers and provider aliases; grants are never inferred from requests. |
| Legacy shims principal-private, fail explicitly | VERIFIED (host side) | StorageUtil and JContainers resolve only the caller's principal and error without one; non-`None` ObjKey and unmatched shapes return errors. `LegacyContainerRegistry::release` collects only unowned objects, so no dangling reference that would fail `validate` at save was found in the paths read. |

## Findings

Ordered by severity, then dimension. Duplicates are folded under the finding that stays: MODS-D2-04 into MODS-D3-05, MODS-D2-05 into MODS-D3-07, MODS-D2-17 into MODS-D3-03, MODS-D2-18 into MODS-D3-02, MODS-D3-06 into MODS-D2-01.

### MODS-D1-01: A plugin's paired archives are searched only beside the winning plugin file, so a higher root that replaces just the plugin loses the original mod's archives
- **Severity**: HIGH
- **Verification**: **Reproduced** in the release engine with generated plugins: with one root, `Foo.esp pairs Foo.bsa`; adding a higher root that holds only `Foo.esp` gives `paired archives: none` and `Foo.bsa: no enabled plugin pairs with it, so it does not open`.
- **Dimension**: Mod profile / paired archives
- **Location**: `byroredux/src/plugin_activation.rs:259-287` (`pair_archives`), with `byroredux/src/mod_roots.rs:129-142` (`resolve_plugin`)
- **Status**: NEW (behaviour is described in `plugin-loading.md` item 5 and the PRD's "Built" note as "from its own directory", but it is not listed as a gap)
- **Mechanism**: A2, T10.vfs, T10.outputs
- **Game**: all
- **Description**: Mod roots stand in for a manager's virtual `Data`. A bare plugin name resolves to the highest root, but archive pairing lists only `Path::new(plugin).parent()`. `ModRoot.archives` is read only by the two reports. When root B ships only `Foo.esp` (patch, cleaned or translated replacer, ESL-flagged copy, MO2 overwrite after cleaning) over root A with `Foo.esp` + `Foo.bsa`, `Foo.bsa` is never opened. The game, seeing one merged Data, pairs it. The same gap covers an archive-only root: a higher root shipping a replacement `Foo.bsa` is never opened.
- **Evidence**: `pair_archives`: `let dir = Path::new(plugin).parent()...; listings.entry(dir).or_insert_with(|| ArchiveDirectory::new(list_dir(&dir))); names.paired(game, plugin)`. No other path opens a root's archives (grep `.archives`: only `commands/plugins.rs` counts and preflight).
- **Impact**: All of mod A's archived meshes, textures, sounds, scripts and materials are missing. Boot logs no warning. Preflight prints "no enabled plugin pairs with it, so it does not open", which names the wrong cause. The T10.vfs catalog reason ("as the virtual filesystem presents them") does not hold for archives. Workaround: pass every archive flag by hand.
- **Related**: #6670, LMC-AST-002, LMC-ID-012
- **Suggested Fix**: Build the pairing listing from the merged top level of the unmanaged root plus enabled roots (the higher root wins a file name), keeping the plugin's own directory for plugins outside every root.
- **Test to run**: temp roots A{Foo.esp (TES4 mastering FalloutNV.esm), Foo.bsa} and B{Foo.esp}; run `--master <Data>/FalloutNV.esm --mod-root A --mod-root B --esm Foo.esp --plugin-report`. Expected defect: `B/Foo.esp` is in the order and no paired line names `Foo.bsa`.

### MODS-D1-02: `--game skyrim_se` lists Creation Club archives without `--scripts-bsa`, and that listing stops pairing from adding it
- **Severity**: HIGH
- **Verification**: **Partly reproduced** on installed data: with explicit arguments `ccBGSSSE001-Fish.esm pairs ccBGSSSE001-Fish.bsa`; with `--game skyrim_se` nothing is paired. `push_optional_archive_args` passes only `--bsa`, `--textures-bsa`, `--sounds-bsa`. The installed archives hold 182, 54, 1 and 38 `.pex` names. That those scripts then fail to load follows from the code and was not observed. It needs a Creation Club plugin in the profile; the bare `--game` default loads only `Skyrim.esm`.
- **Dimension**: Mod profile / paired archives
- **Location**: `byroredux/src/boot/cli.rs:233-256` (`push_optional_archive_args`); `byroredux/src/plugin_activation.rs:235-241, 278-281`; `assets/debug_profiles.toml` `[profiles.skyrim_se] optional_bsas`
- **Status**: NEW
- **Mechanism**: A2 (and the script mechanisms of the CC content)
- **Game**: Skyrim SE
- **Description**: The optional tier expands into `--bsa`, `--textures-bsa` and `--sounds-bsa` only. `listed_archives` counts any archive flag, so `pair_archives` drops an archive already named by any of them, for every provider. `build_script_provider` reads only `--scripts-bsa` plus loose files. So the five profile CC archives never reach the script provider, even with their plugin active.
- **Evidence**: A BSA v105 directory read of the installed archives: `ccBGSSSE001-Fish.bsa` 182 `.pex`, `ccBGSSSE025-AdvDSGS.bsa` 54, `ccQDRSSE001-SurvivalMode.bsa` 38, `ccBGSSSE037-Curios.bsa` 1, `_ResourcePack.bsa` 1. All five are in `optional_bsas`. `Skyrim.ccc` lists the plugins, and the importer makes every `.ccc` entry present on disk active.
- **Impact**: Any SSE launch through `--game` or a profile boot request (including every imported load order) loads CC records with no compiled scripts: Fishing, Saints & Seducers and Survival Mode quests and objects do nothing. A launch by raw `--esm` paths pairs correctly, so the two routes disagree.
- **Related**: #3924, #6670
- **Suggested Fix**: Give the optional tier `--scripts-bsa` too (mind its first-wins order), or let pairing add the provider flags an already-listed archive lacks when the listing came from the profile expander.
- **Test to run**: `byroredux --game skyrim_se --master Update.esm --master Skyrim.esm --esm <Data>/ccBGSSSE001-Fish.esm --plugin-report` prints no pairing line for `ccBGSSSE001-Fish.bsa`. A unit test of `profile_archive_args` + `pair_archives` + `with_paired_archives` shows no `--scripts-bsa ...ccBGSSSE001-Fish.bsa`.

### MODS-D3-01: A mod's shipped JSON never reaches JsonUtil or JContainers (the loose index has no `skse` root, or any other non-asset folder)
- **Severity**: HIGH
- **Verification**: **Reproduced** by a temporary test: the control file under `scripts/` was readable through the same loose tier, while the shipped JsonUtil and JContainers files both read as absent.
- **Dimension**: Handoffs (mod roots -> script data readers)
- **Location**: `byroredux/src/mcm_files.rs:186-201,256-259`; `byroredux/src/asset_provider/archive.rs:70-73,171-183`; `byroredux/src/asset_provider/layered.rs:21-26`; `crates/scripting/src/json_util.rs:37-38,84-135`
- **Status**: NEW
- **Mechanism**: S5 (script-library Papyrus APIs), T8 (mod INI/JSON), LMC-SET-003
- **Game**: Skyrim (the JsonUtil / JContainers host)
- **Confidence**: CONFIRMED from code
- **Description**: `JsonFiles::read` takes the profile copy, else `sources.extract("skse\\plugins\\storageutildata\\...")`. `sources` is `LayeredSources::over(Vec::new(), args, &[""], &[])`: loose tiers only, no archives. A loose tier is a `LooseDir`, and `LooseDir::index_bounded` keeps only top-level folders in `LOOSE_ASSET_ROOTS` (textures, meshes, materials, geometries, music, sound, scripts, lodsettings, interface, menus, fonts, mcm). `skse` is not listed, so every `JsonUtil` path (`resolve` always yields `skse/plugins/...`) misses on the shipped side. JContainers (`resolve_data_path`, "anywhere under Data/") misses every folder outside the 12, and files at the top of `Data`. A root that ships only such files opens no tier at all (`open_loose` returns `None`). `JsonUtil` folder listing goes through the same tiers, so shipped files are not listed either.
- **Evidence**: the comment at `mcm_files.rs:257` says "Any loose tier: JContainers reads files anywhere under `Data/`". `docs/engine/json-util.md:39-40` and `docs/engine/jcontainers.md` section 2 say a read takes the profile copy "else a mod root's shipped file". The only host test of this struct (`json_util_files_write_and_list_in_the_profile_directory`) builds it with empty args, so only the profile half runs; the scripting-crate tests use a fake `shipped` map. Each side passes its own tests.
- **Real mod**: McmRecorder's recording root is `"Data/McmRecorder"` and it reads it with `JValue.readFromFile` / `readFromDirectory`. A recording distributed as a mod (`<root>/McmRecorder/*.json`) would never be seen.
- **Impact**: presets, defaults and data tables a mod ships read as absent; scripts run on their fallbacks with nothing attributing the loss. Preflight classifies `skse/plugins/*.json` and may list such a path in its winner section.
- **Related**: MODS-D3-02 (same index), MODS-D3-07; LMC Q5 / rev 48; #7472 (closed, different defect).
- **Suggested Fix**: give `JsonFiles` a reader that resolves a Data-relative path directly against `loose_dirs(args)` (case-insensitive, highest first, confined), rather than going through the asset-root index; add a test with a shipped file under a `--loose-root`.
- **To confirm at runtime**: temp root with `skse/plugins/storageutildata/m.json`, args `--loose-root <root>`; `JsonFiles.read(&resolve("m"))` is expected to return `None`.

### MODS-D5-01: Extension state on a reference whose cell unloads blocks every later save, and the guest's row is lost to that reference when it reloads
- **Severity**: HIGH
- **Verification**: **Reproduced** by a temporary test in an isolated copy of `12831ea37`: the control capture saved 1 row; after the despawn, capture returned `1 extension row(s) target transient entities without stable form identity; refusing a lossy save`. The second claim (a reloaded reference starts with empty state) was not tested. Needs an installed native package; none ships with the engine.
- **Dimension**: 5 (saved state)
- **Location**: `byroredux/src/extensions/persist.rs:144-171` (`capture_saved_state`); `byroredux/src/extensions/dispatch.rs:148-183` (`bind_entity`, the only move between `retained_rows` and live rows); `byroredux/src/extensions/mod.rs` (`EntityHandleRegistry`, entries are never removed per entity)
- **Status**: NEW
- **Confidence**: CONFIRMED from code (not run)
- **Mechanism**: native host
- **Game**: all
- **Description**: Live component rows are keyed by `EntityRef`. `handles.by_handle` maps that to a raw `EntityId` and is only cleared by a new world generation, which happens in production only in `restore_saved_state` (a successful live load; `ExtensionHost::begin_world_generation` is `#[cfg(test)]`). Nothing in `cell_loader` or streaming calls into the extension host when a cell is unloaded (the only external callers of the extensions module are boot, save commands, live load, `scene.rs` principal registration, console and the schedule). `World::despawn_batch` removes `FormIdComponent` and IDs are never reused. At the next save, `forms_by_entity` has no entry for the despawned entity, so the row counts as `unpersistable` and capture returns `UnpersistableRows`. The reference had a stable form identity; the host just never moved the row to `retained_rows` under it. `ExtensionCommand` has only `Set` and `IncrementI64`, so a guest cannot remove the row, and nothing else does. Saves stay refused for the rest of the session. The only exit is a successful load of an older save, which discards progress. If the cell reloads, the new entity gets a new handle; no retained row exists, so the guest reads empty state and starts a second row, while the orphan keeps blocking saves. The same is true after a live load whose reload fails after teardown (`live_load.rs`, `outcome == None` returns before `restore_extension_state`).
- **Evidence**: `persist.rs:149-155`: `let Some(form) = forms_by_entity.get(entity) else { unpersistable += 1; continue; };` then `Err(UnpersistableRows)`. `save_io/commands.rs:364-369` returns on that error. Documented contract, `docs/engine/sandboxed-linked-mods.md` §6.1: "missing packages and temporarily absent forms remain opaque and are written back unchanged, while returning forms rebind before event delivery." `crates/sdk/README.md` says the same ("retains rows for missing packages/forms"). Both hold only for rows that came out of a save. The error text ("target transient entities without stable form identity") is also wrong for this case. Vanilla gameplay state of an evicted reference is parked (`cell_loader::reference_state`); extension rows have no counterpart. `transient_entity_rows_abort_instead_of_producing_a_lossy_save` covers only a live entity with no form.
- **Impact**: Any package with own-component state subscribed to activate or cell-load. The shipped test component (an activation counter) is enough: activate a load door, walk through it (the activation is delivered in Late, the transition unloads the cell after the scheduler), and every save and quicksave fails (all go through `capture_extension_state` in `save_io/commands.rs`). With cell-load state, any exterior streaming eviction does it. A row on a really transient entity (projectile, created object) also blocks saving permanently after that entity is gone.
- **Trigger Conditions**: one installed package that writes component state on a reference that is later despawned.
- **Confirming test** (in `extensions/tests.rs`): `let slot = ExtensionHostSlot::from_host(host_with_package("org.example.unload")); let host = slot.host().unwrap(); let (mut world, entity) = world_with_form_and_host(slot, form_pair_for_test());` then `dispatch_activations([RawActivation { subject: entity, subject_form: Some(form_ref(form_pair_for_test())), activator: None, activator_form: None }])`; assert `capture_extension_state(&world, &mut empty_snapshot())` is `Ok(1)`; `world.despawn(entity)`; capture again. Expected: `Ok(1)` with the row saved under the form. Actual (predicted): `Err` "1 extension row(s) target transient entities ... refusing a lossy save". Second half: spawn a new entity with `FormIdComponent(pool.intern(form_pair_for_test()))`, dispatch again with the same `subject_form`; expected `count == 2`, predicted a second row with `count == 1`.
- **Related**: #4139 (same "handle outlives its entity" class, in the continuation queue). Save side → /audit-save.
- **Suggested Fix**: On cell unload (before `despawn_batch`, with the form map still available), move the rows of victim entities that have a form into `retained_rows` and drop their handle entries, so `bind_entity` rebinds them. Decide separately what happens to rows on entities with no form (drop with a diagnostic when the entity despawns; keep the refusal only while it is alive).

### MODS-D1-03: `MAST` names are decoded as lossy UTF-8, so a master with a Windows-1252 byte never matches its file
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Mod profile / identity
- **Location**: `crates/plugin/src/esm/reader.rs:1462-1465`
- **Status**: NEW (sibling of closed #4170, which fixed the same decode for `.STRINGS`)
- **Mechanism**: R1 / load order (LMC-ID-009, -011)
- **Game**: all
- **Description**: `masters.push(String::from_utf8_lossy(name).to_string())`. A cp1252 `é` (0xE9) becomes U+FFFD, so `plugin_key(master)` cannot equal the key of the on-disk `Café.esm`. Activation then disables the dependent as `MissingMaster` and cascades. If it is the `--esm`, boot is refused. The importer decodes `plugins.txt` through `decode_entry` (UTF-8, else cp1252; test `Café.esp`), so the two readers disagree about the same name. `build_remap_for_plugin` consumes the same strings.
- **Impact**: Any mod pair whose master's name is non-ASCII cannot load. The refusal suggests `--master M\u{fffd}...`, which cannot work.
- **Suggested Fix**: Decode `MAST` with `decode_entry`. Other legacy codepages (cp1250, cp1251) remain an LMC-ID-009 decision.
- **Test to run**: TES4 with `MAST` bytes `b"Caf\xe9.esm\0"`, profile [`Café.esm`, `Dep.esp`] through `read_profile_plugin` + `activate`. Expected defect: `Dep.esp` disabled, missing master.

### MODS-D1-04: Vortex root ordering tests whether a staged mod carries a path with a case-sensitive probe
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Mod profile / load-order import
- **Location**: `crates/plugin/src/load_order_import.rs:538-539` (`carries`), `:285-328`
- **Status**: NEW
- **Mechanism**: T10.outputs, A1
- **Game**: all (Vortex under Wine/Proton on Linux)
- **Description**: `staging.join(name).join(rel).is_file()` uses the winner's spelling of `relPath`. Another mod shipping `textures/x.dds` against a winner's `Textures\X.dds` is not seen as a loser. No edge is added and ties keep name order, so a later-named loser outranks the deployed winner. The roots are layered over `Data`, and the loose index folds case, so the loser's file replaces what Vortex actually deployed.
- **Impact**: Silent wrong asset or script wins, with no note. Folder-case differences between mods are normal because their authors worked on case-insensitive filesystems. Breaks LMC-ID-009 and the T10.outputs D1 claim "ordered so each deployed file's mod wins". `a_vortex_deployment_gives_its_staged_mods_as_roots_in_winning_order` uses identical case.
- **Suggested Fix**: Index each staged mod's files once under a folded key and look `relPath` up in it. This also removes the files x mods `stat` loop.
- **Test to run**: that test with ModA at `Textures/Shared.dds`, ModB at `textures/shared.dds`, `relPath` `Textures\\Shared.dds`, source ModA. Expected defect: roots `["ModA","ModB"]`, so ModB wins.

### MODS-D1-05: The import writes the last active plugin as `--esm`, so one unmet master there refuses the whole imported profile
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Mod profile / import to activation
- **Location**: `crates/boot-request/src/args.rs:153-161`; `byroredux/src/load_order_import.rs:31-60`; `byroredux/src/plugin_activation.rs:187-217` (`session_report`)
- **Status**: NEW. The `--esm`-must-activate rule is documented for a hand-typed session plugin. Its effect on an imported order is not.
- **Mechanism**: T10.outputs / LMC-ID-011
- **Game**: all
- **Description**: The importer never runs activation and reads no masters. `push_mods` assigns `--esm` to whatever is last in the list. If that plugin has a missing or inactive master (a stray patch, which LMC-ID-011 says to disable and continue past), or an earlier plugin lists it as a master, `activate_plugin_args` bails. The same defect anywhere else in the list is only a warning.
- **Impact**: The import reports success and writes the request, then `--boot` exits. `--plugin-report` and `--preflight` on that profile fail the same way, so preflight cannot report it either. The user must hand-edit `boot.toml`. The suggested "pass `--master X`" does not apply to a boot request.
- **Suggested Fix**: Activate the imported list during import: report the disabled set and write an order whose last entry is an activatable leaf. Or mark an imported session so a disabled tail plugin degrades to the last activatable one.
- **Test to run**: leg 8 of lmc-activation with a last-listed `Patch.esp` whose master is absent: import with `--write`, then `--boot boot.toml --plugin-report`; non-zero exit expected.

### MODS-D1-06: `--write` into an existing boot request keeps the other game's `[game]` and `[action]`
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Mod profile / load-order import
- **Location**: `byroredux/src/load_order_import.rs:86-99` (`write_request`)
- **Status**: NEW
- **Mechanism**: T10.outputs
- **Game**: all
- **Description**: If the file exists, only `request.mods` is replaced. Nothing compares `request.game` (profile or `data_dir`) with the game the import ran for. The module's own example writes `--game fnv ... --write ~/.byroredux/boot.toml`, the shared launcher path. The local file currently holds `profile = "skyrim_se"` with `action = new_game`.
- **Impact**: The result is FNV plugins under `--game skyrim_se`. The bare names do not resolve, the session plugin is unreadable and boot is refused. A kept `cell` or `continue` action from the other game also carries over. The command prints "launch with --boot".
- **Suggested Fix**: Refuse, or replace `[game]` and drop `[action]` with a note, when the existing request names another game or install.
- **Test to run**: extend `writing_keeps_the_rest_of_an_existing_request`: existing `for_profile("skyrim_se")`, import run as fnv; the written profile stays `skyrim_se`.

### MODS-D1-07: Imports from `plugins.txt` / `loadorder.txt` skip the masters-first placement the cited libloadorder applies on load
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Mod profile / load-order import
- **Location**: `crates/plugin/src/load_order_import.rs:613-662, 698-713`
- **Status**: NEW
- **Mechanism**: A3 / T10.outputs
- **Game**: Skyrim SE, Skyrim LE, FO4, Starfield; Oblivion/FO3/FNV when a `loadorder.txt` is used
- **Description**: Only the timestamp-without-list branch partitions masters first. In libloadorder at the cited commit, `load_unique_plugins` inserts each listed plugin through `generic_insert_position` (a master-flagged plugin goes before the first non-master unless a master pulls it earlier). Asterisk and textfile loads then call `hoist_masters`. `has_master_flag` exists but is not consulted on those branches. Activation adds nothing here: it hoists only declared masters (by design for hand profiles). A second difference: `total_insertion_order` keeps the last duplicate entry, while the importer keeps the first.
- **Impact**: For a list not already sorted (hand-edited, or written by a tool that does not sort), an `.esm` or master-flagged plugin listed after an `.esp` loads before it in the game but after it here, so override winners differ with no note. Lists written by libloadorder or MO2 are normally sorted, which limits reach.
- **Suggested Fix**: Apply the stable masters-first partition to the imported sequence for every method and note each move. Verify esplugin's extension rule for `.esm`/`.esl` on SSE/FO4 before relying on the flag alone (not checked here).
- **Test to run**: SSE rules, `plugins.txt` `*Mod.esp\n*Late.esm\n` (Late flagged, no relation); the import yields Mod before Late.

### MODS-D1-08: A duplicate profile entry counts as a plugin its root "lost", which can disable the root's loose files and misreports a loaded plugin
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Mod profile / mod roots
- **Location**: `byroredux/src/mod_roots.rs:158-193`; `byroredux/src/plugin_activation.rs:148-165`; `crates/plugin/src/activation.rs:186-189`; `byroredux/src/preflight.rs:281-282`
- **Status**: NEW
- **Mechanism**: LMC-ID-010 / -011
- **Game**: all
- **Description**: `kept` is `disabled_entry(position).is_none()` for any cause, `Duplicate` included. (a) `--mod-root A --mod-root B --master A/Foo.esp --master B/Foo.esp`: B's only entry is a duplicate, so B is "disabled" and all its loose files leave the session. LMC-ID-011 scopes root disabling to missing-master disablement, and LMC-ID-010 says a duplicate only drops the entry. (b) The same path listed twice in one root yields "keeps its assets beside its disabled Foo.esp", and preflight's name-keyed `kept` map (last wins) prints the loaded `Foo.esp` as "disabled by activation". (c) The collision line always says "the earlier one loads", even when the earlier entry is itself disabled (missing master or unreadable), in which case neither loads.
- **Impact**: (a) removes a mod's textures and scripts. It needs path-qualified entries; bare names resolve to one file and the importer dedups. (b) and (c) are false report lines.
- **Suggested Fix**: Leave `Duplicate` entries out of `profile_plugins` in `apply_activation`, and word the collision line from the first entry's actual state.
- **Test to run**: `apply_activation` fed from `activate` for case (a), asserting B stays enabled (fails today).

### MODS-D2-01: Extender call lines take their disposition from the SDK catalog, not from what the VM runs
- **Severity**: MEDIUM
- **Re-rated**: the dimension agent rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification**: **Reproduced** on a real mod: McmRecorder's one preflight report lists `RegisterForMenu`, `UnregisterForMenu` and `IsKeyPressed` as `Unsupported` (D5) in `calls[]` and as `served: true` in `catalog_calls[]`. It also marks `solveStr`, `writeToFile`, `readFromDirectory` and `allKeysPArray` `Unsupported`, while the VM's JContainers table (`fragment/vm/natives/jcontainers.rs`) lists them (read in code, not run). The ObScript half (MODS-D3-06) is from code only.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:155-182`; `crates/sdk/src/compatibility/source_alias.rs` (`classify_obscript_command`, `classify_static_call`, `classify_method_call`); `crates/scripting/src/extender_catalog.rs:6-9,516-519`
- **Mechanism**: S4.covered, S4.uncovered, S5
- **Game**: fnv, oblivion (ObScript); skyrim, fo4 (Papyrus)
- **Status**: NEW (CONFIRMED from code)
- **Description**: `add_report` maps `PapyrusUtil|JContainers` to S5 whatever the disposition, `Unsupported` to S4.uncovered, and everything else to S4.covered (D1, "A function with a Native or Mapped catalog entry runs"). `CompatibilityDisposition::Mapped` is defined as "the legacy call still needs an adapter or explicit source migration". The SDK catalog describes the WASM SDK adapters, not the Papyrus or ObScript VM. The result is wrong in three directions.
  1. ObScript: `GetNVSEVersion`, `GetNVSERevision`, `GetNVSEBeta` and `GetOBSEVersion`/`Revision` are `Mapped`, so they print as **S4.covered D1**. `extender_catalog.rs` states "the ObScript VM runs no NVSE or OBSE command yet". `rg` finds `GetNVSEVersion` only in the decoder (`obscript.rs`) and tests. In the same report, the extender-catalog section lists the same command as not served. The `Native` load-order commands (`IsModLoaded` and others) run only through `obscript_runtime`, which "rejects its handler as a unit" when the handler holds any other executable statement.
  2. `StorageUtil` and `JContainers` calls classed `Unsupported` still print as **S5 D4** ("served by engine-owned compatibility services") and are added to the D4 coverage count. This includes calls the VM names as not served, such as `JValue.evalLua*` (`docs/engine/jcontainers.md`).
  3. The reverse: `RegisterForMenu` is `Unsupported` ("await the isolated UI contribution service"), so it prints **S4.uncovered D5**. The VM serves it (`fragment/input_events.rs:93-117`). `JsonUtil` prints "(Unsupported)", while its own guidance text says the VM serves it.
- **Evidence**: `(ExtenderFamily::PapyrusUtil | ExtenderFamily::JContainers, _) => "S5", (_, CompatibilityDisposition::Unsupported) => "S4.uncovered", _ => "S4.covered",`
- **Impact**: An FNV or Oblivion author is told that extender calls work when they do not run. The coverage line and the §7.3 rule 2 D5 list are wrong. One report can state two answers for one call.
- **Related**: MODS-D2-02, -04
- **Suggested Fix**: Derive each call line from the same `served` predicate the extender catalog uses, per VM. Treat `Mapped` as not served unless the VM accepts the call, and give unsupported S5 calls their own non-D4 line.

#### Same defect, also reported as MODS-D3-06: Preflight counts NVSE/OBSE load-order commands as served, but the ObScript VM runs none of them and the only other lane rejects ordinary scripts

- **Dimension**: Handoffs (preflight -> running VM)
- **Location**: `crates/scripting/src/extender_catalog.rs:512-519` (`served = sdk_native || vm_serves`); `crates/sdk/src/compatibility/source_alias.rs:61-68`; `crates/scripting/src/obscript_runtime.rs:204-215,386-415,512-545`; sole attach `byroredux/src/cell_loader/references/attach.rs:446`
- **Status**: NEW
- **Mechanism**: S4.covered / S2
- **Game**: FNV (IsModLoaded, GetModIndex, GetNumLoadedMods, GetNthModName), Oblivion (same set from OBSE)
- **Confidence**: CONFIRMED from code (no corpus count of how many real scripts fit the narrow lane)
- **Description**: "served" for an ObScript command means the SDK classifies it Native. Execution exists only in the legacy lane `compile_legacy_obscript_program`, which accepts a script only if every statement in each supported block is `set x to <load-order call>` or `if <bare call>` / elseif / else / endif. Any other statement, or a comparison such as `if IsModLoaded "x.esp" == 1` (token count not 2), returns `None` for the whole program. The lane attaches only to placed references through `SCRI`, never to quest scripts. The M47.3 VM has no handler for these opcodes (`0x14ae..0x14b0`, `0x1586`, `0x1651`, `0x165e`, `0x171a` appear only in the decoder and this lane).
- **Evidence**: `docs/engine/extender-catalog.md` section 5 says "the ObScript VM runs no NVSE or OBSE command" and still counts them Served; the preflight line prints "N served" with no restriction.
- **Impact**: the usual mod-detection `if` before real work, or in a quest script, is declined at run time, while preflight tells the user the call is served and raises the probe level accordingly.
- **Related**: `/audit-scripting` Dim 7 owns the VM side; S3/LMC-SCR-008. The 3 SDK-only Papyrus rows per SKSE64/F4SE (served minus VM) were not traced through the provider lane.
- **Suggested Fix**: implement the load-order commands as ObScript VM host commands over the same `ContentCatalog`, or have `served` (and the report) require the VM for ObScript.

### MODS-D2-02: Extender calls no table names are dropped, and the report then says "every item is classified"
- **Severity**: MEDIUM
- **Re-rated**: the dimension agent rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `crates/scripting/src/compatibility.rs:462-484`; `crates/scripting/src/extender_catalog.rs:186-235`; `byroredux/src/preflight.rs:411-425,540-544`
- **Mechanism**: S4.uncovered, S3, S5
- **Game**: all
- **Status**: NEW (CONFIRMED from code; a `--preflight` run on a fixture would demonstrate it)
- **Description**: The module doc and LMC-DX-001 say a script call the catalog has no entry for is unclassified and fails §7.3 rule 2. No such path exists.
  - `analyze_pex_compatibility` `filter_map`s every call the SDK classifier does not know to nothing.
  - `pex_catalog_calls` increments `unresolved_receivers` only for `CallTarget::Receiver`. A static call to a script that is in no TSV, is not a vanilla script and is not the mod's own is ignored.
  - `ConsoleUtil`, `PO3_SKSEFunctions`, `PO3_Events_Form`, `NiOverride`, `ActorUtil`, `MiscUtil`, `PapyrusUtil` and `MfgConsoleFunc` have zero rows in `skse64.tsv` and `f4se.tsv`.
  - For ObScript, both scanners recognise only listed names. An unlisted NVSE or OBSE plugin command and every S3 construct (`let`, `eval`, arrays, UDFs) produce nothing, so no preflight path can ever report S3.
  - The only script items that reach `unclassified` are unreadable PEX files and `malformed_calls`.
  - Even `unresolved_receivers` does not affect the verdict.
- **Impact**: A mod built on powerofthree's extender or ConsoleUtil preflights clean, and `lmc-conformance.py` rule 2 can pass it.
- **Suggested Fix**: Add every static call whose provider is not vanilla, catalogued or defined by a script in the profile to `unclassified` (or to a counted "unknown call" line that blocks the clean verdict). Report S3 constructs and unknown ObScript commands, or state that they are not scanned.

### MODS-D2-03: Only SCPT records are scanned, so embedded result scripts are never examined
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:337-372`; `crates/plugin/src/esm/records/misc/quest.rs:86`, `misc/dialogue.rs:390`
- **Mechanism**: S4.uncovered, S3
- **Game**: oblivion, fo3, fnv
- **Status**: NEW (CONFIRMED)
- **Description**: The scan walks `index.scripts`, which only the `SCPT` arm fills. Quest stage `result_script` and INFO `result_script_begin`/`end` are separate `ScriptRecord`s that the engine runs (`obscript_results.rs`, `systems/npc_dialogue.rs:603`). LMC-SCR-005 says "every script in the profile". The report prints an ObScript count and "every item is classified" without saying these are excluded. The PRD's DX-001 note scopes the built slice to SCPT; the report does not. I did not check whether terminal, package and perk embedded scripts are decoded.
- **Impact**: Extender calls in dialogue and quest results, which are common in quest mods, are invisible.
- **Suggested Fix**: Walk the embedded script records of the plugin's index too.

### MODS-D2-06: Items that will not load are counted as D1 "works"
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:294-314,496-499`
- **Mechanism**: R1, A2, A4
- **Game**: all
- **Status**: NEW (CONFIRMED)
- **Description**:
  - A plugin that is "disabled by activation" or "not in the profile" is classified R1 first and adds to `coverage["D1"]`.
  - An unpaired archive is classified A2 D1 before the "does not open" note, then `continue`s.
  - `ArchiveInvalidationInvalidated!.bsa` classifies as **A2 D1** (replica run), although A4 and LMC-AST-004 say a redirection archive is skipped as D2 with a note. A4 has no `paths`.
  - On Skyrim, only `<stem>.bsa` pairs (`archive_pairing.rs`, `GameKind::Skyrim => rest.is_empty()`). A mod's `<stem> - Textures.bsa` does not open, yet it counts A2 D1. The catalog records that pairing as unverified.
- **Impact**: The `coverage:` line overstates what works. The conformance tally and JSON `mechanisms.count` carry the same numbers.
- **Suggested Fix**: Count non-loading items in a separate "not loaded" bucket and give A4 a pattern for the redirection archive.

### MODS-D2-07: Whether an archive opens is judged wrongly for listed archives and same-named archives
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:229-236,306-314`; `byroredux/src/plugin_activation.rs` (`listed_archives`, `pair_archives`)
- **Mechanism**: A2, A3, S1
- **Game**: all
- **Status**: NEW (CONFIRMED)
- **Description**:
  - `report.paired` excludes archives the args already name (`taken = listed.clone()`). A mod archive given by `--bsa` or a boot request therefore opens at runtime, but preflight prints "no enabled plugin pairs with it, so it does not open". Its `.pex` files are never scanned and its assets are missing from the conflict list.
  - Separately, `paired_position` is keyed by lowercased file name only. A same-named archive in a second root is treated as open, scanned and ranked with the other archive's order, even though only one of them was paired.
- **Impact**: There are false "does not open" notes with missed extender calls, and false conflict winners.
- **Suggested Fix**: Key the open set by canonical path and include listed archives in it.

### MODS-D2-09: Catalog patterns miss or misattribute common mod layouts
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `assets/legacy_mod_compat/mechanisms.toml` (S1, U5, A10.assets `paths`); `crates/plugin/src/mod_catalog.rs:199-220`
- **Mechanism**: S1, U5, A10.assets, A5, A6
- **Game**: fo4, starfield, oblivion, skyrim
- **Status**: NEW (CONFIRMED by a Python replica of the matcher)
- **Description**:
  - S1 `scripts/*.pex` is one segment, so namespaced FO4 and Starfield scripts (`scripts/workshopframework/main.pex`) are UNCLASSIFIED. The same applies to `scripts/source/user/a.psc`. `is_papyrus` still scans them.
  - U5 lists only `textures/fonts/*.fnt`. Oblivion fonts live under `fonts/` (`menuxml/src/profile.rs`, `MenuProfile::oblivion`), so a font mod is unclassified, as are `.tex` atlases.
  - The "most literal characters" rule makes A10 lose its two main file kinds. `meshes/lod/**` (9 characters) loses to `meshes/**/*.nif` (10), giving A6. `textures/lod/**` (11) loses to `textures/**/*.dds` (12), giving A5.
  - There is also no pattern for FO4 materials, `.tri` (the N9 and LMC-ANIM-004 text covers it as D5), Starfield geometries or `.mat`, or `.bto`/`.btr` outside `meshes/terrain/`. These fail honestly as unclassified.
- **Impact**: There are false §7.3 rule 2 failures, and DynDOLOD output is attributed to the wrong mechanism.
- **Suggested Fix**: Use `scripts/**/*.pex`, add Oblivion's `fonts/` patterns, give A10 extension-qualified patterns that outrank A5 and A6, and add cases to `mod_catalog_tests.rs`.

### MODS-D2-10: The report never says why a mechanism is D2, D3, D4 or D5
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `crates/plugin/src/mod_catalog.rs:33-47` (`reason` is not deserialized); `byroredux/src/preflight.rs:496-499,623-633,681-684`
- **Mechanism**: every non-D1 row (LMC-CLS-004, PRD §3 "Reported as")
- **Game**: all
- **Status**: NEW (CONFIRMED; related unchecked boxes in #6671 and #6673 cover activation behaviour, notes and N2 replacements)
- **Description**: Text and JSON give only the id, disposition code, mechanism name, count and examples. They give no reason, replacement, service name, porting guide or tracking id. PRD §3 specifies "redundant: replaced by …", "not applicable: <reason>", "requires port: <guide>" and "unsupported: <reason>, tracked <id>". "Ignored with a note" (A4, R11) has no note. Activation itself continues, because the preflight is read-only and runs after activation.
- **Suggested Fix**: Load `reason` (and a per-game reason or tracker) into `Mechanism` and print it for non-D1 rows.

### MODS-D2-11: A3 says archive-list INI semantics are imported and reproduced; nothing reads them
- **Severity**: MEDIUM
- **Re-rated**: the dimension agent rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:189`; `crates/plugin/src/load_order_import.rs`
- **Mechanism**: A3
- **Game**: all six
- **Status**: NEW (CONFIRMED; LMC-AST-003 is unchecked in #6671)
- **Description**: `rg -i 'sresourcearchivelist|sarchivelist'` finds the strings only in the catalog. The importer uses `.ccc` only as a plugin list. `ini_keys` makes a mod's plugin INI key `[Archive] sResourceArchiveList2` print **A3 D1** "Order semantics are imported into the profile and reproduced by profile order".
- **Impact**: An archive loaded only through that key never opens, and its content is missing, while the preflight reports that it works. The same report says the archive "does not open" and still counts it A2 D1.
- **Suggested Fix**: Make A3 D5 (target D1) until the import exists.

### MODS-D2-12: N6 says behaviour-generator output works on Skyrim, where actor behaviour graphs are not executed
- **Severity**: MEDIUM
- **Re-rated**: the dimension agent rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:514`; `byroredux/src/asset_provider/animation.rs:22-24`; `asset_provider/actor_graph.rs:1`
- **Mechanism**: N6
- **Game**: skyrim (fo4 unverified)
- **Status**: NEW (CONFIRMED for Skyrim; fo4 PLAUSIBLE. Related: #6674, whose LMC-ANIM-001 box is unchecked)
- **Description**: The entry's own reason says "The modded-graph runtime is unverified", yet it is D1. On Skyrim the engine "deliberately doesn't execute" the behaviour project, and `feature-matrix.md:392` lists general NPC locomotion from behaviour graphs as a gap. Actor graphs are built from FO4 RACE subgraph data. Nothing reads `animationdatasinglefile.txt` or `animationsetdatasinglefile.txt`. `meshes/**/*.hkx` also files every mod animation as N6 D1, while Skyrim installs only selected IDLE clips and a hardcoded walk. For FO4, confirming needs a modded-graph run (#6557 shows gaps even on vanilla graphs).
- **Impact**: FNIS, Nemesis and Pandora output preflights as working and has no effect on Skyrim.
- **Suggested Fix**: Make it D5 for skyrim with target D1, and keep fo4 at D5 until a corpus scenario passes. Split plain clip replacement from generator output.

### MODS-D2-13: N7, N8 and T8 claim engine services or routes that have no code
- **Severity**: MEDIUM
- **Re-rated**: the dimension agent rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:526,538,759`; `crates/mod-runtime/wit/host.wit`
- **Mechanism**: N7, N8, T8
- **Game**: skyrim (N7); oblivion (N8); all (T8)
- **Status**: NEW (CONFIRMED; the builds are #6674 and #6675, all boxes unchecked)
- **Description**:
  - N7: "Read natively by the engine (engine-native service), no DLL". Searching `_CustomConditions`, `OpenAnimationReplacer` and `DynamicAnimationReplacer` finds no consumer.
  - N8: "Replaced by a profile-level override table keyed by stable form identity". No such table exists.
  - T8: "Readable by a ported extension through scoped content read (SEC-018)". The WIT has no file or content-read interface (`content-catalog` serves plugins and records).
- **Impact**: An OAR or DAR animation mod is shown "N7 D4" under a name ending in "conventions" with nothing saying it is unsupported, and the catalog says it is served.
- **Suggested Fix**: Make N7 and N8 D5 (target D4). Reword T8 as a planned route.

### MODS-D2-14: S5 and U2 say "served" for libraries and games that have no service
- **Severity**: MEDIUM
- **Re-rated**: the dimension agent rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:394,573`; `docs/engine/mcm-host.md:285,582`; `byroredux/src/mcm_files.rs:118-173`
- **Mechanism**: S5, U2
- **Game**: skyrim, fo4, starfield (S5); oblivion, fo3, fnv, starfield (U2)
- **Status**: NEW (CONFIRMED)
- **Description**:
  - S5 names powerofthree's Papyrus Extender, ConsoleUtil and UIExtensions as "Served by engine-owned compatibility services", and `skse/plugins/po3_papyrusextender.dll` prints **S5 D4**. `rg -i 'po3|powerofthree|consoleutil|uiextensions'` over `crates/` and `byroredux/src` finds nothing. Their calls are also silent (MODS-D2-02).
  - U2 is D4 "Served by an engine-owned MCM host" on all six games, and its name includes "FNV MCM via UIO". `mcm-host.md` says "New Vegas' MCM (§5.3): designed, not built". No Oblivion, FO3 or Starfield front end exists; the built ones are SkyUI, MCM Helper and FO4 MCM. `mcm/config/**` on any game prints U2 D4.
- **Suggested Fix**: Split both rows per component and game, with D5 for what has no service.

### MODS-D2-15: N2, T1 and N1.facilities report mods as redundant when the replacements do not exist
- **Severity**: MEDIUM
- **Re-rated**: the dimension agent rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:465,635,442`; `docs/engine/builtin-fixes.md:3`
- **Mechanism**: N2, T1, N1.facilities
- **Game**: all six
- **Status**: NEW (CONFIRMED; the build is #6673, every box unchecked)
- **Description**:
  - N2: "Each fix is re-derived into the built-in fix catalog". The design says "PROPOSED … none of it is built yet". The engine-fix DLLs print **N2 D2**, with no replaced or pending entries (LMC-EXT-002).
  - T1: "A known patch is not loaded; the engine stands in for dependents". No skip or stand-in code exists, so an unofficial patch loads like any plugin. T1 has no patterns, so preflight calls YUP or USSEP R1 D1 and never mentions T1. The catalog and the generated PRD table still state the behaviour.
  - N1.facilities: D2 "nothing of the binary is needed". Measured facility coverage is skse64 99/804, f4se 22/227, xnvse 4/565, obse 5/644 (`coverage_counts_are_the_published_ones`), and the ObScript VM runs none generally.
- **Impact**: Users are told to drop fix plugins and extenders whose behaviour the engine does not supply.
- **Suggested Fix**: Make N2 D5 (target D2) until fixes exist, mark T1 as not yet the current disposition, and give N1.facilities a disposition that defers to S4.

### MODS-D2-16: T3 says there is no slot ceiling, but the load fails at the 253rd full plugin
- **Severity**: MEDIUM
- **Re-rated**: the dimension agent rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification**: **Reproduced** in the release engine: 252 full plugins load; 253 exit with `Load order exceeds the 252 regular-plugin slot limit`.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/cell_loader/load_order.rs:1251-1306`; `mechanisms.toml:668,679`
- **Mechanism**: T3.plugin, T3.necessity
- **Game**: all six
- **Status**: NEW as a claim defect (CONFIRMED; LMC-ID-004 is unchecked in #6670)
- **Description**: T3.plugin says "there is no slot ceiling in the design". T3.necessity is D2 "Plugin-count workarounds are not needed", citing LMC-ID-004. `allocate_global_slot` stops regular slots at `0xFB`, so 252 plugins load and the next returns "Load order exceeds the … regular-plugin slot limit". `allocate_global_slot_partitions_medium_light_and_regular` pins this, and the code comment notes it is below the originals' limit. Light plugins stop at 4,096 and medium at 256. `--preflight` runs the same fold through the plugin report, so such a profile gets an error.
- **Impact**: A large list that relies on merging needs it as much as before, or slightly more.
- **Suggested Fix**: Make T3.necessity D5 (target D2) and correct the T3.plugin reason until ID-004 is built.

### MODS-D2-19: U1, U3 and U5 are D1 for UI files the engine never opens, including Starfield Scaleform
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:561,585,610`; `ROADMAP.md:211,301`; `docs/engine/ui.md:1436-1479`
- **Mechanism**: U1, U3, U5
- **Game**: starfield (U1, U5); fo4 (U5); all (unopened menus)
- **Status**: NEW (CONFIRMED for Starfield and the MenuXml file set. The Skyrim and FO4 menu counts come from ROADMAP. Surfaces are tracked in #7042 and #6668)
- **Description**:
  - Starfield: ROADMAP says the `hudmenu.swf` "profile and catalog are not built", and `ui.md` says its host contract "needs a separate design and HUD gate". U1 still says a mod movie resolves and unmapped methods are attributed.
  - MenuXml: the production documents are HUD, reticle, meter, inventory, container, quantity, barter, loading, message, sleep/wait, level-up, dialog, pause and VATS, game-gated. A replacement for any other menu XML (map, stats, chargen and so on) is never read and gets no diagnostic.
  - Skyrim: ROADMAP gives 28 of 46 menus with a surface, 18 of them S4, and only 9 S1 movies fed. A replaced movie for an S4 menu is never loaded in play.
  - U5: FO4 text-field font classes are not mapped from `fontconfig.txt` and draw in Noto Sans (Phase 6), so a FO4 font replacement does not reach them.
  - All of these `.swf` and `.xml` files classify D1. LMC-CLS-003 and the D1 "gaps are attributed, never silence" clause are not met.
- **Suggested Fix**: Make Starfield U1 and U5 D5. Have preflight check each menu file against the menu registry and say which ones are not opened.

### MODS-D2-20: A9 accepts `.egt` texture morphs that nothing composites
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:287`; `crates/facegen/src/lib.rs:13-17`
- **Mechanism**: A9 (and A5 for facemods)
- **Game**: oblivion, fo3, fnv
- **Status**: NEW (`.egt` CONFIRMED; facemods PLAUSIBLE)
- **Description**: `meshes/**/*.egt` is A9 D1, "M41 FaceGen reads the data". The crate says "There is no EGT texture-morph compositor today". Runtime spawn requests only `tri` and `egm` sidecars (`npc_spawn/resumable/runtime.rs:1188-1200`). Related: a per-NPC `textures/characters/facemods/<plugin>/…dds` classifies A5 D1 (replica). `rg facemods` finds only a material test string, so I found no code that builds that path. To confirm, check that no NIF or record route reaches it in an FNV NPC-overhaul run. A9's `verify` note ("override of FaceGen data by loose path") is still open.
- **Suggested Fix**: Split `.egt` and per-NPC face textures into a D5 entry.

### MODS-D2-21: A7 claims sound and voice work on Starfield, which uses Wwise
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:237`; `ROADMAP.md:215`; `byroredux/src/systems/dialogue_voice.rs:369-371`; `byroredux/src/music/translate.rs:339`
- **Mechanism**: A7
- **Game**: starfield
- **Status**: NEW (CONFIRMED that no `.wem`/bank decoder exists. Whether any Starfield record path can reach a mod's loose WAV or Ogg is not traced)
- **Description**: Starfield voice is `.wem` and its music is Wwise ("out of scope", MUS-NG-005). Nothing decodes either, yet A7 is D1 with `games` including starfield. `sound/**/*.wem` is also unclassified.
- **Suggested Fix**: Add `per_game = { starfield = "D5" }` and a `.wem`/`.bnk` pattern.

### MODS-D2-22: T4.necessity says forced REFR-first covers precombine repair, but there is no override check
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:701`; `byroredux/src/cell_loader/precombined.rs:124-137,191-235`; `crates/plugin/src/esm/cell/index.rs:405-466`
- **Mechanism**: T4.necessity
- **Game**: fo4
- **Status**: NEW (CONFIRMED that no check exists. The visible effect needs a FO4 run)
- **Description**: LMC-REC-012 requires that when any plugin overrides a cell's references, the cell renders from placed references. The only gate on precombines is whether the winning CELL record has `precombined_mesh_hashes`, and XCRI-absorbed refs are suppressed whenever their bake draws. Nothing compares the plugins that override REFRs against the bake. A mod that moves, disables or deletes an absorbed ref while its CELL record keeps XCRI would still show the baked object. The reason "Forced REFR-first on override covers the case" is false. T4.data's fallback when a bake is absent is real. No phase issue box names REC-012.
- **Suggested Fix**: Implement the override test, or make T4.necessity D5 (target D2).

### MODS-D2-23: Some D1 rows have no consumer or were never attempted
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:736,827,300`
- **Mechanism**: T7.registered, T12, A10.assets
- **Game**: all (T7, T12); skyrim, fo4 (A10)
- **Status**: NEW (CONFIRMED; the honoured table is an unchecked LMC-SET-001 box in #6671)
- **Description**:
  - T7.registered is D1 "An honoured key maps to a registry entry". There is no honoured-INI table or INI-to-registry import; its own `verify` item is the table.
  - T12 is D1 although its reason says "not attempted".
  - A10 files `skse/plugins/dyndolod_data/**` as D1, but only the never-loaded DynDOLOD DLL and its scripts would use that data, and no engine code reads it.
- **Impact**: These inflate PRD §8 mechanism coverage (D1 over applicable).
- **Suggested Fix**: Make them D5 (target D1), and move `dyndolod_data` to the D2 DLL row.

### MODS-D3-02: Loose SpeedTree `trees\*.spt` and Oblivion `DistantLOD\*.lod` overrides never reach the mesh provider
- **Severity**: MEDIUM
- **Verification**: Checked in code: the 12-entry loose root list has neither folder, and the tree consumer asks `has_mesh_exact`. No engine run.
- **Dimension**: Handoffs (mod roots -> asset providers)
- **Location**: `byroredux/src/asset_provider/archive.rs:70-73,171-183`; consumers `byroredux/src/cell_loader/references/synth_child.rs:667` (`has_mesh_exact`), `byroredux/src/cell_loader/placement_lod.rs:215,476-478`
- **Status**: NEW
- **Mechanism**: A8 (D1, catalog `paths = ["trees/**/*.spt"]`), A1 (D1, "loose files outrank every archive")
- **Game**: Oblivion, FO3, FNV (.spt); Oblivion (DistantLOD)
- **Confidence**: CONFIRMED from code
- **Description**: both consumers ask the mesh pool for an exact top-level key (`trees\...`, `distantlod\...`). The pool's loose tier never indexes either folder.
- **Evidence**: `LOOSE_ASSET_ROOTS` has neither entry; `placement_lod_cell_path` returns `distantlod\<w>_<x>_<y>.lod`; `resolve_spt_model_path` probes `has_mesh_exact`. #3735 fixed the archive key shape and #6330 added `geometries` for this same class of omission; neither touched these two.
- **Impact**: a loose replacement tree is ignored and the vanilla `.spt` loads. A new tree shipped only loose does not spawn, and the warning ("resolves in no loaded mesh archive") names no mod. A loose DistantLOD replacement is ignored while preflight reports A8 as D1 "works".
- **Related**: MODS-D3-01; #6200, #6330, #3735.
- **Suggested Fix**: add `trees` and `distantlod` to `LOOSE_ASSET_ROOTS`, and add a guard that every top-level prefix a provider consumer builds is in the list.
- **To confirm**: `build_texture_provider(["--loose-root", tmp])` with `tmp/trees/x.spt`; `has_mesh_exact("trees\\x.spt")` is expected to be false.

#### Same defect, also reported as MODS-D2-18: A8 `.spt` replacements cannot take effect as claimed

- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/asset_provider/archive.rs:70-73,170-182`; `crates/spt/src/import/mod.rs:14-52`
- **Mechanism**: A8
- **Game**: oblivion, fo3, fnv
- **Status**: NEW (CONFIRMED; the geometry build is #7445-#7451)
- **Description**:
  - (a) `LOOSE_ASSET_ROOTS` has no `trees`. A loose `trees/x.spt`, which is the only layout A8's pattern `trees/**/*.spt` matches, is never indexed, so the vanilla archive copy is used. Preflight prints A8 D1 and can name the loose file as winning an asset conflict.
  - (b) Even when read from an archive, what is drawn is a billboard. Its texture comes from `textures\trees\billboards\<stem>.dds`, then TREE `ICON`, and only then a leaf tag in the `.spt`. "The engine route to [the generated tree] is not built". A replacement's definition therefore has at most a fallback texture effect, with no diagnostic.
- **Suggested Fix**: Add `trees` to the loose roots (with a test), and make A8 D5 (target D1) until geometry is routed.

### MODS-D3-03: Localised string tables are read only from the owning plugin's own directory, so mod-root and cross-mod string overrides are dropped
- **Severity**: MEDIUM
- **Verification**: Checked in code: the loader looks only in the owning plugin's `Strings/` directory. No engine run.
- **Dimension**: Handoffs (mod roots -> record strings)
- **Location**: `crates/plugin/src/esm/strings_table.rs:395-470`; `byroredux/src/cell_loader/load_order.rs:690-757`
- **Status**: NEW (#7336 covered UI only; #4176/#6797/#7112 covered casing in the same directory)
- **Mechanism**: R7 (D1, `paths = ["strings/*.strings", ...]`), A1
- **Game**: Skyrim, FO4, Starfield
- **Confidence**: CONFIRMED from code
- **Description**: `load_with_archive` probes only `<plugin_dir>/Strings`, and `ArchiveStringSource::discover` runs `read_dir` on that same directory. Neither sees `loose_dirs(args)` or the profile's paired archives (`strings` is not a loose asset root either; PRD LMC-AST-005 lists it as still to move to the shared provider).
- **Evidence**: with `--master <Data>/Skyrim.esm --mod-root <Translation>`, a root shipping `Strings/Skyrim_english.STRINGS` or `Strings/OtherMod_english.STRINGS` is never opened. The same holds for a loose `Data/Strings` file overriding a plugin that lives in another mod root, and for a strings table in another mod's archive. A table beside its own plugin works.
- **Impact**: translation and text-fix mods with no replacement plugin beside them have no effect and no diagnostic. Catalog R7 reports D1 ("String tables are read per plugin") and preflight counts the files as working.
- **Related**: LMC-AST-005, LMC-AST-010, LMC-CLS-003.
- **Suggested Fix**: resolve `strings\<name>` through the same ordered chain (loose roots, then paired and listed archives in precedence order), keeping today's per-directory discovery as the lowest tier. Until built, R7 should state the same-directory limit.

#### Same defect, also reported as MODS-D2-17: Localised string tables in a mod root other than the plugin's directory are never read

- **Dimension**: Preflight & Catalog Honesty
- **Location**: `crates/plugin/src/esm/strings_table.rs:386-460`; `byroredux/src/cell_loader/load_order.rs:675-757`; `asset_provider/archive.rs:70-73`
- **Mechanism**: R7 (also A1)
- **Game**: skyrim, fo4, starfield
- **Status**: NEW (CONFIRMED)
- **Description**: Loose tables are probed only at `<plugin_dir>/Strings/`. `ArchiveStringSource::discover` lists only the plugin's own directory, by stem or shared suffix. Neither consults the mod roots or the layered providers, and `strings` is not in `LOOSE_ASSET_ROOTS`. So a translation or text-fix root that ships `Strings/skyrim_english.strings`, or translations for another root's plugin, has no effect. Preflight prints **R7 D1** for it. With two such roots it also names a winner (`strings/*` enters `sources`).
- **Impact**: Translation mods are silently ignored, against LMC-AST-010.
- **Suggested Fix**: Resolve string tables through the layered mod-root and archive order.

### MODS-D3-04: When the session plugin (`--esm`) lives in a mod root, the default INI and every movie are looked up inside that root
- **Severity**: MEDIUM
- **Verification**: Partly checked in code: the INI and movie lookups both start from the `--esm` file's own directory. The activation rewrite that puts that file in a mod root is the agent's reading. No engine run.
- **Dimension**: Handoffs (activated profile -> game-directory consumers)
- **Location**: `byroredux/src/video.rs:394-408` (`movie_path`); `byroredux/src/game_ini.rs:24-30` (`read_default_ini`); `byroredux/src/cli_args.rs:99-108`; the rewrite `byroredux/src/plugin_activation.rs:314-321`
- **Status**: NEW (the same defect was fixed for Scaleform in LMC rev 60 and is handled in `hud.rs:464`, not here)
- **Mechanism**: T10.vfs / LMC-ID-012 (normal profile shape); A1 for `Video\`
- **Game**: all with a profile whose last plugin is a mod's
- **Confidence**: CONFIRMED from code
- **Description**: activation resolves a bare `--esm Mod.esp` to `<modroot>/Mod.esp` (`with_esm`). `esm_discovery_root` returns that parent. `movie_path` then uses `<modroot>/Video`, and `read_default_ini` searches the parent of the mod root. The last plugin of an imported load order is a mod's, so this is the ordinary mod session.
- **Evidence**: `read_default_ini` callers: `video.rs:184` (start sequence, new-game movie), `scene/scene_runtime.rs:359` (`sCharGenQuest`), `music/translate.rs` via `music/mod.rs:240` (transition time), `music/mod.rs:469-480` (`default_music_volume`, `bMusicEnabled`), `save_io/live_load.rs:1514` (`SSaveGameSafeCellID`). `interface_archive` (`scaleform_hud.rs:458-460`) and `menu_archive_args` (`hud.rs:464`) fall back to the base master's directory; these two do not.
- **Second half**: `movie_path` takes one directory, never `loose_dirs(args)`, so a `Video\` file in any other mod root never plays, and with the plugin in a root the game's own movies are lost too. (The catalog has no video mechanism, so preflight reports `.bik` unclassified.)
- **Impact**: vanilla `PlayBink` / intro movies fail to resolve; Fallout 3's intro (set only in the INI) is not queued; INI values fall back to compiled defaults (music level 1.0).
- **Related**: #7336, LMC rev 60.
- **Suggested Fix**: derive the game Data directory from the unmanaged root (activation already computes it) for both, and resolve `Video\` through the loose roots, highest first.
- **To confirm at runtime**: `--master <Data>/Skyrim.esm --esm Campfire.esm --mod-root /mnt/data/tmp/mods/Campfire`, then `music.status` and a vanilla movie request.

### MODS-D3-05: Preflight answers version probes per mod root, the running VM answers per script source, so one mod gets different answers
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Handoffs (preflight -> VM)
- **Location**: `byroredux/src/preflight.rs:258-300,380-427,556-584` vs `byroredux/src/asset_provider/script.rs:138-190,1247-1282`; `crates/scripting/src/extender_catalog.rs:372-420`
- **Status**: NEW
- **Mechanism**: S4.covered / LMC-SCR-010, LMC-ID-012
- **Game**: Skyrim, Fallout 4
- **Confidence**: CONFIRMED from code
- **Description**: preflight merges a root's loose `.pex` and every paired archive into one `RootScan` and computes one answer. At run time a "source" is one `ScriptArchive`: the root's loose tier is one source and each of its archives another. `probe_answer_for` computes the call set from that one source. LMC-SCR-010 says each **mod** gets the answer; extender-catalog.md section 7 documents the per-source split.
- **Evidence**: a mod with `Mod.bsa` plus a loose patch script. An unserved first-release call only in the BSA: preflight prints "absent" for the root, while a probe from the loose script is answered from the loose call set alone and reports SKSE present (the reverse also happens). Preflight also keeps scripts that a higher root overrides, which `source_scripts` excludes (`source_of(path) == Some(index)`), and scans disabled roots (D3-07). The two halves of the mod also get two principals (`legacy_script_principal` of the root directory and of the archive file name).
- **Impact**: a mod that should disable itself half-runs, or the reverse, and preflight predicts the wrong answer.
- **Related**: PLAUSIBLE side effect: the provider lane's principal-private data would be split between the two halves; confirm which StorageUtil path a mixed loose/BSA mod takes.
- **Suggested Fix**: group script sources by owning root (LMC-ID-012) for both the probe call set and the principal, and have preflight apply the same override filter.

#### Same defect, also reported as MODS-D2-04: The printed version-probe answer is not the answer the runtime gives

- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:550-583,657-669`; `byroredux/src/asset_provider/script.rs:145-204`
- **Mechanism**: S4.covered, S4.uncovered
- **Game**: fnv, oblivion; skyrim, fo4
- **Status**: NEW (CONFIRMED)
- **Description**:
  - (a) `probe_line` runs for every family with calls, so FNV and Oblivion roots print `xnvse|obse|jip_ln … probes answer <level>`. `install_extender_probes` returns early for everything but Skyrim and FO4 ("other games' probes are ObScript commands, not served yet"). A root that calls only `IsModLoaded` (served) is told the newest xNVSE level.
  - (b) At runtime the answer is per script source (each loose root or archive separately) and only over scripts that resolve from that source (`source_scripts` filters `source_of == index`). Preflight merges a root's loose and archived scripts and includes copies shadowed by its own loose files, by a later root, or in a disabled root. `ExtenderProbes` says it computes "as the preflight computes them", which is not true. LMC-ID-012 requires "the scripts that actually run".
- **Impact**: A shadowed or never-loaded script can cap the preflight level, or a split loose/BSA mod can get two runtime levels where preflight shows one.
- **Suggested Fix**: Print "probes not served on this game" for ObScript families. Compute Papyrus answers through the same source and override resolution as the runtime.

### MODS-D3-07: Preflight names a disabled root's files as the winner of asset conflicts
- **Severity**: MEDIUM
- **Verification**: **Reproduced** in the release engine: one report disables root `rootb`, says its loose files leave the session, then prints `textures/probe/same.dds: rootb (loose) over roota (loose)`.
- **Dimension**: Handoffs (disabled roots, LMC-ID-011)
- **Location**: `byroredux/src/preflight.rs:239-261,340-347,461-481`
- **Status**: NEW
- **Mechanism**: A1 / T10.vfs
- **Game**: all
- **Confidence**: CONFIRMED from code
- **Description**: `run` calls `scan_root` for every managed root, disabled ones included; it pushes their loose files into `sources`, and `conflict_lines` picks the winner by `(loose, root position)` without looking at `ModRoot::disabled`. The runtime leaves a disabled root out of `--loose-root`. `plugins::root_lines`, printed earlier in the same output, correctly skips it.
- **Evidence**: root A (enabled) and a later root B (missing master, disabled) both ship `textures/x.dds`. The conflict line reads "B (loose) over A (loose)"; the engine serves A's. The same section also awards winners to loose paths no runtime consumer indexes (`skse/`, `trees/`, `strings/`; see D3-01..03).
- **Impact**: the report's shadow attribution (LMC-DX-005) names a file that is not in the session.
- **Related**: `/audit-mods` Dim 2 (preflight honesty) may report the same; merge.
- **Suggested Fix**: do not push a disabled root's files into `sources` (keep classifying them, labelled disabled).
- **To confirm**: a `preflight_tests` fixture with the two roots above.

#### Same defect, also reported as MODS-D2-05: A disabled root's files and scripts are counted, and its loose files are named as conflict winners

- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:240-258,321-334,457-477`
- **Mechanism**: A1 (and every mechanism counted from the root)
- **Game**: all
- **Status**: NEW (CONFIRMED)
- **Description**: `run` calls `scan_root` for disabled roots with no gate. Their loose assets are pushed into `sources`, and `conflict_lines` picks the highest root position among loose sources without checking `roots[i].disabled`. A disabled later root therefore reads "X (loose) over Y", although `loose_root_paths` removed X from the session (LMC-ID-011). Its files also add to D1 coverage, and its calls and probe answers are listed. The only sign is ", disabled" on the root header line.
- **Impact**: The report names the wrong winner for exactly the profiles it exists to diagnose.
- **Suggested Fix**: Keep a disabled root's items out of `sources` and coverage, and list them as not loaded. Extend `an_asset_conflict_names_the_source_that_wins` with a disabled root.

### MODS-D3-08: Activation reach is a hard-coded 192 BU; a mod's `iActivatePickLength` is ignored
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Handoffs (GMST overrides, LMC-SET-002)
- **Location**: `byroredux/src/interaction.rs:25-29,186,349,544`
- **Status**: NEW (#5124 closed is about the ray origin)
- **Mechanism**: R10
- **Game**: Oblivion, FO3, FNV (setting name documented). Skyrim/FO4 name not verified here.
- **Confidence**: CONFIRMED the constant is never overridden; PLAUSIBLE as to which setting each game's original reads for activation
- **Description**: GECK wiki *IActivatePickLength*: "The distance the player can activate, pick up and grab objects from", default 150. The engine uses `INTERACTION_REACH_BU = 192.0` for every game, justified only as "the familiar Creation-era default". The same setting is already read from the merged index for the Oblivion Touch ray (`crates/core/src/character/spell_cast.rs:178`).
- **Evidence**: no reader of the setting in `interaction.rs`. LMC-SET-002's measurement "finds only hard-codes whose code names the setting", and this one does not.
- **Impact**: activation-distance tweak mods do nothing, silently; unmodded FNV/FO3/Oblivion reach is also 192 against a documented 150.
- **Related**: #6567 class; `/audit-gameplay`.
- **Suggested Fix**: read the setting from the merged index with the documented per-game default.

### MODS-D3-09: Runtime script diagnostics name no mod, and load-time VM declines are logged only at trace level
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Handoffs (attribution, LMC-DX-005 / LMC-SCR-003)
- **Location**: `crates/scripting/src/fragment/vm/interp.rs:136-143`; `byroredux/src/asset_provider/script.rs:273-298,421,535`; `byroredux/src/commands/world_info.rs:255-327`
- **Status**: NEW (check against Phase 3 #6672 before filing: the requirement is listed there, but the catalog already states it as present)
- **Mechanism**: S4.uncovered (D5: "each call produces an attributed diagnostic (LMC-SCR-003)")
- **Game**: Skyrim, FO4, Starfield
- **Confidence**: CONFIRMED from code
- **Description**: the run-time warning is `Papyrus VM: {script}.{function} on {formid} stopped: {why}`: no mod/package, no line, no shadowed root. A script the VM declines at attach (reference, alias or quest script) is logged with `log::trace!` only, so at default levels a mod's whole script does nothing silently. `sdk.compat` aggregates by provider.function with counts, no mod. `ScriptProvider::resolve_pex` already holds the principal and no diagnostic uses it.
- **Evidence**: no `warn!/info!` in `crates/scripting/src` or `asset_provider/script.rs` prints a principal, apart from the mod-event "has no principal" case.
- **Impact**: a user cannot tell which mod failed; the catalog's D5 promise (LMC-CLS-003/-004) is not met at run time. Preflight does attribute per root.
- **Suggested Fix**: carry the winning source's label into the checked-script records and print it in decline/stop diagnostics (once per script, at warn or in a queryable registry).

### MODS-D4-01: Conformance rule 2 passes a mod whose own report lists unsupported and unserved script calls
- **Severity**: MEDIUM
- **Verification**: **Reproduced** by running the runner's `judge_preflight` on a real preflight report.
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-conformance.py:253-275` (`judge_preflight`)
- **Status**: NEW as a claim defect. The requirement is an unchecked box in #6671, but the PRD's LMC-DX-001 note says the conformance runner now measures rule 2
- **Mechanism**: S4, S5 (LMC-DX-003, §7.3 rule 2)
- **Game**: Skyrim shown; the rule is the same for FNV
- **Description**: §7.3 rule 2 requires that preflight report no unsupported script call, host method or record construct that the catalog does not already list as D5. `judge_preflight` fails only when the root's `unclassified` list is non-empty. It names D5 calls in the pass detail and never looks at a call's `compatibility` or at `catalog_calls[].served`.
- **Evidence**: McmRecorder's real preflight JSON has 13 `calls[]` entries that are `Unsupported` under S5 with disposition D4, and two `catalog_calls` with `served: false` (`Form.SetName`, `Quest.GetQuest`) that do not appear in `calls[]` at all. Calling the runner's own `judge_preflight` on that JSON returns `(True, 'D1 42, D4 263, D5 11; catalogued D5: IsKeyPressed, RegisterForMenu, UnregisterForMenu')`. The runner's self-test covers only a D5 call and an unclassified file.
- **Impact**: a corpus mod can pass rule 2, and so count towards a mechanism going D1, while calls it makes are unsupported.
- **Trigger Conditions**: any mod whose own files are all classified and whose scripts make a call outside what is served.
- **Related**: MODS-D2-01, MODS-D2-02 (the call verdicts rule 2 would have to read are themselves wrong today, so fix those first).
- **Suggested Fix**: fail rule 2 on any unserved or unsupported call whose disposition is not D5, reading the extender catalog's `served` field, with a self-test case for each.

### MODS-D4-02: Rule 4 passes without putting any mod state in the save, comparing anything after a load, or requiring a removal report
- **Severity**: MEDIUM
- **Verification**: Checked in code: a missing removal report still returns a pass, and no scenario step runs before the save.
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-conformance.py:442-501` (`run_save_rule`), `:742-753` (launch choice)
- **Status**: NEW (Related: #6676)
- **Description**: PRD §7.3 rule 4 is "save, reload, and the removal case (LMC-SAV-002) pass **for the mod's state**". (a) The three legs are fresh engines that run only `dialogue.end`, `load`, `save`. The scenario's steps are never replayed and the scenario session's save dir is not used (`saves/` is removed at the start of rule 4), so slot 1 holds only what boot created. (b) A load "passes" on the log line `save load: load complete` alone; no state is read before or after. The docstring says each load must "restore the player", but `byroredux/src/save_io/live_load.rs:1136-1151` (line numbers at the audit commit; another session is editing the file) logs `load complete` whether or not `apply_player_pose` returned true. (c) The removal report is optional: with no matching line the rule still passes and prints "the save held nothing of the mod's own plugins", a statement nothing measured. None of LMC-SAV-002's consequences (despawned references, removed and listed inventory items, preserved script state) is checked.
- **Evidence**: synthetic `EngineSession` that only answers `saved slot N` / `queued load` and logs `load complete`, never a removal line: `run_save_rule` returns `(True, "saved, reloaded and loaded without the mod; the save held nothing of the mod's own plugins")`. Also (by reading, not run): all three legs use the same `launch`, including the leg without the mod. For a scenario that launches in a mod-added cell (R5, "a named new interior loads"), leg 3 boots into a cell that no longer exists, so LMC-SAV-002's "a save made in a removed plugin's cell loads" is not what gets measured.
- **Impact**: a regression that drops a mod's saved state, or stops reporting what removal took, still scores rule 4 `pass`. The PRD §7.2 statement that Interesting NPCs "passed ... the save, reload and mod-removal check" (and the live sky-campfire rule 4 pass) rests on this check.
- **Suggested Fix**: replay the scenario (or a `[mod.save]` step list) before slot 1, assert named state after each load, require the removal report when the save holds mod forms (report `incomplete` when it holds none), and give the removal leg its own launch place.
- **Mechanism**: all (save rule); S1/U2 on the corpus mods run. **Game**: FNV, Skyrim SE
- **Confidence**: high (a-c); medium (removed-cell launch)

### MODS-D4-03: Rule 1 never compares dispositions, yet a pass is credited to every mechanism the corpus row declares
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-conformance.py:23-30` (docstring), `:86` (`CATALOG`), `:236-258` (`judge_activation`), `:512-541` (`summarise`)
- **Status**: NEW
- **Description**: §7.3 rule 1 is "activates **with every mechanism reported at the disposition the catalog predicts**". The runner checks only that plugins load. `CATALOG` is defined and never read. `preflight.json` already carries each observed mechanism with its disposition, but it is never compared with the catalog or with the corpus row's `mechanisms`. `summarise` then adds the mod's verdict to every declared mechanism id, including ones no file of the mod exercised. The rule is still recorded as `pass`, not `n/a`, so it counts towards a mod pass, contrary to the docstring's own "only passes count ... never runs ahead of what was checked". The docstring still says the disposition check waits for a preflight that now exists (the PRD's LMC-DX-003 text also still defines rule 1 as activation).
- **Evidence**: `grep -n CATALOG scripts/lmc-conformance.py` gives one line (the definition). `judge_activation` takes only report text, exit status, plugin names and root label.
- **Impact**: a mod can reach `pass`, and turn a mechanism row green, with a wrong disposition or with the mechanism absent from its files.
- **Suggested Fix**: compare each `mechanisms[].disposition` with the catalog's per-game value and require every declared mechanism to be observed (or listed as not file-observable); until then record rule 1 as partial so no mod verdict is `pass`.
- **Mechanism**: all. **Game**: FNV, Skyrim SE
- **Confidence**: high

### MODS-D4-04: An empty or wrongly laid out mod directory passes rule 1 (and rule 2 when empty); a missing required corpus mod does not block
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-conformance.py:157-162`, `:213-214`, `:250-257`, `:263-286`
- **Status**: NEW
- **Description**: `root_plugins` looks at the top level only and the corpus `kind` is never consulted. A `kind = "plugin"` mod with no top-level plugin is silently treated as asset-only: it activates on the base master and rule 1 passes with "root opened", even with `0 plugins, 0 archives, 0 loose files`. An empty root also passes rule 2 ("nothing classified"). Separately, a `requires` entry naming an uninstalled corpus mod only appends a note (`:214`); the mod is not `blocked`, is run without its declared dependency, and is scored. `judge_preflight` also defaults every missing JSON key (`.get("unclassified", [])`, `mechanisms`, `calls`), so a renamed key in `report_json` (`byroredux/src/preflight.rs:616-690`, no test pins the shape) turns rule 2 into an unconditional pass.
- **Evidence** (synthetic): `Data/3DNPC.esp` one level too deep gives `own == []`; `judge_activation(<0-file root report>, 0, [], id)` = `(True, 'root opened: 0 plugins (0 in the profile), 0 archives, 0 loose files')`; `judge_preflight` on an empty root and on `{"roots":[{"root":"x"}]}` both = `(True, 'nothing classified')`; `build_profile` with `requires=['sky-campfire']` absent gives `missing == []` plus a note.
- **Impact**: the printed `activated N/M` count and per-mechanism `activated` count include mods whose content never loaded. A full `pass` still needs rules 3 and 4; a scenario that depends on the mod would fail, so the false result is mainly in rules 1-2 and the activation rate. (Whether a nested layout passes rule 2 on the real engine was not run.)
- **Suggested Fix**: fail or block when a `plugin`/`total-conversion` row has no top-level plugin or the root ships zero files; block on a missing `<game>-` requirement; index the preflight keys strictly and pin the JSON shape in a Rust test.
- **Mechanism**: all. **Game**: FNV, Skyrim SE
- **Confidence**: high (empty root, requires, key defaults)

### MODS-D4-05: Rate arithmetic can show 100% from one mod: denominator is mods run, and dotted mechanism ids form separate one-mod rows
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-conformance.py:512-541`, `:556-562`; `scripts/check-lmc-catalog.py:130-134` (C12)
- **Status**: NEW
- **Description**: (a) PRD §8 defines corpus pass rate as passing mods ÷ **corpus mods**. The runner prints `activated a/scored, passed p/scored` with `scored = run - blocked`, so uninstalled mods leave the denominator and `--mod` selects it. (b) C12 says a bare `N1` on a corpus row matches the components `N1.facilities`/`N1.binary`, but `summarise` keys rows on the literal string. A row only the verified mod spells with the suffix goes `pass` although other corpus mods exercise it through the bare id, breaking §7.3 "D1 for a game only when **every** corpus mod exercising it passes".
- **Evidence**: `summarise` over the real Skyrim corpus with only sky-interesting-npcs marked passing: line `skyrim: ran 1 of 36 listed, 0 blocked; activated 1/1, passed 1/1`; green rows `A7.xwma.music, A9, S4.covered, N1.facilities, U6`, while `S4` (4 mods, 0 measured) and `N1` (2 mods, 0 measured) are `open`. `S4.covered` and `N1.facilities` are therefore false greens.
- **Impact**: the number §8 would publish in ROADMAP can read 100% with 35 of 36 listed mods unmeasured. Nothing is published there today.
- **Suggested Fix**: print passed/listed (blocked shown apart) as the rate and label any `--mod` run partial; expand bare ids to their catalog components before aggregating.
- **Mechanism**: N1.facilities, S4.covered (and every split row). **Game**: Skyrim SE (arithmetic: all)
- **Confidence**: high

### MODS-D4-06: The fold oracle decides which record types to check from the engine's own dump, so a dropped record type passes
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-fold-oracle.py:261`, `:272-278`, `:289-293`, `:326-327`, `:348`
- **Status**: NEW
- **Description**: `walked = set(engine_types.values())`. Any record type absent from `record_types.txt` is classed "the parser does not walk (not checked)", for both the missing-form check and the provenance-winner check. If the fold stops keeping a whole type (the failure the gate exists to catch), the type moves to the unchecked list and the run ends `fold conformance: ok`. No expected-type list or floor exists. Only the references, navmeshes and surviving-tombstone checks are independent of this set.
- **Evidence**: two synthetic plugins (WEAP override and WEAP delete) with a stand-in binary that keeps no WEAP and names the loser as winner: output `provenance winners checked: 0; not checked in groups the parser skips: WEAP 1` ... `fold conformance: ok`, exit 0.
- **Impact**: a regression that loses a record category from the merged index (every mod override of it) goes through `lmc-fold-conformance.sh` as PASS; only an informational line changes.
- **Suggested Fix**: pin the unchecked types per game (fail when a type outside the pin is unchecked) and fail when forms or winners checked is zero while the oracle asked questions.
- **Mechanism**: R1/R2 fold. **Game**: FO3, FNV, Skyrim SE, FO4
- **Confidence**: high

### MODS-D4-07: Two gates kill the process on the debug port right after "refusing to attach" to it
- **Severity**: MEDIUM
- **Verification**: Checked in code: `trap stop_engine EXIT` is set before the port check, and `stop_engine` kills whatever process listens on the port. Not run here, for that reason.
- **Dimension**: Conformance Corpus & Gates (finding routing per SKILL: the save gate belongs to /audit-save)
- **Location**: `docs/smoke-tests/lmc-profile-change-save.sh:39-59`; same shape in `docs/smoke-tests/p5-fnv-quest-persistence.sh:41-67`
- **Status**: NEW
- **Description**: `trap stop_engine EXIT` is installed **before** the occupied-port check. `stop_engine` runs its port-holder loop even when this gate started nothing (`engine_pid` empty): it looks up any listener on `$PORT` with `ss -ltnp` and sends TERM, then KILL after 30 s. So the `fail "port ... already occupied; refusing to attach to another session"` path kills that session. `PORT` is `${BYRO_DEBUG_PORT:-19887}` in the LMC gate, so a user who exported `BYRO_DEBUG_PORT` for their own held engine, or a second concurrent run of the gate, loses the running process. `dt1-dialogue-layers.sh` is safe only because its holder kill sits inside the `engine_pid` guard.
- **Evidence**: the LMC gate's lines (function, trap, check) copied verbatim into a probe and pointed at a dummy listener the probe started: `FAIL -- port 37783 already occupied; refusing to attach to another session`, then the listener was dead with status 143 (SIGTERM). p5-fnv: by reading (`kill "$orphan"` is outside its `if`, trap at line 56, check at line 65).
- **Impact**: a user's running engine (unsaved state) is killed by a gate that says it will not touch it.
- **Suggested Fix**: do the port check before installing the trap, and kill a port holder only when this run launched an engine (ideally only a descendant of `engine_pid`'s process group).
- **Mechanism**: gate harness. **Game**: FNV
- **Confidence**: high

### MODS-D4-11: The published catalog lists 165 (game, mechanism) pairs as D1; §7.3 allows D1 only with passing corpus mods, and 133 pairs have no corpus mod
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Conformance Corpus & Gates (published claim)
- **Location**: `assets/legacy_mod_compat/mechanisms.toml` and the generated block in `docs/prd/legacy-mod-compatibility.md` §3.1; rule at §7.3 (line 1517); definition at §3
- **Status**: NEW (Related: #6669)
- **Description**: §3 defines D1 as "a supported engine input. The mod behaves as authored", §3.1 says the column is the **current** disposition, and §7.3 says "a mechanism is D1 for a game only when every corpus mod exercising it passes". Computed from the two TOML files: 165 D1 pairs; 133 have no corpus mod at all (Oblivion 25/25, FO3 25/25, FO4 31/31, Starfield 27/27 because the corpus lists only FNV and Skyrim; FNV 13/25; Skyrim 12/32). Only one corpus mod is `verified` and one scenario exists; no FNV mod is verified, so no FNV D1 can meet the rule. T12 (total conversions) is D1 with the reason "Content loads as content; **not attempted**". The preflight reads this catalog and prints these values for a user's mod. A caveat covers only rows with an open Phase 0 question and the example mod names.
- **Impact**: recognised or design-level support reads as supported (LMC-CLS-003), in the PRD table and in preflight output.
- **Suggested Fix**: either mark unmeasured D1 rows as such (e.g. a `measured` field the generator and preflight print) or reword §7.3/§3 so D1 means "designed to work, unmeasured" until a corpus run exists; move T12 off D1.
- **Mechanism**: all D1 rows, T12 in particular. **Game**: all six
- **Confidence**: high on the counts; medium that the owner reads §7.3 as binding on today's column
- **Disproof tried**: §3.1's "mod names are examples, not a compatibility claim about those mods" limits claims about mods, not about the mechanism.

### MODS-D4-12: README says the MCM host "runs SkyUI, MCM Helper and Fallout 4 MCM menus"; no real mod has been run
- **Severity**: MEDIUM
- **Verification**: Checked: README says the host runs SkyUI, MCM Helper and Fallout 4 MCM menus; `docs/feature-matrix.md:203` says there has been no live run against a real mod.
- **Dimension**: Conformance Corpus & Gates (published claim)
- **Location**: `README.md:44`
- **Status**: NEW
- **Description**: ROADMAP's M46 row says "No live run against a real MCM mod yet"; `docs/feature-matrix.md:203` says "no live run against a real mod yet"; `docs/engine/mcm-host.md` records "No live run" for each slice; sky-skyui and sky-mcm-helper are unmeasured corpus candidates. README states the capability with no qualifier.
- **Suggested Fix**: say the host is built for the three front ends and tested on generated scripts, not yet run against a real mod.
- **Mechanism**: U2. **Game**: Skyrim SE, FO4
- **Confidence**: high

### MODS-D5-02: The pending-command caps are global, so the principal that happens to hit a full queue is quarantined, including for another principal's (or a legacy script's) traffic, and well within its own per-entry budget
- **Severity**: MEDIUM
- **Verification**: Checked in code: the pending counts include every package's entries, and the rejection quarantines the package being committed.
- **Dimension**: 5 (two-stage commit / fault isolation)
- **Location**: `byroredux/src/extensions/commands.rs:243-368` (cap checks) and `:370-378` (`reject_deferred_commands`); `byroredux/src/extensions/install.rs` (`enqueue_published_event`, which feeds the same custom-event queue from VM `SendModEvent`)
- **Status**: NEW
- **Confidence**: CONFIRMED from code (not run)
- **Mechanism**: native host
- **Game**: all
- **Description**: `pending_{custom_events, setting_writes, actor_value_writes, package_evaluations, animation_commands, reputation_writes}` are single host-wide vectors, 256 entries each (custom events also 1 MiB). `apply_delivery_result` checks `existing + this batch` and, on overflow, rejects the whole batch (own component state and storage too) and permanently quarantines the component that submitted it. World queues are drained only after a whole `dispatch_*` call, i.e. after every event of that family this frame times every component; custom events only once per frame at the next Late pass; settings once per frame. So: (a) package A fills the queue, package B publishes one event and B is quarantined; (b) legacy-script `SendModEvent` traffic fills the custom-event queue and the next publishing guest is quarantined; (c) one correct package that queues one package re-evaluation (or actor-value write) per cell-load or hit event is quarantined at the 257th event of one frame; (d) one callback queuing 257 world writes is quarantined although `max_commands_per_entry` is 1024.
- **Evidence**: `let next_event_count = pending_custom_events.len().checked_add(staged_events.len())...; if next_event_count > MAX_PENDING_CUSTOM_EVENTS { return Err(..) }` → `hosted.instance.reject_deferred_commands(phase, ..)`. `custom_event_queue_overflow_rejects_the_entire_deferred_batch` pins the rejection with the queue pre-filled under the same principal; no test fills it from another one. Design doc SCALE-013: "Resource exhaustion MUST degrade by rejecting or quarantining the responsible principal, not by violating other principals' budgets." Dimension bullet "one faulted package must not block another" does not hold for this path. The 256 limits are not in `host.wit` (grep), so a guest cannot know them.
- **Impact**: A well-behaved package is disabled for the session, with a fault naming it as the offender.
- **Confirming test**: two packages A and B in one host (`install_package` twice with `manifest(id)`); set `host.pending_custom_events` to `MAX_PENDING_CUSTOM_EVENTS` events with `sender = A`; call `apply_delivery_result(&mut host.components[1], Ok(vec![HostCommand::PublishEvent(<B-namespace event>)]), LifecyclePhase::Activate, &B, delivery_commit_context!(host, stats))`. Expected per SCALE-013: B stays `Active`. Predicted: `Quarantined`.
- **Related**: MODS-D5-03.
- **Suggested Fix**: Account the caps per principal. Treat a full shared queue as back-pressure (reject or truncate the batch with a diagnostic) and quarantine only a principal that exceeds its own published budget.

### MODS-D5-03: Deferred world writes are applied as one batch per group for all principals, so one bad command drops everyone's writes after their other state has committed
- **Severity**: MEDIUM
- **Verification**: Checked in code: each take drains every package's writes and one failed resolution fails the whole drain. No test run.
- **Dimension**: 5 (two-stage commit)
- **Location**: `byroredux/src/extensions/commands.rs:402-706` (the four `apply_pending_*` and `take_resolved_*`); queue-time checks `crates/mod-runtime/src/runtime/host/animation.rs:41-48`, `host/reputation.rs:33-55`
- **Status**: NEW (all-or-nothing within a batch is documented and tested; the cross-principal scope and the committed-but-never-applied guest state are not)
- **Confidence**: CONFIRMED from code (not run)
- **Mechanism**: native host
- **Game**: all (reputation: FNV)
- **Description**: Each `apply_pending_*` takes the whole host-wide queue (`std::mem::take`) and uses `?` per command, so the first failure discards every command in that group from every package and every callback in the pass. By then each contributor's component rows, principal storage, subscriptions and published events are already committed (`apply_delivery_result`), so a guest can record "I granted fame / played the idle / changed the value" for a write that never happened; it gets no callback or result. The fault is recorded under `byro.engine/extension-host`: the offending component is not named and not quarantined, so a recurring-update guest can repeat it every pass. A bad command is easy to produce: `queue-play-idle` checks only entity visibility and `local != 0`, and `reputation.queue` only target visibility, so a form from an unloaded plugin passes the guest-side check and fails at `resolver.global_form_id`. (Actor values check AVIF at queue time, so their realistic failures are rarer.) Console commands print success even when the world batch is then rejected (`ExtensionConsoleCommand::execute` applies after the result is fixed).

  | group | guest can record a write that never happened | failed batch drops other principals' writes | contract says so |
  |---|---|---|---|
  | actor values | yes | yes | README: "stage and validate the full batch"; nothing on scope across principals or on guest state |
  | package re-evaluation | yes (stale handle or missing storage only) | yes | no |
  | animation | yes | yes | README: portable forms resolved first; nothing on batch scope |
  | reputation | yes | yes | README: "unresolved forms reject the complete deferred batch" |

- **Evidence**: `for command in commands { let idle = resolver.global_form_id(command.idle).ok_or_else(..)?; resolved.push(..) }`. `reputation_projection_and_writes_share_canonical_actor_state` pins "an unresolved REPU rejects the batch" with a single source. ECS-007 in the design doc: "Whether a batch is atomic MUST be explicit in the interface"; `host.wit` says only "deferred".
- **Impact**: One buggy package silently disables another's gameplay writes, with the diagnostic pointing at the engine.
- **Confirming test**: world and resolver as in `animation_projection_and_command_share_the_authored_idle_runtime`; two hosted packages; push through `apply_delivery_result` for A `HostCommand::PlayIdle(handle, FormRef::new([99;16], 1))` and for B `PlayIdle(handle, Skyrim.esm:0x55)`; call `apply_pending_world_commands`. Expected: B's idle 0x55 applied, a fault naming A. Predicted: `ActorCinematicState` unchanged, one `byro.engine` fault.
- **Related**: MODS-D5-02.
- **Suggested Fix**: Carry principal/component and a delivery id on each queued command, make the atomic unit one delivery's commands, and attribute the fault to it. State in `host.wit` that world writes are best-effort after the state commit.

### MODS-D5-04: A setting write to an unregistered key drops every principal's setting batch, and a normal grant set produces one
- **Severity**: MEDIUM
- **Verification**: Checked in code: the apply system drains every package's setting writes and returns on the first rejected key.
- **Dimension**: 5 (two-stage commit)
- **Location**: `byroredux/src/extensions/systems.rs` (`extension_setting_write_apply_system`); `byroredux/src/extensions/install.rs` (`load_requested_extensions`, registers only under `SETTINGS_REGISTER_CAPABILITY`); `crates/mod-runtime/src/runtime/host/context.rs:47-90` (`queue_own_setting` requires only `SETTINGS_WRITE_OWN_CAPABILITY`)
- **Status**: NEW
- **Confidence**: CONFIRMED from code (not run)
- **Mechanism**: native host
- **Game**: all
- **Description**: A manifest may declare settings and request `byro.settings.write-own` while `byro.settings.register` is optional, absent or not granted. Neither `ExtensionManifest::validate` nor `ServiceCatalog::check_grants` links the two. The declarations are then never registered, but `queue_own_setting` accepts writes against them, and the rest of the guest's batch commits. At apply time the host has already taken all pending writes; the first `staged.set` that fails (`SettingsError::Unknown`) does `log::error!` and `return`, so all writes from all principals this frame are gone, with no `ExtensionDiagnostic`, no attribution and no quarantine. The same shared-drop applies to any other `set` or snapshot error.
- **Evidence**: `let writes = { std::mem::take(&mut host.pending_setting_writes) }; ... if let Err(error) = staged.set(&write.key, value) { log::error!("rejected validated extension setting batch: {error}"); return; }`.
- **Impact**: Another package's saved preference silently does not change although its callback committed. A guest repeating the write blocks others whenever they share a frame.
- **Confirming test**: `SettingsRegistry` with only B's `ext.org.example.b.x` registered; push `SettingWriteCommand` for `ext.org.example.a.y` then for B's key onto `host.pending_setting_writes`; run `extension_setting_write_apply_system`. Expected: B's value changes. Predicted: unchanged and the queue empty.
- **Related**: MODS-D5-03.
- **Suggested Fix**: Refuse `queue_own_setting` without the register grant (or refuse the grant set at load), and apply writes one at a time or per principal with an attributed fault.

### MODS-D5-05: `on-custom-event`'s index is not the manifest subscription index, and it shifts when a legacy channel declared before it is unsubscribed
- **Severity**: MEDIUM
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: 5 (event delivery)
- **Location**: `crates/mod-runtime/src/runtime/instance.rs:377-405` (`on_custom_event`) and `:347-372` (`apply_legacy_mod_event_subscription_commands`); `crates/mod-runtime/src/runtime/sandbox.rs` (list built by filtering `manifest.subscriptions` to custom ids)
- **Status**: NEW
- **Confidence**: shift on unsubscribe CONFIRMED from code; the filtered-list mismatch is CONFIRMED behaviour against the WIT wording, PLAUSIBLE that the wording means the full `subscriptions` list (the only plain reading)
- **Mechanism**: native host
- **Game**: all
- **Description**: `host.wit` says "The callback receives the exact manifest subscription index". The value passed is `position()` in `custom_subscriptions`, a list that (1) holds only custom channels, so `[activate, mod.x.ready]` delivers 0 where the manifest index is 1, and (2) is mutated with `retain`: if a manifest declares `[legacy channel L, native channel N]` and the guest unsubscribes L (or calls unsubscribe-all), N's index changes from 1 to 0. Runtime-added channels append and do not move static ones.
- **Evidence**: `.custom_subscriptions.iter().position(|subscribed| subscribed == &event.event)` then `call_on_custom_event(store, subscription_index)`. All host fixtures declare exactly one subscription (`custom_event_manifest`), so the index is always 0 in tests.
- **Impact**: A guest that dispatches on the index runs the wrong handler for a channel, with no fault.
- **Confirming test**: manifest with subscriptions `[ACTIVATE_EVENT, "mod.<id>.event.ready"]`; guest `on-custom-event` stores its argument in principal storage; publish and dispatch. Expected per WIT: 1. Predicted: 0. Then `[legacy L, native N]`: deliver N (1), apply `Unsubscribe{L}`, deliver N again (predicted 0).
- **Suggested Fix**: Fix each channel's index at instantiation as its position in `manifest.subscriptions` and never renumber (tombstone removed entries; reserve a separate range for runtime channels).

### MODS-D1-09: Relative import sources find the wrong MO2 base and persist relative roots
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Mod profile / load-order import
- **Location**: `crates/plugin/src/load_order_import.rs:343-369, 452`; `byroredux/src/load_order_import.rs:104`
- **Status**: NEW
- **Mechanism**: T10.outputs
- **Game**: all
- **Description**: `base = profile.parent().and_then(Path::parent).unwrap_or(profile)`. For `Default` (cwd `profiles/`) or `.` (cwd the profile) the second `parent()` is `None`, so the base is the profile itself and every enabled mod is "no directory; left out". `modlist.txt` passed bare gives parent `""`, which `read_dir` cannot list. A source such as `../mo2/profiles/Default` works, but `--write` stores relative root paths, which resolve against whatever cwd `--boot` runs from.
- **Impact**: A profile that imports without mods, or a request that loses its roots from another directory. Both are reported, neither is prevented. The launcher absolutises paths for this reason (`remember_root`).
- **Suggested Fix**: Absolutise each source (and the resulting roots) in `ImportSource::detect`.

### MODS-D1-10: The unmanaged root is the first listed master's directory, not the base master's
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Mod profile / mod-root resolution
- **Location**: `byroredux/src/plugin_activation.rs:140-146`
- **Status**: NEW
- **Mechanism**: LMC-ID-012
- **Game**: all
- **Description**: The choice is made before activation from argv order. With `--mod-root M --master M/Patch.esp --master <Data>/FalloutNV.esm ...` (a profile activation would hoist and accept), `Data` is not found as a root. `M` becomes "unmanaged" (never disabled, not classified by preflight), and the real `--mod-root M` is dropped as "the same directory". With roots given, the `--loose-root` list then lacks `Data`, so its loose files leave the session. A bare first name that happens to be a file in the cwd makes the cwd unmanaged.
- **Impact**: Only for misordered, path-qualified profiles.
- **Suggested Fix**: Take the directory from the first plugin of the activated order (or the master with no masters), after activation, and re-run ownership.
- **Test to run**: the command above with `--plugin-report`; check which root is labelled unmanaged.

### MODS-D1-11: A UTF-8 BOM is not stripped from `plugins.txt`, `loadorder.txt`, `.ccc` or `modlist.txt`
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Mod profile / load-order import
- **Location**: `crates/plugin/src/load_order_import.rs:153-201`
- **Status**: NEW (the INI half was handled by closed #7498)
- **Mechanism**: A3 / T10.outputs
- **Game**: all
- **Description**: `decode_entry` keeps U+FEFF and `trim` does not remove it. A BOM before `*Mod.esp` defeats `strip_prefix('*')`, so on asterisk games the first plugin is only counted in "N inactive plugin(s) left out". Before a `#` header it becomes a phantom entry. libloadorder at the cited commit decodes `plugins.txt` "without_bom_handling" too, so this is robustness rather than a departure from the cited tool. The game's own behaviour was not verified. The observed effect is an unnamed drop.
- **Suggested Fix**: Strip a leading BOM in both parsers.

### MODS-D1-12: Two script-facing plugin-name lookups still use ASCII-only folding
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Mod profile / identity
- **Location**: `crates/sdk/src/content.rs:234-238` (`ContentCatalog::find`); `crates/scripting/src/mcm/helper.rs:136, 190, 390`
- **Status**: NEW
- **Mechanism**: LMC-ID-009
- **Game**: Skyrim, FO4
- **Description**: `GetModByName` and `IsPluginInstalled` go through `plugin_index` to `find`, which uses `eq_ignore_ascii_case`. `GetFormFromFile` uses `PluginId::from_filename` (Unicode fold, basename). For `Ünï.esp` queried as `ünï.esp`, the first says absent and the second resolves the form. Neither lookup strips a path. MCM Helper's `pluginRequirements` has the same ASCII fold.
- **Impact**: Non-ASCII names only.
- **Suggested Fix**: Compare `plugin_key` on both sides.

### MODS-D1-13: A disabled Vortex-imported root's deployed copies keep loading from `Data`
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Mod profile / mod roots
- **Location**: `crates/plugin/src/load_order_import.rs:500-542`; `byroredux/src/mod_roots.rs:196-199`
- **Status**: NEW. Code confirmed; the runtime effect is PLAUSIBLE (not run).
- **Mechanism**: T10.outputs / LMC-ID-011
- **Game**: all
- **Description**: Vortex deploys hardlinks or copies into `Data`. The import makes the staging folders roots, but `Data` stays the never-disabled unmanaged root and still holds every deployed file. Disabling a staged root removes only its duplicate tier, so the same loose files (scripts included) stay served, while the report says they "leave the session".
- **Impact**: LMC-ID-011's root half has no effect on Vortex profiles.
- **Suggested Fix**: Note it at import, or exclude manifest-listed paths of disabled mods from the unmanaged tier.

### MODS-D2-08: Unclassified loose files are left out of the asset-conflict section
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:330-332` against `407`
- **Mechanism**: A1
- **Game**: all, mostly fo4 and starfield
- **Status**: NEW (CONFIRMED)
- **Description**: A loose file enters `sources` only if it classified to a mechanism, while every archive entry enters. FO4 `materials/**/*.bgsm|bgem`, `.tri`, and Starfield `geometries/**` or `.mat` have no pattern. A loose one that shadows another root's archive or loose copy is never listed. LMC-DX-001 requires every multiply claimed path.
- **Suggested Fix**: Decide conflict membership by being a loose-indexed asset path, not by catalog classification.

### MODS-D2-24: Several catalog reasons are stale in the other direction
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:49,394,657`
- **Mechanism**: R2, S5, T2.necessity
- **Game**: fo4, starfield (R2, T2); skyrim (S5)
- **Status**: NEW
- **Description**: R2 says partial forms "are not overlaid … they replace it whole". `2831d317a` overlays QUST and LCTN and `83a4eb7cf` extends inheritance (CELL and WRLD through `inherit_partial_forms`). T2.necessity's "until partial forms are overlaid" is outdated; I did not check whether location and quest list merge now works. `plugin-loading.md:115` repeats the R2 text. S5 says file-backed and JDB storage are "unsupported until Phase 3", but JsonUtil and JContainers are served (PRD revisions 46 and 48). A disposition or reason change needs a version bump (LMC-CLS-005).
- **Suggested Fix**: Refresh the reasons, bump the versions and regenerate §3.1.

### MODS-D2-25: The preflight can skip things silently
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:190-210,247-253,317,325-327,343-345,367,429-453`
- **Mechanism**: N1.binary, N5 and script mechanisms
- **Game**: all
- **Status**: NEW (CONFIRMED from code)
- **Description**:
  - A failed read of a loose `.pex`, a plugin-named INI (`unwrap_or_default`, so zero keys), an SCPT-scan plugin, or a directory leaves no note and no unclassified item.
  - A source-less SCPT with no dialect `continue`s silently.
  - `scan_game_dir` takes `Data.parent()`. For a bare `--esm` run from `Data` the unmanaged path is `.`, whose parent is empty, so `read_dir` fails and no game-directory item appears (the class #7112 fixed for strings).
  - N1.binary's `game_dir_paths` omit FOSE (`fose_*.dll`) and Skyrim LE `skse_*.dll`.
  - Mods installed into `Data` get no script scan. The note mentions only loose files, and the run can still end "every item is classified".
  - `walk` follows directory links with only a depth cap of 32 and no cycle or entry budget. `LooseDir` needed both (#6243, #6483), so two self-links would make the walk exponential.
  - Nothing a mod ships is executed.
- **Suggested Fix**: Turn every skip into a note that blocks the clean verdict, and reuse the loose-index walk bounds.

### MODS-D4-08: lmc-fold-conformance.sh can print PASS after silently leaving out games and DLC
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Conformance Corpus & Gates
- **Location**: `docs/smoke-tests/lmc-fold-conformance.sh:68-77`, `:116-122`
- **Status**: NEW
- **Description**: a game whose base master is absent hits a bare `continue` with no message; absent DLC/CC plugins are filtered out of the list with no message. Exit 77 happens only when no game is left. With one game installed the gate ends `smoke[lmc-fold-conformance]: PASS`; with only a base master installed the order has no override to compare, and the oracle has no zero-check floor. The header documents the game skip, but the output never says which of the four games ran (only the per-run oracle headers) and never says a DLC was dropped. `check-playable-smoke-contracts.sh` pins only the all-data-absent case.
- **Suggested Fix**: print a SKIP line per absent game and missing official plugin, end with "PASS (n of 4 games)", and treat a one-plugin order as skipped.
- **Mechanism**: fold. **Game**: FO3, FNV, Skyrim SE, FO4
- **Confidence**: high (by reading; the gate was not run, it builds with cargo)

### MODS-D4-09: Runner harness gaps: unvalidated drafts can pass rule 3, setup problems score as engine failures, results carry no provenance
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-conformance.py:374-379`, `:394-415`, `:620-630`, `:700-701`, `:763-774`
- **Status**: NEW
- **Description**: (a) `--corpus` takes any file and C14 is not applied at run time: `[mod.scenario]` with `step = []` returns `(True, "0 step(s) passed")`. (b) byro-dbg's exit status is ignored and `expect` is matched against stdout+stderr, so an `Error:` reply that quotes the text passes (synthetic: expect `Arghus3DNPC` against `Error: no entity named 'Arghus3DNPC'` passes). `script.exec` answers `ran (...)` even when the VM stops with only a log warning (`byroredux/src/commands/script_var.rs:92-93`) and the runner never reads the engine log. The shipped 3DNPC scenario follows its `ran (` steps with state checks and quotes the `find` name in double quotes, so it is not affected; this is latent for new scenarios. (c) `--headless` without `xvfb-run`, or a host with no Vulkan device, records rules 3/4 as `fail` instead of skipped; the preflight `TimeoutExpired` is uncaught. (d) With every target `blocked`, the run exits 0 (also under `--gate`) although nothing was measured. (e) `results.json` records no engine path or commit, corpus file, catalog version or flags, and `find_binary` takes any existing `target/release` binary over a newer debug one, so a published number cannot be traced to a run.
- **Suggested Fix**: validate scenarios at load, require byro-dbg exit 0 and no `Error:` line, make host setup problems skip, exit 77 when nothing was scored, and stamp results with provenance.
- **Mechanism**: all. **Game**: FNV, Skyrim SE
- **Confidence**: high

### MODS-D4-10: CI exercises neither the fold oracle nor the runner paths that decide rules 3 and 4
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Conformance Corpus & Gates
- **Location**: `.github/workflows/ci.yml:81-86`, `scripts/lmc-conformance.py:588-774`
- **Status**: NEW
- **Description**: CI runs the catalog self-test and check, the runner self-test, and (playable-smoke-contracts) the all-data-absent SKIP of all three `lmc-*.sh`. `lmc-fold-oracle.py` has no self-test. The runner self-test calls no `run_scenario`, `run_save_rule`, `EngineSession` or `main` path (only the pure helpers), and no test pins the `report_json` keys the Python side reads. No workflow runs any LMC gate with data (expected: LMC-LEGAL-001 and no data runner, #5905); that part is not a finding.
- **Suggested Fix**: add a stand-in-binary self-test for the oracle, fake-session cases for rules 3/4, and a JSON-shape test in `preflight_tests.rs`.
- **Mechanism**: all. **Game**: all
- **Confidence**: high

### MODS-D4-13: The feature matrix says lmc-conformance.py measures the fold against a raw-record oracle
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: Conformance Corpus & Gates (published claim)
- **Location**: `docs/feature-matrix.md:363`
- **Status**: NEW
- **Description**: the "Fold conformance" ✓ row names `scripts/lmc-conformance.py` and `lmc-fold-conformance.sh`. The former is the corpus runner: it compares no records and never calls `lmc-fold-oracle.py`. The oracle is `scripts/lmc-fold-oracle.py`. The ✓ also inherits the D4-06 limit.
- **Suggested Fix**: name `scripts/lmc-fold-oracle.py`.
- **Mechanism**: fold. **Game**: FO3, FNV, Skyrim SE, FO4
- **Confidence**: high

### MODS-D5-06: A live load does not discard the extension host's queued custom events, so the outgoing session's mod events reach the loaded one
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: 5 (saved state / handles die with the world)
- **Location**: `byroredux/src/extensions/persist.rs:213-296` (`restore_saved_state`); `byroredux/src/save_io/live_load.rs:500-520` (`discard_outgoing_session_requests`); `byroredux/src/extensions/systems.rs` (`extension_custom_event_dispatch_system`)
- **Status**: NEW
- **Confidence**: CONFIRMED from code (not run)
- **Mechanism**: native host
- **Game**: all (legacy half: Skyrim SKSE ModEvents)
- **Description**: `pending_custom_events` holds events published after the last custom-event pass (later Late-stage guests, Late dialogue fragments' `SendModEvent`, debug-console commands). Neither restore nor the load drain clears it. On the first loaded frame the custom pass delivers them to guests and copies the legacy ones into `VmModEventInbox` and `PapyrusModEventRuntime`. The load drain resets `VmModEventInbox` with the stated rule "mod events sent in the outgoing session are not delivered into the loaded one"; this upstream queue undoes it. Related and smaller: runtime legacy subscriptions made by guests are also left in place by a same-session load, while a cold load restores the manifest set (`host.wit` calls them transient, "must be refreshed after load"), so the same save behaves differently in the two cases. The queue is also not saved, so a save taken between publish and delivery keeps the publisher's committed state and loses the event.
- **Evidence**: `restore_saved_state` assigns handles, state, storage, retained rows, containers and builders only.
- **Impact**: A cross-timeline callback or script event after quickload. Narrow window.
- **Confirming test**: `host.enqueue_published_event(..)`; `restore_extension_state(&world, &empty_snapshot())`; assert `pending_custom_events.is_empty()`. Predicted: length 1.
- **Related**: #7229 / #7230 (same class for other session queues).
- **Suggested Fix**: In `restore_saved_state` clear `pending_custom_events` (and the pending world queues) and reset each component's subscriptions to the manifest set.

### MODS-D5-07: A package update that removes a component schema or its principal-storage schema makes older saves unloadable, and restore's "retain unknown schema" branches are unreachable
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: 5 (preflight)
- **Location**: `byroredux/src/extensions/persist.rs:69-111` (`validate_saved_state`) against `:222-255` (`restore_saved_state`)
- **Status**: NEW
- **Confidence**: behaviour CONFIRMED from code; whether refusal is intended is PLAUSIBLE either way (§6.1 says preflight rejects "active-schema mismatches"; restore's branches say retain)
- **Mechanism**: native host
- **Game**: all
- **Description**: Validation rebinds every row of an active principal into `replace_rows`, which returns `UnknownSchema` for a schema the installed version no longer declares; `replace_active` returns `UndeclaredPrincipal` for saved storage when the new version declares no `principal_storage_schema`. Restore has explicit branches that would retain both (`|| self.state.schema(..).is_none()`, `&& self.principal_storage.schema_version(..).is_some()`), but it calls `validate_saved_state` first, so they never run. The load is aborted before teardown (safe), but uninstalling the package entirely lets the same save load with the data retained, while updating it does not.
- **Impact**: A save is refused after an ordinary package update. No data loss.
- **Confirming test**: capture with `host_with_package(id)`; build a target host from `manifest(id)` with `component_schemas` cleared; `preflight_extension_state`. Expected (matching restore): Ok, row retained. Predicted: Err "has no schema".
- **Suggested Fix**: Let validation skip (retain) unknown schemas and undeclared storage, keeping the version-mismatch rejection; or delete the dead branches and document the refusal.

### MODS-D5-08: An equipment change emitted by an ObScript item script runs after the extension equipment adapter and is drained undelivered
- **Severity**: LOW
- **Verification**: Dimension agent's static reading; not independently checked.
- **Dimension**: 5 (event delivery)
- **Location**: `byroredux/src/boot/schedule/late/script_cleanup.rs` (`obscript_item_system` registered after `extension_dispatch`, before `event_cleanup_system`); `crates/scripting/src/obscript_objects.rs:563-630`; `crates/scripting/src/obscript_effects/inventory.rs:142-170` (`unequip_item` calls `emit_equipment_changes` inline)
- **Status**: NEW
- **Confidence**: PLAUSIBLE (ordering CONFIRMED; that `ObScriptCommandHost` runs `UnequipItem` synchronously inside the item system was inferred from the command table and the handler, not traced through the host)
- **Mechanism**: native host
- **Game**: Oblivion, FO3, FNV
- **Description**: An item script's OnEquip/OnAdd block that calls `UnequipItem` appends to `EquipmentEventBatch` during `obscript_item_system`, after `extension_equipment_dispatch_system` has run. The cleanup then drains the batch. A subscriber sees `equipped = true` and never the matching `false`. (`obscript_item_system` cloned the batch before running, so it misses the new entry too: that half is /audit-scripting's.) The schedule test pins adapter-before-cleanup but not adapter-after-every-producer.
- **Impact**: A mod's worn-item tracking goes stale for restricted items that refuse equipping.
- **Confirming test**: world with `ObScriptItemScripts` for item X whose OnEquip is `UnequipItem X`, and an equipment-subscribed host; emit equipped=true; run `extension_equipment_dispatch_system`, `obscript_item_system`, `event_cleanup_system` in schedule order; count guest deliveries. Expected 2, predicted 1.
- **Related**: #7481 (open; a different producer/consumer pair in the same stage).
- **Suggested Fix**: Register `obscript_item_system` before the extension equipment adapter and have it re-read the batch until no new entries, or queue its equipment changes for the next frame.

## Known-Open Register (cited, not re-filed)

- PRD `legacy-mod-compatibility` is ACTIVE; phase issues #6669-#6676 are open under #6664. Unbuilt phase work is not a finding here; findings about it concern only claims that it works.
- #7329: a FormID whose mod index points past the master list (`/audit-esm`).
- #6557 (FO4 behaviour graphs) is cited by MODS-D2-12.
- The LMC-DX-001 first-slice note still lists version-probe answers as unbuilt; they shipped in `6210c1f88`.
- Native extender and DLL binaries are never loaded, by decision (LMC-NG-001).

## Routed to other audits

### Dimension 1: Mod profile

- Preflight (Dim 2): `paired_position` is keyed by archive file name only, so a same-named archive in another root is reported as opening. Its "no enabled plugin pairs with it" wording is wrong in D1-01's case. The name-keyed `kept` map is in D1-08.
- Boot request (`/audit-tooling` Dim 4): in a self-contained request, `push_mods` joins position 0 to `data_dir`, assuming it is the base master. A timestamp import is not guaranteed to put the base first (only activation hoists it). The launcher currently writes profile-driven requests only, so no finding was filed.
- Performance: `order_by_winners` does one `stat` per deployed file per staged mod (D1-04's fix removes it). A cycle also dumps every node blocked behind it into name order, losing their valid constraints.

### Dimension 3: Handoffs

- `/audit-mods` Dim 2: catalog T7.registered is D1 ("an honoured key maps to a registry entry"), but the row has no `ini_keys`, its table is an open verify item, and I found no INI-to-registry import. Also D3-07 if Dim 2 finds it, and preflight's `paired_position` keyed by archive file name only (two roots with same-named archives).
- `/audit-tooling`: `debug_load.rs:374,471` builds providers from `synth_provider_args` (client archives only), dropping loose roots, paired and sound/script flags; `startup_asset_roots` ignores `--loose-root`. Not traced further.
- `/audit-ui` / `/audit-parsers` Dim 6: `LayeredSources::over` does not expand numeric siblings of listed archives (bases passed in already expanded are fine; `book_menu.rs` passes none). Not shown to affect a mod item.
- `/audit-scripting` Dim 7: VM-side half of D3-06.

### Dimension 5: Native extension host

- /audit-performance: `extension_custom_event_dispatch_system` builds the whole-world spatial snapshot every frame (all `FormIdComponent` entities into a BTreeMap) with zero packages installed. `bind_entity` clones the whole handle registry (and, with a form, the component store and retained rows) per bound entity, also with zero components, and `EntityHandleRegistry` is never pruned within a generation, so it grows with cell streaming (cost per bind grows with it). `apply_delivery_result` clones the whole component and principal-storage stores per delivery.
- /audit-safety (Dim 8) / /audit-tooling (Dim 3): `queue-play-idle` accepts any visible entity (not only actors) and any resolvable form as an IDLE; `reputation.queue` does not check the form is REPU (actor values do check AVIF). The apply side then inserts `ActorCinematicState` or a reputation entry for it.
- /audit-concurrency: `with_extension_host` and the console bridge run `apply_pending_world_commands` (ECS write queries and resources) while holding the host mutex, which the helper's own comment ("nothing ECS-shaped may be held across the mutex", #5535) reads against. No cycle was traced. #7480 (closed) covered the access row.
- /audit-save: `live_load.rs` returns early if `restore_extension_state` fails after teardown, skipping the wholesale resource restore and delta overlay (no reachable trigger found).
- /audit-tooling: #6938 (open) names the BO64 equipment projection across the WIT boundary; `capture.rs` now builds a u64 mask; WIT conversion not re-checked.

## Verified intact

### Dimension 1: Mod profile

- Activation: hoisting is depth-first over profile-sorted masters, and nothing else moves. Missing master, self-master, cycle and unreadable header disable the plugin. Dependents propagate (including members of a strongly connected component that the cycle walk did not mark). The walks are iterative. `read_plugin_header` caps TES4 at 1 MiB. The disabled-chain report is bounded. (The disable pass and report are quadratic in the worst case, which is harmless at realistic sizes.)
- `--esm` refusal behaves as documented (see D1-05 for the import interaction). Listing the `--esm` also as a `--master` is refused with a duplicate line.
- Consumer order: `boot/mod.rs` runs expand, then activate, then `set_effective_args` before any consumer. The raw `env::args` readers found are the expander and `load_order_import::write_request` (reads `--game` only). `--list-cells`, `--plugin-report`, `--preflight`, scene, HUD and live-load read effective args.
- Identity: load-order key, `MAST` matching (apart from D1-03's decode), `resolve_plugin`, archive pairing, profile fingerprint, saved plugin-set compare, raw-record master compare, GetFormFromFile and root identity all use `plugin_key`. The `hud.rs` / `mcm_files.rs` `eq_ignore_ascii_case` sites compare ASCII base-game constants. FaceGen's ASCII lowercase builds an asset path, not an identity.
- Pairing rules match the documented table. `ArchiveDirectory` stem-range indexing agrees with `pairs_with` (by reading, plus its test). One listing is read per directory. The script provider's reversed splice and loose precedence are consistent with the module docs.
- Mod roots: a directory listed twice is one root (canonical compare); same-name different directories are reported; trailing separator handled; a non-directory is reported. Bare names go highest root first, unmanaged last. A cwd file of the same name wins first, which the contract ("names no file") documents, although imported requests rely on bare names.
- Import: early-loader lists for SSE and FO4, timestamp sorter (masters, mtime, uppercase name descending) matches libloadorder; `.nam` activation; `modlist.txt` reversal, separators and foreign entries; CRLF; `#` comments; cp1252 fallback; newer Vortex manifest refused; missing entries noted.

### Dimension 2: Preflight and catalog

- The preflight executes nothing a mod ships. It reads files, parses PEX, ESM and archives, and lists DLLs by name only.
- It is headless and runs after activation. No D2, D3 or D5 classification feeds back into activation.
- Base-game `Game.GetPlayer` and `GetFormFromFile` (and FO4 `IsPluginInstalled`) are counted apart from extender calls.
- SCPT plugins are parsed as the profile's game.
- Archive scripts are scanned only for archives preflight judges open (subject to D2-07).
- A plugin-named INI is classified key by key, and unmatched keys are reported unclassified.
- An unknown DLL stays unclassified, and so does an unreadable PEX.
- U4, U6, T4.data, R11 and the R6 hand-off hold at code level.
- The catalog checker passes. It checks schema and pattern syntax only, not whether a D1 has a consumer.

### Dimension 3: Handoffs

- Plugin profile: one activated order reaches the fold and later readers (including `--list-cells`, exterior context, save-load). Voice, FaceGen, MCM, translations and probe-game selection use the activated order or load-order slots; reading the base master there is only to name the game or profile directory.
- Paired-archive precedence reaches every provider the same way; the script provider's reversed splice agrees.
- Disabled roots leave the runtime loose chain for assets, scripts, UI and MCM files (modulo `debug_load`, below).
- UI (the #7336 precedent): every production Scaleform and MenuXml route is layered; only the `--menu` developer route opens a raw archive.
- MCM player values persist per game and named profile (LMC-SET-004) at the file seam.

### Dimension 4: Corpus and gates

- `mod_verdict`: any `fail` beats pass; `missing` / `skipped` / unknown statuses give `incomplete`; `blocked` mods are excluded from `passed` and `activated`; incomplete never counts as a pass.
- A mechanism row (as keyed) is `pass` only when every corpus row with that literal id passes, uninstalled and blocked ones keeping it `open` (the split-id hole is D4-05).
- A failed activation forces rules 3 and 4 to `fail`; unresolved masters give `blocked`.
- No stale-artifact pass in a reused `--out`: `preflight.json` is unlinked before the run and `saves/` is removed before rule 4.
- `load_outcome` requires a completion line beyond the count taken before the load was queued, and checks ABORTED first.
- `expect_advance` requires the same command in the preceding step and a strictly larger capture.
- No corpus dir, no engine binary, no installed mod, or no game data (single game) exit 77 with a SKIP line. Missing byro-dbg is `skipped`, not pass.
- `lmc-activation.sh` exits 77 with a SKIP line on missing data/binary/python3; its legs assert with `fail` under `set -euo pipefail`. All three `lmc-*.sh` are in `check-playable-smoke-contracts.sh`'s SKIP != PASS list, run by CI.
- CI runs the catalog self-test, the catalog check and the runner self-test.
- ROADMAP publishes no mod-compatibility rate or per-mod claim (consistent with LMC-G-007: no Wave 1 rate exists yet). `docs/engine/game-compatibility.md` makes no mod-support claim for the engine that I found by keyword search.
- The checked-in 3DNPC scenario follows each acknowledgement-only step (`queued`, `ran (`) that matters with a state query.

### Dimension 5: Native extension host

- Custom-event queue is taken before guest entry; events published inside callbacks wait a pass; legacy events are forwarded to the Papyrus side after the host mutex drops.
- Event projections are cleared after every event callback; component, actor-value, reputation, package and idle writes require a callback-visible entity.
- Log drain after every entry path, including console, script function, initialize and shutdown.
- `InputAction::Pause` is accepted by manifests but never observable: documented (`#[allow(dead_code, reason = "no physical input source yet")]` and the withheld-list guard), not a finding. The three spell actions and Wait are withheld by design.
- Collection storage writes are not reflected in the callback overlay: `host.wit` promises the overlay for scalar mutations only.
- Component-store `apply_batch` and principal-storage `apply_batch` are atomic with their own budgets.

## Not covered

### Dimension 1: Mod profile

- Nothing was executed (no cargo, no engine); every "Test to run" is pending.
- No real MO2 instance or Vortex deployment was run. MO2 source rules, the `.ccc` location per game, the Starfield early list and the esplugin master rule were not re-verified upstream. Only libloadorder's load_order/*.rs was fetched.
- Archive pairing against real mod data other than the Skyrim SE CC BSAs.
- How localized `.STRINGS` inside paired archives are opened.
- `commands/plugins.rs` conflict-report logic beyond identity use (fold: `/audit-esm`).
- Non-UTF-8 or UTF-16 `ModOrganizer.ini` and list files.

### Dimension 2: Preflight and catalog

- No cargo tests (the caller ran the baseline), no engine run, no `--preflight` run and no real mod. Visual and runtime effects in D2-12 (fo4), D2-18, D2-20 and D2-22 are inferred from code.
- D1 rows not independently traced, or only partly: R4, R8, R10, A6; Starfield S1, S7 and A9; per-field merge for R2, R3 and R5; Oblivion and FO4 voice for A7; A5 against a mod DDS corpus; T10.outputs behaviour.
- `lmc-conformance.py` scoring (Dimension 4) was read only for how it consumes the preflight JSON.
- The internals of `extender_catalog` probe levelling and VM acceptance (`/audit-scripting`) were not audited. `vm_serves` accepting a signature is not proof of runtime behaviour.
- Terminal, perk and package embedded ObScript decode.
- LMC-PERF-004 and JSON schema stability (LMC-DX-006).

### Dimension 3: Handoffs

- No cargo, engine, preflight or game-data run; every finding is static. Suggested probes are listed under D3-01, -02, -04, -07.
- No end-to-end live MCM check (SKI_ConfigBase registration -> page -> value after save/load); Papyrus-side persistence not traced.
- GMST: only a spot check, not an exhaustive hard-code sweep.
- The 3 SDK-only Papyrus rows per family through the provider lane; full parity of `classify_static_call` with the VM native table.
- FaceGen sidecars (.egm/.egt/.tri), grass, SEQ and Starfield asset paths were not traced individually.
- Record fold, activation rules and load-order import internals (Dims 1 / `/audit-esm`); host dimensions 4 and 5.
- Dedup: open list `/tmp/audit/mods/issues.json`, `gh` searches over all states, `docs/audits/` greps. AUDIT_SKYRIM_2026-10-21 had noted the then three-folder loose tier (since widened); nothing covers the gaps above.

### Dimension 4: Corpus and gates

- No engine, cargo or live gate was run here (the caller's live results were taken as given). `dump_fold` was read, not run; the real fold gate was not run.
- `judge_preflight` / unsupported calls (D4-01, caller's).
- `lmc-profile-change-save.sh`'s save assertions (route to /audit-save); only its skip and process-handling behaviour.
- `check-lmc-catalog.py` C1-C15 rule correctness beyond C12/C13/C14 (self-test passes per caller).
- Other claims in README / feature matrix mod rows (merge lists, archive layering, load-order import, Vortex, save profile): belong to the other dimensions' behaviour checks.
- Only the other port-killing candidates matched by `grep -oP 'pid='` were checked (3 scripts); other kill idioms across the smoke suite were not swept.
- The PRD §7.2 Interesting NPCs run: no archived results.json found (HISTORY.md grep), not re-run.

### Dimension 5: Native extension host

- No test or engine run; no real extension package or mod.
- `crates/mod-runtime`: `runtime/convert.rs`, `limits.rs` beyond the config and ceilings, the read-only host files for factions, faction relationships, inventory, perks, and `tests.rs` (searched, not read).
- `crates/sdk`: only what the host calls (component, storage apply paths, command constructors, settings accepts, manifest validation, grants, legacy-container ownership). The public type surface, Papyrus adapters, studio, projections and snapshot constructors were not audited.
- `extensions/tests.rs` read selectively. The StorageUtil adapter semantics in the SDK behind `legacy_compat.rs` were not checked against PapyrusUtil.
- Input edges consumed by modal presenters during paused frames (`ActionState::take_pressed`) and whether extensions should see them.
- Whether every `HitEvent` producer fills aggressor/source with a real entity (a 0 sentinel would be disclosed as an entity handle).

## Appendix: production openers of archive and loose paths (Dimension 3)

| Opener | Layered chain? |
|---|---|
| `asset_provider/texture.rs` build_texture_provider (`--bsa`, `--textures-bsa`, numeric siblings) | Yes: archives then loose roots (index limited to 12 folders: D3-01/02). Covers NIF, KF, HKX/behaviour, FaceGen, terrain, LOD (.btr/.bto/.dlod/lodsettings), SpeedTree, precombined NIFs, loading screens, MenuXml spinner, player body, loot appearance, Studio, streaming rebuilds |
| `asset_provider/material/provider.rs` (`--materials-ba2`, CDB scan over `--bsa`, loose) | Yes |
| `asset_provider/script.rs:1247` build_script_provider | Yes (loose first, first-listed wins, paired reversed ahead) |
| `asset_provider/audio.rs:209` build_sound_archive_provider (dialogue, effects, music, footsteps, splash) | Yes: loose pool then archives |
| `asset_provider/terrain_height.rs` jobs | Yes: texture-pool snapshot; derived cache keyed by source bytes, so a replacement regenerates |
| `asset_provider/layered.rs` consumers: `scaleform_hud.rs:501`, `menu_stack.rs:402`, `ui_translate.rs:14`, `hud.rs:249-250`, `book_menu.rs:336` | Yes. `hud.rs:238/532` open the vanilla base first, then layer |
| `mcm_files.rs:149` MCM files | Yes (loose only, by design) |
| `mcm_files.rs:258` JsonUtil/JContainers | NO in effect: D3-01 |
| `cell_loader/load_order.rs:744` + `strings_table.rs` | NO: own directory only, D3-03 |
| `asset_provider/material/provider.rs:292` open_geometry_csg | Beside the owning plugin by design (follows the activated path into a mod root) |
| `video.rs:396` movie_path (then `crates/video`, `audio/cache.rs:250` for the decoded WAV) | NO: one directory, D3-04 |
| `game_ini.rs:25` default INI | Not mod data; wrong directory, D3-04 |
| `commands/plugins.rs:102` open_loose | Report only; skips disabled roots |
| `preflight.rs:390,315-345` | Read-only report; own walk (D3-07) |
| `profile_fingerprint.rs`, `plugin/activation.rs`, `load_order_import.rs`, `load_order.rs:999` plugin reads | Plugin bytes, not asset lookups |
| `scene.rs:1418` (`--menu` + explicit archive), `scene.rs:1495` (`--swf`), `scene.rs:780` (`--kf` fallback), `scene/nif_loader.rs:148`, `sf_smoke.rs` | Developer CLI routes with an explicit path; `--kf`/`--mesh` try the provider first |
| `debug_load.rs:137`, `commands/assets.rs:487` (`tex.dump`) | Debug surface, explicit confined path/archive |
| `commands/terrain.rs:457`, `terrain_height.rs:169` | Engine-generated cache |
| `extensions/install.rs:714,827` | Native extension packages, not legacy assets |
