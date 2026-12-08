# #7808 — EXT-D4-2026-12-07-01: The WTHR wind direction byte is treated as degrees, and Fallout 4's authored direction is discarded

Labels: high, terrain-exterior, esm-plugin, game:skyrim, game:fo4, bug

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH (this skill's floor for a wrong canonical value out of an EXAL `translate_*`). The visible effect on vanilla Skyrim is a heading error of about 17 degrees, so it is low-urgency within that level.
- **Dimension**: Sky, weather, sun
- **Tier Violated**: n/a (wrong decode at the boundary)
- **Game Affected**: Skyrim (SE and LE), Fallout 4
- **Location**: `byroredux/src/env_translate/sky_weather.rs:351` and its test around `:1186` (`wind_direction = 90` expected to mean +Z); `crates/plugin/src/esm/records/weather.rs:938-941` and `:1292-1295`
- **History**: NEW (no open or closed issue found; #3144 was the separate WATR float field)
- **Description**: `let angle = (wthr.wind_direction as f32).to_radians();` treats the `u8` as degrees, so no heading above 255 degrees can be expressed and every value is compressed by 256/360. xEdit defines the field as "scaled 0..360" for both TES5 and FO4 (`wbDefinitionsTES5.pas:10603`, `wbDefinitionsFO4.pas:13084`). Separately, the parser sets `wind_direction_authored = skyrim`, so Fallout 4 reads the byte and then falls back to the worldspace-name hash heading.
- **Evidence**: A raw read of `DATA[17]` / `DATA[18]`, the parser's own offsets:
  - `Skyrim.esm`, 84 WTHR: direction is 0 (17 records) or 43 (67). 43 is 60 degrees on the 0..360 scale, and the range byte 43 is 30 degrees on 0..180. The engine uses 43 degrees.
  - `Fallout4.esm`, 71 WTHR: many distinct headings, including byte 64 (12 records, 90 degrees) and byte 191 (10 records, 269 degrees). None reaches `WindField`.
- **Impact**: Grass, trees, water drift, swell heading, cloud scroll and rain slant follow the wrong heading. Which axis 0 degrees names is a separate question that this finding does not settle.
- **Related**: EXT-D5-2026-12-07-01 trigger 2; #4729 (closed, the `WindField` frame)
- **Suggested Fix**: Scale the byte by `TAU / 256` at the boundary and update the test. Decide whether FO4 sets `wind_direction_authored`; if it stays off, record why in `skyal.md`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- EXT-D5-2026-12-07-01: #7807
