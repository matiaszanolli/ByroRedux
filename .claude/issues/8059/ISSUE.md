# #8059: TOOL-2026-12-14-D2-03: byro-dbg's new invocation and shorthand are undocumented, and the `snd.failed` line is stale

Labels: low, tech-debt, documentation, doc-rot

From the tooling audit of 2026-12-14 (`docs/audits/AUDIT_TOOLING_2026-12-14.md`), finding TOOL-2026-12-14-D2-03, audited at 3b37cac28. Found by reading the code and docs.

- **Severity**: LOW
- **Dimension**: Protocol & Registry
- **Exposure**: developer only
- **Location**: `docs/engine/debug-cli.md:407`, `:1352-1357`; `tools/byro-dbg/src/display.rs` (`print_help`)
- **Origin**: not in #7749's list
- **Description**: Neither the doc nor `.help` mentions one-shot mode (`byro-dbg [--] <command>`) or the `getcomponent <entity> <component>` shorthand. Line 407 still says `snd.failed` lists static sound decode failures; the command now covers failures while streaming (a4b2782b1).
- **Evidence**: `grep -n 'getcomponent' docs/engine/debug-cli.md` finds nothing. Neither the argument parsing nor the shorthand has a test.
- **Impact**: Discoverability.
- **Suggested Fix**: Document both, update line 407, and add the two parser tests.

## Completeness Checks
- [ ] **SIBLING**: `display.rs` help and `debug-cli.md` agree on every client-side form
- [ ] **TESTS**: A regression test pins this specific fix
