# #8138 — MODS-2026-12-28-D5-01: An extension reads the wrong base for one aliased Oblivion creature skill

Labels: low,tech-debt,bug,game:oblivion

- **Severity**: LOW
- **Dimension**: Native Extension Host
- **Location**: `byroredux/src/extensions/capture.rs` (the actor-value projection); `ActorValues::iter` in `crates/core/src/ecs/components/actor_values.rs`
- **Status**: NEW (predates the delta; the alias landed in `278886579`)
- **Mechanism**: native host · **Game**: Oblivion creatures
- **Description**: For creature skill code 28 the alias takes `current` from one entry and `base` from another. `iter()` yields the `current` entry, and the projection derives `base` from it, while `set_base` writes the `base` entry.
- **Impact**: An extension reads a base that differs from `GetBaseActorValue` and does not see its own `SetBase`. Very narrow.
- **Suggested Fix**: Take the projected base from `get_base`, keeping modifiers and damage from `get`.

Report: `docs/audits/AUDIT_MODS_2026-12-28.md` (audited at f73e48e36). Static finding, not reproduced at runtime.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
