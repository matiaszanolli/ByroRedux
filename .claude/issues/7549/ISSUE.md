# #7549: SYNC-2026-11-30-04: Skyrim NPCs built from head parts (no baked FaceGen) get no speech morphs

**Labels**: low,gameplay,dialogue,bug,game:skyrim
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7549

**Severity**: LOW
**Location**: `byroredux/src/npc_spawn/resumable/prebaked.rs` (`PrebakedPhase::Facegen`, `PrebakedPhase::HeadParts`)

## Description
A `HeadSpeech` spec is built from the face `HDPT`'s animation `.tri` for each fallback head part. Only the `PrebakedPhase::Facegen` branch calls `speech.install` and `speech.bind`. The `PrebakedPhase::HeadParts` branch, used when the per-NPC FaceGen NIF is missing, never reads `part.speech`.

## Impact
Such an NPC would have no mouth movement during dialogue.

## Suggested Fix
Install and bind the face part's speech data in the `HeadParts` branch too.

_Found during the 2026-11-30 audit-skill sync. Confirmed by reading the code at `76c1dd816`; not reproduced in a running engine, and no tests were run for this finding._

## Completeness Checks
- [ ] **TESTS**: a regression test pins this specific fix
- [ ] **SIBLING**: the same pattern checked in related code
