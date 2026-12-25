# #8099 — REN-2026-12-24-D7-01: SVGF memory is billed at 48 B/px; the images take 64 B/px

**Labels**: medium,renderer,memory,bug

- **Severity**: MEDIUM
- **Dimension**: 7 (also 5)
- **Location**: `crates/renderer/src/vulkan/svgf.rs` (`SVGF_BYTES_PER_PIXEL`); `docs/engine/memory-budget.md` § SVGF
- **Status**: NEW (side effect of the #8014 fix commits)
- **Description**: `svgf_atrous_{i}_{pp}` is created with `INDIRECT_HIST_FORMAT`, now `R16G16B16A16_SFLOAT`. The constant still counts it at 4 B.
- **Evidence**: `(8 + 8 + ATROUS_PING_PONG_IMAGES * 4) * MAX_FRAMES_IN_FLIGHT` = 48; actual (8+8+2×8)×2 = 64. `bytes_per_pixel_matches_documented_memory_budget` asserts 48, and the doc table lists the pair as B10G11R11.
- **Impact**: Under-billed by 16 B/px (about 33 MB at 1080p, 133 MB at 4K), and the BLAS residency reservation is short by the same amount. Real totals are about 133 / 236 / 531 MB, not 99.5 / 177 / 398.
- **Suggested Fix**: Count 8 B for the pair (better, derive from the format) and update the test, the doc table, the roll-up row and totals. Keeping the pair at B10G11R11 instead needs its own shader qualifier and a check against #8014.

From `docs/audits/AUDIT_RENDERER_2026-12-24.md`, audited at `54a74f89a`. Static reading only unless the evidence says otherwise.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (GLSL/Rust mirrors, sibling passes and parsers)
- [ ] **TESTS**: A regression test pins this specific fix
