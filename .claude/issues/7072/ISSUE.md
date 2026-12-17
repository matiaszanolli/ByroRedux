# #7072 — M-LIGHT RCG Phase 1: the radiance cache on the Cornell harness
Labels: enhancement, renderer, shaders. State: OPEN. Part of #7069. Depends on #7070 (Phase 0).

PRD: docs/prd/radiance-cache-gi-coverage.md §9 Phase 1.

Scope: the cache on the Cornell harness, footprint gate untouched:
RCG-CACHE-001..004, -006 (shared GLSL include, outgoing radiance with main-pass material shading, clean-room provenance, CPU reference of hash + level function, descriptor and GPU-struct contracts);
RCG-LOD-001, -003, -004 (level function part of cache key: camera distance only, named constants);
RCG-UPD-001, -002, -004 (sparse update paths, capped-history resolve with stale eviction, same scene as main pass);
RCG-MEM-001, -002 (memory-budget row, occupancy + overflow reporting);
RCG-PERF-001, -002 (timer brackets, GpuRayBudget fields);
RCG-DBG-001 (level and hit debug view);
RCG-VAL-005 (receding-plane lab).

Exit: A7 published at tiers 1-3 on the box rung split by region; memory-budget row and both bench brackets exist; numbers Phase 1 owes published (RCG-LOD-001 band, RCG-LOD-002 threshold, RCG-UPD-002 frame count, RCG-VAL-003 budget, RCG-PERF-004 figure).
