# #8133 — MODS-2026-12-28-D1-01: A plugin past the slot ceiling is folded with its raw FormIDs instead of stopping the load

Labels: high,legacy-compat,esm-plugin,bug

- **Severity**: HIGH
- **Dimension**: Mod Profile (the fold is also `/audit-esm` ground)
- **Location**: `byroredux/src/cell_loader/load_order.rs` (`allocate_global_slot`; the `None` arm that sets `remap = None`; the unconditional `merged.merge_from`)
- **Status**: NEW (introduced by `e7ae0d915`)
- **Mechanism**: T3.plugin / T3.necessity (LMC-ID-004) · **Game**: all
- **Description**: `allocate_global_slot` used to return an error when a slot space was full. It now returns `None`. The fold logs one warning, parses the plugin with no remap and merges it like any other. `EsmReader::remap_form_id` returns the raw value when there is no remap.
- **Evidence**: An overflow plugin's own records carry a mod index equal to its master count, so with one master they are `0x01xxxxxx`, the space of whatever plugin holds regular slot 1. Nothing between walk and merge skips a `None` slot; only `slot_owner` and `identity()` omit it, so these records have no owner and are missing from the saved identity.
- **Trigger**: more than 254 regular plugins (253 with medium masters), more than 4,096 light, more than 256 medium, or a medium master ordered after a regular plugin holds `0xFD`.
- **Impact**: Records of other plugins are silently replaced. The trigger is past the original games' limits, so it is uncommon, but the failure is wrong data rather than a refusal.
- **Related**: LMC-ID-004 (such a profile must load correctly), #6670.
- **Suggested Fix**: Until ID-004 gives these plugins an identity, restore the hard error, or leave the plugin and its dependents out of the fold with an attributed report line.

Report: `docs/audits/AUDIT_MODS_2026-12-28.md` (audited at f73e48e36). Static finding, not reproduced at runtime.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
