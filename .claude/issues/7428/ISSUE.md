# #7428: Volumetric Lighting: confirm the roles of FogParam.x, y and z behind the fog-power fit (VLM-HF-001)

State: OPEN

Part of the [Volumetric Lighting PRD](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/volumetric-lighting.md) (#6729). The text referred to here is revision 38, approved 2026-11-26 and not yet committed when this was filed, so the linked file may be older.

## What is known
`scripts/sdp-fog-term.py` over Fallout: New Vegas's `shaderpackage010.sdp` shows 121 `vs_2_0` shaders sharing one fog sequence: `fog = (1 - clamp((FogParam.x - d) * (1 / FogParam.y), 0, 1)) ^ FogParam.z`. VLM-HF-001 reads `x` as the far distance, `y` as far minus near and `z` as the power. The shader does not name them; the roles are inferred from the arithmetic. With those roles, the direction of the power agrees with the GECK *Weather* page's description of Pow. The power enters the fit for authored fog, so it affects exterior haze (#6776).

## What would settle it
Captures from the original engine, because captures from this engine only show the inferred reading.
- Captures that differ only in Pow test the role of `z`.
- Pow alone cannot test `x` and `y`. That also needs captures that differ only in the far distance, and only in the near distance.

Revision 38 says two captures that differ only in Pow would settle all three roles. That is too strong; this issue states the full set.

## Acceptance Criteria
- [ ] VLM-HF-001: original-engine captures at a pinned pose, weather and hour that vary Pow, near and far one at a time, recorded with the values used
- [ ] The captures agree with the inferred roles, or the fit and VLM-HF-001 are corrected; the `Phase 0: verify` marker is settled either way

