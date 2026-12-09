# #8007: TD8-2026-12-09-07: `byroredux_native_ui::directinput_scancode` is a re-export alias nothing uses

Labels: low, ui, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 8 Dead code & cruft (re-export with no consumer)
- **Location**: `crates/native-ui/src/lib.rs:24` (`pub use mcm::{..., scancode as directinput_scancode, ...}`)
- **Status**: NEW
- **Age**: e843fb09f (2026-11-23, MCM host slice 3)
- **Effort**: trivial
- **Description**: `mcm::scancode` is used inside `mcm.rs` (`pressed_scancode`, its own test). The crate-root alias
  `directinput_scancode` appears nowhere else in the repository.
- **Evidence**: `grep -rn directinput_scancode .` returns only `lib.rs:24`.
- **Impact**: Public surface for a consumer that never arrived. `byroredux/src/mcm_page.rs` and `input_actions.rs` carry their own
  DIK tables.
- **Suggested Fix**: Drop the alias from the `pub use` (and make `mcm::scancode` private if only `mcm.rs` calls it).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
