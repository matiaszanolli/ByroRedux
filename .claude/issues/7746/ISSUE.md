# #7746 TOOL-D4-01: A launcher Play replaces `boot.toml`, erasing the mod profile that `--import-load-order --write` stored there

Labels: medium,tech-debt,legacy-compat,bug

From the tooling audit of 2026-12-05 (`docs/audits/AUDIT_TOOLING_2026-12-05.md`), audited at 456c9647a. Found by reading the code; not reproduced at run time.

- **Severity**: MEDIUM (silent loss of user configuration; recoverable by importing again)
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: launcher user who also imported a load order
- **Location**: `tools/byro-launcher/src/state.rs` (`boot_request`), `tools/byro-launcher/src/app.rs` (`play`); `byroredux/src/load_order_import.rs` (module doc and write path)
- **Status**: NEW
- **Description**: The importer's module doc gives `--write ~/.byroredux/boot.toml` as its example and says the rest of an existing request is kept. The launcher writes that same path. On every Play it builds a request from nothing and saves it over the file, without loading it.
- **Evidence**:
  ```rust
  .then(|| BootRequest::for_profile(entry.candidate.profile.clone()).with_action(action))
  // app.rs
  if let Err(error) = request.save(&path) {
  ```
  `for_profile` leaves `mods` and `settings` empty, and both are skipped when empty. `BootRequest::load` is called by the engine's `--boot` seam and the importer, never by the launcher.
- **Impact**: After importing, pressing Explore or New game for any title removes `[mods]`. That launch is vanilla with no note, the MCM/JsonUtil profile falls back to `default`, and a later `--boot` of the file is vanilla too.
- **Related**: #7597 (protects the file from the importer's side only)
- **Suggested Fix**: Load an existing request and keep `[mods]` / `[settings]` when `[game]` names the same profile, or give the launcher its own file name and stop recommending the shared one. Add a state test.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
