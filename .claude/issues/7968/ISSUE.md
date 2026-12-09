# #7968: TD3-2026-12-09-01: VRAM rough-budget row still bills the ReSTIR reservoirs at 44 B/px; the page's own formula and the code say 48 B/px

Labels: medium, renderer, memory, tech-debt, documentation, doc-rot

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: MEDIUM (stale GPU size claim in prose that `gpu_material_size_claims` cannot see; the row feeds the
  published ~2.37 GB / ~5.35 GB totals)
- **Dimension**: 3 Stale docs
- **Location**: `docs/engine/memory-budget.md:2130` (row "ReSTIR reservoirs + claim + unshadowed tails (44 B/px, 2 FIF, #6035)", "~182 MB (1080p)" / "~730 MB (4K)")
- **Status**: NEW
- **Age**: 9762d9fa2 (#6035, 2026-10-20) wrote 44 B/px when the record was 32 B (32 + 4 + 8). #6250 grew `RESERVOIR_STRIDE`
  to 36 and only the formula section (`:911-922`) was updated.
- **Effort**: trivial
- **Description**: `crates/renderer/src/vulkan/restir.rs` computes `RESERVOIR_BYTES_PER_PIXEL_PER_SLOT = RESERVOIR_STRIDE (36) +
  CLAIM_STRIDE (4) + UNSHADOWED_STRIDE (8) = 48`, and `memory-budget.md:911-922` states **48 B/px**, 199.1 MB at 1080p and
  796.3 MB at 4K (2 FIF). The summary table row at `:2130` still says 44 B/px, ~182 / ~730 MB.
- **Evidence**: `grep -n "44 B/px" docs/engine/memory-budget.md` gives `:2130`; `restir.rs:44,47,58,65-66`;
  2 073 600 px x 48 x 2 = 199.1 MB, x 44 x 2 = 182.5 MB.
- **Impact**: The "Estimated total" row is low by ~17 MB (1080p) / ~66 MB (4K). The doc contradicts itself, and audits are
  told to treat it as authoritative.
- **Suggested Fix**: Change the row to 48 B/px, ~199 MB / ~796 MB and re-sum the total row.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: If a guard can see this class, extend it in the same commit
