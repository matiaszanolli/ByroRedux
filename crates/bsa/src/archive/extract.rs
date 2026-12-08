//! Per-file extraction from an opened BSA archive.
//!
//! Walks the embed-name prefix (when set), dispatches to the version-
//! appropriate decompressor (zlib for v103/v104, LZ4 frame for v105),
//! and returns the decompressed bytes. Same code path serves all three
//! versions — the version branch is the codec dispatch only.

use super::{normalize_path, BsaArchive, BSA_V_SKYRIM_SE};
use crate::read_at::ReadAt;
use crate::safety::{checked_chunk_size, checked_chunk_size_usize};
use std::io;

/// Where a file's stored body starts and how it is stored, once the
/// embedded-name prefix (if any) has been stepped over.
struct StoredBody {
    /// Absolute offset of the body (the original-size header, for a
    /// compressed file).
    pos: u64,
    /// Body length on disk, name prefix excluded.
    data_size: usize,
    compressed: bool,
}

impl BsaArchive {
    /// Locate `path`'s stored body. Shared by [`Self::extract`] and
    /// [`Self::declared_size`] so both step over the name prefix and apply
    /// the #352 size guard identically.
    fn stored_body(&self, path: &str) -> io::Result<StoredBody> {
        let key = normalize_path(path);
        let entry = self.files.get(&key).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("file not found in BSA: {}", path),
            )
        })?;

        // Positional reads against the long-lived handle stored at open
        // time. Pre-#360 every extract reopened the archive (one `open()`
        // syscall per file, hundreds per cell load); after #360 a
        // `Mutex<File>` serialised the seek/read pair. `read_exact_at`
        // carries its own offset, so concurrent extracts share the handle
        // without a lock (and without the #1170 poison-recovery path).
        let file = &self.file;
        let mut pos = entry.offset;

        // Skip embedded file name prefix (bstring: 1 byte length + name).
        // Driven by the archive-level 0x100 flag alone, matching openmw
        // (`compressedbsafile.cpp:271`).
        //
        // #3367 — this used to XOR in a per-file "override" from bit 31 of the
        // size word, mirroring the compression toggle below. Unlike the
        // compression bit (0x40000000, which openmw declares and which is set
        // on 5,221 real Oblivion files), bit 31 has no source assigning it that
        // meaning and is set on zero files across every installed vanilla
        // archive. Guessing wrong here consumes a bstring prefix that isn't
        // there and shifts the returned body — silent corruption. See
        // [`super::FileEntry::unknown_size_flag`].
        let file_embeds_name = self.embed_file_names;
        let name_prefix_len = if file_embeds_name {
            let mut len_buf = [0u8; 1];
            file.read_exact_at_for(&mut len_buf, pos, &format_args!("BSA entry '{path}' name prefix"))?;
            let name_len = len_buf[0] as usize;
            pos += 1 + name_len as u64;
            1 + name_len
        } else {
            0
        };

        // Determine if this file is compressed
        let is_compressed = self.compressed_by_default != entry.compression_toggle;
        // Guard against malformed records whose `entry.size` is smaller
        // than the embedded-name prefix the same record claimed. Pre-#352
        // this underflowed in release builds (wrapping to ~4 GB → giant
        // `vec![0u8; ...]` abort) and panicked in debug builds. Vanilla
        // Bethesda archives never trip either path; this is a defense
        // against hostile or corrupt third-party BSAs.
        let data_size = (entry.size as usize)
            .checked_sub(name_prefix_len)
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "BSA file '{}' record size {} smaller than embedded name prefix {}",
                        path, entry.size, name_prefix_len
                    ),
                )
            })?;

        Ok(StoredBody {
            pos,
            data_size,
            compressed: is_compressed,
        })
    }

    /// The decoded size the archive declares for `path`, without extracting
    /// it: the record size for a stored file, or the 4-byte original-size
    /// header for a compressed one (one small positional read). Lets a
    /// caller budget memory before paying for the read + inflate. A
    /// compressed file with a known padding delta can extract a few bytes
    /// short of this (see the post-decompression warning in `extract`).
    pub fn declared_size(&self, path: &str) -> io::Result<usize> {
        let body = self.stored_body(path)?;
        if body.compressed {
            let mut size_buf = [0u8; 4];
            self.file.read_exact_at_for(&mut size_buf, body.pos, &format_args!("BSA entry '{path}' size header"))?;
            checked_chunk_size(u32::from_le_bytes(size_buf), "BSA original_size")
        } else {
            checked_chunk_size_usize(body.data_size, "BSA data_size")
        }
    }

    /// Extract a file's contents from the archive.
    /// Path matching is case-insensitive and normalizes separators.
    pub fn extract(&self, path: &str) -> io::Result<Vec<u8>> {
        let file = &self.file;
        let StoredBody {
            mut pos,
            data_size,
            compressed: is_compressed,
        } = self.stored_body(path)?;

        if is_compressed {
            // First 4 bytes are the original uncompressed size
            let mut size_buf = [0u8; 4];
            file.read_exact_at_for(&mut size_buf, pos, &format_args!("BSA entry '{path}' size header"))?;
            pos += 4;
            // Cap the decompression target buffer. BSA compressed files
            // top out at vanilla mesh LODs around ~30 MB uncompressed;
            // `MAX_CHUNK_BYTES` (1 GB, widened by `4a2b8200` to fit FO76
            // content) is a safe margin that still rejects `u32::MAX`.
            // #586.
            let original_size =
                checked_chunk_size(u32::from_le_bytes(size_buf), "BSA original_size")?;

            // Read remaining compressed data. Same #352 underflow guard
            // as above: a malformed record can flag the file compressed
            // while sizing the payload at < 4 bytes (too short to even
            // hold the original-size header we just read).
            let compressed_len = data_size.checked_sub(4).ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "BSA file '{}' compressed payload too short \
                         ({} bytes) to hold the 4-byte original-size header",
                        path, data_size
                    ),
                )
            })?;
            // `data_size` itself came from `entry.size & 0x3FFFFFFF`
            // (30-bit mask → max 1 GB) — the explicit `checked_chunk_size_usize`
            // call still matters as defense-in-depth (it's the same
            // `MAX_CHUNK_BYTES` ceiling used elsewhere, not merely a
            // restatement of the mask). #586.
            let compressed_len = checked_chunk_size_usize(compressed_len, "BSA compressed_len")?;
            // #5073 / #5660 — a compressed record with no stream after its
            // size header. Vanilla ships these as zero-byte `.txt`
            // placeholders (35 in Oblivion, 1 each in FO3 and FNV, all
            // declaring original size 0). flate2 1.1.10 reports an empty
            // zlib stream as `UnexpectedEof` where 1.1.9 returned `Ok(0)`, so
            // this edge is decided here, codec-independently, rather than
            // left to whichever decoder version the lock resolves: an empty
            // file is `Ok(empty)` (matching `declared_size`), and a non-zero
            // declared size with nothing to inflate is corrupt.
            if compressed_len == 0 {
                if original_size == 0 {
                    return Ok(Vec::new());
                }
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "BSA file '{}' declares {} uncompressed bytes but \
                         carries no compressed stream",
                        path, original_size
                    ),
                ));
            }
            let mut compressed = vec![0u8; compressed_len];
            file.read_exact_at_for(&mut compressed, pos, &format_args!("BSA entry '{path}' compressed payload"))?;

            // v103/v104 uses zlib, v105 uses LZ4 frame format.
            //
            // #3410 — `inflate_bounded`, not `read_to_end`. `original_size` was
            // validated above and then spent only as a capacity hint, so the
            // archive's own declared ceiling never actually stopped the
            // allocation it was checked for. Short decodes stay `Ok` (the
            // padding deltas the warn below exists for); an over-run is now a
            // hard `InvalidData`.
            let (decompressed, codec) = if self.version >= BSA_V_SKYRIM_SE {
                let decoder = lz4_flex::frame::FrameDecoder::new(&compressed[..]);
                let buf = crate::safety::inflate_bounded(
                    decoder,
                    original_size,
                    &format!("BSA LZ4 frame '{path}'"),
                )?;
                (buf, "LZ4 frame")
            } else {
                // #3812 — the zlib-specific sibling, not `inflate_bounded`
                // directly: it needs the raw compressed bytes so it can
                // retry as raw DEFLATE if the stream fails only its
                // Adler-32 trailer check (#3720's recovery, ported).
                let buf = crate::safety::inflate_bounded_zlib(
                    &compressed,
                    original_size,
                    &format!("BSA zlib '{path}'"),
                )?;
                (buf, "zlib")
            };

            // #622 / SK-D2-04: post-decompression sanity. Pre-fix a
            // truncated frame would silently produce a short buffer and
            // the downstream parser would error with a misleading
            // message ("NIF magic not found", "data underflow", etc.)
            // far from the actual cause. Surface the real cause clearly.
            // Mirrors the BA2 zlib path at `ba2.rs:457-462` — `log` not
            // hard-fail because some shipped archives have known
            // padding deltas where the decompressed payload reads short
            // by a handful of bytes; bumping to `warn` (BA2 uses
            // `debug`) keeps the signal visible without breaking
            // parse-rate on borderline content.
            if decompressed.len() != original_size {
                log::warn!(
                    "BSA {} decompression for '{}' produced {} bytes \
                     but original_size declared {} (delta {:+})",
                    codec,
                    path,
                    decompressed.len(),
                    original_size,
                    decompressed.len() as i64 - original_size as i64,
                );
            }

            Ok(decompressed)
        } else {
            // Uncompressed path: cap `data_size` too. The 30-bit mask
            // on `entry.size` already bounds this at 1 GB, but the
            // explicit `MAX_CHUNK_BYTES` (1 GB) call aligns the
            // uncompressed and compressed paths through the same named
            // constant rather than relying on the mask alone. #586.
            let data_size = checked_chunk_size_usize(data_size, "BSA data_size")?;
            let mut data = vec![0u8; data_size];
            file.read_exact_at_for(&mut data, pos, &format_args!("BSA entry '{path}' payload"))?;
            Ok(data)
        }
    }
}

