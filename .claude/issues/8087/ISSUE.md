# #8087: TD8-2026-12-23-01: `rnd2.rs` and `treetype.rs` are committed but reached by no `mod` declaration, and neither could compile

Labels: low, speedtree, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW (the 2026-12-09 report already filed this class once, #8002; this is a second occurrence two weeks later)
- **Dimension**: 8 Dead code & cruft (uncompiled files; also a Dim 6 stub)
- **Location**: `byroredux/src/systems/rnd2.rs` (111 lines), `crates/core/src/ecs/components/treetype.rs` (46 lines); allowlist row `byroredux/src/save_io/registry_completeness_tests.rs:1109` (`("TreeType", ...)`)
- **Status**: NEW (open tracker for the feature: #7450 "SpeedTree geometry Phase 4: forests"; no issue names the files)
- **Age**: both files added by `8b31c2139` (2026-12-15, "feat(treetype): implement TreeType classification for billboard materials"); never declared by any `mod` line in their history (`git log -S'mod rnd2'` / `-S'mod treetype'` empty)
- **Effort**: small (delete) or medium (write the real system under #7450)
- **Description**: The module-reachability scan (every `.rs` outside `examples/tests/benches/bin` must be named by a `mod <stem>` in its parent `mod.rs`/`lib.rs`/`<dir>.rs` or a `#[path]`) finds exactly four unreached files: these two, plus `shader_constants_data.rs` / `shader_constants_gen.rs`, which are legitimate (`include!`d by `crates/renderer/build.rs:36-37`). `grep -rn rnd2` finds nothing; `TreeType` appears nowhere in `crates/core/src` outside `treetype.rs`, and `components/mod.rs` has no `treetype` line.
  Neither file would build if a `mod` line were added: `rnd2.rs` uses `once_lock::sync::OnceLock` (no such dependency in any `Cargo.toml`/`Cargo.lock`), `FixedMeshHandle` (no definition anywhere), `world.entity_mut(..)` (no such method in `crates/core`), reads `tt_q` outside the block that declares it, and keys a `HashMap` and calls `.copied()` on `TreeType`, which derives nothing (no `Copy`/`Hash`/`Eq`). `treetype.rs` also carries `pub const fn default_tree_type()` with zero callers. The registry allowlist row exists because `every_component_or_resource_impl_is_saved_or_explicitly_allowlisted` reads `impl Component for TreeType` out of the uncompiled file's text, so the guard now vouches for a component that does not exist.
- **Evidence**: reachability script `/tmp/audit/tech-debt/scratch_8/orphans.py`; `git grep -nE "once_lock|FixedMeshHandle|fn entity_mut"` returns no definitions; `git show --stat 8b31c2139` = these two files plus the allowlist line plus two `.claude/issues` notes.
- **Impact**: 157 lines that read as the shipped TREE-RND-002/003 implementation (module docs cite the PRD requirement IDs, `docs/prd/speedtree-geometry.md:419-422`) while doing nothing; the next person wiring #7450 inherits code that fails on first build and an allowlist row that mislabels it.
- **Related**: #8002 (same class, closed by wiring, not by a guard), #7450, `docs/prd/speedtree-geometry.md` TREE-RND-002/003.
- **Suggested Fix**: Delete both files and the allowlist row, and let #7450 write the system against the real tree classification; or land them only with `mod` lines and a compiling body. Add a `workspace_hygiene_tests` guard ("every `.rs` file under `crates/ byroredux/ tools/` is reached by a `mod`/`#[path]`/`include!`, minus a two-entry allowlist for `shader_constants_*`") so a third occurrence fails CI instead of an audit; there is no such guard today (`grep` of `workspace_hygiene_tests.rs` for reachability/orphan finds nothing).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
