# #7559: SYNC-2026-11-30-14: Docs lag the installed-menu wave: ROADMAP, ui.md, animation.md, dialogue-trees.md and the smoke-test README

**Labels**: low,doc-rot,documentation
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7559

**Severity**: LOW
**Location**: `ROADMAP.md`, `docs/engine/{ui,animation,dialogue-trees}.md`, `docs/smoke-tests/README.md`

## Description
- `ROADMAP.md`: #7452 (Oblivion exterior cells without `XCLC`) is still an unchecked gap; the issue is closed (`ff7af190c`).
- `ROADMAP.md` menu column: the Fallout 3 cell does not list inventory, containers or barter, which `7cc86db1b` and `edf8ad551` add for Fallout 3 as well as New Vegas.
- `ui.md` coverage paragraph: says Skyrim SE has 6 fed movies and New Vegas covers 13 of 49. At `76c1dd816`, `wave_one_menu_surface_coverage_is_the_published_one` pins 9 fed and 16 of 49 (11 document, 5 native). Re-read the pin when fixing; later menu work changes it.
- `animation.md`, rest-pose "Import" bullet: describes only the `NonAccum` constant-rotation fill. Since #7455 every unkeyed transform component keeps the interpolator's stored pose (`crates/nif/src/anim/transform.rs`).
- `dialogue-trees.md`, Oblivion paragraph: "the dt1 smoke is FNV"; `dt1-dialogue-layers.sh` also has an FO3 leg.
- Smoke README, `interior-shafts-content.sh`: says a selection with only unavailable door routes exits `77`. The script exits 77 only when every applicable row failed or timed out at boot, so `no-route` rows exit 1.
- Smoke README, `m48-menu-stack.sh` row: says "native modal"; the script now expects the installed `inventorymenu.swf`.

## Impact
Readers and audits take outdated status from these files.

## Suggested Fix
Update each statement.

_Found during the 2026-11-30 audit-skill sync; each statement was compared with the code or scripts._

## Completeness Checks
- [ ] **SIBLING**: the same pattern checked in related code
