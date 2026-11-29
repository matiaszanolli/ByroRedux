# #7489: TD1-2026-11-28-02: `byroredux/src/interaction.rs` crossed 2000 production lines (1782 to 2021); it is two modules in one file

https://github.com/matiaszanolli/ByroRedux/issues/7489
labels: low, gameplay, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 1 - File / Function / Module Complexity
- **Location**: `byroredux/src/interaction.rs:37-908` (input actions) and `:909-2028` (world interaction); tests from `:2030`
- **Age**: 1782 at 995ed089b, 1930 by 382a5720e, crossed at 7e152fe9b (2021, 11-23, MCM Helper hotkeys, +91 production lines). 16 commits in the window.
- **Effort**: small
- **Description**: The module doc names both jobs: translate physical keys into gameplay actions, and pick a camera-forward target and emit `ActivateEvent`.
  - First half: `InputAction`, `ActionBindings`, the `papyrus_keycode` / `papyrus_mouse_keycode` tables, control settings and key id/label tables, the `InjectedKeyPulse` / `InjectedKeyHold` automation inputs, `ActionState`.
  - Second half: `InteractionKind` / `Target` / `State` / `Trace`, candidate collection, ray and occlusion tests, key unlock, `activate_target`, door activation.
  `refresh_action_state` (`:1053-1097`) sits in the second half but touches only input types.
- **Evidence**: `prod_loc` gives 2021. `sed -n 1,908p byroredux/src/interaction.rs | grep -E 'InteractionState|InteractionTarget|InteractionKind|InteractionCandidate|InteractionTrace|camera_ray|activate_target'` prints nothing, so the first half has no dependency on the second. `papyrus_keycode` (`:346`) is a 102-arm table that has nothing to do with targeting.
- **Impact**: Rebinding, MCM hotkey and Papyrus Input work shares a file with activation, lock and perk-choice work. The newest growth came from the input side.
- **Suggested Fix**: New `byroredux/src/input_actions.rs` with `:37-908` plus `refresh_action_state`; re-export from `interaction` so `crate::interaction::InputAction` callers are unchanged. `interaction.rs` drops to about 1100. Hazards: `boot/schedule/mod.rs:966` follows `(INTERACTION_SRC, "refresh_action_state")` and needs a new source constant; `:1186`, `:1282`, `:1296` stay. `systems/eat_sleep.rs:630` scans `interaction.rs` for a redefinition, so add the new file to that list.
- **Related**: #7181, #7337.

**Checked before filing:** Sizes and line ranges were re-measured at b6449ff48. The proposed split has not been compiled.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
