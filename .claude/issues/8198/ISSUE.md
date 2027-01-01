# AI-2026-12-31-D1-02: Talking to an NPC consumes EvaluatePackage before it can release Must Complete

[GitHub issue #8198](https://github.com/matiaszanolli/ByroRedux/issues/8198) · medium, ai, gameplay, bug, dialogue, scripting

The speaker keeps its running package and has its evaluation clock reset. The pass marks every request seen and removes every ReleasePackageHold before excluding the speaker. The scene pass drains the seen request. The post-dialogue scan therefore lacks the one-shot release.

### Trigger
FNV-style flat PACK, any cell. Run a Must Complete Guard 08:00–12:00 above an always-open Wander, no Continue If PC Near. At 14:00 during a player conversation call EvaluatePackage on that speaker. Keep the conversation open through one ambient pass, then close it.

### Location
`byroredux/src/npc_spawn/ai_package.rs:1490–1500, 1524–1542, 1579, 1653–1661` (`ambient_ai_package_system`), `byroredux/src/npc_spawn/package_flags.rs:237–245` (`kept_by`), `crates/scripting/src/package.rs:265–270, 699–711` (`request_package_evaluation`, `scene_package_system`)

### Evidence
`audit_probe_speaker_release` — The first post-dialogue scan kept Guard 0x100 instead of selecting Wander 0x200 after scene cleanup. `kept_by` extends the expired window if `release_hold` is false and the procedure has not finished. Guard has no Done state. The tests `an_explicit_evaluate_package_ends_a_must_complete_hold` and `the_actor_in_conversation_with_the_player_picks_no_package_until_it_ends` test each half separately.

### Impact
The lower package never runs while that hold persists, even though the script explicitly released it. A subsequent ordinary minute scan still sees Must Complete.

### Suggested Fix
Preserve the deferred speaker's release until its first eligible selection, while retaining the hold on movement during conversation. Combine the two fixtures and include scene request cleanup.

### Related
#7852, #7243, #7291. This request existed before the pass, unlike the late-request race.

## Audit source
AI-2026-12-31-D1-02 · 1 (selection and schedules) · `docs/audits/AUDIT_AI_2026-12-31.md` at `c8e3042f9` (audited code). The named probes ran in a disposable checkout. They are synthetic fixtures outside the repository test suite.

## Completeness Checks
- [ ] **SIBLING** — Check both ambient and scene cleanup for deferred requests.
- [ ] **LOCK_ORDER** — Preserve TypeId-sorted acquisition if lock scopes change.
- [ ] **TESTS** — Add a regression test for the trigger and expected outcome above.
