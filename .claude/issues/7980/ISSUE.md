# #7980: TD2-2026-12-09-09: A scalar `lerp` is written twice in the bin (`fog.rs`, `systems/weather.rs`) next to the helper that was made to end this

Labels: low, terrain-exterior, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `byroredux/src/fog.rs:331` (`lerp`), `byroredux/src/systems/weather.rs:89` (`lerp1`); home `byroredux/src/helpers.rs:21` (`lerp_f32x3`)
- **Status**: NEW
- **Age**: weather.rs 2bdbc365f (2026-05-12), fog.rs 94ded998b (2026-07-28)
- **Effort**: trivial
- **Description**: `helpers.rs` explains why the bin has its own `a + (b - a) * t` (glam 0.33.11's `FloatExt::lerp` is `a * (1 - t) + b * t`, not bitwise-identical, and golden-frame captures depend on it) and says it replaced "the three per-file copies". The scalar form was left in two files, under two names. Renderer `volumetrics/noise.rs:62` has a third, in another crate and for a different formula use, which is left alone.
- **Evidence**:
  ```rust
  // byroredux/src/fog.rs:331
  fn lerp(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }
  // byroredux/src/systems/weather.rs:89
  #[inline] fn lerp1(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }
  ```
- **Impact**: The golden-frame reason for one formula applies to scalars too; a future change to either file's formula is invisible to the other.
- **Suggested Fix**: add `pub(crate) fn lerp_f32(a, b, t)` beside `lerp_f32x3` (and let `lerp_f32x3` call it), replace both private fns.

---

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
