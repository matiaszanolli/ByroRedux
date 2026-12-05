# #7758 — INC-03: dx10_records_resolved comments are broader than the texture-streaming docs

URL: https://github.com/matiaszanolli/ByroRedux/issues/7758
Labels: low,renderer,documentation,doc-rot

**Severity**: LOW
**Dimension**: Tech debt, doc rot
**Location**: `crates/renderer/src/texture_registry/mod.rs` (`StreamCounters::dx10_records_resolved`); `crates/core/src/ecs/resources/mod.rs` (`TextureResidencyTelemetry::dx10_records_resolved`)
**Source**: `docs/audits/AUDIT_INCREMENTAL_2026-12-05.md`, INC-03. Follow-up to #7728.

## Description
PRD `texture-streaming.md` revision 22 and design `texture-streaming.md` §9 say "resolved" counts first uploads that the texture resolve path queues from a DX10 record, and that the sun sprite and loading-screen art are not counted. Both code comments are broader: every first upload read from a DX10 record while streaming.

## Evidence
`asset_provider/texture.rs` holds the only call of `mark_queued_dx10_record`. `loading_screen.rs` and `scene/world_setup.rs` upload through `load_dds*`.

## Impact
A reader of the code gets a different denominator from a reader of the docs. The fallback count is unaffected.

## Suggested fix
Name the resolve path in both comments.

## Completeness Checks
- [ ] **SIBLING**: The `mark_queued_dx10_record` doc comment and the `tex.residency` output checked for the same wording
