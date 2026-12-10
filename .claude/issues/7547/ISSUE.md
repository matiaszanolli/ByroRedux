# #7547: SYNC-2026-11-30-02: decoded_subrecords.toml is stale: newly decoded FO3/FNV sub-records are reported as not decoded

**Labels**: low,esm-plugin,bug,game:fnv,game:fo3
**URL**: https://github.com/matiaszanolli/ByroRedux/issues/7547

**Severity**: LOW
**Location**: `crates/plugin/data/decoded_subrecords.toml`, `[fallout3nv]` section (last regenerated at `02ff9cc16`)

## Description
The parsers read these, but the table does not list them:

| Record | Missing |
|---|---|
| `CONT`, `LVLI` | `COED` |
| `ACHR` | `XMRC` |
| `IDLE` | `DATA` |
| `PACK` | `INAM`, `POBA`, `POEA`, `POCA` |
| `ALCH`, `ARMO`, `MISC` | `ETYP` |

Only the rows above were compared by hand. Other record types and other games' sections were not checked.

## Impact
Per the module doc of `crates/plugin/tests/decoded_table_real_data.rs`, a decoded sub-record missing from the table is still kept as opaque bytes and reported as "not decoded". Nothing is lost, but the report is wrong. The `decode-table` gate in `.github/workflows/real-data-gates.yml` is expected to fail (not run; it is an ignored real-data test).

## Suggested Fix
Regenerate with `cargo run --release -p byroredux-plugin --example plugin_inspect -- decoded-subrecords > crates/plugin/data/decoded_subrecords.toml`, then run the gate.

_Found during the 2026-11-30 audit-skill sync. Confirmed by reading the code at `76c1dd816`; not reproduced in a running engine, and no tests were run for this finding._

## Completeness Checks
- [ ] **SIBLING**: the same pattern checked in related code
