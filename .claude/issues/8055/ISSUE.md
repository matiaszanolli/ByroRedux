# #8055: TOOL-2026-12-14-D4-02: The #7881 ownership check resolves the stored profile without `[defaults].games_root`

Labels: low, tech-debt, legacy-compat, bug

From the tooling audit of 2026-12-14 (`docs/audits/AUDIT_TOOLING_2026-12-14.md`), finding TOOL-2026-12-14-D4-02, audited at 3b37cac28. Found by reading the code; not reproduced at run time.

- **Severity**: LOW
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: launcher user or modder running `--import-load-order --write` with `--esm` and no `--game`
- **Location**: `byroredux/src/load_order_import.rs:67`, `:150-155` (`profile_data_dir`)
- **Origin**: residual of closed #7881
- **Description**: The function's doc comment says it resolves a profile as `--game` would. The expander takes the games root from `--games-root`, then `[defaults].games_root`, then the environment variable, then the built-in default (`boot/cli.rs`). `profile_data_dir` passes only the typed `--games-root`, so it skips the config tier.
- **Evidence**:
  ```rust
  let dir = crate::game_profiles::resolve_profile_root(entry, &crate::game_profiles::resolve_games_root(games_root));
  ```
  `resolve_games_root` reads no config file.
- **Impact**: With `[defaults].games_root` set and no recorded `[roots]` entry, a matching `boot.toml` is refused as belonging to another install; the file is left untouched and `--game` works around it. With two installs of one game, the write can be accepted for the one boot will not resolve to.
- **Related**: #7881, #7597, #7189. `with_no_game_key_the_stored_profile_must_resolve_to_this_data_dir` injects a closure, so nothing covers `profile_data_dir`.
- **Suggested Fix**: Fall back to `load_launch_defaults().games_root` through one helper shared with the expander, and test that helper.

## Completeness Checks
- [ ] **SIBLING**: Other callers that resolve a profile's games root use the same tiers as the expander
- [ ] **TESTS**: A regression test pins this specific fix
