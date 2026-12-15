# #8058: TOOL-2026-12-14-D2-02: byro-dbg one-shot mode exits 0 when the engine answers with an error

Labels: low, tech-debt, bug

From the tooling audit of 2026-12-14 (`docs/audits/AUDIT_TOOLING_2026-12-14.md`), finding TOOL-2026-12-14-D2-02, audited at 3b37cac28. Found by reading the code; not reproduced at run time.

- **Severity**: LOW
- **Dimension**: Protocol & Registry
- **Exposure**: developer only (scripts)
- **Location**: `tools/byro-dbg/src/main.rs:95-103`
- **Origin**: 5aa4e9c55, whose purpose was scripted debugging
- **Description**: A `DebugResponse::Error` is printed to stderr and `main` returns normally. Only connect, prepare, send and receive failures exit 1.
- **Evidence**: `Ok(response) => display::print_response(&response),` then `return;`. Console command errors cannot be told apart either: `eval_request` flattens a command's output into `DebugResponse::value` (`crates/debug-server/src/evaluator.rs`).
- **Impact**: `byro-dbg <command> && next-step` carries on after a failure. `.help` and `quit` given as arguments are also sent to the engine instead of being handled by the client.
- **Suggested Fix**: Exit non-zero on `DebugResponse::Error`, and handle or refuse the client-side words.

## Completeness Checks
- [ ] **SIBLING**: REPL and TUI handling of the same error replies
- [ ] **TESTS**: A regression test pins this specific fix
