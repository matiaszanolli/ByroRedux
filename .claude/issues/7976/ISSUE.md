# #7976: TD2-2026-12-09-05: Half-float decode is written four ways; two copies skip Inf/NaN

Labels: low, nif-parser, nif, renderer, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/nif/src/import/mesh/decode.rs:7` (`half_to_f32`) wrapped by `crates/nif/src/blocks/tri_shape/mod.rs:100`; `crates/renderer/src/vulkan/cloud_noise/metrics.rs:207` (`half`); `crates/renderer/src/vulkan/sky_cube/filter/tests.rs:301-310` (closure); against `crates/renderer/src/vulkan/context/linear_capture.rs:440` (`half::f16::from_bits(bits).to_f32()`)
- **Status**: NEW
- **Effort**: trivial
- **Description**: The `half` crate is a workspace dependency (`Cargo.toml:223`) and `renderer` already uses it. `nif` hand-writes a 25-line binary16 decoder, and its doc comment says it is "re-declared so `import/mesh.rs` doesn't depend on a `pub(crate)` export", while `tri_shape` re-wraps it with a doc that says the opposite way round (#945). Two renderer test and metrics paths hand-roll a shorter decoder.
- **Evidence**:
  ```rust
  // renderer/src/vulkan/cloud_noise/metrics.rs:207  and  sky_cube/filter/tests.rs:301
  let exponent = i32::from((bits >> 10) & 31);  let mantissa = f32::from(bits & 1023);
  if exponent == 0 { mantissa * 2.0f32.powi(-24) } else { (1.0 + mantissa / 1024.0) * 2.0f32.powi(exponent - 15) }
  // exponent == 31 (Inf/NaN) is read as 2^16 * (1 + m/1024), a finite number
  // renderer/src/vulkan/context/linear_capture.rs:440
  let value = half::f16::from_bits(bits).to_f32();
  ```
- **Impact**: The two renderer copies turn an Inf or NaN texel into a large finite number, which a metrics or filter test would then average as data. The nif pair carries two doc comments that describe each other as the canonical one.
- **Suggested Fix**: replace the two renderer copies with `half::f16::from_bits(bits).to_f32()` (no new dependency). In `nif`, either do the same (add `half` to `crates/nif/Cargo.toml`) or keep `import::mesh::half_to_f32` as the one function and delete the `tri_shape` wrapper by pointing `bs_geometry.rs:34` and `collision/shape_mesh.rs:214` at it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
