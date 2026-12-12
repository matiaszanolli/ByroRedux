# Issue #7428: Volumetric Lighting - Confirm roles of FogParam.x, y, z (VLM-HF-001)

## Acceptance Criteria: VLM-HF-001

### Problem
Confirm the roles of `FogParam.x`, `FogParam.y`, and `FogParam.z` behind the fog-power fit in Fallout: New Vegas shader packages.

### Known from SDP analysis (scripts/sdp-fog-term.py)

Analysis of Fallout: New Vegas's `shaderpackage010.sdp` (121 `vs_2_0` shaders) reveals the fog sequence:

```
fog = (1 - clamp((FogParam.x - d) * (1 / FogParam.y), 0, 1)) ^ FogParam.z
```

**Inferred roles (VLM-HF-001):**
- **FogParam.x** = far distance
- **FogParam.y** = far minus near
- **FogParam.z** = power

### What the Power Affects
With the inferred roles, the direction of the power agrees with the GECK *Weather* page's description of Pow. The power enters the fit for authored fog, so it affects exterior haze (**#6776**).

### Acceptance Criteria (not yet met)

#### Criterion 1: Captures varying Pow
- [ ] Original-engine captures at a pinned pose, weather and hour that vary Pow, near and far one at a time, recorded with the values used
- [ ] The captures agree with the inferred roles, or the fit and VLM-HF-001 are corrected
- [ ] The `Phase 0: verify` marker is settled either way

#### Criterion 2: Role confirmation through independent variation
- [ ] Captures that differ only in `Pow` test the role of `z`
- [ ] `Pow` alone cannot test `x` and `y`. That also needs captures that differ only in the far distance, and only in the near distance.

### Current State

#### What's known:
1. **SDP analysis** (scripts/sdp-fog-term.py): 121 vs_2_0 shaders share the fog sequence
2. **Formula**: `fog = (1 - clamp((FogParam.x - d) * (1 / FogParam.y), 0, 1)) ^ FogParam.z`
3. **Inferred roles**: x=far, y=far-near, z=power
4. **Agreement**: Inferred roles agree with GECK *Weather* page description of Pow
5. **Effect**: Power affects exterior haze (#6776)

#### What's missing:
1. **Original-engine captures** - the issue states: "Captures from the original engine, because captures from this engine only show the inferred reading"
2. **Capture varying Pow alone** - needs captures that differ only in Pow
3. **Capture varying far distance alone** - needs captures that differ only in far distance
4. **Capture varying near distance alone** - needs captures that differ only in near distance

### Related Issues

| Issue | Description |
|-------|-------------|
| **#6776** | Power enters the fit for authored fog, affects exterior haze |
| **#666** | Fog branch gates on `fog_params.y > fog_params.x` (fog_far > fog_near) |
| **#2220** | FNV cubic-fog parameters resolved and uploaded every frame |
| **#4773** | Fog params consumed in `record_volumetrics_pass` |
| **#4831 4832** | `fog_params` UBO: `fog_near`, `fog_far`, `fog_clip`, `fog_power` |

### Engine Fog Param Structure (from issue comments)

**CompositeParams.fog_params** (draw.rs build_composite_params):
- `[fog_near, fog_far, fog_clip, fog_power]`

**CameraUBO.screen** `[w, h, fog_near, fog_far]` (assemble_camera_and_lights.rs)

**Fog medium params** (medium_params[3] ← fog_scale_height_meters, temporal_params[3] ← fog_coverage)

### Next Steps (owner-driven)

1. **Obtain original-engine captures** varying:
   - Pow only (far and near fixed)
   - Far distance only (Pow and near fixed)
   - Near distance only (Pow and far fixed)

2. **Analyze captures** to confirm or correct the inferred roles:
   - x = FogParam.x → far distance
   - y = FogParam.y → far minus near
   - z = FogParam.z → power

3. **If roles are corrected**:
   - Update VLM-HF-001 acceptance criteria
   - Update any related engine code that depends on the roles
   - Update PRD documentation

4. **If roles are confirmed**:
   - Mark VLM-HF-001 as verified
   - Record in PRD revision history
   - Remove `Phase 0: verify` marker

### Documentation

This issue requires original-engine capture data that is not available in the ByroRedux repository. The current documentation reflects the SDP analysis and inferred roles, pending capture verification.

### Decision Point

The owner must decide whether to:
- **A**: Obtain original-engine captures and settle the verification
- **B**: Mark VLM-HF-001 as unverified and document the inferred roles as provisional
- **C**: Make engine code changes based on the inferred roles (with appropriate `Phase 0: verify` markers)
