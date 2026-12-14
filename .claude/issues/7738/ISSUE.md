# Cell-skinned statics verify: what solver moves BSClothExtraData models? (CSS-NG-001)

- **Issue**: [#7738](https://github.com/matiaszanolli/ByroRedux/issues/7738)
- **Severity**: LOW
- **Labels**: `documentation,low,game:fo4,game:starfield,nifal,physics`
- **Filed**: 2026-12-05

> Immutable snapshot of the issue **as filed** (TD10-001 / #1156). GitHub is authoritative
> for current state — query `gh issue view 7738 --json state`.

---

Part of #7536. Phase 0 verify item of the [Cell-Placed Skinned Statics PRD](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/cell-skinned-statics.md); census [§5](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/cell-skinned-census.md#5-how-the-source-engine-moves-the-bones). Does not block Phase 1.

## Question
What does the source engine run on `BSClothExtraData` to move a model's bones?

## What is known
- nif.xml lists the block for FO4 and FO76 and leaves its payload an opaque byte array.
- Census: all 43 placed skinned Starfield models of the physics class carry it. No placed skinned Fallout 4 model does. Fallout 76 is not measured (no cell loads).

## What would settle it
A documented description of the solver and payload. Proprietary middleware is parsed, never linked.

## Affects
PRD §6 row 2 and CSS-NG-001. These models stay rigid under Q4.
