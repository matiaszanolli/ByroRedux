# #7591: MODS-D1-02: `--game skyrim_se` lists Creation Club archives without `--scripts-bsa`, and that listing stops pairing from adding it

Labels: high, legacy-compat, bug, game:skyrim

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

push_optional_archive_args emits only --bsa/--textures-bsa/--sounds-bsa; pair_archives seeds `taken` with listed_archives (any ARCHIVE_FLAGS), so those paths never get --scripts-bsa; build_script_provider reads only loose scripts and --scripts-bsa. A read-only directory parse of the installed BSAs gave 182/54/38/1/1 .pex names.

## Finding

- **Severity**: HIGH
- **Verification (audit)**: **Partly reproduced** on installed data: with explicit arguments `ccBGSSSE001-Fish.esm pairs ccBGSSSE001-Fish.bsa`; with `--game skyrim_se` nothing is paired. `push_optional_archive_args` passes only `--bsa`, `--textures-bsa`, `--sounds-bsa`. The installed archives hold 182, 54, 1 and 38 `.pex` names. That those scripts then fail to load follows from the code and was not observed. It needs a Creation Club plugin in the profile; the bare `--game` default loads only `Skyrim.esm`.
- **Dimension**: Mod profile / paired archives
- **Location**: `byroredux/src/boot/cli.rs:233-256` (`push_optional_archive_args`); `byroredux/src/plugin_activation.rs:235-241, 278-281`; `assets/debug_profiles.toml` `[profiles.skyrim_se] optional_bsas`
- **Status**: NEW
- **Mechanism**: A2 (and the script mechanisms of the CC content)
- **Game**: Skyrim SE
- **Description**: The optional tier expands into `--bsa`, `--textures-bsa` and `--sounds-bsa` only. `listed_archives` counts any archive flag, so `pair_archives` drops an archive already named by any of them, for every provider. `build_script_provider` reads only `--scripts-bsa` plus loose files. So the five profile CC archives never reach the script provider, even with their plugin active.
- **Evidence**: A BSA v105 directory read of the installed archives: `ccBGSSSE001-Fish.bsa` 182 `.pex`, `ccBGSSSE025-AdvDSGS.bsa` 54, `ccQDRSSE001-SurvivalMode.bsa` 38, `ccBGSSSE037-Curios.bsa` 1, `_ResourcePack.bsa` 1. All five are in `optional_bsas`. `Skyrim.ccc` lists the plugins, and the importer makes every `.ccc` entry present on disk active.
- **Impact**: Any SSE launch through `--game` or a profile boot request (including every imported load order) loads CC records with no compiled scripts: Fishing, Saints & Seducers and Survival Mode quests and objects do nothing. A launch by raw `--esm` paths pairs correctly, so the two routes disagree.
- **Related**: #3924, #6670
- **Suggested Fix**: Give the optional tier `--scripts-bsa` too (mind its first-wins order), or let pairing add the provider flags an already-listed archive lacks when the listing came from the profile expander.
- **Test to run**: `byroredux --game skyrim_se --master Update.esm --master Skyrim.esm --esm <Data>/ccBGSSSE001-Fish.esm --plugin-report` prints no pairing line for `ccBGSSSE001-Fish.bsa`. A unit test of `profile_archive_args` + `pair_archives` + `with_paired_archives` shows no `--scripts-bsa ...ccBGSSSE001-Fish.bsa`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
