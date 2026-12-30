## Description

`docs/engine/charal-oblivion-ruleset.md` ("The Complete Damage Formula", item 2) asserts that Oblivion's Hand-to-Hand damage formula
(`1 + 10.5 × (Strength/100) × (ModifiedSkill/100)`, fatigue `1 + 0.5·health`) is built and tested in
`OblivionDamageSettings::hand_to_hand(strength, skill, luck)` returning `(health, fatigue)`.

That method no longer exists at HEAD. #8049 (`1b13d208c`) removed `hand_to_hand` and `condition_factor` from
`OblivionDamageSettings` because no damage function read them — they were unit-tested but uncalled, i.e. dead code. The module doc now
states: "The Hand-to-Hand settings are overlaid here, but no damage function reads them yet."

The nineteen Hand-to-Hand settings are still overlaid from the load order into fields nothing reads, and the runtime unarmed path is the
documented flat `UNARMED_DAMAGE` baseline (`attack_damage`, `byroredux/src/combat/common.rs`). Nothing behaviorally changed — the method
was never wired — but the capture's "BUILT" claim no longer matches the code.

## Evidence

- `crates/core/src/combat.rs` module doc: "The Hand-to-Hand settings are overlaid here, but no damage function reads them yet." `hand_to_hand` / `condition_factor` absent (removed by #8049).
- `docs/engine/charal-oblivion-ruleset.md`, "The Complete Damage Formula" §2: claims `hand_to_hand` is built with tests covering zero/maximum skill and Strength — stale at HEAD.
- `byroredux/src/combat/common.rs::attack_damage`: unarmed path returns flat `UNARMED_DAMAGE`, no CHARAL bonus applied.

## Impact

None at runtime (the formula was never consumed; unarmed damage wiring is a documented deferred gap, #3092). Doc-stale risk: a reader assumes Oblivion unarmed damage scales with Strength × Unarmed skill.

## Related

- #8005 — the dead-code tech debt ("condition_factor and hand_to_hand have no production caller"); fixed by removal in #8049, not regressed.
- #3092 — wiring Unarmed Damage / Hand-to-Hand into the damage consumer; deferred and documented.

## Suggested Fix

Rewrite the capture's Hand-to-Hand paragraph to record "derived and unit-tested, not wired to any damage consumer (deferred, #3092)", or wire the consumer. Keep the GMST-read pin; consider dropping the unconsumed overlay reads.

## Completeness Checks

- [ ] **TESTS**: A regression test pins this specific fix — verify the capture is updated so it no longer claims `hand_to_hand` is built; add a doc-consistency check if one exists for CHARAL captures.
- [ ] **SIBLING**: Same pattern checked in related files — scan `charal.md` and the other `charal-*-ruleset.md` captures for stale "built"/"BUILT" claims about code that was removed.
