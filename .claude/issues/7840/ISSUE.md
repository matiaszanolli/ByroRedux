# #7840 — OBL-D2-2026-12-07-02: Sigil stones (`SGST`) never become items

Labels: medium, esm-plugin, inventory, legacy-compat, game:oblivion, bug

**Source**: `docs/audits/AUDIT_OBLIVION_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: 2
- **Location**: `crates/plugin/src/esm/records/dispatch_misc_stub.rs:294-298`
- **History**: NEW. #966 (closed) added the stub and fixed the sibling `CLOT` / `SLGM` arms, which now enter `index.items`.
- **Description**: `SGST` is parsed as a name-only record into `sigil_stones` plus a static model. It is never inserted into `index.items`, which is what loot expansion, the inventory catalog and pickup all read. The `SLGM` arm directly below documents this exact failure for soul gems.
- **Evidence**: All 150 `SGST` records are absent from `items`. They are the only unresolved forms among the 45,223 actor-inventory, container and leveled-item entries (150 distinct, 300 uses), in six leveled lists. `SigilStoneScript` and `SigilStoneRandomSCRIPT` grant the gate reward with `player.additem LL2SigilStones100 1`.
- **Impact**: The script grant and container loot expand the list without consulting `items` (`add_items`, `expand_conditioned_loot`), so the entry is shown as `Item <FormID>`, category Unknown, with no value or weight, and cannot be dropped. Actor inventory expansion (`expand_leveled_form_id`) drops the stones, and a placed stone cannot be picked up.
- **Suggested Fix**: Decode `SGST` `DATA` (uses, value, weight) and insert an `ItemRecord`, as the `SLGM` arm does.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
