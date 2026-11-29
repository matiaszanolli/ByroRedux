# #7493: TD1-2026-11-28-06: `Vm::read_actor` grew from 111 to 204 code lines and repeats a redundant PlayerRef branch four times

https://github.com/matiaszanolli/ByroRedux/issues/7493
labels: low, scripting, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity (fn >200)
- **Location**: `crates/scripting/src/fragment/vm/natives/actor.rs:34-284`
- **Age**: 32dca0c93 (11-23, native wave; first `*actor == PLAYER_REF` hit) through 50e8e7712, d3460fa73, 9f9efec2f, 54d314395, 1ec097d90 (11-23/24, hand equipment).
- **Effort**: small
- **Description**: Each native is implemented inline in a match arm. The hand-equipment arms (`getequippedshield`, and the four-name arm for weapon / item type / spell / drawn) are the bulk of the growth. Four arms (`:60`, `:72`, `:111`, `:155`) write `if *actor == PLAYER_REF { PapyrusPlayerEntity::get(..) } else { self.entity_of(*actor) }`.
- **Evidence**: `entity_of` (`natives/mod.rs:245-247`) calls `condition::resolve_entity_by_global_form_id`, which already returns `PapyrusPlayerEntity::get(world)` for `PLAYER_REFERENCE` (`condition/eval.rs:199-201`). `PLAYER_REF` (`fragment/vm.rs:88`) and `PLAYER_REFERENCE` (`faction_changes.rs:23`) are both `0x14`. Both paths give the same result.
- **Impact**: A new actor read grows the function, and the redundant branch teaches the next author that `entity_of` does not handle the player.
- **Suggested Fix**: Replace the four branches with `self.entity_of(*actor)`, then move the hand-equipment arms into a `read_hands` helper (or `natives/hands.rs`). Both together take the function well under 200.
- **Related**: #4694 (put the PlayerRef case into the resolver), #5800.

**Checked before filing:** Sizes and line ranges were re-measured at b6449ff48. The proposed split has not been compiled. The four `if *actor == PLAYER_REF` branches and `entity_of` resolving the player were confirmed.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
