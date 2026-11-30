# #7581 — EXT-D5-2026-11-30-03: Distant water ignores the WRLD "No LOD Water" flag, and the default-height change now gives flagged worldspaces wet cells to draw

**Labels**: low,water,terrain-exterior,bug,game:fo3,game:fnv,game:fo4,game:skyrim

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW
- **Dimension**: Water translation (WATAL)
- **Location**: `byroredux/src/streaming/mod.rs:662-707` (`spawn_lod_water`, no flag check); `byroredux/src/env_translate/lod.rs` (`resolve_distant_water`); `crates/plugin/src/esm/cell/worldspace.rs:26` / `:39` (`NO_LOD_WATER` constants, no consumer; the docblock says no engine code reads `flags`)
- **Status**: NEW as an issue. `AUDIT_FNV_2026-10-09.md:106,318` saw the unread bit and did not file it because "the per-cell builder emits 0 quads ... terrain occludes them or the cells are dry". `8cd684e10` removes the "dry" half of that premise.
- **Description**: the bit is TES4/FO3/FNV `0x10` and TES5/FO4 `0x08`. Distant quads are emitted for every non-resident wet cell, and LAND-less cells always keep their quad.
- **Evidence** (audit census; cells with a placeholder XCLW that now inherit a height, on flagged worlds): FO3 `WashMonTop` 300 (of 832 cells; only 3 author an explicit height), `FFEncounterWorld` 87, `TranquilityLane` 71, `MonumentWorld` 41, `CitadelWorld` 9, `tLandscape` 6; FNV `FFEncounterWorld` 87, `Lucky38World` 1, `WastelandNVmini` 1; FO4 `DiamondCity` 161 (flags 0xD9). These do not set "Use Land Data", so an own-LAND census matches what the loader sees. (`MegatonWorld`, `ParadiseFalls` and Skyrim `WhiterunWorld` are also flagged but inherit parent LAND, which the census did not apply, so no count is given for them.) At the default load radius the small worlds are mostly or wholly resident; `WashMonTop` (832 cells) is the large playable case.
- **Impact**: an authored-off distant water layer is built and drawn. In the sampled worlds the inherited height lies far below the REFR geometry, so visible impact is probably small. Whether `WashMonTop`'s vista shows a sheet at height 0 was not verified. Full-detail water in resident cells is not governed by this bit.
- **Related**: #5243, #5335, #3506, #6046.
- **Suggested Fix**: decode the bit per game at the translate boundary and return `None` from `resolve_distant_water` when set (resolve it up the same `PNAM` chain as `NAM3`/`NAM4` only if the data supports that).
- **Tier Violated**: n/a
- **Game Affected**: FO3, FNV, FO4, Skyrim
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The `NO_LOD_WATER` constants have no consumer outside parser tests, and neither `spawn_lod_water` nor `resolve_distant_water` reads the flag. The cell counts come from the audit census and were not re-run.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
