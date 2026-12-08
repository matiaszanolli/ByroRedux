# #7827 — AUD-2026-12-07-02: A decode error during streaming playback is never read, so a broken music or movie stream fails without a log

Labels: medium, audio, bug

**Source**: `docs/audits/AUDIT_AUDIO_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: MEDIUM
- **Dimension**: Music & SoundCache
- **Location**: `byroredux/src/music/mod.rs:31-55` (`play_stream`), `byroredux/src/music/controller.rs:927-1050` (`play`), `crates/audio/src/world.rs` (music voices and `play_movie_sound`)
- **History**: NEW (the xWMA reporting requirement is an unchecked box in #7416)
- **Description**: `ClaimCheckedDecoder` and `XwmaStream` turn a short or corrupt stream into a
  decode error, which stops the kira sound. kira hands that error back only through
  `pop_error()`, and no production code calls it. The only calls are in
  `crates/audio/tests/support/xwma_stream.rs`. Only open and read failures are logged.
- **Evidence**: `rg pop_error crates byroredux` returns test lines only. 227 vanilla MP3s
  were cut to 64 KB and run through the real decoder: 16 with Xing headers opened normally
  and then ran out early (for example, 10,777,822 frames claimed, data ending at 177,455).
  What the controller then does follows from `play`:
  - A one-file Location or Battle playlist whose directive is not `looping` sees the voice
    stopped and starts the same file again, for ever. Each restart extracts the whole file on
    the main thread and starts a decode thread.
  - A directive with `looping` set, and New Vegas media-set stems, are not re-checked. They
    stay silent while `music.status` says Playing.
  - An authored playlist treats the error as a normal end of track.
- **Impact**: A damaged or truncated mod track, movie soundtrack included, gives silence or a
  restart loop with nothing to diagnose it from. `docs/engine/xwma-decoding.md` says "A music
  decoder error ends the stream and changes the directive to Unresolved with its reason", and
  XWMA-REP-001 and XWMA-REP-003 require it. Vanilla data is not affected: all 285 FNV, FO3
  and Oblivion music MP3s reach their claimed length, and the vanilla xWMA corpus test passes.
- **Related**: #7416 (XWMA-REP-003; PRD scenario 6, truncated-file leg).
- **Suggested Fix**: Drain `pop_error()` for each music voice and the movie sound once a frame.
  On an error, log the path and reason once, add it to the failure list `snd.failed` prints,
  and mark that track unplayable for the directive, so the existing next-track and Unresolved
  handling takes over.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
