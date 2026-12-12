# ReSTIR Reservoir Claim Race (Issue #7958)

## Problem

The ReSTIR (Reuse of Ray Shadows and Indirect Lighting) reservoir claim mechanism in `triangle.frag:4703-4715` has a race condition where two runs with the same seed and identical data can produce different results.

### Root Cause

The claim and store operations are not atomic:

```glsl
uint claimKey = floatBitsToUint(max(worldDist, 0.0));
uint priorClaim = atomicMin(reservoirClaim[pixelIdx], claimKey);
if (claimKey <= priorClaim) {
    reservoirsCurr[pixelIdx] = rc;
    directUnshadowed[pixelIdx] = uvec2(
        packHalf2x16(unshadowedU.rg),
        packHalf2x16(vec2(unshadowedU.b,
    ...));
}
```

If a farther fragment runs its `atomicMin` first (wins with `0xFFFFFFFF`), and the nearer fragment then also wins, both fragments store to `reservoirsCurr` and `directUnshadowed`. The order in which these stores land is undefined.

### Impact

- **8,577 pixels differ** between two identical runs on the bike scene (84.27% of pixels differ by >5%)
- Differences concentrate on shaded areas lit through ReSTIR and where geometry overlaps
- Fender tiles (A11) and porch wall are affected
- Sunlit ground remains bit-identical
- **Same-seed captures stop reproducing** - M-LIGHT A11 gate (RLT-IBL-012) fails due to this variance
- **Shadows can be wrong for a frame** on surfaces that overlap themselves
- **Losing fragments cost shading work** - already counted in #5765's measured cost

### Affected Code Paths

1. **Temporal reuse** (triangle.frag:4018-4024) - checks surface ID, plane distance and normal; reset pixels show short-history shadow estimate
2. **Spatial reuse** (triangle.frag:4255-4265) - reset spreads to neighboring pixels
3. **Shadow filter** (shadow_filter.comp:89-100) - accepts slot when surface ID matches visible pixel's mesh ID; does NOT compare distance

### Fix Options (Owner's Choice)

#### Option A: Fragment-shader interlock (`VK_EXT_fragment_shader_interlock`, `GL_ARB_fragment_shader_interlock`)

- Restructure `main()` into a function with interlocked section at the end
- Plain compare-and-store against claim word replaces `atomicMin` inside interlocked section
- Move `main()` body into a function; end `main()` with one short interlocked section
- **Device support**: RTX 4070 Ti (NVIDIA 580.196.07), RADV on same machine
- **Cost**: serialises overlapping fragments over compare-and-store only; unmeasured

#### Option B: Two-phase claim with resolve pass

- Every claiming fragment appends reservoir+U to bounded per-frame candidate buffer
- Compute 64-bit `atomicMin` of `(distance bits << 32) | candidate index` on claim word
- Compute pass after main pass copies winning candidate into `reservoirsCurr` and `directUnshadowed`
- **Device support**: 4070 Ti reports `shaderBufferInt64Atomics` (Vulkan 1.2 core)
- **Costs**: 
  - Claim word grows from 4 to 8 bytes per pixel per frame-in-flight slot
  - Each candidate is 44 bytes (~91 MB at 1080p for 4 candidates per pixel)
  - One more pass

#### Option C: Mitigation - distance check in filter

- Compare slot's `histLenAndDepth.y` with visible pixel's distance in `shadow_filter.comp`
- Removes same-frame wrong correction (item 3 only)
- **Does not fix nondeterminism** - pixels still vary between runs

### Related Issues

- **#5765** - introduced the claim mechanism
- **#6249** - added filter's ownership test and names the torn slot
- **M-LIGHT A11** (RLT-IBL-012) - waiting on this fix or owner declaring fender tiles as noise

### Recommendation

**Option A** (fragment-shader interlock) is recommended for its determinism and reasonable cost, though it requires:
- Extension in `create_logical_device`'s feature list
- `VkPhysicalDeviceFragmentShaderInterlockFeaturesEXT` in feature chain
- Either skip devices without it or provide non-interlock SPIR-V variants

Before landing, run `BYRO_VALIDATION=1` and measure main-pass cost at Third Rail and Atomic Wrangler poses (as used in #5765).

### Current Status

The renderer does not currently enable the interlock extension. Enabling it needs:
1. The extension in `create_logical_device`'s list
2. `VkPhysicalDeviceFragmentShaderInterlockFeaturesEXT` in the feature chain
3. A `missing_required_features` entry to skip devices without it (similar to how ray query devices are handled today)
