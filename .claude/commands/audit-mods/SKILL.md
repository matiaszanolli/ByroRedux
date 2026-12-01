---
description: "Deep audit of legacy mod support end to end, plus the native extension host — mod profile activation, identity, paired archives and load-order import; --preflight and the mechanism catalog; the handoffs that carry a mod's content to its consumer; the conformance corpus and gates; extension event delivery, command commit and saved state"
argument-hint: "--focus <dimensions> --depth shallow|deep"
---

# Mod Support Audit (Legacy Mod Compatibility + native extension host)

Read `_audit-common.md` and `_audit-severity.md` for shared protocol.

Asks one question the layer audits do not: **does a real mod load and work, start to finish?** This audit owns the profile before the fold, the preflight's claims, the handoffs between layers, the compatibility gates, and the native extension host's behaviour. Elsewhere: record bytes, FormID remap and the fold (merge, provenance, deletions) → `/audit-esm`; extender functions, the VM and MCM script semantics → `/audit-scripting` Dim 7; how archive and loose-file readers layer → `/audit-parsers` Dim 6 and `/audit-ui` Dim 4; boot-request and launcher handoff → `/audit-tooling` Dim 4; the SDK contract surface → `/audit-tooling` Dim 3; the sandbox's security (capabilities, limits, no WASI) → `/audit-safety` Dim 8; saves across a profile change → `/audit-save`; lock order around guest entry → `/audit-concurrency`. The engine's own *plugin.toml* manifest and `DataStore` tier is not legacy mod support and has no production caller (#5609): `/audit-esm` Dim 7.

**Architecture**: one Task agent per dimension (max 3). Delta-first: skip a dimension whose Paths are unchanged since the last `docs/audits/AUDIT_MODS_*.md` and whose Guard is green (unless `--depth deep`).

## Ground truth (docs lag; re-verify)
`docs/prd/legacy-mod-compatibility.md` (the standard: the D1-D5 dispositions in §3, requirements by `LMC-` id in §5, corpus acceptance in §7.3), `docs/engine/plugin-loading.md` (*The live legacy load order*), `docs/engine/builtin-fixes.md`, `docs/engine/extender-catalog.md`, `docs/engine/mcm-host.md`, `docs/engine/sandboxed-linked-mods.md` (the native-mod design), `assets/legacy_mod_compat/{mechanisms,corpus}.toml`. Headless gates: `docs/smoke-tests/lmc-activation.sh` (activation, paired archives, mod roots, conflict report, list merge, profile fingerprint, load-order import), `docs/smoke-tests/lmc-fold-conformance.sh` (the fold; findings → `/audit-esm`) and `docs/smoke-tests/lmc-profile-change-save.sh` (findings → `/audit-save`). Never launch a second engine beside the user's.

**Gap ledger (2026-11-30; cite, don't re-file)**: the PRD is ACTIVE and its phase issues #6669-#6676 are open under #6664. Work a phase has not built is not a finding; **reporting it as supported is** (LMC-CLS-003: recognising a mechanism is not supporting it). #7329 (a FormID whose mod index points past the master list) is open and `/audit-esm`'s. Native extender and DLL binaries are never loaded, by decision (LMC-NG-001). The first-slice note under LMC-DX-001 still lists the version-probe answers as unbuilt, but they shipped in `6210c1f88`.

**Extra field**: **Mechanism** (the `mechanisms.toml` id, or `native host`) and **Game**.

## Phase 1: Setup
1. `mkdir -p /tmp/audit/mods`; save `gh issue list --repo matiaszanolli/ByroRedux --limit 200 --json number,title,state,labels` to `/tmp/audit/mods/issues.json` and dedup every finding against it (`_audit-common.md`); read the newest `docs/audits/AUDIT_MODS_*.md`, if any.
2. Baseline `cargo test -p byroredux -- preflight mod_roots plugin_activation extensions::`; `cargo test -p byroredux-plugin -- activation load_order_import mod_catalog`; `cargo test -p byroredux-mod-runtime`; `python3 scripts/check-lmc-catalog.py`.

## Phase 2: Dimensions

### Dimension 1: Mod Profile — Activation, Identity, Roots & Import
**Paths**: `crates/plugin/src/{activation,archive_pairing,load_order_import}.rs`, `byroredux/src/{plugin_activation,mod_roots,load_order_import}.rs`, `crates/core/src/form_id.rs` (`plugin_key`), `byroredux/src/commands/plugins.rs`
**First step**: `cargo test -p byroredux -- mod_roots plugin_activation`; `cargo test -p byroredux-plugin -- activation load_order_import`
**Guard**: the tests named in the bullets below; `mod_roots` tests `a_bare_plugin_name_resolves_through_the_highest_priority_root`, `a_root_whose_every_plugin_is_disabled_is_disabled_and_one_that_keeps_a_plugin_warns`.
- Activation: Since #6670 Phase 1 the profile is activated **before** any walk
  (`activate_plugin_args` → `activation::activate`, LMC-ID-003/-011): a master listed after its dependent is hoisted to
  just ahead of the first dependent that needs it and nothing else moves; a plugin whose master is not in the profile
  is disabled with every transitive dependent (duplicate identity, master cycle and unreadable `TES4` likewise) and
  the rest activates. A duplicate keeps the earlier entry and is reported as a repeat or an identity collision by its
  bytes (LMC-ID-010, `bb60c628b`: `activate` works on names alone, `Activation::compare_duplicates` +
  `same_file_content` fill the content in; `a_duplicate_with_different_content_is_an_identity_collision`). A duplicate entry is not a plugin its root lost: `kept_plugins` leaves it out of what `mod_roots::apply_activation` reads, so its root is not disabled and a path listed twice in a root is not reported disabled, and the collision line says "the earlier one loads" only when it does (#7599; `a_duplicate_entry_is_not_a_plugin_its_root_lost`, `a_collision_with_a_disabled_earlier_entry_says_neither_loads`).
  The `--esm` must activate and stay last or boot stops with the report. The cell loader, exterior
  context, `--list-cells` and the saved plugin set read the activated order — a consumer that re-reads the raw
  `--master` argv is the regression. Guards: the `activation_tests.rs` cases (hoist, missing master, cycle,
  duplicate, unreadable, determinism; `overlapping_master_cycles_keep_each_members_first_report`, `3a96e9cf8`) and `plugin_activation.rs`'s
  `the_session_plugin_must_activate_and_load_last`.
- **Plugin identity is one key** (LMC-ID-001/-009): `byroredux_core::form_id::plugin_key` — the basename, Unicode
  `to_lowercase`, `\` and `/` equivalent — feeds the load-order key (`plugin_basename_lc`), `MAST` matching, script
  `GetFormFromFile`/`IsDLCInstalled` names and `PluginId::from_filename` (UUID v5 over the key bytes), pinned by
  `plugin_identity_folds_case_and_path`. A hand-rolled `to_ascii_lowercase` / `eq_ignore_ascii_case` on a plugin
  name is the regression (script names once hashed apart from the load order's). The fold is *not* ASCII-only
  (#7249, `6438f700a`): a non-ASCII capital changes a plugin's `PluginId` against the old key (saves are not kept
  compatible across it) and it is not NTFS's per-character rule (final sigma, `İ`) — which host rule to match stays an
  open LMC-ID-009 decision, documented, not a finding. A `MAST` name decodes through `decode_entry` (UTF-8, else
  cp1252), the way the load-order importer decodes a plugin name; a lossy decode makes a cp1252 `é` U+FFFD, which
  no file carries, so activation disables the dependent as missing its master (#7594;
  `master_names_decode_as_utf8_else_windows_1252`, `a_master_named_with_a_windows_1252_byte_matches_its_file`).
  Other legacy codepages stay the LMC-ID-009 decision.
- **Paired archives** (LMC-AST-002, `archive_pairing.rs`): each activated plugin brings the archives its game pairs
  with it by name, per the base master's `GameKind` (Oblivion `<stem>` + nothing/space/`-`/`_`;
  FO3/FNV `<stem>.bsa` or `<stem> - *.bsa`; Skyrim `<stem>.bsa`; FO4 and Starfield the `- Main`/`- Textures`/… `.ba2`
  set). Last-wins providers (mesh, texture, sound, material) get them after the listed archives in load order; the
  first-wins script provider gets them ahead, **reversed**, so one archive wins everywhere; an archive the args already
  name keeps its place and flags. Guards `each_game_pairs_its_documented_names`,
  `paired_archives_feed_every_provider_with_the_later_plugin_winning`. The boot path asks one `ArchiveDirectory` per
  directory (names sorted by folded key, candidates by stem prefix, `pairs_with` still deciding; `d480e0a98`,
  `the_directory_index_pairs_what_testing_every_name_pairs`) — testing every archive against every plugin is the
  regression (LMC-PERF-001). A plugin in a mod root pairs from the enabled roots' merged top level
  (`mod_roots::merged_archives`, the higher root winning a file name; #7590), a plugin outside every root from its own
  directory: listing only the winning plugin's directory is the regression (a root replacing only `Foo.esp` loses the
  lower root's `Foo.bsa`; `a_plugin_in_a_root_pairs_from_the_merged_roots`). Preflight matches opened archives by
  path, so a replaced lower-root archive is noted as replaced (`a_replaced_archive_is_told_apart_from_an_unpaired_one`).
- **Legacy load-order import** (LMC-ID-006, `load_order_import.rs`, `7a1eb8c64`; reached by `--import-load-order <source>` and `--write <boot.toml>`):
  `plugins.txt` / `loadorder.txt`, an MO2 profile or a Vortex deployment becomes the active plugins in load order plus the mod roots (lowest
  priority first), one diagnostic per unresolved entry. Rules cite libloadorder / MO2 revisions per `GameKind` (`rules_for`: timestamp order for
  Oblivion/FO3/FNV, `loadorder.txt` for Skyrim LE, asterisk `plugins.txt` for SSE/FO4/Starfield; early-loading plugins and the `.ccc` list first);
  a rule with no citation is a guess. Nothing loads a plugin there — activation runs on the result as on any profile; the unmodelled list at the top of
  the module (`sTestFile`, ghosted plugins, MO2 `archives.txt`) is documented, not a finding. A Vortex mod "carries" a deployed path by a case-folded index of its staged files (`folded_files`), not a probe with the winner's spelling (#7595; `a_loser_spelled_in_another_case_still_sorts_below_the_deployed_winner`). The import places every method's list masters first, a stable partition with a note per move (`masters_first`; the extension counts as master on SSE/FO4/Starfield only, `is_master_extension`) and keeps a duplicate's last entry (#7598; `an_unsorted_asterisk_list_loads_its_masters_first`, `a_load_order_txt_reads_the_master_flag_alone`; Starfield blueprint masters unmodelled). The import then runs `activate_imported` over its order (#7596; `an_imported_order_is_activated_so_its_last_plugin_can_load_last`): boot gives the last plugin to `--esm`, which must activate and load last, so a tail plugin with an unmet master must be left out (with a note) at import, not refuse the written profile. `--write` into an existing boot request keeps its `[game]` / `[action]` / settings only for the same game or install (`other_install`: profile key, or Data directory for a self-contained request) and refuses otherwise, leaving the file untouched (#7597; `writing_into_another_games_request_is_refused`). Guards `load_order_import_tests.rs`, smoke leg 8.
- Plugin profile at boot (#6670 Phase 1): `activate_plugin_args` (`byroredux/src/plugin_activation.rs`, called from `boot/mod.rs` before anything reads argv; d497bc3e2) runs over `--master`… then `--esm`, hoists a master listed after its dependent, disables a plugin with a missing master (and its dependents) and replaces the given `--master` list in the effective args, so every later reader sees one order; the `--esm` must activate and stay last, else boot stops naming the `--master` to add. A reader of the raw argv `--master` list that bypasses `effective_args()` is the regression. A duplicate plugin entry is classed as a repeat or an identity collision by comparing file bytes (`Activation::compare_duplicates`), and a mod root directory listed twice under any spelling is one root while two different directories sharing a case-folded name are a reported collision that still loads both (LMC-ID-010, bb60c628b; `a_directory_listed_twice_is_one_root`). Archive pairing indexes each directory listing once (`ArchiveDirectory`; LMC-PERF-001, d480e0a98). `--plugin-report [FORMID] [fields]` (c2dcd5a29, `boot/mod.rs`) is a headless boot mode: it needs `--esm` (or `--game`), runs after activation, prints the `plugins.activation` / `plugins.conflicts` answers through `commands::plugins::run_report` and exits without a window or Vulkan; gate `docs/smoke-tests/lmc-activation.sh` (leg 4).

### Dimension 2: Preflight & Catalog Honesty
**Paths**: `byroredux/src/preflight.rs`, `byroredux/src/preflight_tests.rs`, `crates/plugin/src/mod_catalog.rs`, `assets/legacy_mod_compat/mechanisms.toml`, `scripts/check-lmc-catalog.py`
**First step**: `python3 scripts/check-lmc-catalog.py`; `cargo test -p byroredux -- preflight`
**Guard**: `mod_catalog_tests.rs`, `preflight_tests.rs`, and the catalog checker (CI runs it and its self-test).
- **`--preflight`** (`byroredux/src/preflight.rs`, LMC-DX-001, #6671): prints the plugin report, then classifies every file a mod root ships through
  `mod_catalog` (`assets/legacy_mod_compat/mechanisms.toml`, `catalog_version` 2: per-mechanism `paths` / `game_dir_paths` / `ini_keys` patterns, most
  literal characters wins, a `[not_game_data]` list; `scripts/check-lmc-catalog.py` C15 checks the patterns). A file, INI key or extender call with no
  pattern is *unclassified* and fails §7.3 rule 2 of `scripts/lmc-conformance.py`; the unmanaged `Data` root is listed, not classified (LMC-REC-008).
  Nothing a mod ships is executed. It also resolves each root's scanned script calls against the extender catalog and
  prints per-family probe answers (`48ad80799`, `6210c1f88`; `byroredux_scripting::extender_catalog` owns those
  semantics, not this skill). Guards `mod_catalog_tests.rs`, `preflight_tests.rs`.
- The same pass seen from boot: `--preflight [--preflight-json <file>]` (88f6e3d25, `byroredux/src/preflight.rs`) is the next headless boot mode in `boot/mod.rs`: it needs `--esm` (or `--game` / `--boot`), prints the plugin report plus every mod-root file classified by the mechanism catalog and an extender-call scan of the scripts, and executes nothing a mod ships; its Papyrus-call classification is the SDK's `classify_static_call` (`Game.GetPlayer` / `GetFormFromFile` are `ExtenderFamily::BaseGame`, not SKSE, ec62c95b8; `is_base_game_papyrus_function(game, ..)` answers `IsPluginInstalled` per game; `base_game_papyrus_functions_are_no_extenders`). Since 48ad80799 (LMC-SCR-005) every scanned Papyrus call (through the receiver's declared type) and ObScript source command is also resolved against the per-function extender catalog (`byroredux_scripting::extender_catalog`, `docs/engine/extender-catalog.md`), reported per family as called / served / not, with unresolved receivers counted rather than guessed; each family's version-probe answer and the calls that cap it follow (LMC-SCR-010, 6210c1f88), in the text and in the JSON (`catalog_calls`, `unresolved_receivers`, `probe_answers`). The catalog itself is `/audit-scripting`'s; check here that the report states what the runtime serves. Plugins in the SCPT scan are parsed as the profile's game (7964265bb).
- **Claim against runtime.** For each mechanism the catalog marks D1 for a game, find the code that serves it. A D1 with no consumer, or a consumer that drops part of the mechanism with no attributed diagnostic, breaks LMC-CLS-003. For D2 and D3, check activation continues and the report says why (LMC-CLS-004). One disposition per mechanism per game, never one verdict per mod (LMC-CLS-001, -002).
- Nothing a mod ships is executed or loaded by the preflight: a new classifier step that parses a script or plugin must stay a read.

### Dimension 3: Handoffs — Does a Mod's Content Reach Its Consumer?
**Paths**: `byroredux/src/{plugin_activation,mod_roots,mcm_files}.rs`, `byroredux/src/asset_provider/`, `byroredux/src/cell_loader/load_order.rs`
**First step**: `git log --since=<last report> --format='%h %cs %s' -- byroredux/src/asset_provider/ byroredux/src/mod_roots.rs byroredux/src/plugin_activation.rs byroredux/src/cell_loader/load_order.rs`
**Guard**: none covers a whole chain; each layer's tests stop at its own boundary. That is why this dimension exists.
- **Method.** Pick mechanisms the changed code touches and follow one mod's item from the file it ships to the system that acts on it. Report the break at the seam; a defect wholly inside one layer goes to that layer's audit.
- Plugins: activated order → fold → every consumer. A consumer that rebuilds its own plugin list, or reads only the base master, loses the mod.
- Assets: mod roots and paired archives → **every** provider and reader. List each production opener of an archive or loose path and show it goes through the layered chain. The precedent is the UI reading only the vanilla archive (#7336).
- Disabled roots (LMC-ID-011): when activation disables every plugin of a root, its loose files leave the session for all consumers, scripts, UI and MCM files included.
- Scripts and extender calls: what preflight says is served, the running VM must serve; the same call resolved two ways is the finding. `RootScan::add_report` files each call by `extender_catalog::served_cached` of its catalog row (S4.covered served, S4.uncovered not, `Mapped` alone is not covered), so the call lines and the catalog section agree (#7600; `extender_calls_are_filed_by_what_the_engine_serves`). Still unmeasured: PapyrusUtil / JContainers calls (the catalog has no rows for them, so they stay S5 with the SDK's disposition in the label, and `JValue.evalLua*`, which the VM does not serve, still prints S5 D4) and `served` itself for ObScript (#7621); a per-call library predicate is the follow-up. Items that will not load are not counted as working (#7603): a D1 item of a plugin disabled by activation or outside the profile, or of an archive no enabled plugin pairs with, goes to `RootScan::not_loaded` (printed "not loaded", JSON `not_loaded`, the `coverage:` line's "not loaded"), not `mechanisms`; a mechanism the engine does not run anyway keeps its D2 count, and the redirection archive `ArchiveInvalidationInvalidated!.bsa` is A4 by path (`the_redirection_archive_is_archive_invalidation_not_a_working_archive`). Whether an archive opens is `preflight::opened_archives` (`report.listed`, the archives the args name, then `report.paired`, by `archive_identity`), not pairing alone: a mod archive given by `--bsa` or a boot request opens and is scanned, and a same-named archive in another root is another archive (#7604; `a_listed_archive_opens_and_is_not_reported_as_unpaired`). Catalog patterns (#7605): the most literal characters win, so S1 is `scripts/**/*.pex` (namespaced FO4 / Starfield scripts), U5 carries Oblivion's `fonts/*.fnt|tex` and the Fallout `textures/fonts` atlases, and A10.assets has extension-qualified `meshes/lod/**/*.nif` and `textures/lod/**/*.dds` so they outrank A6 and A5 (`the_embedded_catalog_classifies_common_mod_files`); materials, `.tri`, Starfield geometries / `.mat` and `.bto` outside `meshes/terrain/` still have no pattern and fail as unclassified. A Papyrus static call nothing explains (no SDK adapter, catalog row, own script, or script the game or a root or archive of the profile supplies; `ScriptProvider::resolve_pex`) is `unclassified`, so the verdict cannot say "every item is classified" over it (#7601; `a_static_call_to_a_script_nothing_supplies_is_unclassified`). It is skipped, with a note, when the profile lists no scripts archive (a raw `--esm` launch), and it does not see a library whose pex the profile ships but whose natives the engine may not serve. ObScript scanning covers the `SCPT` records and the scripts quests (stage item results), dialogue (INFO begin/end) and perks (FO3/FNV entry points) embed (`obscript_sources`, #7602; `the_obscript_scan_reaches_embedded_result_scripts`); terminal and package scripts are not decoded, so not scanned. It is by command name over the catalogued families, and the report says so in a note; that is the not-scanned statement the issue allowed.
- Mod settings: MCM from script registration to a listed page to a value that comes back in the same profile (LMC-SET-004). Mod INI and JSON files are mod data (LMC-SET-003). Engine behaviour is configured by the settings registry, not game INIs (LMC-SET-001): check no INI key is reported as honoured without a registry consumer.
- GMST overrides (LMC-SET-002): a rule the games expose as a GMST is read from the merged index; a constant in its place silently ignores every mod that changes it.
- Attribution (LMC-DX-005): a diagnostic about a mod's content names the mod, and for a shadowed file both the winning root and the shadowed one.

### Dimension 4: Conformance Corpus & Gates
**Paths**: `scripts/{lmc-conformance,check-lmc-catalog}.py`, `assets/legacy_mod_compat/corpus.toml`, `docs/smoke-tests/lmc-activation.sh`, `.github/workflows/ci.yml`
**First step**: `python3 scripts/lmc-conformance.py --self-test`; `python3 scripts/check-lmc-catalog.py --self-test`
**Guard**: both self-tests. CI runs them and the catalog check, but no CI step measures the corpus: the mods are supplied locally and never checked in (LMC-LEGAL-001).
- A mod passes only when every §7.3 rule passes. An unmeasured, unwritten or skipped rule leaves it incomplete, and incomplete never counts as a pass; a mod with missing masters is blocked and left out of the rates. A change that lets an unmeasured rule count is the finding.
- Compare what each rule *measures* with what §7.3 *requires*. At 2026-11-30 the runner's docstring measures rule 1 as activation only, while §7.3 rule 1 also requires each mechanism's predicted disposition, and it still says that waits for a preflight that now exists.
- A published compatibility number comes from a corpus run and has one home, ROADMAP's matrix (LMC-G-007, §8). A compatibility claim in a doc with no run behind it is a finding.
- Gate honesty: a gate that cannot find its data or mods must skip visibly (exit 77), never pass.

### Dimension 5: Native Extension Host — Delivery, Commit & Saved State
**Paths**: `byroredux/src/extensions/`, `crates/mod-runtime/src/`, `crates/sdk/src/`
**First step**: `cargo test -p byroredux -- extensions::`; `cargo test -p byroredux-mod-runtime`
**Guard**: structural, in `extensions/mod.rs`: `the_commit_context_is_constructed_only_by_the_macro`, `guest_entry_snapshots_are_loaded_only_by_enter_guest`, `the_delivery_gate_and_log_drain_live_only_in_deliver`, `covers_every_production_file_in_the_directory`.
- Scope is correct behaviour. Security → `/audit-safety` Dim 8; the SDK's public types and Papyrus declarations → `/audit-tooling` Dim 3.
- One path in and out: every event-dispatch family goes through `ExtensionHost::deliver`, which holds their one grant-and-`Active` gate (#5592); `commands.rs::enter_guest` loads a guest's snapshots and `apply_delivery_result` commits what it returns. Entries outside `deliver` (script functions and the other service calls) check status and grant themselves: enumerate them. A dispatch family with a private gate, or any entry that skips the load or the commit, is the regression.
- A trap commits nothing: `ModInstance::quarantine` clears the queued commands (`a_trapping_activation_discards_every_queued_command`), and only an `Active` instance is entered. One faulted package must not block another (`one_trapping_package_does_not_block_an_unrelated_package`).
- **Two-stage commit.** Component state, principal storage, subscriptions and published events are staged and applied together, or the whole batch is rejected. World writes (actor values, package re-evaluation, animation, reputation) are only queued there; `apply_pending_world_commands` applies the four groups later, each able to fail alone with a host fault. For each group, ask whether a guest's committed state can then record a write that never happened, whether a failed batch also drops other principals' queued writes, and whether the documented contract says so.
- A write the engine performs for a guest owes what the native writer owes: lethal actor-value writes reach the death path (`commit_actor_value_deaths`, #4702; rules → `/audit-gameplay` Dim 4).
- Event delivery: every subscribed family reaches its guest before the end-of-frame cleanup drains it, with filters applied before entry (the `*_adapter_*` and `live_host_*` tests in `extensions/tests.rs`). A new engine event or input action that never reaches the adapter is silent.
- Handles die with the world: `world_generation_invalidates_old_entity_handles`.
- Saved state: capture refuses a lossy save (state on an entity with no stable identity), preflight rejects a bad payload **before** the world is torn down, and rows for an absent package are kept verbatim (`transient_entity_rows_abort_instead_of_producing_a_lossy_save`, `schema_mismatch_is_rejected_before_world_replacement`, `unavailable_extension_rows_are_preserved_verbatim`, `extension_rows_round_trip_through_stable_form_identity`). What happens after teardown if the rebind fails → also `/audit-save`.
- Loading a package set is all or nothing and needs explicit grants (`cli_package_set_requires_explicit_grants_and_commits_atomically`).
- Legacy shims (`extensions/legacy_compat.rs`, StorageUtil and JContainers over principal storage) stay principal-private and fail explicitly where unsupported. The engine VM's own JsonUtil and JContainers service is a separate path → `/audit-scripting` Dim 7.

## Phase 3: Merge
Write `docs/audits/AUDIT_MODS_<TODAY>.md`: Executive Summary (severity counts; games and mods exercised, or that none were); **Mechanism Matrix** for what was traced (mechanism · game · catalog disposition · where it breaks or what proves it works); **Host Matrix** (one delivery path · trap commits nothing · two-stage commit · save refusal and preflight — verified/drifted); Findings (deduplicated; cross-audit dedup per the split above); Known-Open Register. Say which dimensions ran against a real mod and which only read code and tests.

## Phase 4: Cleanup
`rm -rf /tmp/audit/mods`; tell the user the report is ready and suggest `/audit-publish docs/audits/AUDIT_MODS_<TODAY>.md` (labels `legacy-compat`; native-host findings `tech-debt`, there being no label of its own; `game:*` only when title-specific).
