# #7760: Memory residency Phase 8: texture filtering anisotropy

Part of #7715. PRD [§9 Phase 8](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/memory-residency.md#9-delivery-sequence).

Configure anisotropic texture filtering settings to balance visual quality and memory bandwidth.

## Acceptance Criteria
- [ ] MRS-TEX-005: Anisotropic filtering level must be configurable via `render.anisotropic_level` setting (values 1, 2, 4, 8, 16)
- [ ] MRS-TEX-006: Frame times with anisotropic filtering enabled must stay within 1 ms of the clean control range on at least three consecutive boot sequences
- [ ] MRS-G-009: Cornell box renders with AF=4 producing at least 15% more detailed textures than AF=1, measurable via `--linear-capture`

**Exit (PRD §9):** A19 and A20's scene are run and their numbers published, passing or not.

## Related
- #7715 (parent)
- #7723 (Phase 7: Starfield wave 2)
- #7719 (Phase 4: bindless texture layout)

## Notes
Anisotropic filtering was left at default (AF=1) in Phase 7. This Phase 8 work configures the settings and measures the impact on both image quality and performance.

## Suggested Fix
Add `render.anisotropic_level` setting (enum: 1, 2, 4, 8, 16, default 1) and wire it through the renderer's sampler state creation. Update the memory budget documentation to account for any additional cache pressure.
