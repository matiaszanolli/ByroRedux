# #7771 The --boot equivalence tests load no game profile, so profile expansion is never compared

Checked at `00e5411b3`.

- **Severity**: LOW
- **Dimension**: launcher handoff tests
- **Location**: `byroredux/src/boot/cli.rs` (`boot_request_seam_tests`, `expand_game_profile_args`)

## Description
The `--boot` seam tests compare a request-driven expansion with the equivalent `--game <key> …` command line. No game profile loads in either, so `expand_game_profile_args` returns both unchanged and the tests compare unexpanded argv.

`cargo test` runs the binary's tests from `byroredux/`. The shipped `assets/debug_profiles.toml` is looked up relative to the working directory, then the executable's directory (`byroredux_core::paths::shipped_asset`), and is in neither.

## Evidence
`cargo test -p byroredux --bin byroredux boot_request_seam_tests -- --nocapture` passes 7 of 7 while printing, for both sides of the equivalence tests:

```
--game fnv: profile not found in `assets/debug_profiles.toml` or `~/.byroredux/profiles.toml`. Known keys: []
--game skyrim_se: profile not found in `assets/debug_profiles.toml` or `~/.byroredux/profiles.toml`. Known keys: []
```

## Impact
`a_profile_request_expands_to_the_same_argv_as_the_documented_cli` and `a_grid_request_expands_to_the_same_argv_as_the_documented_cli` still check that a request emits the same flags as the typed command. They check nothing about the profile's `--esm` and archive expansion, or how it merges with the request, although the module comment says both expanders read the real profile registry.

The same tests also read the developer's per-user profiles file, so they are not isolated from the machine running them.

## Suggested fix
Give profile expansion a seam that takes the registry and games root, as `add_profile_content` already takes an entry. Have the tests load the workspace's `assets/debug_profiles.toml` against a temporary games root, ignore the per-user file, and assert that expansion happened (the result carries `--esm`).

## Completeness Checks
- [ ] **SIBLING**: other binary tests that depend on a shipped asset being found from `byroredux/`
- [ ] **TESTS**: the equivalence tests fail if no profile loads

