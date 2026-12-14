# Cell-skinned statics verify: does the source engine skin an undriven placed model? (PRD §6 row 1)

- **Issue**: [#7739](https://github.com/matiaszanolli/ByroRedux/issues/7739)
- **Severity**: LOW
- **Labels**: `documentation,low,game:fnv,game:fo4,game:oblivion,game:starfield,nifal`
- **Filed**: 2026-12-05

> Immutable snapshot of the issue **as filed** (TD10-001 / #1156). GitHub is authoritative
> for current state — query `gh issue view 7739 --json state`.

---

Part of #7536. Phase 0 verify item of the [Cell-Placed Skinned Statics PRD](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/cell-skinned-statics.md); census [§5](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/cell-skinned-census.md#5-how-the-source-engine-moves-the-bones). Does not block Phase 1.

## Question
Does the source engine skin a placed model at all when nothing drives its bones?

## What is known
Census undriven class: Oblivion 12 models, Fallout New Vegas 3, Fallout 4 29, Starfield 29. The local wiki dumps do not say.

## What would settle it
A documented source, or an original-game comparison on a placed undriven model whose node rest pose differs from its bind pose.

## Affects
PRD §6 row 1. Undriven models stay rigid (Q1, CSS-BIND-004).
