# #8097 — REN-2026-12-24-D5-01: Geometry read-back destroys its staging buffer even when the copy may still be pending

**Labels**: medium,renderer,memory,bug

- **Severity**: MEDIUM (by impact alone higher; rated down for the narrow trigger, as #4882 and #7905 were)
- **Dimension**: 5 (lifecycle)
- **Location**: `crates/renderer/src/mesh/geometry_ssbo.rs` (`read_runs_back`)
- **Status**: NEW
- **Description**: `read_range_to_host` submits a one-time copy into `readback`. A failed submit or fence wait is "may be in flight", and the closure's `?` still reaches the unconditional destroy. The siblings `copy_bytes_range` and `create_device_local_buffer` check `may_be_in_flight` and `mem::forget`.
- **Evidence**:
  ```rust
  })();
  readback.destroy(ctx.device, ctx.allocator);
  result.map(|()| total)
  ```
- **Impact**: The buffer and its allocation can be freed and reused while the GPU still writes them. Reachable only on the read-back rebuild path (low budget or `BYROREDUX_GEOMETRY_REBUILD_READBACK=1`) plus a failing wait.
- **Suggested Fix**: Forget the buffer when `may_be_in_flight`, otherwise destroy it (or use `release_after_failed_submit`). The #7905 source scan lists init walks only.

From `docs/audits/AUDIT_RENDERER_2026-12-24.md`, audited at `54a74f89a`. Static reading only unless the evidence says otherwise.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (GLSL/Rust mirrors, sibling passes and parsers)
- [ ] **UNSAFE**: If the fix adds `unsafe`, a safety comment states the upheld invariant
- [ ] **DROP**: If Vulkan objects change, teardown is still reverse-order correct
- [ ] **TESTS**: A regression test pins this specific fix
