# #8001: TD8-2026-12-09-01: The blocking clippy gate is red on `collapsible_if` in `crates/physics/src/water.rs` (the `equip.rs` lint was cleared after the audit)

Labels: low, physics, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

**Update at publish (origin/main bb9a258f6):** b2719a1b3 cleared the `too_many_arguments` lint in `crates/plugin/src/equip.rs`. `crates/physics/src/water.rs` is unchanged since the audit, so its `collapsible_if` (`if !restore.is_empty() { if let Some(mut pw) = ... }`) remains.

- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (clippy gate)
- **Location**: `crates/physics/src/water.rs:799`; `crates/plugin/src/equip.rs:1403`
- **Status**: NEW (the earlier gate-red issues #5849, #6222, #6582, #6985, #7530 are all closed; this is a new recurrence)
- **Age**: `e44b77b43` (Fix #7850, 2026-12-09) wrote the water.rs nest; `152513b7f` (Fix #7830, 2026-12-09) added the `globals`
  parameter that took `walk` from 7 to 8 arguments.
- **Effort**: trivial
- **Description**: CI run 48397546657 (f60c80b8a), step `cargo clippy --workspace --keep-going -- -D warnings`, fails with two
  errors. Both sites are unchanged at b83efe25f and at current `main` (385fafc1d): `git log b83efe25f..main` touches neither file.
  1. `clippy::collapsible_if`, `crates/physics/src/water.rs:799`: `if !restore.is_empty() { if let Some(mut pw) = world.try_resource_mut::<PhysicsWorld>() { for ... } }`.
     Clippy's suggestion is `if !restore.is_empty() && let Some(mut pw) = ...`.
  2. `clippy::too_many_arguments` (8/7), `crates/plugin/src/equip.rs:1403`: the nested `fn walk(form_id, count, level, lists, condition, globals, out, path)`
     inside `walk_leveled_items`. The house style is a reason-carrying `#[allow(clippy::too_many_arguments)]` (enforced by
     `every_clippy_allow_carries_a_reason`), or folding the shared read-only arguments into a context struct.
- **Evidence**: Both lib targets fail to check (`could not compile byroredux-plugin (lib) due to 1 previous error`, same for
  `byroredux-physics`). Crates the log never reached: `byroredux-game-detect`, `byroredux-scripting` (depend on plugin),
  `byroredux` bin (depends on plugin and physics), `byroredux-debug-server`, `byro-detect`, `byro-launcher`. Every other
  workspace crate shows `Checking` in the log. So the bin, scripting and the launcher tools have had no clippy run since the
  commit that went red, and any lint they carry is hidden.
- **Impact**: The blocking gate stays red and masks later lints in six crates, the same hidden-lints pattern as #5849 / #7530.
- **Related**: #7830, #7850 (the authoring commits).
- **Suggested Fix**: Collapse the `if` with a let-chain; add the reasoned `#[allow]` on `walk` (or a small `LeveledWalk<'_>`
  struct for `lists`/`globals`/`out`). Re-run the gate locally and read the crates the first run hid (bin, scripting).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