/// M39 TXS-SRC-002 — extract the floor of a BSA texture: read only the
/// coarsest mip levels (the "floor") and return a DDS with the full header
/// but only the floor payload. For uncompressed BSA files and loose files,
/// this seeks to the floor offset and reads only those bytes. For compressed
/// BSA files, the whole file is decompressed but only the floor payload is
/// returned. The header is unchanged (the floor is inferred from its length).
pub(crate) fn extract_texture_floor(
    file: &std::fs::File,
    path: &str,
    entry_offset: u64,
    data_size: usize,
    compressed: bool,
    _embed_file_names: bool,
) -> io::Result<Vec<u8>> {
    // Read the DDS header to get metadata
    let header_len = if data_size >= 148 { 148 } else { data_size.min(124) };
    let mut header = vec![0u8; header_len];
    file.read_exact_at(
        &mut header,
        entry_offset,
    ).map_err(|e| io::Error::new(e.kind(), format!("BSA entry '{path}' DDS header: {e}")))?;

    // Parse the DDS header to get metadata
    let meta = match parse_dds_header(&header) {
        Ok(m) => m,
        Err(_) => {
            // If header parsing fails, fall back to full extract
            return extract_full_fallback(file, path, entry_offset, data_size, compressed);
        }
    };

    // Compute the floor first level
    let Some(floor_first) = floor_first_level(meta.width, meta.height, meta.mip_count) else {
        // No floor (single level or already within floor edge) -> full extract
        return extract_full_fallback(file, path, entry_offset, data_size, compressed);
    };

    // Compute the floor byte range in the payload
    let floor_range = level_byte_range(&meta, floor_first..meta.mip_count);
    let floor_bytes = floor_range.end - floor_range.start;

    // The DDS header size (before payload)
    let header_size = meta.data_offset;

    // Read the floor payload
    let floor_payload = if compressed {
        // Compressed: must decompress whole file, then slice
        let full = extract_full_fallback(file, path, entry_offset, data_size, compressed)?;
        let payload_start = meta.data_offset;
        let payload = &full[payload_start..];
        if floor_range.end > payload.len() {
            return extract_full_fallback(file, path, entry_offset, data_size, compressed);
        }
        payload[floor_range].to_vec()
    } else {
        // Uncompressed: seek to floor offset and read only floor bytes
        let floor_offset = entry_offset + header_size as u64 + floor_range.start as u64;
        let mut buf = vec![0u8; floor_bytes];
        file.read_exact_at(
            &mut buf,
            floor_offset,
        ).map_err(|e| io::Error::new(e.kind(), format!("BSA entry '{path}' floor payload: {e}")))?;
        buf
    };

    // Construct DDS: header + floor payload
    let mut result = Vec::with_capacity(header_size + floor_bytes);
    result.extend_from_slice(&header);
    result.extend_from_slice(&floor_payload);
    Ok(result)
}

