# #7621: MODS-D3-06: Preflight counts NVSE/OBSE load-order commands as served, but the ObScript VM runs none of them and the only other lane rejects ordinary scripts

Labels: medium, legacy-compat, bug, game:fnv, game:oblivion

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

At HEAD, re-derived from `obscript_runtime.rs` and its only non-test attach call (`cell_loader/references/attach.rs`). Read, not run.

### Correction (this overrides the finding text below where they differ)

"Execution exists only in the legacy lane" applies to the load-order commands. The M47.3 ObScript VM does run two other OBSE commands, `GetCellMusicType` and `SetCellMusicType` (`crates/scripting/src/obscript_more/extras.rs`, `EXTRAS_COMMANDS`), so the sentence "the ObScript VM runs no NVSE or OBSE command" quoted below is itself stale on that point.

## Finding

- **Severity**: MEDIUM
- **Split**: the report folded this into MODS-D2-01. The pre-filing check showed it needs its own fix, so it is filed separately.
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

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
