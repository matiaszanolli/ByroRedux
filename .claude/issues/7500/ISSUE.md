# #7500: TD2-2026-11-28-09: small residues next to existing helpers

https://github.com/matiaszanolli/ByroRedux/issues/7500
labels: low, gameplay, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 2
- **Location and fix**:
  - `byroredux/src/interaction.rs:1168-1169` and `:1743-1744` hand-spell `items.iter().any(|s| s.base_form_id == key && s.count > 0)`. Use `Inventory::count_of(key) > 0` or `first_row_of(key).is_some()` (`crates/core/src/ecs/components/inventory.rs:144-157`). Both lines predate #6965 (88c23887b6 2026-09-25, d8255b2e24 2026-09-16), so that sweep missed them.
  - `byroredux/src/commands/plugins.rs:194-197` `parse_form_id` is body-for-body `commands::shared::parse_console_form_id` (`shared.rs:111-117`), whose doc says every FormID-shaped argument goes through it. New in 8846272352 (2026-11-22).
  - `menuxml_message.rs:58-64`, `menuxml_dialogue.rs:76-82` and `menuxml_rest.rs:85-91` repeat "compare signature, store it, `touch()`". Add `MenuDocument::changed(signature) -> bool` in `menuxml_document.rs`.
- **Divergent history**: none.
- **Effort**: trivial.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
