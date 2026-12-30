# #7951 — LMC Phase 7: a field-by-field catalog of saved identities and the save design's stable_form_id section

Labels: documentation, enhancement, save-load

Part of #6676 (LMC Phase 7). Carried from the Portable Save References PRD, which the owner superseded by LMC-SAV-002 to -004 on 2026-12-09 (#7258; its PSR-ID-001 and PSR-ID-004, and #7255's open criteria).

LMC Phase 7 saves every marked FormID column as a stable identity (`byroredux_core::stable_form_id`), and `byroredux/src/save_io/stable_form_id_guard_tests.rs` places each registered **column** in a `STABLE` or a `NO_FORM_IDS` list. No catalog says, **field by field**, which values inside a column are plugin records and which are runtime-created ids, entity handles, pool indices, sentinels or ordinary integers. [`docs/engine/portable-save-reference-inventory.md`](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/portable-save-reference-inventory.md) began that catalog on 2026-11-15. It is still IN PROGRESS, and it predates slice 3, which made its pre-reload rows stable.

## Acceptance Criteria
- [ ] Every row `byroredux/src/save_io/registry.rs::build_save_registry` registers is walked through its serialized type, nested types and custom codecs. Each identity-carrying field gets one class: plugin record, runtime-created id, entity handle, pool index, sentinel or null, or ordinary integer.
- [ ] Each class keeps its own meaning on load. A runtime-created id or a sentinel is never read as a plugin record. Every field the catalog calls one of these is pinned by a test.
- [ ] The inventory's status moves to complete and is re-checked at HEAD, and its `docs/engine/index.md` row follows.
- [ ] `docs/engine/save-load-roundtrip.md` gains a section on the `stable_form_id` conversion path and the column guard. The section also covers how it relates to `register_component_codec` / `SaveError::UnownedFormId`, which remain the actor-value path.
