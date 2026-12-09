# #7979: TD2-2026-12-09-08: Three SpeedTree examples each rebuild "does this texture exist" and "read this tree's `.spt`" over a game's archives

Labels: low, speedtree, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/spt/examples/spt_review.rs:47-69` (`Source`), `crates/spt/examples/spt_compare.rs:90-130` (`Source`), `crates/spt/examples/spt_census.rs:75-90` (closure); consolidation site `crates/spt/examples/common/corpus.rs`
- **Status**: NEW
- **Age**: spt_review b598694ad (2026-12-09)
- **Effort**: trivial
- **Description**: `common/corpus.rs` already holds `open_all`, `extract_from`, `speedtree_records`, `tree_record`, `billboard_path`. The three examples each add the same two accessors next to it.
- **Evidence**:
  ```rust
  // spt_review.rs:61 and spt_compare.rs:120
  fn definition(&self, model: &str) -> Vec<u8> { extract_from(&self.meshes, &format!("trees\\{model}.spt")) }
  // spt_review.rs:65, spt_compare.rs:101, spt_census.rs:77
  let path = format!("textures\\{}", path.to_ascii_lowercase());
  self.textures.iter().any(|a| a.contains(&path))
  ```
- **Impact**: Small. Three example files, so no production effect; the rule "a path a record names is lowered and looked up under `textures\`" is spelled three times in code that decides the owner's review verdicts.
- **Suggested Fix**: in `common/corpus.rs` add `pub fn definition(meshes: &[BsaArchive], model: &str) -> Vec<u8>` and `pub fn texture_exists(textures: &[BsaArchive], path: &str) -> bool`; the three call sites become one-liners. `spt_billboard_census.rs:396` has the same `trees\{stem}.spt` format and can take the first.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
