# #7912 — SF-2026-12-07-D4-02: The Starfield EXPL / PROJ real-data pin is red since the ×70 lift

Labels: low, esm-plugin, legacy-compat, game:starfield, bug, test-gap

**Source**: `docs/audits/AUDIT_STARFIELD_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW (the decode is correct; the test is stale)
- **Dimension**: 4 (ESM)
- **Location**: `crates/plugin/tests/parse_real_esm.rs`, `starfield_expl_enam_and_proj_prod_decode` (from line 347)
- **History**: NEW. Broken by af26510e9 (#6777), which changed only `spatial_units.rs` and its unit tests.
- **Description**: The test still expects wire (metre) values. The parser now lifts explosion radii and projectile proximity to engine units.
- **Evidence**: run alone in release: `assertion left == right failed: fragGrenadeExplosion  left: (100.0, 245.0, 560.0)  right: (100.0, 3.5, 8.0)`. The projectile rows further down (`proximity` 250.0 and 2.0) are lifted too, so they fail next.
- **Impact**: the only real-data pin on Starfield's `ENAM` / `PROD` decode guards nothing past its first row.
- **Related**: #6679, #6777; same class as FNV-2026-12-07-04.
- **Suggested Fix**: expect the lifted values (×70) for the radii and proximity; leave damage and timer as they are.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix

## Related findings from this suite
- FNV-2026-12-07-04: #7832
