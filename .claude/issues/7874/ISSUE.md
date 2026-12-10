# #7874 — ESM-2026-12-07-D4-01: `decoded_subrecords.toml` is stale for Fallout 4 `MATT MNAM`

Labels: low, esm-plugin, game:fo4, bug, test-gap

**Source**: `docs/audits/AUDIT_ESM_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Record Schema Dispatch & Coverage
- **Record / Sub-record**: `MATT` / `MNAM`
- **Location**: `crates/plugin/data/decoded_subrecords.toml:388`; decoder `crates/plugin/src/esm/cell/support.rs:713` (`matt_havok_material`)
- **History**: NEW (same class as the closed #7547 and #7733)
- **Description**: the `[fallout4]` section says `"MATT" = []`, but Fallout 4 `MATT MNAM` has been decoded since 216260424 (Refs #6048), after the table's last regeneration (a1c54f0b9).
- **Evidence**: `decode_probe::derive_section` run for all six sections at HEAD: this is the only difference, and no listed tag is undecoded anywhere. The ignored test `the_fallout4_section_is_current` (`crates/plugin/tests/decoded_table_real_data.rs:61`) therefore fails at HEAD.
- **Impact**: the safe direction (the bytes are also kept as opaque). Only the ignored real-data gate sees it, which is why it keeps recurring.
- **Suggested Fix**: regenerate with `cargo run --release -p byroredux-plugin --example plugin_inspect -- decoded-subrecords`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
