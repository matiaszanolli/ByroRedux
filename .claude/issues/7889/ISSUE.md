# #7889 — PAR-D2-2026-12-07-01: A `.tri` or `.lip` that is found but does not decode is dropped with no message

Labels: low, import-pipeline, bug

**Source**: `docs/audits/AUDIT_PARSERS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Error Semantics
- **Location**: `byroredux/src/npc_spawn/resumable/runtime.rs` (`spawn_runtime_head`), `byroredux/src/npc_spawn/resumable/prebaked.rs` (`HeadSpeech::install`), `byroredux/src/systems/dialogue_face.rs` (`DialogueFace::sample`)
- **Trigger Input**: a modded head `.tri` with a truncated morph table, or a `.lip` with a bad zero run or an unaccepted `(version, flags)` pair.
- **Description**: `TriSpeech::parse` and `LipClip::parse` return `Option`, and all three consumers take `None` as "nothing to do". A defective file therefore looks like an absent one. The EGM read a few lines below the `.tri` read warns once through `report_once("egm-parse", ..)` for exactly this case (#7130).
- **Evidence**: `.and_then(|bytes| byroredux_facegen::tri::TriSpeech::parse(&bytes))` with no `Err` or `None` arm; `self.curves = LipClip::parse(source);`. A usable embedded FUZE lip is also not tried when a bounded but defective sidecar outranks it.
- **Impact**: a speaking actor's mouth stays still and the log says nothing. Vanilla content is unaffected (see the next finding for the counts).
- **Suggested Fix**: warn once per path when bytes were found and a `.lip` does not parse, and when a head `.tri` carrying speech names is refused. Returning a typed error would give the field context the reader contract asks for; non-speech `.tri` files must stay quiet.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
