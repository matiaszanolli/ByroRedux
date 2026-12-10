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


impl BsaArchive {
    /// M39 TXS-SRC-002 — a texture's floor: the DDS header followed by only
    /// the coarsest mip levels, those whose larger edge is at most
    /// [`FLOOR_EDGE_PX`]. The registry infers the payload's first level from
    /// its length. The body is located by [`Self::stored_body`], so the name
    /// prefix and the per-file inversion of the archive's compression default
    /// are handled as for [`Self::extract`]. A raw body reads the header and
    /// then the floor bytes alone; a compressed body is inflated once, by
    /// [`Self::extract`] (zlib or LZ4 by version), and sliced. A file this
    /// cannot slice (not a DDS, a cubemap, an array, a volume, a format with
    /// no known block size, a chain already inside the floor) is returned
    /// whole.
    pub(crate) fn texture_floor(&self, path: &str) -> io::Result<Vec<u8>> {
        let body = self.stored_body(path)?;
        if body.compressed {
            let whole = self.extract(path)?;
            return Ok(match dds_floor(&whole, whole.len()) {
                Some(floor) => {
                    let mut out = whole[..floor.header_len].to_vec();
                    out.extend_from_slice(&whole[floor.header_len + floor.payload.start..floor.header_len + floor.payload.end]);
                    out
                }
                None => whole,
            });
        }
        let mut header = vec![0u8; body.data_size.min(DDS_DX10_HEADER_LEN)];
        self.file.read_exact_at_for(&mut header, body.pos, &format_args!("BSA entry '{path}' DDS header"))?;
        let Some(floor) = dds_floor(&header, body.data_size) else {
            return self.extract(path);
        };
        header.truncate(floor.header_len);
        let start = header.len();
        header.resize(start + floor.payload.len(), 0);
        let offset = body.pos + (floor.header_len + floor.payload.start) as u64;
        self.file.read_exact_at_for(&mut header[start..], offset, &format_args!("BSA entry '{path}' floor payload"))?;
        Ok(header)
    }
}

/// Length of a DDS header with the DX10 extension (magic + 124 + 20).
const DDS_DX10_HEADER_LEN: usize = 148;
/// Length of a legacy DDS header (magic + 124).
const DDS_HEADER_LEN: usize = 128;

/// The floor edge, in texels: a streamable texture's floor is the levels
/// whose larger edge is at most this. 256 px matches the BA2 DX10 floor rule.
const FLOOR_EDGE_PX: u32 = 256;

/// Where a DDS file's floor lies: the header length, and the floor's byte
/// range within the payload that follows it.
struct DdsFloor {
    header_len: usize,
    payload: std::ops::Range<usize>,
}

/// The floor of a single 2D DDS texture of `file_len` bytes, from its header
/// (`header` holds at least the header's bytes). `None` for anything else:
/// not a DDS, a cubemap, volume or array, a format with no known block size,
/// a chain already inside the floor, or a file too short for its chain.
fn dds_floor(header: &[u8], file_len: usize) -> Option<DdsFloor> {
    let u32_at = |offset: usize| -> Option<u32> {
        Some(u32::from_le_bytes(header.get(offset..offset + 4)?.try_into().ok()?))
    };
    if header.get(..4)? != b"DDS " {
        return None;
    }
    let (height, width) = (u32_at(12)?, u32_at(16)?);
    const DDSCAPS2_CUBEMAP: u32 = 0x200;
    const DDSCAPS2_VOLUME: u32 = 0x20_0000;
    if width == 0 || height == 0 || u32_at(112)? & (DDSCAPS2_CUBEMAP | DDSCAPS2_VOLUME) != 0 {
        return None;
    }
    let pf_flags = u32_at(80)?;
    let fourcc = header.get(84..88)?;
    const DDPF_FOURCC: u32 = 0x4;
    // (texels per block edge, bytes per block)
    let (header_len, (block_edge, block_bytes)) = if pf_flags & DDPF_FOURCC != 0 && fourcc == b"DX10" {
        const D3D10_RESOURCE_DIMENSION_TEXTURE2D: u32 = 3;
        const D3D10_RESOURCE_MISC_TEXTURECUBE: u32 = 0x4;
        if u32_at(132)? != D3D10_RESOURCE_DIMENSION_TEXTURE2D
            || u32_at(136)? & D3D10_RESOURCE_MISC_TEXTURECUBE != 0
            || u32_at(140)? != 1
        {
            return None;
        }
        (DDS_DX10_HEADER_LEN, dxgi_block(u32_at(128)?)?)
    } else if pf_flags & DDPF_FOURCC != 0 {
        (DDS_HEADER_LEN, fourcc_block(fourcc)?)
    } else {
        // DDPF_RGB / DDPF_LUMINANCE / DDPF_ALPHA: whole bytes per texel.
        let bits = u32_at(88)?;
        if bits == 0 || bits % 8 != 0 {
            return None;
        }
        (DDS_HEADER_LEN, (1, bits / 8))
    };
    let mip_count = u32_at(28)?.max(1).min(full_mip_chain_len(width, height));
    let first = floor_first_level(width, height, mip_count)?;
    // Width, height and the bits per texel are all header-controlled, so a crafted
    // header can overflow the sizes; that is a file the floor cannot slice, read
    // whole like any other (#7955).
    let level_len = |level: u32| -> Option<usize> {
        let blocks = |edge: u32| ((edge >> level).max(1)).div_ceil(block_edge) as usize;
        blocks(width).checked_mul(blocks(height))?.checked_mul(block_bytes as usize)
    };
    let mut start = 0usize;
    for level in 0..first {
        start = start.checked_add(level_len(level)?)?;
    }
    let mut end = start;
    for level in first..mip_count {
        end = end.checked_add(level_len(level)?)?;
    }
    (header_len.checked_add(end)? <= file_len).then_some(DdsFloor { header_len, payload: start..end })
}

use crate::dds_format::dxgi_block_geometry;

/// Block geometry of a legacy FourCC format, as (texels per block edge,
/// bytes per block).
/// Kept alongside `dxgi_block_geometry` (issue #7975) for backward
/// compatibility with callers that still reference the raw FourCC match.
pub fn fourcc_block(fourcc: &[u8]) -> Option<(u32, u32)> {
    // FourCC codes are legacy; map to block geometry via DXGI lookup.
    match fourcc {
        b"DXT1" | b"ATI1" | b"BC4U" | b"BC4S" => dxgi_block_geometry(71),
        b"DXT2" | b"DXT3" | b"DXT4" | b"DXT5" | b"ATI2" | b"BC5U" | b"BC5S" => {
            dxgi_block_geometry(75)
        }
        _ => None,
    }
}

/// Block geometry of a DXGI format, as (texels per block edge, bytes per
/// block); `None` for a format the floor read does not size.
///
/// Uses `byroredux_bsa::dds_format::dxgi_block_geometry` (issue #7975).
pub fn dxgi_block(format: u32) -> Option<(u32, u32)> {
    dxgi_block_geometry(format)
}

/// Level count of a full chain down to 1x1.
fn full_mip_chain_len(width: u32, height: u32) -> u32 {
    32 - width.max(height).max(1).leading_zeros()
}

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
