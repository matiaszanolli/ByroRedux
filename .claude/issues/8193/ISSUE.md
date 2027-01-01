# REN-2026-12-31-D10-01: [working tree] A fresh ReSTIR selection can drop a visible point light

[GitHub issue #8193](https://github.com/matiaszanolli/ByroRedux/issues/8193) · high, renderer, bug, shaders

**Scope** Local snapshot based on `b0debaa2a`, modified file only, `triangle.frag` blob `3c515c572`. This change is absent from that commit.

The new solid-angle weight squares the legacy falloff exponent as a length. The source radius is in `params.y`. Both compiled triangle variants load component zero of member three for this calculation. The multiplication happens after the luminance floor and can put a positive selection below the final rejection threshold.

**Location** `crates/renderer/shaders/triangle.frag` (`shade_fragment`, `w_i`, `restirPHat`, `restirW`), `byroredux/src/render/lights.rs` (`gpu_light_from_emitter`), `crates/renderer/src/vulkan/volumetrics/combustion.rs` (`combustion_light_from_moment`)

## Evidence

Take a fresh interior pixel with no history or substrate and one visible shadow-casting point light that passed the contribution gate. For `params.xy = (1, 10)`, distance 200 world units and unshadowed RGB (0.01, 0.01, 0.01), the new score is 0.01π/200² ≈ 7.85×10⁻⁷. It fails `restirPHat > 1e-6`. The direct add was skipped, W stays zero, the visibility block is skipped and the new ratio contributes zero. The previous single-light estimate was 0.01. Radius 10 gives 7.85×10⁻⁵ in this example. The temporal and spatial re-evaluations still use plain luminance.

## Impact

A newly visible surface can lose direct light even without an occluder. The branch applies to authored and combustion point lights. This is an arithmetic counterexample. Its prevalence in game scenes remains unmeasured.

## Suggested fix

Use the canonical source radius and preserve valid low-weight selections through normalization. Test a single light across distances and a mixed cluster with reuse and the normal weight clamp. Rebuild both variants.

**Related** #6537, #3575, #4940. The soft-shadow guard checks only the two `lightDiskRadius` definitions. `fresh_estimate` omits distance and the final threshold.

## Completeness Checks
- [ ] **SIBLING** Verify both triangle variants and the reuse paths against the host light layout.
- [ ] **TESTS** Exercise one unoccluded light at several distances with and without history.

Source audit `docs/audits/AUDIT_RENDERER_2026-12-31.md` · REN-2026-12-31-D10-01 · Ray Queries
