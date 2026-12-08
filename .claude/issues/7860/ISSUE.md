# #7860 — UI-D6-2026-12-07-01: the Fallout 3 / New Vegas dialogue document has no way to leave a conversation

Labels: medium, ui, dialogue, game:fo3, game:fnv, bug

**Source**: `docs/audits/AUDIT_UI_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: Engine Wiring & Input
- **Profile**: MenuXml
- **Location**: `byroredux/src/menuxml_dialogue.rs` (`DocumentAction`, `action_of`); `byroredux/src/menu_xml_input.rs` (`route`); `byroredux/src/main.rs` (`route_scaleform_window_event`); `byroredux/src/app_events.rs` (`window_event`)
- **Description**: The document offers only `Skip` and `SelectTopic`. Its input goes through `menu_xml_input::route`, which handles pointer events, arrows, Tab, Enter and Space, but not Escape. The document owns input, so `route_scaleform_window_event` returns `captured = true` for every key and `window_event` returns before the Escape, Inventory-key and quicksave / quickload handling.
- **Evidence**: The native dialogue page and the Oblivion document (`oblivion_dialogue_ui.rs`) both close on Escape. The FO3 / FNV document does not. The only automatic ends are a Goodbye-flagged line and the partner dying, falling unconscious or fighting. `systems/npc_dialogue.rs` describes the greeting-only list as one that "closes from the page or a Goodbye line", and `docs/engine/ui.md` says the document's exits are shared with the other surfaces.
- **Impact**: When no listed topic leads to a Goodbye line, the player is held in the conversation. The workaround is a developer one (F3, `dialogue.end`). How many shipped NPCs have no reachable Goodbye line was **not measured**; if the case is common, raise this to HIGH. What the original games do on Escape here was not checked and is not claimed.
- **Related**: #5409 (native page leave paths). The Skyrim dialogue movie also has no driver-level Escape route and relies on the movie sending `CloseMenu`; that was not verified live.
- **Suggested Fix**: Give the document a leave action that calls `end_open_conversation` through `DialogueCall::Close`, as the Oblivion driver does, and pin it with a routing test.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
