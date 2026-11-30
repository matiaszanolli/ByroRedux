# #7548: SYNC-2026-11-30-03: Mod configuration: closing the menu with Escape or the Inventory key skips OnConfigClose

**Labels**: low,ui,scripting,bug,game:skyrim
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7548

**Severity**: LOW
**Location**: `byroredux/src/main.rs` (`toggle_game_menu`, `open_inventory_menu`, `resume_from_game_menu`), `byroredux/src/mcm_page.rs` (`leave`)

## Description
`mcm_page::leave` closes an open config page so its script hears `OnConfigClose`. Its only caller is `resume_from_game_menu`.

While the native game menu is open, `app_events.rs` sends Escape straight to `toggle_game_menu`, and the Inventory key to `open_inventory_menu` (or back to `toggle_game_menu`). Neither calls `leave` or `resume_from_game_menu`: they hide or replace the page and leave `McmHost.open` set.

## Impact
A mod that applies or saves its settings in `OnConfigClose` would not do so when the player leaves with either key.

## Suggested Fix
Call `mcm_page::leave` on every path that hides or replaces the Mod Configuration page.

_Found during the 2026-11-30 audit-skill sync. Confirmed by reading the code at `76c1dd816`; not reproduced in a running engine, and no tests were run for this finding._

## Completeness Checks
- [ ] **TESTS**: a regression test pins this specific fix
- [ ] **SIBLING**: the same pattern checked in related code
