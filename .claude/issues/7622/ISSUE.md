# #7622: MODS-D3-07: Preflight names a disabled root's files as the winner of asset conflicts

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

preflight::run calls scan_root for every non-unmanaged root with no `disabled` gate, loose files are pushed into `sources`, and conflict_lines picks by (loose, root position); loose_root_paths drops the disabled root at runtime and plugins::root_lines skips it. D2-05 is the same defect.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: **Reproduced** in the release engine: one report disables root `rootb`, says its loose files leave the session, then prints `textures/probe/same.dds: rootb (loose) over roota (loose)`.
- **Dimension**: Handoffs (disabled roots, LMC-ID-011)
- **Location**: `byroredux/src/preflight.rs:239-261,340-347,461-481`
- **Status**: NEW
- **Mechanism**: A1 / T10.vfs
- **Game**: all
- **Confidence**: CONFIRMED from code
- **Description**: `run` calls `scan_root` for every managed root, disabled ones included; it pushes their loose files into `sources`, and `conflict_lines` picks the winner by `(loose, root position)` without looking at `ModRoot::disabled`. The runtime leaves a disabled root out of `--loose-root`. `plugins::root_lines`, printed earlier in the same output, correctly skips it.
- **Evidence**: root A (enabled) and a later root B (missing master, disabled) both ship `textures/x.dds`. The conflict line reads "B (loose) over A (loose)"; the engine serves A's. The same section also awards winners to loose paths no runtime consumer indexes (`skse/`, `trees/`, `strings/`; see D3-01..03).
- **Impact**: the report's shadow attribution (LMC-DX-005) names a file that is not in the session.
- **Related**: `/audit-mods` Dim 2 (preflight honesty) may report the same; merge.
- **Suggested Fix**: do not push a disabled root's files into `sources` (keep classifying them, labelled disabled).
- **To confirm**: a `preflight_tests` fixture with the two roots above.

#### Same defect, also reported as MODS-D2-05: A disabled root's files and scripts are counted, and its loose files are named as conflict winners

- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs:240-258,321-334,457-477`
- **Mechanism**: A1 (and every mechanism counted from the root)
- **Game**: all
- **Status**: NEW (CONFIRMED)
- **Description**: `run` calls `scan_root` for disabled roots with no gate. Their loose assets are pushed into `sources`, and `conflict_lines` picks the highest root position among loose sources without checking `roots[i].disabled`. A disabled later root therefore reads "X (loose) over Y", although `loose_root_paths` removed X from the session (LMC-ID-011). Its files also add to D1 coverage, and its calls and probe answers are listed. The only sign is ", disabled" on the root header line.
- **Impact**: The report names the wrong winner for exactly the profiles it exists to diagnose.
- **Suggested Fix**: Keep a disabled root's items out of `sources` and coverage, and list them as not loaded. Extend `an_asset_conflict_names_the_source_that_wins` with a disabled root.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
