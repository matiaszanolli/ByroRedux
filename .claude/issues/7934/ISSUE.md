# #7934 — UI-D4-2026-12-07-02: translation files are re-read and re-parsed on every movie load

Labels: low, ui, performance, bug

**Source**: `docs/audits/AUDIT_UI_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Resource Navigator
- **Profile**: both
- **Location**: `crates/ui/src/translate.rs` (`install_translations`)
- **Description**: `merged_translation_table` reads and parses the vanilla file and every plugin's file **before** the source-list key is compared, so the early return saves only the install step.
- **Evidence**: the doc comment says "Loaded once per language and plugin set", but the `current == key` test follows the call that builds the table.
- **Impact**: Avoidable work on the main thread at each menu open, growing with the number of plugins that ship translations. Not timed.
- **Related**: none.
- **Suggested Fix**: Key the early return on language spellings, plugin list and provider identity, ahead of the build.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
