# Audit: Legacy Mod Support and Native Extension Host — 2026-12-07

**HEAD**: 325a9f05f · **Baseline**: docs/audits/AUDIT_MODS_2026-11-30.md · **Audited**: Dim 1 (activation, identity, roots, import), Dim 2 (preflight and catalog), Dim 3 (handoffs), Dim 4 (corpus and gates), Dim 5 (native extension host) · **Unchanged since baseline (skimmed)**: none

## Executive Summary

| Severity | Count |
|---|---|
| CRITICAL | 0 |
| HIGH | 0 |
| MEDIUM | 1 |
| LOW | 2 |

- **Games and mods exercised**: none. No engine was run and no installed mod was loaded. Every dimension was checked by reading code and by targeted tests.
- The baseline's findings were filed and closed before this run, and all five dimensions changed since `12831ea37`. This pass looked at those changes. It was not a re-audit of all 63 earlier findings.
- One MEDIUM was introduced by a baseline fix (`ce4492fc2`, #7638). The two LOWs are parts of closed issues (#7597, #7613) that were left undone and have no follow-up.
- Against the baseline catalog, dispositions only moved down or gained D5 rows. `T4.necessity` went to D5 and back to D2 inside the window (#7615, #7731), so its net value is unchanged. No row is marked `measured`.

**Tests run, all green**: `byroredux` bin filtered to `preflight mod_roots plugin_activation load_order_import extensions::` (142 passed, 2 ignored); `byroredux-plugin` filtered to `activation load_order_import mod_catalog` (45) and `precombine staleness a_rebake` (11); `byroredux-mod-runtime` (82); `byroredux --test load_order_cli` (2); `check-lmc-catalog.py` (72 mechanisms, 57 corpus mods) and its `--self-test`; `--self-test` of `lmc-conformance.py` and `lmc-fold-oracle.py`. The two LMC smoke scripts were read, not run.

## Mechanism Matrix

| Mechanism | Game | Catalog disposition | Where it breaks / what proves it works |
|---|---|---|---|
| A1 loose files (mod roots) | all | D1 (unmeasured) | Breaks when a mod root ships the base master (D1-01) |
| A2 paired archives | all | D1 (unmeasured) | Pairing over the merged enabled roots, unit tests |
| A3 archive list order | all | D5 | Downgraded; no claim |
| T10.outputs load-order import | all | D1 (unmeasured) | `load_order_cli` tests; wrong-game `--write` not refused without `--game` (D1-02) |
| T4.necessity precombine repair | fo4 | D2 | Staleness set by the fold, read through `active_*` accessors; 11 tests |
| S5 PapyrusUtil / JContainers | skyrim | D4 | Shipped JSON read over mod roots, broken profile copy refuses writes; input bounds are SCR-2026-12-07-D7-01/02 |
| U1 / U3 / U5 menu and font files | all but Starfield (D5) | D1 (unmeasured) | A replacement the engine never opens is not named (D2-01) |

## Host Matrix

| Property | State at HEAD |
|---|---|
| One delivery path | Verified |
| A trapped callback commits nothing | Verified |
| Two-stage commit (all command groups staged, then committed) | Verified |
| Save refusal and load preflight | Verified |
| Session replacement discards queues and runtime subscriptions | Verified |
| World contract version | `byro:mod-host@0.2.0`; a `^0.1` manifest is refused (#6938) |

## Findings

### MODS-2026-12-07-D1-01: A mod root that ships the base master takes Data's place, and Data's loose files leave the session
- **Severity**: MEDIUM
- **Dimension**: Mod Profile — Activation, Identity, Roots & Import
- **Location**: `byroredux/src/plugin_activation.rs:169-174`, with `byroredux/src/mod_roots.rs` (`discover`, `resolve_plugin`)
- **Status**: NEW (introduced by `ce4492fc2`, the #7638 fix)
- **Mechanism**: A1 (LMC-ID-012)
- **Game**: all
- **Description**: The unmanaged root is now the directory of the activated base master. A profile from an import or a boot request names plugins by file name, and `resolve_plugin` takes the highest-priority root that has that name. If a mod root holds a file named like the base master, that root's copy is activated and the root becomes "unmanaged". The real Data directory is then not a root at all.
- **Evidence** (static trace, not reproduced):
  1. `--boot` gives bare `--master FalloutNV.esm ...` and `--mod-root R1 R2`; `--game` appends `--esm <Data>/FalloutNV.esm`.
  2. `data_hint` is Data, so the roots are `[Data, R1, R2]` and `FalloutNV.esm` resolves to `R1/FalloutNV.esm`.
  3. `report.order.first()` is in R1, so `discover(R1, [R1, R2])` runs. R1 is reported "left out (it is one root)" and becomes the unmanaged, lowest-priority entry.
  4. `loose_root_paths` yields R1 and R2 only, and `--loose-root` replaces the Data fallback.

  Before `ce4492fc2` the unmanaged directory in this case was Data. The new test `hoisted_base_master_supplies_the_unmanaged_loose_root` covers only a path-qualified base master.
- **Impact**: Every loose file in the real Data directory stops loading, and so do loose strings and JSON looked up there. R1's priority also drops to the bottom. The trigger is narrow (a root carrying the base master itself; a root with only DLC or update masters does not trigger it).
- **Related**: #7638, #7590
- **Suggested Fix**: Keep `data_hint` as the unmanaged directory when it holds a plugin with the base master's name and the activated copy lies in a given mod root. Add that case to `load_order_cli.rs`.

### MODS-2026-12-07-D1-02: `--import-load-order --write` still writes one game's mods into another game's request when no `--game` is typed
- **Severity**: LOW
- **Dimension**: Mod Profile — Activation, Identity, Roots & Import
- **Location**: `byroredux/src/load_order_import.rs` (`run`, `write_request`); `crates/boot-request/src/lib.rs` (`other_install`)
- **Status**: Residual of #7597 (the closing comment states this case was left as before; no follow-up issue)
- **Mechanism**: T10.outputs
- **Game**: all
- **Description**: The command accepts `--esm <base master path>` in place of `--game`, and its own error text offers that. With no typed `--game`, `game_key` is `None`, and `other_install` takes any profile-style request as matching.
- **Evidence**: `let key = game_key?.trim();` returns "same install" for `None`. `run` has already read the game from the base master header, but does not compare it with the stored profile key.
- **Impact**: `[mods]` for this game lands beside another game's `[game]` and `[action]`. Booting that file is refused, and the launcher's Play for the stored game carries the wrong `[mods]`, because its own check compares only the profile key.
- **Related**: #7597, #7746
- **Suggested Fix**: When writing into an existing profile request, require `--game`, or resolve the stored profile's Data directory and compare it with `data_dir`.

### MODS-2026-12-07-D2-01: Preflight does not say when a menu or font replacement is one the engine never reads
- **Severity**: LOW
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs` (`report_lines`, `explained_mechanisms`); `assets/legacy_mod_compat/mechanisms.toml` (U1, U3, U5)
- **Status**: Residual of #7613 (closed with this part not done; its last comment says no follow-up was filed)
- **Mechanism**: U1, U3, U5
- **Game**: skyrim, fo4 (U1, U5); oblivion, fo3, fnv (U3)
- **Description**: The catalog reasons now state the limit: only menus the engine opens run a replacement, U3 says an unopened menu XML "gets no diagnostic yet", and FO4 text-field font classes are unmapped. Preflight does not check a file against the menu registry, and it prints catalog reasons only for rows that are not D1.
- **Evidence**: `explained_mechanisms` filters on `disposition_for(game) != "D1"`. A `menus/**/*.xml` or `interface/**/*.swf` file for an unopened menu prints as `D1 (unmeasured)` with no further line.
- **Impact**: A user cannot learn from preflight that an installed UI mod will have no effect. The "unmeasured" label (#7632) and the catalog text reduce this from the MEDIUM of the original finding.
- **Related**: #7613, #7042, #6668
- **Suggested Fix**: Check each classified menu file against the menu documents and surfaces the engine opens, and list the others under "not loaded" as preflight already does for unpaired archives.

## Known-Open Register

| Item | State |
|---|---|
| LMC phases (#6669-#6676 under #6664) | Open; unbuilt phases are not findings |
| Skyrim `<stem> - Textures.bsa` pairing | Declared verify item; preflight reports the archive as not loaded |
| PapyrusUtil / JContainers calls | Unmeasured by preflight; `JValue.evalLua*` prints under S5 D4 (noted on #7600) |
| Materials, `.tri`, Starfield geometry patterns | Unclassified (#7605) |
| Conformance runner and the engine log | The runner does not read it (noted on #7647) |
| `GetNthModName` | Not served (#7621) |
| Extender and DLL binaries | Never loaded, by decision (LMC-NG-001) |
| #7751, #6938 | Fixed at HEAD (`5e766dd86`, `eb99ff9c6`); the `audit-mods` skill still lists them as open |
| Extension `bind_entity` cost | Not filed: it clones component state and retained rows for each bound event. The code predates the baseline, though retained rows now accumulate during play. Cost unmeasured and no package ships |

**Reported by other audits in this run, not repeated here**: SCR-2026-12-07-D7-01, D7-02, D6-01 (reader bounds); TOOL-2026-12-07-D4-01 (JsonUtil after an unreadable shipped file); ESM-2026-12-07-D5-01 (same-named mod interiors); SAVE-2026-12-07-D5-01, D5-02 (load-order values across save and load).

## Next Step

`/audit-publish docs/audits/AUDIT_MODS_2026-12-07.md` (label `legacy-compat`).
