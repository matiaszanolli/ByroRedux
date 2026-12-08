**HEAD**: 325a9f05f · **Baseline**: docs/audits/AUDIT_STARFIELD_2026-10-31.md (HEAD 670f81917) · **Audited**: Dims 1, 2, 3, 4, 6 · **Unchanged since baseline (skimmed)**: Dim 5

# Starfield Compatibility Audit — 2026-12-07

This report is one leg of the 2026-12-07 comprehensive suite. One auditor ran every dimension in sequence, with no sub-agents, on the frozen worktree. The window is `670f81917..325a9f05f`.

## Executive Summary

Starfield is a first-class `GameKind`. NIF and BA2 are unchanged at 100.00% over 120,543 NIFs (re-measured). CDB materials now bind colour, normal, emissive, opacity, roughness, metalness and occlusion roles. Transmission, the slot-6 height map and emissive brightness stay parked. Walkable Cydonia was not re-verified, because no engine launch is allowed.

One real regression sits in the bring-up surface: **most clothed human NPCs are spawned without hands** (SF-2026-12-07-D4-01). It dates from the `BO64` biped-mask decode (#6778). The other three findings are about tests and status text.

Counts: **0 CRITICAL / 1 HIGH / 0 MEDIUM / 3 LOW**.

## Findings

### SF-2026-12-07-D4-01: Clothed Starfield humans lose their naked-hands mesh
- **Severity**: HIGH (visible content missing on most clothed human NPCs)
- **Dimension**: 4 (NPC spawn / biped masks)
- **Location**: `byroredux/src/npc_spawn/equip.rs:287-296` (`own_slots` fallback), `:487-493` (retain)
- **Status**: NEW. It started with 9405138e9 (#6778), which gave Starfield its first non-zero biped masks. 8b80f01e4 (per-addon skin slots, written for Fallout 4) kept the fallback that causes it.
- **Description**: Starfield's `HumanRace` skin ARMO `Skin_Naked` authors `BO64` = bit 3 (BODY) only. Its two addons are `AA_Naked_Body` (bit 3) and `AA_Naked_Hands` (bit 6). The hands addon's slots do not intersect the ARMO mask, so `own_slots` is 0 and the hands mesh takes the ARMO's mask, bit 3. Any outfit that occupies bit 3 then covers the hands mesh "entirely", and the retain drops it. Fallout 4's and Skyrim's skin ARMOs include the hand slots in their own mask, so they do not hit this.
- **Evidence**:
  ```rust
  let own_slots = addon_slots & biped_flags;           // 0x40 & 0x8 == 0
  ... authored_biped_mask: if own_slots != 0 { own_slots } else { biped_flags },   // 0x8
  ...
  None => armor.authored_biped_mask & !u64::from(armor.hidden_biped_mask) != 0,   // 0x8 & !0x8 == 0: dropped
  ```
  A probe over `Starfield.esm` through `parse_esm` and `resolve_armor_mesh_slots`:
  - `Hands_3rd_M.nif` / `Hands_3rd_F.nif`: addon `0x40`, resulting `authored_biped_mask` `0x8`.
  - Of 3,323 `HumanRace` NPC_ records with no worn-skin override, 1,932 wear a bit-3 piece. For **1,643** of those, nothing they wear claims a hand or glove slot (6 or 38) on the ARMO or any resolved addon. Examples: `Companion_SarahMorgan`, `Companion_SamCoe`, `Constellation_Noel`.
  - The sleeve NIFs of those outfits (`Outfit_Sarah_Sleeve_M`, `Outfit_Noel_Sleeves_M`, `Outfit_Miner_UtilitySuit_Sleeves_M_3rd`) name one cloth material each. `Hands_3rd_M.nif` carries `DefaultHandsM.mat`. So the sleeves do not supply the hands.
- **Limits of the evidence**: `build_npc_equip_state` is private to the binary, so the probe applied the quoted two-line rule itself. The count uses each record's own race, outfit and inventory at level 1, with no template resolution, so treat it as approximate. Nothing was rendered.
- **Impact**: floating sleeve cuffs with no hands on named companions and most civilians. The mesh stays in `restore_skin_paths`, so hands only return when the body piece is removed.
- **Related**: #6778, #3357, 8b80f01e4.
- **Suggested Fix**: give a skin addon its own slots whenever it declares any, and fold `displaced_mask` over the union of the skin ARMO mask and its addons' slots (so gloves on bit 6 still hide the hands). Add a Starfield fixture with a body-only ARMO mask and a hands addon, and re-run the Fallout 4 and Skyrim skin tests. Whether spacesuit gloves (bit 38) should hide the naked hands is a separate, unsourced question.

### SF-2026-12-07-D4-02: The Starfield EXPL / PROJ real-data pin is red since the ×70 lift
- **Severity**: LOW (the decode is correct; the test is stale)
- **Dimension**: 4 (ESM)
- **Location**: `crates/plugin/tests/parse_real_esm.rs`, `starfield_expl_enam_and_proj_prod_decode` (from line 347)
- **Status**: NEW. Broken by af26510e9 (#6777), which changed only `spatial_units.rs` and its unit tests.
- **Description**: The test still expects wire (metre) values. The parser now lifts explosion radii and projectile proximity to engine units.
- **Evidence**: run alone in release: `assertion left == right failed: fragGrenadeExplosion  left: (100.0, 245.0, 560.0)  right: (100.0, 3.5, 8.0)`. The projectile rows further down (`proximity` 250.0 and 2.0) are lifted too, so they fail next.
- **Impact**: the only real-data pin on Starfield's `ENAM` / `PROD` decode guards nothing past its first row.
- **Related**: #6679, #6777; same class as FNV-2026-12-07-04.
- **Suggested Fix**: expect the lifted values (×70) for the radii and proximity; leave damage and timer as they are.

### SF-2026-12-07-D4-03: The Starfield remap pass-through guard counts a warning that no longer exists
- **Severity**: LOW (vacuous test)
- **Dimension**: 4 (ESM FormID remap)
- **Location**: `crates/plugin/tests/starfield_remap_passthrough.rs:29-36`
- **Status**: NEW (the audit skill records it, but no issue was found for it). Since a1342ae19, which removed the warning under #7329.
- **Description**: The test counts log lines containing "names a master this plugin does not list". No source file emits that text. `remap_starfield` now resolves an unlisted ordinal to the plugin itself, silently.
- **Evidence**: `grep -rn "names a master this plugin does not list" --include='*.rs'` finds only the test.
- **Impact**: a decoder that feeds a non-FormID word to the remap (the #7096 class: 62,576 hits before the fixes) now rewrites it silently, and this test still passes.
- **Related**: #7096, #7098, #7118, #7119, #7120, #7329.
- **Suggested Fix**: have the remap expose a test-visible count of fall-to-self resolutions for regular-range top bytes and assert on that, or delete the test.

### SF-2026-12-07-D3-01: Starfield status text lags the material-maps work
- **Severity**: LOW (documentation)
- **Dimension**: 3 (CDB)
- **Location**: `docs/feature-matrix.md:375`; `.claude/commands/audit-starfield/SKILL.md` (Dim 3 "Phase-2 state", Dim 4 TXST sentence, Phase 3 summary and remaining-work chain)
- **Status**: NEW
- **Description**: The feature matrix still says "Starfield CDB material system ✓ Phase 1" (written 2026-06-02), although Phase 2 (#3398) and the material maps (#7419) have shipped. The skill still says slot 5 `_ao` is parked, `TX17` is unmodelled and occlusion is yet to be implemented. a1c54f0b9 (#7423) shipped all three and updated four other audit skills, not this one.
- **Impact**: the next auditor is told that a live role is parked.
- **Related**: #7421, #7422, #7423; CHAR-2026-12-07-D5-01 covers other stale rows of the same matrix.
- **Suggested Fix**: update the matrix row and the skill's four places.

## Dimension Summaries

- **Dim 1 (BA2 + corpus)**: changes are error context (#7131 / #7170 / #7176), DX10 mip-range reads and telemetry. `bsa --lib ba2` 48/48. `parse_rate_starfield_all_meshes`: **13/13 archives, 120,543 NIFs, 100.00% clean, 0 truncated, 0 failed**.
- **Dim 2 (BSGeometry)**: the only code change is the `geometries\` head check moving to `byroredux_core::paths::starts_with_root` (same predicate). `nif --lib bs_geometry` 72/72. `clear_root_transform` gained a `BSGeometry` arm, but `placement_replaces_model_root` excludes Starfield (declared unverified, scope).
- **Dim 3 (CDB)**:
  - The opacity, roughness / metalness and occlusion rules are decided in one place for both producers. A missing secondary texture collapses to handle 0, not the magenta fallback.
  - Occlusion: materials without it shade exactly as before (`max(min(ssao, 1), 0.2)`).
  - Index prefetch on the worker pool: the pool is registered in `App::new` before any provider is built, so discovery still prefetches. A lookup that beats the job builds through the same slot and gate.
  - `sfmaterial` 64 + 6 + 1; three `real_cdb.rs` gates run alone, all pass.
- **Dim 4 (ESM + bring-up)**:
  - `sf_smoke --tsv --recurse` is identical to `.claude/audit-baselines/sf-esm/Starfield.tsv` (non-comment rows).
  - `the_starfield_section_is_current` (decoded-sub-record table) passes.
  - Cydonia pack-ins: 370 REFRs, 12,372 children, 2,191 with own swaps, 0 on the default path.
  - Real-data pins: `BO64`, layered swaps, WTHS and AVIF pass; EXPL / PROJ fails (D4-02).
  - Bleedout (#6259): the declared engine choice is in place. Race comes from the Use-Traits terminal, the scheduler declares the new read, and an old untimed bleedout picks up a timer.
  - #6519 is fixed and stays fixed. #6555's blended-overlay rule keeps the stand-in wherever packed Havok is authored.
  - Findings D4-01 to D4-03.
- **Dim 5 (shader blocks)**: unchanged apart from a refactor commit (153f611a7). `shader::tests::starfield` 11/11.
- **Dim 6 (material flow)**: the derived legacy-mask pass is gated to FO3 / FNV, so it cannot overwrite a database Map. `hair_class` stays `Surface` for Starfield (scope). The binary's `asset_provider` / `material_translate` / `pkin` / `npc_spawn::tests` filters: 480 passed, 39 ignored.

## Checked and not filed

- **Naked body under a spacesuit**: the pre-baked path never consults `main_body_mask`, so a bit-35 suit does not displace the bit-3 skin. Only one `HumanRace` record wears a suit body with no clothing body, so this was not filed.
- **`DBG_DISABLE_AO`** now opens screen-space AO only; material occlusion still applies, while the nearby comment says "force AO fully open". Debug-view wording, left to `/audit-renderer`.
- **Already reported in this run**: PAR-D1-2026-12-07-01 (loose `.mat` quadratic walk), ESM-2026-12-07-D2-01 (OMOD offsets).
- **Existing, still open**: #5509 (soft blend modes), #1576 (model-less forms), #7223 (Cydonia frame rate; no performance gate was run), #7723.

## CRC32 Flag Table

Unchanged since the 2026-10-12 report: no behaviour change in `crates/nif/src/shader_flags.rs` or `crates/nif/src/blocks/shader/` in this window. The full 32-row derivation is in `AUDIT_STARFIELD_2026-09-11.md` / `-09-16.md`.

## Remaining-Work Chain

Per `starfield-esm-roadmap.md`, Phases 0 and 1 are done and Phases 2–4 were invalidated by the 99.9%-parity measurement.

1. **Materials**: the maps PRD (#7419) is shipped. Left: a live Cydonia render; decal settings, UV transform, address mode, shader route, flow, layer opacity mixing and collision material; a two-sided source; emissive brightness; transmission; a height-blend consumer for slot 6; `MaterialParamFloat` meanings; a subsurface-colour source; the inherited-glass coverage signal; the soft blend modes (#5509).
2. **Actors**: D4-01 first; then walk clips, the `.agx` reader and the NPC stat model (#4453).
3. **PDCL ahead of GBFM**, then exterior worldspace tiles, then space-cell / planet / GBFM records.

## Coverage Notes

- **Not run**: the engine, `--sf-smoke`, smoke scripts, performance gates, the full CDB `parse`, `starfield_material_property_reach` (parses every model), and two of the five `real_cdb.rs` gates.
- **Probes**: Python `-I` walks of `Starfield.esm`; a throwaway crate in the session scratchpad that called `parse_esm`, `resolve_armor_mesh_slots` and `Ba2Archive::extract`, built into the suite's shared target.
- **Shared-target hazard**: `cargo test -p byroredux-scripting --lib bleedout` ran a test, `audit_probe_is_essential_guard_under_quest_guards`, that is not in the clean worktree. It is a stale binary left by another auditor's temporary probe. The 12 repository tests passed; that one failure is not a Starfield result.

Suggest: `/audit-publish docs/audits/AUDIT_STARFIELD_2026-12-07.md` (label each finding `game:starfield` + `legacy-compat` plus its domain: D4-01 `character`, D4-02 / D4-03 `esm-plugin` + `test-gap`, D3-01 `doc-rot`).
