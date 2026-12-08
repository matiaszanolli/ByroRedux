# Skyrim (SE + LE) Compatibility Audit — 2026-12-07

**HEAD**: 325a9f05f · **Baseline**: `docs/audits/AUDIT_SKYRIM_2026-11-23.md` (HEAD `e01ca71f0`, 833 commits ago) · **Audited**: Dim 1–5 (all had commits since the baseline) · **Unchanged since baseline (skimmed)**: none

Run context: one agent, frozen worktree, static analysis, targeted cargo tests, Skyrim real-data pins one at a time, byte walks of the SE masters and one probe crate for the voice and TRI parsers. No engine launch, no GPU. Scratch notes: `/tmp/audit/byro-1207/skyrim/dim_{1,2,3,5}.md`.

---

## Executive Summary

**Control bench.** Not re-run (needs the engine). ROADMAP's bench-of-record (`6805b264b`, 2026-12-01) has Whiterun BanneredMare at 6,675 entities, 67.6 FPS / 14.80 ms with TAA. ROADMAP already records it as 19% slower than the control build (R6a-regress-24), so that is not re-filed here.

**Data gates are green** and match the baseline numbers:

| Gate | Result |
|---|---|
| NIF corpus | SE 33,468 / 33,468 clean (8 archives), LE 22,466 / 22,466, 0 truncated, 0 failed |
| BSA | SE 23 archives / 172,961 entries, LE 9 / 132,755, all extracted, 0 errors; `.fuz` shape pin passes |
| Packed SSE skin indices | 19,606 weighted lanes, 0 changed by the importer |
| NIF skin / shader / tri-shape / tangent / alpha unit tests | 426 passed, 0 failed |
| Skyrim ESM pins | `parse_real_skyrim_esm`, BODT masks, WNAM skin census, Use Land Data children, MS01 Eltrys, hand-slot load order, Use Script template scripts: all pass |

**New findings: 1 HIGH, 1 LOW.** Both are in code that moves Skyrim actors and equipment, not in parsing or rendering.

| Severity | Count | IDs |
|---|---|---|
| HIGH | 1 | SK-D3-2026-12-07-01 |
| LOW | 1 | SK-D3-2026-12-07-02 |

**Skyrim reach of findings other audits in this run already filed** (not re-filed):
- FNV-2026-12-07-01 (death item `INAM` never given to the corpse) also hits Skyrim: 1,847 of 5,118 `Skyrim.esm` `NPC_` author `INAM`, and `death_item_form_id` has no reader.
- FNV-2026-12-07-02 (`LVLG` not decoded) also hits Skyrim: 65 of 3,075 `Skyrim.esm` `LVLI` author it.
- Skyrim-specific items already on file: AUD-2026-12-07-01, SCR-2026-12-07-D2-01, PHYS-2026-12-07-01, CHAR-2026-12-07-D4-02, UI-D6-2026-12-07-02, ECS-D1-01, ECS-D1-03.

