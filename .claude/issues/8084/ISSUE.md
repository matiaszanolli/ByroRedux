# #8084: TD7-2026-12-23-01: The radiance-cache update pass's block-order constants are copied into a CPU mirror test that does not pin the shader

Labels: low, renderer, shaders, test-gap, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/shaders/radiance_cache_update.comp:56-64`; `crates/renderer/src/vulkan/radiance_cache.rs:821-832`
- **Status**: NEW
- **Age**: 8f2fc9ac4, 2026-12-17
- **Effort**: trivial
- **Description**: `updateBlockOfThread` shuffles the update blocks with `l -> (a * l + h) mod n`. The shader holds six literals: the two hash multipliers `2654435761u` and `2246822519u`, and four per-frame multipliers `4294967291ul / 4294967279ul / 4294967231ul / 4294967197ul`. The shader comment says "A CPU mirror in vulkan/radiance_cache.rs tests pins the constants and the bijection." The mirror retypes all six (`UPDATE_ORDER_MULTIPLIERS`, `frame.wrapping_mul(2654435761)`, `h.wrapping_mul(2246822519)`) and proves the bijection on its own copy. The only test that reads the update shader's text (`update_dispatch_covers_every_block`) checks the `local_size` line and nothing else. So the "pins the constants" claim is false.
- **Evidence**: `grep -rn 4294967 crates/renderer` finds only the shader and the mirror. The bijection needs `a` coprime with the thread count `n`; the shader comment argues it because each `a` is prime and above every thread count.
- **Impact**: Retuning a multiplier in the shader (or replacing one with a composite) can drop or repeat update blocks, which is the exact failure the mirror exists to catch. The mirror stays green because it tests its own copy. Nothing is wrong today.
- **Suggested Fix**: In `update_dispatch_covers_every_block` (or a sibling), `include_str!` the shader and assert it contains each mirror literal (`format!("{a}ul")` for the four multipliers, plus the two `u` hash constants). Then the shader's claim becomes true. Alternatively move the six numbers to `shader_constants_data.rs` (the generator has no `ulong` define kind today, so the text pin is cheaper).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
