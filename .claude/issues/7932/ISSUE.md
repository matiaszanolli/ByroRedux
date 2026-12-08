# #7932 — TOOL-2026-12-07-D4-01: After one write over an unreadable shipped JSON file, `JsonUtil` refuses every later save of it that session

Labels: low, scripting, tech-debt, bug

**Source**: `docs/audits/AUDIT_TOOLING_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW (needs a shipped file the engine cannot parse; a restart recovers)
- **Dimension**: Boot Handoff & Persistence
- **Exposure**: player of a mod that ships such a file and writes it
- **Location**: `crates/scripting/src/json_util.rs` (`JsonUtilStore::file`, `JsonUtilStore::save`); `byroredux/src/mcm_files.rs` (`JsonFiles::read`)
- **History**: NEW (introduced by 5e766dd86, the #7751 fix)
- **Description**: `JsonFile::errors` is set when the file is first opened and never cleared. With no profile copy yet, the open reads the mod's shipped file. If that does not parse, the first `save` is allowed (the bytes `files.read` returns still do not parse) and writes a valid profile copy. From then on `files.read` returns that copy, which parses, so the guard reads it as "mended since it was opened" and refuses.
- **Evidence**:
  ```rust
  if !file.errors.is_empty() && files.read(path).is_some_and(|bytes| json_fault(&bytes).is_none()) {
      log::warn!("JsonUtil: {path} not written: it did not load ({}), so its content is not in memory", file.errors);
      return false;
  }
  // ...
  Ok(()) => { file.doc.dirty = false; true }   // `errors` is left as it was
  ```
  The same guard also refuses the *first* write when the shipped file is valid JSON but not an object, although only the profile copy would be written.
- **Impact**: Values the mod sets after the first write stay in memory only. Each game save logs a warning and drops them; `Unload` with save requested returns false. The store survives cell loads (#7472), so this lasts until restart or a save load. How often real mods ship a file `serde_json` rejects (a byte-order mark, a comment, a trailing comma) was not measured.
- **Related**: #7751, #7592. `a_profile_file_that_does_not_read_is_never_replaced` covers only a broken profile copy (`JsonFiles::new(&[], ..)` has no shipped root).
- **Suggested Fix**: Base the guard on the profile copy only (a shipped file is never overwritten), or clear the block once a write succeeds. Add a case with a broken shipped file and two saves.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
