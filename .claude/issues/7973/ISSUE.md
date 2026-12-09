# #7973: TD2-2026-12-09-02: FNV-1a 64 has about eight production copies and two `Hasher` twins, again with no core home

Labels: low, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/scripting/src/compatibility.rs:384` (`legacy_script_fingerprint`), `crates/scripting/src/translate/mod.rs:263` (`pex_fingerprint`), `crates/save/src/registry.rs:608-627` (`FnvHasher`), `byroredux/src/bench.rs:422-440` (`StableStateHasher`), `crates/plugin/src/esm/records/condition.rs:259-266` (`ConditionStringId::from_text`), `byroredux/src/asset_provider/script.rs:692`, `crates/spt/src/review.rs:21-60` (`Fnv1a`, whose doc says "The one definition"), `byroredux/src/cornell/mitsuba_export.rs:1073` (`fnv1a64`); also `byroredux/examples/hair_input_census.rs:85` and a test copy in `crates/renderer/src/vulkan/volumetrics/noise.rs:533`
- **Status**: NEW
- **Effort**: small
- **Description**: Byte-at-a-time FNV-1a 64 (offset `0xcbf29ce484222325`, prime `0x100000001b3`) is written in each place. Two of them sit in one crate and are byte-for-byte the same function under two names. Two more (`FnvHasher`, `StableStateHasher`) are the same `Hasher` wrapper built twice, each with a comment explaining why `DefaultHasher` is not used. The per-word FNV-style folds in `render/skinned.rs` (`pose_hash`, `mix_morph_weights`), `vulkan/caustic.rs` (`fold_caustic_key_*`) and `cell_loader/created.rs::mix_key` are a different hash (word-wise, `mix_key` rotates) and are not counted.
- **Evidence**:
  ```rust
  // crates/scripting/src/compatibility.rs:385
  pub fn legacy_script_fingerprint(bytes: &[u8]) -> u64 {
      let mut hash = 0xcbf2_9ce4_8422_2325u64;
      for byte in bytes { hash ^= u64::from(*byte); hash = hash.wrapping_mul(0x0000_0100_0000_01b3); }
      hash
  }
  // crates/scripting/src/translate/mod.rs:263  (same crate, same bytes -> same result)
  pub(crate) fn pex_fingerprint(bytes: &[u8]) -> u64 {
      const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;  const PRIME: u64 = 0x0000_0100_0000_01b3;
      bytes.iter().fold(OFFSET, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(PRIME))
  }
  // crates/save/src/registry.rs:608 vs byroredux/src/bench.rs:422: two `impl Hasher` FNV wrappers
  ```
- **Impact**: Two of these values reach disk or a stable key (`FnvHasher` is the save schema fingerprint, `legacy_script_fingerprint` is preserved evidence), so "stable across toolchains" is a property each copy asserts for itself. A shared type would carry one set of published test vectors (`spt::recon::split` already tests them for its own copy).
- **Related**: TD2-01.
- **Suggested Fix**: move `spt::review::Fnv1a` (it already has `field`, `u32`, `u64`, `f32`, `bytes`) into `byroredux_core::hash` with `impl std::hash::Hasher` and a `fnv1a_64(bytes: &[u8]) -> u64` free function, plus the published-vector test from `spt/src/recon/split.rs:167`. Callers: the eight production sites above (`ConditionStringId` and `script.rs` fold the case first and then call it). `spt::review` re-exports it. `save`, `plugin`, `renderer`, `scripting` and the bin all depend on core.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
