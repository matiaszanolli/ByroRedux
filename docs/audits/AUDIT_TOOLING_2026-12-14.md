# Tooling and Host-Contract Audit — 2026-12-14

**HEAD**: 3b37cac28 · **Baseline**: AUDIT_TOOLING_2026-12-07.md (325a9f05f) · **Audited**: Debug Trust Boundary, Protocol & Registry, SDK Contract, Boot Handoff & Persistence, Install Detection · **Unchanged since baseline (skimmed)**: Tool CLIs

## Executive Summary

| Severity | Count | Findings |
|----------|-------|----------|
| CRITICAL | 0 | — |
| HIGH | 1 | D4-01 |
| MEDIUM | 0 | — |
| LOW | 5 | D4-02, D4-03, D2-01, D2-02, D2-03 |

The one HIGH finding is what the #7821 fix left open: a mod script can still make the engine allocate without limit, by nesting indices. D4-01 and D4-03 are in the JsonUtil document code, which `/audit-scripting` Dim 7 owns.

**Tests** (rustc 1.100.0): the ten tooling crates, 332 passed, 0 failed, 1 ignored; the engine binary, 4786 passed, 0 failed, 193 ignored; `atomic_file` in core, 9 passed. No engine was launched and no smoke gate was run.

**Probe**: D4-01 and D4-03 were run against `ValueDoc::set_path` in a throwaway worktree, since removed. The other findings come from reading the code; D2-01 was also reproduced on a built `byro-dbg`.

**Counts** (by grep): 217 console commands (207 direct registrations plus 10 `mcm.*`) and 90 inspectable components, both matching `docs/engine/debug-cli.md`.

## Findings

