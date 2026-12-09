# #7994: TD6-2026-12-09-02: `ScriptRegistry` has no production registration, so the third leg of `attach_scpt_script` can never fire, and three docs still describe a registered spawner

Labels: low, scripting, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 6 Stubs and placeholders
- **Location**: `crates/scripting/src/registry.rs:60-110` (`ScriptRegistry::register`, `ScriptSpawnFn`), `byroredux/src/cell_loader/references/attach.rs:100-125, 446-475` (lookup and spawn leg), `byroredux/src/boot/world.rs:595-620` (empty resource), `docs/engine/scripting.md:2297-2299`
- **Status**: NEW (the demo registration was retired by closed #2191; the leftover empty path and the stale docs were not followed up)
- **Age**: #2191 retired the one entry; the empty registry is unchanged since
- **Effort**: small
- **Description**: `boot/world.rs` builds `ScriptRegistry::new()` and inserts it empty (the #2191 comment: "boot no longer seeds it"). `grep -rn "\.register(\"" crates byroredux` finds only `registry.rs`'s own unit tests; `papyrus_demo::register_spawners` no longer exists (`grep` finds comments only). So `registry.lookup(&script.editor_id)` in `attach.rs:458` always returns `None`, the `spawn_fn(world, entity)` call at `attach.rs:468` is never reached, and the `log::trace!` at 460 fires for every `SCPT` on every cell load. The M47.3 bytecode runtime and `attach_legacy_obscript_program` (the `translated` value) carry the whole load. The prose has not caught up: `docs/engine/scripting.md:2297` says "Today exactly **one** hand-written spawner is registered: `defaultRumbleOnActivate` (`register_spawners` in `papyrus_demo/mod.rs`)", the `attach.rs` doc at 106-113 says "~1 256 / 1 257 vanilla FO3 scripts unregistered ... ~5 R5-prototype scripts", and the `boot/world.rs:614` comment says the registry stays empty "until the M47.2 `SCTX` Obscript recognizer lands" (M47.2 and M47.3 have shipped).
- **Evidence**: `boot/world.rs:615-620` `let script_registry = ScriptRegistry::new(); ... insert_resource(script_registry);` with no `.register` between; `registry.rs:77 pub fn register` has only test callers.
- **Impact**: A resource, a lookup per script attach and a documented extension point that nothing uses; the docs tell a reader a spawner exists. Low risk: the miss path is correct and quiet.
- **Related**: #2191 (closed), TD3 (doc rot half of this finding), `byroredux/src/cell_loader/references/synth_child.rs:1045` (second comment that routes through the registry)
- **Suggested Fix**: Decide whether the editor-id spawner path is an extension point worth keeping (the mod-override story in `scripting.md:2294`). If yes, keep it and fix the three prose passages to say it ships empty. If no, delete `ScriptRegistry`, `ScriptSpawnFn`, the lookup leg in `attach_scpt_script` and the resource insert.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
