# Perk entry-point census baselines (PRD §9 Phase 0, issue #6651)

Raw output of `cargo run --release -p byroredux-plugin --example perk_entry_census -- <ESM>`
(crates/plugin/examples/perk_entry_census.rs), one file per vanilla master named in
PRD §7.2 scenario 1. These are the A1 baseline (PERK-DEC-010 / PERK-G-002) and the
per-master per-hook entry counts that feed the hook catalog draft.

Each file ends with `mismatches: N`. PERK-DEC-010 requires `mismatches: 0` on every
in-scope master; Starfield reports its EPFD-shaped entries as `undecoded` rather than
mismatches (§10 Q3).

| File | Master | Mismatches | Undecoded | Notes |
|---|---|---|---|---|
| `fallout3.txt` | Fallout3.esm (FO3NV) | 0 | — | |
| `falloutnv.txt` | FalloutNV.esm (FO3NV) | 0 | — | Reference title |
| `skyrim_se.txt` | Skyrim.esm (Skyrim SE) | 0 | — | fragments 9/9 match EPF3 index (PERK-DEC-011) |
| `skyrim_le.txt` | Skyrim.esm (Skyrim LE, Wine prefix) | 0 | — | identical to SE; one xEdit `PERK` definition serves both |
| `fallout4.txt` | Fallout4.esm (FO4) | 0 | — | fragments 34/34 match EPFB index (PERK-DEC-011); ORDER-SENSITIVE priority case present (PERK-DIA-004) |
| `starfield.txt` | Starfield.esm | 0 | 1906 | EPFD shapes / `PRRK` rank blocks undecoded (§10 Q3); fragments 25/25 match EPFB index |

Run again:
```
cargo run --release -p byroredux-plugin --example perk_entry_census -- <ESM>
CENSUS_ENTRY_POINT=<n> cargo run --release -p byroredux-plugin --example perk_entry_census -- <ESM>   # per-hook entries
```
