# #8111 FNV-D5-02: The New Vegas HUD colour is read from Fallout 3's INI keys, giving green where the install says amber

Labels: low, ui, bug, game:fnv, legacy-compat

- **Severity**: LOW (hidden behind FNV-D5-01 until that is fixed)
- **Dimension**: 5
- **Location**: `byroredux/src/hud.rs:45-92`, `:105-116`
- **Description**: The code reads `iSystemColorHUDMainRed/Green/Blue` (26/255/128) from `Data/Fallout_default.ini` and falls back to the same green. New Vegas uses the packed `[Interface] uHUDColor`. `Fallout_default.ini` is in the game root, so the `Data/` lookup does not find it.
- **Evidence**: The installed `FalloutPrefs.ini` has `uHUDColor=4290134783` (0xFFB642FF, amber 255/182/66) beside `iSystemColorHUDMain*` = 26/255/128.
- **Impact**: Once tinting works, the New Vegas HUD would be Fallout 3 green.
- **Related**: #8061. PRD GUI-HUD-006 §9.1 names the three-key form for both games, so it needs correcting too.
- **Suggested Fix**: Make the colour key per profile, after confirming it against a documented source; the amber value comes from one install.

From `docs/audits/AUDIT_FNV_2026-12-25.md` (HEAD `43035208a`).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
