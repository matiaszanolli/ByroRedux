# #7747 TOOL-D4-02: Archive flags appended by `--game` / `--boot` outrank the ones typed on the command line

Labels: medium,tech-debt,legacy-compat,bug

From the tooling audit of 2026-12-05 (`docs/audits/AUDIT_TOOLING_2026-12-05.md`), audited at 456c9647a. Found by reading the code; not reproduced at run time.

- **Severity**: MEDIUM (wrong content, silently; workaround is to drop `--game`)
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: modder or developer using the CLI (the launcher passes no archive flags of its own)
- **Location**: `byroredux/src/boot/cli.rs` (`expand_game_profile_args`, `expand_boot_request`); `crates/boot-request/src/args.rs`; consumers in `byroredux/src/asset_provider/archive_set.rs`, `asset_provider/texture.rs`
- **Status**: NEW
- **Description**: The expanders append after the user's argv on the assumption that the first occurrence wins. That holds for single-value flags such as `--esm`. The mesh, texture, sound and material archive pools are last-listed-wins, and `--mod-root` is lowest-priority-first, so the appended values beat the typed ones.
- **Evidence**: `--game fnv --textures-bsa MyRetexture.bsa` produces `[typed, ..., profile]`, and extraction walks the list in reverse. The comment at the append site still says "additive --bsa flags compose". `--scripts-bsa` is first-listed-wins, so the same mod's scripts load while its meshes and textures do not.
- **Impact**: A hand-added override archive or root has no effect on any file vanilla also ships, and with `--game` there is no argument position from which it can win. `docs/engine/launcher.md` §2.4 says explicit argv always wins over `--boot`. Loose files and plugin-paired mod-root archives are unaffected.
- **Related**: #3637, #3896
- **Suggested Fix**: Insert generated archive and `--mod-root` flags before the user's first flag of the same kind (scripts: after), with one expander test per pool asserting order.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
