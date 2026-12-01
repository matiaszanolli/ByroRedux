# #7647: MODS-D4-09: Runner harness gaps: unvalidated drafts can pass rule 3, setup problems score as engine failures, results carry no provenance

Labels: low, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

HEAD run_scenario accepts step=[] and ignores byro-dbg's exit status (both reproduced); main records start() setup errors as fail, leaves the preflight TimeoutExpired uncaught and exits 0 when all are blocked. The work dir does keep the engine path (activate.cmd, stdout) and catalog_version (preflight.json).

### Correction (this overrides the finding text below where they differ)

**Correction to (e).** Provenance is not wholly absent: the run prints the engine path and corpus directory, `activate.cmd` in each mod's work directory records the engine binary and arguments, and `preflight.json` carries `catalog_version`. What is true is that `results.json` itself carries none of this, and no engine commit, corpus file or flags are recorded anywhere. (a)-(d) hold as written.

## Finding

- **Severity**: LOW
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-conformance.py:374-379`, `:394-415`, `:620-630`, `:700-701`, `:763-774`
- **Status**: NEW
- **Description**: (a) `--corpus` takes any file and C14 is not applied at run time: `[mod.scenario]` with `step = []` returns `(True, "0 step(s) passed")`. (b) byro-dbg's exit status is ignored and `expect` is matched against stdout+stderr, so an `Error:` reply that quotes the text passes (synthetic: expect `Arghus3DNPC` against `Error: no entity named 'Arghus3DNPC'` passes). `script.exec` answers `ran (...)` even when the VM stops with only a log warning (`byroredux/src/commands/script_var.rs:92-93`) and the runner never reads the engine log. The shipped 3DNPC scenario follows its `ran (` steps with state checks and quotes the `find` name in double quotes, so it is not affected; this is latent for new scenarios. (c) `--headless` without `xvfb-run`, or a host with no Vulkan device, records rules 3/4 as `fail` instead of skipped; the preflight `TimeoutExpired` is uncaught. (d) With every target `blocked`, the run exits 0 (also under `--gate`) although nothing was measured. (e) `results.json` records no engine path or commit, corpus file, catalog version or flags, and `find_binary` takes any existing `target/release` binary over a newer debug one, so a published number cannot be traced to a run.
- **Suggested Fix**: validate scenarios at load, require byro-dbg exit 0 and no `Error:` line, make host setup problems skip, exit 77 when nothing was scored, and stamp results with provenance.
- **Mechanism**: all. **Game**: FNV, Skyrim SE
- **Confidence**: high

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
