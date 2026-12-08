# #7927 — TD7-2026-12-07-02: The currency form `0x0F` is re-declared beside `guards::CURRENCY_FORM`

Labels: low, gameplay, inventory, bug, tech-debt

**Source**: `docs/audits/AUDIT_TECH_DEBT_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: 7 Magic numbers
- **Location**: `byroredux/src/barter.rs` (`CURRENCY`), `byroredux/src/menuxml_oblivion_items.rs` (`GOLD`), `byroredux/src/scaleform_fo4_container.rs` (`CAPS`), `byroredux/src/scaleform_items.rs` (bare `0xF`), `crates/scripting/src/fragment/effects/player_stats.rs` (local `CAPS`), `crates/scripting/src/fragment/vm.rs` (`FO4_CAPS`, `SKYRIM_GOLD`, `STARFIELD_CREDITS`)
- **Effort**: trivial
- **Description**: `byroredux_scripting::guards::CURRENCY_FORM` is public and documented as the currency form of every master that has one. Three of the copies above came with the new item menus.
- **Evidence**: `pub const CURRENCY_FORM: u32 = 0x0000_000F;` in `crates/scripting/src/guards.rs`.
- **Impact**: Currency handling cannot be found by symbol.
- **Suggested Fix**: Use `CURRENCY_FORM`; where a per-game name reads better, alias it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
