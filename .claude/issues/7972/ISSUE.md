# #7972: TD2-2026-12-09-01: SplitMix64 is hand-copied nine times across four crates, and no core home exists

Labels: low, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/scripting/src/story_manager.rs:324-330`, `crates/scripting/src/dialogue.rs:66-77`, `crates/scripting/src/animation_modifiers.rs:356-361`, `crates/spt/src/generate/random.rs:34-39`, `crates/spt/src/generate/prepared.rs:131-138`, `byroredux/src/skill_use_emit.rs:62-68`, `byroredux/src/scene/world_setup.rs:52-56`, `byroredux/src/systems/wander.rs:103-108`, `byroredux/src/npc_spawn/anim_clips.rs:421-430`
- **Status**: NEW
- **Age**: the `wander.rs` doc already says "same core as `idle_desync`"; the newest copy, `skill_use_emit::splitmix64`, is already reused by `cell_loader/leveled_actor.rs:95` (7811, 2026-12-08), so the pull toward a shared function is visible.
- **Effort**: small
- **Description**: The SplitMix64 finaliser (`^ >> 30`, `* 0xBF58476D1CE4E5B9`, `^ >> 27`, `* 0x94D049BB133111EB`, `^ >> 31`) is written out in nine places. Each caller adds its own seed step (golden-ratio increment or not, `| 1`, form-id multiply) and its own `u64 -> f32` mapping, so the copies are not interchangeable as written, but the finaliser inside each is the same five lines. `dialogue.rs` and `story_manager.rs` also carry a separate `xorshift64` and a third RNG state struct each, and cite each other in comments ("for the same reason the dialogue selector rolls its own").
- **Evidence**:
  ```rust
  // crates/scripting/src/story_manager.rs:326
  z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
  z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
  z ^ (z >> 31)
  // byroredux/src/skill_use_emit.rs:65  (pub(crate) fn splitmix64)
  z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
  z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
  z ^ (z >> 31)
  // byroredux/src/scene/world_setup.rs:53  (inner fn mix, lower-case hex)
  x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
  x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
  x ^ (x >> 31)
  ```
  `wander.rs:105`, `anim_clips.rs:427`, `random.rs:35`, `prepared.rs:135`, `dialogue.rs:74` and `animation_modifiers.rs:358` repeat the same two lines.
- **Impact**: A change to the mixing (or a fix to a seed-step bug) has to find nine sites. The hex constants are spelled four ways (`0xBF58_476D…`, `0xbf58476d…`, with and without underscores), so a grep for one spelling misses others; `grep -i` with the underscores stripped is what finds them all.
- **Related**: TD2-02 (same shape, FNV-1a); #5100 / #5469 (the same "one home in core" pattern for source scans).
- **Suggested Fix**: add `byroredux_core::hash` (new file `crates/core/src/hash.rs`) with `pub fn splitmix64_finalize(z: u64) -> u64` and `pub fn splitmix64(state: u64) -> u64` (the increment-then-finalise form `skill_use_emit` has). Callers: all nine sites above; `skill_use_emit::splitmix64` becomes a re-export or is deleted in favour of the core one, and `leveled_actor.rs:95` follows. `spt` and `scripting` already depend on `byroredux-core`. Keep each caller's seed step and float mapping local.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
