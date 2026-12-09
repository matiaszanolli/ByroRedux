# #7974: TD2-2026-12-09-03: Four test scanners hand-write the "blank comments and literals" pass, and they already disagree on raw strings and nested comments

Labels: low, tech-debt, bug

From `docs/audits/AUDIT_TECH_DEBT_2026-12-09.md` (audit HEAD b83efe25f; checked again at origin/main bb9a258f6 before filing: unchanged files carry over, changed files were re-read).

- **Severity**: LOW
- **Dimension**: 2 Duplication
- **Location**: `crates/nif/src/version_literal_tests.rs:116` (`strip_comments_and_strings`) and `:65` (`blank_test_gated_mods`), `byroredux/src/material_translate.rs:2899` (`strip_comments_and_literals`), `byroredux/src/cell_loader/water.rs:1415` (`strip_comments_and_strings`), `byroredux/src/save_io/registry_completeness_tests.rs:274` (`strip_test_gated_items` with its own `skip_literal_or_comment`); consolidation site `crates/core/src/source_scan.rs`
- **Status**: NEW (adjacent to closed #5469, which moved the cuts and two brace strippers into `source_scan`; this is the other contract, "blank, keep offsets")
- **Age**: water.rs copy bad7a630e (2026-09-20, #4500); material_translate copy 9d6fc4801 (2026-09-22, #4411); nif copy 72769b95a (2026-10-01, #5119)
- **Effort**: medium
- **Description**: `source_scan::strip_comments` removes comments and keeps literals whole. Three scanners need the opposite (blank comments and literal contents but keep every other byte, so an offset or line number still points at the source) and each wrote its own state machine. The registry guard wrote a fourth literal skipper for its item stripper. They differ in behaviour:
  - nif copy: handles raw strings with a hash count, nested block comments (`Block(usize)`).
  - material_translate copy: handles raw strings; a block comment ends at the first `*/` (not nested); a char literal is "a closing quote within 10 bytes".
  - water.rs copy: no raw strings, a block comment ends at the first `*/`, a char literal is told from a lifetime by two lookahead characters.
- **Evidence**:
  ```rust
  // crates/nif/src/version_literal_tests.rs:116
  enum State { Code, Line, Block(usize), Str, Char, Raw(usize) }   // nested + raw
  // byroredux/src/cell_loader/water.rs:1415
  enum St { Code, LineComment, BlockComment, Str, Char }           // neither
  // byroredux/src/material_translate.rs:2927  (block comment, not nested)
  while j + 1 < text.len() && !(bytes[j] == b'*' && bytes[j + 1] == b'/') { j += 1; }
  ```
- **Impact**: Each is a guard's front end. A raw string holding a `//` or a quote (the guards' own needle strings are the usual case) can desynchronise the water.rs copy and blank the rest of a function body, which turns a negative scan into a vacuous pass. #4411 and #7178 are both "a guard matched prose" stories; this is the same surface.
- **Suggested Fix**: add `source_scan::blank_comments_and_literals(src) -> String` (same length, newlines kept) built on the nif copy's state machine, and `source_scan::skip_literal_or_comment(bytes, i) -> Option<usize>` for the item stripper. Callers: the four sites above; `strip_comments` and `strip_test_modules` already contain the same skipping and can share it. `nif` depends on core; one unit-test pair in `source_scan.rs` (a raw string holding `//`, a nested comment) pins the contract.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
