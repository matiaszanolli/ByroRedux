# #7811 — OBL-D2-2026-12-07-01: A placed leveled-creature reference spawns nothing, so 8,005 Oblivion actor placements are missing

Labels: high, gameplay, esm-plugin, legacy-compat, game:oblivion, bug

**Source**: `docs/audits/AUDIT_OBLIVION_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: 2 (ESM data slice) into cell loading
- **Location**: `byroredux/src/cell_loader/references/mod.rs:648` (actor dispatch), `byroredux/src/cell_loader/references/synth_child.rs:593-613` (stat-miss arm), `crates/plugin/src/esm/records/index.rs:956-960` (`EsmIndex::actor`)
- **History**: NEW. #386 (closed) concerned the miss count in the load log; #6075 (closed) concerned FO3/FNV `CREA` shells whose `TPLT` names a list.
- **Description**: Oblivion places an `ACRE` whose base is an `LVLC`. The reference loop asks `record_index.actor(base)`, which looks only in `npcs` and `creatures`. It then asks `index.statics`, which holds no leveled list. The reference falls into the stat-miss arm and becomes an invisible logical entity. No other spawn path resolves a leveled base: the one resolver of `leveled_creatures` on the spawn side is the template-chain walk in `crates/plugin/src/equip.rs`, which starts from an actor record. The only trace is the comment in `references/complete.rs:287-292`, which calls these misses common and points at the closed #386.
- **Evidence** (`Oblivion.esm`):

  | | count |
  |---|---:|
  | placed `NPC_` references | 2,190 |
  | placed `CREA` references | 1,473 |
  | placed `LVLC` references (all spawn nothing) | **8,005** (3,169 exterior) |
  | distinct placed `LVLC` bases | 442 |
  | `NPC_` / `CREA` bases reachable only through those lists | 328 / 212 |
  | interiors with an `LVLC` placement | 661 |
  | of those, with no directly placed actor at all | 402 |

  `vilverin02` has 1 direct actor and 10 leveled placements. The most placed lists are `LL1WildernessForest` (321), `LL2MythicEnemyLair100` (287) and `LL0WaterShallow75` (242). FO3, FNV, Skyrim SE and FO4 masters place **0** leveled lists directly.
- **Impact**: Most Oblivion dungeons and the wilderness have no monsters, bandits or marauders. A script `PlaceAtMe` of a leveled creature takes the same loader (`cell_loader/created.rs`) and also spawns nothing. Kill counts, loot and combat built on those actors never happen.
- **Related**: #6075, #396. FNV-2026-12-07-02 and FO4-2026-12-07-D4-01 (Chance None) matter here once the lists resolve.
- **Suggested Fix**: Where the actor lookup misses, resolve a base found in `leveled_creatures` / `leveled_npcs` through the existing leveled walk at the player's level (honouring Chance None), keep the reference's own FormID and placement, and keep the pick stable across cell reload and save. Pin it on one vanilla cell.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
