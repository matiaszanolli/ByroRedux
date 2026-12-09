# #7978: TD2-2026-12-09-07: Three leveled-list walks each decide "chance none" their own way; the #7830 fix reached one

Labels: low, esm-plugin, gameplay, inventory, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/plugin/src/equip.rs:1136` (`pick_leveled_actor`), `:1420` (`walk_leveled_items`), `:1210-1290` (`expand_leveled_list`); `crates/plugin/src/esm/records/container.rs:99` (`LeveledList::effective_chance_none`)
- **Status**: NEW
- **Age**: `pick_leveled_actor` 97de2b987 (2026-12-08); the LVLG fix 152513b7f (2026-12-09)
- **Effort**: small
- **Description**: `LeveledList` is one struct for LVLI, LVLN, LVLC and LVSP, and #7830 made `effective_chance_none(globals)` the way to read its chance, because a `LVLG` GLOB replaces `LVLD`. The commit changed the loot walker (`walk_leveled_items`) only. The creature picker, added a day earlier, still reads the raw field. `expand_leveled_list` ignores it on purpose (documented, for stable gear). That makes three walks with three answers, two of which share a type with an LVLG field.
- **Evidence**:
  ```rust
  // equip.rs:1136  pick_leveled_actor (placed LVLC / LVLN)
  if list.chance_none > 0 && roll() % 100 < u64::from(list.chance_none) { return None; }
  // equip.rs:1420  walk_leveled_items (LVLI loot)
  if list.effective_chance_none(globals) >= 100 || ...
  ```
  Measured on the installed masters (raw record walk, LVLG sub-records per record type): FalloutNV.esm LVLC 0 of 343, LVLN 0 of 365, LVLI 37 of 2738; Fallout3.esm LVLC 0 of 60, LVLN 0 of 89, LVLI 30 of 972.
- **Impact**: Latent. No vanilla LVLC or LVLN names an LVLG, so today nothing differs on screen. A mod or a future DLC that authors one on a creature list gets its LVLD read instead, and the placed-creature path (which has a `World`) never sees the Scrounger-style override. Not promoted to MEDIUM: the divergent-fix pattern is present (one walk fixed, one not) but there is no data that reaches it.
- **Suggested Fix**: give `LeveledList` one `rolls_nothing(&self, globals: &dyn Fn(u32) -> Option<f32>, roll: &mut impl FnMut() -> u64) -> bool` beside `effective_chance_none`; `pick_leveled_actor` takes a `globals` argument (its caller `leveled_actor::actor_spawn` has the `World` and can pass `scripting::globals::live_value`), `walk_leveled_items` keeps its deterministic `>= 100` test through `effective_chance_none`. Leave `expand_leveled_list` as is and state in its doc that it does not roll.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
