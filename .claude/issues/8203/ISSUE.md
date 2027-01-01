# AI-2026-12-31-D3-02: A traveler already fading at a door can leave during dialogue

[GitHub issue #8203](https://github.com/matiaszanolli/ByroRedux/issues/8203) · medium, ai, gameplay, bug, dialogue

The travel loop holds the conversation partner, while the independent Update door fade continues. Dropping the hop cancels the fade but opening dialogue preserves the package and hop.

### Trigger
Fallout NV-style persistent traveler, any door with a positive fActorTeleportFadeSeconds. Open dialogue after fade-out begins, before it expires. Any time, no save required.

### Location
`byroredux/src/systems/travel.rs:375-377,417-423,914-932` (`travel_system_inner`), `byroredux/src/cell_loader/relocated.rs:990-1033,572-586` (`door_fade_system`, `pass_door`)

### Evidence
`audit_probe_fade_passes_during_dialogue` — Alpha reached zero and the pending relocation count advanced from zero to one. The dialogue menu advances simulation (menu_stack/tests.rs:217). `npc_refuses_dialogue` in systems/npc_dialogue.rs:960-975 does not exclude a fading speaker. The #7852 traveler fixture has neither a hop nor a fade. The probe starts the existing one-second Sunny fixture, opens the conversation at 0.25 s and advances 0.8 s. See `docs/engine/npc-spawn-ai-packages.md:230-232`.

### Impact
The speaking NPC fades out, is tagged Traveled and enters PendingRelocations before the conversation closes.

### Suggested Fix
Suspend an outgoing fade for the current conversation partner while retaining the hop and resume it once dialogue closes. Test both the pending move and alpha across the hold and release.

### Related
#7852 and #6925.

## Audit source
AI-2026-12-31-D3-02 · 3 (cross-cell travel) · `docs/audits/AUDIT_AI_2026-12-31.md` at `c8e3042f9` (audited code). The named probes ran in a disposable checkout. They are synthetic fixtures outside the repository test suite.

## Completeness Checks
- [ ] **SIBLING** — Check fade cancellation, pause, and resumption at a door.
- [ ] **LOCK_ORDER** — Preserve TypeId-sorted acquisition if lock scopes change.
- [ ] **TESTS** — Add a regression test for the trigger and expected outcome above.
