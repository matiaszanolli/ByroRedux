# #7599: MODS-D1-08: A duplicate profile entry counts as a plugin its root "lost", which can disable the root's loose files and misreports a loaded plugin

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

plugin_activation computes kept = disabled_entry(pos).is_none() for every cause; apply_activation disables a root whose only entry is a Duplicate; preflight's name-keyed `kept` map is last-wins; activation.rs's collision line always says 'the earlier one loads' although the earlier entry may itself be disabled.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Mod profile / mod roots
- **Location**: `byroredux/src/mod_roots.rs:158-193`; `byroredux/src/plugin_activation.rs:148-165`; `crates/plugin/src/activation.rs:186-189`; `byroredux/src/preflight.rs:281-282`
- **Status**: NEW
- **Mechanism**: LMC-ID-010 / -011
- **Game**: all
- **Description**: `kept` is `disabled_entry(position).is_none()` for any cause, `Duplicate` included. (a) `--mod-root A --mod-root B --master A/Foo.esp --master B/Foo.esp`: B's only entry is a duplicate, so B is "disabled" and all its loose files leave the session. LMC-ID-011 scopes root disabling to missing-master disablement, and LMC-ID-010 says a duplicate only drops the entry. (b) The same path listed twice in one root yields "keeps its assets beside its disabled Foo.esp", and preflight's name-keyed `kept` map (last wins) prints the loaded `Foo.esp` as "disabled by activation". (c) The collision line always says "the earlier one loads", even when the earlier entry is itself disabled (missing master or unreadable), in which case neither loads.
- **Impact**: (a) removes a mod's textures and scripts. It needs path-qualified entries; bare names resolve to one file and the importer dedups. (b) and (c) are false report lines.
- **Suggested Fix**: Leave `Duplicate` entries out of `profile_plugins` in `apply_activation`, and word the collision line from the first entry's actual state.
- **Test to run**: `apply_activation` fed from `activate` for case (a), asserting B stays enabled (fails today).

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
