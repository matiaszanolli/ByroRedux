# #8110 FNV-D6-01: The FNV bench and smoke gates read a Vortex-managed install, and loose files now replace stock assets

Labels: medium, tech-debt, test-gap, bug, game:fnv, legacy-compat

- **Severity**: MEDIUM
- **Dimension**: 6
- **Location**: `scripts/bench-scenes.sh`; `docs/smoke-tests/fixtures/fnv.env:25` (`FIXTURE_DATA_DEFAULT`); `byroredux/src/asset_provider/archive.rs:525-564`
- **Description**: Since #6200 (`48e422a71`) loose files beside `--esm` outrank every archive. The measured FNV `Data/` holds a Vortex deployment. The bench matrix, the FNV fixture and `--game fnv` point at it, and none refuses it or records the loose files. Only `docs/smoke-tests/beam-converter-coverage.sh:129-135` (`refuse_unvanilla_fnv`) does.
- **Evidence**: `meshes/` has 4,058 loose files, 1,713 replacing a base-archive path (6 under a goodsprings path); `textures/` has 2,999, 888 replacing (20 goodsprings). `Data/vortex.deployment.json` and the file times are dated 2026-12-09.
- **Impact**: A bench delta or a red gate on this machine can come from the mods, and a redeploy changes results with no commit. Whether the 2026-12-01 bench record or the 2026-12-08 runtime baseline saw these files is not established. Rust pins and NIF corpus tests are unaffected.
- **Related**: `.claude/commands/audit-fnv/SKILL.md` says the measured install has no loose files, which is now false.
- **Suggested Fix**: Move the refusal into the shared smoke and bench helpers, or point the FNV harnesses at a vanilla view; stamp the loose-file count in the bench line; correct the skill.

From `docs/audits/AUDIT_FNV_2026-12-25.md` (HEAD `43035208a`).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
