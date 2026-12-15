# #8057: TOOL-2026-12-14-D2-01: byro-dbg one-shot mode drops a positional port and uses the default or environment port

Labels: low, tech-debt, bug

From the tooling audit of 2026-12-14 (`docs/audits/AUDIT_TOOLING_2026-12-14.md`), finding TOOL-2026-12-14-D2-01, audited at 3b37cac28. Reproduced on a built `byro-dbg`.

- **Severity**: LOW
- **Dimension**: Protocol & Registry
- **Exposure**: developer only
- **Location**: `tools/byro-dbg/src/main.rs:20-23`, `:58-63`
- **Origin**: 5aa4e9c55
- **Description**: The new argument parser consumes a leading `u16` as a port and never uses it. The connection is already open, on `BYRO_DEBUG_PORT` or 9876.
- **Evidence**:
  ```rust
  if let Some(first) = arg_iter.peek()
      && first.parse::<u16>().is_ok()
  {
      arg_iter.next(); // consume port
  }
  ```
  `BYRO_DEBUG_PORT=1 byro-dbg 9877 ping` printed `Connecting to ByroRedux at 127.0.0.1:1...`.
- **Impact**: With two engines up, `byro-dbg 9877 <command>` runs on the other one, mutating commands included. `byro-dbg 9877` alone opens a REPL there too. No repo script passes a port this way.
- **Related**: D2-02
- **Suggested Fix**: Parse the arguments before connecting and use the positional port, or refuse it with a message naming `BYRO_DEBUG_PORT`. Add a parser test.

## Completeness Checks
- [ ] **SIBLING**: Other arguments the one-shot parser accepts and ignores
- [ ] **TESTS**: A regression test pins this specific fix
