# #7695 AI-5-04: A scripted `StartConversation` directive is neither saved nor re-derived; the NOT_SAVED reason holds only for package-installed directives

**Labels**: medium,ai,gameplay,dialogue,save-load,bug

From `docs/audits/AUDIT_AI_2026-12-01.md` (`/audit-ai`, audit HEAD 1a5317489).

- **Severity**: MEDIUM
- **Dimension**: 5 (an in-flight request keyed by session entity, lost across save/stream)
- **Location**: `byroredux/src/systems/forcegreet.rs:87-98` (`scripted_conversation_system` stamps the directive from `PendingScriptedLines.conversations`); `byroredux/src/save_io/live_load.rs:627-630` (the load discards the queue); `byroredux/src/save_io/registry_completeness_tests.rs:639` (the reason)
- **Status**: NEW
- **Trigger**: Oblivion / FO3 / FNV with an ObScript `StartConversation player <topic>` (raw scan: FNV 83 SCPT + 11 INFO + 2 QUST records mention it, FO3 11 SCPT), called while the actor is walking up to the player (a few to a few tens of seconds from far away), then a quicksave, an autosave, or the greeter's tile being evicted before the greeting opens.
- **Description**: the directive component is the only record of the request; the guard-rush and Find stamps are re-derived each second, the Dialogue package is reinstalled from the package list, but a script's call is a one-shot event that already ran. After a load the script resumes in its next block with its own state saved, so it does not call again, and the actor has no directive.
- **Evidence**: `ForceGreetDirective` is `NOT_SAVED_BY_DESIGN`, no snapshot field carries it (`stream_snapshot.rs:77-124`), and `clear_ambient_behavior` removes it as an ambient marker (`ai_package.rs:942`).
- **Impact**: a quest NPC's scripted approach vanishes; the quest relies on the player talking to the NPC unprompted. Reach is narrow (seconds of exposure per call). HIGH was considered (a load that silently drops gameplay state is at least HIGH by `_audit-severity.md`) and rejected: the state is seconds-long, the dialogue stays reachable by activation, and I did not trace a vanilla quest that dead-ends on it. Not verified against a quest script's own repeat guard.
- **Related**: AI-2-03 (the same directive's walk), AI-5-02.
- **Suggested Fix**: park the directive in the per-reference `ReferenceState` row and save it as a replacing delta column (it carries a topic FormID and a radius, no entity), or make the script request retry until the greeting opens.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in the related movers / producers / consumers named above
- [ ] **LOCK_ORDER**: If a query or resource scope changes, TypeId-sorted acquisition and the system's declared `Access` are preserved
- [ ] **SAVE**: If a saved component's shape or a NOT_SAVED reason changes, the registry, `FORMAT_MAJOR` rule and completeness guards are updated
- [ ] **TESTS**: A regression test pins this specific fix
