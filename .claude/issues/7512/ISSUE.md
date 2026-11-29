# #7512: TD4-2026-11-28-01: `audit-parsers` still says FaceGen `.tri` has no consumer and tells auditors to re-file only if that changes; it changed

https://github.com/matiaszanolli/ByroRedux/issues/7512
labels: low, import-pipeline, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 4 (Audit-Finding Rot)
- **Location**: `.claude/commands/audit-parsers/SKILL.md:18` and `:95`
- **Age**: line 95 dates from a43b19603; falsified by 2df22df96 (2026-11-28 20:31), 23 minutes after the sync 18b998998 (20:08)
- **Effort**: trivial
- **Description**: A "known, do not re-file" statement is now false, and the format table lists neither the new `.lip` reader nor the new `.tri` consumer. Both are decoders of untrusted archive bytes that this audit owns.
- **Evidence**: Line 95: "FaceGen `.egt` / `.tri` have no consumer ... only EGM reaches `apply_morphs`. Re-file only if that claim changes." Line 18: "`crates/facegen/src/` | `.egm` / `.egt` / `.tri` | `byroredux/src/npc_spawn/resumable/runtime.rs` (EGM only)".
  Measured: `byroredux/src/npc_spawn/resumable/runtime.rs:1180` calls `byroredux_facegen::tri::TriSpeech::parse` (`crates/facegen/src/tri.rs:120`); `byroredux/src/systems/dialogue_face.rs:63` calls `FnvLip::parse` (`crates/facegen/src/lip.rs:24`, a zero-run decompressor, new in 2df22df96). `crates/facegen/src/lib.rs` now says "The classic Fallout dialogue path uses the speech difference morphs from `tri::TriSpeech`". `.egt` still has no compositor.
- **Impact**: A parser audit that follows the line treats `.tri` as dead decode and can skip the bounds review of two live readers.
- **Related**: The shared checkout had uncommitted edits to `lip.rs` and `dialogue_face.rs` at conversation start. They were not read; line numbers above are from the snapshot.
- **Suggested Fix**: Narrow line 95 to `.egt`. In the table, add `.lip` and name `TriSpeech::parse` -> `runtime.rs` and `FnvLip::parse` -> `systems/dialogue_face.rs`.

**Checked before filing:** Still holds at b6449ff48, with one rename since the audit: the lip reader is now `FalloutLip` (`FnvLip` is kept as an alias), called as `FalloutLip::parse` in `byroredux/src/systems/dialogue_face.rs`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
