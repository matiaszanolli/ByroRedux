//! BSA/BA2 archive readers for Bethesda's engine lineage.
//!
//! - [`BsaArchive`] handles BSA v103 (Oblivion), v104 (Fallout 3/NV, Skyrim LE),
//!   and v105 (Skyrim SE, Fallout 4 — BSA variant).
//! - [`Ba2Archive`] handles the BTDX-family BA2 format used by Fallout 4,
//!   Fallout 76, and Starfield, covering both GNRL (general files) and
//!   DX10 (texture) variants with zlib and LZ4 block compression.
//!
//! # Usage
//!
//! `no_run`, not `ignore` (#3348): these need real archives on disk, so they
//! must not execute — but they *should* still compile, which pins the public
//! signatures against drift. Under `ignore` they were compiled only by
//! `cargo test -- --ignored`, where the bare `?` in an implicit `fn main() -> ()`
//! failed to build and made the whole crate's `--ignored` sweep exit non-zero.
//! ```no_run
//! fn main() -> Result<(), Box<dyn std::error::Error>> {
//!     // BSA
//!     let bsa = byroredux_bsa::BsaArchive::open("Fallout - Meshes.bsa")?;
//!     let data = bsa.extract("meshes\\clutter\\food\\beerbottle01.nif")?;
//!
//!     // BA2 (Fallout 4)
//!     let ba2 = byroredux_bsa::Ba2Archive::open("Fallout4 - Meshes.ba2")?;
//!     let data = ba2.extract("meshes/interiors/desk01.nif")?;
//!     Ok(())
//! }
//! ```

pub mod dds_format;
pub mod lod_family;
mod archive;
mod ba2;
mod csg;
mod naming;
mod read_at;
mod safety;
mod uvd;

pub use archive::BsaArchive;
pub use ba2::{normalize_path, Ba2Archive, Ba2Variant, Dx10ChunkInfo, Dx10Layout};
pub use csg::{bscrc32, csg_name_hash, CsgArchive, CSG_CHUNK_SIZE};
pub use naming::numeric_sibling_paths;
pub use safety::{inflate_bounded_zlib, MAX_CHUNK_BYTES, MAX_ENTRY_COUNT};
pub use uvd::{parse_uvd_header, UvdHeader, UVD_MAGIC};
/// Same quantity as `byroredux_core::math::coord::EXTERIOR_CELL_UNITS`, which
/// this crate cannot depend on; the bin crate const-asserts the two equal
/// (`cell_loader/precombined.rs`, COORD-04/#4939).
pub use uvd::EXTERIOR_CELL_UNITS as UVD_CELL_UNITS;
