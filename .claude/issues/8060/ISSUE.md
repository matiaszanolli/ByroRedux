# #8060: TD2-2026-12-23-01: the native-UI MCM slider formatter is a second, unhardened copy of the scripting one

Labels: medium, ui, scripting, bug, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: MEDIUM (duplicated logic where one copy carries a guard the other lacks; the input is mod-authored)
- **Dimension**: 2 Duplication
- **Location**: `crates/native-ui/src/mcm.rs:279` (`format_slider_value`) vs `crates/scripting/src/mcm.rs:136` (`format_slider`)
- **Status**: NEW
- **Age**: scripting copy ce0f153ce (2026-11-23); native-UI copy e843fb09f (2026-11-23), written the same day
- **Effort**: small
- **Description**: Both parse SkyUI's `{N}` slider format (find `{`, find `}`, parse N, `format!("{value:.decimals$}")`, copy the rest). The scripting copy only honors `Ok(decimals) if decimals <= 6`; the native-UI copy honors any `usize`, so a format string such as `{4000000000}` asks `format!` for that many fractional digits on every draw of the dialog. The format is the option's text, set by the mod's script (`set_option_number(id, number, format)`, `scripting/src/mcm.rs:324`) and handed to the dialog by `dialog_view` (`byroredux/src/mcm_page.rs:123`). The two also disagree on a format with no placeholder: scripting returns the text alone, native-UI prefixes the number (`"7 seconds"`); each is pinned by its own tests, so neither can be called the bug without a decision. I did not run it; the unbounded precision is read from the source.
- **Evidence**:
  ```rust
  // scripting/src/mcm.rs:143   Ok(decimals) if decimals <= 6 => { ... }
  // native-ui/src/mcm.rs:287   Ok(decimals) => { out.push_str(&format!("{value:.decimals$}")); used = true; }
  ```
- **Suggested Fix**: one definition. `native-ui` depends on `byroredux-core` only (not scripting), so the shared home is a small function in core (or a leaf module both already reach); keep the cap and decide the no-placeholder rule once (SkyUI shows the format text as-is). Callers: `McmOption::value_text` (`scripting/src/mcm.rs:125`) and `draw_dialog` (`native-ui/src/mcm.rs:316`); re-export `format_slider_value` from native-ui if its public name matters.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
