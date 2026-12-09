# #7971: TD1-2026-12-09-03: `transfer_loot` reached block nesting 6 when the non-playable-row rule landed

Labels: low, gameplay, inventory, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 1 Complexity (nesting depth over 5)
- **Location**: `byroredux/src/inventory/loot.rs:259-420` (`transfer_loot`), the `LootSelection::All` arm
- **Status**: NEW
- **Age**: 86e8a2f8b, 2026-12-09 (Fix #7837)
- **Effort**: trivial
- **Description**: The function was 132 code lines at nesting 4 at 325a9f05f and is 156 at nesting 6 now. The #7837 branch sits inside `{ guard block { match selection { All => { if any { for row { if ... } } } } } }`, so the innermost `if` is six blocks below the function body. The same arm then does the whole-stack move, the destination add and the form-id snapshot.
- **Evidence**: `loot.rs:301-320` (the `All` arm; the `if stacks.iter().any(...)` block at `:303` holds the `for` loop at `:308` and its inner `if`). 156 code lines is under the 200 limit, so only the nesting rule fires.
- **Impact**: The take-all path is the one the activation system and the console smoke share, and the `emptied_rows` / `source_form_ids` / `changed_stack` out-parameters make each added rule deepen it again.
- **Suggested Fix**: extract the non-playable branch into `fn take_playable_rows(items: &mut Vec<ItemStack>, non_playable: &dyn Fn(u32) -> bool) -> (Vec<ItemStack>, Vec<(InventoryIndex, u32)>)` and call it from the `All` arm; the arm drops to nesting 4.
- **Related**: #7837, #7231.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
