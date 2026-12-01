# #7592: MODS-D3-01: A mod's shipped JSON never reaches JsonUtil or JContainers (the loose index has no `skse` root, or any other non-asset folder)

Labels: high, legacy-compat, scripting, bug, game:skyrim

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

JsonFiles::read falls back only to LayeredSources::over(Vec::new(), args, [""], []), i.e. loose tiers; LooseDir::index_bounded keeps only the 12 LOOSE_ASSET_ROOTS directories (no `skse`, no top-level files). json-util.md and jcontainers.md promise the mod-shipped file; the only JsonFiles test uses empty args.

## Finding

- **Severity**: HIGH
- **Verification (audit)**: **Reproduced** by a temporary test: the control file under `scripts/` was readable through the same loose tier, while the shipped JsonUtil and JContainers files both read as absent.
- **Dimension**: Handoffs (mod roots -> script data readers)
- **Location**: `byroredux/src/mcm_files.rs:186-201,256-259`; `byroredux/src/asset_provider/archive.rs:70-73,171-183`; `byroredux/src/asset_provider/layered.rs:21-26`; `crates/scripting/src/json_util.rs:37-38,84-135`
- **Status**: NEW
- **Mechanism**: S5 (script-library Papyrus APIs), T8 (mod INI/JSON), LMC-SET-003
- **Game**: Skyrim (the JsonUtil / JContainers host)
- **Confidence**: CONFIRMED from code
- **Description**: `JsonFiles::read` takes the profile copy, else `sources.extract("skse\\plugins\\storageutildata\\...")`. `sources` is `LayeredSources::over(Vec::new(), args, &[""], &[])`: loose tiers only, no archives. A loose tier is a `LooseDir`, and `LooseDir::index_bounded` keeps only top-level folders in `LOOSE_ASSET_ROOTS` (textures, meshes, materials, geometries, music, sound, scripts, lodsettings, interface, menus, fonts, mcm). `skse` is not listed, so every `JsonUtil` path (`resolve` always yields `skse/plugins/...`) misses on the shipped side. JContainers (`resolve_data_path`, "anywhere under Data/") misses every folder outside the 12, and files at the top of `Data`. A root that ships only such files opens no tier at all (`open_loose` returns `None`). `JsonUtil` folder listing goes through the same tiers, so shipped files are not listed either.
- **Evidence**: the comment at `mcm_files.rs:257` says "Any loose tier: JContainers reads files anywhere under `Data/`". `docs/engine/json-util.md:39-40` and `docs/engine/jcontainers.md` section 2 say a read takes the profile copy "else a mod root's shipped file". The only host test of this struct (`json_util_files_write_and_list_in_the_profile_directory`) builds it with empty args, so only the profile half runs; the scripting-crate tests use a fake `shipped` map. Each side passes its own tests.
- **Real mod**: McmRecorder's recording root is `"Data/McmRecorder"` and it reads it with `JValue.readFromFile` / `readFromDirectory`. A recording distributed as a mod (`<root>/McmRecorder/*.json`) would never be seen.
- **Impact**: presets, defaults and data tables a mod ships read as absent; scripts run on their fallbacks with nothing attributing the loss. Preflight classifies `skse/plugins/*.json` and may list such a path in its winner section.
- **Related**: MODS-D3-02 (same index), MODS-D3-07; LMC Q5 / rev 48; #7472 (closed, different defect).
- **Suggested Fix**: give `JsonFiles` a reader that resolves a Data-relative path directly against `loose_dirs(args)` (case-insensitive, highest first, confined), rather than going through the asset-root index; add a test with a shipped file under a `--loose-root`.
- **To confirm at runtime**: temp root with `skse/plugins/storageutildata/m.json`, args `--loose-root <root>`; `JsonFiles.read(&resolve("m"))` is expected to return `None`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test pins this specific fix
