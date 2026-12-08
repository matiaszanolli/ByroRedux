# #7861 — UI-D6-2026-12-07-02: three movie surfaces have no fallback when the movie loads but never becomes usable

Labels: medium, ui, game:skyrim, game:fo4, bug

**Source**: `docs/audits/AUDIT_UI_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: Engine Wiring & Input
- **Profile**: SkyrimAvm1 (dialogue, message box); Fallout4Avm2 (container)
- **Location**: `byroredux/src/menu_drivers.rs` (`open_message_box_movie`, `step_message_box`); `byroredux/src/main.rs` (`open_dialogue_movie`, `step_dialogue_movie`); `byroredux/src/scaleform_dialogue.rs`, `scaleform_messagebox.rs`; `byroredux/src/scaleform_fo4_container.rs` (`step`); `crates/ui/src/lib.rs` (`path_op`, `retry_queued_paths`)
- **Description**: The dialogue and message-box drivers fall back to the native page only when the movie fails to **load**. After that they feed it with `WhenAbsent::Queue` and never check that anything landed. A queued operation whose target never exists is retried after every tick for the life of the movie, and no diagnostic is written, because `report_absent` runs only for `WhenAbsent::Refuse`. The Fallout 4 container driver does time out after 120 frames, but then only closes; it does not apply the take-all fallback that it uses when the movie fails to open and that the Skyrim item driver uses on both paths.
- **Evidence**: Items (120 frames), rest (8 attempts), loading (8 attempts) and console (`show()` failure) all have a post-load fallback. `queued_paths()` is surfaced only in the HUD diagnostics.
- **Impact**: With an interface override whose clip paths differ (or a movie Ruffle cannot run), a Skyrim message box stays open and unanswerable while the game is paused (only `ui.answer` clears it), a conversation shows an unfed menu, and a Fallout 4 container cannot be looted at all. Not observed with a real mod.
- **Related**: #6666, #7042.
- **Suggested Fix**: Add the same bounded readiness wait to the dialogue and message-box drivers, falling back to the native page; give the Fallout 4 timeout the take-all fallback; log once when a queued path operation is still pending after the bound.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
