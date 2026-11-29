# #7495: TD2-2026-11-28-04: `terrain_patch.rs` hand-writes two global memory barriers that `descriptors::memory_barrier` exists for

https://github.com/matiaszanolli/ByroRedux/issues/7495
labels: low, renderer, sync, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

**Regression of #6963** (closed): a new instance; that fix added no guard.

- **Severity**: LOW
- **Dimension**: 2
- **Location**: `crates/renderer/src/vulkan/terrain_patch.rs:761-776` and `:802-822`; home `crates/renderer/src/vulkan/descriptors.rs` `memory_barrier` `:307-338`
- **Description**: both blocks build one `vk::MemoryBarrier` and call `cmd_pipeline_barrier` with empty buffer and image slices, which is the helper's whole body. The sibling `acceleration/blas_terrain_patch.rs` from the same feature already uses the helper. A grep for `vk::MemoryBarrier::default()` in `crates/renderer/src` finds only these two, the helper, and one test.
- **Divergent history**: none; behaviour is the same.
- **Suggested Fix**: call `memory_barrier` at both sites, keeping the ordering comments, and add a renderer source scan rejecting `vk::MemoryBarrier::default()` outside `descriptors.rs` so a third round cannot happen. `sync.rs:780` and `shader_contract_tests.rs:2338` read this file; check their needles.
- **Age**: 84f04205f (2026-11-21). **Effort**: trivial.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
