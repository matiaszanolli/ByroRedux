# #7426: Volumetric Lighting: verify the order between a cell XCCM climate and region weather across DLC masters (VLM-REG-013)

Part of the [Volumetric Lighting PRD](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/volumetric-lighting.md) (#6729). The text referred to here is revision 38, approved 2026-11-26 and not yet committed when this was filed, so the linked file may be older.

## What is known
The engine puts a cell's own `XCCM` climate above its regions' Weather sections (test `a_cell_climate_override_outranks_the_regions`). This is an engine choice: VLM-REG-013 cites no page that states the original order. `env.health` does not print it.

The 2026-11-07 census found no exterior cell carrying `XCCM` in `Oblivion.esm`, `Fallout3.esm` or `FalloutNV.esm` (0 of 33,540, 41,958 and 30,096 cells), so no vanilla master exercises the order on those titles. DLC masters and mods are unsurveyed, because `region_weather_census` resolves one master at a time.

## Acceptance Criteria
- [ ] VLM-REG-013: the official DLC masters of Oblivion, FO3 and FNV are surveyed over a merged load order, counting exterior cells that carry an `XCCM` climate and are also covered by a region with a Weather section
- [ ] If any such cell exists, the order is observed in the original (save and cell recorded) or decided by the owner in PRD §10
- [ ] The result is recorded in VLM-REG-013 and EXAL §3.2

