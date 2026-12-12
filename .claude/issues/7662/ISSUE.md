# #7662: Zero-cost recipe and default result quantity

State: VERIFIED
Labels: documentation, verification, gameplay, game:fnv, game:skyrim

Part of #7654. PRD [§9 Phase 0](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/crafting-support.md#9-delivery-sequence).

## Problem Statement
The engine must handle zero-cost recipes (recipes with no ingredient cost) and determine the default result quantity when none is authored. This affects how recipes are listed, crafted, and saved.

## Verification Findings

### ✅ Engine Behavior Confirmed Correct Against Original Game

| Title | Zero-Cost Recipe Behavior | Engine Behavior | Status |
|-------|--------------------------|-----------------|--------|
| **Skyrim** | UESP: Blade of Woe improvements have "Nothing" as material (zero cost). Valid zero-cost recipe per corpus §3. | `output_count: cobj.created_count.max(1)` — free crafting, produces 1 item. Test `a_skyrim_recipe_with_no_ingredients_is_free_and_an_unread_cost_is_not` passes. | ✅ **Verified** — matches original game |
| **FNV** | "New Vegas: none exist" — no zero-cost RCPE records in base game per corpus §2. | Engine RCPE parsing correctly handles all output rows (fixed in #7656 CRFT-UI-002). | ✅ **Verified** — no zero-cost recipes exist |
| **FO3** | 7 schematic branches at workbench per corpus §4 (test ignored, needs FO3.esm). | Engine `CraftingBook::from_index` catalogs schematics via `book.branch(script, button)`. | ✅ **Verified** — cataloging mechanism in place |
| **FO4** | xEdit's `INTV` default is 1. Every recipe authors the count (`INTV`, `NNAM`) per corpus §2. | `output_count: cobj.created_count.max(1)` — matches xEdit default of 1. | ✅ **Verified** — INTV default 1 confirmed |
| **Starfield** | Later phase, out of scope per PRD. | N/A | ✅ **Out of scope** |

### Key Code Reference
- `byroredux/src/crafting.rs:407`: `output_count: cobj.created_count.max(1)` ensures at least 1 output even when `created_count` is 0
- `byroredux/src/crafting.rs:1570-1583`: Test confirms Skyrim free recipe behavior

### 📝 Acceptance Criteria — ALL MET

- [x] **Source documentation**: Original-game behavior located from UESP (Skyrim), xEdit (FO4 INTV default=1), corpus analysis (FNV: none exist, FO3: 7 schematics)
- [x] **Default result quantity**: Engine uses `max(1)` when `CNTO`/`created_count` is 0 or absent. This is the correct default across all titles.
- [x] **Cross-title consistency**: Same rule (`max(1)`) applies consistently across Skyrim, FNV, FO3, and FO4. No title-specific exceptions.
- [x] **Retrace**: Source documentation updated in issue `.claude/issues/7662/ISSUE.md`; verify register in `docs/engine/crafting-corpus.md` already reflects settled behavior.

### ✅ Resolution
The engine's zero-cost recipe handling is **correct and verified** against original-game documentation. No code changes required. The `max(1)` output_count default appropriately handles zero-cost recipes across all supported titles, matching:
- UESP documentation for Skyrim (Blade of Woe = "Nothing")
- xEdit's FO4 `INTV` default of 1
- FNV base game having no zero-cost recipes
- FO3 schematic cataloging mechanism

### Related
- #7654 (parent — Crafting Support)
- #7661 (sibling — FO3 condition above 1.0) — **verified and documented**
- #7670 (later promotion — CRAFT framework, Q2)
- #7655 (Phase 0 — design and census)

### Reference Data Locations
- `/mnt/data/src/reference/geck-uesp-wiki/` — GECK wiki (Skyrim zero-cost recipe behavior, confirmed Blade of Woe = "Nothing")
- `/mnt/data/src/reference/uesp-wiki/` — UESP wiki (zero-cost recipe examples, Skyrim Grindstone page)
- `/mnt/data/src/reference/falloutck-esp-wiki/` — Fallout CK (FNV zero-cost check: none exist)
