# #7624: MODS-D3-09: Catalog row S4.uncovered claims attributed diagnostics, but the VM's stop warning names no mod and its load-time declines are logged only at trace level

Labels: medium, legacy-compat, bug, game:skyrim, game:fo4, game:starfield

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

interp.rs's stop warning prints only script, function, FormID and reason; reference, alias and quest VM declines in asset_provider/script.rs are log::trace!; catalog S4.uncovered says each call produces an attributed diagnostic. #6672 has the open LMC-SCR-003 line for the attribution itself, and papyrus_provider/ir.rs does print a script owner in one warning.

### Correction (this overrides the finding text below where they differ)

Scope: the missing attribution itself (a diagnostic naming the mod, script, function and line) is already an open checklist line, LMC-SCR-003, in #6672. This issue covers the rest: catalog row `S4.uncovered` states that attributed diagnostics exist today, and reference, alias and quest scripts the VM declines at attach are reported only with `log::trace!`, which LMC-SCR-003's "Silence is forbidden" rules out. The evidence sentence is also too broad: besides the mod-event "has no principal" case, `crates/scripting/src/papyrus_provider/ir.rs` (`drop_entity_bound_continuations`) prints "Script owner: <principal>" when it drops a continuation after a load. No VM stop or decline diagnostic prints one.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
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

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
