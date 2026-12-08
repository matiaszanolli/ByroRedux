# #7933 — UI-D6-2026-12-07-03: `ui.close` on the Skyrim dialogue or message-box movie leaves the driver believing the movie is open

Labels: low, ui, game:skyrim, bug

**Source**: `docs/audits/AUDIT_UI_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Engine Wiring & Input
- **Profile**: SkyrimAvm1
- **Location**: `byroredux/src/menu_stack.rs` (`close_menu`, the `MenuSurface::Movie` branch)
- **Description**: The branch has dedicated teardown for the console, Skyrim item and Fallout 4 container movies. Any other movie goes to `drop_movie_layer`, which removes the layer and texture but not `ui.dialogue_movie` or `ui.message_box_movie`.
- **Evidence**: `open_dialogue_movie` and `open_message_box_surface` both return `true` early while their handle is `Some`, and neither step function notices a missing layer.
- **Impact**: After `ui.close` the box stays queued with no surface (until `ui.answer`), and a conversation has no menu until it is ended another way. The only `MenuRequest::Close` producer is the console command, so players cannot reach this.
- **Related**: UI-D6-2026-12-07-02.
- **Suggested Fix**: Route those two layers through `close_dialogue_movie` / `close_message_box_surface` (and end the conversation or answer the box, as the document and native branches do).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- UI-D6-2026-12-07-02: #7861
