# #7826 — UI-D4-2026-12-07-01: `fontconfig.txt` can name any number of font libraries, and every decompressed copy is held at once

Labels: high, ui, safety, bug

**Source**: `docs/audits/AUDIT_UI_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: Resource Navigator
- **Profile**: both
- **Location**: `crates/ui/src/fonts.rs` (`parse_fontconfig`, `font_library`); `crates/ui/src/navigator.rs` (`load_archive_resource`)
- **Description**: Each `fontlib` line is appended to `FontConfig::libraries` with no count limit and no de-duplication. `font_library` then loads and decompresses every entry and pushes the result into `buffers`, which lives until the function returns. Each file is held to the 128 MiB `MAX_SWF_BODY_BYTES` ceiling, but nothing bounds the sum.
- **Evidence**:
  ```rust
  for path in &config.libraries {
      match provider.load(path) {
          ...
          Ok(Some(bytes)) => match swf::decompress_swf(&bytes[..]) {
              Ok(buffer) => buffers.push(buffer),
  ```
  The configuration is read through the layered interface sources, so a mod can supply it. The navigator calls `font_library` again on every `gfxfontlib.swf` request. By code reading: a small library that inflates to 128 MiB, named 100 times in a few kilobytes of text, asks for about 12.8 GiB. This was not reproduced with a probe.
- **Impact**: A crafted or broken mod can exhaust memory and kill the engine as soon as a menu imports the shared font library.
- **Related**: #5658 (the same shape in the MenuXml texture cache, filed HIGH), #6997. The `map` list is also uncapped: each entry scans every face, and the `u16` font id (`fonts.len() as u16 + 1`) overflows past 65,535 distinct faces.
- **Suggested Fix**: De-duplicate library paths, cap their number, and charge decompressed bytes against one total budget, as `MAX_DECODED_TEXTURE_BYTES` does. Cap `map` entries in the same place.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
