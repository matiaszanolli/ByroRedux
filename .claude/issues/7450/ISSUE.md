# #7450 — SpeedTree geometry Phase 4: forests

State: OPEN (fetched 2026-12-14). Part of #7445. PRD `docs/prd/speedtree-geometry.md` §9 Phase 4.

## Scope (from the PRD)

Starts after the Phase 3 exit (#7449, closed 2026-12-14) and depends on the Q4 placeholder fix.

Requirements in this phase: TREE-RND-001…009 (007: still trees and its design),
TREE-LOD-001…006, TREE-GEN-016, 024, 025, 026, 029, 030 and 035, TREE-VER-025…028.
Exit: scenarios 3, 5, 7 and 9 pass.

Research closing in this phase: #7462 (how the original shades moving trees).

## Acceptance criteria

30+ criteria, grouped:
- **Renderer** (TREE-RND-001…006, 008, 009): imported-scene types, shared buffers/BLAS per variant,
  bark opaque + two-sided alpha-tested foliage, motion vectors for moving vertices, TLAS parity,
  TLAS instances for shadow/indirect/reflection rays, cutout on every ray, cutout-skip exhaustion.
- **Still trees** (TREE-RND-007): the tree design's statement of how ray tracing represents wind,
  a numeric drawn-vs-traced offset limit, and a self-shadow test.
- **LOD** (TREE-LOD-001…006): reference billboard beyond the full-tree distance, complementary tiers,
  a reduced geometry level, both distances as settings, ring handover tolerance, budgets measured.
- **Generation** (TREE-GEN-016, 024, 025, 026, 029, 030, 035): optional full trees, residency cap,
  baseline after streaming, cell-load budget, original-vs-modified classification, no geometry hole.
- **Verification** (TREE-VER-025…028): coverage report, frame-cost procedure, placeholder-vs-placeholder
  control run, GPU clock sampling.

## Blockers to check

- Q4 placeholder fix (a separate bug fix) — must be done first.
- #7462 (research) closes in this phase.
