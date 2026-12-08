//! BSA archive reading and file extraction.
//!
//! ## Module layout
//!
//! Split into submodules during the Session 36 #1118 / TD9-006 refactor — the
//! 1619-line monolith now lives in:
//!
//! - [`hash`] — the folder name hash (every profile since #7358: `open` counts stored-vs-computed mismatches) and the file name hash (debug/test builds only, `#[cfg(any(debug_assertions, test))]`)
//! - [`open`] — header parse + folder / file record table walk (`BsaArchive::open`)
//! - [`extract`] — per-file extraction + zlib (v103/v104) / LZ4 (v105) dispatch
//! - [`tests`] (cfg-gated) — every integration / synthetic / fixture test
//!
//! The audit's suggested v103/v104/v105 per-file split was rejected during
//! implementation: the version-specific code is small conditional branches
//! (`folder_record_size`, compression codec dispatch, `embed_file_names`
//! interpretation) inside otherwise-shared parse logic, so a version split
//! would duplicate ~80% of the body. The responsibility split here keeps the
//! shared logic shared and the version branches local to where they fire.

mod extract;
mod hash;
mod open;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fs::File;
use crate::read_at::ReadAt;

/// BSA format version number for Oblivion.
pub(super) const BSA_V_OBLIVION: u32 = 103;
/// BSA format version number for Fallout 3, Fallout New Vegas, and Skyrim LE.
pub(super) const BSA_V_FO3_SKYRIM: u32 = 104;
/// BSA format version number for Skyrim Special Edition.
pub(super) const BSA_V_SKYRIM_SE: u32 = 105;

/// Bethesda BSA archive reader.
///
/// Supports all three BSA versions used by the engine lineage:
/// - v103: Oblivion (16-byte folder records, zlib compression)
/// - v104: Fallout 3 / New Vegas / Skyrim LE (16-byte folder records, zlib)
/// - v105: Skyrim SE, Fallout 4 (24-byte folder records, LZ4 compression, u64 offsets)
pub struct BsaArchive {
    /// Long-lived file handle reused across `extract` calls. Pre-#360
    /// every extract reopened the archive (one `open()` syscall per
    /// extracted file — hundreds per cell load). `extract` reads it only
    /// through positional reads, so no lock guards it.
    file: File,
    version: u32,
    compressed_by_default: bool,
    /// When set (flag 0x100), each file's data starts with a bstring name prefix to skip.
    embed_file_names: bool,
    /// Maps normalized file path to FileEntry.
    files: HashMap<String, FileEntry>,
    /// Folders the archive declares (the folder-record count).
    folder_count: usize,
    /// Folders whose stored name hash disagrees with the hash of the name
    /// read from the folder-name block (#7358). Zero for every vanilla
    /// archive.
    folder_hash_mismatches: usize,
}

struct FileEntry {
    /// Byte offset from start of BSA file where file data begins.
    offset: u64,
    /// Raw size field from the file record (with compression toggle bit masked off).
    size: u32,
    /// Whether compression is toggled relative to archive default. Bit 30
    /// (0x40000000) of the on-disk size word.
    compression_toggle: bool,
    /// Bit 31 (0x80000000) of the on-disk size word. **Meaning unknown; not
    /// acted on** (#3367).
    ///
    /// It was previously treated as a per-file "embed name" override, XOR'd
    /// against the archive-level `embed_file_names` flag before deciding
    /// whether to skip the bstring path prefix at extract time. That reading
    /// was unsourced: no spec or reference implementation available here
    /// assigns bit 31 that meaning. openmw — the only full third-party BSA
    /// reader in `reference/` — declares exactly one size flag
    /// (`FileSizeFlag_Compression = 0x40000000`,
    /// `components/bsa/compressedbsafile.hpp:73-76`), leaves bit 31 inside the
    /// size value, and drives the name skip purely off `ArchiveFlag_EmbeddedNames`
    /// (`compressedbsafile.cpp:271`). Acting on a guessed meaning risks
    /// consuming a 1+N-byte bstring prefix that isn't there and returning a body
    /// shifted by that many bytes — silent corruption for a DDS or raw asset,
    /// which unlike a NIF has no magic check to fail on.
    ///
    /// Never set on shipped content. Counted independently of this reader across
    /// every installed vanilla archive: Skyrim SE (23 archives / 172,918 files),
    /// FNV (21 / 182,177), FO3 (16 / 159,155), Oblivion (17 / 147,629) — zero
    /// files in all four. Bit 30 by contrast is genuinely exercised (5,221
    /// Oblivion files), so the compression XOR has real coverage and this does
    /// not.
    ///
    /// Retained rather than dropped so [`BsaArchive::open`] can log once when a
    /// real-world archive sets it, which is the evidence needed to give it a
    /// sourced meaning. See #616 / SK-D2-03 for the original (internal-only)
    /// claim.
    unknown_size_flag: bool,
}

