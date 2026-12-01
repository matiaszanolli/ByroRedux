# #7620: MODS-D3-05: Preflight answers version probes per mod root, the running VM answers per script source, so one mod gets different answers

Labels: medium, legacy-compat, bug, game:skyrim, game:fo4

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

preflight.rs scan_root folds every loose and paired-archive .pex of a root (shadowed copies and disabled roots included) into one RootScan, while probe_answer_for uses one ScriptSource and source_scripts filters source_of==index. extender-catalog.md section 7 documents both the per-source runtime split and that preflight reports ObScript levels before ObScript probes are served.

### Correction (this overrides the finding text below where they differ)

Item (a) of the "also reported as MODS-D2-04" part is not the same defect and is declared behaviour: `docs/engine/extender-catalog.md` section 7, "Not yet", says the ObScript families' probes are not served and "The preflight reports their levels already." The finding's suggested fix to print "probes not served on this game" would change that documented output; at most it is a wording improvement, so do not count it as part of this defect. Item (b) (merged sources, shadowed and disabled-root scripts) is the same defect. The side effect on principal-private data between the two halves of a mod is unconfirmed.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Handoffs (preflight -> VM)
- **Location**: `byroredux/src/preflight.rs:258-300,380-427,556-584` vs `byroredux/src/asset_provider/script.rs:138-190,1247-1282`; `crates/scripting/src/extender_catalog.rs:372-420`
- **Status**: NEW
- **Mechanism**: S4.covered / LMC-SCR-010, LMC-ID-012
- **Game**: Skyrim, Fallout 4
- **Confidence**: CONFIRMED from code
- **Description**: preflight merges a root's loose `.pex` and every paired archive into one `RootScan` and computes one answer. At run time a "source" is one `ScriptArchive`: the root's loose tier is one source and each of its archives another. `probe_answer_for` computes the call set from that one source. LMC-SCR-010 says each **mod** gets the answer; extender-catalog.md section 7 documents the per-source split.
- **Evidence**: a mod with `Mod.bsa` plus a loose patch script. An unserved first-release call only in the BSA: preflight prints "absent" for the root, while a probe from the loose script is answered from the loose call set alone and reports SKSE present (the reverse also happens). Preflight also keeps scripts that a higher root overrides, which `source_scripts` excludes (`source_of(path) == Some(index)`), and scans disabled roots (D3-07). The two halves of the mod also get two principals (`legacy_script_principal` of the root directory and of the archive file name).
- **Impact**: a mod that should disable itself half-runs, or the reverse, and preflight predicts the wrong answer.
- **Related**: PLAUSIBLE side effect: the provider lane's principal-private data would be split between the two halves; confirm which StorageUtil path a mixed loose/BSA mod takes.
- **Suggested Fix**: group script sources by owning root (LMC-ID-012) for both the probe call set and the principal, and have preflight apply the same override filter.

#### Same defect, also reported as MODS-D2-04: The printed version-probe answer is not the answer the runtime gives

- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:550-583,657-669`; `byroredux/src/asset_provider/script.rs:145-204`
- **Mechanism**: S4.covered, S4.uncovered
- **Game**: fnv, oblivion; skyrim, fo4
- **Status**: NEW (CONFIRMED)
- **Description**:
  - (a) `probe_line` runs for every family with calls, so FNV and Oblivion roots print `xnvse|obse|jip_ln … probes answer <level>`. `install_extender_probes` returns early for everything but Skyrim and FO4 ("other games' probes are ObScript commands, not served yet"). A root that calls only `IsModLoaded` (served) is told the newest xNVSE level.
  - (b) At runtime the answer is per script source (each loose root or archive separately) and only over scripts that resolve from that source (`source_scripts` filters `source_of == index`). Preflight merges a root's loose and archived scripts and includes copies shadowed by its own loose files, by a later root, or in a disabled root. `ExtenderProbes` says it computes "as the preflight computes them", which is not true. LMC-ID-012 requires "the scripts that actually run".
- **Impact**: A shadowed or never-loaded script can cap the preflight level, or a split loose/BSA mod can get two runtime levels where preflight shows one.
- **Suggested Fix**: Print "probes not served on this game" for ObScript families. Compute Papyrus answers through the same source and override resolution as the runtime.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
