# #7613: MODS-D2-19: U1, U3 and U5 are D1 for UI files the engine never opens, including Starfield Scaleform

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

ROADMAP:301 says Starfield's HUD profile and catalog are not built (ui.md: needs a separate design); ui.md says FO4 text-field font classes are unmapped (Phase 6); fed MenuXml documents match the finding's list. ROADMAP:211 reads '28 of 46 menus: S1 26 (9 fed) / S3 2 / S4 18', so the 18 S4 are outside the 28.

### Correction (this overrides the finding text below where they differ)

The Skyrim menu count is misread. ROADMAP says 28 of 46 menus have a surface: 26 S1 (9 of them fed) and 2 S3. The 18 S4 menus are the other 18 of the 46, with no surface; they are not 18 of the 28. The rest of the claim stands: 9 S1 movies are fed in play, and a replaced movie for an S4 menu is not loaded in play. Remaining menu surfaces are tracked as feature work in #7042 and #6668; neither tracks the catalog's D1 claim. (#7336, closed, fixed an earlier U1/U4/U5 problem: mod files not being served at all.)

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `mechanisms.toml:561,585,610`; `ROADMAP.md:211,301`; `docs/engine/ui.md:1436-1479`
- **Mechanism**: U1, U3, U5
- **Game**: starfield (U1, U5); fo4 (U5); all (unopened menus)
- **Status**: NEW (CONFIRMED for Starfield and the MenuXml file set. The Skyrim and FO4 menu counts come from ROADMAP. Surfaces are tracked in #7042 and #6668)
- **Description**:
  - Starfield: ROADMAP says the `hudmenu.swf` "profile and catalog are not built", and `ui.md` says its host contract "needs a separate design and HUD gate". U1 still says a mod movie resolves and unmapped methods are attributed.
  - MenuXml: the production documents are HUD, reticle, meter, inventory, container, quantity, barter, loading, message, sleep/wait, level-up, dialog, pause and VATS, game-gated. A replacement for any other menu XML (map, stats, chargen and so on) is never read and gets no diagnostic.
  - Skyrim: ROADMAP gives 28 of 46 menus with a surface, 18 of them S4, and only 9 S1 movies fed. A replaced movie for an S4 menu is never loaded in play.
  - U5: FO4 text-field font classes are not mapped from `fontconfig.txt` and draw in Noto Sans (Phase 6), so a FO4 font replacement does not reach them.
  - All of these `.swf` and `.xml` files classify D1. LMC-CLS-003 and the D1 "gaps are attributed, never silence" clause are not met.
- **Suggested Fix**: Make Starfield U1 and U5 D5. Have preflight check each menu file against the menu registry and say which ones are not opened.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
