# #7728: M39: count BA2 DX10 whole-file floor fallbacks apart from BSA and loose reads (TXS-SRC-004)

**State**: OPEN  **Labels**: enhancement, renderer

Part of #6629 (Phase 2), under #6626. Requirement: [Texture Streaming PRD](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/texture-streaming.md#52-source-reads-txs-src) TXS-SRC-004, recorded **not met** in revision 18 (review round 6, 2026-12-05).

## Problem
TXS-SRC-004 requires a BA2 DX10 record that cannot serve a floor read (a single chunk) to fall back to a whole-file read **and be counted under its own `tex.residency` line**. The fallback is taken, but the count is not separable:

- `TextureRegistry::note_floor_install` (`crates/renderer/src/texture_registry/upload.rs`) keeps one `floors_from_whole_file` counter for every whole-file floor: single-chunk BA2 records, BSA files and loose files alike.
- `tex.residency` prints it as `floor reads: N tail-only, N whole-file (single-chunk BA2 records, BSA, loose)` (`byroredux/src/commands/assets.rs`).
- The test `whole_file_floor_installs_are_counted_apart_from_tail_reads` checks tail reads against whole-file reads, not DX10 fallbacks against the other sources.

So on an FO4 or Starfield session with any loose texture, the DX10 fallback count cannot be read. Nothing counts the DX10 records resolved either, so the PRD's §8 metric *Fallback whole-file reads* (DX10 records read whole ÷ DX10 records resolved) has neither numerator nor denominator.

## Fix
- Tell the floor install which source served it (DX10 tail, DX10 whole-file fallback, BSA, loose), decided in the archive layer (TXS-SRC-003: the renderer sees no archive type, only what it is told).
- Count DX10 records resolved and DX10 records read whole apart from BSA and loose whole-file reads.
- `tex.residency` prints the DX10 fallback on its own line, with the resolved count beside it.
- Extend the registry test so a BSA or loose whole-file install does not move the DX10 fallback count.

## Done when
- `tex.residency` on FO4 `MedTekResearch01` with streaming on prints the DX10 fallback count and the DX10 resolved count on their own line.
- The test above, extended, passes.
- The PRD's §5 table records TXS-SRC-004 as met, and the design (`docs/engine/texture-streaming.md` §2 floor table) drops its "not yet" note.

