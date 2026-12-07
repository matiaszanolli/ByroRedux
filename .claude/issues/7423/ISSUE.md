# Starfield material maps Phase 3: ambient occlusion

Part of #7419. Depends on #7422. PRD [§9 Phase 3](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/starfield-material-maps.md#9-delivery-sequence), [§5.4](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/starfield-material-maps.md#54-ambient-occlusion-smm-ao).

Authored occlusion darkens only light that no ray has already occluded. At approval, `triangle.frag` applied SSAO to three such terms: the untraced share of exterior sky diffuse, the Skyrim directional ambient cube and flat ambient. Phase 0 completes that list. The acceptance viewer may not reach all of them; record which terms A6 exercised.

## Acceptance Criteria
- [ ] SMM-AO-001: occlusion changes only the listed terms, never direct light or traced bounce light; with SSAO it takes the lower value, never the product, and the term's floor applies to the result (`material_occlusion_combines_with_ssao_in_one_place`)
- [ ] SMM-AO-002: a material with no occlusion source is lit as before
- [ ] SMM-SRC-010: occlusion's texture and replacement come from one layer
- [ ] SMM-SRC-001 / SMM-SRC-002 / SMM-SRC-006 / SMM-SRC-007: source resolution, loose parity, precedence and the Absent fallback hold for occlusion
- [ ] SMM-SRC-003 / SMM-SRC-004 / SMM-SRC-005: occlusion follows the recorded rules; where a replacement or precedence rule is missing, the affected materials stay Absent
- [ ] SMM-SRC-008 / SMM-SRC-011: the suffix leaves the parked list with its guard passing, and an unloadable Map shades as Absent
- [ ] SMM-SRC-009: if verified and not yet done, Starfield `TXST` slots fill the occlusion role (SHOULD)
- [ ] SMM-GPU-001 / SMM-GPU-002 / SMM-GPU-003 / SMM-GPU-004: the role meets the lane, gating, upload and wanted-level rules
- [ ] SMM-OBS-001 / SMM-OBS-002 / SMM-OBS-006: `mat.dump`, `tex.missing` and the reach test cover occlusion
- [ ] SMM-OBS-003: the occlusion view shows the value applied to ambient terms after the combine and floor

**Exit:** PRD [§7.2](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/starfield-material-maps.md#72-acceptance) A1–A3 and A6–A8 pass, and occlusion reach is published in ROADMAP.

