# #7518: TD5-2026-11-28-01: the variable-stride bone-palette debt still points at shipped M29.5 and closed #1135 / #1794; no open issue owns it

https://github.com/matiaszanolli/ByroRedux/issues/7518
labels: low, renderer, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 5 - Stale Markers
- **Location**: `crates/core/src/ecs/components/skinned_mesh.rs:49-51`; `crates/renderer/src/vulkan/scene_buffer/constants.rs:65-69`; `crates/renderer/src/vulkan/context/mod.rs:51-52`; `crates/renderer/src/vulkan/scene_buffer/upload.rs:336-338`; related log text with no number at `crates/core/src/ecs/resources/skin_slot_pool.rs:180`
- **Age**: 835793c713 (2026-05-17), a3c2836a6e (2026-05-28); both older than 6 months or within days of it. **Effort**: trivial
- **Description**: Three doc comments call variable-stride packing "M29.5" the proper structural fix "until that lands". ROADMAP.md:488 lists M29.5 (GPU bone-palette compute, Session 40) as done, and it did not include packing. `skinned_mesh.rs` also says the waste is "tracked at #1135" (CLOSED). `upload.rs` calls the full-slot copy "the separate #1794 remainder" (CLOSED). #1794's body says "no live tracker owns the packing work", and none was filed.
- **Evidence**: `skinned_mesh.rs:49` "Variable-stride packing (M29.5 GPU palette dispatch) is the proper fix for the per-mesh padding waste tracked at #1135". `gh issue view 1135` and `1794` are both CLOSED. A search of all issue states for "variable-stride bone palette" returns #1794, #1135, #1094 and #1284, all CLOSED.
- **Impact**: A reader assumes the work is scheduled or already shipped. The skinning cap (`MAX_TOTAL_BONES` / `MAX_BONES_PER_MESH`) is the documented limit that has already been raised several times.
- **Related**: #1135, #1794, #1284, #3665.
- **Suggested Fix**: File one open issue for the packing work (or record it as declined) and re-point the four comments at it. Drop the "M29.5" label.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
