# #7601: MODS-D2-02: Unknown extender calls are dropped, and the report then says "every item is classified"

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

compatibility.rs analyze_pex_compatibility filter_maps unknown calls away; pex_catalog_calls counts only unknown Receiver calls; preflight.rs fills unclassified only from unmatched paths/INI keys, unreadable PEX and malformed_calls. But docs/data/extenders/xnvse.tsv and obse.tsv do list let/Let, eval, Ar_*, Sv_*, Call, ForEach, and obscript_source_calls reports them.

### Correction (this overrides the finding text below where they differ)

The claim that "every S3 construct (`let`, `eval`, arrays, UDFs) produce[s] nothing" is wrong. `docs/data/extenders/xnvse.tsv` catalogues `let`, `eval`, the `Ar_*` and `Sv_*` commands, `Call`, `ForEach` and `SetFunctionValue` (`obse.tsv` has `Let`, `ForEach`, `TestExpr`, `SetFunctionValue`), and `obscript_source_calls` matches them in any SCPT that has source text, so they print in the "extender catalog (LMC-SCR-005)" section and in JSON `catalog_calls` as not served. What is true: nothing ever files a finding under mechanism S3 (no S3 line in `calls[]` or the coverage count); those unserved catalog rows do not affect the final verdict or conformance rule 2; syntax with no command name (such as `:=` or `a[0]`) is not detected; a source-less (bytecode-only) script gets only the SDK decoder's short command list; and a command from an NVSE/OBSE plugin outside the catalogued families produces nothing. The Papyrus half (third-party static calls such as ConsoleUtil or PO3_SKSEFunctions dropped entirely) is as described.

## Finding

- **Severity**: MEDIUM
- **Re-rated**: the first pass rated this HIGH. It is a wrong statement in the pre-launch report or catalog; no special rule in `_audit-severity.md` raises that, so the decision tree gives MEDIUM.
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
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

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
