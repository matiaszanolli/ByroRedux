# Tooling and Host-Contract Audit — 2026-12-07

**HEAD**: 325a9f05f · **Baseline**: AUDIT_TOOLING_2026-12-05.md (456c9647a) · **Audited**: Debug Trust Boundary, Protocol & Registry, SDK Contract, Boot Handoff & Persistence, Install Detection · **Unchanged since baseline (skimmed)**: Tool CLIs

## Executive Summary

| Severity | Count | Findings |
|----------|-------|----------|
| CRITICAL | 0 | — |
| HIGH | 0 | — |
| MEDIUM | 0 | — |
| LOW | 1 | TOOL-2026-12-07-D4-01 |

The one new finding is a side effect of the #7751 fix.

Of the 12 findings of 2026-12-05, 11 are closed. Their fixes (#7744–#7748, #7750–#7755) were read at this commit and hold, except for the edge above in #7751. #7749 (`debug-cli.md` field lists and command grammar) is still open; the `craft` line there still omits `row <n>`, `at` and `bench`.

Nothing was run: no tests, engine or launcher. The suite rules allow cargo only to settle a claim, and the finding follows from the code. Test names cited by the skill were checked by search where a dimension was unchanged.

**Counts** (by grep): 217 console commands (207 direct registrations plus 10 `mcm.*`) and 90 inspectable components, both matching `docs/engine/debug-cli.md`.

## Findings

### TOOL-2026-12-07-D4-01: After one write over an unreadable shipped JSON file, `JsonUtil` refuses every later save of it that session
- **Severity**: LOW (needs a shipped file the engine cannot parse; a restart recovers)
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: player of a mod that ships such a file and writes it
- **Location**: `crates/scripting/src/json_util.rs` (`JsonUtilStore::file`, `JsonUtilStore::save`); `byroredux/src/mcm_files.rs` (`JsonFiles::read`)
- **Status**: NEW (introduced by 5e766dd86, the #7751 fix)
- **Description**: `JsonFile::errors` is set when the file is first opened and never cleared. With no profile copy yet, the open reads the mod's shipped file. If that does not parse, the first `save` is allowed (the bytes `files.read` returns still do not parse) and writes a valid profile copy. From then on `files.read` returns that copy, which parses, so the guard reads it as "mended since it was opened" and refuses.
- **Evidence**:
  ```rust
  if !file.errors.is_empty() && files.read(path).is_some_and(|bytes| json_fault(&bytes).is_none()) {
      log::warn!("JsonUtil: {path} not written: it did not load ({}), so its content is not in memory", file.errors);
      return false;
  }
  // ...
  Ok(()) => { file.doc.dirty = false; true }   // `errors` is left as it was
  ```
  The same guard also refuses the *first* write when the shipped file is valid JSON but not an object, although only the profile copy would be written.
- **Impact**: Values the mod sets after the first write stay in memory only. Each game save logs a warning and drops them; `Unload` with save requested returns false. The store survives cell loads (#7472), so this lasts until restart or a save load. How often real mods ship a file `serde_json` rejects (a byte-order mark, a comment, a trailing comma) was not measured.
- **Related**: #7751, #7592. `a_profile_file_that_does_not_read_is_never_replaced` covers only a broken profile copy (`JsonFiles::new(&[], ..)` has no shipped root).
- **Suggested Fix**: Base the guard on the profile copy only (a shipped file is never overwritten), or clear the block once a write succeeds. Add a case with a broken shipped file and two saves.

## Dimension notes

- **Debug Trust Boundary**: `crates/debug-server`, `crates/debug-protocol`, `debug_load.rs` and `atomic_file.rs` have no diff. The new or changed verbs (`inv.mods`, `inventory.status <form>`, `craft make … row`, `craft bench`, `achievement.has`, `workers.status`, `mat.set … hair`) take no client path; `craft bench` clamps its sample count and an unknown row matches nothing.
- **Protocol & Registry**: no request or response variant changed. The TUI console now shares `prepare_request` with the REPL, and `format_response` remains exhaustive.
- **SDK Contract**: #7744, #7745, #7770 and #6938 hold on reading. A suspected loss path (a script-function handle writing a second row beside a retained one) is not reachable: component writes require an entity shown to the callback (#4119), and every delivery that shows one binds its form first.
- **Boot Handoff & Persistence**: argv precedence (#7747), the launcher's read-only use of `boot.toml` (#7746), logger order (#7752) and profile naming (#7753) hold. The new `workers.*` settings and the `render.texture_streaming` switch-to-choice change go through the registry and `settings-io`'s baseline save.
- **Install Detection**: #7754 and #7755 hold.
- **Tool CLIs**: `tools/texture-upscale` unchanged since 2026-12-05.

## Noted, not filed

- The launcher reads one `boot.toml`, so only one game's imported mod list can follow Play. For a second game the importer says "Write to another path, or delete the file"; a profile at another path is never read by the launcher.
- A hand-written `[settings].path` in `boot.toml` is now carried into a launcher Play, while the launcher's Settings screen still edits the discovered default file.

## Stale skill text (`.claude/commands/audit-tooling/SKILL.md`)

Not edited. Both were noted on 2026-12-05 and remain.

- Dimension 2 says a wire `input.replay` can drive cell transitions and streaming steps; `input_actions/replay.rs` refuses them.
- Dimension 3 says only `math::Vec3` is used from core (`crates/sdk/src/content.rs` also uses `form_id::plugin_key`).

## Not checked

- `--preflight` content changes (`/audit-mods`), console lock order (`/audit-concurrency`), save schema (`/audit-save`).
- `JsonUtil` and JContainers natives: see SCR-2026-12-07-D7-01 and -02 from this run. VM-side non-finite values: SCR-2026-12-07-D2-02.
- Windows and macOS paths.

## Exposure Matrix

"—" means not applicable. "Not checked" means this audit did not verify it.

| Surface | Reachable by | Authenticated | Size-capped | Persistence atomic |
|---------|--------------|---------------|-------------|--------------------|
| Debug TCP port (loopback) | any local process (debug build, or opted-in release) | no | yes: 64 KiB request, 16 MB response, 64 queued, 8 clients | — |
| Console file outputs (`screenshot`, `depth.dump`, `tex.dump`) | same | no | not checked | no; confined to an output folder, new file only |
| Console state writes (`SetField`, `mcm.*`, `craft`, `mat.set`) | same | no | request frame only | saved state and profile files |
| Wire load requests (NIF, cell) | same | no | request frame; paths confined to startup roots | — |
| `boot.toml` | importer, CLI user (launcher reads only) | — | not checked | yes |
| `launcher-boot.toml` | launcher | — | not checked | yes |
| Settings file (`settings-io`) | player, launcher, engine | — | not checked | yes |
| Game profiles / `[roots]` | player, `byro-detect`, launcher | — | not checked | yes |
| Per-profile MCM and JsonUtil files | mods in play, player | — | JsonUtil 4 MiB | yes; unreadable files kept (see D4-01) |
| Extension component state | sandboxed guest | capability grants | 65,536 rows per package, retained rows counted | save schema: other audit |
| `byro-dbg input.replay <file>` | developer | — | yes (request limit) | — |
| `texture-upscale` outputs | developer, modder | — | not checked | textures yes |

Publish with `/audit-publish docs/audits/AUDIT_TOOLING_2026-12-07.md` (label `tech-debt`, or `scripting` for the finding).
