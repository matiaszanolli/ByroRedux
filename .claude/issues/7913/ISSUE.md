# #7913 — SF-2026-12-07-D4-03: The Starfield remap pass-through guard counts a warning that no longer exists

Labels: low, esm-plugin, legacy-compat, game:starfield, bug, test-gap

**Source**: `docs/audits/AUDIT_STARFIELD_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW (vacuous test)
- **Dimension**: 4 (ESM FormID remap)
- **Location**: `crates/plugin/tests/starfield_remap_passthrough.rs:29-36`
- **History**: NEW (the audit skill records it, but no issue was found for it). Since a1342ae19, which removed the warning under #7329.
- **Description**: The test counts log lines containing "names a master this plugin does not list". No source file emits that text. `remap_starfield` now resolves an unlisted ordinal to the plugin itself, silently.
- **Evidence**: `grep -rn "names a master this plugin does not list" --include='*.rs'` finds only the test.
- **Impact**: a decoder that feeds a non-FormID word to the remap (the #7096 class: 62,576 hits before the fixes) now rewrites it silently, and this test still passes.
- **Related**: #7096, #7098, #7118, #7119, #7120, #7329.
- **Suggested Fix**: have the remap expose a test-visible count of fall-to-self resolutions for regular-range top bytes and assert on that, or delete the test.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
