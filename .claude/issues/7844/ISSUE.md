# #7844 — OBL-D5-2026-12-07-01: Oblivion conversations offer no topic list, and no open issue tracks it

Labels: medium, dialogue, gameplay, legacy-compat, game:oblivion, bug

**Source**: `docs/audits/AUDIT_OBLIVION_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: 5 (dialogue)
- **Location**: `byroredux/src/systems/npc_dialogue.rs:128-131` (`npc_topic_quests`), `open_conversation` in the same file
- **History**: NEW as a tracked item. The gap is declared in code, in `docs/engine/scripting.md` and in the audit skill, all pointing at #5350, which was closed with a documentation fix.
- **Description**: Every game but FO3/FNV takes its topics from quests that bind the NPC through aliases. Oblivion has no aliases, so the owned set is always empty. A conversation is the `GREETING` line followed by that line's `TCLT` choices, or by `GREETING` itself as the only entry. `AddTopic` declines.
- **Evidence**: `parse_esm`: of 3,184 `Topic` dialogues, 1,406 besides `GREETING` are never a `TCLT` target, so no path can offer them. The installed Oblivion dialogue document (added since the baseline, with five rows and scrolling) is fed only that reduced list.
- **Impact**: Rumors, directions and every quest step that is chosen as a topic are unreachable. This is the largest remaining gap in Oblivion quest play, ahead of the condition-function gaps listed under Open Work.
- **Suggested Fix**: Open a tracking issue: a saved known-topic set (`INFO.NAME` and `AddTopic`), every running quest as a candidate with the `INFO` conditions deciding the speaker, and a `topic_entry` arm returning `LinkOnly` for `TCLT`-only topics.

Other Dim 5 checks, no finding: quest-script execution, quest-level gates, the MenuXml corpus and the installed dialogue, item, message and rest documents.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
