# #7528: TD7-2026-11-28-05: the Oblivion MGEF "Use Skill / Use Attribute" bits are typed twice as function-local constants, and the new arm reads a bare offset 8 beside `mgef_data::ASSOCIATED_ITEM`

https://github.com/matiaszanolli/ByroRedux/issues/7528
labels: low, esm-plugin, tech-debt, bug, game:oblivion

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 7 (magic numbers)
- **Location**: `crates/plugin/src/esm/records/misc/magic.rs:1234-1241` (`USE_SKILL = 1 << 19`, `USE_ATTRIBUTE = 1 << 20`, `USE_ACTOR_VALUE = 1 << 24`, `read(8)`); `crates/plugin/src/esm/records/index.rs:1278` (`TES4_ITEM_ACTOR_VALUE = (1 << 19) | (1 << 20)`); `magic.rs:1144` (`ASSOCIATED_ITEM: usize = 8`)
- **Age**: `278886579` (2026-11-15)
- **Effort**: trivial
- **Description**: the decoder decides the archetype from these bits, and `EsmIndex::effect_actor_value` decides from the same two bits whether the actor value comes from the effect item (EFIT) or from the base MGEF. Both declare them inside a function body. `mgef_data` is already imported as `d` in the decoder, and its `ASSOCIATED_ITEM` is the same DATA offset 8, used by name at `magic.rs:1297-1299`.
- **Evidence**: `const TES4_ITEM_ACTOR_VALUE: u32 = (1 << 19) | (1 << 20);` against `const USE_SKILL: u32 = 1 << 19; const USE_ATTRIBUTE: u32 = 1 << 20;`.
- **Impact**: a correction to either bit in one place makes an effect classify as a value modifier while resolving its target actor value from the wrong source (or the reverse), with no compile error.
- **Suggested Fix**: declare the three flags once beside `OBLIVION_MGEF_ASSOC_ITEM_IS_FORM` at module scope (`pub(crate)`), use them from `index.rs`, and use `d::ASSOCIATED_ITEM` at `:1240`.

**Checked before filing:** The central claim was re-checked in the source at b6449ff48.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
