# #8075: TD3-2026-12-23-05: `the_cloud_type_follows_the_signals_the_deck_used_to_read` carries the lightning test's doc paragraph

Labels: low, terrain-exterior, documentation, doc-rot, tech-debt

From `docs/audits/AUDIT_TECH_DEBT_2026-12-23.md` (audit HEAD 77087f049; checked again at origin/main 77087f049 before filing: no commit has landed since the audit, so every finding is as audited).

- **Severity**: LOW
- **Dimension**: 3 Stale docs
- **Location**: `byroredux/src/env_translate/sky_weather.rs:1169-1177` (doc block), `:1201` (`lightning_frequency_decodes_the_inverted_byte_behind_a_thunder_sound`, no doc)
- **Status**: NEW (found by `python3 scripts/check-rust-doc-owners.py b83efe25f HEAD`, its single report; CI checks only each push range)
- **Age**: ef4fb3429 (2026-12-21, "make the cloud type a state of the cloud deck")
- **Effort**: trivial
- **Description**: The three-line paragraph "The lightning byte is inverted (255 low, 15 high) ... (`lightning_frequency`)" sits above the new cloud-type test's own paragraph and above its `#[test]`, while the lightning test below has no doc.
- **Evidence**: the script's line: "`the_cloud_type_follows_...` picked up documentation from `lightning_frequency_decodes_...`".
- **Impact**: Two contracts concatenated on the wrong test.
- **Suggested Fix**: Move the first paragraph down onto `lightning_frequency_decodes_the_inverted_byte_behind_a_thunder_sound`.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
