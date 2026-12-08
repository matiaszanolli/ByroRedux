# #7881 — MODS-2026-12-07-D1-02: `--import-load-order --write` still writes one game's mods into another game's request when no `--game` is typed

Labels: low, legacy-compat, bug

**Source**: `docs/audits/AUDIT_MODS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Mod Profile — Activation, Identity, Roots & Import
- **Location**: `byroredux/src/load_order_import.rs` (`run`, `write_request`); `crates/boot-request/src/lib.rs` (`other_install`)
- **History**: Residual of #7597 (the closing comment states this case was left as before; no follow-up issue)
- **Mechanism**: T10.outputs
- **Game**: all
- **Description**: The command accepts `--esm <base master path>` in place of `--game`, and its own error text offers that. With no typed `--game`, `game_key` is `None`, and `other_install` takes any profile-style request as matching.
- **Evidence**: `let key = game_key?.trim();` returns "same install" for `None`. `run` has already read the game from the base master header, but does not compare it with the stored profile key.
- **Impact**: `[mods]` for this game lands beside another game's `[game]` and `[action]`. Booting that file is refused, and the launcher's Play for the stored game carries the wrong `[mods]`, because its own check compares only the profile key.
- **Related**: #7597, #7746
- **Suggested Fix**: When writing into an existing profile request, require `--game`, or resolve the stored profile's Data directory and compare it with `data_dir`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
