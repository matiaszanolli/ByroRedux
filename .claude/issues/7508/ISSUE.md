# #7508: TD3-2026-11-28-10: `dependencies.md` and `architecture.md` dependency lists disagree with the manifests again

https://github.com/matiaszanolli/ByroRedux/issues/7508
labels: low, dependencies, tech-debt, documentation, doc-rot

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW
- **Dimension**: 3
- **Location**: `docs/engine/dependencies.md:7-12`, external table `:23` onward, `:164`; `docs/engine/architecture.md:239-277`
- **Age**: `video` gained `core` in b08c28ebb (11-21); pin moved to 1.100.0 on 11-14. **Effort**: small
- **Evidence** (compared with every member `Cargo.toml`):
  - Internal table: among runtime edges only `byroredux-video` is wrong ("bink2, binkaudio"; it also depends on `byroredux-core`). The dev-only notes for `spt` (omits menuxml, plugin) and `plugin` (omits spt) are also incomplete.
  - `architecture.md:242` says the edge graph is "verified against each crate's `Cargo.toml`". It has no node for `xwma`, `video`, `bink2`, `binkaudio`, `sdk`, `mod-runtime`, `menuxml`, `terrain-height`, `boot-request`, `game-detect` or `settings-io`; `plugin -> core` omits bsa and sdk; `scripting` omits hkx, sdk and optional save; `audio` omits xwma; `debug-server` omits scripting; `debug-ui` omits sdk; the binary list omits about ten crates.
  - External "Used by" column: `toml` lists byroredux (it does not use it) and omits boot-request, game-detect, settings-io; `flate2` lists plugin (dev only) and omits ui; `anyhow` lists debug-ui (no longer); `winit` omits byro-launcher; `rustc-hash` omits physics and scripting; `ash` lists fsr3-sys and byroredux (both dev only) and omits byro-launcher.
  - Absent from both the external table and the per-crate notes: `symphonia` (audio), `mercs2_bink` (video), `toml_edit`, `eframe`, `rfd`, `nvml-wrapper`.
  - The header says releases "fit the pinned 1.96.0 toolchain"; `rust-toolchain.toml` pins 1.100.0 (the sentence is dated 10-10 but reads as current).
- **Suggested Fix**: Fix the one table row; replace the ASCII edge graph with a link to that table; extend the #6969 guard to compare row contents with the manifests.

**Checked before filing:** The 1.96.0 sentence and the `byroredux-video` row were confirmed at b6449ff48. The edge graph and external table were not re-read.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test pins this specific fix
