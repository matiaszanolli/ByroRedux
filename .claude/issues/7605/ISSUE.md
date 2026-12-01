# #7605: MODS-D2-09: Catalog patterns miss or misattribute common mod layouts

Labels: medium, legacy-compat, bug, game:fo4, game:starfield, game:oblivion, game:skyrim

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CORRECTED**.

Replicated mod_catalog.rs matching in Python against HEAD mechanisms.toml: namespaced .pex/.psc, Oblivion fonts/*.fnt and .tex, materials, .tri, Starfield geometries/.mat and .bto outside meshes/terrain are unclassified; meshes/lod nif goes to A6 and textures/lod dds to A5, but meshes/terrain/** and textures/terrain/** still go to A10.assets.

### Correction (this overrides the finding text below where they differ)

"A10 lose[s] its two main file kinds" is overstated. Only NIFs under `meshes/lod/**` (to A6) and DDS under `textures/lod/**` (to A5) are taken from A10. `meshes/terrain/**` (including `.bto` / `.btr` object and terrain LOD), `textures/terrain/**`, `lodsettings/**` and the generated plugins still classify as A10.assets. A5, A6 and A10.assets are all D1 on Skyrim and FO4, so for the `lod/` subtrees only the mechanism attribution is wrong, not the disposition or the rule 2 result. The false rule 2 failures come from the unmatched layouts (namespaced scripts, Oblivion `fonts/`, and the others listed).

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Preflight & Catalog Honesty
- **Location**: `assets/legacy_mod_compat/mechanisms.toml` (S1, U5, A10.assets `paths`); `crates/plugin/src/mod_catalog.rs:199-220`
- **Mechanism**: S1, U5, A10.assets, A5, A6
- **Game**: fo4, starfield, oblivion, skyrim
- **Status**: NEW (CONFIRMED by a Python replica of the matcher)
- **Description**:
  - S1 `scripts/*.pex` is one segment, so namespaced FO4 and Starfield scripts (`scripts/workshopframework/main.pex`) are UNCLASSIFIED. The same applies to `scripts/source/user/a.psc`. `is_papyrus` still scans them.
  - U5 lists only `textures/fonts/*.fnt`. Oblivion fonts live under `fonts/` (`menuxml/src/profile.rs`, `MenuProfile::oblivion`), so a font mod is unclassified, as are `.tex` atlases.
  - The "most literal characters" rule makes A10 lose its two main file kinds. `meshes/lod/**` (9 characters) loses to `meshes/**/*.nif` (10), giving A6. `textures/lod/**` (11) loses to `textures/**/*.dds` (12), giving A5.
  - There is also no pattern for FO4 materials, `.tri` (the N9 and LMC-ANIM-004 text covers it as D5), Starfield geometries or `.mat`, or `.bto`/`.btr` outside `meshes/terrain/`. These fail honestly as unclassified.
- **Impact**: There are false §7.3 rule 2 failures, and DynDOLOD output is attributed to the wrong mechanism.
- **Suggested Fix**: Use `scripts/**/*.pex`, add Oblivion's `fonts/` patterns, give A10 extension-qualified patterns that outrank A5 and A6, and add cases to `mod_catalog_tests.rs`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
