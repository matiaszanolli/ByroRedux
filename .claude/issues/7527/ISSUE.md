# #7527: TD7-2026-11-28-04: the player reference FormID `0x14` is re-declared or inlined at nine production sites beside `PLAYER_REFERENCE`

https://github.com/matiaszanolli/ByroRedux/issues/7527
labels: low, scripting, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 7 (magic numbers). Outside the three listed paths; found while checking the new FormID literals.
- **Location**: canonical `crates/scripting/src/faction_changes.rs:23` (`pub const PLAYER_REFERENCE: u32 = 0x14`, re-exported at `lib.rs:208`). Local constants: `crates/scripting/src/fragment/vm.rs:88` (`PLAYER_REF`), `byroredux/src/npc_spawn/ai_package/tree.rs:33` (`PLAYER_REFERENCE`). Inline: `byroredux/src/npc_spawn/ai_package.rs:83`, `:643`; `byroredux/src/scene.rs:1259`; `crates/scripting/src/obscript_more/state.rs:439`; `crates/scripting/src/obscript_effects/combat.rs:129`; `crates/scripting/src/fragment/effects/resolve.rs:207`, `:213`
- **Age**: `eb2e2445f` (2026-08-23) to `88c239b35` (2026-11-09); none newer than the previous baseline
- **Effort**: trivial
- **Description**: other modules in the same crate already use `crate::PLAYER_REFERENCE` (`condition/eval.rs:199`, `fragment/effects/placement.rs:70`, `obscript_state.rs:541`). `scene.rs:1259` pairs a bare `0x0000_0014` with the named `PLAYER_NPC_FORM_ID` on the next line.
- **Evidence**: `Some(PackTargetKind::SpecificReference(0x0000_0014)) => true,` and `flag(owner == 0x14 || owner == crate::relationships::PLAYER_BASE)`.
- **Impact**: the player-identity contract (script alias binding, package targets, effect actor resolution) cannot be found by symbol. Missed special cases for `0x14` have caused bugs before (#4694), and a grep for the constant misses these nine sites.
- **Suggested Fix**: hoist `PLAYER_REFERENCE` next to `PLAYER_NPC_FORM_ID` in `byroredux_plugin::esm::records::actor`, re-export it from scripting, and replace the nine sites.

**Checked before filing:** Confirmed at b6449ff48.

**Correction:** there is a tenth production copy that the finding missed: `byroredux/src/cell_loader/relocated.rs:38`, `const PLAYER_REF: u32 = 0x14` (added in 4b71155ca). The similar constant in `obscript_actions.rs` is test code.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
