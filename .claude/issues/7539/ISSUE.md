# #7539: FO4-2026-11-29-D1-03: The #6106 refusal retry misses cells applied after the prop tier has latched closed, because their skipped uploads are never counted

Labels: medium,renderer,memory,legacy-compat,game:fo4,bug

From the Fallout 4 audit of 2026-11-29 (`docs/audits/AUDIT_FO4_2026-11-29.md`, not committed yet). Audited at 042bdf374.

- **Severity**: MEDIUM (the same impact class as #6106: statics silently missing for the whole residency)
- **Dimension**: M49 spawn / streaming. This is a shared mechanism (geometry pool; renderer or performance owner), found while checking precombine exterior streaming. It is not FO4-specific.
- **Location**: `byroredux/src/cell_loader/spawn/mesh_instance.rs:857-861` (`if !ctx.mesh_registry.prop_geometry_admission_open() { continue; }`); `crates/renderer/src/mesh.rs` `accumulate_global_geometry`; `byroredux/src/streaming_helpers.rs:1229-1306` and `:1395-1410`; `byroredux/src/streaming/refusal_retry.rs` `note_applied`.
- **Status**: Regression of #6106 (closed; incomplete fix, 92d72f117)
- **Description**: A cell is marked for retry only when `scene_geometry_admission_rejections()` rose during its apply. That counter is incremented only inside `accumulate_global_geometry` (its four increment sites).

  After the first refusal latches `prop_admission_closed`, `prepare_mesh_upload_range` skips every uncached mesh with `continue` before building any upload. `fresh` is empty and nothing calls the registry. This covers REFR meshes and precombine meshes alike.

  Later cells in the same batch therefore report `refused = 0`. `note_applied(coord, 0)` treats them as a clean apply and also erases their retry history. Compaction, the only thing that reopens the tier, waits for the batch to settle, so "every later cell in this batch" is the normal case after the first latch. The per-slice warning and the `full_detail_refusals=` telemetry under-count the same way.

  The same happens to a retried cell that reloads while admission is closed again. It is recorded as clean rather than counted against `MAX_REFUSAL_RETRIES`.
- **Evidence**:
  - `rg scene_geometry_admission_rejections crates/renderer/src` shows increments only in `accumulate_global_geometry`.
  - `rg prop_geometry_admission_open byroredux/src/cell_loader` shows no other counting site on the cell path.
  - #6106 itself described the loss as "every later fresh mesh of that and following cells is refused".
  - The `refusal_retry` unit tests feed counts in by hand, so they cannot see this.
  - This was established by reading the code. A live reproduction needs a device with a small pool.

  Terrain (essential tier) and actor uploads are still counted when their own tiers refuse. A later cell is retried only if one of those happens to be refused too.
- **Impact**: With a pressured pool (FO4 exterior at the default radius 12 is the population #6106 and #6114 name), cells after the latching one keep missing statics until they leave the ring, with no signal. A bake with some meshes admitted or cache-hit and others skipped still reports `count > 0`, so its absorbed REFRs stay suppressed.
- **Related**: #6106, #6092, #6054.
- **Suggested Fix**: Count the skip (a `MeshRegistry` "refused without attempt" note at the `continue`, once per skipped mesh) so `refused_since` sees it. Pin it with a device-free test that a closed prop tier raises the counter on the cell path.

**Checked before filing (042bdf374):** Code premise confirmed: the refusal counter is incremented only inside `accumulate_global_geometry`, which the closed-prop-tier skip never calls. Not reproduced live.

**Regression of #6106** (closed; the fix was incomplete). This is a shared streaming and geometry-pool mechanism, not specific to FO4; it was found by the FO4 audit.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
