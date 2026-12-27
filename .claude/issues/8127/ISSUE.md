# #8127 — REG-2026-12-27-01: A new doc splice in `crafting.rs` left `skill_met`'s doc on `perks_met`

https://github.com/matiaszanolli/ByroRedux/issues/8127
Labels: low,gameplay,documentation,doc-rot

Found by the regression audit of 2026-12-27 at 37779e405. Confirmed in the code; the audit reproduced it with the doc-owner script.

- **Severity**: LOW
- **Dimension**: Text-source integrity (class of #8095, different function)
- **Location**: `byroredux/src/crafting.rs:801-815`
- **Status**: NEW (not a regression of #8095, whose two sites are still correct)
- **Description**: `45fc6fc3a` inserted `perks_met` between `skill_met`'s doc block and its `fn`. `perks_met` now carries "Whether the player's skill meets a recipe's requirement ..." and `skill_met` has no doc. CI caught it on that push (run for `45fc6fc3a`: "Text-source integrity / Check Rust doc comment ownership" failed), but the check covers only each push's change range, so later runs went green with the splice still in place.
- **Evidence**: `python3 scripts/check-rust-doc-owners.py 35d9cd477~1 HEAD` prints ``byroredux/src/crafting.rs:801: `perks_met` picked up documentation from `skill_met` `` (reproduced).
- **Impact**: Wrong documentation on two functions; no runtime effect.
- **Suggested Fix**: Move the three doc lines above `fn skill_met` and give `perks_met` its own one-line doc.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related sites
