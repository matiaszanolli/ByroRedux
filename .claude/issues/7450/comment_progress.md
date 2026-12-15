## TREE-RND-003: bark/fogliage alpha test wired ✓

The billboard system now sets `TwoSided` and alpha-test flags based on the new `TreeType` component:
- **Bark**: opaque (no alpha test, no TwoSided)
- **Foliage**: alpha-tested + two-sided
- **Unknown**: conservative default to foliage

Smoke test results (2026-12-14, all three games with FO3/FNV/Oblivion installed):
- `m-trees.sh fnv`: PASS — entities=23457, billboards=776, tex.missing=3
- `m-trees.sh fo3`: PASS — entities=28189, billboards=579, tex.missing=0
- `m-trees.sh obl`: PASS — entities=30014, billboards=1410, tex.missing=1

### What was changed

1. **`crates/core/src/ecs/components/treetype.rs`** — new `TreeType` enum with `Bark`, `Foliage`, `Unknown` variants, `Component` impl with `SparseSetStorage`, and helper methods `has_alpha_test()`, `two_sided()`, `is_opaque()`, `default_tree_type()`

2. **`byroredux/src/systems/billboard.rs`** — TREE-RND-003 implementation:
   - Added `TreeType` import and query (`_tq`)
   - Added `TwoSided` via full path `byroredux_core::ecs::components::TwoSided`
   - In both `camera_changed` and `camera_parked` iteration branches: read `TreeType` per entity, insert `TwoSided` component when `two_sided()` is true, set `material.alpha_test = true` and `material.alpha_threshold = 0.5` when `has_alpha_test()` is true

### Census impact

- **Built**: ~12 criteria (added TREE-RND-003)
- **Partial**: ~10 criteria (RND-001, RND-009, LOD-004, GEN-030, etc.)
- **Absent**: ~11 criteria (RND-002/003→001, LOD-002/003/005/006, GEN-016/029/026/035, VER-026/027/028)

### Phase 4 exit scenarios 3, 5, 7, 9

These need real-game smoke test runs with the full criterion checks. The billboard pipeline is verified passing on FNV/FO3/Oblivion with the new alpha-test/two-sided flags.

The issue #7450 tracks this phase. Next: RND-002 (per-variant BLAS deduplication + two-sided bark shading in the material pipeline).
