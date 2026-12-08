# #7814 — PEX-2026-12-07-D2-01: The decompiler copies a stored string once per instruction or property that refers to it, outside any budget

Labels: high, scripting, safety, bug

**Source**: `docs/audits/AUDIT_PAPYRUS_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: Decompiler Index & Expressions
- **Untrusted-Input**: Yes
- **Location**: `crates/pex/src/decompile/ops.rs:269-298` (`Cast`), `:363-377` (`ArrayCreate`), `:467-477` (`StructCreate`), `:506-511` (`raw_type`); `crates/pex/src/decompile/script.rs:202` (`property` initial value)
- **Description**: `string_byte_budget` is enforced in the reader, where a local's type name or a variable's default value is copied once. The decompiler then copies it again for each use: a `cast` / `array_create` / `struct_create` embeds the destination's declared type name in the AST, and each auto property naming the same backing variable embeds its default literal. Both strings can be 65 535 bytes, and neither the instruction nor the property carries any of those bytes.
- **Evidence**: Bytes built, parsed (within budget) and decompiled in a release build, resident memory growth:
  ```
  cast with a 60 000-byte type:   2,000 casts -> 115 MB;  4,000 casts (88 KB file) -> 230 MB
  shared 60 000-byte default:     2,000 props -> 115 MB;  4,000 props (139 KB file) -> 231 MB
  ```
  Growth is linear in the count. By extrapolation (not run), one function of 65 535 casts is a file of about 520 KB and an AST of about 3.7 GB, and more functions multiply it.
- **Impact**: Process abort from one mod script, on the cell-load attach and quest-fragment paths (`decompile_pex`, `crates/scripting/src/fragment/populate.rs`). The `catch_unwind` there does not help.
- **Related**: #4317, #7729 (the same amplification, closed in the reader and the call-site scan); R1.
- **Suggested Fix**: Keep a decompile-wide copy budget, as `call_sites` does, charged before `parse_type` / `literal` copies a string the current instruction or property does not itself hold, and return a `DecompileError` past it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
