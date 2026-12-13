//! Where a plugin's bytes come from when a placement is decoded again.
//!
//! The record index does not hold the placed references of cells that are not
//! loaded (MRS-IDX-006): the locator keeps where each one sits in its plugin
//! (`RefSource`) and reads it back from here when something asks for it
//! (MRS-IDX-007). A [`PluginDecoder`] is one plugin's way to do that: its bytes
//! (a file read a record at a time, or memory for a plugin built in a test),
//! the dialect to read them in, and the plugin's FormID remap.

use super::{PlacedRef, RefSource};
use crate::esm::reader::{EsmReader, EsmVariant, FormIdRemap, GameKind};
use anyhow::{bail, Context, Result};
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

/// The largest record the decoder reads: a placement is a few hundred bytes, and one authored with a very large
/// sub-record (a script's properties, a ragdoll pose) stays far below this. A size past it is a bad offset.
const MAX_RECORD_BYTES: usize = 16 * 1024 * 1024;

/// A plugin's bytes, for reading one record at a time.
#[derive(Debug, Clone)]
pub enum PluginSource {
    /// A plugin file on disk. Each read opens it, reads the record and closes it: the engine holds no file
    /// handle per plugin, so a load order of hundreds of plugins cannot run out of them.
    File(Arc<PathBuf>),
    /// A plugin held in memory: a plugin a test builds, or a tool that has the bytes anyway. The engine does not
    /// use it, since it is the whole file held (MRS-IDX-008).
    Memory(Arc<[u8]>),
}

/// An open [`PluginSource`]: one file handle for a run of reads.
pub(crate) enum PluginReader<'a> {
    File(std::fs::File, &'a std::path::Path),
    Memory(&'a [u8]),
}

impl PluginReader<'_> {
    /// `len` bytes from `offset`; a record that ends past the file is an error.
    fn read(&self, offset: usize, len: usize) -> Result<Cow<'_, [u8]>> {
        match self {
            Self::Memory(bytes) => {
                let end = offset.checked_add(len).context("record range overflows")?;
                let slice = bytes.get(offset..end).with_context(|| {
                    format!("record at {offset} (+{len}) is past the end of the plugin ({} bytes)", bytes.len())
                })?;
                Ok(Cow::Borrowed(slice))
            }
            Self::File(file, path) => {
                let mut buffer = vec![0u8; len];
                read_exact_at(file, &mut buffer, offset as u64)
                    .with_context(|| format!("read {len} bytes at {offset} of {}", path.display()))?;
                Ok(Cow::Owned(buffer))
            }
        }
    }
}

impl PluginSource {
    fn open(&self) -> Result<PluginReader<'_>> {
        Ok(match self {
            Self::Memory(bytes) => PluginReader::Memory(bytes),
            Self::File(path) => PluginReader::File(
                std::fs::File::open(path.as_path()).with_context(|| format!("open {}", path.display()))?,
                path.as_path(),
            ),
        })
    }
}

#[cfg(unix)]
fn read_exact_at(file: &std::fs::File, buffer: &mut [u8], offset: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, buffer, offset)
}

#[cfg(windows)]
fn read_exact_at(file: &std::fs::File, mut buffer: &mut [u8], mut offset: u64) -> std::io::Result<()> {
    while !buffer.is_empty() {
        let read = std::os::windows::fs::FileExt::seek_read(file, buffer, offset)?;
        if read == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        buffer = &mut buffer[read..];
        offset += read as u64;
    }
    Ok(())
}

/// One plugin's way to decode a placement again: what the walk that first read it knew.
#[derive(Debug)]
pub struct PluginDecoder {
    source: PluginSource,
    variant: EsmVariant,
    game: GameKind,
    remap: Option<Arc<FormIdRemap>>,
}

impl PluginDecoder {
    /// A decoder for `source`, read as `game` in dialect `variant`, with the plugin's FormID `remap`.
    pub fn new(source: PluginSource, variant: EsmVariant, game: GameKind, remap: Option<Arc<FormIdRemap>>) -> Self {
        Self { source, variant, game, remap }
    }

    /// The placement record at `source`, found under a group of type `group_type`. `Ok(None)` for a record that
    /// places nothing (no base object, or a deletion tombstone).
    pub fn decode(&self, source: RefSource, group_type: u8) -> Result<Option<PlacedRef>> {
        self.decode_from(&self.open()?, source, group_type)
    }

    /// Open the plugin once for a run of [`Self::decode_from`] calls.
    pub(crate) fn open(&self) -> Result<PluginReader<'_>> {
        self.source.open()
    }

    /// [`Self::decode`] through an already open `reader` of this plugin.
    pub(crate) fn decode_from(
        &self,
        plugin: &PluginReader<'_>,
        source: RefSource,
        group_type: u8,
    ) -> Result<Option<PlacedRef>> {
        if !source.is_backed() {
            bail!("a reference with no plugin source cannot be decoded");
        }
        let offset = source.offset as usize;
        let header_len = self.variant.record_header_size();
        let size_field = plugin.read(offset + 4, 4)?;
        let data_size = u32::from_le_bytes([size_field[0], size_field[1], size_field[2], size_field[3]]) as usize;
        if data_size > MAX_RECORD_BYTES {
            bail!("record at {offset} claims {data_size} bytes");
        }
        let bytes = plugin.read(offset, header_len + data_size)?;

        let mut reader = EsmReader::with_variant(&bytes, self.variant);
        reader.set_shared_form_id_remap(self.remap.clone());
        reader.set_game(self.game);
        let header = reader.read_record_header()?;
        if header.flags & crate::esm::reader::FLAG_DELETED != 0 {
            return Ok(None);
        }
        let subs = reader.read_sub_records(&header)?;
        let mut placed = super::placed_decode::decode_placed_ref(&reader, &header, &subs, group_type, self.game, source);
        if self.game == GameKind::Starfield
            && let Some(placed) = &mut placed
        {
            crate::esm::records::spatial_units::lift_placement(placed);
        }
        Ok(placed)
    }
}
