# #7920 — TD2-2026-12-07-01: Five paged MenuXml menus each write their own list cursor, and they already disagree

Labels: low, ui, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/menuxml_barter.rs` (`Pane::scroll_to_selection`), `menuxml_container.rs` (`ensure_visible`), `menuxml_inventory.rs` (`feed`), `menuxml_oblivion_items.rs` (`feed`), `menuxml_recipe.rs` (`feed`)
- **Effort**: small
- **Description**: Each menu clamps `selected` and `offset` itself, steps the selection itself and maps the mouse wheel to a step itself. Four clamp `offset` to `count - ROWS`; the Oblivion items menu does not.
- **Evidence**: Oblivion: `state.offset.min(state.selected).max(state.selected.saturating_sub(ROWS - 1))`. With 20 items, offset 14 and the last item selected, removing it leaves offset 14 and a blank sixth row. The other four would scroll back to 13. By reading; not checked on screen. The wheel `Lines | Pixels` destructuring and sign test are repeated in nine menu files.
- **Impact**: A paging fix has to be made five times; one copy already differs.
- **Related**: TD2-02
- **Suggested Fix**: One `ListCursor { selected, offset }` with `step`, `clamp(count, rows)` and a wheel helper, beside `menu_xml_input`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
