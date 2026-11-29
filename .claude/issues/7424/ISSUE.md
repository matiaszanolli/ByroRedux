# #7424: Starfield: how the original renderer applies authored ambient occlusion is unsourced

https://github.com/matiaszanolli/ByroRedux/issues/7424

Labels: enhancement, renderer, game:starfield, nifal

Phase 0 (#7420) left open which lighting the original Starfield renderer darkens
with a material's ambient-occlusion map. The NifSkope viewer at `3797c893`
applies AO to direct and ambient diffuse and computes a specular AO factor.
Its preview shading has no shadows or screen-space ambient occlusion.

SMM-AO-001 is the approved interim rule for Phase 3 (#7423).

## Acceptance Criteria

- [ ] [The PRD's §6 row 2](../../../docs/prd/starfield-material-maps.md#6-deliberate-deviations-and-risks)
  cites a source for the original behaviour and records whether SMM-AO-001
  deviates from it.