### TOOL-2026-12-14-D4-01: The JsonUtil index bound is per segment, so nested indices still allocate without limit
- **Severity**: HIGH (same impact as #7821, filed HIGH; reaching it now takes a deliberately built path)
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: modder (any loaded mod script calling a `JsonUtil.SetPath*` function)
- **Location**: `crates/scripting/src/json_util.rs:298-335` (`ValueDoc::set_path`)
- **Status**: NEW (residual of closed #7821)
- **Description**: `set_path` refuses a path if any single index is `>= MAX_PATH_INDEX` (838,860). Nothing bounds the total across one path or one document. Each `[838859]` segment below the first creates a fresh array and resizes it to 838,860 elements. The `SetPath` natives pass the script's path through unchecked.
- **Evidence**:
  ```rust
  if segments.iter().any(|segment| matches!(segment, Segment::Index(index) if *index >= MAX_PATH_INDEX)) {
      return false;
  }
  // ... then, once per index segment:
  if array.len() <= index {
      array.resize(index + 1, Json::Null);
  }
  ```
  Probe: the 26-character path `.a[838859][838859][838859]` returned `true` and created 2,516,580 elements of 32 bytes (about 80 MB). By arithmetic, a path at the 4 KiB script-string limit holds about 511 such segments, about 13 GB from one call. That size was not run.
- **Impact**: One script call can exhaust memory and get the engine killed. Separate calls on different members (`.k0[838859]`, `.k1[838859]`, …) accumulate the same way. The 4 MiB check in `save` runs after the memory is allocated.
- **Related**: #7821. `a_path_index_past_the_bound_is_refused_untouched` only tries single indices.
- **Suggested Fix**: Bound the total padding (for example, refuse when the sum of `index + 1` over the path exceeds `MAX_PATH_INDEX`) and consider a per-document element budget. Add a nested-index case.

### TOOL-2026-12-14-D4-02: The #7881 ownership check resolves the stored profile without `[defaults].games_root`
- **Severity**: LOW
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: launcher user or modder running `--import-load-order --write` with `--esm` and no `--game`
- **Location**: `byroredux/src/load_order_import.rs:67`, `:150-155` (`profile_data_dir`)
- **Status**: NEW (residual of closed #7881)
- **Description**: The function's doc comment says it resolves a profile as `--game` would. The expander takes the games root from `--games-root`, then `[defaults].games_root`, then the environment variable, then the built-in default (`boot/cli.rs`). `profile_data_dir` passes only the typed `--games-root`, so it skips the config tier.
- **Evidence**:
  ```rust
  let dir = crate::game_profiles::resolve_profile_root(entry, &crate::game_profiles::resolve_games_root(games_root));
  ```
  `resolve_games_root` reads no config file.
- **Impact**: With `[defaults].games_root` set and no recorded `[roots]` entry, a matching `boot.toml` is refused as belonging to another install; the file is left untouched and `--game` works around it. With two installs of one game, the write can be accepted for the one boot will not resolve to.
- **Related**: #7881, #7597, #7189. `with_no_game_key_the_stored_profile_must_resolve_to_this_data_dir` injects a closure, so nothing covers `profile_data_dir`.
- **Suggested Fix**: Fall back to `load_launch_defaults().games_root` through one helper shared with the expander, and test that helper.

### TOOL-2026-12-14-D4-03: A JsonUtil path with no leading member erases the whole document
- **Severity**: LOW (a script has to pass a path that makes no sense for an object root)
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: modder
- **Location**: `crates/scripting/src/json_util.rs:298-335`
- **Status**: NEW (present since 1caa60008, not introduced in this window)
- **Description**: For `[0]` the `Index` arm replaces the root object with an array; for `.` the value replaces the root outright. The closing `if !self.root.is_object()` then sets the root to `{}`.
- **Evidence**: Probe on `{"keep":1}` with the value `5`: `[0]`, `.[0]` and `.` each returned `true` and left no `keep`.
- **Impact**: The document is marked dirty, so the next save writes `{}` to the profile copy and what it held is lost.
- **Suggested Fix**: Return `false` before touching the document when the first segment is an index, or when there are no segments and the value is not an object.

### TOOL-2026-12-14-D2-01: byro-dbg one-shot mode drops a positional port and uses the default or environment port
- **Severity**: LOW
- **Dimension**: Protocol & Registry
- **Exposure**: developer only
- **Location**: `tools/byro-dbg/src/main.rs:20-23`, `:58-63`
- **Status**: NEW (5aa4e9c55)
- **Description**: The new argument parser consumes a leading `u16` as a port and never uses it. The connection is already open, on `BYRO_DEBUG_PORT` or 9876.
- **Evidence**:
  ```rust
  if let Some(first) = arg_iter.peek()
      && first.parse::<u16>().is_ok()
  {
      arg_iter.next(); // consume port
  }
  ```
  `BYRO_DEBUG_PORT=1 byro-dbg 9877 ping` printed `Connecting to ByroRedux at 127.0.0.1:1...`.
- **Impact**: With two engines up, `byro-dbg 9877 <command>` runs on the other one, mutating commands included. `byro-dbg 9877` alone opens a REPL there too. No repo script passes a port this way.
- **Related**: D2-02
- **Suggested Fix**: Parse the arguments before connecting and use the positional port, or refuse it with a message naming `BYRO_DEBUG_PORT`. Add a parser test.

### TOOL-2026-12-14-D2-02: byro-dbg one-shot mode exits 0 when the engine answers with an error
- **Severity**: LOW
- **Dimension**: Protocol & Registry
- **Exposure**: developer only (scripts)
- **Location**: `tools/byro-dbg/src/main.rs:95-103`
- **Status**: NEW (5aa4e9c55, whose purpose was scripted debugging)
- **Description**: A `DebugResponse::Error` is printed to stderr and `main` returns normally. Only connect, prepare, send and receive failures exit 1.
- **Evidence**: `Ok(response) => display::print_response(&response),` then `return;`. Console command errors cannot be told apart either: `eval_request` flattens a command's output into `DebugResponse::value` (`crates/debug-server/src/evaluator.rs`).
- **Impact**: `byro-dbg <command> && next-step` carries on after a failure. `.help` and `quit` given as arguments are also sent to the engine instead of being handled by the client.
- **Suggested Fix**: Exit non-zero on `DebugResponse::Error`, and handle or refuse the client-side words.

### TOOL-2026-12-14-D2-03: byro-dbg's new invocation and shorthand are undocumented, and the `snd.failed` line is stale
- **Severity**: LOW
- **Dimension**: Protocol & Registry
- **Exposure**: developer only
- **Location**: `docs/engine/debug-cli.md:407`, `:1352-1357`; `tools/byro-dbg/src/display.rs` (`print_help`)
- **Status**: NEW (not in #7749's list)
- **Description**: Neither the doc nor `.help` mentions one-shot mode (`byro-dbg [--] <command>`) or the `getcomponent <entity> <component>` shorthand. Line 407 still says `snd.failed` lists static sound decode failures; the command now covers failures while streaming (a4b2782b1).
- **Evidence**: `grep -n 'getcomponent' docs/engine/debug-cli.md` finds nothing. Neither the argument parsing nor the shorthand has a test.
- **Impact**: Discoverability.
- **Suggested Fix**: Document both, update line 407, and add the two parser tests.

## Dimension notes

- **Debug Trust Boundary**: `crates/debug-server` and `crates/debug-protocol` have no diff. The `main.rs` changes do not touch the server's start site, `debug_load.rs` changed only in a test, and `commands/assets.rs` adds no writer or client path.
- **Protocol & Registry**: no request or response variant changed. `setav` / `modav` still refuse non-finite values. The #7749 doc rows for `LightSource` and `PatrolState` are fixed; `registration.rs` still lists `radius, color, flags` for one of its `field_names`, worth a comment on #7749.
- **SDK Contract**: the one change routes a player `SetBase` through `player_base_write` (#7805). For a derived skill the projection reads back the written value, and the staged result is still checked for non-finite layers. Covered in core; no SDK-level test of the skill path.
- **Boot Handoff & Persistence**: #7932 (last report's D4-01), #7838 and the single-index half of #7821 hold. `boot-request`, `settings-io`, `atomic_file.rs`, the launcher and `mcm_files.rs` have no diff. The new anisotropy setting reaches the renderer before Vulkan is created and has no CLI override to pin.
- **Install Detection**: only a Skyrim LE test-data path (#7956) and a doc comment changed.
- **Tool CLIs**: `tools/texture-upscale` unchanged; 23 tests passed.

## Noted, not filed

- `xct.sweep <non-number>` falls back to `usize::MAX` and sweeps every actor (`commands/scene.rs`). Older than this window.

## Stale skill text (`.claude/commands/audit-tooling/SKILL.md`)

Not edited.

- Dimension 2: `mem` is described as `memory_report::collect` plus `OtherParts::take`; it now calls `collect` and `CacheEntries::take`. A wire `input.replay` is said to drive cell transitions, which `input_actions/replay.rs` refuses (noted in the last two reports). One-shot mode and `getcomponent` are not mentioned.
- Dimension 3: only `math::Vec3` is said to be used from core (`crates/sdk/src/content.rs` also uses `form_id::plugin_key`; noted before). The actor-value text does not mention the skill read-back path.
- Dimension 4: missing the `render.anisotropic_level` handoff (`cli_args::apply_anisotropy_setting`), `MAX_PATH_INDEX`, and the rule that a successful write clears the JsonUtil failed-read block (#7932).

## Not checked

- Smoke gates, a running engine, Windows and macOS paths.
- `--preflight` content changes (`/audit-mods`), console lock order including `tex.missing` (`/audit-concurrency`), save schema (`/audit-save`).
- How the renderer uses the anisotropy level.

## Exposure Matrix

"—" means not applicable. "Not checked" means this audit did not verify it.

| Surface | Reachable by | Authenticated | Size-capped | Persistence atomic |
|---------|--------------|---------------|-------------|--------------------|
| Debug TCP port (loopback) | any local process (debug build, or opted-in release) | no | yes: 64 KiB request, 16 MB response, 64 queued, 8 clients | — |
| Console file outputs (`screenshot`, `depth.dump`, `tex.dump`) | same | no | not checked | no; confined to an output folder, new file only |
| Console state writes (`SetField`, `setav`, `mcm.*`, `craft`, `mat.set`) | same | no | request frame only | saved state and profile files |
| Wire load requests (NIF, cell) | same | no | request frame; paths confined to startup roots | — |
| `boot.toml` | importer, CLI user (launcher reads only) | — | not checked | yes |
| `launcher-boot.toml` | launcher | — | not checked | yes |
| Settings file (`settings-io`) | player, launcher, engine | — | not checked | yes |
| Game profiles / `[roots]` | player, `byro-detect`, launcher | — | not checked | yes |
| Per-profile MCM and JsonUtil files | mods in play, player | — | file 4 MiB; in memory only per index (D4-01) | yes; unreadable profile files kept |
| Extension component state | sandboxed guest | capability grants | not checked (crate unchanged) | save schema: other audit |
| `byro-dbg` one-shot and `input.replay <file>` | developer | — | yes (request limit) | — |
| `texture-upscale` outputs | developer, modder | — | not checked | textures yes |

Publish with `/audit-publish docs/audits/AUDIT_TOOLING_2026-12-14.md` (label `tech-debt`; `scripting` and `safety` for D4-01, `scripting` for D4-03).
