# #7521: TD6-2026-11-28-01: two of the three S4 menu fallbacks are never produced, and the typed `S3:<page>` parser has no caller

https://github.com/matiaszanolli/ByroRedux/issues/7521
labels: low, ui, tech-debt, bug

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 6 - Stub & Placeholder Implementations
- **Location**: `crates/core/src/ecs/resources/menu_registry/mod.rs:129-136` (`AbsentFallback`), `:255-272` (`NativeMenu::from_page`); `byroredux/src/menu_stack.rs:273`, `:341-346`, `:398-406`; `docs/prd/game-ui-integration.md:118`
- **Age**: 3ef0a2cb2 (2026-11-16, #6653). **Effort**: small
- **Description**: PRD §3.0 says an absent menu reports `surface=absent fallback=<placeholder|recorded|declined>`. `AbsentFallback::Placeholder` and `::Declined` are never constructed; they appear only in the `Display` match. The one constructor publishes every `MenuRequests::absent` entry as `Recorded`, and the one push to that list is `ui.open` (`menu_stack.rs:344`). Script-opened absent menus report through `script.requests` text instead (ui.md "Script-opened menus"), so `ui.menus` cannot show a placeholder or a decline. Beside it, `NativeMenu::from_page` (doc: "The native page a Phase 0 `S3:<page>` target names") has zero references anywhere, while `open_native_page` matches the page string by hand ("Inventory", "Pause", else error).
- **Evidence**: `grep -rn 'AbsentFallback::' crates byroredux` returns the three `Display` arms and `menu_stack.rs:273` (`Recorded`). `grep -rn 'from_page(' crates byroredux tools` returns only the definition.
- **Impact**: The registry's type promises a distinction the engine does not record, so a `ui.menus` or coverage reader cannot tell "placeholder effect" or "declined" from "recorded".
- **Related**: GUI-EVT-003, #6665 (open, Phase 3). The PRD is ACTIVE, so this may be intended later work; no declared gap for it was found in ui.md.
- **Suggested Fix**: Either carry the effect's fallback class into `MenuRequests::absent` (under #6665), or reduce the enum to what is produced and note the other two in the PRD. Use `from_page` in `open_native_page` or delete it.

**Checked before filing:** Checked against the PRD, as the audit asked: GUI-EVT-003 in `docs/prd/game-ui-integration.md` requires reporting S4 with the fallback the effect already uses, and #6665 marks it done for Skyrim. I found no later phase that takes this on. The code still publishes only `Recorded`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
