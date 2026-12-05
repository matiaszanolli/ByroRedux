# #7750 TOOL-D2-02: The `byro-dbg --tui` console skips request preparation and never prints entity lists

Labels: low,tech-debt,bug

From the tooling audit of 2026-12-05 (`docs/audits/AUDIT_TOOLING_2026-12-05.md`), audited at 456c9647a. Found by reading the code; not reproduced at run time.

- **Severity**: LOW
- **Dimension**: Protocol & Registry
- **Exposure**: developer only
- **Location**: `tools/byro-dbg/src/tui.rs` (console submit, `handle_response`); `tools/byro-dbg/src/main.rs` (`prepare_request`)
- **Status**: NEW
- **Description**: The TUI console sends the typed text as a raw `Eval` and never calls `prepare_request` or `parse_shorthand`. `EntityList` replies are stored in the Entities tab and nothing is printed in the console.
- **Evidence**: The file-reading half of `input.replay <file>` exists only in `prepare_request`. The doc's TUI section says the full command surface is reachable inside the TUI.
- **Impact**: `input.replay walk.json` returns a JSON parse error without saying the file was never read. `find(..)` or `entities(..)` shows no answer in the console and replaces the Entities tab list.
- **Suggested Fix**: Route the console through `prepare_request` and print a short entity list when the console issued the request.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
