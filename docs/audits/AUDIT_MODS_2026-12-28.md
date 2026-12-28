# Audit: Legacy Mod Support and Native Extension Host — 2026-12-28

**HEAD**: f73e48e36 · **Baseline**: docs/audits/AUDIT_MODS_2026-12-07.md (325a9f05f) · **Audited**: Dim 1 (activation, identity, roots, import), Dim 2 (preflight and catalog), Dim 3 (handoffs), Dim 4 (corpus and gates), Dim 5 (native extension host) · **Unchanged since baseline (skimmed)**: none

## Executive Summary

| Severity | Count |
|---|---|
| CRITICAL | 0 |
| HIGH | 1 |
| MEDIUM | 1 |
| LOW | 4 |

- **D1-01 is the one to act on.** Since `e7ae0d915`, a plugin past the game's slot limit is folded with unremapped FormIDs, where the load used to stop with an error.
- **Games and mods exercised**: no installed mod was loaded. `lmc-activation.sh` passed every leg on a freshly built debug binary, with real New Vegas masters (vanilla view) and the gate's synthetic mods. Everything else is code reading and unit tests. No finding has a runtime reproduction.
- All five dimensions changed since the baseline. This was a delta pass, not a re-audit of earlier findings.
- The three baseline findings have fixes that hold for the reported case (#7838, #7881, #7882). Two are incomplete: #7881 (open as #8055) and #7882 (D2-01).

**Tests run, all green**: `byroredux` bin filtered to `preflight mod_roots plugin_activation extensions::` (139 passed, 2 ignored); `--test load_order_cli` (3); `byroredux-plugin` filtered to `activation load_order_import mod_catalog` (45); `byroredux-mod-runtime` (82); `check-lmc-catalog.py` (72 mechanisms, 57 corpus mods) and its `--self-test`; `--self-test` of `lmc-conformance.py` and `lmc-fold-oracle.py`; `check-fnv-data-view.sh`; `lmc-activation.sh`.

## Findings

### MODS-2026-12-28-D1-01: A plugin past the slot ceiling is folded with its raw FormIDs instead of stopping the load
- **Severity**: HIGH
- **Dimension**: Mod Profile (the fold is also `/audit-esm` ground)
- **Location**: `byroredux/src/cell_loader/load_order.rs` (`allocate_global_slot`; the `None` arm that sets `remap = None`; the unconditional `merged.merge_from`)
- **Status**: NEW (introduced by `e7ae0d915`)
- **Mechanism**: T3.plugin / T3.necessity (LMC-ID-004) · **Game**: all
- **Description**: `allocate_global_slot` used to return an error when a slot space was full. It now returns `None`. The fold logs one warning, parses the plugin with no remap and merges it like any other. `EsmReader::remap_form_id` returns the raw value when there is no remap.
- **Evidence**: An overflow plugin's own records carry a mod index equal to its master count, so with one master they are `0x01xxxxxx`, the space of whatever plugin holds regular slot 1. Nothing between walk and merge skips a `None` slot; only `slot_owner` and `identity()` omit it, so these records have no owner and are missing from the saved identity.
- **Trigger**: more than 254 regular plugins (253 with medium masters), more than 4,096 light, more than 256 medium, or a medium master ordered after a regular plugin holds `0xFD`.
- **Impact**: Records of other plugins are silently replaced. The trigger is past the original games' limits, so it is uncommon, but the failure is wrong data rather than a refusal.
- **Related**: LMC-ID-004 (such a profile must load correctly), #6670.
- **Suggested Fix**: Until ID-004 gives these plugins an identity, restore the hard error, or leave the plugin and its dependents out of the fold with an attributed report line.

### MODS-2026-12-28-D2-01: Preflight classifies no archive entry, so packed content that has no effect reports as working
- **Severity**: MEDIUM
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `byroredux/src/preflight.rs` (the `bsa|ba2` arm; `scan_archive`; the `menus.unread` check in the loose-file arm)
- **Status**: NEW; leaves the #7882 fix covering loose files only
- **Mechanism**: A2 as the mask; U1, U3 and D5 path patterns · **Game**: all
- **Description**: A paired archive is classified once, as a file (A2, D1). `scan_archive` records entry names for the conflict list and never calls `classify_path` on them. Scripts are the exception (`root_scripts` reads archived `.pex`).
- **Evidence**: A root with `Mod.esp` and `Mod.bsa` holding `interface/bookmenu.swf` reports the archive under A2 D1, with no U1 line and no "never read" note. The same file loose is reported "not loaded" with the reason. No coverage gap says archive contents were skipped, so the closing verdict is not withheld.
- **Impact**: Many large mods, UI mods especially, ship packed. The user is not told that packed content will do nothing (LMC-DX-001, LMC-CLS-003).
- **Related**: #7882, #7613, #7603.
- **Suggested Fix**: Run opened archives' entries through `classify_path` and the menu check, or at least record a coverage gap.

### MODS-2026-12-28-D2-02: The T3 catalog reasons describe a ceiling and a failure that no longer exist
- **Severity**: LOW
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `assets/legacy_mod_compat/mechanisms.toml` (T3.plugin, T3.necessity); the generated table in `docs/prd/legacy-mod-compatibility.md`
- **Status**: NEW (same commit as D1-01)
- **Mechanism**: T3.plugin, T3.necessity · **Game**: all
- **Description**: The text gives 252 regular plugins, `0xFC` as the alias-owner range, and says the next plugin stops the fold with an error. The code allows 254, aliases use `0xFF`, and the load continues.
- **Impact**: Preflight's "why these are not D1" states a safe failure where D1-01 is silent corruption.
- **Suggested Fix**: Rewrite both reasons with the D1-01 decision and regenerate the PRD table.

### MODS-2026-12-28-D3-01: ObScript load-order queries fold plugin names with ASCII rules against Unicode-folded names
- **Severity**: LOW
- **Dimension**: Handoffs (load order to script VM)
- **Location**: `crates/sdk/src/virtual_legacy_index.rs` (its local `plugin_key`)
- **Status**: Regression of #7640 (introduced by `e7ae0d915`)
- **Mechanism**: S4 load-order queries (LMC-ID-009, -005) · **Game**: Oblivion, FO3, FNV
- **Description**: The local `plugin_key` uses `to_ascii_lowercase`, although its doc says it matches `byroredux_core::form_id::plugin_key`, which uses `to_lowercase`. The stored names are already Unicode-folded.
- **Impact**: For `Éclairage.esp`, `IsModLoaded` with the file's exact spelling answers false and `GetModIndex` answers 255. Non-ASCII names only; a cp1252 script source may already fail earlier in the lossy decode.
- **Suggested Fix**: Delete the local function, use the core one, add a non-ASCII test.

### MODS-2026-12-28-D3-02: A leveled list's chance-none global changed at runtime does not reach NPC spawn inventories
- **Severity**: LOW
- **Dimension**: Handoffs (script global to leveled-list consumer)
- **Location**: `byroredux/src/npc_spawn/equip.rs` (`&|_| None` in the carry-list expansion)
- **Status**: Residual of #7830 (stated as a known limit in its closing comment; no follow-up found)
- **Mechanism**: leveled lists, `LVLG` · **Game**: FNV confirmed
- **Description**: Containers, death items and script `AddItem` pass the live globals. NPC carry-list expansion passes none and reads the shipped value. The comment says there is no world there, but the callers of `build_npc_equip_state` do have one.
- **Impact**: A mod that toggles a list from a script changes container loot but not the inventory of NPCs spawned afterwards, with no log line. A plugin that only overrides the GLOB record works.
- **Suggested Fix**: Pass a global lookup into `build_npc_equip_state`. Check whether outfit and worn-gear picks need it too.

### MODS-2026-12-28-D5-01: An extension reads the wrong base for one aliased Oblivion creature skill
- **Severity**: LOW
- **Dimension**: Native Extension Host
- **Location**: `byroredux/src/extensions/capture.rs` (the actor-value projection); `ActorValues::iter` in `crates/core/src/ecs/components/actor_values.rs`
- **Status**: NEW (predates the delta; the alias landed in `278886579`)
- **Mechanism**: native host · **Game**: Oblivion creatures
- **Description**: For creature skill code 28 the alias takes `current` from one entry and `base` from another. `iter()` yields the `current` entry, and the projection derives `base` from it, while `set_base` writes the `base` entry.
- **Impact**: An extension reads a base that differs from `GetBaseActorValue` and does not see its own `SetBase`. Very narrow.
- **Suggested Fix**: Take the projected base from `get_base`, keeping modifiers and damage from `get`.

## Mechanism Matrix

| Mechanism | Game | Catalog disposition | Where it breaks / what proves it works |
|---|---|---|---|
| T3.plugin | all | D1 (unmeasured) | Breaks past the ceiling (D1-01); reason text stale (D2-02) |
| T3.necessity | all | D5 (target D2) | Disposition honest; reason stale (D2-02) |
| A1 loose files | all | D1 (unmeasured) | #7838 fix holds; `lmc-activation.sh` roots leg |
| A2 paired archives | all | D1 (unmeasured) | Pairing passes the gate; preflight does not look inside (D2-01) |
| U1 / U3 menu files | all but Starfield | D1 (unmeasured) | Loose files judged correctly; packed files not judged (D2-01) |
| R2 record merge (quest members, location keywords) | all with the record | D1 (unmeasured) | Wired into the fold; `list_merge` tests (26) |
| T10.outputs import `--write` | all | D1 (unmeasured) | #7881 fix holds; residual #8055 |
| Released placed references | all | not looked up | No break found; stale offsets are #8112 |
| Loose/archive content to idle worker, texture streaming, FO4 sit/sleep clips | FO4 / all | A1, A2 | Layered providers used (code reading) |
| Leveled lists (`LVLG`, creature template) | FNV, Oblivion | not looked up | Remapped and merged; runtime global: D3-02; marker script still unconsumed (#7937) |
| S4 load-order queries | Oblivion, FO3, FNV | S4 | Non-ASCII names fail (D3-01) |
| S5 profile data files | Skyrim, FO4 | D4 | Unreadable copies are not overwritten (code reading) |

## Host Matrix

| Property | State at HEAD |
|---|---|
| One delivery path | Verified |
| A trapped callback commits nothing | Verified |
| Two-stage commit | Verified |
| Save refusal and load preflight | Verified |

## Dimension 4: Conformance Corpus & Gates

No finding. Since the baseline: `lmc-activation.sh` now runs on a vanilla New Vegas view (#8110) and checks relative plugin order where it used to check indices (root positions are still exact); CI gained `check-fnv-data-view.sh`. The runner, catalog checker, oracle and corpus files did not change. `lmc-fold-conformance.sh` was not run. `lmc-profile-change-save.sh` does not use the vanilla view; whether loose mods affect it was not checked (`/audit-save`).

## Known-Open Register

- PRD phases #6669–#6676 under #6664: unbuilt work.
- #8055 (import ownership check ignores `[defaults].games_root`), #8112 (stale offsets on file replacement), #8089 (uncalled SDK adapters), #7937 (leveled creature marker script).

## Not checked

`--preflight` against a real mod; partial-form overlay correctness (`/audit-esm`); the alias-owner move to `0xFF` against existing saves (`/audit-save`); disabled-root handling, audio/video/UI openers and GMST consumers (no re-trace in this delta); unchanged host bodies (`dispatch.rs`, `persist.rs`, `legacy_compat.rs`).
