# #8107 FNV-D5-01: The HUD tint writes 0..1 values into 0..255 colour traits, so the FO3/FNV compass draws black and the meters are not tinted

Labels: high, ui, bug, game:fnv, legacy-compat

- **Severity**: HIGH (a core HUD element on every FO3/FNV `--hud` launch, introduced since the baseline, no workaround)
- **Dimension**: 5
- **Location**: `byroredux/src/hud.rs:104-110` (`HudColor::normalized`), `byroredux/src/hud.rs:709-741`
- **Description**: `HudColor::normalized()` divides by 255 and the result is stored as the `red` / `green` / `blue` override. Those traits are 0..255, and `u8_color` clamps and truncates without scaling. With 26/255/128 the override is [0.10, 1.0, 0.50], which becomes [0, 1, 0]. `hud_compass` is an `<image>`, so every strip texel is multiplied by (0, 1, 0)/255.
- **Evidence**: `crates/menuxml/src/layout.rs:92-95` (`u8_color`), `:212-216` (tint read from the drawn tile only); `crates/menuxml/src/raster.rs:183-190` (`rgb = p * tint / 255`). The other overridden tiles are containers, which draw nothing, and the installed `meter.xml` does not copy the colour to its images. No test covers `HudColor`.
- **Impact**: The compass strip is invisible or black and the bars stay art-white. `docs/smoke-tests/m48-5-fnv-hud.sh:241-243` should now fail (inferred, not run).
- **Related**: #8061, FNV-D5-02. `docs/engine/ui.md:1775-1778` and PRD `game-ui-integration.md` §6 row 7 still say no code applies the colour.
- **Suggested Fix**: Pass 0..255 values to the drawn image tiles, or follow the authored `<systemcolor>` trait, including `&hudalt;`. Add a pixel test on the launch-path overrides.

From `docs/audits/AUDIT_FNV_2026-12-25.md` (HEAD `43035208a`).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
