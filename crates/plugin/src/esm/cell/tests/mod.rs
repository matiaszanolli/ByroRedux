//! Tests for `super::cell` (cell + worldspace + record parsing).
//!
//! Split out of the 3 329-LOC monolithic `tests.rs` into per-topic
//! sibling files. Each sibling owns its own helper builders; nothing
//! cross-cuts so `mod.rs` is just the dispatch table.
//!
//! - [`light`]       — LIGH (lights, color decode, FO4 XPWR)
//! - [`addn_stat`]   — ADDN, STAT, MODL group walk
//! - [`door`]        — DOOR flags and sounds, REFR `Open by Default` (PRD door-runtime)
//! - [`refr`]        — REFR placement (XESP, XTEL, XLKR, XPRM, ownership, …)
//! - [`cell`]        — CELL (water height, RCLR, Skyrim/FNV extended XCLL)
//! - [`land`]        — LAND (VHGT heightmap decode, VNML/VCLR storage, BTXT/ATXT/VTXT)
//! - [`txst`]        — TXST (8 texture slots, MNAM, DODT, DNAM flags)
//! - [`lmsw`]        — Starfield LMSW/XLMS swap flattening (#5757)
//! - [`locator`]     — decoding a released cell's placements again from their plugin (MRS-IDX-006, -007)
//! - [`merge`]       — Plugin merge across statics + cells + worldspaces
//! - [`wrld`]        — WRLD (worldspace fields, parent link, truncated)
//! - [`integration`] — Real ESM walkers: FNV / Oblivion / FO3 / Skyrim / FO4

mod addn_stat;
mod cell;
mod cell_for_refr;
mod door;
mod integration;
mod land;
mod light;
mod lmsw;
mod locator;
mod session_index;
mod merge;
mod movs;
mod refr;
mod txst;
mod walker_equivalence;
mod wrld;