/// Minimal DDS metadata for floor computation
struct DdsMeta {
    width: u32,
    height: u32,
    mip_count: u32,
    data_offset: usize,
    compressed: bool,
    block_size: u32,
}

/// Parse just enough of the DDS header to compute floor
fn parse_dds_header(data: &[u8]) -> Result<DdsMeta, io::Error> {
    if data.len() < 128 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "DDS file too small"));
    }

    let magic = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    if magic != 0x20534444 { // "DDS "
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Not a DDS file"));
    }

    let height = u32::from_le_bytes([data[12], data[13], data[14], data[15]]);
    let width = u32::from_le_bytes([data[16], data[17], data[18], data[19]]);
    let mip_count = u32::from_le_bytes([data[28], data[29], data[30], data[31]]).max(1);

    let pf_flags = u32::from_le_bytes([data[80], data[81], data[82], data[83]]);
    let pf_fourcc = u32::from_le_bytes([data[84], data[85], data[86], data[87]]);

    let (data_offset, compressed, block_size) = if pf_flags & 0x4 != 0 && pf_fourcc == 0x30315844 { // DX10
        // DX10 extended header at offset 128
        if data.len() < 148 {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "DDS DX10 header truncated"));
        }
        // We don't need the full format mapping, just whether it's compressed and block size
        // For simplicity, assume BC1 (block_size=8, compressed=true) for DX10
        (148, true, 8)
    } else if pf_flags & 0x4 != 0 {
        // Legacy FOURCC
        (128, true, 8) // Assume BC1
    } else if pf_flags & 0x40 != 0 { // RGB
        let bpp = u32::from_le_bytes([data[88], data[89], data[90], data[91]]);
        if bpp == 32 {
            (128, false, 4)
        } else {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Unsupported RGB bit depth"));
        }
    } else {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Unsupported DDS format"));
    };

    let mip_count = mip_count.max(1).min(full_mip_chain_len(width, height));

    Ok(DdsMeta {
        width,
        height,
        mip_count,
        data_offset,
        compressed,
        block_size,
    })
}

