# #7733 — decoded_subrecords.toml is stale for FNV RCCT/RCPE after the typed recipe parsers

URL: https://github.com/matiaszanolli/ByroRedux/issues/7733
Labels: bug,low,legacy-compat,game:fnv,esm-plugin

Found by reading the code at `33521fddf` during the 2026-12-05 audit-skill sync. Not reproduced in a running engine.

**Problem.** `crates/plugin/data/decoded_subrecords.toml` lists only `EDID` and `FULL` for `RCCT` and `RCPE` in `[fallout3nv]`. Since e9e97856e (#7656), `parse_rcct` and `parse_rcpe` (`crates/plugin/src/esm/records/misc/recipe.rs`) also read `DATA`, and `RCPE` reads `RCIL`, `RCOD`, `RCQY` and the condition sub-records.

`--preflight` and `plugins.conflicts` would therefore report a mod's decoded recipe sub-records as undecoded.

**Suggested fix.** Regenerate the table. The ignored `the_fallout3nv_section_is_current` test (`crates/plugin/tests/decoded_table_real_data.rs`) should fail on it today; it was not run.

