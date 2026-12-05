# Tooling and Host-Contract Audit — 2026-12-05

**HEAD**: 456c9647a · **Baseline**: AUDIT_TOOLING_2026-11-21.md (ecc59bea3) · **Audited**: Debug Trust Boundary, Protocol & Registry, SDK Contract, Boot Handoff & Persistence, Install Detection, Tool CLIs · **Unchanged since baseline (skimmed)**: none (all six had commits)

HEAD moved to 6d4c001a7 during the audit (a docs and audit-skill commit; no audited code changed).

## Executive Summary

| Severity | Count | Findings |
|----------|-------|----------|
| CRITICAL | 0 | — |
| HIGH | 0 | — |
| MEDIUM | 4 | TOOL-D3-01, TOOL-D3-02, TOOL-D4-01, TOOL-D4-02 |
| LOW | 8 | TOOL-D1-01, TOOL-D2-01, TOOL-D2-02, TOOL-D4-03, TOOL-D4-04, TOOL-D4-05, TOOL-D5-01, TOOL-D5-02 |

All 12 are NEW. The 2026-11-21 findings were filed and fixed (#7181–#7192).

The four MEDIUM findings:

- A save load silences a guest's manifest-declared SKSE mod events (TOOL-D3-01).
- Retained component rows can push a package over its row cap, after which saves are refused (TOOL-D3-02; needs a very large footprint).
- Pressing Play in the launcher erases an imported mod list from `boot.toml` (TOOL-D4-01).
- With `--game` or `--boot`, a typed mod archive loses to the vanilla one (TOOL-D4-02).

No finding was reproduced at run time; all come from reading code.

**Tests** (run on the working tree, which carried uncommitted `spt` / `cell_loader` edits and docs edits from other work):

- 11 crates: 326 passed, 0 failed, 1 ignored (sdk 109, debug-server 29, debug-protocol 12, debug-ui 9, boot-request 23, settings-io 15, game-detect 62, byro-launcher 36 + 1 ignored, byro-detect 6, texture-upscale 23, byro-dbg 2).
- Binary-crate filters: 270 passed (debug_cli 1, every_registered_command 1, extensions 95, cli_args 16, boot 80, debug_load 5, workspace_hygiene 41, scheduler_access 31).
- `cargo tree -p byro-launcher -i wgpu` is empty. The SDK's normal dependencies are core, semver, serde, thiserror.

**Counts**: 90 inspectable components (89 `register_component::<` calls plus faction reputation) and 214 console commands, both matching `docs/engine/debug-cli.md`. Documented-versus-registered command diffs are empty in both directions.

## Findings

### TOOL-D3-01: A save load switches off a guest's manifest-declared SKSE mod-event subscriptions
- **Severity**: MEDIUM
- **Dimension**: SDK Contract
- **Exposure**: modder (and the player of that mod)
- **Location**: `byroredux/src/extensions/persist.rs` (`discard_outgoing_session_queues`); `crates/mod-runtime/src/runtime/instance.rs` (`UnsubscribeAll` arm, `on_custom_event`)
- **Status**: NEW (introduced by 549e212ce, the #7651 fix)
- **Description**: A restore is meant to reset each guest to its manifest's custom subscriptions. The host list is reset that way, but the instance receives `UnsubscribeAll`, which deactivates every active legacy slot, manifest-declared ones included. Only a guest `queue-legacy-subscribe` call reactivates a slot.
- **Evidence**:
  ```rust
  // persist.rs
  hosted.custom_subscriptions = hosted.manifest_custom_subscriptions.clone();
  hosted.instance.apply_legacy_mod_event_subscription_commands(&[
      byroredux_sdk::event::LegacyModEventSubscriptionCommand::UnsubscribeAll,
  ]);
  // instance.rs
  for slot in &mut data.custom_subscriptions {
      if slot.active_event().is_some_and(is_legacy_skse_mod_event_id) { slot.deactivate(); }
  }
  ```
  After the load the host still selects the component, the instance finds no active slot and returns `EventNotSubscribed`, and the delivery is recorded as a fault. `restore_saved_state` runs on every successful live load, including a save with no extension state.
- **Impact**: A package that declares a `legacy.skse.mod-event.*` channel in `[[subscriptions]]` stops receiving it after any load, and logs a fault per publication. It has no reason to re-subscribe a declared channel. Native `mod.<principal>.event.*` channels are unaffected.
- **Related**: #7651, #7636
- **Suggested Fix**: Give `ModInstance` a reset that restores the instantiation slot list (manifest slots active, runtime slots and callbacks dropped) and call it from the restore. Extend `a_restore_discards_undelivered_custom_events_and_runtime_subscriptions` with a declared legacy channel; its package declares none today, so it cannot see this.

### TOOL-D3-02: Retaining departed rows lets a package pass its row cap in play, after which every save is refused
- **Severity**: MEDIUM (no further saves; the trigger needs a very large footprint)
- **Dimension**: SDK Contract
- **Exposure**: modder (and the player of that mod)
- **Location**: `crates/sdk/src/component.rs` (`apply_batch`, row budget); `byroredux/src/extensions/persist.rs` (`retain_departed_rows`, `validate_saved_state`, `capture_saved_state`)
- **Status**: NEW (the in-session path arrives with e97f7640a, the #7593 fix)
- **Description**: `max_rows_per_principal` (65,536) is enforced twice with different counts. `apply_batch` counts live rows only. `retain_departed_rows` moves a departed reference's rows into `retained_rows`, which frees that budget and has no bound of its own. Save capture merges retained and live rows and validates the total against the same cap.
- **Evidence**: `existing_rows = self.rows.keys().filter(owner == principal).count()` (live only), against `*principal_rows > limits().max_rows_per_principal → Err(RowBudgetExceeded)` over every saved row. The save command reports "extension-state snapshot failed".
- **Impact**: Once live plus retained rows exceed the cap, every write has been accepted but every save fails for the rest of the session. A guest has no command that removes a row. Loading an older save recovers. Whether a real package reaches 65,536 (schema, reference) pairs is unmeasured.
- **Related**: #7593, #7652
- **Suggested Fix**: Count retained rows toward the principal's budget at write time, or give them a documented cap of their own that does not fail the capture.

### TOOL-D4-01: A launcher Play replaces `boot.toml`, erasing the mod profile that `--import-load-order --write` stored there
- **Severity**: MEDIUM (silent loss of user configuration; recoverable by importing again)
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: launcher user who also imported a load order
- **Location**: `tools/byro-launcher/src/state.rs` (`boot_request`), `tools/byro-launcher/src/app.rs` (`play`); `byroredux/src/load_order_import.rs` (module doc and write path)
- **Status**: NEW
- **Description**: The importer's module doc gives `--write ~/.byroredux/boot.toml` as its example and says the rest of an existing request is kept. The launcher writes that same path. On every Play it builds a request from nothing and saves it over the file, without loading it.
- **Evidence**:
  ```rust
  .then(|| BootRequest::for_profile(entry.candidate.profile.clone()).with_action(action))
  // app.rs
  if let Err(error) = request.save(&path) {
  ```
  `for_profile` leaves `mods` and `settings` empty, and both are skipped when empty. `BootRequest::load` is called by the engine's `--boot` seam and the importer, never by the launcher.
- **Impact**: After importing, pressing Explore or New game for any title removes `[mods]`. That launch is vanilla with no note, the MCM/JsonUtil profile falls back to `default`, and a later `--boot` of the file is vanilla too.
- **Related**: #7597 (protects the file from the importer's side only)
- **Suggested Fix**: Load an existing request and keep `[mods]` / `[settings]` when `[game]` names the same profile, or give the launcher its own file name and stop recommending the shared one. Add a state test.

### TOOL-D4-02: Archive flags appended by `--game` / `--boot` outrank the ones typed on the command line
- **Severity**: MEDIUM (wrong content, silently; workaround is to drop `--game`)
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: modder or developer using the CLI (the launcher passes no archive flags of its own)
- **Location**: `byroredux/src/boot/cli.rs` (`expand_game_profile_args`, `expand_boot_request`); `crates/boot-request/src/args.rs`; consumers in `byroredux/src/asset_provider/archive_set.rs`, `asset_provider/texture.rs`
- **Status**: NEW
- **Description**: The expanders append after the user's argv on the assumption that the first occurrence wins. That holds for single-value flags such as `--esm`. The mesh, texture, sound and material archive pools are last-listed-wins, and `--mod-root` is lowest-priority-first, so the appended values beat the typed ones.
- **Evidence**: `--game fnv --textures-bsa MyRetexture.bsa` produces `[typed, ..., profile]`, and extraction walks the list in reverse. The comment at the append site still says "additive --bsa flags compose". `--scripts-bsa` is first-listed-wins, so the same mod's scripts load while its meshes and textures do not.
- **Impact**: A hand-added override archive or root has no effect on any file vanilla also ships, and with `--game` there is no argument position from which it can win. `docs/engine/launcher.md` §2.4 says explicit argv always wins over `--boot`. Loose files and plugin-paired mod-root archives are unaffected.
- **Related**: #3637, #3896
- **Suggested Fix**: Insert generated archive and `--mod-root` flags before the user's first flag of the same kind (scripts: after), with one expander test per pool asserting order.

### TOOL-D1-01: `mcm.accept` takes `nan` / `inf` for a slider and writes it into saved state or the profile's MCM settings
- **Severity**: LOW
- **Dimension**: Debug Trust Boundary
- **Exposure**: any local process on a debug build, or a release launched with `BYRO_DEBUG_SERVER=1`; needs an open MCM slider dialog
- **Location**: `byroredux/src/commands/mcm.rs` (slider answer); `crates/scripting/src/mcm/helper.rs` (`write_number`)
- **Status**: NEW (sibling of #6575, which fixed `entity.move` / `place.at`)
- **Description**: The slider answer is `value.parse()` into `f32`, which accepts `nan` and `inf`, and nothing downstream filters it. For an MCM Helper control the value goes into `Globals` or `QuestScriptVariables` (both saved), or as text into the profile's `<mod>.ini`.
- **Evidence**: `McmDialog::Slider { .. } => McmAnswer::Slider(value.parse().map_err(..)?)`.
- **Impact**: A non-finite saved value makes every later save abort ("save ABORTED", `byroredux/src/save_io/commands.rs`) until it is overwritten. No unloadable save is produced. A non-finite ModSetting persists in the profile INI.
- **Suggested Fix**: Require `is_finite()` in the console arm (as `story_actions.rs` does), and optionally in `mcm::accept`; one test.

### TOOL-D2-01: `debug-cli.md` field lists and command grammar no longer match the code
- **Severity**: LOW
- **Dimension**: Protocol & Registry
- **Exposure**: developer only
- **Location**: `docs/engine/debug-cli.md`; `crates/debug-server/src/registration.rs` (`LightSource` registration)
- **Status**: NEW
- **Description**: The two doc guards check names only, so field lists and sub-verbs have drifted.
- **Evidence**:
  - `LightSource` is documented (and registered) as `radius, color, flags`; the struct holds `emitter, flags, dimmer, intensity, …, shadow_flags`. The `142.LightSource` example prints the old fields.
  - `PatrolState` is documented as `route, target, phase`; the struct is `home, target, phase, pick_count`.
  - Missing from the doc: `craft at <ref> …`, `craft bench [samples]`, `terrain.patches afine <px2>`, `levelup attr`, `levelup pool`, and the `skin.coverage` lines `cell_bound_placements` / `cell_rigid_fallbacks`.
- **Impact**: Following the doc gives a missing-field error, and several sub-verbs cannot be discovered from the console reference.
- **Suggested Fix**: Correct the rows, example and command lines; optionally have the component guard compare each row with the serialized keys of a default value.

### TOOL-D2-02: The `byro-dbg --tui` console skips request preparation and never prints entity lists
- **Severity**: LOW
- **Dimension**: Protocol & Registry
- **Exposure**: developer only
- **Location**: `tools/byro-dbg/src/tui.rs` (console submit, `handle_response`); `tools/byro-dbg/src/main.rs` (`prepare_request`)
- **Status**: NEW
- **Description**: The TUI console sends the typed text as a raw `Eval` and never calls `prepare_request` or `parse_shorthand`. `EntityList` replies are stored in the Entities tab and nothing is printed in the console.
- **Evidence**: The file-reading half of `input.replay <file>` exists only in `prepare_request`. The doc's TUI section says the full command surface is reachable inside the TUI.
- **Impact**: `input.replay walk.json` returns a JSON parse error without saying the file was never read. `find(..)` or `entities(..)` shows no answer in the console and replaces the Entities tab list.
- **Suggested Fix**: Route the console through `prepare_request` and print a short entity list when the console issued the request.

### TOOL-D4-03: A profile mod-data file that does not parse or read is treated as empty, then overwritten
- **Severity**: LOW (needs a hand-edited or unreadable file; engine writes are atomic)
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: player or modder who edits files under the per-profile `mcm` / `moddata` folders
- **Location**: `crates/scripting/src/json_util.rs` (`file`, `save`); `crates/scripting/src/mcm/helper/keybinds.rs` (`parse_registrations`); `byroredux/src/mcm_files.rs`
- **Status**: NEW
- **Description**: `settings-io` sets an unparseable file aside and refuses to write (#5144). The per-profile writers do not.
- **Evidence**: A JsonUtil parse error yields an empty document with `errors` set; natives still edit it and `save` never reads `errors`. A `keybinds.json` error returns an empty list, which the next `bind_key` writes back. Profile reads use `.ok()`, so any read error looks like "no file".
- **Impact**: One stray comma in `keybinds.json` followed by one rebind loses every other profile binding. A mod's stored JSON data can be replaced the same way. Shipped files are untouched.
- **Suggested Fix**: Distinguish not-found from failure; on failure refuse the write, or copy the file aside first.

### TOOL-D4-04: Argument diagnostics raised before the logger exists are discarded, including the `--flag=value` warning
- **Severity**: LOW
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: developer or capture-script author
- **Location**: `byroredux/src/boot/mod.rs` (`run`: argument parsing precedes `env_logger` init); `byroredux/src/cli_args.rs` (`parse_string_arg`, `parse_vec3_arg`)
- **Status**: NEW (sibling of #7185)
- **Description**: The warnings use `log::warn!`, and the flags are parsed before any logger is installed, so the records are dropped.
- **Evidence**: `--boot`, `--game`, `--esm`, `--bench-frames`, `--camera-pos` and others are read above the `env_logger … .init()` call. `the_equals_form_is_reported_rather_than_silently_dropped` tests the message builder, not that anything prints.
- **Impact**: `--bench-frames=300` silently opens an interactive run and `--game=fnv` boots the default scene.
- **Suggested Fix**: Install the logger before argv expansion, or use `eprintln!` for these messages.

### TOOL-D4-05: The imported profile's name comes from the raw source string, so it can be "Data" or empty
- **Severity**: LOW
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: modder using `--import-load-order --write`
- **Location**: `byroredux/src/load_order_import.rs` (`mods_spec`)
- **Status**: NEW (residual of #7637)
- **Description**: The name is the `file_name()` of the first source that is a directory, intended to be the MO2 profile folder.
- **Evidence**: A Vortex deployment given as its `Data` directory names the profile `Data`. An MO2 profile given as `.` has no `file_name()`, so the name is empty and data goes to `default`.
- **Impact**: MCM and JsonUtil data is keyed by how the path was typed; re-importing with another spelling makes settings seem to vanish.
- **Suggested Fix**: Take the name only from the detected MO2 profile path, which is already absolute.

### TOOL-D5-01: With a stale `[roots]` entry, the "data dir does not exist" remedies do nothing, `byro-detect --write` included
- **Severity**: LOW
- **Dimension**: Install Detection
- **Exposure**: player or developer who moved a recorded game
- **Location**: `byroredux/src/boot/cli.rs` (the message); `crates/game-detect/src/lib.rs` (`detect_all`); `crates/game-detect/src/profiles.rs` (`resolve_profile_root`)
- **Status**: NEW (residual of #7189)
- **Description**: The message advises `byro-detect --write`, `--games-root`, `[defaults].games_root` or `BYROREDUX_GAMES_ROOT`.
- **Evidence**: `detect_all` takes the configured root and drops the Steam candidate, so `--write` re-offers the dead path and still prints "Recorded N path(s)". `resolve_profile_root` returns a non-empty `root` before any shared games root, so the other three remedies are ignored.
- **Impact**: Only editing the profiles file by hand (or the launcher's "Change folder") works.
- **Suggested Fix**: When the missing path came from the entry's `root`, say so and name the file; have `byro-detect` report the Steam path when the configured one does not exist.

### TOOL-D5-02: `~/` in `[roots]` is expanded by the engine but not by the launcher or `byro-detect`
- **Severity**: LOW
- **Dimension**: Install Detection
- **Exposure**: launcher or `byro-detect` user with a hand-written root
- **Location**: `crates/game-detect/src/lib.rs` (`configured`); `crates/game-detect/src/profiles.rs` (`~/` expansion)
- **Status**: NEW
- **Description**: Two readers of the same table disagree.
- **Evidence**: `configured()` builds `PathBuf::from(root)` with no expansion and validates the literal `~` directory.
- **Impact**: A root that works with `--game` shows in the launcher as needing attention, with no Play button, because configured entries beat Steam.
- **Suggested Fix**: One home-expansion helper used by both readers, with a test on `configured`.

## Noted, not filed

- `debug_action` (`byroredux/src/input_actions.rs`) has no `vats` arm, so `input.press vats` answers "unknown action" although VATS is a bound action. Developer only.
- `texture-upscale-report.json` is rewritten with `std::fs::write` without `--overwrite` (`tools/texture-upscale/src/pipeline.rs`). A regenerated artifact.
- `mem`, `plugins.conflicts <form> fields` and `craft bench` stall the frame they run in, by design. A client-started `input.replay` keeps owning input after that client disconnects.

## Checked and found sound

- Loopback bind, release opt-in, queue, client, request and response caps.
- `screenshot`, `depth.dump` and `tex.dump` all go through `confined_output_path`; no new client-chosen read or write path.
- `input.replay` over the wire is version- and tick-capped and refuses seeds, cell transitions and streaming.
- No new request or response variant; no catch-all arm hides one.
- #7633–#7635 queue limits and per-callback writes; #7652 preflight and restore parity; #7181 and #7184.
- `texture-upscale`: the #7190, #7191, #7192 and #7355 fixes are in place.

## Stale skill text (`.claude/commands/audit-tooling/SKILL.md`)

Not edited here.

- Dimension 2 says a wire `input.replay` can drive cell transitions and streaming steps; `input_actions/replay.rs` refuses them over the wire.
- Dimension 3 says only `math::Vec3` is used from core (`crates/sdk/src/content.rs` also uses `form_id::plugin_key`) and omits the #7593, #7633–#7635, #7651 and #7652 contracts.
- Dimension 4's claims about the equals-form warning, the imported profile name and `~/` handling do not hold (TOOL-D4-04, -05, TOOL-D5-02).

## Not checked

- No engine or launcher was run; no finding was reproduced; no real user settings or profile file was read or written.
- Sandbox enforcement and save schema (other audits). Studio validators and snapshot determinism. Papyrus VM mod-event and JsonUtil behaviour.
- Unchanged areas: Steam and VDF discovery, `validate`, launcher GPU preflight, stderr supervision and settings screen, settings-io save and version handling, presets.
- Windows and macOS paths; new-game targets against masters.
- Debug-server lock order and threads. One lead for `/audit-concurrency`: `skin.coverage` holds the `SkinCoverageStats` guard while `coverage_lines` queries `CellSkinStatus`.
- `memory_report::collect` internals; the argument grammar of all 214 commands; mapping of SDK plan gates to CI.

## Exposure Matrix

"—" means not applicable. "Not checked" means this audit did not verify it.

| Surface | Reachable by | Authenticated | Size-capped | Persistence atomic |
|---------|--------------|---------------|-------------|--------------------|
| Debug TCP port (loopback) | any local process (debug build, or opted-in release) | no | yes: 64 KiB request, 16 MB response, 64 queued, 8 clients | — |
| Console file outputs (`screenshot`, `depth.dump`, `tex.dump`) | same | no | not checked | no; confined to an output folder, `create_new` or refuse |
| Console state writes (`SetField`, `mcm.*`) | same | no | request frame only | saved state and profile INI; non-finite slider accepted (D1-01) |
| Wire load requests (NIF, cell) | same | no | request frame only; paths confined to startup roots | — |
| `boot.toml` | launcher, importer, CLI user | — | not checked | yes; whole-file replace drops `[mods]` (D4-01) |
| Settings file (`settings-io`) | player, launcher | — | not checked | yes |
| Game profiles / `[roots]` | player, `byro-detect`, launcher | — | not checked | yes (`overrides.rs`) |
| Per-profile MCM and JsonUtil files | mods in play, player | — | JsonUtil 4 MiB; others not checked | yes; unparseable files overwritten (D4-03) |
| Extension component state | sandboxed guest | capability grants | 65,536 rows per package, bypassed by retention (D3-02) | save schema: other audit |
| `byro-dbg input.replay <file>` | developer | — | yes (request limit) | — |
| `texture-upscale` outputs | developer, modder | — | not checked | textures yes; report no (noted) |
