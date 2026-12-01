# #7628: MODS-D4-04: An empty or wrongly laid out mod directory passes rule 1 (and rule 2 when empty); a missing required corpus mod does not block

Labels: medium, legacy-compat, bug

> Filed from the mod-support audit report `AUDIT_MODS_2026-11-30.md` (audited at `12831ea37`; the report is not committed at filing time, so this issue carries the whole finding).

## Pre-filing check
A second reader tried to disprove this against committed code before filing. Result: **CONFIRMED**.

HEAD root_plugins is top-level only, 'kind' is never read, build_profile only notes a missing fnv-/sky- requirement, judge_preflight uses .get defaults; all four synthetic results reproduced. mod_roots.rs discover rejects only non-directories, duplicates and identity collisions.

## Finding

- **Severity**: MEDIUM
- **Verification (audit)**: Static reading by one reviewer; the audit did not check it a second time (the pre-filing check above did).
- **Dimension**: Conformance Corpus & Gates
- **Location**: `scripts/lmc-conformance.py:157-162`, `:213-214`, `:250-257`, `:263-286`
- **Status**: NEW
- **Description**: `root_plugins` looks at the top level only and the corpus `kind` is never consulted. A `kind = "plugin"` mod with no top-level plugin is silently treated as asset-only: it activates on the base master and rule 1 passes with "root opened", even with `0 plugins, 0 archives, 0 loose files`. An empty root also passes rule 2 ("nothing classified"). Separately, a `requires` entry naming an uninstalled corpus mod only appends a note (`:214`); the mod is not `blocked`, is run without its declared dependency, and is scored. `judge_preflight` also defaults every missing JSON key (`.get("unclassified", [])`, `mechanisms`, `calls`), so a renamed key in `report_json` (`byroredux/src/preflight.rs:616-690`, no test pins the shape) turns rule 2 into an unconditional pass.
- **Evidence** (synthetic): `Data/3DNPC.esp` one level too deep gives `own == []`; `judge_activation(<0-file root report>, 0, [], id)` = `(True, 'root opened: 0 plugins (0 in the profile), 0 archives, 0 loose files')`; `judge_preflight` on an empty root and on `{"roots":[{"root":"x"}]}` both = `(True, 'nothing classified')`; `build_profile` with `requires=['sky-campfire']` absent gives `missing == []` plus a note.
- **Impact**: the printed `activated N/M` count and per-mechanism `activated` count include mods whose content never loaded. A full `pass` still needs rules 3 and 4; a scenario that depends on the mod would fail, so the false result is mainly in rules 1-2 and the activation rate. (Whether a nested layout passes rule 2 on the real engine was not run.)
- **Suggested Fix**: fail or block when a `plugin`/`total-conversion` row has no top-level plugin or the root ships zero files; block on a missing `<game>-` requirement; index the preflight keys strictly and pin the JSON shape in a Rust test.
- **Mechanism**: all. **Game**: FNV, Skyrim SE
- **Confidence**: high (empty root, requires, key defaults)

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files, catalog rows and games
- [ ] **TESTS**: A regression test pins this specific fix
