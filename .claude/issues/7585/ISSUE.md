# #7585 — EXT-D7-2026-11-30-04: `m-exteriors.sh` still reads several kinds of missing telemetry as a pass

**Labels**: low,terrain-exterior,test-gap,bug

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: LOW
- **Dimension**: Acceptance gates and harness
- **Location**: `docs/smoke-tests/m-exteriors.sh` :1017-1018 (no `lod-coverage:` line), :1044-1045 (`sampled=0`), seam twins around :1099-1103, :1143 (no `spawn-probe:`), :1165 (no `r.health`), :1194 (no `env.health`), :719 with :1265 (`missing_textures=unknown`)
- **Status**: NEW
- **Description**: Each of these is a WARN or INFO that leaves `hard_fail=0`. The excuses ("pre-#2371 binary", "pre-#2736 binary?") cannot apply: the script builds the release engine itself. In boundary mode a missing or unsampled `lod.coverage` also skips the nested absent-family and moat rules. In `static` mode `tex.missing`, `r.health` and `lod.coverage` come after `light.dump` and `water.dump` (the hard-required replies) in one byro-dbg heredoc run with `|| true`, so a session that drops after those passes without them, and the #4508 2x missing-texture gate silently does not run. `spawn-probe:` absent is labelled "FlyCam profile", but `static` and `cycle` pass no `--fly` and load an ESM, so `plan_character_spawn` runs and logs the line (`scene.rs:1088-1102`); its absence (e.g. a `BYROREDUX_EXTERIOR_RUST_LOG` override or a renamed message) disables the EX-04 ground gate. `cycle` and `water` already hard-fail their own health sample counts, and the ground-cover eval fails on missing rows (#4509).
- **Evidence**: branches above. All line formats match the engine today, so nothing is currently vacuous on a complete session.
- **Impact**: a rename or a truncated debug session turns hard gates into warnings under a final "PASS - every installed selected profile passed".
- **Related**: #4509, #4508.
- **Suggested Fix**: make an absent line a HARD FAIL in every mode that issues the command (keeping the INFO only for modes that pass `--fly`).
- **Tier Violated**: n/a
- **Game Affected**: all five profiles
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. The WARN/INFO branches for the absent lines are present and do not set `hard_fail`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
