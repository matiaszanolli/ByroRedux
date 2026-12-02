# #7413: xWMA Phase 1: the decoder — pinned static FFmpeg wmav2, fetched at build (XWMA-DEC)

Phase 1 of the xWMA PRD ([`docs/prd/xwma-audio.md`](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/xwma-audio.md) §9; parent #7411): the decoder. FFmpeg's `wmav2`, fetched at a pinned release and SHA-256 by `crates/xwma/build.rs`, built statically with every other component disabled, and deleted after the build (PRD Q1, amended: the source is not committed). Wrapped behind the boundary in [`docs/engine/xwma-decoding.md`](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/xwma-decoding.md); build recipe and licence audit in the [V7 findings](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/xwma-phase0-findings.md#v7--static-wmav2-build-and-corpus-comparison); measured state in [`docs/engine/xwma-phase1-results.md`](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/xwma-phase1-results.md).

**State (2026-11-24):** the build, the wrapper and the corpus checks are in (`04c6eef82`, `9eba39ca4`). 198,073 of 198,700 vanilla entries decode to their declared end; 627 decode fewer frames than their `dpds` declaration (82 in `Fallout4 - Sounds.ba2`, 389 in `Skyrim - Voices_en0.bsa`, 156 in `Fallout4 - Voices.ba2`), and the `ffmpeg` command line agrees with the shorter length.

## Acceptance Criteria
- [x] XWMA-DEC-004: a malformed or truncated file, or a format tag other than `0x0161`, returns a bounded error naming the tag where it is the cause; 1,000 fixed-seed bit-flipped inputs each returned an error or output within the per-child time and memory limits (scenario 6, mutation leg)
- [x] XWMA-DEC-005: the build fetches and verifies the pinned tarball and links the `wmav2`-only build statically; no FFmpeg installation is needed at build or run time (the build needs network once or `XWMA_FFMPEG_TARBALL`, `curl`, a `tar` that reads `.xz`, a C compiler and GNU make)
- [x] XWMA-DEC-006: release id, SHA-256, compiled-file licence inventory and configure line are recorded (`third_party/ffmpeg/PATCHES.md`, `licence-files.tsv`, `build.rs`); assembly is disabled; 16 fixed files decode identically (frame counts and PCM digests) with default and forced-zero CPU flags
- [x] The wrapper supplies the six-byte setup FFmpeg's xWMA demuxer supplies (`0x1f` at offset four, the rest zero); with empty extradata V7 measured too few frames on every input
- [x] `crates/audio/src/fuz.rs`'s "linking ffmpeg is out" note records PRD Q1
- [x] XWMA-DEC-002 (CLI agreement): against the V3 command with the installed FFmpeg `8.1.2-2ubuntu2`, all 198,700 entries agree on channels, rate and decoded frame count, to within one signed 16-bit count per sample
- [ ] XWMA-DEC-002 (oracle release): that comparison used 8.1.2, not the pinned 9.1 the PRD's Oracle term names. Re-run it against a 9.1 `ffmpeg` CLI, or the owner relaxes the term to "an FFmpeg CLI"
- [ ] XWMA-DEC-002: adjudicate the 627 short entries against Microsoft's decoder (and XAudio2 playback with the original `dpds`) before Phase 1 exits; steps in the Phase 1 results doc, measurements pending on Windows
- [ ] XWMA-DEC-001: every corpus entry decodes to the declared end with no error: 198,073 of 198,700 today; the 627 are open on the adjudication above
- [ ] XWMA-DEC-003: the frames produced equal the frame count reported: open on the same 627
- [ ] Decode coverage is published for both games in ROADMAP's compatibility-matrix paragraph (PRD §8)

**Exit:** PRD §7.2 scenarios 1 and 2 pass, with decode coverage published for both games. The Windows measurement decides the 627 short entries. The Windows and macOS build recipes are noted in V7 and still need validating; they are not part of this exit.
