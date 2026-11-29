# #7505: TD3-2026-11-28-07: Design-doc status headers say "proposed" or "nothing built" for built work

https://github.com/matiaszanolli/ByroRedux/issues/7505
labels: low, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `docs/engine/door-runtime.md:3`; `docs/engine/mcm-host.md:3-5`; `docs/engine/xwma-decoding.md:3`; `docs/engine/index.md:21,24,34,72,103,126`
- **Age**: 2026-08-23 to 11-24 (headers written before the work landed). **Effort**: trivial
- **Evidence**:
  - `door-runtime.md:3` "Nothing here is built yet." Its own §5 marks most Phase 1 rows "built".
  - `mcm-host.md`: "Slices 1 and 2 are built" and, two lines later, "Nothing here is built." `feature-matrix.md:220` records slices through 5. `index.md:103` says only slice 1.
  - `xwma-decoding.md:3` and `index.md:24`: "PROPOSED". The decoder is `crates/xwma`.
  - `index.md:34`: Penumbra-Aware Shadow Filter "PROPOSED"; the doc's line 3 says "IMPLEMENTED (2026-11-05, #6603)".
  - `index.md:126`: Launcher "PROPOSED", with "boot-request, game-detect, byro-launcher (all planned)". All three exist, and `launcher.md:3` records P1 to P3 landed.
  - `index.md:21` and `navmesh-pathfinding.md:3`: "PROPOSED ... No code lands from this document". `systems/navmesh_path.rs:676` has `path_from_resident_tiles`, and `npc-spawn-ai-packages.md` records it as routing the locomotion procedures since 08-23.
  - `index.md:72`: Door Runtime "DESIGN (Phase 0)".
- **Suggested Fix**: Update each header and index row to BUILT or PARTIAL with the open slice named. A small test could require each index status word to match the target's status line.

**Checked before filing:** The quoted stale text was found again at b6449ff48; the contradicting evidence was not all re-read.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