impl BsaArchive {
    /// BSA format version (103 = Oblivion, 104 = FO3/FNV/Skyrim LE,
    /// 105 = Skyrim SE/FO4). Mirrors `Ba2Archive::version` so tests
    /// can pin the version-dispatch path. See #587 / FO4-DIM2-05.
    pub fn version(&self) -> u32 {
        self.version
    }

    /// List all file paths in the archive (lowercase, backslash-separated).
    pub fn list_files(&self) -> Vec<&str> {
        self.files.keys().map(|s| s.as_str()).collect()
    }

    /// Check if the archive contains a file at the given path.
    /// Path matching is case-insensitive and normalizes separators.
    pub fn contains(&self, path: &str) -> bool {
        let key = normalize_path(path);
        self.files.contains_key(&key)
    }

    /// Number of files in the archive.
    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    /// Bytes the file table holds: entries by map capacity plus each key.
    /// For the engine's memory report (Memory Residency PRD MRS-TEL-001).
    pub fn heap_bytes(&self) -> usize {
        self.files.capacity() * std::mem::size_of::<(String, FileEntry)>()
            + self.files.keys().map(String::capacity).sum::<usize>()
    }

    /// Number of folders the archive declares.
    pub fn folder_count(&self) -> usize {
        self.folder_count
    }

    /// How many folders stored a name hash that disagrees with the hash of
    /// their name. A vanilla archive has none; a hand-crafted one, or a bug in
    /// the hash, shows here in every build (before #7358 the comparison ran in
    /// debug builds only, and only warned).
    pub fn folder_hash_mismatches(&self) -> usize {
        self.folder_hash_mismatches
    }

    /// M39 TXS-SRC-002 — extract the floor of a BSA texture: read only the
    /// coarsest mip levels (the "floor") and return a DDS with the full header
    /// but only the floor payload. For uncompressed BSA files, this seeks to
    /// the floor offset and reads only those bytes. For compressed BSA files,
    /// the whole file is decompressed but only the floor payload is returned.
    /// Returns None if the file is not found or not a valid DDS.
    pub fn extract_texture_floor(&self, path: &str) -> Option<Vec<u8>> {
        let key = normalize_path(path);
        let entry = self.files.get(&key)?;

        // Get stored body info (same logic as extract::stored_body)
        let mut pos = entry.offset;

        // Skip embedded file name prefix (bstring: 1 byte length + name)
        let name_prefix_len = if self.embed_file_names {
            let mut name_len_buf = [0u8; 1];
            let name_len = self
                .file
                .read_exact_at(&mut name_len_buf, pos)
                .ok()
                .map(|_| name_len_buf[0] as u64 + 1)
                .unwrap_or(0);
            pos += name_len;
            name_len
        } else {
            0
        };

        let size_field = entry.size;
        let compressed = size_field & 0x40000000 != 0;
        let data_size = (size_field & 0x3FFFFFFF) as usize;

        // Adjust for embedded name prefix in data_size
        let data_size = if data_size >= name_prefix_len as usize {
            data_size - name_prefix_len as usize
        } else {
            0
        };

        let pos = pos + name_prefix_len;

        extract::extract_texture_floor(
            &self.file,
            path,
            pos,
            data_size,
            compressed,
            self.embed_file_names,
        )
        .ok()
    }
}

// One key fold for both archive formats (and the loose tier): see
// `ba2::normalize_path`.
pub(super) use crate::ba2::normalize_path;
