# #8068: TD2-2026-12-23-06: the ground-cover passes re-spell `pipeline::create_compute_pipeline` and `load_shader_module`

Labels: low, renderer, terrain-exterior, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/renderer/src/vulkan/groundcover_models.rs:455-497` (own `read_spv` module + pipeline + `destroy_shader_module`), `groundcover/construct.rs:568,595`, `groundcover_bench.rs:790,807` (bare `ComputePipelineCreateInfo::default()`), `groundcover_bench.rs:970` (`create_shader_module`, a second `load_shader_module`); home `crates/renderer/src/vulkan/pipeline.rs:17,58`
- **Status**: NEW (origin: #1751 / TD2-002 consolidated bloom / ssao / volumetrics / skin_compute; 26 call sites use the helper, the ground-cover files are the only remainder)
- **Age**: bench 40b5c5b6a (2026-09-06), models aabd99a05 (2026-09-24); helper 69a19c55c (2026-06-26)
- **Effort**: small
- **Description**: `groundcover_models.rs` is the helper's exact shape (load module, make one compute pipeline against a layout, free the module on both paths) written out by hand with `read_spv` instead of `load_shader_module`. The other four sites take a shared `vk::ShaderModule` (so the helper's load-and-destroy does not fit as is) and `groundcover_bench.rs` adds `SpecializationInfo`. `descriptors.rs`'s guard `passes_build_layouts_writes_and_teardown_through_the_shared_helpers` covers bindings, writes, samplers and image infos but not pipeline or module creation, which is why this stayed.
- **Suggested Fix**: `groundcover_models.rs` and `create_shader_module` move to the existing helpers now; for the other sites add `create_compute_pipeline_from_module(device, cache, module, entry, layout, spec: Option<&SpecializationInfo>, name)` in `pipeline.rs` (the existing function becomes its caller) and extend the descriptors guard with a `ComputePipelineCreateInfo::default()` / `create_shader_module(` needle and an allowlist.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
- [ ] **DROP**: Shader modules and pipelines are still destroyed on both the success and the error path, in reverse creation order
