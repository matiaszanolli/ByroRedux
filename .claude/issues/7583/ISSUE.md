# #7583 — EXT-D6-2026-11-30-05: The `.dlodsettings` lattice origin cannot change any production selection

**Labels**: low,terrain-exterior,tech-debt,bug,game:fo3,game:fnv

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW (dead path; a test pins an input production cannot produce)
- **Dimension**: Distant LOD and trees
- **Location**: `byroredux/src/cell_loader/legacy_lod_index.rs:79-84` and `:197-201`;
  `byroredux/src/cell_loader/lod_bands.rs:554-564`; `byroredux/src/streaming_helpers.rs:191-206`
- **Status**: NEW
- **Tier Violated**: n/a
- **Game Affected**: FO3, FNV
- **Description**: `lattice_origin` returns `Some` only if every authored object and terrain quad of the worldspace
  satisfies `(q - sw) % level == 0`. The selector's input is one of those two sets, so each level then has exactly
  one residue class. `prune_same_level_overlaps` would pick that class without the origin. When quads do not tile,
  the origin is `None`. So the descriptor read, the field and the extra parameter have no behavioural effect.
- **Evidence**: `the_descriptor_origin_picks_the_lattice_class_the_majority_would_not` passes `Some((0, 0))` for
  `[(8,0,0), (8,4,16), (8,12,16)]`; `tiles()` is false for that set, so `lattice_origin` would return `None`.
  The 0419437ab message ("FNV and FO3 boundary counts are unchanged") fits this.
- **Impact**: none on screen. DLOD-BAND-004 is met only vacuously; the code and skill read as though the descriptor
  picks the lattice.
- **Related**: #6640, #5387, #5520; PRD distant-lod-completion DLOD-BAND-003/-004.
- **Suggested Fix**: either record that the descriptor is a cross-check only and drop the selector parameter, or make
  a PRD decision to use it where the set does not tile (a behaviour change for the seven FO3 worldspaces).
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. Read `DlodSettings::tiles`, `lattice_origin` and the selector: an origin is returned only when each level already has one residue class.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
