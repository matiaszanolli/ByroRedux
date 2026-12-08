**HEAD**: 325a9f05f · **Baseline**: `AUDIT_OBLIVION_2026-10-31.md` (HEAD `670f81917`, 2,374 commits ago) · **Audited**: Dims 1-5 (delta-scoped: Phase 1 corpus lane, pins, and Oblivion data checked against the code that consumes it) · **Unchanged since baseline (skimmed)**: none

# Oblivion (TES4) Compatibility Audit, 2026-12-07

Part of the 2026-12-07 comprehensive suite. Run solo and read-only on the frozen worktree. The engine was not launched, so nothing here was seen on a device.

## Executive Summary

**Corpus lane: green.** `oblivion_block_count_parity`, `no_block_sizes_drift_detector_has_zero_false_positives_on_real_corpus`, `parse_rate_oblivion` and `per_block_baseline_oblivion` all pass with `BYROREDUX_REQUIRE_GAME_DATA=1` (9,612 NIFs).

**Compatibility level.** NIF parsing, BSA v103 and the named ESM pins are all green. Both 10-31 findings are fixed: dialogue getters on Oblivion (#6554) and the cobweb / FX-sheet colliders (#6555, #6549).

**Headline.** Oblivion places most of its hostile actors as leveled-creature references, and the engine spawns none of them (8,005 placements). The FO3, FNV, Skyrim SE and FO4 masters place no leveled list directly, so the defect shows on Oblivion only.

| Severity | New | IDs |
|---|---|---|
| CRITICAL | 0 | |
| HIGH | 1 | OBL-D2-2026-12-07-01 |
| MEDIUM | 5 | OBL-D2-02, -03, -04, OBL-D4-01, OBL-D5-01 |
| LOW | 1 | OBL-D2-05 |

### Findings from this suite that also reach Oblivion (cited, not re-filed)

| ID | Oblivion evidence |
|---|---|
| FNV-2026-12-07-01 (death item never given to the corpse) | `parse_esm` on `Oblivion.esm`: 200 of 2,482 `NPC_` and 9 of 914 `CREA` author `INAM`; 91 direct NPC placements and 4 creature placements carry one. All 280 death-item leaf forms also have another source, so no item is lost outright. |
| FO3-D5-001 (a bed sleep restores no Health) | Same `finish_sleep` path. UESP *Oblivion:Health*: "Resting will restore health". Oblivion's pool regeneration covers only Fatigue and Magicka, so resting heals nothing. |
| FO3-D5-002 (`IsPCSleeping` stays 0 for a player-started sleep) | 11 `Oblivion.esm` scripts read `IsPCSleeping`, among them `VampireScript`, `MS02Script`, `MG04Script`, `MS05DreamworldAmuletScript`, `DarkExiledScript` and `RufioDieScript`. |
| PHYS-2026-12-07-01, CHAR-2026-12-07-D4-02, AI-2026-12-07-D4-01 | Already name Oblivion (NPC shields, chargen race, murder after two blows). |

NIFAL-2026-12-07-01 (name-based glass) does not reach Oblivion, per that report's own probe.

## Pins and guards run (all green)

| Area | Command | Result |
|---|---|---|
| Corpus lane | four `byroredux-nif` gates, release, `--ignored oblivion no_block_sizes` | 4 / 4 |
| BSA v103 | `bsa_real -- --ignored oblivion` | 2 / 2 |
| ESM | `parse_real_esm -- --ignored clas_oblivion_knight race_oblivion parse_rate_oblivion` | 4 / 4 |
| Plugin lib | `--lib oblivion`; `--ignored oblivion_children_inherit_their_parents_land` | 96; 1 |
| Scripting | vanilla quest scripts, quest-level dialogue gates, declined-INFO pin (`--ignored`) | 3 / 3 |
| MenuXml | `vanilla_corpus -- --ignored` | 5 / 5 |
| NIF real data | dark-map census, underwear skin flag | 2 / 2 |
| Bin | `parallax_alpha_gate oblivion placement_lod nif_light_spawn_gate race_body body_paths_kf_era creature_clip_candidates idle_paths falloff_exponent sunlight_dimmer` | 103 |
| Bin `--ignored` | `oblivion installed_default_idle_clips default_land_textures` filters | 22 / 22 |

## Dimension Findings

### Dim 1: NIF version handling and corpus integrity
No findings. The corpus lane is green and none of the commits in this dimension's paths changes an Oblivion version band. The skill's three-mesh deep trace was not repeated.

### Dim 2: BSA v103 and the ESM data slice

Counts below come from `parse_esm` on the vanilla masters (probe crate in the session scratchpad, built into the suite's audit target directory), with raw byte scans where the point is what the parser does not read.

#### HIGH

### OBL-D2-2026-12-07-01: A placed leveled-creature reference spawns nothing, so 8,005 Oblivion actor placements are missing
- **Severity**: HIGH
- **Dimension**: 2 (ESM data slice) into cell loading
- **Location**: `byroredux/src/cell_loader/references/mod.rs:648` (actor dispatch), `byroredux/src/cell_loader/references/synth_child.rs:593-613` (stat-miss arm), `crates/plugin/src/esm/records/index.rs:956-960` (`EsmIndex::actor`)
- **Status**: NEW. #386 (closed) concerned the miss count in the load log; #6075 (closed) concerned FO3/FNV `CREA` shells whose `TPLT` names a list.
- **Description**: Oblivion places an `ACRE` whose base is an `LVLC`. The reference loop asks `record_index.actor(base)`, which looks only in `npcs` and `creatures`. It then asks `index.statics`, which holds no leveled list. The reference falls into the stat-miss arm and becomes an invisible logical entity. No other spawn path resolves a leveled base: the one resolver of `leveled_creatures` on the spawn side is the template-chain walk in `crates/plugin/src/equip.rs`, which starts from an actor record. The only trace is the comment in `references/complete.rs:287-292`, which calls these misses common and points at the closed #386.
- **Evidence** (`Oblivion.esm`):

  | | count |
  |---|---:|
  | placed `NPC_` references | 2,190 |
  | placed `CREA` references | 1,473 |
  | placed `LVLC` references (all spawn nothing) | **8,005** (3,169 exterior) |
  | distinct placed `LVLC` bases | 442 |
  | `NPC_` / `CREA` bases reachable only through those lists | 328 / 212 |
  | interiors with an `LVLC` placement | 661 |
  | of those, with no directly placed actor at all | 402 |

  `vilverin02` has 1 direct actor and 10 leveled placements. The most placed lists are `LL1WildernessForest` (321), `LL2MythicEnemyLair100` (287) and `LL0WaterShallow75` (242). FO3, FNV, Skyrim SE and FO4 masters place **0** leveled lists directly.
- **Impact**: Most Oblivion dungeons and the wilderness have no monsters, bandits or marauders. A script `PlaceAtMe` of a leveled creature takes the same loader (`cell_loader/created.rs`) and also spawns nothing. Kill counts, loot and combat built on those actors never happen.
- **Related**: #6075, #396. FNV-2026-12-07-02 and FO4-2026-12-07-D4-01 (Chance None) matter here once the lists resolve.
- **Suggested Fix**: Where the actor lookup misses, resolve a base found in `leveled_creatures` / `leveled_npcs` through the existing leveled walk at the player's level (honouring Chance None), keep the reference's own FormID and placement, and keep the pick stable across cell reload and save. Pin it on one vanilla cell.

#### MEDIUM

### OBL-D2-2026-12-07-02: Sigil stones (`SGST`) never become items
- **Severity**: MEDIUM
- **Dimension**: 2
- **Location**: `crates/plugin/src/esm/records/dispatch_misc_stub.rs:294-298`
- **Status**: NEW. #966 (closed) added the stub and fixed the sibling `CLOT` / `SLGM` arms, which now enter `index.items`.
- **Description**: `SGST` is parsed as a name-only record into `sigil_stones` plus a static model. It is never inserted into `index.items`, which is what loot expansion, the inventory catalog and pickup all read. The `SLGM` arm directly below documents this exact failure for soul gems.
- **Evidence**: All 150 `SGST` records are absent from `items`. They are the only unresolved forms among the 45,223 actor-inventory, container and leveled-item entries (150 distinct, 300 uses), in six leveled lists. `SigilStoneScript` and `SigilStoneRandomSCRIPT` grant the gate reward with `player.additem LL2SigilStones100 1`.
- **Impact**: The script grant and container loot expand the list without consulting `items` (`add_items`, `expand_conditioned_loot`), so the entry is shown as `Item <FormID>`, category Unknown, with no value or weight, and cannot be dropped. Actor inventory expansion (`expand_leveled_form_id`) drops the stones, and a placed stone cannot be picked up.
- **Suggested Fix**: Decode `SGST` `DATA` (uses, value, weight) and insert an `ItemRecord`, as the `SLGM` arm does.

### OBL-D2-2026-12-07-03: `INGR` value and weight are never decoded, so every ingredient is worthless and weightless
- **Severity**: MEDIUM
- **Dimension**: 2 (shared decoder; also reaches Skyrim, FO3 and FNV. Owner `/audit-esm`)
- **Location**: `crates/plugin/src/esm/records/items.rs:1606-1630` (`parse_ingr`)
- **Status**: NEW
- **Description**: `parse_ingr` reads the common named fields and `EFID` only. It reads neither `DATA` nor `ENIT`, and `CommonItemFields` leaves `value` / `weight` to the per-record parser.
- **Evidence**: Through `parse_esm`, `value` and `weight` are 0 on all 173 Oblivion, 94 Skyrim SE, 1 FNV and 1 FO3 ingredients. The raw `Oblivion.esm` records author a non-zero value on 168 (up to 300) in the 8-byte `ENIT` and a non-zero weight on 167 (up to 5.0) in the 4-byte `DATA`.
- **Impact**: The inventory shows 0 value and 0 weight, theft of an ingredient is priced at the 1-gold floor, and Skyrim merchants see worthless stock.
- **Suggested Fix**: Add per-game `DATA` / `ENIT` arms (Oblivion and Fallout: `DATA` weight, `ENIT` value; Skyrim: `DATA` value then weight) with a real-data pin.

### OBL-D2-2026-12-07-04: The quest-item flag is read only for FO3/FNV, and no drop path checks it on any game
- **Severity**: MEDIUM
- **Dimension**: 2 into gameplay (`/audit-gameplay`)
- **Location**: `crates/plugin/src/esm/records/dispatch_items.rs:58`, `byroredux/src/inventory/actions.rs:290-315` (`drop_item`)
- **Status**: NEW
- **Description**: `quest_item` is set only when `game == Fallout3NV`, so it is false on every Oblivion item. `drop_item` checks only that the row is unequipped and the base can be picked up. The only consumers of the flag are the container deposit and barter filters.
- **Evidence**: `Oblivion.esm` sets record flag `0x400` (xEdit *Quest Item*) on 282 item records: 75 `MISC`, 57 `KEYM`, 48 `BOOK`, 34 `CLOT`, 33 `WEAP`, 23 `ARMO` and 12 others. UESP *Oblivion:Quest Items*: "A Quest Item cannot be dropped or sold".
- **Impact**: Quest keys, books and artifacts can be dropped or left in any container, which can strand a quest. FO3/FNV quest items are blocked from deposit but can still be dropped from the inventory menu.
- **Related**: `SetQuestObject` declines for lack of a reader (`docs/engine/scripting.md`).
- **Suggested Fix**: Read the flag on Oblivion (including the `CLOT` and `SLGM` arms, which bypass this dispatch) and make `drop_item` refuse quest items through the same restriction function the deposit uses.

#### LOW

### OBL-D2-2026-12-07-05: `CONT` `DATA` is read as weight then flags, but is authored as flags then weight on every game
- **Severity**: LOW
- **Dimension**: 2 (shared decoder, owner `/audit-esm`)
- **Location**: `crates/plugin/src/esm/records/container.rs:77` (`CONT_FLAG_RESPAWNS`), `:146-160`, and the tests at `:349-400`
- **Status**: NEW. The fix for #376 (closed) added the flags byte at the wrong offset.
- **Description**: xEdit and UESP give `u8` flags (bit `0x02` = Respawns) followed by `f32` weight. The parser reads the float at offset 0 and the byte at offset 4, and names the respawn bit `0x01`. Its comment says Oblivion's `DATA` is 4 bytes; all 873 are 5. The unit tests build their bytes in the same wrong order, so they pass.
- **Evidence**: Raw `Oblivion.esm`: 436 records are `02 00 00 00 00` (respawns, weight 0). Parsed: 447 containers have a non-zero (denormal or garbage) weight where 12 author one, and `flags` is `{0, 64, 66, 68}`, which are the top bytes of 2.0, 50.0 / 100.0 and 1000.0. FNV, FO3, Skyrim and FO4 bytes have the same shape.
- **Impact**: Container weight is wrong for the script form facts that read it, and no future respawn system can trust the flag. Nothing reads the flag today.
- **Suggested Fix**: Read flags at 0 and weight at 1, set the constant to `0x02`, and rebuild the test bytes from a vanilla record.

Other Dim 2 checks, no finding: BSA v103 sweep, TES4 `BOOK` / `LIGH` / `KEYM` values against raw bytes, the legacy `PKDT` / `PTDT` pin, and the declined-INFO pin. The furniture-marker change `35d5f4d65` (refs 19, 20, 22 no longer seats) was sourced from FO3/FNV `IDLE` records but also applies to Oblivion; Oblivion's own `IDLE` records select chair clips for 11-14 only, so it takes nothing away.

### Dim 3: Legacy-property rendering and NPC assembly
No new findings. The parallax alpha gate, body-path, tail / beast, race-skin, dark-map and cobweb-collider pins are green. OBL-D3-2026-10-31-01 is fixed. The skill's `APPLY_HILIGHT2` alpha-format census was not re-measured, and authored relief remains unseen on screen.

### Dim 4: Exterior and lighting data

#### MEDIUM

### OBL-D4-2026-12-07-01: An interior flagged Has Water with no `XCLW` renders dry, although the omitted height means 0.0
- **Severity**: MEDIUM
- **Dimension**: 4 (water data; mechanism `/audit-exterior`)
- **Location**: `byroredux/src/cell_loader/load.rs:648`, `byroredux/src/cell_loader/water.rs:119` (`interior_water_height`), the `CELL` walkers in `crates/plugin/src/esm/cell/` (the `DATA` Has Water bit is not kept)
- **Status**: NEW. Residual of #397 (closed, "flooded Ayleid ruins render dry").
- **Description**: The engine spawns interior water only from an authored, non-zero `XCLW`, and never reads `CELL.DATA` bit `0x02`. UESP *Oblivion Mod:Mod File Format/CELL* documents `XCLW` as "Water height (if not 0.00)", so a flooded cell whose surface is at 0 omits the sub-record. This is also why the `interior_water_height` table finds no Oblivion `XCLW` equal to 0.0.
- **Evidence**: 20 `Oblivion.esm` interiors set Has Water and omit `XCLW`; `parse_esm` gives `water_height = None` for all of them. Every one places references below z = 0: `UndertowCavern02` 106 of 121 (down to -456), `QuickwaterCave02` 102 of 113, also `BravilWizardsGrotto`, `ImperialSewerSystemSW`, `OblivionRD004SubmergedTower` and `Welke02`.
- **Impact**: Flooded passages are dry: no surface, swimming or underwater audio.
- **Suggested Fix**: Keep the Has Water bit on `CellData` and, for an Oblivion interior that sets it with no `XCLW`, use height 0.0. The zero-height filter for Skyrim / FO4 stays as it is.

Other Dim 4 checks, no finding: placement and tree LOD censuses, LTEX and default land textures, child-worldspace LAND inheritance, sunlight dimmer, the `__MAX_Default_Light` gate and falloff pins. `m-exteriors.sh` was not run (suite rule); #7800 (soak `audio_active_sounds`) is open.

### Dim 5: Gameplay and UI data slice

#### MEDIUM

### OBL-D5-2026-12-07-01: Oblivion conversations offer no topic list, and no open issue tracks it
- **Severity**: MEDIUM
- **Dimension**: 5 (dialogue)
- **Location**: `byroredux/src/systems/npc_dialogue.rs:128-131` (`npc_topic_quests`), `open_conversation` in the same file
- **Status**: NEW as a tracked item. The gap is declared in code, in `docs/engine/scripting.md` and in the audit skill, all pointing at #5350, which was closed with a documentation fix.
- **Description**: Every game but FO3/FNV takes its topics from quests that bind the NPC through aliases. Oblivion has no aliases, so the owned set is always empty. A conversation is the `GREETING` line followed by that line's `TCLT` choices, or by `GREETING` itself as the only entry. `AddTopic` declines.
- **Evidence**: `parse_esm`: of 3,184 `Topic` dialogues, 1,406 besides `GREETING` are never a `TCLT` target, so no path can offer them. The installed Oblivion dialogue document (added since the baseline, with five rows and scrolling) is fed only that reduced list.
- **Impact**: Rumors, directions and every quest step that is chosen as a topic are unreachable. This is the largest remaining gap in Oblivion quest play, ahead of the condition-function gaps listed under Open Work.
- **Suggested Fix**: Open a tracking issue: a saved known-topic set (`INFO.NAME` and `AddTopic`), every running quest as a candidate with the `INFO` conditions deciding the speaker, and a `topic_entry` arm returning `LinkOnly` for `TCLT`-only topics.

Other Dim 5 checks, no finding: quest-script execution, quest-level gates, the MenuXml corpus and the installed dialogue, item, message and rest documents.

## Regression Guard List (all held)

- Stride-drift family #1506-#1509: drift corpus green.
- #170 dual band, `NiTexturingProperty` `u32` count (#149), `MORPH_LEGACY_CUTOFF` (#1509), sizeless-recovery refusal (#3926): corpus green.
- BSA v103 sweep (#699, #5073): green.
- `parallax_alpha_gate_tests`: green. No BGSM / `.mat` path reaches Oblivion, so the Disney gate stays 0.
- #6554 (Oblivion VM getters), #6555 (blended sheets), #6477 (underwear skin), #5505 (child LAND): green.

## Open Work (not findings)

- Placed sound references: 5,938 `Oblivion.esm` references have a `SOUN` base and become silent logical entities (no sound emitter is built from a placement). This is unbuilt rather than broken, the feature matrix does not list it, and it is shared mechanism for `/audit-audio`.
- Condition functions: `GetDisposition` and `GetScriptVariable` remain the largest dialogue gates.
- Lockpicking is Story-Manager gated, so Oblivion locks open only with a key; Security is already listed as unfed in `docs/engine/skill-use.md`.
- Not live-checked in this run: Tamriel exterior, seating and package gates, combat and magic gates, the level-up menus.

Suggest: `/audit-publish docs/audits/AUDIT_OBLIVION_2026-12-07.md` (label `game:oblivion` + `legacy-compat`; add `gameplay` for D2-01, `esm-plugin` for D2-02 to D2-05, `inventory` for D2-02 to D2-04, `water` for D4-01, `dialogue` + `quests` for D5-01).
