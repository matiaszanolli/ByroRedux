# #7905 — SAFE-2026-12-07-01: One-time-submit init walks outside `initialize_layouts` destroy on any failure, ignoring the in-flight class

Labels: low, renderer, vulkan, safety, bug

**Source**: `docs/audits/AUDIT_SAFETY_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 3 (resource lifetime)
- **Location**: `crates/renderer/src/vulkan/radiance_cache.rs:140`; `crates/renderer/src/vulkan/restir.rs:108`; `crates/renderer/src/vulkan/exposure.rs:163-164`; `crates/renderer/src/vulkan/placeholder.rs:102` and `:154`
- **Description**: The #4891 rule is that after a failed one-time submit, resources are destroyed only on `OneTimeCommandError::NotSubmitted`; if the commands may be in flight they are forgotten (`texture::release_after_failed_submit`). These init walks submit through `with_one_time_commands` and then destroy on every error.
- **Evidence**:
  - `radiance_cache.rs`: `initialize_buffer` (a one-time submit) is wrapped in `try_or_cleanup!`, which calls `$partial.destroy` unconditionally. The macro's SAFETY comment (`vulkan/mod.rs:10`) says nothing has been bound to an in-flight command buffer, which does not hold for a failed fence wait.
  - `restir.rs` `new()`: `Self::zero_fill(...)?` drops the local `buffers`. They go through `GpuBuffer::Drop`, which destroys them and also hits `debug_assert!(false, "GpuBuffer leaked into Drop...")`. (`recreate_on_resize` at line 291 keeps its buffers in `self` and is not affected.)
  - `exposure.rs`: `if let Err(error) = resource.initialize(..) { resource.destroy(); ... }`.
  - `placeholder.rs`: `p.destroy` after `clear_and_transition` fails. The SAFETY comments state that the submit "either failed to record or waited on its own fence" and "never reached the GPU". A `maybe_in_flight` return satisfies neither.
  - The guard `no_initialize_layouts_caller_destroys_without_the_in_flight_check` (`vulkan/texture.rs:2139`) scans only `.initialize_layouts(` call sites, so it cannot see any of these.
- **Impact**: Very small in practice. The path needs `queue_submit` or the init fence wait to fail (device loss or OOM). Destroying after device loss is legal, and a submit that failed with OOM does not execute; the remaining case is an OOM from `vkWaitForFences` with the work still pending. This is hardening, plus SAFETY comments that claim more than the code guarantees. The ReSTIR path can also turn the original error into a debug-build panic.
- **Related**: #4891, #5270, #6063, #5947, #5201, #6146, #6348 (same class, all closed; none covers these sites). A neighbouring, different weakness: SSAO `initialize_ao_images` failure only warns and continues (`context/init_stages.rs:556`, `context/resize.rs:514`), leaving AO images bound while still `UNDEFINED`.
- **Suggested Fix**: Route these sites through `release_after_failed_submit`, or add a `try_or_cleanup!` variant that checks `OneTimeCommandError::may_be_in_flight`. Extend the guard to every `with_one_time_commands` caller that destroys on error. `restir.rs:388` has a text-scan test on the `zero_fill(...)?;` line that must change in the same commit.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
