# #7921 — TD2-2026-12-07-02: `MenuDocument` carries ten mutually exclusive `Option` menu states

Labels: low, ui, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/menuxml_document.rs` (`MenuDocument`), `byroredux/src/main.rs` (input routing chain), `byroredux/src/app_frame.rs` (`document_items_open` and the message-box guard)
- **Effort**: medium
- **Description**: `oblivion_dialogue`, `oblivion_items`, `fallout_inventory`, `fallout_container`, `item_quantity`, `fallout_barter`, `fallout_recipe`, `fallout_level_up`, `fallout_vats` and `loading_spinner` are separate `Option` fields. Adding a menu edits the struct, its one-line constructor, an `else if let` chain in `main.rs` and hand-written `is_some()` lists elsewhere.
- **Evidence**: `document.oblivion_items.is_some() || document.fallout_inventory.is_some() || … || document.fallout_vats.is_some()` in `app_frame.rs`.
- **Impact**: A forgotten list compiles silently and leaves a menu outside HUD hiding or input routing.
- **Suggested Fix**: One `enum MenuState` with `route`, `is_items_menu` and `blocks_message_box`, so the compiler asks for each new menu.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
