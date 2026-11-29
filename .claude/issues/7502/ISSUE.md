# #7502: TD3-2026-11-28-04: Docs and comments still say the engine cannot decode xWMA and Skyrim / FO4 music does not play

https://github.com/matiaszanolli/ByroRedux/issues/7502
labels: low, audio, tech-debt, documentation, doc-rot, game:skyrim, game:fo4

From the tech-debt audit of 2026-11-28 (`docs/audits/AUDIT_TECH_DEBT_2026-11-28.md`, not committed yet). Audited at a8ee65d44; checked again at b6449ff48 before filing.

- **Severity**: LOW (promotion candidate: `feature-matrix.md` is the status floor)
- **Dimension**: 3
- **Location**: `docs/feature-matrix.md:175`; `crates/scripting/src/fragment/vm/interp.rs:1340-1343`; `docs/engine/scripting.md:2048-2050`; `byroredux/src/systems/combat_anim.rs:39-40`; `docs/engine/p2-combat-anim-sound-fixture.md:73-75`; `crates/plugin/tests/parse_real_esm.rs:738-739`
- **Age**: matrix row 04a6f84ba5 (2026-11-14); superseded 11-24/25 (659705479, 0ee86586a). **Effort**: small
- **Description**: Decoder and music stack shipped.
- **Evidence**: Stale: "✗ the tracks ship as xWMA (`.xwm`), which the streaming path cannot decode ... nothing plays"; "There is no music player (the music is xWMA, which the engine cannot decode)"; "no decoder, and the gate doesn't need it". Contradiction: `crates/audio/src/cache.rs:38-46` decodes through `byroredux_xwma::Decoder`; ROADMAP's compatibility matrix says "Authored location and battle music plays (xWMA)" for Skyrim SE and FO4; README line 46 agrees; the same matrix's voice row says xWMA decodes in process. The matrix's decode row (`BSA sound decode (WAV, OGG Vorbis, MP3, FLAC)`) also omits it.
- **Impact**: The status floor tells an audit that two games have no music. The `MusicType.Add/Remove` no-op is justified by a reason that is no longer true.
- **Related**: #7411, #7416 (open, remaining music behaviour), #3816
- **Suggested Fix**: Mark the row partial and point at `music.md` and #7416. Rewrite the no-op rationale to the real reason (or file the gap), and drop the "no decoder" clauses.

**Checked before filing:** The quoted stale text was found again at b6449ff48; the contradicting evidence was not all re-read.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
