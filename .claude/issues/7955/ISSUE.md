# #7955 — BSA texture floor: dds_floor sizes mip levels with unchecked arithmetic on header fields

Labels: low, bug, import-pipeline

**Severity**: LOW. Latent: nothing in the engine reaches it yet.

Found during the 2026-12-09 `/audit-sync` (f4dbde87b..4d8be3be9).

`dds_floor` (`crates/bsa/src/archive/extract.rs`) reads the width, height and mip count from the DDS header, plus the bits per texel for an uncompressed format. It then sizes each mip level with plain `usize` arithmetic:

```rust
let level_len = |level: u32| -> usize {
    let blocks = |edge: u32| ((edge >> level).max(1)).div_ceil(block_edge) as usize;
    blocks(width) * blocks(height) * block_bytes as usize
};
let start: usize = (0..first).map(level_len).sum();
let end: usize = start + (first..mip_count).map(level_len).sum::<usize>();
```

Every input comes from the archive. For an uncompressed format `block_bytes` is `bits / 8`, with `bits` up to `u32::MAX`, and width and height can also reach `u32::MAX`. A crafted header can therefore overflow the product or the sums. A debug build panics. A release build wraps, and a wrapped `end` can still pass the `header_len + end <= file_len` check. The floor then covers the wrong bytes, or gets `start > end`, which panics when the compressed path slices `whole[...]`.

## Reach
`BsaArchive::texture_floor`, through the public `Archive::extract_texture_floor` in `crates/bsa`, has no production caller. `extract_texture_floor_or_warn` in `byroredux/src/asset_provider/archive.rs` reads a BSA texture whole and floors only BA2 DX10 records. Once BSA floors are wired (M39 TXS-SRC-002; dd50745c1, 480aef153), every BSA texture read reaches this code.

## Suggested fix
- Compute `level_len` and both sums with `checked_mul` / `checked_add`, and return `None` on overflow. The file is then read whole, as for any header the floor cannot slice.
- Add a test with a crafted header (edges or bits per texel at `u32::MAX`) that expects the whole-file fallback.

## Completeness
- [ ] **TESTS**: a crafted-header test pins the fallback
