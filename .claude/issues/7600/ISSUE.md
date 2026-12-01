# #7600: MODS-D2-01: Extender call lines take their disposition from the SDK catalog, not from what the VM runs

Labels: medium, legacy-compat, bug, game:fnv, game:oblivion, game:skyrim, game:fo4

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

preflight.rs add_report maps PapyrusUtil/JContainers to S5 before testing disposition and everything not Unsupported to S4.covered; source_alias.rs classifies GetNVSE*/GetOBSEVersion Mapped and RegisterForMenu/Input.IsKeyPressed Unsupported, while fragment/input_events.rs, natives/game_utility.rs and natives/jcontainers.rs serve them. D3-06 re-derived from obscript_runtime.rs and its sole non-test attach call (attach.rs:446).

### Correction (this overrides the finding text below where they differ)

- The VM-side premise has an exception: the M47.3 ObScript VM does run two OBSE commands, `GetCellMusicType` (0x1617) and `SetCellMusicType` (0x19e5) (`crates/scripting/src/obscript_more/extras.rs`, `EXTRAS_COMMANDS`). The sentences "the ObScript VM runs no NVSE or OBSE command" in `extender_catalog.rs` and `docs/engine/extender-catalog.md` are stale on that point. It still has no handler for `GetNVSEVersion` / `GetOBSEVersion` or the load-order commands.
- `add_report` follows the catalog's own text: the S4.covered row says "A function with a Native or Mapped catalog entry runs", and PRD section 8 counts `Native` + `Mapped` as Extender API coverage. A fix has to change that row (and decide the metric), not only `preflight.rs`.
- MODS-D3-06 (the `served` predicate itself, filed as its own issue) is related but separate: reusing `served` for every call line, as suggested below, would not fix it.

## Finding

- **Severity**: MEDIUM
- **Re-rated**: the first pass rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification (audit)**: **Reproduced** on a real mod: McmRecorder's one preflight report lists `RegisterForMenu`, `UnregisterForMenu` and `IsKeyPressed` as `Unsupported` (D5) in `calls[]` and as `served: true` in `catalog_calls[]`. It also marks `solveStr`, `writeToFile`, `readFromDirectory` and `allKeysPArray` `Unsupported`, while the VM's JContainers table (`fragment/vm/natives/jcontainers.rs`) lists them (read in code, not run). The ObScript half (MODS-D3-06) is from code only.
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

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
