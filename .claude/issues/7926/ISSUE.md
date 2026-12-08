# #7926 — TD7-2026-12-07-01: The radiance-cache CPU mirror keeps its own copy of the three LOD constants

Labels: low, renderer, shaders, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `crates/renderer/src/radiance_cache.rs` (`RADIANCE_CACHE_SCENE_SCALE`, `RADIANCE_CACHE_LOGARITHM_BASE`, `RADIANCE_CACHE_LEVEL_BIAS`), `crates/renderer/src/shader_constants_data.rs`
- **Age**: 2797edd13, 2026-12-07
- **Effort**: trivial
- **Description**: The constants were promoted into `shader_constants_data.rs`, which the shader header is generated from. The mirror module still defines its own three, and its module doc still says it will re-export them "at which point" they are promoted. Its tests exercise only the Rust copy, and its functions have no production caller.
- **Evidence**: Both files declare `16.0`, `2.0` and `1.0`. No test compares them.
- **Impact**: Refitting the level scheme (which REN-2026-12-07-D2-02 asks for) changes the shader and leaves the mirror's tests green on the old values.
- **Related**: REN-2026-12-07-D2-02
- **Suggested Fix**: Replace the three definitions with `pub use crate::shader_constants::…` and correct the module doc.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- REN-2026-12-07-D2-02: #7893