**Baseline findings.** SK-D2-01 (#7408), SK-D4-01 (#7404), SK-D3-01 (#7405), SK-D3-02 (#7406), SK-D3-03 (#7407) and SK-D5-01 (#7409) have fixes in this window; their pins ran green where they are tests listed above.

---

## Findings

### SK-D3-2026-12-07-01: A script write on a still-disabled actor is thrown away at `Enable()`, or replaces its whole loadout and blocks saving
- **Severity**: HIGH
- **Dimension**: NPC equip (found through the Skyrim quest-actor path; the code is shared by every game)
- **Location**: `byroredux/src/npc_spawn/resumable/mod.rs:360-368` and `resumable/prebaked.rs:203-207` (build into the waiting root); `byroredux/src/cell_loader/reference_state.rs:330-500` (`capture`) and `:640-675` (`restore`); `crates/scripting/src/fragment/effects/inventory.rs` (`add_stack`)
- **Status**: NEW. The unload path dates from the identity stubs (#4327); the live-enable path is from `5bde9f0db` (#7465, closed).
- **Description**: A disabled actor is an identity-only root with a `FormIdComponent` and no `Inventory`. Scripts resolve it like any reference, and `add_stack` gives it an `Inventory::new()` holding only the added items. A scripted actor-value write likewise creates a bare `ActorValues`. Two things can then happen:
  1. **`Enable()` while the cell is loaded.** The actor build now fills that same root, and unconditionally `insert`s the record's `Inventory`, `ActorValues` and `SpellList` over it. The script's items and values are gone.
  2. **Cell unload before `Enable()`.** `capture` keeps a row for any identity-bearing entity that has an `Inventory`, so the stub parks the added items as the actor's complete inventory, with `equipment: None` and `weapon: None`. When the actor is later built, `stamp_quest_reference` calls `restore`, which replaces the authored inventory with the parked list, removes `EquippedWeapon`, and leaves the authored `EquipmentSlots` in place because the row has no equipment. Its `InventoryIndex` values now point at the wrong rows or past the end.
- **Evidence**: call path as above; no step between them merges or repairs. `crates/save/src/validate.rs` (`validate_equipment`) rejects an `EquipmentSlots` index outside its `Inventory`, and the save driver refuses the write when validation is non-empty. Traced in code, not reproduced in a running engine.
- **Trigger conditions**: a fragment or script `AddItem` (or actor-value write) on a reference that is still disabled. 1,390 of 10,504 `Skyrim.esm` `ACHR` are Initially Disabled. How many vanilla scripts write to one before enabling it was **not measured**.
- **Impact**: path 1 loses the script's items (a quest note or key the actor should carry). Path 2 strips the actor of its authored gear, and when the loadout had more equipped rows than the parked list, every save is refused while that actor is resident.
- **Related**: #7465, #4327, #5065.
- **Suggested Fix**: Treat what a stub collects as changes on top of the authored actor: apply the stub's items and values after the build's stamps, and have `capture` park a `PlacementContentWithheld` root's inventory as pending additions, never as a replacement. Pin both paths with one test each that ends in `validate_world`.

### SK-D3-2026-12-07-02: A held torch never flickers, although `Torch01` authors Flicker
- **Severity**: LOW
- **Dimension**: NPC equip (hand equipment, held torch)
- **Location**: `byroredux/src/held_torch.rs:199-219` (`torch_light`)
- **Status**: NEW (`b1756759e`)
- **Description**: `torch_light` builds the `LightSource` by hand and its doc says it is translated "as a placed light of the same record is". It is not: a placed light goes through `attach_esm_light` (`cell_loader/references/synth_child.rs`), which also calls `canonical_light_animation_flags` and `attach_light_flicker_if_needed`. The held light gets no `LightFlicker`.
- **Evidence**: all three carryable `Skyrim.esm` lights author the Flicker bit: `Torch01` `0001D4EC` flags `0x000B`, `Torch01Shadow` `00036343` `0x100B`, `SovngardeWarmLight` `000C82C7` `0x000B`. `canonical_light_animation_flags(Skyrim, 0x0B)` keeps `0x08`.
- **Impact**: the torch in the player's hand is a steady lamp while the same record placed in a sconce flickers.
- **Related**: #7482.
- **Suggested Fix**: attach the flicker through the shared helper (or call `attach_esm_light` and drop the hand-built copy), keeping the system's per-frame transform write for the position.

---

## Dimension notes

**Dim 1, packed geometry and SSE skin.** No findings. The window's geometry changes are gated away from Skyrim (`28b267fce` to BSVER 34, `0d3fe14b1` to the Fallout 4 sub-index arm). `42af0427c` (XYZ-Euler rotation keys, all games) carries its own Skyrim banner pin.

**Dim 2, shader types and materials.** No findings. `crates/nif/src/blocks/shader/` has no behaviour change. `d0be3dfaa` limits the environment-mask roughness ceiling to material kind 0, which removes the Skyrim type-1 reach the baseline noted under #6816. The new hair class bit (`654b75a9c`, bit 25) does not overlap the effect lighting-influence byte (16–23) or the Lambertian bit (24).

**Dim 3, equip and FaceGen.** The two findings above. Checked with no finding:
- Starting weapon and off-hand selection, and the two-hander displacing a shield, follow the hand rules.
- The per-addon skin drop (`8b80f01e4`): for `SkinNaked` the torso addon is dropped under body armor while hands and feet stay; `SkinDraugr`'s single body addon behaves as it did before.
- Voice curves through the real `LipClip::parse`: of 74,070 non-empty `.lip` payloads in `Skyrim - Voices_en0.bsa`, 73,118 parse. The other 952 are an 8-curve layout used only by dragon, hagraven and riekling voice types; those races author no head parts, so nothing visible is lost. Not filed (silent rejection is PAR-D2-2026-12-07-01).

**Dim 4, load order and cell load.** No Skyrim finding. No `QUST` or `LCTN` record in the ten SE plugins sets the partial-form flag, so the ungated overlay from `2831d317a` does not run on vanilla Skyrim. The merged-order fold conformance dump was not re-run (it needs its script harness and an engine-profile build).

**Dim 5, archives and corpus.** No findings. Gate numbers are in the summary.

---

## Shader-Type Coverage Matrix

Parse arms are unchanged since the baseline; render status is carried from it.

| Type | Name | Arm | Parse | Import | Render |
|---|---|---|---|---|---|
| 0 | Default | None | yes | kind 0 | generic lit |
| 1 | Environment Map | EnvironmentMap | yes | yes | explicit environment; mask ceiling no longer applies (`d0be3dfaa`) |
| 2 | Glow | None | yes | slot 2 glow | generic + emissive |
| 3 | Parallax | None | yes | slot 3 height | carried |
| 4 | Face Tint | None | yes | slot 3 detail | carried |
| 5 | Skin Tint | SkinTint | yes | yes | carried |
| 6 | Hair Tint | HairTint | yes | yes, now classed as hair | surface lobe (hair PRD open phases) |
| 7 | Parallax Occ | ParallaxOcc | yes | yes | carried |
| 8–10, 12, 13, 15, 17–20 | landscape / LOD / snow / tree / cloud / dismember | None | yes | yes | generic |
| 11 | MultiLayer Parallax | MultiLayerParallax | yes | slot 6 inner layer | yes |
| 14 | Sparkle Snow | SparkleSnow | yes | yes | carried |
| 16 | Eye Envmap | EyeEnvmap | yes | yes | yes |

## Cell-Load Regression Status

| Check | Result |
|---|---|
| TES5 cells through the unified walker | `parse_real_skyrim_esm` passes |
| Use Land Data children | pin passes |
| Whiterun BanneredMare entities / FPS | not re-run; bench-of-record 6,675 entities, 67.6 FPS (`6805b264b`) |

---

Publish with: `/audit-publish docs/audits/AUDIT_SKYRIM_2026-12-07.md` (labels `game:skyrim` + `legacy-compat`; SK-D3-2026-12-07-01 also `gameplay` + `save-load` + `scripting` and affects every game; SK-D3-2026-12-07-02 also `gameplay`).
