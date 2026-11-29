# #7484: TD2-2026-11-28-02: the CHARAL "authored GMST, else default" sanitiser is a private closure in about 13 files, under two policies; three November fixes each patched one copy and the NPC health curve is still raw

https://github.com/matiaszanolli/ByroRedux/issues/7484
labels: medium, character, esm-plugin, tech-debt, bug, game:fnv, game:fo3

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: MEDIUM
- **Dimension**: 2
- **Location**:
  - finite only: `crates/core/src/combat.rs:123`, `character/bow.rs:171`, `fall.rs:49`, `spell_cast.rs:152`, `disposition.rs:57`, `limb_effects.rs:63`, `fallout.rs:64` (`fn setting`)
  - finite and >= 0: `character/armor.rs:70`, `armor_rating.rs:60`, `block.rs:57`, `regen.rs:125`, `tes.rs:125`, `limb_effects.rs:64`, `vats.rs:240` (and inline chains in `crime.rs:153-178`, `leveling.rs:142-153`)
  - no filter: `character/profile.rs:82-85` (`NpcHealthCurve::with_gmst`), `leveling.rs:118-119`, `:155-159`, `:177-178`
- **Description**: there is no shared reader, so each overlay chooses its own rule and some choose none. #7200's own text says non-finite is rejected by "every other CHARAL overlay"; that was not true of `NpcHealthCurve`.
- **Evidence**:
  ```rust
  endurance_multiplier: gmst("fAVDNPCHealthEnduranceMult").unwrap_or(self.endurance_multiplier),
  level_multiplier: gmst("fAVDNPCHealthLevelMult").unwrap_or(self.level_multiplier),
  offset: gmst("fAVDNPCHealthEnduranceOffset").unwrap_or(self.offset),
  ```
  The call is `crates/plugin/src/esm/records/actor_value_derive.rs:239` with `index.game_setting_float`, which returns the raw `f32` (`records/index.rs:1353-1360`). `evaluate` (`:677`) has no floor or clamp, the result is pushed as the actor's Health, and `ActorValues::set_base` stores it unchecked.
  The unfiltered `leveling.rs` fields have downstream guards (`roll_levels` rejects NaN and <= 0 cost; the skill-use cost falls back to 1), so only the health curve is shown to reach a stored value unguarded.
- **Divergent history**: #7194 (f8120077a) fixed `armor_rating`, #7196 (4e91d26c6) the skill-use arm of `leveling`, #7200 (a3d886fc8) `fallout::setting`.
- **Impact**: a plugin authoring a non-finite `fAVDNPCHealth*` gives every auto-calculated FO3/FNV NPC a non-finite Health. Hostile or corrupt data only. Whether each finite-only overlay should also reject negatives was not checked row by row.
- **Suggested Fix**: add `character::gmst::{finite_or, non_negative_or}(gmst, name, default)` in `byroredux-core`, move all the closures to it, and use `finite_or` in `NpcHealthCurve::with_gmst` and the three unfiltered `leveling` groups. Each call site then states its policy by name.
- **Age**: `profile.rs` lines c71eeed809 (2026-10-04); `leveling.rs:118-119` 1c9b8d7a69 (2026-08-18). **Effort**: small.

**Checked before filing:** The unfiltered `NpcHealthCurve::with_gmst` lines were confirmed at b6449ff48. The list of about 13 copies was not re-read.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
