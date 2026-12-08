# #7867 — AUD-2026-12-07-03: A movie hold does not hold a delayed dialogue segment's start timer

Labels: low, audio, dialogue, bug

**Source**: `docs/audits/AUDIT_AUDIO_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: The files named under Location are unchanged since the audit; the finding was not re-derived at filing.

- **Severity**: LOW
- **Dimension**: Manager & ECS Lifecycle
- **Location**: `crates/audio/src/world.rs:692-717` (`hold_for_movie`, `release_movie_hold`), `crates/audio/src/cache.rs:154-160` (`with_start_delay`)
- **Description**: A multi-part line queues every segment at once, each later one with
  `StartTime::Delayed`. The movie hold pauses the sound handles. In kira 0.12.6
  `StaticSound::process` advances `start_time` before it checks the playback state, so the
  delay keeps counting down while the sound is paused.
- **Evidence**: `kira-0.12.6/src/sound/static_sound/sound.rs`: `self.start_time.update(..)`
  precedes the `is_advancing()` return.
- **Impact**: After a muting movie, the first segment resumes where it stopped, and later
  segments whose delay ran out meanwhile start on top of it. It needs a movie to start while a
  multi-part line is playing.
- **Related**: AUD-2 of the 2026-11-15 audit (a different fault in the same hold).
- **Suggested Fix**: Pause and resume the sound's spatial track instead of the sound handle. A
  paused track does not process its sounds, so the delay freezes with it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
