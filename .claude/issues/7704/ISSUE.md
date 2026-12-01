# #7704 AI-4-06: `ForceFlee <CellID> <ObjectRefID>` ignores both arguments and is run as the no-argument form

**Labels**: low,ai,scripting,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: LOW
- **Dimension**: 4 (flee; silent misroute of a declined case)
- **Location**: `crates/scripting/src/obscript_more/actions.rs:121` (`force_flee(.., _args, ..)`), `byroredux/src/systems/flee.rs:89-118`
- **Status**: NEW (no issue; `docs/engine/game-loop.md:166` lists the command without the arguments)
- **Trigger**: FNV / FO3 / Oblivion scripts that call `ForceFlee <cell>` or `ForceFlee <cell>, <marker>` (GECK examples: `ForceFlee Vault101Exterior`, `ForceFlee Vault101Exterior, FFEU57Vault101Marker`). The GECK page: with a CellID the actor "will flee until it reaches the specified cell", with an ObjectRefID until it reaches that reference.
- **Description**: The handler discards `args`; the request carries nothing, and `flee_system` flees directly away from the nearest threat until out of detection range (or stays, with no threat). A scripted "run to the exit" flees from the wrong place, in the wrong direction, or not at all.
- **Evidence**: `fn force_flee(world, _fallout, _cmd, _args, ctx)`; `FleeRequest` is a unit struct (`obscript_more`, inserted as `super::FleeRequest`).
- **Impact**: scripted escape sequences degrade to "stands still" or a random-direction run. Narrow (only the argument forms).
- **Related**: AI-4-05, #5298 (receiver handling of the combat commands).
- **Suggested Fix**: carry the optional destination in `FleeRequest` and, when present, flee through `cached_walk_step` toward it (the cross-cell door route when it is another cell) regardless of a threat; keep the threat search for the bare form; or decline the argument forms with a named reason like the package runtimes.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
