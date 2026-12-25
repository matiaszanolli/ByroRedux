# #8104 — REN-2026-12-24-D6-02: `texsetNoSpecular` reads the normal map's red channel as gloss

**Labels**: low,renderer,shaders,game:fnv,game:fo3,bug

- **Severity**: LOW while D6-01 holds (latent); MEDIUM once the flag is wired
- **Dimension**: 6
- **Location**: `crates/renderer/shaders/triangle.frag` (gloss-map block)
- **Status**: NEW
- **Description**: With `normalAlphaSpec && texsetNoSpecular` the `else` arm runs, and `glossIdx` is the normal map.
- **Evidence**:
  ```glsl
  if (normalAlphaSpec && !texsetNoSpecular) { ... specStrength *= normalAlphaSpecMask; }
  else if (mat.roughnessMapIndex == 0u) { roughness = mix(1.0, roughness, glossTexel.r); }
  ```
- **Impact**: Slope-dependent roughness noise, and the surface gets more specular, not less.
- **Suggested Fix**: Guard the `else` arm with `!normalAlphaSpec`, or do not set `NORMAL_ALPHA_SPEC_BIT` on the CPU when the flag is set. What No Specular should do to `specStrength` needs a source.

From `docs/audits/AUDIT_RENDERER_2026-12-24.md`, audited at `54a74f89a`. Static reading only unless the evidence says otherwise.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (GLSL/Rust mirrors, sibling passes and parsers)
- [ ] **CANONICAL-BOUNDARY**: Per-game logic stays at the parser to `Material` boundary, not in the shader or renderer (see `/audit-nifal`)
- [ ] **TESTS**: A regression test pins this specific fix
