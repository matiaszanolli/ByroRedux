# #7872 — ECS-D1-03: The Skyrim item menu takes `ActorValueNames` before `ActorValues`

Labels: low, ecs, concurrency, ui, game:skyrim, bug

**Source**: `docs/audits/AUDIT_ECS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW. No single game session reaches both directions.
- **Dimension**: 1 Lock Ordering
- **Location**: `byroredux/src/scaleform_items.rs:399-402` `player_info`.
- **History**: NEW (`c94298a83`, 11-30)
- **Confirmation**: read.
- **Description**: the tuple scrutinee takes the `ActorValueNames` resource and then the `ActorValues` storage, and holds both through the block. `docs/engine/ecs.md` § Settled pairs fixes the opposite order. The two reverse holders are `read_caster` (`crates/scripting/src/player_cast.rs`) and `chargen::snapshot` (`byroredux/src/chargen.rs`), whose name lookups answer only for Oblivion and Fallout 3 / New Vegas.
- **Impact**: none today in a running game. A test binary that exercises both under the detector would abort, and a later Skyrim path in the settled order would make it live.
- **Suggested Fix**: swap the two tuple elements.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