/// The floor edge, in texels: a streamable texture's floor is the levels
/// whose larger edge is at most this. 256 px matches BA2 DX10 floor rule.
const FLOOR_EDGE_PX: u32 = 256;

/// The first level of the floor of a `width x height` chain of `mip_count`
/// levels, or `None` when the texture is whole (not streamable).
fn floor_first_level(width: u32, height: u32, mip_count: u32) -> Option<u32> {
    if mip_count <= 1 {
        return None;
    }
    let edge = width.max(height).max(1);
    let mut level = 0;
    while level + 1 < mip_count && (edge >> level).max(1) > FLOOR_EDGE_PX {
        level += 1;
    }
    (level > 0).then_some(level)
}

/// Byte range of the chain levels `levels` inside a single-layer payload
/// that starts at level 0.
fn level_byte_range(meta: &DdsMeta, levels: std::ops::Range<u32>) -> std::ops::Range<usize> {
    let size = |mip: u32| {
        mip_size(meta.width, meta.height, mip, meta.block_size, meta.compressed) as usize
    };
    let start: usize = (0..levels.start).map(size).sum();
    let len: usize = levels.map(size).sum();
    start..start + len
}

fn mip_size(width: u32, height: u32, mip: u32, block_size: u32, compressed: bool) -> u64 {
    let w = (width >> mip).max(1);
    let h = (height >> mip).max(1);
    if compressed {
        // BC1: 4x4 blocks, 8 bytes per block
        ((w + 3) / 4) as u64 * ((h + 3) / 4) as u64 * block_size as u64
    } else {
        (w as u64 * h as u64 * block_size as u64)
    }
}

