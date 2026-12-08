# #7832 — FNV-2026-12-07-04: `parse_rate_fnv_esm` has failed since the `EXPL` offset fix

Labels: medium, esm-plugin, legacy-compat, game:fnv, bug, test-gap

**Source**: `docs/audits/AUDIT_FNV_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM (test gap on the reference title's ESM floor)
- **Dimension**: 2 / 6. **Mechanism owner**: `/audit-esm`.
- **Location**: `crates/plugin/tests/parse_real_esm.rs:2575-2581`; `ROADMAP.md:734` names the test as the repro for the FNV parse floors.
- **Description**: The test requires at least 100 `EXPL` records with damage above 0. That floor was set while the decoder read the radius as the damage. `0af42d53d` (#6541, 2026-11-04) corrected the offsets and added a pin, but left the floor.
- **Evidence**:
  ```
  thread 'parse_rate_fnv_esm' panicked at crates/plugin/tests/parse_real_esm.rs:2576:5:
  EXPL with damage > 0 = 89/154, expected >= 100 (DATA decode regression)
  ```
  A copy of the file with only that floor lowered to 80 passes, so every later floor holds today.
- **Impact**: The assertion stops the test before the `CSTY`, `IDLE`, long-tail, sound and weather floors, so a real regression in any of them would go unseen. The test is `#[ignore]`d, is not in `.github/real-data-pins.txt`, and no workflow runs it, which is why it stayed red.
- **Suggested Fix**: Set the floor from the corrected decode (89 measured), refresh the ROADMAP record total, and add `parse_rate_fnv_esm` to the pin list.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