fn full_mip_chain_len(width: u32, height: u32) -> u32 {
    let mut len = 1;
    let mut w = width;
    let mut h = height;
    while w > 1 || h > 1 {
        w = (w >> 1).max(1);
        h = (h >> 1).max(1);
        len += 1;
    }
    len
}

/// Full fallback extraction (used when floor extraction fails or isn't applicable)
fn extract_full_fallback(
    file: &std::fs::File,
    path: &str,
    entry_offset: u64,
    data_size: usize,
    compressed: bool,
) -> io::Result<Vec<u8>> {
    let pos = entry_offset;
    if compressed {
        // First 4 bytes are the original uncompressed size
        let mut size_buf = [0u8; 4];
        file.read_exact_at(&mut size_buf, pos).map_err(|e| io::Error::new(e.kind(), format!("BSA entry '{path}' size header: {e}")))?;
        let original_size = u32::from_le_bytes(size_buf) as usize;

        let compressed_len = data_size.checked_sub(4).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "BSA file '{}' compressed payload too short ({} bytes) to hold the 4-byte original-size header",
                    path, data_size
                ),
            )
        })?;

        let mut compressed_data = vec![0u8; compressed_len];
        file.read_exact_at(&mut compressed_data, pos + 4).map_err(|e| io::Error::new(e.kind(), format!("BSA entry '{path}' compressed payload: {e}")))?;

        // Decompress
        let decompressed = if original_size == 0 {
            Vec::new()
        } else if compressed_data.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("BSA file '{}' declares {} uncompressed bytes but carries no compressed stream", path, original_size),
            ));
        } else {
            #[cfg(feature = "lz4")]
            {
                let decoder = lz4_flex::frame::FrameDecoder::new(&compressed_data[..]);
                crate::safety::inflate_bounded(decoder, original_size, &format!("BSA LZ4 frame '{path}'"))?
            }
            #[cfg(not(feature = "lz4"))]
            {
                crate::safety::inflate_bounded_zlib(&compressed_data, original_size, &format!("BSA zlib '{path}'"))?
            }
        };

        // Reconstruct DDS: header + decompressed payload
        let mut header = vec![0u8; 148];
        file.read_exact_at(&mut header, pos).map_err(|e| io::Error::new(e.kind(), format!("BSA entry '{path}' DDS header: {e}")))?;
        let mut result = Vec::with_capacity(header.len() + decompressed.len());
        result.extend_from_slice(&header);
        result.extend_from_slice(&decompressed);
        Ok(result)
    } else {
        // Uncompressed: read the whole payload
        let mut data = vec![0u8; data_size];
        file.read_exact_at(&mut data, pos).map_err(|e| io::Error::new(e.kind(), format!("BSA entry '{path}' payload: {e}")))?;
        Ok(data)
    }
}
